use latech_core::{Font, compile};

#[allow(dead_code)]
#[path = "../../latech-core/tests/support/variable_font.rs"]
mod support;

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
