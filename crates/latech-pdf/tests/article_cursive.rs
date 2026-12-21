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
fn synthetic_cursive_pdf_places_chained_and_mark_skipped_glyphs() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "ABC");
    assert_tm_positions(
        &document,
        &pdf,
        &[(0.0, 0.0), (340.0, 70.0), (680.0, 110.0)],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0041>");
    find(&pdf, b"<0042>");
    find(&pdf, b"<0043>");

    let (document, pdf) = compile_pdf(&font, "W\u{0301}X");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (250.0, 500.0), (370.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0057>");
    find(&pdf, b"<0301>");
    find(&pdf, b"<0058>");
}

#[test]
fn synthetic_cursive_pdf_places_mark_above_attached_base_offset() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "AB\u{0301}");
    assert_tm_positions(
        &document,
        &pdf,
        &[(0.0, 0.0), (340.0, 70.0), (590.0, 570.0)],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0301>");
}

#[test]
fn synthetic_cursive_pdf_honors_lookup_flag_centering_and_bold() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "UV");
    assert_tm_positions(&document, &pdf, &[(0.0, -20.0), (340.0, 0.0)]);
    assert_eq!(
        std::str::from_utf8(first_page_content(&pdf))
            .unwrap()
            .matches(" Tm ")
            .count(),
        2
    );

    let (document, pdf) = compile_pdf(&font, "\\begin{center}ABC\\end{center}");
    let line = &document.pages[0].lines[0];
    let width = 1200.0 * document.font_size / 1000.0;
    let expected_x = 72.0 + (document.page_width - 144.0 - width) / 2.0;
    assert!((line.x - expected_x).abs() < 0.001);
    assert_tm_positions(
        &document,
        &pdf,
        &[(0.0, 0.0), (340.0, 70.0), (680.0, 110.0)],
    );
    assert_eq!(
        std::str::from_utf8(first_page_content(&pdf))
            .unwrap()
            .matches(" Tm ")
            .count(),
        3
    );

    let (document, pdf) = compile_pdf(&font, "\\textbf{AB}");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (340.0, 70.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    assert!(content.contains("2 Tr"));
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0041>");
    find(&pdf, b"<0042>");
}
