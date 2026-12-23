//! Positioned source-page contents, without font substitution or special interpretation.
use super::boxes::{BoxKind, BoxNode, GlueKind, NoBreakNodes, TexBox};
use super::leaders::{LeaderBody, positions};
use super::page::{ShipoutEffects, ShippedPage};
use super::pdf_graphics::{PdfColor, PdfGraphicsOperand, PdfGraphicsOperation, PdfLiteral};
use super::{PdfStreamCompression, ShippedSpecial, TexToken};
use crate::pdf_objects::PdfEntries;
use crate::{Origin, SourceImage};
use std::fmt;
use std::rc::Rc;

const MAX_ITEMS: usize = 2_000_000;
pub(super) const MAX_FORM_DEPTH: usize = 32;

// Form operands expand at registration, but printing control sequences
// depends on the escape character and category codes at first shipout.
#[derive(Clone)]
pub(super) struct PendingForm {
    pub(super) value: Rc<TexBox>,
    pub(super) origin: Origin,
    pub(super) attributes: Rc<[TexToken]>,
    pub(super) resources: Rc<[TexToken]>,
}

pub(super) type ShippedForms = std::collections::HashMap<usize, Rc<ShippedForm>>;

/// Space settings at the time the page or form shipped, before deferred
/// forms and later pages can change the switch or the font dimensions.
#[derive(Clone, Debug, Default)]
pub struct PdfInterwordSpaces {
    pub initially_enabled: bool,
    pub minimum_sp: std::collections::BTreeMap<u16, i64>,
}

impl PdfInterwordSpaces {
    pub fn minimum(space_sp: i64, shrink_sp: i64) -> Option<i64> {
        const ONE_BP: i64 = 65_782;
        space_sp
            .checked_sub(shrink_sp)
            .filter(|_| space_sp > ONE_BP)
    }
}

/// One reusable PDF form, with coordinates relative to the captured box's top left.
pub struct ShippedForm {
    pub origin: Origin,
    pub width_sp: i64,
    pub height_sp: i64,
    pub pdf_stream_compression: PdfStreamCompression,
    pub pdf_attributes: Option<PdfEntries>,
    pub pdf_resources: Option<PdfEntries>,
    pub interword_spaces: PdfInterwordSpaces,
    items: Box<[ShippedItem]>,
    nesting: usize,
}

impl fmt::Debug for ShippedForm {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ShippedForm")
            .field("width_sp", &self.width_sp)
            .field("height_sp", &self.height_sp)
            .field("items", &self.items.len())
            .finish()
    }
}

impl ShippedForm {
    pub fn items(&self) -> &[ShippedItem] {
        &self.items
    }

