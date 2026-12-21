use latech_core::{BUNDLED_FONT, Font, compile};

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
fn bundled_pdf_places_mark_with_base_anchor_offsets() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "q\u{0301}");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 2);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    assert!((positions[0].0 - f64::from(line.x)).abs() < 0.0001);
    assert!((positions[0].1 - f64::from(line.y)).abs() < 0.0001);
    assert!((positions[1].0 - (f64::from(line.x) + 429.0 * scale)).abs() < 0.0001);
    assert!((positions[1].1 - (f64::from(line.y) - 37.0 * scale)).abs() < 0.0001);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0001> <0071>");
    find(&pdf, b"<0002> <0301>");
}

#[test]
fn bundled_pdf_places_mark_to_mark_with_previous_mark_anchor() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "q\u{0301}\u{0300}");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 3);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    let expected_x = [0.0, 429.0, 380.0];
    let expected_y = [0.0, -37.0, 168.0];
    for (index, position) in positions.iter().enumerate() {
        assert!(
            (position.0 - (f64::from(line.x) + expected_x[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
        assert!(
            (position.1 - (f64::from(line.y) + expected_y[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0001> <0071>");
    find(&pdf, b"<0002> <0300>");
    find(&pdf, b"<0003> <0301>");
}

#[test]
fn bundled_pdf_places_multiple_marks_on_one_baseline() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "x\u{0323}\u{0301}");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 3);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    let expected = [0.0, 440.0, 447.0];
    let expected_y = [0.0, 3.0, -36.0];
    for (index, position) in positions.iter().enumerate() {
        assert!(
            (position.0 - (f64::from(line.x) + expected[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
        assert!(
            (position.1 - (f64::from(line.y) + expected_y[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    find(&pdf, b"<0001> <0078>");
    find(&pdf, b"<0002> <0301>");
    find(&pdf, b"<0003> <0323>");
}

fn show_codes(content: &str) -> Vec<&str> {
    content
        .lines()
        .filter_map(|line| line.split_once("Tm [<"))
        .map(|(_, rest)| rest.split('>').next().unwrap())
        .collect()
}

#[test]
fn bundled_pdf_reorders_marks_before_canonical_attachment() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "q\u{0301}\u{0323}\u{0300}");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 4);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    let expected = [0.0, 564.0, 429.0, 380.0];
    let expected_y = [0.0, -206.0, -37.0, 168.0];
    for (index, position) in positions.iter().enumerate() {
        assert!(
            (position.0 - (f64::from(line.x) + expected[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
        assert!(
            (position.1 - (f64::from(line.y) + expected_y[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 4);
    assert!(!content.contains("ActualText"));
    assert_eq!(show_codes(content), ["0001", "0004", "0003", "0002"]);
    find(&pdf, b"<0001> <0071>");
    find(&pdf, b"<0002> <0300>");
    find(&pdf, b"<0003> <0301>");
    find(&pdf, b"<0004> <0323>");
}

#[test]
fn bundled_pdf_keeps_stable_order_for_equal_combining_classes() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let (document, pdf) = compile_pdf(&font, "q\u{0300}\u{0301}\u{0323}");
    let positions = tm_positions(&pdf);
    assert_eq!(positions.len(), 4);
    let line = &document.pages[0].lines[0];
    let scale = f64::from(document.font_size) / 1000.0;
    let expected = [0.0, 564.0, 380.0, 429.0];
    let expected_y = [0.0, -206.0, -38.0, -37.0];
    for (index, position) in positions.iter().enumerate() {
        assert!(
            (position.0 - (f64::from(line.x) + expected[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
        assert!(
            (position.1 - (f64::from(line.y) + expected_y[index] * scale)).abs() < 0.0001,
            "{position:?}"
        );
    }
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 4);
    assert!(!content.contains("ActualText"));
    assert_eq!(show_codes(content), ["0001", "0004", "0002", "0003"]);
}
