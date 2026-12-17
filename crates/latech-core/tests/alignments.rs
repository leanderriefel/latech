use latech_core::{CompileError, ShippedItem, TexEngine};

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode38=4 ";

fn execute(source: &str) -> Result<TexEngine<'_>, CompileError> {
    let mut engine = TexEngine::new_initialization(source);
    engine.enable_source_typesetting().unwrap();
    while let Some(token) = engine.next()? {
        assert!(engine.initialization_output_allowed(token.kind));
    }
    Ok(engine)
}

fn check_rules(body: &str, expected: &[[i64; 4]]) {
    let source = format!(r"{SETUP}{body}\end");
    let engine = execute(&source).unwrap();
    assert_eq!(engine.shipped_pages().len(), 1);
    let mut rules = Vec::new();
    for item in engine.shipped_pages()[0].display_list().unwrap() {
        if let ShippedItem::Rule {
            x_sp,
            y_sp,
            width_sp,
            height_sp,
            origin,
        } = item
        {
            assert!(engine.source_map().locate(origin.span).is_some());
            rules.push([x_sp, y_sp, width_sp, height_sp]);
        }
    }
    assert_eq!(
        rules,
        expected
            .iter()
            .map(|rule| rule.map(|pt| pt * 65536))
            .collect::<Vec<_>>()
    );
}

#[test]
fn periodic_columns_keep_adjustments_and_spanning_cells_in_order() {
    check_rules(
        r"\def\R#1{\vrule width#1pt height1pt depth0pt}
          \shipout\vbox{\tabskip=2pt \halign{\hfil#&&#\hfil\cr
          \R5\vadjust{\hrule height2pt width9pt}&\R7&\R3\cr
          \R2&\R4&\R1\cr
          \omit\R6\span\omit\R8&\R3\cr}}",
        &[
            [2, 0, 5, 1],
            [9, 0, 7, 1],
            [18, 0, 3, 1],
            [0, 1, 9, 2],
            [5, 3, 2, 1],
            [9, 3, 4, 1],
            [18, 3, 1, 1],
            [2, 4, 6, 1],
            [8, 4, 8, 1],
            [18, 4, 3, 1],
        ],
    );
}

#[test]
fn vertical_templates_stretch_the_shorter_entries_in_each_row() {
    check_rules(
        r"\def\R#1{\hrule width1pt height#1pt depth0pt}
          \shipout\hbox{\tabskip=2pt \valign{\vfil#&#\vfil\cr
          \R5&\R7\cr
          \R2&\R4\cr}}",
        &[[0, 2, 1, 5], [0, 9, 1, 7], [1, 5, 1, 2], [1, 9, 1, 4]],
    );
}

#[test]
fn choices_and_scripts_in_math_templates_use_their_own_style() {
    check_rules(
        r"\catcode36=3 \catcode94=7 \fontdimen22\nullfont=0pt
          \def\R#1{\hbox{\vrule width#1pt height1pt depth0pt}}
          \def\C{\mathchoice{\R1}{\R2}{\R3}{\R4}}
          \shipout\vbox{\halign{$#$&#\cr
          \C&\R2\cr
          \C^{\C}&\R1\cr}}",
        &[
            [0, 0, 2, 1],
            [5, 0, 2, 1],
            [0, 1, 2, 1],
            [2, 1, 3, 1],
            [5, 1, 1, 1],
        ],
    );
}

#[test]
fn malformed_templates_and_cells_keep_the_first_error() {
    for (body, expected) in [
        (
            r"\hfil\cr\kern1pt\cr",
            "missing parameter mark in TeX alignment preamble",
        ),
        (
            r"##\cr\kern1pt\cr",
            "multiple parameter marks in TeX alignment template",
        ),
        (
            r"#\cr\kern1pt&\kern2pt\cr",
            "extra tab or span in TeX alignment row",
        ),
        (
            r"#\cr\begingroup\kern1pt\cr",
            "unfinished group or math field in TeX alignment entry",
        ),
    ] {
        let source = format!(r"{SETUP}\shipout\vbox{{\halign{{{body}}}}}\end");
        assert_eq!(execute(&source).err().unwrap().message, expected);
    }
}

#[test]
fn periodic_spans_stop_at_256_columns() {
    let source = |columns: usize| {
        let row = vec![r"\kern1pt"; columns].join(r"\span");
        format!(r"{SETUP}\shipout\vbox{{\halign{{#&&#\cr{row}\cr}}}}\end")
    };
    assert_eq!(execute(&source(256)).unwrap().shipped_pages().len(), 1);
    assert_eq!(
        execute(&source(257)).err().unwrap().message,
        "TeX alignment span exceeds 256 columns"
    );
}
