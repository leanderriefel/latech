//! Paint native TeX lists using the document's resident visual face.
//! Packing and glue setting stay in scaled points until the output boundary.
use crate::article_parse::push_run;
use crate::math::{MathBox, MathPiece, MathRule};
use crate::tex::boxes::{BoxKind, BoxNode, GlueKind, TexBox};
use crate::tex::leaders::{LeaderBody, positions};
use crate::{CompileError, Font, Origin, SourceRun, Span, TexEngine};

pub(crate) fn render(
    value: &TexBox,
    engine: &TexEngine<'_>,
    font: &Font<'_>,
    base_size_pt: f64,
    node_work: &mut usize,
) -> Result<MathBox, CompileError> {
    let unit = 1.0 / (65536.0 * base_size_pt);
    let mut output = MathBox {
        width: (value.width as f64 * unit) as f32,
        height: (value.height as f64 * unit) as f32,
        depth: (value.depth as f64 * unit) as f32,
        ..MathBox::default()
    };
    let mut painter = Painter {
        engine,
        font,
        output: &mut output,
        unit,
        nodes: 0,
        total_nodes: node_work,
    };
    painter.paint(value, 0, 0, 0, false)?;
    // An empty box still occupies space and must survive paragraph collection.
    if output.text.is_empty() {
        invisible(&mut output, '\u{fffc}', value.origin);
    }
    Ok(output)
}

fn invisible(output: &mut MathBox, character: char, origin: Origin) {
    let start = output.text.len();
    output.text.push(character);
    push_run(
        &mut output.sources,
        SourceRun {
            output: Span {
                start,
                end: output.text.len(),
            },
            origin,
            linear: false,
        },
    );
}

fn leader_coordinate(
    value: i128,
    engine: &TexEngine<'_>,
    origin: Origin,
) -> Result<i64, CompileError> {
    i64::try_from(value).map_err(|_| {
        engine
            .source_map()
            .error(origin, "native leader coordinate overflow")
    })
}

