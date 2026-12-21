//! Dependency-free PDF serialization for laid-out pages.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
};

use latech_core::{
    Document, Font, FontOutlineFormat, Line, PdfObjectCompression, PdfStreamCompression,
    PdfVersion, TextRun,
};

const MAX_CIDS: usize = 65_534;
const MAX_PAGE_POINTS: f32 = 14_400.0;

macro_rules! put {
    ($target:expr, $($arg:tt)*) => {
        write!($target, $($arg)*).expect("writing to a Vec cannot fail")
    };
}

fn decimal_digits(mut value: u64, buffer: &mut [u8; 20]) -> &[u8] {
    let mut cursor = buffer.len();
    loop {
        cursor -= 1;
        buffer[cursor] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &buffer[cursor..];
        }
    }
}

fn format_fixed<const P: usize>(value: f64, out: &mut [u8; 40]) -> Option<usize> {
    if P > 8 || !value.is_finite() || value.abs() >= 1e15 {
        return None;
    }
    let bits = value.to_bits();
    let negative = bits >> 63 != 0;
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent2) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), exponent - 1023 - 52)
    };
    const POW5: [u128; 9] = [1, 5, 25, 125, 625, 3_125, 15_625, 78_125, 390_625];
    const POW10: [u128; 9] = [
        1,
        10,
        100,
        1_000,
        10_000,
        100_000,
        1_000_000,
        10_000_000,
        100_000_000,
    ];
    let scaled = u128::from(mantissa) * POW5[P];
    let shift = exponent2 + P as i32;
    let digits = if shift >= 0 {
        if shift >= 128 {
            return None;
        }
        scaled << shift
    } else {
        let k = (-shift) as u32;
        if k >= 128 {
            0
        } else {
            let quotient = scaled >> k;
            let remainder = scaled & ((1_u128 << k) - 1);
            let half = 1_u128 << (k - 1);
            if remainder > half || (remainder == half && quotient & 1 != 0) {
                quotient + 1
            } else {
                quotient
            }
        }
    };
    let scale = POW10[P];
    let integer = (digits / scale) as u64;
    let mut fractional = (digits % scale) as u32;
    let mut pos = 0_usize;
    if negative {
        out[pos] = b'-';
        pos += 1;
    }
    let mut buffer = [0; 20];
    let whole = decimal_digits(integer, &mut buffer);
    out[pos..pos + whole.len()].copy_from_slice(whole);
    pos += whole.len();
    out[pos] = b'.';
    pos += 1;
    let end = pos + P;
    let mut cursor = end;
    for _ in 0..P {
        cursor -= 1;
        out[cursor] = b'0' + (fractional % 10) as u8;
        fractional /= 10;
    }
    Some(end)
}

#[inline]
fn push_fixed<const P: usize>(out: &mut Vec<u8>, value: f64) {
    let mut buffer = [0_u8; 40];
    if let Some(length) = format_fixed::<P>(value, &mut buffer) {
        out.extend_from_slice(&buffer[..length]);
    } else {
        let _ = write!(out, "{:.*}", P, value);
    }
}

