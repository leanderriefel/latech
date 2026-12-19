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
fn cff_pdf_embeds_and_places_liga_ligature_glyph_once() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let (document, pdf) = compile_pdf(&font, "fi");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 1, "ligature is one painted glyph");
    let expected_x = f64::from(document.pages[0].lines[0].x);
    assert!((positions[0] - expected_x).abs() < 0.0001);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    assert!(content.contains("[<0001>] TJ"));
    assert!(!content.contains("ET Q\nq "));
    find(&pdf, b"/Subtype /OpenType");
    find(&pdf, b"<0001> 125\n");
    find(&pdf, b"/W [ 125 [ 556.00000000 ] ]");
    find(&pdf, b"<0001> <00660069>");
}

#[test]
fn cff_pdf_places_ligature_sequences_and_kerning_advances() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let (document, pdf) = compile_pdf(&font, "AVff!");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 4);
    let scale = f64::from(document.font_size) / 1000.0;
    for (actual, expected) in positions.windows(2).zip([639.0, 750.0, 611.0]) {
        let distance = actual[1] - actual[0];
        assert!(
            (distance - expected * scale).abs() < 0.0001,
            "{distance} vs {}",
            expected * scale
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    assert!(content.contains("[<0004>] TJ"));
    find(&pdf, b"<0004> <00660066>");
}

#[test]
fn cff_pdf_places_ffi_digraph_with_multi_scalar_to_unicode() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let (document, pdf) = compile_pdf(&font, "office");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 4);
    let scale = f64::from(document.font_size) / 1000.0;
    for (actual, expected) in positions.windows(2).zip([500.0, 833.0, 444.0]) {
        let distance = actual[1] - actual[0];
        assert!(
            (distance - expected * scale).abs() < 0.0001,
            "{distance} vs {}",
            expected * scale
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert!(!content.contains("ActualText"));
    assert!(content.contains("[<0004>] TJ"));
    find(&pdf, b"<0004> <006600660069>");
}

#[test]
fn cff_pdf_alias_bearing_document_keeps_ligature_actual_text_spans() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let (document, pdf) = compile_pdf(&font, "fi \u{FB01}");
    let positions = tm_x_positions(&pdf);
    assert_eq!(positions.len(), 3);
    let scale = f64::from(document.font_size) / 1000.0;
    for (actual, expected) in positions.windows(2).zip([556.0, 333.0]) {
        let distance = actual[1] - actual[0];
        assert!(
            (distance - expected * scale).abs() < 0.0001,
            "{distance} vs {}",
            expected * scale
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert!(content.contains("/ActualText <FEFF00660069> >> BDC"));
    assert!(content.contains("/ActualText <FEFFFB01> >> BDC"));
}

#[test]
fn bundled_pdf_without_gsub_keeps_single_plain_text_matrix_for_fi() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (_, pdf) = compile_pdf(&font, "fi");
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 1);
    assert!(!content.contains("ActualText"));
}
