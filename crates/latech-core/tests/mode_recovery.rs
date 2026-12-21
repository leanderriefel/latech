use latech_core::{MemoryFiles, TexEngine, TexInteractionMode};

fn fonts() -> MemoryFiles {
    let mut tfm: Vec<_> = [36_u16, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 22]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    tfm.extend(
        [0_u32, 10 << 20, 1 << 24, 0, 1 << 19]
            .into_iter()
            .flat_map(u32::to_be_bytes),
    );
    tfm.resize(36 * 4, 0);
    let mut files = MemoryFiles::new();
    files.insert_binary("single.tfm", tfm).unwrap();
    files
}

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode36=3
\font\face=single \mathcode65=65
\textfont0=\face \scriptfont0=\face \scriptscriptfont0=\face
\textfont1=\face \scriptfont1=\face \scriptscriptfont1=\face
\textfont2=\face \scriptfont2=\face \scriptscriptfont2=\face
\textfont3=\face \scriptfont3=\face \scriptscriptfont3=\face \face";

fn finish(engine: &mut TexEngine<'_>) {
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
}

fn messages(warnings: &[latech_core::CompileError]) -> Vec<&str> {
    warnings
        .iter()
        .filter_map(|warning| warning.message.strip_prefix("TeX message: "))
        .collect()
}

#[test]
fn invalid_box_adjustments_follow_tex_mode_diagnostics_and_continue() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox1=\hbox{A}
\message{M:START}
\setbox0=\vbox{\raise\box1\message{M:IN_RAISE}}
\message{M:RAISE:VOID=\ifvoid1 yes\else no\fi}
\setbox1=\hbox{A}
\setbox0=\vbox{\lower\box1\message{M:IN_LOWER}}
\message{M:LOWER:VOID=\ifvoid1 yes\else no\fi}
\setbox1=\hbox{A}
\setbox0=\hbox{\moveleft\box1\message{M:IN_MOVELEFT}}
\message{M:MOVELEFT:VOID=\ifvoid1 yes\else no\fi;W=\the\wd0}
\setbox1=\hbox{A}
\setbox0=\hbox{\moveright\box1\message{M:IN_MOVERIGHT}}
\message{M:MOVERIGHT:VOID=\ifvoid1 yes\else no\fi;W=\the\wd0}
\setbox1=\hbox{A}
\setbox0=\vbox{\hsize=10pt A\moveleft\box1}
\message{M:PARA:VOID=\ifvoid1 yes\else no\fi}
\setbox1=\hbox{A}
\let\shift\raise
\setbox0=\vbox{\shift\box1}
\message{M:ALIAS:VOID=\ifvoid1 yes\else no\fi}
\setbox0=\vbox{\vadjust{\global\count0=5\kern2pt}\message{M:IN_VADJUST}}
\message{M:VADJUST:C=\the\count0;H=\the\ht0}
\setbox0=\hbox{\vadjust{\global\count1=6}\message{M:IN_VADJUST_HBOX}}
\message{M:VADJUST_H:C=\the\count1;W=\the\wd0}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "modes.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 7);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "M:START",
            "M:IN_RAISE",
            "M:RAISE:VOID=yes",
            "M:IN_LOWER",
            "M:LOWER:VOID=yes",
            "M:IN_MOVELEFT",
            "M:MOVELEFT:VOID=yes;W=5.0pt",
            "M:IN_MOVERIGHT",
            "M:MOVERIGHT:VOID=yes;W=5.0pt",
            "M:PARA:VOID=yes",
            "M:ALIAS:VOID=yes",
            "M:IN_VADJUST",
            "M:VADJUST:C=5;H=2.0pt",
            "M:IN_VADJUST_HBOX",
            "M:VADJUST_H:C=6;W=0.0pt",
        ]
    );
    let diagnostics: Vec<&str> = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! You can't use `\\raise' in internal vertical mode.",
            "TeX diagnostic: ! You can't use `\\lower' in internal vertical mode.",
            "TeX diagnostic: ! You can't use `\\moveleft' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\moveright' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\moveleft' in horizontal mode.",
            "TeX diagnostic: ! You can't use `\\raise' in internal vertical mode.",
            "TeX diagnostic: ! You can't use `\\vadjust' in internal vertical mode.",
        ]
    );
}

