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
fn synthetic_gdef_lookup_flags_shape_like_harfbuzz() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();

    assert_runs(&font, "XY", &[(Some(9), (0, 2), 0, 0)]);
    assert_runs(
        &font,
        "X\u{0300}Y",
        &[(Some(9), (0, 4), 0, 0), (None, (1, 3), 440, 720)],
    );
    assert_runs(
        &font,
        "X\u{0301}Y",
        &[(Some(9), (0, 4), 0, 0), (Some(15), (1, 3), 430, 720)],
    );
    assert_runs(
        &font,
        "X\u{0303}Y",
        &[(Some(9), (0, 4), 0, 0), (None, (1, 3), 400, 720)],
    );
    assert_runs(
        &font,
        "V\u{0301}W",
        &[(Some(12), (0, 4), 0, 0), (Some(15), (1, 3), 380, 710)],
    );
    assert_runs(&font, "BD", &[(Some(12), (0, 2), 0, 0)]);
    assert_runs(
        &font,
        "B\u{0327}D",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 230, 620),
            (None, (3, 4), 640, 0),
        ],
    );

    assert_runs(
        &font,
        "X\u{0301}",
        &[(None, (0, 1), 0, 0), (Some(15), (1, 3), 280, 700)],
    );
    assert_runs(
        &font,
        "X\u{0300}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 290, 700)],
    );
    assert_runs(
        &font,
        "X\u{0308}",
        &[(None, (0, 1), 0, 0), (Some(17), (1, 3), 260, 700)],
    );
    assert_runs(
        &font,
        "X\u{0302}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 260, 700)],
    );
    assert_runs(
        &font,
        "X\u{0303}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 250, 700)],
    );

    assert_runs(
        &font,
        "W\u{0300}V",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 290, 680),
            (None, (3, 4), 480, 0),
        ],
    );
    assert_runs(
        &font,
        "B\u{0327}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 230, 620)],
    );
    assert_runs(
        &font,
        "D\u{0327}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 180, 600)],
    );
    assert_runs(
        &font,
        "D\u{0303}",
        &[(None, (0, 1), 0, 0), (None, (1, 3), 150, 600)],
    );
    assert_runs(
        &font,
        "B\u{0300}\u{0300}",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 240, 620),
            (None, (3, 5), 440, 1260),
        ],
    );
    assert_runs(
        &font,
        "W\u{0300}\u{0327}V",
        &[
            (None, (0, 1), 0, 0),
            (None, (3, 5), 280, 680),
            (None, (1, 3), 490, 1330),
            (None, (5, 6), 480, 0),
        ],
    );

    assert_runs(
        &font,
        "X\u{0300}V",
        &[
            (Some(10), (0, 1), 0, 0),
            (None, (1, 3), 250, 690),
            (None, (3, 4), 400, 0),
        ],
    );
    assert_runs(
        &font,
        "X\u{0308}V",
        &[
            (Some(10), (0, 1), 0, 0),
            (Some(17), (1, 3), 220, 690),
            (None, (3, 4), 400, 0),
        ],
    );
    assert_runs(
        &font,
        "X\u{0300}W",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 290, 700),
            (None, (3, 4), 600, 0),
        ],
    );
    assert_runs(
        &font,
        "YLW",
        &[
            (Some(11), (0, 1), 0, 0),
            (None, (1, 2), 450, 0),
            (None, (2, 3), 1350, 0),
        ],
    );
    assert_runs(
        &font,
        "Y\u{0300}W",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 3), 270, 650),
            (None, (3, 4), 550, 0),
        ],
    );

    assert_runs(
        &font,
        "CC",
        &[(Some(10), (0, 1), 0, 0), (None, (1, 2), 400, 0)],
    );
    assert_runs(
        &font,
        "CWC",
        &[
            (Some(10), (0, 1), 0, 0),
            (None, (1, 2), 400, 0),
            (None, (2, 3), 980, 0),
        ],
    );
    assert_runs(
        &font,
        "CVC",
        &[
            (Some(10), (0, 1), 0, 0),
            (None, (1, 2), 400, 0),
            (None, (2, 3), 1020, 0),
        ],
    );
    assert_runs(
        &font,
        "CWV",
        &[
            (None, (0, 1), 0, 0),
            (None, (1, 2), 500, 0),
            (None, (2, 3), 980, 0),
        ],
    );
}

#[test]
fn synthetic_gdef_filtered_marks_reject_unattached_combinations() {
    let bytes = support::build_gdef_font();
    let font = Font::parse(&bytes).unwrap();
    for (body, mark, base) in [
        ("B\u{0302}", "U+0302", "U+0042"),
        ("D\u{0302}", "U+0302", "U+0044"),
        ("C\u{0300}", "U+0300", "U+0043"),
    ] {
        let error = compile(&article(body), &font).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains(&format!(
                "combining mark {mark} has no GPOS mark attachment for base {base}"
            )),
            "body {body:?}: {message}"
        );
    }
}
