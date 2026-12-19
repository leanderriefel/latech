use latech_core::{Font, compile};

#[allow(dead_code)]
#[path = "../../latech-core/tests/support/variable_font.rs"]
mod support;

fn embedded_font(pdf: &[u8]) -> &[u8] {
    let start = pdf.windows(7).position(|w| w == b"6 0 obj").unwrap();
    let header_end = start
        + pdf[start..]
            .windows(7)
            .position(|w| w == b"stream\n")
            .unwrap();
    let header = std::str::from_utf8(&pdf[start..header_end]).unwrap();
    let length = header
        .split("/Length ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let data = header_end + 7;
    &pdf[data..data + length]
}

fn sfnt_table<'a>(font: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
    let count = u16::from_be_bytes([font[4], font[5]]) as usize;
    for record in font[12..12 + 16 * count].chunks_exact(16) {
        if &record[..4] == tag {
            let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
            let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
            return &font[offset..offset + length];
        }
    }
    panic!("missing table {:?}", String::from_utf8_lossy(tag));
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn be_i16(data: &[u8], offset: usize) -> i16 {
    i16::from_be_bytes([data[offset], data[offset + 1]])
}

fn be_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

#[test]
fn variable_font_pdf_uses_mvar_metrics_in_descriptor_and_static_subset() {
    let bytes = support::build_font_with_mvar(true, false, true);
    let font = Font::parse(&bytes).unwrap();
    let source = "\\documentclass{article}\\begin{document}AB\\end{document}";
    let default_pdf = latech_pdf::render(&compile(source, &font).unwrap(), &font).unwrap();
    assert!(contains(&default_pdf, b"/Ascent 800.00000 /"));
    assert!(contains(&default_pdf, b"/Descent -200.00000 /"));
    assert!(contains(&default_pdf, b"/CapHeight 700.00000 /"));

    let bold = font.with_named_instance("Bold").unwrap();
    let bold_pdf = latech_pdf::render(&compile(source, &bold).unwrap(), &bold).unwrap();
    assert!(contains(&bold_pdf, b"/Ascent 860.00000 /"));
    assert!(contains(&bold_pdf, b"/Descent -230.00000 /"));
    assert!(contains(&bold_pdf, b"/CapHeight 724.00000 /"));

    let subset = embedded_font(&bold_pdf);
    let hhea = sfnt_table(subset, b"hhea");
    assert_eq!(be_i16(hhea, 4), 860);
    assert_eq!(be_i16(hhea, 6), -230);
    assert_eq!(be_i16(hhea, 8), 37);
    assert_eq!(be_i16(hhea, 18), 2);
    assert_eq!(be_i16(hhea, 20), 1);
    assert_eq!(be_i16(hhea, 22), -2);
    let post = sfnt_table(subset, b"post");
    assert_eq!(be_i16(post, 8), -108);
    assert_eq!(be_i16(post, 10), 53);
    let os2 = sfnt_table(subset, b"OS/2");
    assert_eq!(be_i16(os2, 10), 656);
    assert_eq!(be_i16(os2, 12), 612);
    assert_eq!(be_i16(os2, 14), -3);
    assert_eq!(be_i16(os2, 16), 84);
    assert_eq!(be_i16(os2, 18), 657);
    assert_eq!(be_i16(os2, 20), 613);
    assert_eq!(be_i16(os2, 22), -4);
    assert_eq!(be_i16(os2, 24), 360);
    assert_eq!(be_i16(os2, 26), 56);
    assert_eq!(be_i16(os2, 28), 315);
    assert_eq!(be_i16(os2, 68), 860);
    assert_eq!(be_i16(os2, 70), -230);
    assert_eq!(be_i16(os2, 72), 37);
    assert_eq!(be_u16(os2, 74), 918);
    assert_eq!(be_u16(os2, 76), 256);
    assert_eq!(be_i16(os2, 86), 519);
    assert_eq!(be_i16(os2, 88), 724);
}

#[test]
fn variable_font_pdf_render_uses_the_selected_static_instance() {
    let bytes = support::build_font(true, false);
    let font = Font::parse(&bytes).unwrap();
    let source = "\\documentclass{article}\\begin{document}AB\\end{document}";
    let default_document = compile(source, &font).unwrap();
    let default_pdf = latech_pdf::render(&default_document, &font).unwrap();
    let bold = font.with_named_instance("Bold").unwrap();
    let bold_document = compile(source, &bold).unwrap();
    let bold_pdf = latech_pdf::render(&bold_document, &bold).unwrap();
    assert_ne!(default_pdf, bold_pdf);
    assert!(bold_pdf.starts_with(b"%PDF-"));
    assert!(
        bold_pdf
            .windows(14)
            .any(|window| window == b"/Subtype /CIDF")
    );
    assert!(!bold_pdf.windows(4).any(|window| window == b"fvar"));
    assert!(!bold_pdf.windows(4).any(|window| window == b"gvar"));
}

#[test]
fn variable_font_pdf_rejects_no_subsetting_embedding_flag() {
    let mut bytes = support::build_font(true, false);
    let (offset, _) = support::table_range(&bytes, b"OS/2");
    support::put_u16(&mut bytes, offset + 8, 0x0100);
    let font = Font::parse(&bytes).unwrap();
    let source = "\\documentclass{article}\\begin{document}AB\\end{document}";
    let document = compile(source, &font).unwrap();
    assert!(
        latech_pdf::render(&document, &font)
            .err()
            .unwrap()
            .contains("forbids subsetting")
    );
}
