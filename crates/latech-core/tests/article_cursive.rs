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
    if expected.is_empty() {
        assert!(!line.positioned, "body {body:?}");
        assert!(line.runs.is_empty(), "body {body:?}");
        return;
    }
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
fn synthetic_cursive_attachment_matches_harfbuzz_advances_and_offsets() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "AB",
        &[(None, (0, 1), 0, 0), (None, (1, 2), 340, 70)],
    );
    assert_runs(
        &font,
        "ABC",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 340, 70),
            (None, (2, 3), 680, 110),
        ],
    );
    assert_runs(
        &font,
        "ABDE",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 340, 70),
            (None, (2, 3), 690, 40),
            (None, (3, 4), 1220, 0),
        ],
    );
    assert_runs(
        &font,
        "EA",
        &[(None, (0, 1), 0, 0), (None, (1, 2), 250, -10)],
    );
    assert_runs(&font, "DE", &[]);
    assert_runs(&font, "A", &[]);
}

#[test]
fn synthetic_cursive_right_to_left_lookup_flag_and_mark_skipping() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "UV",
        &[(None, (0, 1), 0, -20), (None, (1, 2), 340, 0)],
    );
    assert_runs(
        &font,
        "VU",
        &[(None, (0, 1), 0, 40), (None, (1, 2), 270, 0)],
    );
    assert_runs(&font, "WX", &[(None, (0, 1), 0, 0), (None, (1, 2), 370, 0)]);
    assert_runs(
        &font,
        "W\u{0301}X",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 250, 500),
            (None, (3, 4), 370, 0),
        ],
    );
}

#[test]
fn synthetic_cursive_mark_attachment_includes_attached_base_y_offset() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "AB\u{0301}",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 340, 70),
            (None, (2, 4), 590, 570),
        ],
    );
    assert_runs(
        &font,
        "EB\u{0301}",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 260, -70),
            (None, (2, 4), 510, 430),
        ],
    );
    assert_runs(
        &font,
        "BA\u{0301}",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 310, 10),
            (None, (2, 4), 560, 510),
        ],
    );
}

#[test]
fn synthetic_cursive_layout_keeps_adjusted_widths_in_words_styles_and_centering() {
    let bytes = support::build_cursive_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "AB CD",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 340, 70),
            (None, (2, 3), 850, 0),
            (None, (3, 4), 1100, 0),
            (None, (4, 5), 1430, 40),
        ],
    );

    let centered = compile_body(&font, "\\begin{center}ABC\\end{center}");
    let center_line = &centered.pages[0].lines[0];
    let width = 1200.0 * centered.font_size / 1000.0;
    let expected_x = 72.0 + (centered.page_width - 144.0 - width) / 2.0;
    assert!((center_line.x - expected_x).abs() < 0.001);
    assert_eq!(center_line.runs.len(), 3);

    let styled = compile_body(&font, "\\textbf{AB}");
    let styled_line = &styled.pages[0].lines[0];
    assert!(styled_line.positioned);
    assert_eq!(styled_line.runs.len(), 2);
    assert!(styled_line.runs.iter().all(|run| run.bold));
    let scale = f64::from(styled.font_size) / 1000.0;
    assert!((f64::from(styled_line.runs[1].x) - 340.0 * scale).abs() < 0.001);
    assert!((f64::from(styled_line.runs[1].y) - 70.0 * scale).abs() < 0.001);
}
