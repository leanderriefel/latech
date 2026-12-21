use latech_core::{Font, compile};

#[allow(dead_code)]
#[path = "support/shaping_font.rs"]
mod support;

fn article(body: &str) -> String {
    format!(r"\documentclass{{article}}\begin{{document}}{body}\end{{document}}")
}

fn compile_body<'font>(font: &'font Font<'font>, body: &str) -> latech_core::Document<'font> {
    compile(&article(body), font).unwrap()
}

type ExpectedRun = (Option<u16>, (usize, usize), i64, i64);

fn assert_runs(font: &Font<'_>, body: &str, expected: &[ExpectedRun]) {
    let document = compile_body(font, body);
    let line = &document.pages[0].lines[0];
    assert!(line.positioned, "body {body:?}");
    assert_eq!(
        line.runs.len(),
        expected.len(),
        "body {body:?} runs {:#?}",
        line.runs
    );
    let scale = f64::from(document.font_size) / 1000.0;
    for (run, &(glyph_id, (start, end), design_x, design_y)) in line.runs.iter().zip(expected) {
        assert_eq!(run.glyph_id, glyph_id, "body {body:?} run {run:?}");
        assert_eq!(
            (run.range.start, run.range.end),
            (start, end),
            "body {body:?} run {run:?}"
        );
        assert!(
            (f64::from(run.x) - design_x as f64 * scale).abs() < 0.001,
            "body {body:?} x {} != {}",
            run.x,
            design_x as f64 * scale
        );
        assert!(
            (f64::from(run.y) - design_y as f64 * scale).abs() < 0.001,
            "body {body:?} y {} != {}",
            run.y,
            design_y as f64 * scale
        );
    }
}

#[test]
fn synthetic_mark_to_ligature_matches_harfbuzz_components_and_offsets() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.glyph('\u{0301}').unwrap().id, 7);
    assert_eq!(font.glyph('\u{0308}').unwrap().id, 8);

    assert_runs(&font, "ffi", &[(Some(9), (0, 3), 0, 0)]);
    assert_runs(
        &font,
        "f\u{0301}fi",
        &[(Some(9), (0, 5), 0, 0), (None, (1, 3), 50, 480)],
    );
    assert_runs(
        &font,
        "f\u{0308}fi",
        &[(Some(9), (0, 5), 0, 0), (None, (1, 3), 60, 500)],
    );
    assert_runs(
        &font,
        "ff\u{0301}i",
        &[(Some(9), (0, 5), 0, 0), (None, (2, 4), 370, 500)],
    );
    assert_runs(
        &font,
        "ffi\u{0301}",
        &[(Some(9), (0, 3), 0, 0), (None, (3, 5), 650, 520)],
    );
    assert_runs(
        &font,
        "ffi\u{0308}",
        &[(Some(9), (0, 3), 0, 0), (None, (3, 5), 660, 540)],
    );
    assert_runs(
        &font,
        "f\u{0301}i",
        &[(Some(10), (0, 4), 0, 0), (None, (1, 3), 40, 460)],
    );
    assert_runs(
        &font,
        "fi\u{0301}",
        &[(Some(10), (0, 2), 0, 0), (None, (2, 4), 260, 480)],
    );
    assert_runs(
        &font,
        "f\u{0301}\u{0308}fi",
        &[
            (Some(9), (0, 7), 0, 0),
            (None, (1, 3), 50, 480),
            (None, (3, 5), 50, 600),
        ],
    );
    assert_runs(
        &font,
        "f\u{0301}f\u{0308}i",
        &[
            (Some(9), (0, 7), 0, 0),
            (None, (1, 3), 50, 480),
            (None, (4, 6), 380, 520),
        ],
    );
    assert_runs(
        &font,
        "ffi\u{0301}\u{0308}",
        &[
            (Some(9), (0, 3), 0, 0),
            (None, (3, 5), 650, 520),
            (None, (5, 7), 650, 640),
        ],
    );
    assert_runs(
        &font,
        "ffl\u{0301}",
        &[(Some(11), (0, 3), 0, 0), (None, (3, 5), 760, 600)],
    );
    assert_runs(
        &font,
        "ab\u{0301}",
        &[(Some(12), (0, 2), 0, 0), (None, (2, 4), 380, 540)],
    );
    assert_runs(
        &font,
        "ab\u{0308}",
        &[(Some(12), (0, 2), 0, 0), (None, (2, 4), 900, 0)],
    );
}

#[test]
fn synthetic_mark_ligature_extension_and_mixed_words_match_harfbuzz() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "a\u{0301}b",
        &[(Some(12), (0, 4), 0, 0), (None, (1, 3), 60, 530)],
    );
    assert_runs(
        &font,
        "f\u{0301}fl",
        &[(Some(11), (0, 5), 0, 0), (None, (1, 3), 100, 580)],
    );
    assert_runs(
        &font,
        "ffi\u{0301} ab\u{0301}",
        &[
            (Some(9), (0, 3), 0, 0),
            (None, (3, 5), 650, 520),
            (None, (5, 6), 1100, 0),
            (Some(12), (6, 8), 1350, 0),
            (None, (8, 10), 1730, 540),
        ],
    );
    assert_runs(
        &font,
        "f\u{0301}\u{0308}fi",
        &[
            (Some(9), (0, 7), 0, 0),
            (None, (1, 3), 50, 480),
            (None, (3, 5), 50, 600),
        ],
    );
}

#[test]
fn synthetic_mark_ligature_layout_centering_and_bold() {
    let bytes = support::build_mark_ligature_font();
    let font = Font::parse(&bytes).unwrap();

    let centered = compile_body(&font, "\\begin{center}ffi\u{0301}\\end{center}");
    let center_line = &centered.pages[0].lines[0];
    let width = 1100.0 * centered.font_size / 1000.0;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.001);
    assert_eq!(center_line.runs.len(), 2);

    let styled = compile_body(&font, "\\textbf{f\u{0301}fi}");
    let styled_line = &styled.pages[0].lines[0];
    assert!(styled_line.positioned);
    assert_eq!(styled_line.runs.len(), 2);
    assert_eq!(styled_line.runs[0].glyph_id, Some(9));
    assert_eq!(
        (
            styled_line.runs[1].range.start,
            styled_line.runs[1].range.end
        ),
        (1, 3)
    );
}
