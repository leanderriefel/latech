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
fn synthetic_reverse_chaining_substitutes_like_harfbuzz() {
    let bytes = support::build_reverse_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(
        &font,
        "ABC",
        &[
            (None, (0, 1), 0, 0),
            (Some(5), (1, 2), 500, 0),
            (None, (2, 3), 1030, 0),
        ],
    );
    assert_runs(&font, "AB", &[]);
    assert_runs(&font, "BC", &[]);
    assert_runs(
        &font,
        "GG",
        &[(Some(10), (0, 1), 0, 0), (Some(10), (1, 2), 580, 0)],
    );
    assert_runs(
        &font,
        "CDE",
        &[
            (None, (0, 1), 0, 0),
            (Some(2), (1, 2), 520, 0),
            (None, (2, 3), 1020, 0),
        ],
    );
    assert_runs(
        &font,
        "KLM",
        &[
            (None, (0, 1), 0, 0),
            (Some(15), (1, 2), 600, 0),
            (None, (2, 3), 1230, 0),
        ],
    );
    assert_runs(
        &font,
        "ST",
        &[(Some(6), (0, 1), 0, 0), (None, (1, 2), 540, 0)],
    );
    assert_runs(&font, "S", &[]);
    assert_runs(
        &font,
        "UV",
        &[(Some(6), (0, 1), 0, 0), (Some(7), (1, 2), 540, 0)],
    );
}

#[test]
fn synthetic_reverse_chaining_runs_backwards_before_lookahead() {
    let bytes = support::build_reverse_font();
    let font = Font::parse(&bytes).unwrap();
    assert_runs(
        &font,
        "HJ",
        &[(Some(7), (0, 1), 0, 0), (Some(10), (1, 2), 550, 0)],
    );
}

#[test]
fn synthetic_reverse_chaining_honors_lookup_flags_and_attaches_marks() {
    let bytes = support::build_reverse_font();
    let font = Font::parse(&bytes).unwrap();
    assert_runs(
        &font,
        "C\u{0301}D\u{0301}E",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 240, 450),
            (Some(2), (3, 4), 520, 0),
            (None, (4, 6), 760, 450),
            (None, (6, 7), 1020, 0),
        ],
    );
    assert_runs(
        &font,
        "K\u{0301}LM",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 240, 450),
            (None, (3, 4), 600, 0),
            (None, (4, 5), 1210, 0),
        ],
    );
    assert_runs(
        &font,
        "O\u{0308}P\u{0308}Q",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 240, 450),
            (Some(19), (3, 4), 640, 0),
            (None, (4, 6), 880, 450),
            (None, (6, 7), 1310, 0),
        ],
    );
    assert_runs(
        &font,
        "O\u{0301}P\u{0301}Q",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 240, 450),
            (None, (3, 4), 640, 0),
            (None, (4, 6), 880, 450),
            (None, (6, 7), 1290, 0),
        ],
    );
}
