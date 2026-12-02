//! Positioned source-page contents, without font substitution or special interpretation.
use super::boxes::{BoxKind, BoxNode, NoBreakNodes, TexBox};
use super::leaders::{LeaderBody, positions};
use super::page::ShippedPage;
use super::pdf_graphics::PdfGraphicsOperation;
use crate::{Origin, SourceImage};
use std::fmt;
use std::rc::Rc;

const MAX_ITEMS: usize = 2_000_000;

/// One original source character contributing to a painted ligature.
#[derive(Clone, Copy, Debug)]
pub struct ShippedGlyphComponent {
    pub character: char,
    pub origin: Origin,
}

/// A source-page operation in TeX scaled points. X increases rightwards and Y
/// downwards from the shipped box's top-left corner, before driver page offsets.
#[derive(Clone, Debug)]
pub enum ShippedItem {
    /// A nonpainting inline-math boundary, including its mathsurround advance.
    MathBoundary {
        after: bool,
        width_sp: i64,
        x_sp: i64,
        y_sp: i64,
        origin: Origin,
    },
    Glyph {
        font: u16,
        character: char,
        x_sp: i64,
        baseline_sp: i64,
        size_sp: i64,
        advance_sp: i64,
        /// Original ligature characters and physical origins, in source order.
        /// `None` uses the painted slot's logical text; `Some([])` paints a
        /// retained/insertion glyph that owns no additional source characters.
        components: Option<Vec<ShippedGlyphComponent>>,
        origin: Origin,
    },
    Rule {
        x_sp: i64,
        y_sp: i64,
        width_sp: i64,
        height_sp: i64,
        origin: Origin,
    },
    Image {
        image: SourceImage,
        x_sp: i64,
        y_sp: i64,
        width_sp: i64,
        height_sp: i64,
        origin: Origin,
    },
    /// A nonpainting language whatsit retained at its actual list position.
    /// Language is normalized to 0..255 and each captured minimum to 1..63.
    Language {
        language: u8,
        left_hyphen_min: u8,
        right_hyphen_min: u8,
        x_sp: i64,
        y_sp: i64,
        origin: Origin,
    },
    /// A native PDF operation at its TeX reference point.
    PdfGraphics {
        operation: PdfGraphicsOperation,
        x_sp: i64,
        y_sp: i64,
        origin: Origin,
    },
    /// Exact bytes frozen during this shipout, including position and order.
    /// A backend must interpret or reject them; this API does not paint specials.
    Special {
        payload: Rc<[u8]>,
        x_sp: i64,
        y_sp: i64,
        origin: Origin,
    },
}

#[derive(Clone, Debug)]
pub struct ShippedLayoutError {
    pub origin: Origin,
    pub message: &'static str,
}
impl fmt::Display for ShippedLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}
impl std::error::Error for ShippedLayoutError {}

impl ShippedPage {
    /// Resolve packed lists using original font IDs, scaled metrics, cumulative
    /// glue rounding and captured special bytes. Paper and font mapping are not imposed.
    pub fn display_list(&self) -> Result<Vec<ShippedItem>, ShippedLayoutError> {
        let mut walker = Walker {
            page: self,
            items: Vec::new(),
            special: 0,
            work: 0,
        };
        walker.walk(&self.value, 0, self.value.height, 0)?;
        if walker.special != self.specials().len() {
            return Err(fail(
                self.origin,
                "shipped special list does not match page contents",
            ));
        }
        Ok(walker.items)
    }
}

fn fail(origin: Origin, message: &'static str) -> ShippedLayoutError {
    ShippedLayoutError { origin, message }
}
fn add(a: i64, b: i64, origin: Origin) -> Result<i64, ShippedLayoutError> {
    a.checked_add(b)
        .ok_or_else(|| fail(origin, "shipped list coordinate overflow"))
}
fn sub(a: i64, b: i64, origin: Origin) -> Result<i64, ShippedLayoutError> {
    a.checked_sub(b)
        .ok_or_else(|| fail(origin, "shipped list coordinate overflow"))
}

pub(super) struct ListCoordinates {
    horizontal: bool,
    start: [i64; 2],
}

impl ListCoordinates {
    pub(super) fn new(value: &TexBox, [x, baseline]: [i64; 2]) -> Result<Self, ShippedLayoutError> {
        let horizontal = value.kind == BoxKind::Horizontal;
        let y = if horizontal {
            baseline
        } else {
            sub(baseline, value.height, value.origin)?
        };
        Ok(Self {
            horizontal,
            start: [x, y],
        })
    }

