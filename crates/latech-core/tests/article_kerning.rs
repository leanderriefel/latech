use latech_core::{BUNDLED_FONT, Font, compile};

fn article(body: &str) -> String {
    format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}")
}

#[test]
fn article_positions_kerning_pairs_from_bundled_gpos() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("AVAV"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "AVAV");
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 4);
    let scale = document.font_size / 1000.0;
    let expected = [0.0, 583.0, 1123.0, 1706.0];
    for (run, &units) in line.runs.iter().zip(&expected) {
        assert_eq!(run.glyph_id, None);
        assert_eq!(run.range.start + 1, run.range.end);
        assert!((run.x - units * scale).abs() < 0.0001, "{run:?}");
    }
}

#[test]
fn article_kerning_changes_line_width_and_alignment() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article(r"\begin{center}AV\end{center}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    let base = document.font_size;
    let kerned_width = (583.0 + 652.0) / 1000.0 * base;
    let expected = 72.0 + (document.page_width - 144.0 - kerned_width) / 2.0;
    assert!(
        (line.x - expected).abs() < 0.0001,
        "{} vs {expected}",
        line.x
    );
    let unkerned_width = (695.0 + 652.0) / 1000.0 * base;
    let unkerned_x = 72.0 + (document.page_width - 144.0 - unkerned_width) / 2.0;
    assert!((line.x - unkerned_x).abs() > 0.001);
}

#[test]
fn spaces_reset_pair_shaping_and_keep_plain_lines_compact() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article("A V"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert_eq!(line.text, "A V");
    assert!(!line.positioned);
    assert!(line.runs.is_empty());
}

#[test]
fn article_styled_run_keeps_kerning_positions() {
    let font = Font::parse(BUNDLED_FONT).unwrap();
    let document = compile(&article(r"\textbf{{AV}}"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 2);
    assert!(line.runs.iter().all(|run| run.bold));
    let scale = document.font_size / 1000.0;
    assert!((line.runs[1].x - 583.0 * scale).abs() < 0.0001);
}

#[test]
fn cff_font_pair_format_one_also_kerns_article_text() {
    const CFF_FIXTURE: &[u8] =
        include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");
    let font = Font::parse(CFF_FIXTURE).unwrap();
    let document = compile(&article("AV"), &font).unwrap();
    let line = &document.pages[0].lines[0];
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 2);
    let scale = document.font_size / 1000.0;
    assert!((line.runs[1].x - 639.0 * scale).abs() < 0.0001);
}
