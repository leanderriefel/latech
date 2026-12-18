use latech_core::{BUNDLED_FONT, Font, compile};

const CFF_FIXTURE: &[u8] =
    include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");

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

fn tm_x_positions(pdf: &[u8]) -> Vec<f64> {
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
        positions.push(numbers[numbers.len() - 2]);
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
fn bundled_pdf_places_kerned_glyphs_at_shaped_positions() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "AVAV");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 4, "positioned glyphs must each carry Tm");
    let scale = f64::from(document.font_size) / 1000.0;
    for (actual, expected) in positions.windows(2).zip([583.0, 540.0, 583.0]) {
        let distance = actual[1] - actual[0];
        assert!(
            (distance - expected * scale).abs() < 0.0001,
            "{distance} vs {}",
            expected * scale
        );
    }
}

#[test]
fn cff_pdf_places_kerned_glyphs_at_shaped_positions() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let (document, pdf) = compile_pdf(&font, "AV");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 2);
    let scale = f64::from(document.font_size) / 1000.0;
    let distance = positions[1] - positions[0];
    assert!(
        (distance - 639.0 * scale).abs() < 0.0001,
        "{distance} vs {}",
        639.0 * scale
    );
}

#[test]
fn unkerned_plain_text_keeps_the_existing_single_text_run_path() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (_, pdf) = compile_pdf(&font, "A V");
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert!(content.contains(" Tj ") || content.contains(" TJ "));
    assert_eq!(
        content.matches(" Tm ").count(),
        1,
        "plain lines should use one text matrix, not one per glyph"
    );
}
