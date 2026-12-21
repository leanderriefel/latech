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

fn assert_tm_positions(document: &latech_core::Document<'_>, pdf: &[u8], expected: &[(f64, f64)]) {
    let positions = tm_positions(pdf);
    assert_eq!(positions.len(), expected.len(), "{positions:?}");
    let line = &document.pages[0].lines[0];
    let unit = f64::from(document.font_size) / 1000.0;
    for (index, &(design_x, design_y)) in expected.iter().enumerate() {
        let x = f64::from(line.x) + design_x * unit;
        let y = f64::from(line.y) + design_y * unit;
        assert!(
            (positions[index].0 - x).abs() < 0.001,
            "glyph {index}: x {} != {x}",
            positions[index].0
        );
        assert!(
            (positions[index].1 - y).abs() < 0.001,
            "glyph {index}: y {} != {y}",
            positions[index].1
        );
    }
}

#[test]
fn synthetic_mark_ligature_pdf_places_component_and_following_marks() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "f\u{0301}fi");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (50.0, 480.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));

    let (document, pdf) = compile_pdf(&font, "ffi\u{0301}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (650.0, 520.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));

    let (document, pdf) = compile_pdf(&font, "f\u{0301}f\u{0308}i");
    assert_tm_positions(
        &document,
        &pdf,
        &[(0.0, 0.0), (50.0, 480.0), (380.0, 520.0)],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
}

#[test]
fn synthetic_mark_ligature_pdf_places_extension_marks_and_mixed_words() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "ab\u{0301}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (380.0, 540.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));

    let (document, pdf) = compile_pdf(&font, "ffi\u{0301} ab\u{0301}");
    assert_tm_positions(
        &document,
        &pdf,
        &[
            (0.0, 0.0),
            (650.0, 520.0),
            (1100.0, 0.0),
            (1350.0, 0.0),
            (1730.0, 540.0),
        ],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 5);
    assert!(!content.contains("ActualText"));
}

#[test]
fn synthetic_mark_ligature_pdf_centers_and_styles_adjusted_widths() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "\\begin{center}ffi\u{0301}\\end{center}");
    let line = &document.pages[0].lines[0];
    let width = 1100.0 * document.font_size / 1000.0;
    let expected_x = 72.0 + (document.page_width - 144.0 - width) / 2.0;
    assert!((line.x - expected_x).abs() < 0.001);
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (650.0, 520.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(content.contains("0 Tr"));

    let (document, pdf) = compile_pdf(&font, "\\textbf{f\u{0301}fi}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (50.0, 480.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(content.contains("2 Tr"));
    assert!(!content.contains("ActualText"));
}
