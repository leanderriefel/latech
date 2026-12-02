//! Dependency-free PDF serialization for laid-out pages.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
};

use latech_core::{Document, Font, FontOutlineFormat};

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
pub use dvips::{DvipsBackend, MAX_DVIPS_RESOURCE_BYTES, SourceBackendResources};
pub use execution::{SourceExecution, SourceRenderData, execute_source};
pub use paint::{
    IndexedPdfResource, PdfResource, SourceBackend, SourcePaint, SourcePaintError,
    SourcePaintOptions, paint_source,
};
pub use source::{
    SourceGlyphMapping, SourcePaintGlyph, SourcePaintImage, SourcePaintPage, SourcePaintRule,
    SourcePdfOptions, SourcePdfPages, SourceSpecial, SourceSpecialHandler, SourceType1Font,
    render_source, render_source_with_specials,
};

/// Serialize laid-out pages with the complete static TrueType or OpenType CFF1
/// font embedded. Each used Unicode scalar gets its own dense text code and
/// ToUnicode entry; CFF CIDs follow the actual font's character collection.
pub fn render(document: &Document, font: &Font<'_>) -> Result<Vec<u8>, String> {
    validate_document(document)?;
    let units = font.units_per_em();
    if units == 0 {
        return Err("font has zero units per em".into());
    }
    if font.data().is_empty() {
        return Err("font data is empty".into());
    }

    let mut chars = BTreeMap::new();
    let mut validated_glyphs = BTreeSet::new();
    for page in &document.pages {
        for line in &page.lines {
            // Positioned lines also contain unpainted source placeholders for
            // native rules, glue and empty boxes. Embed only painted glyphs.
            let positioned = line.positioned || !line.runs.is_empty();
            let painted = line
                .runs
                .iter()
                .map(|run| &line.text[run.range.start..run.range.end]);
            let plain = (!positioned).then_some(line.text.as_str()).into_iter();
            for ch in painted.chain(plain).flat_map(str::chars) {
                if !chars.contains_key(&ch) {
                    if chars.len() == MAX_CIDS {
                        return Err("document uses more than 65534 distinct characters".into());
                    }
                    let glyph = font
                        .glyph(ch)
                        .ok_or_else(|| format!("font has no glyph for U+{:04X}", ch as u32))?;
                    if glyph.id == 0 {
                        return Err(format!(
                            "font maps U+{:04X} to the missing glyph",
                            ch as u32
                        ));
                    }
                    if validated_glyphs.insert(glyph.id) {
                        font.outline(glyph.id).map_err(|error| {
                            format!("font outline for U+{:04X}: {error}", ch as u32)
                        })?;
                    }
                    chars.insert(ch, (glyph.id, glyph.advance));
                }
            }
        }
    }
    let mut cids = BTreeMap::new();
    for (index, ch) in chars.keys().enumerate() {
        cids.insert(
            *ch,
            u16::try_from(index + 1).expect("CID limit checked above"),
        );
    }
    // Some readers cache ToUnicode by CID rather than by text code. When
    // distinct scalars share one CFF glyph/CID, retain the exact logical text
    // in marked content as well as the standards-required per-code CMap.
    let actual_text =
        font.outline_format() == FontOutlineFormat::Cff1 && chars.len() != validated_glyphs.len();

    let page_count = document.pages.len();
    if page_count > (u32::MAX as usize - 8) / 2 {
        return Err("too many pages for PDF object numbering".into());
    }
    let mut pdf = Pdf::new();
    pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    let mut pages = Vec::new();
    put!(pages, "<< /Type /Pages /Count {} /Kids [", page_count);
    for index in 0..page_count {
        put!(pages, " {} 0 R", 9 + index * 2);
    }
    pages.extend_from_slice(b" ] >>\n");
    pdf.object(2, &pages);

    if font.outline_format() == FontOutlineFormat::Cff1 {
        cff::write_font(&mut pdf, font, &chars, &cids)?;
    } else {
        let name = pdf_name(font.postscript_name());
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
        if !chars.is_empty() {
            cidfont.extend_from_slice(b" 1 [");
            for (_, advance) in chars.values() {
                put!(
                    cidfont,
                    " {:.8}",
                    f64::from(*advance) * 1000.0 / f64::from(units)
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
        pdf.stream(6, font.data(), Some(font.data().len()));

        let mut cid_to_gid = Vec::with_capacity((chars.len() + 1) * 2);
        cid_to_gid.extend_from_slice(&[0, 0]);
        for (gid, _) in chars.values() {
            cid_to_gid.extend_from_slice(&gid.to_be_bytes());
        }
        pdf.stream(7, &cid_to_gid, None);
    }
    pdf.stream(8, &unicode_cmap(&cids), None);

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
            put!(
                content,
                "{:.5} {:.5} {:.5} {:.5} re f\n",
                rule.x,
                rule.y,
                rule.width,
                rule.height
            );
        }
        for line in &page.lines {
            if line.positioned || !line.runs.is_empty() {
                for run in &line.runs {
                    let text = &line.text[run.range.start..run.range.end];
                    put!(
                        content,
                        "q {:.5} w BT /F1 {:.5} Tf {} Tr {:.5} 0 {:.5} {:.5} {:.5} {:.5} Tm ",
                        run.size * 0.025,
                        run.size,
                        if run.bold { 2 } else { 0 },
                        run.x_scale,
                        if run.italic { 0.2 * run.x_scale } else { 0.0 },
                        run.y_scale,
                        line.x + run.x,
                        line.y + run.y
                    );
                    if actual_text {
                        actual_text_show(&mut content, text, &cids, line.extra_space, run.size);
                        content.extend_from_slice(b"ET Q\n");
                        continue;
                    }
                    content.extend_from_slice(b"[<");
                    for ch in text.chars() {
                        hex_u16(&mut content, cids[&ch]);
                        if ch == ' ' && line.extra_space > 0.0 {
                            put!(
                                content,
                                "> {:.8} <",
                                -f64::from(line.extra_space) * 1000.0 / f64::from(run.size)
                            );
                        }
                    }
                    content.extend_from_slice(b">] TJ ET Q\n");
                }
                for rule in &line.rules {
                    put!(
                        content,
                        "{:.5} {:.5} {:.5} {:.5} re f\n",
                        line.x + rule.x,
                        line.y + rule.y,
                        rule.width,
                        rule.height
                    );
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
            if actual_text {
                actual_text_show(
                    &mut content,
                    &line.text,
                    &cids,
                    line.extra_space,
                    document.font_size,
                );
                content.extend_from_slice(b"ET\n");
                continue;
            }
            if line.extra_space == 0.0 || !line.text.contains(' ') {
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, cids[&ch]);
                }
                content.extend_from_slice(b"> Tj ET\n");
            } else {
                content.push(b'[');
                content.push(b'<');
                for ch in line.text.chars() {
                    hex_u16(&mut content, cids[&ch]);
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

fn actual_text_show(
    out: &mut Vec<u8>,
    text: &str,
    codes: &BTreeMap<char, u16>,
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
        out.extend_from_slice(b"/Span << /ActualText <FEFF");
        for ch in chunk.chars() {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                hex_u16(out, *unit);
            }
        }
        out.extend_from_slice(b"> >> BDC [<");
        for ch in chunk.chars() {
            hex_u16(out, codes[&ch]);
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

fn validate_document(document: &Document) -> Result<(), String> {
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
                if line.text.get(run.range.start..run.range.end).is_none()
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

fn unicode_cmap(cids: &BTreeMap<char, u16>) -> Vec<u8> {
    let mut out = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /LatechToUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n".to_vec();
    let mut entries = cids.iter();
    let mut remaining = cids.len();
    while remaining != 0 {
        let count = remaining.min(100);
        put!(out, "{count} beginbfchar\n");
        for (ch, cid) in entries.by_ref().take(count) {
            out.push(b'<');
            hex_u16(&mut out, *cid);
            out.extend_from_slice(b"> <");
            let cp = *ch as u32;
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PdfVersion {
    V1_7,
    V2_0,
}

struct Pdf {
    version: PdfVersion,
    bytes: Vec<u8>,
    offsets: Vec<usize>,
}

impl Pdf {
    fn new() -> Self {
        Self {
            version: PdfVersion::V1_7,
            bytes: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            offsets: vec![0],
        }
    }

    fn require_version(&mut self, version: PdfVersion) {
        self.version = self.version.max(version);
    }

    fn object(&mut self, number: u32, body: &[u8]) {
        assert_eq!(
            self.offsets.len(),
            number as usize,
            "PDF objects must be sequential"
        );
        self.offsets.push(self.bytes.len());
        put!(self.bytes, "{number} 0 obj\n");
        self.bytes.extend_from_slice(body);
        self.bytes.extend_from_slice(b"endobj\n");
    }

    fn stream(&mut self, number: u32, bytes: &[u8], length1: Option<usize>) {
        self.stream_with_entries(number, bytes, length1, b"");
    }

    fn stream_with_entries(
        &mut self,
        number: u32,
        bytes: &[u8],
        length1: Option<usize>,
        entries: &[u8],
    ) {
        assert_eq!(
            self.offsets.len(),
            number as usize,
            "PDF objects must be sequential"
        );
        self.offsets.push(self.bytes.len());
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
        if !entries.is_empty() {
            // Catalog marks can arrive during page execution. Insert their
            // entries once, retaining the object order used by ordinary PDFs.
            let suffix = b" >>\nendobj\n";
            let position = self.offsets[2] - suffix.len();
            assert_eq!(&self.bytes[position..self.offsets[2]], suffix);
            self.bytes
                .splice(position..position, entries.iter().copied());
            for offset in &mut self.offsets[2..] {
                *offset += entries.len();
            }
        }
    }

    fn finish_with_info(mut self, info: Option<u32>) -> Result<Vec<u8>, String> {
        let start = self.bytes.len();
        if start as u64 > 9_999_999_999_u64 {
            return Err("PDF exceeds classic xref offset range".into());
        }
        let file_id = (self.version == PdfVersion::V2_0).then(|| {
            self.bytes[5..8].copy_from_slice(b"2.0");
            file_identifier(&self.bytes)
        });
        let count = self.offsets.len();
        put!(self.bytes, "xref\n0 {count}\n0000000000 65535 f \n");
        for offset in self.offsets.iter().skip(1) {
            if *offset as u64 > 9_999_999_999_u64 {
                return Err("PDF exceeds classic xref offset range".into());
            }
            put!(self.bytes, "{offset:010} 00000 n \n");
        }
        put!(self.bytes, "trailer\n<< /Size {count} /Root 1 0 R");
        if let Some(info) = info {
            put!(self.bytes, " /Info {info} 0 R");
        }
        if let Some(file_id) = file_id {
            let mut hex = Vec::with_capacity(32);
            for &pair in file_id.as_chunks::<2>().0 {
                hex_u16(&mut hex, u16::from_be_bytes(pair));
            }
            self.bytes.extend_from_slice(b" /ID [<");
            self.bytes.extend_from_slice(&hex);
            self.bytes.extend_from_slice(b"><");
            self.bytes.extend_from_slice(&hex);
            self.bytes.extend_from_slice(b">]");
        }
        put!(self.bytes, " >>\nstartxref\n{start}\n%%EOF\n");
        Ok(self.bytes)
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
    let mut pdf = Pdf::new();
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
