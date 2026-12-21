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
fn synthetic_reverse_pdf_places_substituted_glyphs_in_reverse_order() {
    let bytes = support::build_reverse_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "ABC");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (500.0, 0.0), (1030.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 3);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0041>");
    find(&pdf, b"<0042>");
    find(&pdf, b"<0043>");

    let (document, pdf) = compile_pdf(&font, "HJ");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (550.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    find(&pdf, b"<0048>");
    find(&pdf, b"<004A>");

    let (document, pdf) = compile_pdf(&font, "ST");
    assert_tm_positions(&document, &pdf, &[(0.0, 0.0), (540.0, 0.0)]);
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 2);
    find(&pdf, b"<0053>");
    find(&pdf, b"<0054>");
}

#[test]
fn synthetic_reverse_pdf_places_filtered_marks_and_ligature_free_glyphs() {
    let bytes = support::build_reverse_font();
    let font = Font::parse(&bytes).unwrap();

    let (document, pdf) = compile_pdf(&font, "C\u{0301}D\u{0301}E");
    assert_tm_positions(
        &document,
        &pdf,
        &[
            (0.0, 0.0),
            (240.0, 450.0),
            (520.0, 0.0),
            (760.0, 450.0),
            (1020.0, 0.0),
        ],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 5);
    assert!(!content.contains("ActualText"));
    find(&pdf, b"<0043>");
    find(&pdf, b"<0044>");
    find(&pdf, b"<0045>");
    find(&pdf, b"<0301>");

    let (document, pdf) = compile_pdf(&font, "O\u{0308}P\u{0308}Q");
    assert_tm_positions(
        &document,
        &pdf,
        &[
            (0.0, 0.0),
            (240.0, 450.0),
            (640.0, 0.0),
            (880.0, 450.0),
            (1310.0, 0.0),
        ],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 5);
    find(&pdf, b"<004F>");
    find(&pdf, b"<0050>");
    find(&pdf, b"<0051>");
    find(&pdf, b"<0308>");

    let (document, pdf) = compile_pdf(&font, "O\u{0301}P\u{0301}Q");
    assert_tm_positions(
        &document,
        &pdf,
        &[
            (0.0, 0.0),
            (240.0, 450.0),
            (640.0, 0.0),
            (880.0, 450.0),
            (1290.0, 0.0),
        ],
    );
    let content = std::str::from_utf8(first_page_content(&pdf)).unwrap();
    assert_eq!(content.matches(" Tm ").count(), 5);
    find(&pdf, b"<0301>");
}
