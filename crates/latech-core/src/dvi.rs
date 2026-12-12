//! Classic id-2 DVI for positioned source pages. All coordinates remain in scaled points.
use crate::{
    Origin, ScaledTfm, ShippedItem, ShippedLayoutError, ShippedPage, Span, TexFontSnapshot,
    TexFontSource,
};
use std::collections::{BTreeMap, btree_map::Entry};

const ID: u8 = 2;
const SET1: u8 = 128;
const PUT_RULE: u8 = 137;
const BOP: u8 = 139;
const EOP: u8 = 140;
const RIGHT1: u8 = 143;
const DOWN1: u8 = 157;
const FNT_NUM_0: u8 = 171;
const FNT1: u8 = 235;
const XXX1: u8 = 239;
const XXX4: u8 = 242;
const FNT_DEF1: u8 = 243;
const PRE: u8 = 247;
const POST: u8 = 248;
const POST_POST: u8 = 249;

fn error(origin: Origin, message: &'static str) -> ShippedLayoutError {
    ShippedLayoutError { origin, message }
}

struct Font {
    metrics: ScaledTfm,
    definition: Vec<u8>,
}

impl Font {
    fn new(
        snapshot: TexFontSnapshot,
        number: u16,
        origin: Origin,
    ) -> Result<Self, ShippedLayoutError> {
        let TexFontSource::Metric { metrics, .. } = snapshot.source else {
            return Err(error(origin, "classic DVI requires a TFM font"));
        };
        if snapshot.id != number + 1 || snapshot.design_size_sp != metrics.design_size_sp() {
            return Err(error(
                origin,
                "DVI font snapshot does not match the requested font",
            ));
        }
        let name = snapshot.name.as_bytes();
        if name.is_empty()
            || name.len() > 255
            || name
                .iter()
                .any(|b| !(32..=126).contains(b) || matches!(b, b'/' | b'\\'))
        {
            return Err(error(
                origin,
                "DVI requires a printable ASCII font name of 1..255 bytes",
            ));
        }
        let scaled = metrics
            .scaled(snapshot.size_sp)
            .map_err(|_| error(origin, "invalid scaled TFM metrics for DVI"))?;
        let mut definition = Vec::with_capacity(17 + name.len());
        font_number(&mut definition, FNT_DEF1, number);
        definition.extend(metrics.checksum().to_be_bytes());
        definition.extend((scaled.size_sp() as i32).to_be_bytes());
        definition.extend((metrics.design_size_sp() as i32).to_be_bytes());
        // The TeX name is portable. The metric provider's resolved path is host-local.
        definition.extend([0, name.len() as u8]);
        definition.extend(name);
        Ok(Self {
            metrics: scaled,
            definition,
        })
    }
}