mod cff;
mod dvips;
mod execution;
mod paint;
mod pdfmark;
mod postscript;
mod raster;
mod source;
mod source_graphics;
mod source_images;
mod source_objects;
mod truetype;
pub use dvips::{DvipsBackend, MAX_DVIPS_RESOURCE_BYTES, SourceBackendResources};
pub use execution::{SourceExecution, SourcePasses, SourceRenderData, execute_source};
pub use paint::{
    IndexedPdfResource, PdfResource, SourceBackend, SourcePaint, SourcePaintError,
    SourcePaintOptions, paint_source,
};
pub use source::{
    SourceGlyphMapping, SourcePaintGlyph, SourcePaintImage, SourcePaintPage, SourcePaintRule,
    SourcePdfOptions, SourcePdfPages, SourceSpecial, SourceSpecialHandler, SourceType1Font,
    render_source, render_source_with_specials,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum GlyphText {
    Char(char),
    Ligature(Box<str>),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GlyphKey {
    text: Option<GlyphText>,
    glyph_id: u16,
}

struct CodedGlyph {
    code: u16,
    advance: u16,
}

struct GlyphCodes {
    plain: BTreeMap<char, u16>,
    ascii_plain: [u16; 128],
    positioned: BTreeMap<GlyphKey, CodedGlyph>,
    actual_text: bool,
}

impl GlyphCodes {
    #[inline]
    fn plain_code(&self, character: char) -> u16 {
        let code = character as u32;
        if code < 128 {
            let entry = self.ascii_plain[code as usize];
            if entry != 0 {
                return entry;
            }
        }
        self.plain[&character]
    }

    fn collect(document: &Document<'_>, font: &Font<'_>) -> Result<Self, String> {
        let mut keys = BTreeSet::new();
        let mut plain_glyphs = BTreeMap::new();
        let mut ascii_seen = [false; 128];
        for page in &document.pages {
            for line in &page.lines {
                if !line.positioned && line.runs.is_empty() {
                    collect_plain_glyphs(
                        &line.text,
                        font,
                        &mut plain_glyphs,
                        &mut ascii_seen,
                        &mut keys,
                    )?;
                    continue;
                }
                for cluster in glyph_clusters(line) {
                    let text = &line.text[cluster[0].range.start..cluster[0].range.end];
                    if cluster[0].glyph_id.is_none() {
                        collect_plain_glyphs(
                            text,
                            font,
                            &mut plain_glyphs,
                            &mut ascii_seen,
                            &mut keys,
                        )?;
                        continue;
                    }
                    if cluster.len() == 1 && text.chars().count() > 1 {
                        let glyph_id = cluster[0].glyph_id.expect("positioned glyph cluster");
                        insert_glyph_key(
                            &mut keys,
                            GlyphKey {
                                text: Some(GlyphText::Ligature(text.into())),
                                glyph_id,
                            },
                        )?;
                        continue;
                    }
                    let character = text.chars().next().expect("validated positioned character");
                    for (index, run) in cluster.iter().enumerate() {
                        let glyph_id = run.glyph_id.expect("positioned glyph cluster");
                        insert_glyph_key(
                            &mut keys,
                            GlyphKey {
                                text: (index == 0).then_some(GlyphText::Char(character)),
                                glyph_id,
                            },
                        )?;
                    }
                }
            }
        }

        let mut validated = BTreeSet::new();
        let mut logical_glyphs = BTreeSet::new();
        let mut logical_count = 0;
        let mut positioned = BTreeMap::new();
        for (index, key) in keys.into_iter().enumerate() {
            let glyph = font
                .glyph_by_id(key.glyph_id)
                .filter(|glyph| glyph.id != 0)
                .ok_or_else(|| format!("invalid PDF glyph identifier {}", key.glyph_id))?;
            if validated.insert(glyph.id) {
                font.outline(glyph.id)
                    .map_err(|error| format!("font outline for glyph {}: {error}", glyph.id))?;
            }
            if key.text.is_some() {
                let _ = logical_glyphs.insert(glyph.id);
                logical_count += 1;
            }
            positioned.insert(
                key,
                CodedGlyph {
                    code: u16::try_from(index + 1).expect("glyph code limit checked"),
                    advance: glyph.advance,
                },
            );
        }
        let plain: BTreeMap<char, u16> = plain_glyphs
            .into_iter()
            .map(|(character, glyph_id)| {
                let code = positioned[&GlyphKey {
                    text: Some(GlyphText::Char(character)),
                    glyph_id,
                }]
                    .code;
                (character, code)
            })
            .collect();
        let mut ascii_plain = [0_u16; 128];
        for (&character, &code) in &plain {
            let index = character as u32;
            if index < 128 {
                ascii_plain[index as usize] = code;
            }
        }

        // Some readers cache ToUnicode by CFF CID. Preserve logical text when
        // distinct text codes select one CID.
        let actual_text = font.outline_format() == FontOutlineFormat::Cff1
            && logical_count != logical_glyphs.len();
        Ok(Self {
            plain,
            ascii_plain,
            positioned,
            actual_text,
        })
    }
}

fn glyph_clusters(line: &Line) -> impl Iterator<Item = &[TextRun]> {
    line.runs
        .chunk_by(|a, b| a.glyph_id.is_some() && b.glyph_id.is_some() && a.range == b.range)
}

fn insert_glyph_key(keys: &mut BTreeSet<GlyphKey>, key: GlyphKey) -> Result<(), String> {
    keys.insert(key);
    if keys.len() > MAX_CIDS {
        return Err("document uses more than 65534 distinct glyph codes".into());
    }
    Ok(())
}

fn collect_plain_glyphs(
    text: &str,
    font: &Font<'_>,
    plain: &mut BTreeMap<char, u16>,
    ascii_seen: &mut [bool; 128],
    keys: &mut BTreeSet<GlyphKey>,
) -> Result<(), String> {
    for character in text.chars() {
        let code = character as u32;
        if code < 128 {
            let seen = &mut ascii_seen[code as usize];
            if *seen {
                continue;
            }
            *seen = true;
        } else if plain.contains_key(&character) {
            continue;
        }
        let glyph = font
            .glyph(character)
            .ok_or_else(|| format!("font has no glyph for U+{:04X}", character as u32))?;
        insert_glyph_key(
            keys,
            GlyphKey {
                text: Some(GlyphText::Char(character)),
                glyph_id: glyph.id,
            },
        )?;
        plain.insert(character, glyph.id);
    }
    Ok(())
}

/// Serialize laid-out pages with the static TrueType or OpenType CFF1 font.
/// Text codes retain the logical character and select the physical glyph.
pub fn render(document: &Document<'_>, font: &Font<'_>) -> Result<Vec<u8>, String> {
    if !document.matches_paint_font(font) {
        return Err("PDF paint font differs from the document layout font".into());
    }
    validate_document(document)?;
    let units = font.units_per_em();
    let codes = GlyphCodes::collect(document, font)?;

    let page_count = document.pages.len();
    if page_count > (u32::MAX as usize - 8) / 2 {
        return Err("too many pages for PDF object numbering".into());
    }
    let mut pdf = Pdf::new(&PdfSettings::default());
    pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    let mut pages = Vec::new();
    put!(pages, "<< /Type /Pages /Count {} /Kids [", page_count);
    for index in 0..page_count {
        put!(pages, " {} 0 R", 9 + index * 2);
    }
    pages.extend_from_slice(b" ] >>\n");
    pdf.object(2, &pages);

    if font.outline_format() == FontOutlineFormat::Cff1 {
        cff::write_font(&mut pdf, font, &codes.positioned)?;
    } else {
        let embedded =
            truetype::Program::for_document(font, codes.positioned.keys().map(|key| key.glyph_id))?;
        let name = pdf_name(embedded.name());
        let mut type0 = Vec::new();
        put!(
            type0,
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [4 0 R] /ToUnicode 8 0 R >>\n"
        );
        pdf.object(3, &type0);

        let mut cidfont = Vec::new();
        put!(
            cidfont,
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 5 0 R /DW 1000 /CIDToGIDMap 7 0 R /W ["
        );
        if !codes.positioned.is_empty() {
            cidfont.extend_from_slice(b" 1 [");
            for glyph in codes.positioned.values() {
                cidfont.push(b' ');
                push_fixed::<8>(
                    &mut cidfont,
                    f64::from(glyph.advance) * 1000.0 / f64::from(units),
                );
            }
            cidfont.extend_from_slice(b" ]");
        }
        cidfont.extend_from_slice(b" ] >>\n");
        pdf.object(4, &cidfont);

        let bbox = embedded.bbox().unwrap_or_else(|| font.bbox());
        let scaled = |value: i16| f64::from(value) * 1000.0 / f64::from(units);
        let italic = font.italic_angle();
        if !italic.is_finite() {
            return Err("font has a nonfinite italic angle".into());
        }
        let mut descriptor = Vec::new();
        let flags = if italic == 0.0 { 32 } else { 32 | 64 };
        descriptor.extend_from_slice(b"<< /Type /FontDescriptor /FontName /");
        descriptor.extend_from_slice(name.as_bytes());
        put!(descriptor, " /Flags {flags} /FontBBox [");
        for (index, &value) in bbox.iter().enumerate() {
            if index != 0 {
                descriptor.push(b' ');
            }
            push_fixed::<5>(&mut descriptor, scaled(value));
        }
        descriptor.extend_from_slice(b"] /ItalicAngle ");
        push_fixed::<5>(&mut descriptor, f64::from(italic));
        descriptor.extend_from_slice(b" /Ascent ");
        push_fixed::<5>(&mut descriptor, scaled(font.ascender()));
        descriptor.extend_from_slice(b" /Descent ");
        push_fixed::<5>(&mut descriptor, scaled(font.descender()));
        descriptor.extend_from_slice(b" /CapHeight ");
        push_fixed::<5>(&mut descriptor, scaled(font.cap_height()));
        descriptor.extend_from_slice(b" /StemV 80 /FontFile2 6 0 R >>\n");
        pdf.object(5, &descriptor);
        pdf.stream(6, embedded.data(), Some(embedded.data().len()));

        let mut cid_to_gid = Vec::with_capacity((codes.positioned.len() + 1) * 2);
        cid_to_gid.extend_from_slice(&[0, 0]);
        for key in codes.positioned.keys() {
            cid_to_gid.extend_from_slice(&embedded.glyph_id(key.glyph_id).to_be_bytes());
        }
        pdf.stream(7, &cid_to_gid, None);
    }
    pdf.stream(8, &unicode_cmap(&codes.positioned), None);

    for (index, page) in document.pages.iter().enumerate() {
        let page_id = 9 + index * 2;
        let content_id = page_id + 1;
        let mut page_object = Vec::new();
        page_object.extend_from_slice(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ");
        push_fixed::<5>(&mut page_object, f64::from(document.page_width));
        page_object.push(b' ');
        push_fixed::<5>(&mut page_object, f64::from(document.page_height));
        put!(
            page_object,
            "] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>\n"
        );
        pdf.object(
            u32::try_from(page_id).expect("page count checked"),
            &page_object,
        );

        let mut content = Vec::new();
        for rule in &page.rules {
            paint_rule(&mut content, rule, rule.x, rule.y);
        }
        for line in &page.lines {
            if line.positioned || !line.runs.is_empty() {
                paint_positioned_line(&mut content, line, &codes);
                for rule in &line.rules {
                    paint_rule(&mut content, rule, line.x + rule.x, line.y + rule.y);
                }
                continue;
            }
            content.extend_from_slice(b"BT /F1 ");
            push_fixed::<5>(&mut content, f64::from(document.font_size));
            content.extend_from_slice(b" Tf 1 0 0 1 ");
            push_fixed::<5>(&mut content, f64::from(line.x));
            content.push(b' ');
            push_fixed::<5>(&mut content, f64::from(line.y));
            content.extend_from_slice(b" Tm ");
            if codes.actual_text {
                actual_text_show(
                    &mut content,
                    &line.text,
                    |ch| codes.plain_code(ch),
                    line.extra_space,
                    document.font_size,
                );
                content.extend_from_slice(b"ET\n");
                continue;
            }
            if line.extra_space == 0.0 || !line.text.contains(' ') {
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, codes.plain_code(ch));
                }
                content.extend_from_slice(b"> Tj ET\n");
            } else {
                let mut shift_buffer = [0_u8; 40];
                let shift_length = format_fixed::<8>(
                    -f64::from(line.extra_space) * 1000.0 / f64::from(document.font_size),
                    &mut shift_buffer,
                )
                .expect("validated spacing formats as fixed decimal");
                content.push(b'[');
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, codes.plain_code(ch));
                    if ch == ' ' {
                        // TJ displacements are in thousandths of text space; negative moves right.
                        content.extend_from_slice(b"> ");
                        content.extend_from_slice(&shift_buffer[..shift_length]);
                        content.extend_from_slice(b" <");
                    }
                }
                content.extend_from_slice(b">] TJ ET\n");
            }
        }
        pdf.stream(
            u32::try_from(content_id).expect("page count checked"),
            &content,
            None,
        );
    }
    pdf.finish()
}

