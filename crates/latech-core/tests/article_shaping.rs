use latech_core::{BUNDLED_FONT, Font, compile};

const CFF_FIXTURE: &[u8] =
    include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");

fn article(body: &str) -> String {
    format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}")
}

#[test]
fn cff_article_lays_out_liga_ligature_as_one_positioned_glyph() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let document = compile(&article("fi"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "fi");
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 1);
    let run = &line.runs[0];
    assert_eq!(run.glyph_id, Some(125));
    assert_eq!((run.range.start, run.range.end), (0, 2));
    assert_eq!(run.x, 0.0);
    assert_eq!(run.y, 0.0);

    let centered = compile(&article(r"\begin{center}fi\end{center}"), &font).unwrap();
    let center_line = &centered.pages[0].lines[0];
    let scale = centered.font_size / 1000.0;
    let width = 556.0 * scale;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.0001);
}

#[test]
fn cff_article_positions_multiple_ligatures_with_source_ranges() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let document = compile(&article("office"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "office");
    assert!(line.positioned);
    let scale = document.font_size / 1000.0;
    let expected = [
        (None, 0, 1, 0.0_f32),
        (Some(123), 1, 4, 500.0),
        (None, 4, 5, 1333.0),
        (None, 5, 6, 1777.0),
    ];
    assert_eq!(line.runs.len(), expected.len());
    for (run, (glyph_id, start, end, x)) in line.runs.iter().zip(expected) {
        assert_eq!(run.glyph_id, glyph_id);
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
    }
}

#[test]
fn cff_article_preserves_gpos_kerning_around_and_on_ligatures() {
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let document = compile(&article("AVff!"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "AVff!");
    assert!(line.positioned);
    let scale = document.font_size / 1000.0;
    let expected = [
        (None, 0, 1, 0.0_f32),
        (None, 1, 2, 639.0),
        (Some(122), 2, 4, 1389.0),
        (None, 4, 5, 2000.0),
    ];
    assert_eq!(line.runs.len(), expected.len());
    for (run, (glyph_id, start, end, x)) in line.runs.iter().zip(expected) {
        assert_eq!(run.glyph_id, glyph_id);
        assert_eq!((run.range.start, run.range.end), (start, end));
        assert!((run.x - x * scale).abs() < 0.0001, "{run:?}");
    }

    let styled = compile(&article(r"\textbf{ffi}"), &font).unwrap();
    let styled_line = &styled.pages[0].lines[0];
    assert_eq!(styled_line.runs.len(), 1);
    let run = &styled_line.runs[0];
    assert_eq!(run.glyph_id, Some(123));
    assert_eq!((run.range.start, run.range.end), (0, 3));
    assert!(run.bold);
}

#[test]
fn bundled_article_without_gsub_keeps_plain_ligature_spelling() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("fi"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "fi");
    assert!(!line.positioned);
    assert!(line.runs.is_empty());
}
