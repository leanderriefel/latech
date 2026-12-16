use latech_core::{BUNDLED_FONT, Font, compile};

#[test]
fn decoded_control_words_and_active_text_render_the_same_pdf_as_literal_text() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let render = |body: &str| {
        let source = format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}");
        let document = compile(&source, &font).unwrap();
        latech_pdf::render(&document, &font).unwrap()
    };
    let encoded = "\\catcode64=11 \\def\\test@word{Café}\\catcode33=13 \\def!{rain}\\test@w^^6frd{}  \r\n! today.";
    assert_eq!(render(encoded), render("Café rain today."));
}