fn paint_positioned_line(out: &mut Vec<u8>, line: &Line, codes: &GlyphCodes) {
    for cluster in glyph_clusters(line) {
        let text = &line.text[cluster[0].range.start..cluster[0].range.end];
        let assembled = cluster.len() > 1;
        let ligature =
            cluster.len() == 1 && cluster[0].glyph_id.is_some() && text.chars().count() > 1;
        let scope_actual_text = assembled || (ligature && codes.actual_text);
        if scope_actual_text {
            begin_actual_text(out, text);
            out.push(b'\n');
        }
        for (index, run) in cluster.iter().enumerate() {
            out.extend_from_slice(b"q ");
            if let Some(color) = run.color {
                paint_color(out, color, run.bold);
            }
            push_fixed::<5>(out, f64::from(run.size * 0.025));
            out.extend_from_slice(b" w BT /F1 ");
            push_fixed::<5>(out, f64::from(run.size));
            out.extend_from_slice(b" Tf ");
            out.push(if run.bold { b'2' } else { b'0' });
            out.extend_from_slice(b" Tr ");
            push_fixed::<5>(out, f64::from(run.x_scale));
            out.extend_from_slice(b" 0 ");
            push_fixed::<5>(
                out,
                f64::from(if run.italic { 0.2 * run.x_scale } else { 0.0 }),
            );
            out.push(b' ');
            push_fixed::<5>(out, f64::from(run.y_scale));
            out.push(b' ');
            push_fixed::<5>(out, f64::from(line.x + run.x));
            out.push(b' ');
            push_fixed::<5>(out, f64::from(line.y + run.y));
            out.extend_from_slice(b" Tm ");
            let positioned_code = run.glyph_id.map(|glyph_id| {
                let key = GlyphKey {
                    text: if index == 0 {
                        if ligature {
                            Some(GlyphText::Ligature(text.into()))
                        } else {
                            text.chars().next().map(GlyphText::Char)
                        }
                    } else {
                        None
                    },
                    glyph_id,
                };
                codes.positioned[&key].code
            });
            if ligature {
                out.extend_from_slice(b"[<");
                hex_u16(out, positioned_code.expect("validated ligature code"));
                out.extend_from_slice(b">] TJ ");
            } else {
                let code = |ch| positioned_code.unwrap_or_else(|| codes.plain_code(ch));
                if codes.actual_text && !scope_actual_text {
                    actual_text_show(out, text, code, line.extra_space, run.size);
                } else {
                    let mut shift_buffer = [0_u8; 40];
                    let shift_length = (line.extra_space > 0.0 && text.contains(' ')).then(|| {
                        format_fixed::<8>(
                            -f64::from(line.extra_space) * 1000.0 / f64::from(run.size),
                            &mut shift_buffer,
                        )
                        .expect("validated spacing formats as fixed decimal")
                    });
                    out.extend_from_slice(b"[<");
                    for ch in text.chars() {
                        hex_u16(out, code(ch));
                        if ch == ' ' && line.extra_space > 0.0 {
                            out.extend_from_slice(b"> ");
                            out.extend_from_slice(
                                &shift_buffer[..shift_length.expect("space shift")],
                            );
                            out.extend_from_slice(b" <");
                        }
                    }
                    out.extend_from_slice(b">] TJ ");
                }
            }
            out.extend_from_slice(b"ET Q\n");
        }
        if scope_actual_text {
            out.extend_from_slice(b"EMC\n");
        }
    }
}