    pub(super) fn from_box(
        form: &PendingForm,
        effects: ShipoutEffects,
        forms: &ShippedForms,
        pdf_stream_compression: PdfStreamCompression,
        pdf_attributes: Option<PdfEntries>,
        pdf_resources: Option<PdfEntries>,
    ) -> Result<Self, ShippedLayoutError> {
        let value = &form.value;
        let items = Walker::layout(
            value,
            &effects.specials,
            &effects.colors,
            &effects.deferred_literals,
            forms,
            PdfColor::default(),
            0,
        )?;
        // A form can also refer to another form that has already shipped.
        let mut nesting = 1;
        for item in &items {
            if let ShippedItem::Image {
                image: SourceImage::Form(form),
                ..
            } = item
            {
                nesting = nesting.max(form.nesting + 1);
            }
        }
        if nesting > MAX_FORM_DEPTH {
            return Err(fail(value.origin, "PDF form nesting limit exceeded"));
        }
        Ok(Self {
            origin: form.origin,
            width_sp: value.width,
            height_sp: add(value.height, value.depth, value.origin)?,
            pdf_stream_compression,
            pdf_attributes,
            pdf_resources,
            interword_spaces: effects.interword_spaces,
            items: items.into_boxed_slice(),
            nesting,
        })
    }
}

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
        /// Packed width, including any horizontal expansion.
        advance_sp: i64,
        /// Signed horizontal expansion in thousandths of the original width.
        expansion: i16,
        /// Logical characters and physical origins for a ligature or math substitution.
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
        self.display_list_sized(0)
    }

    /// The same list with room for an expected number of items. Neighboring
    /// pages have similar lengths, which spares growing each list in steps.
    pub fn display_list_sized(
        &self,
        expected: usize,
    ) -> Result<Vec<ShippedItem>, ShippedLayoutError> {
        Walker::layout(
            &self.value,
            self.specials(),
            &self.colors,
            &self.deferred_literals,
            &self.forms,
            self.initial_color.clone(),
            expected,
        )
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
    forms: &'a ShippedForms,
    specials: &'a [ShippedSpecial],
    items: Vec<ShippedItem>,
    special: usize,
    colors: std::slice::Iter<'a, PdfColor>,
    deferred_literals: std::slice::Iter<'a, PdfLiteral>,
    work: usize,
}
impl Walker<'_> {
    fn layout(
        value: &TexBox,
        specials: &[ShippedSpecial],
        colors: &[PdfColor],
        deferred_literals: &[PdfLiteral],
        forms: &ShippedForms,
        initial_color: PdfColor,
        expected: usize,
    ) -> Result<Vec<ShippedItem>, ShippedLayoutError> {
        // The room is only a guess. Without it the list grows as usual.
        let mut items = Vec::new();
        let _ = items.try_reserve_exact(expected.min(MAX_ITEMS));
        let mut walker = Walker {
            forms,
            specials,
            items,
            special: 0,
            colors: colors.iter(),
            deferred_literals: deferred_literals.iter(),
            work: 0,
        };
        if initial_color != PdfColor::default() {
            walker.push(
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::Color(initial_color),
                    x_sp: 0,
                    y_sp: 0,
                    origin: value.origin,
                },
                value.origin,
            )?;
        }
        walker.walk(value, 0, value.height, 0)?;
        if walker.colors.len() != 0 {
            return Err(fail(
                value.origin,
                "shipped PDF color list does not match box contents",
            ));
        }
        if walker.deferred_literals.len() != 0 {
            return Err(fail(
                value.origin,
                "shipped PDF literal list does not match box contents",
            ));
        }
        if walker.special != specials.len() {
            return Err(fail(
                value.origin,
                "shipped special list does not match box contents",
            ));
        }
        Ok(walker.items)
    }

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
                    let components = if let Some(source) = glyph.source_components() {
                        let mut parts = Vec::new();
                        parts.try_reserve_exact(source.len()).map_err(|_| {
                            fail(glyph.origin, "could not allocate shipped glyph components")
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
                            expansion: glyph.expansion,
                            components,
                            origin: glyph.origin,
                        },
                        glyph.origin,
                    )?;
                    pen = add(pen, glyph.width, glyph.origin)?;
                }
                BoxNode::Image { image, origin } => {
                    let extent = image.extent();
                    if image.is_form() || (image.width > 0 && extent > 0) {
                        self.push(
                            ShippedItem::Image {
                                image: image
                                    .shipped(self.forms)
                                    .ok_or_else(|| fail(*origin, "PDF form has not shipped"))?,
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
                BoxNode::Glue { spec, kind, origin } => {
                    let advance = value.glue_set.advance(*spec, &mut total, &mut rounded);
                    if let GlueKind::Leaders(leaders) = kind {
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
                    ..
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
                    let operation = match operation {
                        PdfGraphicsOperand::Scanning => {
                            return Err(fail(
                                *origin,
                                "unfinished PDF graphics operand at shipout",
                            ));
                        }
                        PdfGraphicsOperand::Direct(result) => result
                            .clone()
                            .map_err(|error| fail(*origin, error.message()))?,
                        PdfGraphicsOperand::ShipoutLiteral { .. } => {
                            let literal = self
                                .deferred_literals
                                .next()
                                .ok_or_else(|| fail(*origin, "shipped PDF literal is missing"))?;
                            PdfGraphicsOperation::Literal(literal.clone())
                        }
                        PdfGraphicsOperand::Color(_) => {
                            let color = self
                                .colors
                                .next()
                                .ok_or_else(|| fail(*origin, "shipped PDF color is missing"))?;
                            if *color == PdfColor::default() {
                                continue;
                            }
                            PdfGraphicsOperation::Color(color.clone())
                        }
                    };
                    self.push(
                        ShippedItem::PdfGraphics {
                            operation,
                            x_sp,
                            y_sp,
                            origin: *origin,
                        },
                        *origin,
                    )?;
                }
                BoxNode::Special(value) => {
                    let special = self
                        .specials
                        .get(self.special)
                        .ok_or_else(|| fail(value.origin, "shipped special bytes are missing"))?;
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
                // Marks, PDF references, links and stream effects were resolved at shipout.
                BoxNode::Penalty { .. }
                | BoxNode::Mark { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::PdfSavePos { .. }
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