fn font_number(bytes: &mut Vec<u8>, opcode: u8, number: u16) {
    if let Ok(short) = u8::try_from(number) {
        bytes.extend([opcode, short]);
    } else {
        bytes.push(opcode + 1);
        bytes.extend(number.to_be_bytes());
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    fonts: BTreeMap<u16, Font>,
}

fn reserve(bytes: &mut Vec<u8>, n: usize, origin: Origin) -> Result<(), ShippedLayoutError> {
    if n > i32::MAX as usize - bytes.len() {
        return Err(error(
            origin,
            "DVI output exceeds the signed file pointer range",
        ));
    }
    bytes
        .try_reserve(n)
        .map_err(|_| error(origin, "could not allocate DVI output"))
}

impl Writer {
    fn units(&mut self, mag: u16) {
        self.bytes.extend(25_400_000_i32.to_be_bytes());
        self.bytes.extend(473_628_672_i32.to_be_bytes());
        self.bytes.extend(i32::from(mag).to_be_bytes());
    }

    fn page(
        &mut self,
        page: &ShippedPage,
        previous: i32,
        font: &mut impl FnMut(u16) -> Option<TexFontSnapshot>,
    ) -> Result<(), ShippedLayoutError> {
        if !page.pdf_marks().is_empty() {
            return Err(error(
                page.origin,
                "DVI output cannot represent PDF links or destinations",
            ));
        }
        reserve(&mut self.bytes, 45, page.origin)?;
        self.bytes.push(BOP);
        for count in page.counts {
            let count = i32::try_from(count)
                .map_err(|_| error(page.origin, "DVI page count register out of range"))?;
            self.bytes.extend(count.to_be_bytes());
        }
        self.bytes.extend(previous.to_be_bytes());
        let mut pen = Pen::default();
        let mut selected = None;
        for item in page.display_list()? {
            match item {
                ShippedItem::Glyph {
                    font: id,
                    character,
                    x_sp,
                    baseline_sp,
                    size_sp,
                    advance_sp,
                    expansion,
                    origin,
                    ..
                } => {
                    if expansion != 0 {
                        return Err(error(
                            origin,
                            "classic DVI export of auto-expanded fonts is not implemented",
                        ));
                    }
                    let code = u8::try_from(character).map_err(|_| {
                        error(origin, "classic DVI requires an eight-bit TFM character")
                    })?;
                    let number = id
                        .checked_sub(1)
                        .ok_or_else(|| error(origin, "DVI cannot select the null font"))?;
                    let face = match self.fonts.entry(number) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let snapshot = font(id)
                                .ok_or_else(|| error(origin, "missing DVI font snapshot"))?;
                            let face = Font::new(snapshot, number, origin)?;
                            reserve(&mut self.bytes, face.definition.len(), origin)?;
                            self.bytes.extend(&face.definition);
                            entry.insert(face)
                        }
                    };
                    if face.metrics.size_sp() != size_sp
                        || face.metrics.glyph(code).map(|g| g.width_sp) != Some(advance_sp)
                    {
                        return Err(error(
                            origin,
                            "DVI character does not match its scaled TFM metrics",
                        ));
                    }
                    reserve(&mut self.bytes, 15, origin)?;
                    pen.position(&mut self.bytes, page, x_sp, baseline_sp, origin)?;
                    if selected != Some(number) {
                        if number < 64 {
                            self.bytes.push(FNT_NUM_0 + number as u8);
                        } else {
                            font_number(&mut self.bytes, FNT1, number);
                        }
                        selected = Some(number);
                    }
                    if code >= 128 {
                        self.bytes.push(SET1);
                    }
                    self.bytes.push(code);
                    pen.x = coordinate(i64::from(pen.x), advance_sp, origin)?;
                }
                ShippedItem::Rule {
                    x_sp,
                    y_sp,
                    width_sp,
                    height_sp,
                    origin,
                } => {
                    reserve(&mut self.bytes, 19, origin)?;
                    let height = i32::try_from(height_sp)
                        .map_err(|_| error(origin, "DVI rule height out of range"))?;
                    let width = i32::try_from(width_sp)
                        .map_err(|_| error(origin, "DVI rule width out of range"))?;
                    // DVI places the reference point at the bottom left of the rule.
                    let bottom = y_sp
                        .checked_add(height_sp)
                        .ok_or_else(|| error(origin, "DVI rule bottom overflow"))?;
                    pen.position(&mut self.bytes, page, x_sp, bottom, origin)?;
                    self.bytes.push(PUT_RULE);
                    self.bytes.extend(height.to_be_bytes());
                    self.bytes.extend(width.to_be_bytes());
                }
                ShippedItem::Special {
                    payload,
                    x_sp,
                    y_sp,
                    origin,
                } => {
                    reserve(&mut self.bytes, 15 + payload.len(), origin)?;
                    pen.position(&mut self.bytes, page, x_sp, y_sp, origin)?;
                    if let Ok(len) = u8::try_from(payload.len()) {
                        self.bytes.extend([XXX1, len]);
                    } else {
                        self.bytes.push(XXX4);
                        self.bytes.extend((payload.len() as i32).to_be_bytes());
                    }
                    self.bytes.extend_from_slice(&payload);
                }
                ShippedItem::MathBoundary { .. } | ShippedItem::Language { .. } => {}
                ShippedItem::Image { origin, .. } => {
                    return Err(error(origin, "classic DVI cannot encode native images"));
                }
                ShippedItem::PdfGraphics { origin, .. } => {
                    return Err(error(
                        origin,
                        "classic DVI cannot encode PDF graphics operations",
                    ));
                }
            }
        }
        reserve(&mut self.bytes, 1, page.origin)?;
        self.bytes.push(EOP);
        Ok(())
    }
}