fn begin_actual_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(b"/Span << /ActualText <FEFF");
    for unit in text.encode_utf16() {
        hex_u16(out, unit);
    }
    out.extend_from_slice(b"> >> BDC");
}

fn actual_text_show(
    out: &mut Vec<u8>,
    text: &str,
    code: impl Fn(char) -> u16,
    extra_space: f32,
    size: f32,
) {
    let mut shift_buffer = [0_u8; 40];
    let shift_length = (extra_space > 0.0 && text.contains(' ')).then(|| {
        format_fixed::<8>(
            -f64::from(extra_space) * 1000.0 / f64::from(size),
            &mut shift_buffer,
        )
        .expect("validated spacing formats as fixed decimal")
    });
    let mut remaining = text;
    while !remaining.is_empty() {
        // Even supplementary scalars stay below PDF's 65535-byte string limit.
        let end = remaining
            .char_indices()
            .nth(8192)
            .map_or(remaining.len(), |(offset, _)| offset);
        let chunk = &remaining[..end];
        begin_actual_text(out, chunk);
        out.extend_from_slice(b" [<");
        for ch in chunk.chars() {
            hex_u16(out, code(ch));
            if ch == ' ' && extra_space > 0.0 {
                out.extend_from_slice(b"> ");
                out.extend_from_slice(&shift_buffer[..shift_length.expect("space shift")]);
                out.extend_from_slice(b" <");
            }
        }
        out.extend_from_slice(b">] TJ EMC ");
        remaining = &remaining[end..];
    }
}

fn paint_color(content: &mut Vec<u8>, color: latech_core::RgbColor, stroke: bool) {
    let [red, green, blue] = color.channels().map(|channel| f64::from(channel) / 255.0);
    let paint_rgb = |content: &mut Vec<u8>, operator: &[u8]| {
        push_fixed::<8>(content, red);
        content.push(b' ');
        push_fixed::<8>(content, green);
        content.push(b' ');
        push_fixed::<8>(content, blue);
        content.extend_from_slice(operator);
    };
    paint_rgb(content, b" rg ");
    if stroke {
        paint_rgb(content, b" RG ");
    }
}

fn paint_rule(content: &mut Vec<u8>, rule: &latech_core::Rule, x: f32, y: f32) {
    if let Some(color) = rule.color {
        content.extend_from_slice(b"q ");
        paint_color(content, color, false);
    }
    push_fixed::<5>(content, f64::from(x));
    content.push(b' ');
    push_fixed::<5>(content, f64::from(y));
    content.push(b' ');
    push_fixed::<5>(content, f64::from(rule.width));
    content.push(b' ');
    push_fixed::<5>(content, f64::from(rule.height));
    content.extend_from_slice(b" re f\n");
    if rule.color.is_some() {
        content.extend_from_slice(b"Q\n");
    }
}

