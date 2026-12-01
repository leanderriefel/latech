//! Paint native TeX lists using the document's resident visual face.
//! Packing and glue setting stay in scaled points until the output boundary.
use crate::article_parse::push_run;
use crate::math::{MathBox, MathPiece, MathRule};
use crate::tex::boxes::{BoxKind, BoxNode, TexBox};
use crate::{CompileError, Origin, SourceRun, Span, TexEngine};

pub(crate) fn render(
    value: &TexBox,
    engine: &TexEngine<'_>,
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
        output: &mut output,
        unit,
        nodes: 0,
        total_nodes: node_work,
    };
    painter.paint(value, 0, 0, 0)?;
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

struct Painter<'a, 'b, 's> {
    engine: &'a TexEngine<'s>,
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
                        let start = self.output.text.len();
                        invisible(self.output, glyph.character, glyph.origin);
                        self.output.pieces.push(MathPiece {
                            range: Span {
                                start,
                                end: self.output.text.len(),
                            },
                            x: (if horizontal { pen } else { x } as f64 * self.unit) as f32,
                            y: (if horizontal { y } else { pen } as f64 * self.unit) as f32,
                            size: (glyph.size as f64 * self.unit) as f32,
                            italic: false,
                            bold: false,
                            x_scale: 1.0,
                            y_scale: 1.0,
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
                        });
                    }
                    invisible(self.output, '\u{fffc}', *origin);
                    if horizontal {
                        pen += width;
                    } else {
                        pen -= height + depth;
                    }
                }
                BoxNode::Glue { spec, origin } => {
                    let advance = value.glue_set.advance(*spec, &mut total, &mut rounded);
                    invisible(
                        self.output,
                        if horizontal { ' ' } else { '\u{fffc}' },
                        *origin,
                    );
                    if horizontal {
                        pen += advance;
                    } else {
                        pen -= advance;
                    }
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
                    return Err(self.engine.source_map().error(operation.origin(), "deferred TeX output requires source-profile shipout; native box painting cannot execute it"));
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
                        self.paint(child, pen, y - shift, nesting + 1)?;
                        pen += child.width;
                    } else {
                        pen -= child.height;
                        self.paint(child, x + shift, pen, nesting + 1)?;
                        pen -= child.depth;
                    }
                }
            }
        }
        Ok(())
    }
}