#[derive(Default)]
struct Pen {
    x: i32,
    y: i32,
}

fn coordinate(offset: i64, point: i64, origin: Origin) -> Result<i32, ShippedLayoutError> {
    i32::try_from(i128::from(offset) + i128::from(point))
        .map_err(|_| error(origin, "DVI coordinate out of range"))
}

impl Pen {
    fn position(
        &mut self,
        bytes: &mut Vec<u8>,
        page: &ShippedPage,
        x: i64,
        y: i64,
        origin: Origin,
    ) -> Result<(), ShippedLayoutError> {
        let x = coordinate(page.hoffset_sp, x, origin)?;
        let y = coordinate(page.voffset_sp, y, origin)?;
        for (opcode, target, pen) in [(RIGHT1, x, &mut self.x), (DOWN1, y, &mut self.y)] {
            if *pen != target {
                let delta = target
                    .checked_sub(*pen)
                    .ok_or_else(|| error(origin, "DVI movement out of range"))?;
                let start = match delta {
                    -128..=127 => 3,
                    -32768..=32767 => 2,
                    -8388608..=8388607 => 1,
                    _ => 0,
                };
                bytes.push(opcode + 3 - start as u8);
                bytes.extend_from_slice(&delta.to_be_bytes()[start..]);
                *pen = target;
            }
        }
        Ok(())
    }
}

/// Write one classic DVI file from a nonempty job's shipped pages. The font
/// resolver is called once per used ID. Specials are preserved as opaque bytes.
pub fn serialize_dvi(
    pages: &[ShippedPage],
    mut font: impl FnMut(u16) -> Option<TexFontSnapshot>,
) -> Result<Vec<u8>, ShippedLayoutError> {
    let Some(first) = pages.first() else {
        return Err(error(
            Origin {
                span: Span { start: 0, end: 0 },
                expansion: None,
            },
            "DVI requires at least one shipped page",
        ));
    };
    let count = u16::try_from(pages.len())
        .map_err(|_| error(first.origin, "DVI page count exceeds 65535"))?;
    let mag = first.magnification().per_thousand();
    let mut out = Writer::default();
    out.bytes.extend([PRE, ID]);
    out.units(mag);
    out.bytes.push(0);
    let mut previous = -1;
    let (mut width, mut height) = (0, 0);
    for page in pages {
        if page.magnification() != first.magnification() {
            return Err(error(
                page.origin,
                "DVI magnification changed between pages",
            ));
        }
        width = width.max(i128::from(page.width_sp) + i128::from(page.hoffset_sp));
        height = height.max(
            i128::from(page.height_sp) + i128::from(page.depth_sp) + i128::from(page.voffset_sp),
        );
        if width > i128::from(i32::MAX) || height > i128::from(i32::MAX) {
            return Err(error(page.origin, "DVI page extent out of range"));
        }
        let bop = out.bytes.len() as i32;
        out.page(page, previous, &mut font)?;
        previous = bop;
    }
    let post = out.bytes.len() as i32;
    reserve(
        &mut out.bytes,
        42 + out
            .fonts
            .values()
            .map(|font| font.definition.len())
            .sum::<usize>(),
        first.origin,
    )?;
    out.bytes.push(POST);
    out.bytes.extend(previous.to_be_bytes());
    out.units(mag);
    out.bytes.extend((height as i32).to_be_bytes());
    out.bytes.extend((width as i32).to_be_bytes());
    // Absolute display-list positions need no DVI push/pop stack.
    out.bytes.extend(0_u16.to_be_bytes());
    out.bytes.extend(count.to_be_bytes());
    for face in out.fonts.values().rev() {
        out.bytes.extend(&face.definition);
    }
    out.bytes.push(POST_POST);
    out.bytes.extend(post.to_be_bytes());
    out.bytes.push(ID);
    let padding = 4 + (4 - out.bytes.len() % 4) % 4;
    out.bytes.extend(std::iter::repeat_n(223, padding));
    Ok(out.bytes)
}