#[test]
fn inner_math_alignment_and_valign_follow_tex_recovery() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\hbox{$\halign{A\cr}$}\message{M:HALIGN=\the\wd0}
\setbox1=\hbox{$\valign{A\cr}$}\message{M:VALIGN=\the\wd1}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "align-math.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 7);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["M:HALIGN=5.0pt", "M:VALIGN=0.0pt"]
    );
    let diagnostics: Vec<&str> = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! You can't use `\\halign' in math mode.",
            "TeX diagnostic: ! Misplaced \\cr.",
            "TeX diagnostic: ! Missing $ inserted.",
            "TeX diagnostic: ! Missing # inserted in alignment preamble.",
            "TeX diagnostic: ! Extra }, or forgotten $.",
            "TeX diagnostic: ! Missing $ inserted.",
            "TeX diagnostic: ! Missing } inserted.",
        ]
    );
}

fn strict_error(source: &str) -> latech_core::CompileError {
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(source, "strict.tex", &mut files);
    loop {
        match engine.next() {
            Ok(Some(token)) => assert!(engine.initialization_output_allowed(token.kind)),
            Ok(None) => panic!("strict mode case should fail: {source}"),
            Err(error) => return error,
        }
    }
}

#[test]
fn standalone_last_item_queries_stop_strict_jobs_with_tex_diagnostics() {
    let cases = [
        (
            r"\setbox0=\vbox{\badness}\end",
            "\\badness",
            "You can't use `\\badness' in internal vertical mode",
        ),
        (
            r"\setbox0=\hbox{\parshapeindent0}\end",
            "\\parshapeindent",
            "You can't use `\\parshapeindent' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\dimexpr1pt+2pt}\end",
            "\\dimexpr",
            "You can't use `\\dimexpr' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\gluestretch\skip0}\end",
            "\\gluestretch",
            "You can't use `\\gluestretch' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\vbox{\lastskip}\end",
            "\\lastskip",
            "You can't use `\\lastskip' in internal vertical mode",
        ),
        (
            r"\setbox0=\hbox{\lastnodetype}\end",
            "\\lastnodetype",
            "You can't use `\\lastnodetype' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\inputlineno}\end",
            "\\inputlineno",
            "You can't use `\\inputlineno' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{$\eTeXversion A$}\end",
            "\\eTeXversion",
            "You can't use `\\eTeXversion' in math mode",
        ),
        (
            r"\setbox0=\hbox{\currentgrouplevel}\end",
            "\\currentgrouplevel",
            "You can't use `\\currentgrouplevel' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\pdfrandomseed}\end",
            "\\pdfrandomseed",
            "You can't use `\\pdfrandomseed' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\pdflastximage}\end",
            "\\pdflastximage",
            "You can't use `\\pdflastximage' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\fontcharwd\face A}\end",
            "\\fontcharwd",
            "You can't use `\\fontcharwd' in restricted horizontal mode",
        ),
    ];
    for (body, token, expected) in cases {
        let source = format!("{SETUP}{body}");
        let error = strict_error(&source);
        assert_eq!(error.message, expected, "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
}

#[test]
fn recovered_last_item_queries_report_illegal_modes_and_continue() {
    let source = format!(
        "{SETUP}{}",
        r"\count0=7
\setbox0=\hbox{\badness\lastskip\inputlineno\message{Q=\the\count0}}\message{W0=\the\wd0}
\setbox1=\hbox{\lastnodetype\message{Q2=\the\count0}}\message{W1=\the\wd1}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "queries.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 4);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["Q=7", "W0=0.0pt", "Q2=7", "W1=0.0pt"]
    );
    let diagnostics: Vec<&str> = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! You can't use `\\badness' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\lastskip' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\inputlineno' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\lastnodetype' in restricted horizontal mode.",
        ]
    );
}