    pub(super) fn start(&self) -> i64 {
        self.start[usize::from(!self.horizontal)]
    }

    pub(super) fn at(&self, pen: i64) -> [i64; 2] {
        let mut point = self.start;
        point[usize::from(!self.horizontal)] = pen;
        point
    }

    pub(super) fn child(
        &self,
        pen: i64,
        child: &TexBox,
        shift: i64,
        origin: Origin,
    ) -> Result<[i64; 2], ShippedLayoutError> {
        let [x, y] = self.at(pen);
        if self.horizontal {
            Ok([x, add(y, shift, origin)?])
        } else {
            Ok([add(x, shift, origin)?, add(y, child.height, origin)?])
        }
    }
}

struct Walker<'a> {
    page: &'a ShippedPage,
    items: Vec<ShippedItem>,
    special: usize,
    work: usize,
}
impl Walker<'_> {
    fn push(&mut self, item: ShippedItem, origin: Origin) -> Result<(), ShippedLayoutError> {
        if self.items.len() >= MAX_ITEMS {
            return Err(fail(origin, "shipped display-list item limit exceeded"));
        }
        self.items
            .try_reserve(1)
            .map_err(|_| fail(origin, "could not allocate shipped display list"))?;
        self.items.push(item);
        Ok(())
    }
    fn walk(
        &mut self,
        value: &TexBox,
        x: i64,
        baseline: i64,
        nesting: usize,
    ) -> Result<(), ShippedLayoutError> {
        if value.unresolved_alignment || value.alignment_tail.is_some() {
            return Err(fail(
                value.origin,
                "unresolved alignment box reached shipout",
            ));
        }
        if nesting > 64 {
            return Err(fail(
                value.origin,
                "shipped display-list nesting limit exceeded",
            ));
        }
        let horizontal = value.kind == BoxKind::Horizontal;
        let coordinates = ListCoordinates::new(value, [x, baseline])?;
        let mut pen = coordinates.start();
        let (mut total, mut rounded) = (0, 0);
        for node in NoBreakNodes::new(&value.nodes, horizontal) {
            let node = node.map_err(|(origin, message)| fail(origin, message))?;
            self.work += 1;
            if self.work > MAX_ITEMS {
                return Err(fail(
                    value.origin,
                    "shipped display-list node limit exceeded",
                ));
            }
            match node {
                BoxNode::Glyph(glyph) => {
                    if !horizontal {
                        return Err(fail(glyph.origin, "glyph found in a shipped vertical list"));
                    }
                    let components = if let Some(source) = &glyph.components {
                        let mut parts = Vec::new();
                        parts.try_reserve_exact(source.len()).map_err(|_| {
                            fail(
                                glyph.origin,
                                "could not allocate shipped ligature components",
                            )
                        })?;
                        parts.extend(source.iter().map(|part| ShippedGlyphComponent {
                            character: part.character,
                            origin: part.origin,
                        }));
                        Some(parts)
                    } else {
                        None
                    };
                    self.push(
                        ShippedItem::Glyph {
                            font: glyph.font,
                            character: glyph.character,
                            x_sp: pen,
                            baseline_sp: baseline,
                            size_sp: glyph.size,
                            advance_sp: glyph.width,
                            components,
                            origin: glyph.origin,
                        },
                        glyph.origin,
                    )?;
                    pen = add(pen, glyph.width, glyph.origin)?;
                }
                BoxNode::Image { image, origin } => {
                    let extent = image.extent();
                    if image.width > 0 && extent > 0 {
                        self.push(
                            ShippedItem::Image {
                                image: image.graphic.clone(),
                                x_sp: if horizontal { pen } else { x },
                                y_sp: if horizontal {
                                    sub(baseline, image.height, *origin)?
                                } else {
                                    pen
                                },
                                width_sp: image.width,
                                height_sp: extent,
                                origin: *origin,
                            },
                            *origin,
                        )?;
                    }
                    pen = add(pen, if horizontal { image.width } else { extent }, *origin)?;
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
                    let extent = add(height, depth, *origin)?;
                    if width > 0 && extent > 0 {
                        self.push(
                            ShippedItem::Rule {
                                x_sp: if horizontal { pen } else { x },
                                y_sp: if horizontal {
                                    sub(baseline, height, *origin)?
                                } else {
                                    pen
                                },
                                width_sp: width,
                                height_sp: extent,
                                origin: *origin,
                            },
                            *origin,
                        )?;
                    }
                    pen = add(pen, if horizontal { width } else { extent }, *origin)?;
                }
                BoxNode::Glue {
                    spec,
                    leaders,
                    origin,
                } => {
                    let advance = value.glue_set.advance(*spec, &mut total, &mut rounded);
                    if let Some(leaders) = leaders {
                        match &leaders.body {
                            LeaderBody::Box(child) => {
                                let extent = if horizontal {
                                    child.width
                                } else {
                                    add(child.height, child.depth, *origin)?
                                };
                                let copies = positions(
                                    leaders.kind,
                                    pen,
                                    coordinates.start(),
                                    advance,
                                    extent,
                                )
                                .map_err(|message| fail(*origin, message))?;
                                for at in copies {
                                    self.work += 1;
                                    if self.work > MAX_ITEMS {
                                        return Err(fail(
                                            *origin,
                                            "shipped leader repetition limit exceeded",
                                        ));
                                    }
                                    let [x, baseline] = coordinates.child(at, child, 0, *origin)?;
                                    self.walk(child, x, baseline, nesting + 1)?;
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
                                    add(height, depth, *origin)?
                                } else {
                                    advance
                                };
                                if width > 0 && extent > 0 {
                                    self.push(
                                        ShippedItem::Rule {
                                            x_sp: if horizontal { pen } else { x },
                                            y_sp: if horizontal {
                                                sub(baseline, height, *origin)?
                                            } else {
                                                pen
                                            },
                                            width_sp: width,
                                            height_sp: extent,
                                            origin: *origin,
                                        },
                                        *origin,
                                    )?;
                                }
                            }
                        }
                    }
                    pen = add(pen, advance, *origin)?;
                }
                BoxNode::Kern { width, origin, .. } => pen = add(pen, *width, *origin)?,
                BoxNode::MathBoundary {
                    width,
                    after,
                    origin,
                } => {
                    if !horizontal {
                        return Err(fail(*origin, "math boundary in vertical shipped list"));
                    }
                    self.push(
                        ShippedItem::MathBoundary {
                            after: *after,
                            width_sp: *width,
                            x_sp: pen,
                            y_sp: baseline,
                            origin: *origin,
                        },
                        *origin,
                    )?;
                    pen = add(pen, *width, *origin)?;
                }
                BoxNode::Box {
                    value: child,
                    shift,
                    origin,
                } => {
                    let [x, baseline] = coordinates.child(pen, child, *shift, *origin)?;
                    self.walk(child, x, baseline, nesting + 1)?;
                    pen = if horizontal {
                        add(pen, child.width, *origin)?
                    } else {
                        add(baseline, child.depth, *origin)?
                    };
                }
                BoxNode::PdfGraphics { operation, origin } => {
                    let [x_sp, y_sp] = coordinates.at(pen);
                    self.push(
                        ShippedItem::PdfGraphics {
                            operation: operation.map_err(|error| fail(*origin, error.message()))?,
                            x_sp,
                            y_sp,
                            origin: *origin,
                        },
                        *origin,
                    )?;
                }
                BoxNode::Special(value) => {
                    let special =
                        self.page.specials().get(self.special).ok_or_else(|| {
                            fail(value.origin, "shipped special bytes are missing")
                        })?;
                    self.special += 1;
                    self.push(
                        ShippedItem::Special {
                            payload: Rc::clone(&special.payload),
                            x_sp: if horizontal { pen } else { x },
                            y_sp: if horizontal { baseline } else { pen },
                            origin: special.origin,
                        },
                        value.origin,
                    )?;
                }
                BoxNode::Language { value, origin } => {
                    self.push(
                        ShippedItem::Language {
                            language: value.language,
                            left_hyphen_min: value.left_min,
                            right_hyphen_min: value.right_min,
                            x_sp: if horizontal { pen } else { x },
                            y_sp: if horizontal { baseline } else { pen },
                            origin: *origin,
                        },
                        *origin,
                    )?;
                }
                // Actual mark and stream effects were handled during page building/shipout.
                BoxNode::Penalty { .. }
                | BoxNode::Mark { .. }
                | BoxNode::Adjustment { .. }
                | BoxNode::Insertion { .. }
                | BoxNode::DeferredOutput(_) => {}
                BoxNode::Discretionary { .. } => {
                    unreachable!("no-break iterator expands discretionaries")
                }
            }
        }
        Ok(())
    }
}
