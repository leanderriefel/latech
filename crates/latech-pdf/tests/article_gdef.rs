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
fn synthetic_gdef_pdf_places_marks_across_ignored_mark_kerns() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();
    let (document, pdf) = compile_pdf(&font, "W\u{0300}V");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (290.0, 680.0), (480.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0057>");
    find(&pdf, b"<0300>");
    find(&pdf, b"<0056>");
}

#[test]
fn synthetic_gdef_pdf_places_filtered_and_stacked_marks() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "B\u{0327}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (230.0, 620.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0327>");

    let (document, pdf) = compile_pdf(&font, "D\u{0303}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (150.0, 600.0)]);
    find(&pdf, b"<0303>");

    let (document, pdf) = compile_pdf(&font, "B\u{0300}\u{0300}");
    assert_tm_positions(
        &document,
        &pdf,
        &[(0.0, 0.0), (240.0, 620.0), (440.0, 1260.0)],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    find(&pdf, b"<0300>");
}

#[test]
fn synthetic_gdef_pdf_places_ligatures_and_substituted_marks() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "XY");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 1);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<00580059>");

    let (document, pdf) = compile_pdf(&font, "X\u{0300}Y");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (440.0, 720.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<005803000059>");
    find(&pdf, b"<0300>");

    let (document, pdf) = compile_pdf(&font, "X\u{0301}Y");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (430.0, 720.0)]);
    find(&pdf, b"<005803010059>");
    find(&pdf, b"<0301>");

    let (document, pdf) = compile_pdf(&font, "X\u{0308}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (260.0, 700.0)]);
    find(&pdf, b"<0308>");
}

#[test]
fn synthetic_gdef_pdf_places_contextual_substitutions_with_filtered_marks() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "X\u{0300}V");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (250.0, 690.0), (400.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0058>");
    find(&pdf, b"<0300>");
    find(&pdf, b"<0056>");

    let (document, pdf) = compile_pdf(&font, "CWC");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (400.0, 0.0), (980.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    find(&pdf, b"<0043>");
    find(&pdf, b"<0057>");
}
