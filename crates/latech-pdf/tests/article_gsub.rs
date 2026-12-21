use latech_core::{Font, compile};

#[allow(dead_code)]
#[path = "../../latech-core/tests/support/shaping_font.rs"]
mod support;

fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("marker exists")
}

fn first_page_content(pdf: &[u8]) -> &[u8] {
    let page = &pdf[find(pdf, b"/Type /Page ")..];
    let contents = find(page, b"/Contents ") + b"/Contents ".len();
    let number = page[contents..]
        .split(|&byte| byte == b' ')
        .next()
        .expect("content object number");
    let number = std::str::from_utf8(number).unwrap();
    let marker = format!("{number} 0 obj\n");
    let object = find(pdf, marker.as_bytes());
    let stream = object + find(&pdf[object..], b"stream\n") + b"stream\n".len();
    let end = stream + find(&pdf[stream..], b"\nendstream");
    &pdf[stream..end]
}

fn tm_positions(pdf: &[u8]) -> Vec<(f64, f64)> {
    let content = std::str::from_utf8(first_page_content(pdf)).unwrap();
    let mut positions = Vec::new();
    for line in content.lines() {
        let Some(marker) = line.find(" Tm ") else {
            continue;
        };
        let numbers = line[..marker]
            .split_whitespace()
            .filter_map(|token| token.parse::<f64>().ok())
            .collect::<Vec<_>>();
        assert!(numbers.len() >= 2, "{line}");
        positions.push((numbers[numbers.len() - 2], numbers[numbers.len() - 1]));
    }
    positions
}

fn compile_pdf<'font>(
    font: &'font Font<'font>,
    body: &str,
) -> (latech_core::Document<'font>, Vec<u8>) {
    let source = format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}");
    let document = compile(&source, font).unwrap();
    let pdf = latech_pdf::render(&document, font).unwrap();
    (document, pdf)
}

#[test]
fn synthetic_pdf_multiple_substitution_places_two_glyphs_with_actual_text() {
    let bytes = support::build_gsub_font();
    let font = Font::parse(&bytes).unwrap();
    let (document, pdf) = compile_pdf(&font, "C");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 2);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    assert!((positions[0].0 - f64::from(line.x)).abs() < 0.0001);
    assert!((positions[1].0 - (f64::from(line.x) + 500.0 * scale)).abs() < 0.0001);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(content.contains("/ActualText <FEFF0043> >> BDC"));
    find(&pdf, b"<0043>");
}

#[test]
fn synthetic_pdf_single_alternate_ligature_and_contextual_use_substituted_glyphs() {
    let bytes = support::build_gsub_font();
    let font = Font::parse(&bytes).unwrap();

    let (_, single_pdf) = compile_pdf(&font, "A");
    let positions = tm_positions(&single_pdf);
    assert_eq!(positions.len(), 1);
    let content = std::str::from_utf8(first_page_content(&single_pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    find(&single_pdf, b"<0041>");

    let (_, alternate_pdf) = compile_pdf(&font, "F");
    assert_eq!(tm_positions(&alternate_pdf).len(), 1);
    find(&alternate_pdf, b"<0046>");

    let (_, ligature_pdf) = compile_pdf(&font, "XY");
    assert_eq!(tm_positions(&ligature_pdf).len(), 1);
    let content = std::str::from_utf8(first_page_content(&ligature_pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    find(&ligature_pdf, b"<00580059>");

    let (_, contextual_pdf) = compile_pdf(&font, "BD");
    assert_eq!(tm_positions(&contextual_pdf).len(), 2);
    let content = std::str::from_utf8(first_page_content(&contextual_pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    find(&contextual_pdf, b"<0042>");
    find(&contextual_pdf, b"<0044>");
}
