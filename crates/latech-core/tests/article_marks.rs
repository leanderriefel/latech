use latech_core::{BUNDLED_FONT, Font, compile};

const CFF_FIXTURE: &[u8] =
    include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");

fn article(body: &str) -> String {
    format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}")
}

#[test]
fn bundled_article_positions_mark_to_base_attachment() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("q\u{0301}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "q\u{0301}");
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 2);
    let scale = document.font_size / 1000.0;
    let base = &line.runs[0];
    assert_eq!(base.glyph_id, None);
    assert_eq!((base.range.start, base.range.end), (0, 1));
    assert_eq!(base.x, 0.0);
    assert_eq!(base.y, 0.0);
    let mark = &line.runs[1];
    assert_eq!(mark.glyph_id, None);
    assert_eq!((mark.range.start, mark.range.end), (1, 3));
    assert!((mark.x - 429.0 * scale).abs() < 0.0001, "{mark:?}");
    assert!((mark.y + 37.0 * scale).abs() < 0.0001, "{mark:?}");

    let centered = compile(&article("\\begin{center}q\u{0301}\\end{center}"), &font).unwrap();
    let center_line = &centered.pages[0].lines[0];
    let width = 503.0 * centered.font_size / 1000.0;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.0001);
}

#[test]
fn bundled_article_positions_multiple_marks_on_one_base() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("x\u{0323}\u{0301}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "x\u{0323}\u{0301}");
    assert!(line.positioned);
    let scale = document.font_size / 1000.0;
    let expected = [
        (0, 1, 0.0_f32, 0.0_f32),
        (1, 3, 440.0, 3.0),
        (3, 5, 447.0, -36.0),
    ];
    assert_eq!(line.runs.len(), expected.len());
    for (run, (start, end, x, y)) in line.runs.iter().zip(expected) {
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert_eq!(run.glyph_id, None);
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
        assert!((run.y - y * scale).abs() < 0.0001, "{run:?}");
    }
}

#[test]
fn bundled_article_positions_mark_to_mark_attachment() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("q\u{0301}\u{0300}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "q\u{0301}\u{0300}");
    assert!(line.positioned);
    let scale = document.font_size / 1000.0;
    let expected = [
        (0, 1, 0.0_f32, 0.0_f32),
        (1, 3, 429.0, -37.0),
        (3, 5, 380.0, 168.0),
    ];
    assert_eq!(line.runs.len(), expected.len());
    for (run, (start, end, x, y)) in line.runs.iter().zip(expected) {
        assert_eq!(run.glyph_id, None);
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
        assert!((run.y - y * scale).abs() < 0.0001, "{run:?}");
    }

    let centered = compile(
        &article("\\begin{center}q\u{0301}\u{0300}\\end{center}"),
        &font,
    )
    .unwrap();
    let center_line = &centered.pages[0].lines[0];
    let width = 503.0 * centered.font_size / 1000.0;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.0001);

    let styled = compile(&article("\\textbf{q\u{0301}\u{0300}}"), &font).unwrap();
    let styled_line = &styled.pages[0].lines[0];
    assert!(styled_line.positioned);
    assert_eq!(styled_line.runs.len(), 3);
    assert!(styled_line.runs.iter().all(|run| run.bold));
    let scale = styled.font_size / 1000.0;
    assert!((styled_line.runs[2].x - 380.0 * scale).abs() < 0.0001);
    assert!((styled_line.runs[2].y - 168.0 * scale).abs() < 0.0001);
}

#[test]
fn bundled_article_keeps_mark_attachment_in_styled_text() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("\\textbf{q\u{0301}}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 2);
    assert!(line.runs.iter().all(|run| run.bold));
    let scale = document.font_size / 1000.0;
    assert!((line.runs[1].x - 429.0 * scale).abs() < 0.0001);
    assert!((line.runs[1].y + 37.0 * scale).abs() < 0.0001);
}

#[test]
fn bundled_article_reorders_marks_by_canonical_combining_class() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("q\u{0301}\u{0323}\u{0300}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "q\u{0301}\u{0323}\u{0300}");
    assert!(line.positioned);
    let scale = document.font_size / 1000.0;
    let expected = [
        (0, 1, 0.0_f32, 0.0_f32),
        (3, 5, 564.0, -206.0),
        (1, 3, 429.0, -37.0),
        (5, 7, 380.0, 168.0),
    ];
    assert_eq!(line.runs.len(), expected.len());
    for (run, (start, end, x, y)) in line.runs.iter().zip(expected) {
        assert_eq!(run.glyph_id, None);
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
        assert!((run.y - y * scale).abs() < 0.0001, "{run:?}");
    }

    let centered = compile(
        &article("\\begin{center}q\u{0301}\u{0323}\\end{center}"),
        &font,
    )
    .unwrap();
    let center_line = &centered.pages[0].lines[0];
    let width = 503.0 * centered.font_size / 1000.0;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.0001);
    let expected = [
        (0, 1, 0.0_f32, 0.0_f32),
        (3, 5, 564.0, -206.0),
        (1, 3, 429.0, -37.0),
    ];
    assert_eq!(center_line.runs.len(), expected.len());
    let scale = centered.font_size / 1000.0;
    for (run, (start, end, x, y)) in center_line.runs.iter().zip(expected) {
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
        assert!((run.y - y * scale).abs() < 0.0001, "{run:?}");
    }

    let styled = compile(&article("\\textbf{q\u{0301}\u{0323}\u{0300}}"), &font).unwrap();
    let styled_line = &styled.pages[0].lines[0];
    assert_eq!(styled_line.runs.len(), 4);
    assert!(styled_line.runs.iter().all(|run| run.bold));
    let expected = [
        (0, 1, 0.0_f32, 0.0_f32),
        (3, 5, 564.0, -206.0),
        (1, 3, 429.0, -37.0),
        (5, 7, 380.0, 168.0),
    ];
    let scale = styled.font_size / 1000.0;
    for (run, (start, end, x, y)) in styled_line.runs.iter().zip(expected) {
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
        assert!((run.y - y * scale).abs() < 0.0001, "{run:?}");
    }
}

#[test]
fn unsupported_or_unattached_combining_marks_are_rejected() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let error = compile(&article("\u{0301}"), &font).unwrap_err();
    assert!(
        error.message.contains("requires a preceding base"),
        "{}",
        error.message
    );
    let error = compile(&article("a \u{0301}"), &font).unwrap_err();
    assert!(
        error.message.contains("requires a preceding base"),
        "{}",
        error.message
    );
    let error = compile(&article("q\u{0327}"), &font).unwrap_err();
    assert!(
        error
            .message
            .contains("no GPOS mark attachment for base U+0071"),
        "{}",
        error.message
    );
    let error = compile(&article("\\textbf{q}\u{0301}"), &font).unwrap_err();
    assert!(
        error.message.contains("requires a preceding base"),
        "{}",
        error.message
    );

    let cff = Font::parse(CFF_FIXTURE).unwrap();
    let error = compile(&article("q\u{0301}"), &cff).unwrap_err();
    assert!(
        error.message.contains("unsupported text glyph U+0301"),
        "{}",
        error.message
    );
}