struct Painter<'a, 'b, 's> {
    engine: &'a TexEngine<'s>,
    font: &'a Font<'a>,
    output: &'b mut MathBox,
    unit: f64,
    nodes: usize,
    total_nodes: &'b mut usize,
}
impl Painter<'_, '_, '_> {
    fn paint(
        &mut self,
        value: &TexBox,
        x: i64,
        y: i64,
        nesting: usize,
        doing_leaders: bool,
    ) -> Result<(), CompileError> {
        if nesting >= 64 {
            return Err(self
                .engine
                .source_map()
                .error(value.origin, "native box painting nesting limit exceeded"));
        }
        let horizontal = value.kind == BoxKind::Horizontal;
        let mut pen = if horizontal { x } else { y + value.height };
        let (mut total, mut rounded) = (0, 0);
        for node in crate::tex::boxes::NoBreakNodes::new(&value.nodes, horizontal) {
            let node =
                node.map_err(|(origin, message)| self.engine.source_map().error(origin, message))?;
            self.nodes += 1;
            *self.total_nodes += 1;
            if self.nodes > 262_144 || *self.total_nodes > 2_000_000 {
                return Err(self
                    .engine
                    .source_map()
                    .error(value.origin, "native box painting node budget exceeded"));
            }
            match node {
                BoxNode::Glyph(glyph) => {
                    if !horizontal {
                        pen -= glyph.height;
                    }
                    if self
                        .engine
                        .validate_resident_paint(glyph.font, glyph.origin)?
                    {
                        let paint = self.font.glyph(glyph.character).ok_or_else(|| {
                            self.engine.source_map().error(
                                glyph.origin,
                                format!(
                                    "resident font has no glyph for U+{:04X}",
                                    glyph.character as u32
                                ),
                            )
                        })?;
                        let start = self.output.text.len();
                        invisible(self.output, glyph.character, glyph.origin);
                        self.output.pieces.push(MathPiece {
                            glyph_id: paint.id,
                            origin: glyph.origin,
                            range: Span {
                                start,
                                end: self.output.text.len(),
                            },
                            x: (if horizontal { pen } else { x } as f64 * self.unit) as f32,
                            y: (if horizontal { y } else { pen } as f64 * self.unit) as f32,
                            size: (glyph.size as f64 * self.unit) as f32,
                            italic: false,
                            bold: false,
                            assembled: false,
                            x_scale: 1.0,
                            y_scale: 1.0,
                            color: None,
                        });
                    }
                    if horizontal {
                        pen += glyph.width;
                    } else {
                        pen -= glyph.depth;
                    }
                }
                BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } => {
                    let width = width.unwrap_or(value.width);
                    let height = height.unwrap_or(value.height);
                    let depth = depth.unwrap_or(value.depth);
                    if width > 0 && height + depth > 0 {
                        self.output.rules.push(MathRule {
                            x: (if horizontal { pen } else { x } as f64 * self.unit) as f32,
                            y: ((if horizontal {
                                y - depth
                            } else {
                                pen - height - depth
                            }) as f64
                                * self.unit) as f32,
                            width: (width as f64 * self.unit) as f32,
                            height: ((height + depth) as f64 * self.unit) as f32,
                            color: None,
                        });
                    }
                    invisible(self.output, '\u{fffc}', *origin);
                    if horizontal {
                        pen += width;
                    } else {
                        pen -= height + depth;
                    }
                }
                BoxNode::Glue { spec, kind, origin } => {
                    let advance = value.glue_set.advance(*spec, &mut total, &mut rounded);
                    if let GlueKind::Leaders(leaders) = kind {
                        match &leaders.body {
                            LeaderBody::Box(child) => {
                                let extent = if horizontal {
                                    child.width
                                } else {
                                    child.height.checked_add(child.depth).ok_or_else(|| {
                                        self.engine
                                            .source_map()
                                            .error(*origin, "native leader extent overflow")
                                    })?
                                };
                                let position = leader_coordinate(
                                    if horizontal {
                                        i128::from(pen) - i128::from(x)
                                    } else {
                                        i128::from(y) + i128::from(value.height) - i128::from(pen)
                                    },
                                    self.engine,
                                    *origin,
                                )?;
                                let copies = positions(leaders.kind, position, 0, advance, extent)
                                    .map_err(|message| {
                                        self.engine.source_map().error(*origin, message)
                                    })?;
                                for at in copies {
                                    self.nodes += 1;
                                    *self.total_nodes += 1;
                                    if self.nodes > 262_144 || *self.total_nodes > 2_000_000 {
                                        return Err(self.engine.source_map().error(
                                            *origin,
                                            "native leader repetition limit exceeded",
                                        ));
                                    }
                                    if horizontal {
                                        let left = leader_coordinate(
                                            i128::from(x) + i128::from(at),
                                            self.engine,
                                            *origin,
                                        )?;
                                        self.paint(child, left, y, nesting + 1, true)?;
                                    } else {
                                        let baseline = leader_coordinate(
                                            i128::from(y) + i128::from(value.height)
                                                - i128::from(at)
                                                - i128::from(child.height),
                                            self.engine,
                                            *origin,
                                        )?;
                                        self.paint(child, x, baseline, nesting + 1, true)?;
                                    }
                                }
                            }
                            LeaderBody::Rule {
                                width,
                                height,
                                depth,
                                origin,
                            } => {
                                let width = if horizontal {
                                    advance
                                } else {
                                    width.unwrap_or(value.width)
                                };
                                let height = height.unwrap_or(value.height);
                                let depth = depth.unwrap_or(value.depth);
                                let extent = if horizontal {
                                    leader_coordinate(
                                        i128::from(height) + i128::from(depth),
                                        self.engine,
                                        *origin,
                                    )?
                                } else {
                                    advance
                                };
                                if width > 0 && extent > 0 {
                                    let bottom = leader_coordinate(
                                        if horizontal {
                                            i128::from(y) - i128::from(depth)
                                        } else {
                                            i128::from(pen) - i128::from(advance)
                                        },
                                        self.engine,
                                        *origin,
                                    )?;
                                    self.output.rules.push(MathRule {
                                        x: (if horizontal { pen } else { x } as f64 * self.unit)
                                            as f32,
                                        y: (bottom as f64 * self.unit) as f32,
                                        width: (width as f64 * self.unit) as f32,
                                        height: (extent as f64 * self.unit) as f32,
                                        color: None,
                                    });
                                }
                                invisible(self.output, '\u{fffc}', *origin);
                            }
                        }
                    }
                    invisible(
                        self.output,
                        if horizontal { ' ' } else { '\u{fffc}' },
                        *origin,
                    );
                    pen = leader_coordinate(
                        i128::from(pen)
                            + if horizontal {
                                i128::from(advance)
                            } else {
                                -i128::from(advance)
                            },
                        self.engine,
                        *origin,
                    )?;
                }
                BoxNode::Kern { width, origin, .. }
                | BoxNode::MathBoundary { width, origin, .. } => {
                    invisible(self.output, '\u{fffc}', *origin);
                    if horizontal {
                        pen += width;
                    } else {
                        pen -= width;
                    }
                }
                BoxNode::Discretionary { .. } => {
                    unreachable!("no-break iterator expands discretionaries")
                }
                // A penalty controls legal list breaks but has no dimensions
                // or painted glyphs. Retain its origin in the invisible list
                // metadata, like other non-glyph nodes.
                BoxNode::Penalty { origin, .. } => {
                    invisible(self.output, '\u{fffc}', *origin);
                }
                BoxNode::Mark { origin, .. }
                | BoxNode::Adjustment { origin, .. }
                | BoxNode::Insertion { origin, .. }
                | BoxNode::Language { origin, .. } => {
                    invisible(self.output, '\u{fffc}', *origin);
                }
                BoxNode::DeferredOutput(operation) => {
                    if !doing_leaders {
                        return Err(self.engine.source_map().error(operation.origin(), "deferred TeX output requires source-profile shipout; native box painting cannot execute it"));
                    }
                }
                BoxNode::Image { origin, .. } => {
                    return Err(self.engine.source_map().error(
                        *origin,
                        "PNG image placement requires source-profile shipout",
                    ));
                }
                BoxNode::PdfObject { origin, .. } => {
                    return Err(self.engine.source_map().error(
                        *origin,
                        "pdfTeX object references require the native source PDF backend",
                    ));
                }
                BoxNode::PdfLink { origin, .. } => {
                    return Err(self.engine.source_map().error(
                        *origin,
                        "pdfTeX links require the native source PDF backend",
                    ));
                }
                BoxNode::PdfGraphics { origin, .. } => {
                    return Err(self.engine.source_map().error(
                        *origin,
                        "pdfTeX graphics transforms require the native source PDF backend",
                    ));
                }
                BoxNode::PdfSavePos { origin } => {
                    return Err(self.engine.source_map().error(
                        *origin,
                        "pdfTeX saved positions require the native source PDF backend",
                    ));
                }
                BoxNode::Special(value) => {
                    return Err(self.engine.source_map().error(value.origin, "TeX special backend interpretation is not implemented by native box painting"));
                }
                BoxNode::Box {
                    value: child,
                    shift,
                    origin,
                } => {
                    // Preserve an origin even when the child has no painted nodes.
                    invisible(self.output, '\u{fffc}', *origin);
                    if horizontal {
                        self.paint(child, pen, y - shift, nesting + 1, doing_leaders)?;
                        pen += child.width;
                    } else {
                        pen -= child.height;
                        self.paint(child, x + shift, pen, nesting + 1, doing_leaders)?;
                        pen -= child.depth;
                    }
                }
            }
        }
        Ok(())
    }
}