fn validate_document(document: &Document<'_>) -> Result<(), String> {
    if !document.page_width.is_finite()
        || !document.page_height.is_finite()
        || document.page_width <= 0.0
        || document.page_height <= 0.0
        || document.page_width > MAX_PAGE_POINTS
        || document.page_height > MAX_PAGE_POINTS
    {
        return Err("page dimensions must be finite and within 0..14400 points".into());
    }
    if !document.font_size.is_finite()
        || document.font_size < 0.01
        || document.font_size > MAX_PAGE_POINTS
    {
        return Err("font size must be finite and within 0.01..14400 points".into());
    }
    for page in &document.pages {
        for rule in &page.rules {
            validate_rule(rule)?;
        }
        for line in &page.lines {
            if !line.x.is_finite()
                || !line.y.is_finite()
                || !line.extra_space.is_finite()
                || line.extra_space < 0.0
                || line.extra_space > document.page_width
                || line.x.abs() > MAX_PAGE_POINTS * 2.0
                || line.y.abs() > MAX_PAGE_POINTS * 2.0
            {
                return Err("line geometry must be finite and within PDF page limits".into());
            }
            for run in &line.runs {
                let Some(text) = line.text.get(run.range.start..run.range.end) else {
                    return Err("invalid positioned text run".into());
                };
                if run.glyph_id.is_some() {
                    let characters = text.chars().count();
                    if characters == 0
                        || (characters > 1
                            && line
                                .runs
                                .iter()
                                .filter(|other| {
                                    other.glyph_id.is_some() && other.range == run.range
                                })
                                .count()
                                != 1)
                    {
                        return Err("invalid positioned text run".into());
                    }
                }
                if !run.x.is_finite()
                    || !run.y.is_finite()
                    || !run.size.is_finite()
                    || !run.x_scale.is_finite()
                    || !run.y_scale.is_finite()
                    || run.x_scale <= 0.0
                    || run.y_scale <= 0.0
                    || run.x_scale > 1000.0
                    || run.y_scale > 1000.0
                    || run.size < 0.01
                    || run.size > MAX_PAGE_POINTS
                {
                    return Err("invalid positioned text run".into());
                }
            }
            for rule in &line.rules {
                validate_rule(rule)?;
            }
        }
    }
    Ok(())
}

fn validate_rule(rule: &latech_core::Rule) -> Result<(), String> {
    if [rule.x, rule.y, rule.width, rule.height]
        .iter()
        .any(|value| !value.is_finite() || value.abs() > MAX_PAGE_POINTS * 2.0)
        || rule.width < 0.0
        || rule.height < 0.0
    {
        return Err("invalid drawing rule".into());
    }
    Ok(())
}

fn write_utf16_scalar(out: &mut Vec<u8>, ch: char) {
    let cp = ch as u32;
    if cp <= 0xFFFF {
        hex_u16(out, cp as u16);
    } else {
        let value = cp - 0x10000;
        hex_u16(out, 0xD800 | ((value >> 10) as u16));
        hex_u16(out, 0xDC00 | ((value & 0x3FF) as u16));
    }
}