#[test]
fn math_primitives_outside_math_follow_tex_missing_shift_and_eqno_diagnostics() {
    let missing_shift = [
        (r"\overline{A}", "\\overline"),
        (r"\underline{A}", "\\underline"),
        (r"\mathchoice{A}{B}{C}{D}", "\\mathchoice"),
        (r"\vcenter{\hbox{A}}", "\\vcenter"),
        (r"\mathord{A}", "\\mathord"),
        (r"\limits", "\\limits"),
        (r"\displaystyle A", "\\displaystyle"),
        (r"A\over B", "\\over"),
        (r"\left( A", "\\left"),
        (r"A\right)", "\\right"),
        (r"\mkern2mu", "\\mkern"),
        (r"\mskip2mu", "\\mskip"),
        (r"\nonscript", "\\nonscript"),
        (r#"\mathaccent"7010 A"#, "\\mathaccent"),
        (r#"\radical"270370 A"#, "\\radical"),
        (r#"\delimiter"402300"#, "\\delimiter"),
        (r#"\mathchar"41"#, "\\mathchar"),
    ];
    for (body, token) in missing_shift {
        let source = format!("{SETUP}\\setbox0=\\hbox{{{body}}}\\end");
        let error = strict_error(&source);
        assert_eq!(error.message, "Missing $ inserted", "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
    let illegal_mode = [
        (
            r"\eqno A\end",
            "\\eqno",
            "You can't use `\\eqno' in vertical mode",
        ),
        (
            r"\setbox0=\hbox{\eqno A}\end",
            "\\eqno",
            "You can't use `\\eqno' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\leqno A}\end",
            "\\leqno",
            "You can't use `\\leqno' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{$\eqno A$}\end",
            "\\eqno",
            "You can't use `\\eqno' in math mode",
        ),
        (
            r"\setbox0=\hbox{$\leqno A$}\end",
            "\\leqno",
            "You can't use `\\leqno' in math mode",
        ),
    ];
    for (body, token, expected) in illegal_mode {
        let source = format!("{SETUP}{body}");
        let error = strict_error(&source);
        assert_eq!(error.message, expected, "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
}

#[test]
fn eqno_in_inner_math_recovers_with_illegal_mode_diagnostic() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\hbox{$\eqno A$}\message{W0=\the\wd0}
\setbox1=\hbox{$\leqno A$}\message{W1=\the\wd1}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "eqno.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 2);
    let source_map = engine.take_source_map();
    assert_eq!(messages(&source_map.warnings), ["W0=5.0pt", "W1=5.0pt"]);
    let diagnostics: Vec<&str> = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! You can't use `\\eqno' in math mode.",
            "TeX diagnostic: ! You can't use `\\leqno' in math mode.",
        ]
    );
}

#[test]
fn remaining_math_and_box_list_strict_diagnostics_match_tex() {
    let cases = [
        (
            r"\setbox0=\hbox{$\limits A$}\end",
            Some("\\limits"),
            "Limit controls must follow a math operator",
        ),
        (
            r"\setbox0=\hbox{$\left A$}\end",
            None,
            "Missing delimiter (. inserted)",
        ),
        (
            r"\setbox0=\hbox{$A^1^2$}\end",
            Some("^"),
            "Double superscript",
        ),
        (
            r"\setbox0=\hbox{$A_1_2$}\end",
            Some("_"),
            "Double subscript",
        ),
        (
            r"\setbox0=\hbox{$A\over B\over C$}\end",
            Some("\\over"),
            "Ambiguous; you need another { and }",
        ),
        (
            r"\setbox0=\hbox{\dimen0=\prevdepth}\end",
            Some("\\prevdepth"),
            "Improper \\prevdepth",
        ),
        (
            r"\setbox0=\vbox{\count0=\spacefactor}\end",
            Some("\\spacefactor"),
            "Improper \\spacefactor",
        ),
        (
            r"\setbox0=\hbox{\hrule width5pt}\end",
            Some("\\hrule"),
            "You can't use `\\hrule' here except with leaders",
        ),
        (
            r"\setbox0=\hbox{\vskip2pt}\end",
            Some("\\vskip"),
            "Missing } inserted",
        ),
        (
            r"\setbox0=\hbox{\unvbox9}\end",
            Some("\\unvbox"),
            "Missing } inserted",
        ),
        (
            r"\setbox0=\hbox{\leaders\hbox{A}\vskip2pt}\end",
            Some("\\vskip"),
            "Leaders not followed by proper glue",
        ),
        (
            r"\setbox1=\hbox{A}\vsplit1 to 5pt\end",
            Some("\\vsplit"),
            "\\vsplit needs a \\vbox",
        ),
        (
            r"\setbox1=\hbox{A}\setbox0=\hbox{$\unhbox1$}\end",
            Some("\\unhbox"),
            "Incompatible list can't be unboxed",
        ),
        (
            r"\lastbox\end",
            Some("\\lastbox"),
            "You can't use `\\lastbox' in vertical mode",
        ),
        (
            r"\unkern\end",
            Some("\\unkern"),
            "You can't use `\\unkern' in vertical mode",
        ),
        (
            r"\unpenalty\end",
            Some("\\unpenalty"),
            "You can't use `\\unpenalty' in vertical mode",
        ),
        (
            r"\setlanguage1\end",
            Some("\\setlanguage"),
            "You can't use `\\setlanguage' in vertical mode",
        ),
    ];
    for (body, token, expected) in cases {
        let source = format!("{SETUP}\\catcode94=7 \\catcode95=8{body}");
        let error = strict_error(&source);
        assert_eq!(error.message, expected, "{body}");
        if let Some(token) = token {
            assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
        }
    }
}

#[test]
fn strict_source_typesetting_uses_tex_math_shift_and_display_errors() {
    let source = format!("{SETUP}{}", r"\overline{A}\end");
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "outer-math.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    let error = loop {
        match engine.next() {
            Ok(Some(token)) => assert!(engine.initialization_output_allowed(token.kind)),
            Ok(None) => panic!("outer math primitive should fail strictly"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "Missing $ inserted");
    assert_eq!(error.span.start, source.rfind("\\overline").unwrap());

    let source = format!(
        "{SETUP}{}",
        r"\shipout\vbox{\hsize=100pt \noindent $$A$\par}\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "display-shift.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    let error = loop {
        match engine.next() {
            Ok(Some(token)) => assert!(engine.initialization_output_allowed(token.kind)),
            Ok(None) => panic!("single closing display shift should fail strictly"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "Display math should end with $$");
    assert_eq!(error.span.start, source.rfind("$$A$").unwrap() + 4);
}

#[test]
fn invalid_modes_still_stop_strict_jobs_with_tex_diagnostics() {
    let cases = [
        (
            r"\setbox0=\vbox{\raise 2pt\hbox{A}}\end",
            "\\raise",
            "You can't use `\\raise' in internal vertical mode",
        ),
        (
            r"\raise 2pt\hbox{A}\end",
            "\\raise",
            "You can't use `\\raise' in vertical mode",
        ),
        (
            r"\setbox0=\hbox{\moveleft 2pt\hbox{A}}\end",
            "\\moveleft",
            "You can't use `\\moveleft' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\hbox{\moveright 2pt\hbox{A}}\end",
            "\\moveright",
            "You can't use `\\moveright' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\vbox{\vadjust{\kern1pt}}\end",
            "\\vadjust",
            "You can't use `\\vadjust' in internal vertical mode",
        ),
        (
            r"\setbox0=\vbox{\vadjust pre{\kern1pt}}\end",
            "\\vadjust",
            "You can't use `\\vadjust' in internal vertical mode",
        ),
        (
            r"\let\shift\raise\setbox0=\vbox{\shift 2pt\hbox{A}}\end",
            "\\shift",
            "You can't use `\\raise' in internal vertical mode",
        ),
        (
            r"\setbox0=\hbox{$\halign{A\cr}$}\end",
            "\\halign",
            "You can't use `\\halign' in math mode",
        ),
        (
            r"\setbox0=\hbox{$\valign{A\cr}$}\end",
            "\\valign",
            "Missing $ inserted",
        ),
        (
            r"\setbox0=\hbox{$\lastbox A$}\end",
            "\\lastbox",
            "You can't use `\\lastbox' in math mode",
        ),
        (
            r"\setbox0=\hbox{$\spacefactor=500 A$}\end",
            "\\spacefactor",
            "You can't use `\\spacefactor' in math mode",
        ),
        (
            r"\setbox0=\hbox{$\moveleft 2pt\hbox{A}$}\end",
            "\\moveleft",
            "You can't use `\\moveleft' in math mode",
        ),
        (
            r"\setbox0=\hbox{\prevdepth=2pt}\end",
            "\\prevdepth",
            "You can't use `\\prevdepth' in restricted horizontal mode",
        ),
        (
            r"\setbox0=\vbox{\spacefactor=500}\end",
            "\\spacefactor",
            "You can't use `\\spacefactor' in internal vertical mode",
        ),
    ];
    for (body, token, expected) in cases {
        let source = format!("{SETUP}{body}");
        let mut files = fonts();
        let mut engine = TexEngine::initialization_with_provider(&source, "strict.tex", &mut files);
        let error = loop {
            match engine.next() {
                Ok(Some(token)) => {
                    assert!(engine.initialization_output_allowed(token.kind));
                }
                Ok(None) => panic!("strict mode case should fail: {body}"),
                Err(error) => break error,
            }
        };
        assert_eq!(error.message, expected, "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
}
