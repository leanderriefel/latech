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

#[test]
fn synthetic_gsub_single_multiple_alternate_and_ligature_match_layout() {
    let bytes = support::build_gsub_font();
    let font = Font::parse(&bytes).unwrap();
    let scale = 9.96264_f32 / 1000.0;

    let single = compile_body(&font, "A");
    let line = &single.pages[0].lines[0];
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 1);
    assert_eq!(line.runs[0].glyph_id, Some(3));
    assert_eq!((line.runs[0].range.start, line.runs[0].range.end), (0, 1));
    assert!((line.runs[0].x - 0.0).abs() < 0.0001);

    let multiple = compile_body(&font, "C");
    let line = &multiple.pages[0].lines[0];
    assert!(line.positioned);
    assert_eq!(line.runs.len(), 2);
    for run in &line.runs {
        assert_eq!((run.range.start, run.range.end), (0, 1));
    }
    assert_eq!(line.runs[0].glyph_id, Some(5));
    assert_eq!(line.runs[1].glyph_id, Some(6));
    assert!((line.runs[0].x - 0.0).abs() < 0.0001);
    assert!((line.runs[1].x - 500.0 * scale).abs() < 0.0001);

    let alternate = compile_body(&font, "F");
    let line = &alternate.pages[0].lines[0];
    assert_eq!(line.runs.len(), 1);
    assert_eq!(line.runs[0].glyph_id, Some(8));

    let ligature = compile_body(&font, "XY");
    let line = &ligature.pages[0].lines[0];
    assert_eq!(line.runs.len(), 1);
    assert_eq!(line.runs[0].glyph_id, Some(27));
    assert_eq!((line.runs[0].range.start, line.runs[0].range.end), (0, 2));

    let chained = compile_body(&font, "AC");
    let line = &chained.pages[0].lines[0];
    let runs = line
        .runs
        .iter()
        .map(|run| (run.glyph_id, run.range.start, run.range.end))
        .collect::<Vec<_>>();
    assert_eq!(
        runs,
        vec![(Some(4), 0, 1), (Some(5), 1, 2), (Some(6), 1, 2)]
    );
}

#[test]
fn synthetic_gsub_contextual_and_chaining_apply_nested_lookups() {
    let bytes = support::build_gsub_font();
    let font = Font::parse(&bytes).unwrap();

    let contextual = compile_body(&font, "BD");
    let line = &contextual.pages[0].lines[0];
    let runs = line
        .runs
        .iter()
        .map(|run| (run.glyph_id, run.range.start, run.range.end))
        .collect::<Vec<_>>();
    assert_eq!(runs, vec![(Some(4), 0, 1), (None, 1, 2)]);

    let after_single = compile_body(&font, "ABD");
    let line = &after_single.pages[0].lines[0];
    let runs = line
        .runs
        .iter()
        .map(|run| (run.glyph_id, run.range.start, run.range.end))
        .collect::<Vec<_>>();
    assert_eq!(runs, vec![(Some(3), 0, 1), (Some(4), 1, 2), (None, 2, 3)]);

    let chaining = compile_body(&font, "HDY");
    let line = &chaining.pages[0].lines[0];
    let runs = line
        .runs
        .iter()
        .map(|run| (run.glyph_id, run.range.start, run.range.end))
        .collect::<Vec<_>>();
    assert_eq!(runs, vec![(None, 0, 1), (Some(6), 1, 2), (None, 2, 3)]);

    let spaced = compile_body(&font, "H D Y");
    let line = &spaced.pages[0].lines[0];
    assert!(!line.positioned, "spaces split contextual shaping segments");
    assert!(line.runs.is_empty());
}
