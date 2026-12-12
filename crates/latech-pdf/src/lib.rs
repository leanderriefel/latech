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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct GlyphKey {
    text: Option<char>,
    glyph_id: u16,
}

struct CodedGlyph {
    code: u16,
    advance: u16,
}

struct GlyphCodes {
    plain: BTreeMap<char, u16>,
    positioned: BTreeMap<GlyphKey, CodedGlyph>,
    actual_text: bool,
}

impl GlyphCodes {
    fn collect(document: &Document<'_>, font: &Font<'_>) -> Result<Self, String> {
        let mut keys = BTreeSet::new();
        let mut plain_glyphs = BTreeMap::new();
        for page in &document.pages {
            for line in &page.lines {
                if !line.positioned && line.runs.is_empty() {
                    collect_plain_glyphs(&line.text, font, &mut plain_glyphs, &mut keys)?;
                    continue;
                }
                for cluster in glyph_clusters(line) {
                    let text = &line.text[cluster[0].range.start..cluster[0].range.end];
                    if cluster[0].glyph_id.is_none() {
                        collect_plain_glyphs(text, font, &mut plain_glyphs, &mut keys)?;
                        continue;
                    }
                    let character = text.chars().next().expect("validated positioned character");
                    for (index, run) in cluster.iter().enumerate() {
                        let glyph_id = run.glyph_id.expect("positioned glyph cluster");
                        insert_glyph_key(
                            &mut keys,
                            GlyphKey {
                                text: (index == 0).then_some(character),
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
        let plain = plain_glyphs
            .into_iter()
            .map(|(character, glyph_id)| {
                let code = positioned[&GlyphKey {
                    text: Some(character),
                    glyph_id,
                }]
                    .code;
                (character, code)
            })
            .collect();

        // Some readers cache ToUnicode by CFF CID. Preserve logical text when
        // distinct text codes select one CID.
        let actual_text = font.outline_format() == FontOutlineFormat::Cff1
            && logical_count != logical_glyphs.len();
        Ok(Self {
            plain,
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
    keys: &mut BTreeSet<GlyphKey>,
) -> Result<(), String> {
    for character in text.chars() {
        if let std::collections::btree_map::Entry::Vacant(entry) = plain.entry(character) {
            let glyph = font
                .glyph(character)
                .ok_or_else(|| format!("font has no glyph for U+{:04X}", character as u32))?;
            insert_glyph_key(
                keys,
                GlyphKey {
                    text: Some(character),
                    glyph_id: glyph.id,
                },
            )?;
            entry.insert(glyph.id);
        }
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
            truetype::Program::for_document(font, codes.positioned.keys().map(|key| key.glyph_id));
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
                put!(
                    cidfont,
                    " {:.8}",
                    f64::from(glyph.advance) * 1000.0 / f64::from(units)
                );
            }
            cidfont.extend_from_slice(b" ]");
        }
        cidfont.extend_from_slice(b" ] >>\n");
        pdf.object(4, &cidfont);

        let bbox = font.bbox();
        let scaled = |value: i16| f64::from(value) * 1000.0 / f64::from(units);
        let italic = font.italic_angle();
        if !italic.is_finite() {
            return Err("font has a nonfinite italic angle".into());
        }
        let mut descriptor = Vec::new();
        let flags = if italic == 0.0 { 32 } else { 32 | 64 };
        put!(
            descriptor,
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [{:.5} {:.5} {:.5} {:.5}] /ItalicAngle {:.5} /Ascent {:.5} /Descent {:.5} /CapHeight {:.5} /StemV 80 /FontFile2 6 0 R >>\n",
            scaled(bbox[0]),
            scaled(bbox[1]),
            scaled(bbox[2]),
            scaled(bbox[3]),
            italic,
            scaled(font.ascender()),
            scaled(font.descender()),
            scaled(font.cap_height())
        );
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
        put!(
            page_object,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.5} {:.5}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>\n",
            document.page_width,
            document.page_height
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
            put!(
                content,
                "BT /F1 {:.5} Tf 1 0 0 1 {:.5} {:.5} Tm ",
                document.font_size,
                line.x,
                line.y
            );
            if codes.actual_text {
                actual_text_show(
                    &mut content,
                    &line.text,
                    |ch| codes.plain[&ch],
                    line.extra_space,
                    document.font_size,
                );
                content.extend_from_slice(b"ET\n");
                continue;
            }
            if line.extra_space == 0.0 || !line.text.contains(' ') {
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, codes.plain[&ch]);
                }
                content.extend_from_slice(b"> Tj ET\n");
            } else {
                content.push(b'[');
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, codes.plain[&ch]);
                    if ch == ' ' {
                        // TJ displacements are in thousandths of text space; negative moves right.
                        put!(
                            content,
                            "> {:.8} <",
                            -f64::from(line.extra_space) * 1000.0 / f64::from(document.font_size)
                        );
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
        if assembled {
            begin_actual_text(out, text);
            out.push(b'\n');
        }
        for (index, run) in cluster.iter().enumerate() {
            out.extend_from_slice(b"q ");
            if let Some(color) = run.color {
                paint_color(out, color, run.bold);
            }
            put!(
                out,
                "{:.5} w BT /F1 {:.5} Tf {} Tr {:.5} 0 {:.5} {:.5} {:.5} {:.5} Tm ",
                run.size * 0.025,
                run.size,
                if run.bold { 2 } else { 0 },
                run.x_scale,
                if run.italic { 0.2 * run.x_scale } else { 0.0 },
                run.y_scale,
                line.x + run.x,
                line.y + run.y
            );
            let positioned_code = run.glyph_id.map(|glyph_id| {
                let key = GlyphKey {
                    text: if index == 0 {
                        text.chars().next()
                    } else {
                        None
                    },
                    glyph_id,
                };
                codes.positioned[&key].code
            });
            let code = |ch| positioned_code.unwrap_or_else(|| codes.plain[&ch]);
            if codes.actual_text && !assembled {
                actual_text_show(out, text, code, line.extra_space, run.size);
            } else {
                out.extend_from_slice(b"[<");
                for ch in text.chars() {
                    hex_u16(out, code(ch));
                    if ch == ' ' && line.extra_space > 0.0 {
                        put!(
                            out,
                            "> {:.8} <",
                            -f64::from(line.extra_space) * 1000.0 / f64::from(run.size)
                        );
                    }
                }
                out.extend_from_slice(b">] TJ ");
            }
            out.extend_from_slice(b"ET Q\n");
        }
        if assembled {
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
                put!(
                    out,
                    "> {:.8} <",
                    -f64::from(extra_space) * 1000.0 / f64::from(size)
                );
            }
        }
        out.extend_from_slice(b">] TJ EMC ");
        remaining = &remaining[end..];
    }
}

fn paint_color(content: &mut Vec<u8>, color: latech_core::RgbColor, stroke: bool) {
    let [red, green, blue] = color.channels().map(|channel| f64::from(channel) / 255.0);
    put!(content, "{red:.8} {green:.8} {blue:.8} rg ");
    if stroke {
        put!(content, "{red:.8} {green:.8} {blue:.8} RG ");
    }
}

fn paint_rule(content: &mut Vec<u8>, rule: &latech_core::Rule, x: f32, y: f32) {
    if let Some(color) = rule.color {
        content.extend_from_slice(b"q ");
        paint_color(content, color, false);
    }
    put!(
        content,
        "{x:.5} {y:.5} {:.5} {:.5} re f\n",
        rule.width,
        rule.height
    );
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
                if (run.glyph_id.is_some() && text.chars().count() != 1)
                    || !run.x.is_finite()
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

fn unicode_cmap(codes: &BTreeMap<GlyphKey, CodedGlyph>) -> Vec<u8> {
    let mut out = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /LatechToUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n".to_vec();
    let mut entries = codes
        .iter()
        .filter_map(|(key, glyph)| key.text.map(|text| (text, glyph.code)));
    let mut remaining = entries.clone().count();
    while remaining != 0 {
        let count = remaining.min(100);
        put!(out, "{count} beginbfchar\n");
        for (ch, cid) in entries.by_ref().take(count) {
            out.push(b'<');
            hex_u16(&mut out, cid);
            out.extend_from_slice(b"> <");
            let cp = ch as u32;
            if cp <= 0xFFFF {
                hex_u16(&mut out, cp as u16);
            } else {
                let value = cp - 0x10000;
                hex_u16(&mut out, 0xD800 | ((value >> 10) as u16));
                hex_u16(&mut out, 0xDC00 | ((value & 0x3FF) as u16));
            }
            out.extend_from_slice(b">\n");
        }
        out.extend_from_slice(b"endbfchar\n");
        remaining -= count;
    }
    out.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

fn hex_u16(out: &mut Vec<u8>, value: u16) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(HEX[(value >> 12) as usize]);
    out.push(HEX[((value >> 8) & 15) as usize]);
    out.push(HEX[((value >> 4) & 15) as usize]);
    out.push(HEX[(value & 15) as usize]);
}

fn pdf_name(name: &str) -> String {
    pdf_name_bytes(name.as_bytes())
}

fn pdf_name_bytes(name: &[u8]) -> String {
    let mut out = String::new();
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in name {
        if (b'!'..=b'~').contains(&byte) && !b"#%()/<>[]{}".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('#');
            out.push(char::from(HEX[(byte >> 4) as usize]));
            out.push(char::from(HEX[(byte & 15) as usize]));
        }
    }
    if out.is_empty() {
        "LatechFont".into()
    } else {
        out
    }
}

const OBJECTS_PER_STREAM: usize = 100;

#[derive(Default)]
struct PdfSettings {
    catalog: Option<Box<latech_core::pdf_catalog::PdfCatalog>>,
    info: Option<Box<latech_core::PdfInfo>>,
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

    fn direct_object(&mut self, number: u32, body: &[u8]) {
        self.register(number, Location::File(self.bytes.len()));
        put!(self.bytes, "{number} 0 obj\n");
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
            let mut filtered = entries.to_vec();
            filtered.extend_from_slice(b" /Filter /FlateDecode");
            self.stream_with_entries(number, &encoded, length1, &filtered);
        } else {
            self.stream_with_entries(number, bytes, length1, entries);
        }
        Ok(())
    }

    fn stream_with_entries(
        &mut self,
        number: u32,
        bytes: &[u8],
        length1: Option<usize>,
        entries: &[u8],
    ) {
        self.register(number, Location::File(self.bytes.len()));
        put!(self.bytes, "{number} 0 obj\n<< /Length {}", bytes.len());
        if let Some(length1) = length1 {
            put!(self.bytes, " /Length1 {length1}");
        }
        self.bytes.extend_from_slice(entries);
        self.bytes.extend_from_slice(b" >>\nstream\n");
        self.bytes.extend_from_slice(bytes);
        self.bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        self.finish_with_info(None)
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
        let file_id = (self.version == PdfVersion::V2_0).then(|| file_identifier(&self.bytes));
        let count = self.locations.len();
        put!(self.bytes, "xref\n0 {count}\n0000000000 65535 f \n");
        for location in self.locations.iter().skip(1) {
            let Location::File(offset) = location else {
                unreachable!("classic xref contains only direct objects")
            };
            if *offset as u64 > 9_999_999_999_u64 {
                return Err("PDF exceeds classic xref offset range".into());
            }
            put!(self.bytes, "{offset:010} 00000 n \n");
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
            let mut relative = 0;
            for object in batch {
                put!(data, "{} {relative} ", object.number);
                relative += object.body.len();
            }
            let first = data.len();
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
        let file_id = (self.version == PdfVersion::V2_0).then(|| file_identifier(&self.bytes));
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
