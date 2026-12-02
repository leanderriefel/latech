//! PDF 1.7 sections 5.6.3 and 5.8, Table 5.23: FontFile3/OpenType permits
//! CIDFontType0 with either name-keyed or CID-keyed CFF1. Name-keyed CIDs are
//! GIDs; CID-keyed CIDs come from the CFF charset. CIDToGIDMap is Type2-only.

use std::{collections::BTreeMap, io::Write};

use latech_core::{Cff1Charset, Font};

use super::{CodedGlyph, GlyphKey, Pdf, hex_u16, pdf_name, pdf_name_bytes};

pub(super) fn write_font(
    pdf: &mut Pdf,
    font: &Font<'_>,
    codes: &BTreeMap<GlyphKey, CodedGlyph>,
) -> Result<(), String> {
    let info = font
        .cff1_info()
        .ok_or("font has no CFF1 embedding metadata")?;
    let charset = info.charset;
    let matrix = info.font_matrix;
    let units = f64::from(font.units_per_em());
    if matrix[1] != 0.0
        || matrix[2] != 0.0
        || matrix[4] != 0.0
        || matrix[5] != 0.0
        || (matrix[0] * units - 1.0).abs() > 1e-8
        || (matrix[3] * units - 1.0).abs() > 1e-8
    {
        return Err("CFF PDF embedding requires a FontMatrix matching units per em without shear or translation".into());
    }
    let (registry, ordering, supplement) = match charset {
        Cff1Charset::NameKeyed => (&b"Adobe"[..], &b"Identity"[..], 0),
        Cff1Charset::CidKeyed {
            registry,
            ordering,
            supplement,
            ..
        } => (registry, ordering, supplement),
    };
    if registry.is_empty()
        || ordering.is_empty()
        || registry.len() > 65_535
        || ordering.len() > 65_535
        || supplement > i32::MAX as u32
    {
        return Err("CFF character collection exceeds PDF string/integer limits".into());
    }
    let cid = |gid: u16| match charset {
        Cff1Charset::NameKeyed => gid,
        Cff1Charset::CidKeyed { glyph_cids, .. } => glyph_cids[usize::from(gid)],
    };
    let mut system = b"<< /Registry ".to_vec();
    hex_string(&mut system, registry);
    system.extend_from_slice(b" /Ordering ");
    hex_string(&mut system, ordering);
    put!(system, " /Supplement {supplement} >>");

    let name = match charset {
        Cff1Charset::NameKeyed => pdf_name(font.postscript_name()),
        Cff1Charset::CidKeyed { .. } => pdf_name_bytes(info.postscript_name),
    };
    pdf.object(3, format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{name}-LatechCff-H /Encoding 7 0 R /DescendantFonts [4 0 R] /ToUnicode 8 0 R >>\n"
    ).as_bytes());
    let mut descendant =
        format!("<< /Type /Font /Subtype /CIDFontType0 /BaseFont /{name} /CIDSystemInfo ")
            .into_bytes();
    descendant.extend_from_slice(&system);
    descendant.extend_from_slice(b" /FontDescriptor 5 0 R /DW 1000 /W [");
    // Two Unicode scalars can select one glyph. Widths belong to the actual
    // CID, while distinct text codes retain distinct ToUnicode destinations.
    let widths: BTreeMap<_, _> = codes
        .iter()
        .map(|(key, glyph)| (cid(key.glyph_id), glyph.advance))
        .collect();
    let mut previous = None;
    for (cid, advance) in widths {
        if previous.is_none_or(|last| cid != last + 1) {
            if previous.is_some() {
                descendant.extend_from_slice(b" ]");
            }
            put!(descendant, " {cid} [");
        }
        put!(descendant, " {:.8}", f64::from(advance) * 1000.0 / units);
        previous = Some(cid);
    }
    if previous.is_some() {
        descendant.extend_from_slice(b" ]");
    }
    descendant.extend_from_slice(b" ] >>\n");
    pdf.object(4, &descendant);

    let bbox = font.bbox();
    let scaled = |value: i16| f64::from(value) * 1000.0 / units;
    let italic = font.italic_angle();
    if !italic.is_finite() {
        return Err("font has a nonfinite italic angle".into());
    }
    let flags = if italic == 0.0 { 4 } else { 4 | 64 };
    pdf.object(5, format!(
        "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [{:.5} {:.5} {:.5} {:.5}] /ItalicAngle {:.5} /Ascent {:.5} /Descent {:.5} /CapHeight {:.5} /StemV 80 /FontFile3 6 0 R >>\n",
        scaled(bbox[0]), scaled(bbox[1]), scaled(bbox[2]), scaled(bbox[3]),
        italic, scaled(font.ascender()), scaled(font.descender()), scaled(font.cap_height()),
    ).as_bytes());
    match charset {
        Cff1Charset::NameKeyed => {
            // Name-keyed CIDFontType0 requires the complete OpenType container.
            pdf.stream_with_entries(6, font.data(), None, b" /Subtype /OpenType");
        }
        Cff1Charset::CidKeyed { .. } => {
            // PDF also permits bare CID CFF. Keeping the original complete CFF
            // table avoids readers treating sparse CIDs as OpenType GIDs.
            pdf.stream_with_entries(6, info.data, None, b" /Subtype /CIDFontType0C");
        }
    }

    let mut cmap =
        b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo ".to_vec();
    cmap.extend_from_slice(&system);
    cmap.extend_from_slice(b" def\n/CMapName /LatechCff-H def\n/CMapType 1 def\n/WMode 0 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let mut entries = codes.iter();
    let mut remaining = codes.len();
    while remaining != 0 {
        let count = remaining.min(100);
        put!(cmap, "{count} begincidchar\n");
        for (key, glyph) in entries.by_ref().take(count) {
            cmap.push(b'<');
            hex_u16(&mut cmap, glyph.code);
            put!(cmap, "> {}\n", cid(key.glyph_id));
        }
        cmap.extend_from_slice(b"endcidchar\n");
        remaining -= count;
    }
    cmap.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut entries = b" /Type /CMap /CMapName /LatechCff-H /WMode 0 /CIDSystemInfo ".to_vec();
    entries.extend_from_slice(&system);
    pdf.stream_with_entries(7, &cmap, None, &entries);
    Ok(())
}

fn hex_string(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)]);
        out.push(HEX[usize::from(byte & 15)]);
    }
    out.push(b'>');
}