fn unicode_cmap(codes: &BTreeMap<GlyphKey, CodedGlyph>) -> Vec<u8> {
    let mut out = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /LatechToUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n".to_vec();
    let entries = codes
        .iter()
        .filter_map(|(key, glyph)| key.text.as_ref().map(|text| (text, glyph.code)))
        .collect::<Vec<_>>();
    for chunk in entries.chunks(100) {
        put!(out, "{} beginbfchar\n", chunk.len());
        for (text, cid) in chunk {
            out.push(b'<');
            hex_u16(&mut out, *cid);
            out.extend_from_slice(b"> <");
            match text {
                GlyphText::Char(ch) => write_utf16_scalar(&mut out, *ch),
                GlyphText::Ligature(sequence) => {
                    for ch in sequence.chars() {
                        write_utf16_scalar(&mut out, ch);
                    }
                }
            }
            out.extend_from_slice(b">\n");
        }
        out.extend_from_slice(b"endbfchar\n");
    }
    out.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn hex_u16(out: &mut Vec<u8>, value: u16) {
    out.push(HEX[(value >> 12) as usize]);
    out.push(HEX[((value >> 8) & 15) as usize]);
    out.push(HEX[((value >> 4) & 15) as usize]);
    out.push(HEX[(value & 15) as usize]);
}

fn pdf_name(name: &str) -> String {
    pdf_name_bytes(name.as_bytes())
}

fn pdf_name_bytes(name: &[u8]) -> String {
    let mut out = Vec::with_capacity(name.len());
    push_pdf_name(&mut out, name);
    String::from_utf8(out).expect("PDF names contain only ASCII")
}

fn push_pdf_name(out: &mut Vec<u8>, name: &[u8]) {
    if name.is_empty() {
        out.extend_from_slice(b"LatechFont");
        return;
    }
    for &byte in name {
        if (b'!'..=b'~').contains(&byte) && !b"#%()/<>[]{}".contains(&byte) {
            out.push(byte);
        } else {
            out.extend_from_slice(&[b'#', HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
        }
    }
}

const OBJECTS_PER_STREAM: usize = 100;

#[derive(Default)]
struct PdfSettings {
    catalog: Option<Box<latech_core::pdf_catalog::PdfCatalog>>,
    pages_attr: Option<latech_core::pdf_objects::PdfEntries>,
    info: Option<Box<latech_core::PdfInfo>>,
    trailer_id: latech_core::PdfTrailerId,
    suppress_ptex_info: i64,
    outlines: Vec<latech_core::PdfOutline>,
    objects: source_objects::SourceObjects,
    pk_resolution: u16,
    to_unicode: paint::ToUnicode,
    no_builtin_to_unicode: BTreeSet<u16>,
    version: Option<PdfVersion>,
    object_compression: PdfObjectCompression,
    final_compression: PdfStreamCompression,
}

struct PackedObject {
    number: u32,
    body: Vec<u8>,
    compression: PdfStreamCompression,
}

#[derive(Clone, Copy)]
enum Location {
    Free,
    File(usize),
    Packed(usize),
}

struct Pdf {
    version: PdfVersion,
    exact_version: bool,
    bytes: Vec<u8>,
    object_compression: PdfObjectCompression,
    final_compression: PdfStreamCompression,
    trailer_id: latech_core::PdfTrailerId,
    locations: Vec<Location>,
    packed: Vec<PackedObject>,
}

impl Pdf {
    fn new(settings: &PdfSettings) -> Self {
        Self {
            version: settings.version.unwrap_or(PdfVersion::V1_7),
            exact_version: settings.version.is_some(),
            bytes: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            object_compression: settings.object_compression,
            final_compression: settings.final_compression,
            trailer_id: settings.trailer_id.clone(),
            locations: vec![Location::Free],
            packed: Vec::new(),
        }
    }

    fn require_version(&mut self, version: PdfVersion, feature: &str) -> Result<(), String> {
        if self.exact_version && version > self.version {
            return Err(format!(
                "{feature} requires PDF {version}. \\pdfminorversion selected PDF {}",
                self.version
            ));
        }
        self.version = self.version.max(version);
        Ok(())
    }

    fn register(&mut self, number: u32, location: Location) {
        assert_eq!(
            self.locations.len(),
            number as usize,
            "PDF objects must be sequential"
        );
        self.locations.push(location);
    }

    fn object(&mut self, number: u32, body: &[u8]) {
        self.object_at_level(number, body, PdfObjectCompression::Native);
    }

    fn object_at_level(&mut self, number: u32, body: &[u8], level: PdfObjectCompression) {
        self.write_object(number, body, level, self.final_compression);
    }

    fn write_object(
        &mut self,
        number: u32,
        body: &[u8],
        level: PdfObjectCompression,
        compression: PdfStreamCompression,
    ) {
        if self.object_compression >= level {
            self.register(number, Location::Packed(self.packed.len()));
            self.packed.push(PackedObject {
                number,
                body: body.to_vec(),
                compression,
            });
            return;
        }
        self.direct_object(number, body);
    }

    fn begin_object(&mut self, number: u32) {
        self.register(number, Location::File(self.bytes.len()));
        self.bytes
            .extend_from_slice(decimal_digits(u64::from(number), &mut [0; 20]));
        self.bytes.extend_from_slice(b" 0 obj\n");
    }

    fn direct_object(&mut self, number: u32, body: &[u8]) {
        self.begin_object(number);
        self.bytes.extend_from_slice(body);
        self.bytes.extend_from_slice(b"endobj\n");
    }

    fn stream(&mut self, number: u32, bytes: &[u8], length1: Option<usize>) {
        self.stream_with_entries(number, bytes, length1, b"");
    }

    // Imported streams and JPEGs retain their original payloads and filters.
    fn generated_stream(
        &mut self,
        number: u32,
        bytes: &[u8],
        length1: Option<usize>,
        entries: &[u8],
        compression: PdfStreamCompression,
    ) -> Result<(), String> {
        if let Some(encoded) = compression.encode(bytes)? {
            self.compressed_stream(number, &encoded, length1, entries);
        } else {
            self.stream_with_entries(number, bytes, length1, entries);
        }
        Ok(())
    }

    fn compressed_stream(
        &mut self,
        number: u32,
        encoded: &[u8],
        length1: Option<usize>,
        entries: &[u8],
    ) {
        self.write_stream(number, encoded, length1, entries, b" /Filter /FlateDecode");
    }

    fn stream_with_entries(
        &mut self,
        number: u32,
        bytes: &[u8],
        length1: Option<usize>,
        entries: &[u8],
    ) {
        self.write_stream(number, bytes, length1, entries, b"");
    }

    fn write_stream(
        &mut self,
        number: u32,
        bytes: &[u8],
        length1: Option<usize>,
        entries: &[u8],
        filter: &[u8],
    ) {
        self.begin_object(number);
        put!(self.bytes, "<< /Length {}", bytes.len());
        if let Some(length1) = length1 {
            put!(self.bytes, " /Length1 {length1}");
        }
        self.bytes.extend_from_slice(entries);
        self.bytes.extend_from_slice(filter);
        self.bytes.extend_from_slice(b" >>\nstream\n");
        self.bytes.extend_from_slice(bytes);
        self.bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        self.finish_with_info(None)
    }

    fn extend_object(&mut self, number: u32, entries: &[u8]) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        let location = self
            .locations
            .get(number as usize)
            .cloned()
            .ok_or_else(|| format!("PDF object {number} does not exist"))?;
        match location {
            Location::Free => Err(format!(
                "PDF object {number} is free and cannot be extended"
            )),
            Location::Packed(index) => {
                let body = &mut self.packed[index].body;
                let suffix = b" >>\n";
                if !body.ends_with(suffix) {
                    return Err(format!(
                        "PDF object {number} cannot be extended after a stream body"
                    ));
                }
                let position = body.len() - suffix.len();
                body.splice(position..position, entries.iter().copied());
                Ok(())
            }
            Location::File(offset) => {
                let marker = b" >>\nendobj\n";
                let relative = self.bytes[offset..]
                    .windows(marker.len())
                    .position(|window| window == marker)
                    .ok_or_else(|| {
                        format!("PDF object {number} is not a direct dictionary object")
                    })?;
                let position = offset + relative;
                let next_object = position + marker.len();
                self.bytes
                    .splice(position..position, entries.iter().copied());
                let inserted = entries.len();
                for location in &mut self.locations {
                    if let Location::File(offset) = location
                        && *offset >= next_object
                    {
                        *offset += inserted;
                    }
                }
                Ok(())
            }
        }
    }

    fn extend_catalog(&mut self, entries: &[u8]) {
        if entries.is_empty() {
            return;
        }
        // Catalog marks can arrive during page execution, after object 1.
        if let Location::Packed(index) = self.locations[1] {
            let catalog = &mut self.packed[index].body;
            let suffix = b" >>\n";
            let position = catalog.len() - suffix.len();
            assert!(catalog.ends_with(suffix));
            catalog.splice(position..position, entries.iter().copied());
            return;
        }
        let Location::File(end) = self.locations[2] else {
            unreachable!("classic page tree must follow the catalog")
        };
        let suffix = b" >>\nendobj\n";
        let position = end - suffix.len();
        assert_eq!(&self.bytes[position..end], suffix);
        self.bytes
            .splice(position..position, entries.iter().copied());
        for location in &mut self.locations[2..] {
            if let Location::File(offset) = location {
                *offset += entries.len();
            }
        }
    }

    fn finish_with_info(mut self, info: Option<u32>) -> Result<Vec<u8>, String> {
        self.bytes[5..8].copy_from_slice(self.version.as_str().as_bytes());
        if !self.packed.is_empty() {
            return self.finish_object_streams(info);
        }
        let start = self.bytes.len();
        if start as u64 > 9_999_999_999_u64 {
            return Err("PDF exceeds classic xref offset range".into());
        }
        let file_id = self.file_id();
        let count = self.locations.len();
        put!(self.bytes, "xref\n0 {count}\n0000000000 65535 f \n");
        for location in self.locations.iter().skip(1) {
            let Location::File(offset) = location else {
                unreachable!("classic xref contains only direct objects")
            };
            if *offset as u64 > 9_999_999_999_u64 {
                return Err("PDF exceeds classic xref offset range".into());
            }
            let mut row = *b"0000000000 00000 n \n";
            let mut value = *offset;
            for digit in row[..10].iter_mut().rev() {
                *digit = b'0' + (value % 10) as u8;
                value /= 10;
            }
            self.bytes.extend_from_slice(&row);
        }
        self.bytes.extend_from_slice(b"trailer\n<<");
        write_trailer(&mut self.bytes, count, info, file_id);
        put!(self.bytes, " >>\nstartxref\n{start}\n%%EOF\n");
        Ok(self.bytes)
    }

    fn finish_object_streams(mut self, info: Option<u32>) -> Result<Vec<u8>, String> {
        // Reserve storage IDs only after the logical IDs, including late marks,
        // so page references and imported Form relocations never change.
        let first_stream = self.locations.len();
        let packed = std::mem::take(&mut self.packed);
        let mut data = Vec::new();
        for batch in packed.chunks(OBJECTS_PER_STREAM) {
            data.clear();
            let mut relative = 0usize;
            let mut buffer = [0; 20];
            for object in batch {
                data.extend_from_slice(decimal_digits(u64::from(object.number), &mut buffer));
                data.push(b' ');
                data.extend_from_slice(decimal_digits(relative as u64, &mut buffer));
                data.push(b' ');
                relative += object.body.len();
            }
            let first = data.len();
            data.reserve(relative);
            for object in batch {
                data.extend_from_slice(&object.body);
            }
            let number = u32::try_from(self.locations.len()).map_err(|_| "too many PDF objects")?;
            let entries = format!(" /Type /ObjStm /N {} /First {first}", batch.len());
            // A full batch closes with its final member. A partial batch and the
            // xref are written with the register in effect at end of job.
            let compression = if batch.len() == OBJECTS_PER_STREAM {
                batch[OBJECTS_PER_STREAM - 1].compression
            } else {
                self.final_compression
            };
            self.generated_stream(number, &data, None, entries.as_bytes(), compression)?;
        }
        drop(packed);
        let start = self.bytes.len();
        let xref = u32::try_from(self.locations.len()).map_err(|_| "too many PDF objects")?;
        let count = self.locations.len() + 1;
        let mut entries = b" /Type /XRef /W [1 8 2]".to_vec();
        let file_id = self.file_id();
        write_trailer(&mut entries, count, info, file_id);
        data.clear();
        for location in self.locations.iter().chain([&Location::File(start)]) {
            let (kind, field, index) = match *location {
                Location::Free => (0, 0, u16::MAX),
                Location::File(offset) => (1, offset, 0),
                Location::Packed(ordinal) => (
                    2,
                    first_stream + ordinal / OBJECTS_PER_STREAM,
                    (ordinal % OBJECTS_PER_STREAM) as u16,
                ),
            };
            data.push(kind);
            data.extend_from_slice(&(field as u64).to_be_bytes());
            data.extend_from_slice(&index.to_be_bytes());
        }
        self.generated_stream(xref, &data, None, &entries, self.final_compression)?;
        put!(self.bytes, "startxref\n{start}\n%%EOF\n");
        Ok(self.bytes)
    }

    fn file_id(&self) -> Option<[u8; 16]> {
        match &self.trailer_id {
            latech_core::PdfTrailerId::Default => {
                (self.version == PdfVersion::V2_0).then(|| file_identifier(&self.bytes))
            }
            latech_core::PdfTrailerId::Suppressed => None,
            latech_core::PdfTrailerId::Seeded(seed) => Some(*seed),
        }
    }
}

fn write_trailer(bytes: &mut Vec<u8>, count: usize, info: Option<u32>, file_id: Option<[u8; 16]>) {
    put!(bytes, " /Size {count} /Root 1 0 R");
    if let Some(info) = info {
        put!(bytes, " /Info {info} 0 R");
    }
    if let Some(file_id) = file_id {
        let mut hex = Vec::with_capacity(32);
        for &pair in file_id.as_chunks::<2>().0 {
            hex_u16(&mut hex, u16::from_be_bytes(pair));
        }
        bytes.extend_from_slice(b" /ID [<");
        bytes.extend_from_slice(&hex);
        bytes.extend_from_slice(b"><");
        bytes.extend_from_slice(&hex);
        bytes.extend_from_slice(b">]");
    }
}

fn file_identifier(bytes: &[u8]) -> [u8; 16] {
    // FNV-1a 128, stored in the RFC 9923 byte order.
    const OFFSET_BASIS: u128 = 0x6C62_272E_07BB_0142_62B8_2175_6295_C58D;
    const PRIME: u128 = (1 << 88) + 0x13B;
    bytes
        .iter()
        .fold(OFFSET_BASIS, |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(PRIME)
        })
        .to_le_bytes()
}

/// A one-page backend smoke example using a standard PDF font.
pub fn demo_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new(&PdfSettings::default());
    pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    pdf.object(2, b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>\n");
    pdf.object(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\n");
    pdf.object(
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\n",
    );
    pdf.stream(5, b"BT /F1 22 Tf 48 780 Td (Latech PDF backend) Tj ET\nBT /F1 12 Tf 48 748 Td (Rust workspace initialized. LaTeX typesetting is the next milestone.) Tj ET\n", None);
    pdf.finish()
        .expect("demo PDF is far below classic xref limit")
}

#[cfg(test)]
mod serialization_tests {
    use super::*;

    #[test]
    fn unicode_aliases_use_their_own_codes_and_escape_font_names() {
        let mut codes = BTreeMap::new();
        for (text, code) in [
            (None, 1),
            (Some(GlyphText::Char('∑')), 2),
            (Some(GlyphText::Ligature("fi".into())), 3),
            (Some(GlyphText::Char('𝑥')), 65534),
        ] {
            codes.insert(
                GlyphKey { text, glyph_id: 7 },
                CodedGlyph { code, advance: 500 },
            );
        }
        let cmap = String::from_utf8(unicode_cmap(&codes)).unwrap();
        assert!(cmap.contains(
            "3 beginbfchar\n<0002> <2211>\n<FFFE> <D835DC65>\n<0003> <00660069>\nendbfchar"
        ));
        assert_eq!(
            pdf_name_bytes(b"A #/%()<>[]{}\x00\xff"),
            "A#20#23#2F#25#28#29#3C#3E#5B#5D#7B#7D#00#FF"
        );
        assert_eq!(pdf_name(""), "LatechFont");
    }

    #[test]
    fn extend_object_updates_direct_and_packed_dictionaries() {
        for compression in [PdfObjectCompression::Disabled, PdfObjectCompression::Native] {
            let mut pdf = Pdf::new(&PdfSettings {
                object_compression: compression,
                ..Default::default()
            });
            pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
            pdf.object(2, b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>\n");
            pdf.object(
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\n",
            );
            pdf.extend_object(3, b" /B [ 4 0 R ]").unwrap();
            pdf.object(4, b"<< /Type /Bead >>\n");
            let bytes = pdf.finish().unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("/B [ 4 0 R ] >>"), "{text}");
        }
    }

    #[test]
    fn packed_offsets_and_xref_indices_restart_after_one_hundred_objects() {
        let mut pdf = Pdf::new(&PdfSettings {
            object_compression: PdfObjectCompression::Native,
            ..Default::default()
        });
        for number in 1..=101 {
            pdf.object(number, b"42\n");
        }
        let bytes = pdf.finish().unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let header = (1..=100)
            .map(|id| format!("{id} {} ", (id - 1) * 3))
            .collect::<String>();
        assert!(text.contains(&format!(
            "/N 100 /First {} >>\nstream\n{header}42\n",
            header.len()
        )));
        assert!(text.contains("/N 1 /First 6 >>\nstream\n101 0 42\n"));
        let xref = text
            .split_once("startxref\n")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(bytes[xref..].starts_with(b"104 0 obj\n"));
        let stream = bytes[xref..]
            .windows(8)
            .position(|w| w == b"\nstream\n")
            .unwrap()
            + xref
            + 8;
        let rows = &bytes[stream..].as_chunks::<11>().0;
        assert_eq!(rows[100], [2, 0, 0, 0, 0, 0, 0, 0, 102, 0, 99]);
        assert_eq!(rows[101], [2, 0, 0, 0, 0, 0, 0, 0, 103, 0, 0]);
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn classic_xref_checks_the_ten_digit_limit() {
        let write = |offset| {
            let mut pdf = Pdf::new(&PdfSettings::default());
            pdf.register(1, Location::File(offset));
            pdf.finish()
        };
        for offset in [0, 9, 10, 999_999_999, 1_000_000_000, 9_999_999_999] {
            let pdf = write(offset).unwrap();
            assert!(String::from_utf8_lossy(&pdf).contains(&format!("{offset:010} 00000 n \n")));
        }
        assert_eq!(
            write(10_000_000_000).unwrap_err(),
            "PDF exceeds classic xref offset range"
        );
    }
}

#[cfg(test)]
mod fixed_format_verification {
    use super::{format_fixed, push_fixed};

    fn check<const P: usize>(value: f64) {
        let expected = format!("{:.*}", P, value);
        let mut out = Vec::new();
        push_fixed::<P>(&mut out, value);
        assert_eq!(String::from_utf8(out).unwrap(), expected, "value={value:?}");
        let mut buffer = [0_u8; 40];
        if let Some(length) = format_fixed::<P>(value, &mut buffer) {
            assert_eq!(
                std::str::from_utf8(&buffer[..length]).unwrap(),
                expected,
                "fast value={value:?}"
            );
        }
    }

    #[test]
    fn matches_standard_fixed_formatting() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..20_000 {
            let f64_bits = next();
            let value = f64::from_bits(f64_bits);
            check::<5>(value);
            check::<8>(value);
            let f32_value = f32::from_bits(next() as u32);
            check::<5>(f64::from(f32_value));
            check::<8>(f64::from(f32_value));
        }
        for value in [
            0.0,
            -0.0,
            1.0,
            -1.0,
            1e-300,
            -1e-300,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::from_bits(1_u64 << 63),
            999_999_999_999_999.9,
            -999_999_999_999_999.9,
            1e15,
            -1e15,
            1e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            check::<5>(value);
            check::<8>(value);
        }
        for k in 0..2000 {
            let tie5 = f64::from(k) / 64.0;
            let tie8 = f64::from(k) / 512.0;
            check::<5>(tie5);
            check::<8>(tie5);
            check::<5>(tie8);
            check::<8>(tie8);
            check::<5>(-tie5);
            check::<8>(-tie8);
        }
    }
}
