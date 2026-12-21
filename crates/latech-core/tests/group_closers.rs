use latech_core::{CompileError, MemoryFiles, TexEngine, TexInteractionMode};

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

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode36=3 \catcode94=7 \catcode95=8
\font\face=single \mathcode65=65
\textfont0=\face \scriptfont0=\face \scriptscriptfont0=\face
\textfont1=\face \scriptfont1=\face \scriptscriptfont1=\face
\textfont2=\face \scriptfont2=\face \scriptscriptfont2=\face
\textfont3=\face \scriptfont3=\face \scriptscriptfont3=\face \face";

fn finish(engine: &mut TexEngine<'_>) {
    while engine.next().unwrap().is_some() {}
}

fn strict_error(source: &str) -> CompileError {
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(source, "strict.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("strict mode case should fail: {source}"),
            Err(error) => return error,
        }
    }
}

fn messages(warnings: &[CompileError]) -> Vec<&str> {
    warnings
        .iter()
        .filter_map(|warning| warning.message.strip_prefix("TeX message: "))
        .collect()
}

fn recovered_headlines(source_map: &latech_core::SourceMap) -> Vec<&str> {
    source_map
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
        .collect()
}

fn recovered(source: &str) -> (usize, Vec<String>, Vec<String>) {
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(source, "recovering.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    let count = engine.diagnostic_count();
    let source_map = engine.take_source_map();
    (
        count,
        messages(&source_map.warnings)
            .into_iter()
            .map(str::to_owned)
            .collect(),
        recovered_headlines(&source_map)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

#[test]
fn strict_group_closers_report_canonical_tex_messages() {
    let cases = [
        (r"}\end", "}", "Too many }'s"),
        (r"\endgroup\end", r"\endgroup", r"Extra \endgroup"),
        (r"{\count0=1}}\end", "}", "Too many }'s"),
        (
            r"\begingroup \count0=1\endgroup\endgroup\end",
            r"\endgroup",
            r"Extra \endgroup",
        ),
        (
            r"\begingroup }\end",
            "}",
            r"Extra }, or forgotten \endgroup",
        ),
        (
            r"\begingroup {\count0=1} }\end",
            "}",
            r"Extra }, or forgotten \endgroup",
        ),
        (
            r"\setbox0=\hbox{$\begingroup A}\end",
            "}",
            r"Extra }, or forgotten \endgroup",
        ),
        (r"{ \endgroup }\end", r"\endgroup", "Missing } inserted"),
        (
            r"\setbox0=\hbox{\endgroup}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\setbox0=\vbox{\endgroup}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\setbox0=\vtop{\endgroup}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\insert0{\endgroup}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\setbox0=\hbox{\discretionary{\endgroup}{}{}}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\setbox0=\hbox{$\vcenter{\endgroup}$}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\setbox0=\hbox{$\mathchoice{\endgroup}{A}{A}{A}$}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (
            r"\halign{\endgroup#\cr A\cr}\end",
            "A",
            "Missing } inserted",
        ),
        (
            r"\halign{#\cr\noalign{\endgroup}\cr}\end",
            r"\endgroup",
            "Missing } inserted",
        ),
        (r"\setbox0=\hbox{$A}\end", "}", r"Extra }, or forgotten $"),
        (
            r"\setbox0=\hbox{$\left.A}\end",
            "}",
            r"Extra }, or forgotten \right",
        ),
        (
            r"\setbox0=\hbox{$A\endgroup$}\end",
            r"\endgroup",
            "Missing $ inserted",
        ),
        (r"\setbox0=\hbox{${A$}\end", "$", "Missing } inserted"),
        (
            r"\setbox0=\hbox{$\begingroup A$}\end",
            "$",
            r"Missing \endgroup inserted",
        ),
        (
            r"\setbox0=\hbox{$\left.A$}\end",
            "$",
            r"Missing \right. inserted",
        ),
        (
            r"\setbox0=\hbox{${A\right.\end",
            r"\right",
            "Missing } inserted",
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
fn recovered_extra_group_closers_discard_and_continue() {
    let source = format!(
        "{SETUP}{}",
        r"\message{GC:START}
}\message{GC:AFTER_TOP_BRACE}
\endgroup\message{GC:AFTER_TOP_ENDGROUP}
\begingroup }\message{GC:AFTER_EXPLICIT_BRACE}
{ \endgroup }\message{GC:AFTER_BRACE_ENDGROUP}
\setbox0=\hbox{A}\message{GC:W0=\the\wd0}
\end"
    );
    let (count, messages, diagnostics) = recovered(&source);
    assert_eq!(count, 5);
    assert_eq!(
        messages,
        [
            "GC:START",
            "GC:AFTER_TOP_BRACE",
            "GC:AFTER_TOP_ENDGROUP",
            "GC:AFTER_EXPLICIT_BRACE",
            "GC:AFTER_BRACE_ENDGROUP",
            "GC:W0=5.0pt",
        ]
    );
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! Too many }'s.",
            "TeX diagnostic: ! Extra \\endgroup.",
            "TeX diagnostic: ! Extra }, or forgotten \\endgroup.",
            "TeX diagnostic: ! Missing } inserted.",
            "TeX diagnostic: ! Too many }'s.",
        ]
    );
}

#[test]
fn recovered_missing_brace_closers_complete_boxes_and_inserts() {
    let source = format!(
        "{SETUP}{}",
        r"\message{GC:START}
\setbox0=\hbox{A\endgroup\message{GC:HBOX=\ifvoid0 void\else\the\wd0\fi}
\setbox1=\vbox{\endgroup\message{GC:VBOX=\ifvoid1 void\else box\fi}
\insert0{\endgroup}\message{GC:INSERT}
\setbox2=\hbox{$\begingroup A\endgroup$}\message{GC:MATH=\the\wd2}
\end"
    );
    let (count, messages, diagnostics) = recovered(&source);
    assert_eq!(count, 8);
    assert_eq!(
        messages,
        [
            "GC:START",
            "GC:HBOX=5.0pt",
            "GC:VBOX=box",
            "GC:INSERT",
            "GC:MATH=5.0pt",
        ]
    );
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! Missing } inserted.",
            "TeX diagnostic: ! Extra \\endgroup.",
            "TeX diagnostic: ! Missing } inserted.",
            "TeX diagnostic: ! Extra \\endgroup.",
            "TeX diagnostic: ! Missing } inserted.",
            "TeX diagnostic: ! Insertions can only be added to a vbox.",
            "TeX diagnostic: ! Extra \\endgroup.",
            "TeX diagnostic: ! Too many }'s.",
        ]
    );
}

#[test]
fn recovered_math_group_and_fence_closers_match_tex() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            r"\setbox0=\hbox{$A}$}\message{GC:EXTRA=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:EXTRA=5.0pt"],
            &["TeX diagnostic: ! Extra }, or forgotten $."],
        ),
        (
            r"\setbox0=\hbox{${A$}$}\message{GC:OPEN=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:OPEN=5.0pt"],
            &[
                "TeX diagnostic: ! Missing } inserted.",
                "TeX diagnostic: ! Extra }, or forgotten $.",
                "TeX diagnostic: ! Missing $ inserted.",
            ],
        ),
        (
            r"\setbox0=\hbox{$\begingroup A$}$}\message{GC:ECLOSE=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:ECLOSE=5.0pt"],
            &[
                "TeX diagnostic: ! Missing \\endgroup inserted.",
                "TeX diagnostic: ! Extra }, or forgotten $.",
                "TeX diagnostic: ! Missing $ inserted.",
            ],
        ),
        (
            r"\setbox0=\hbox{$\left.A$}$}\message{GC:FCLOSE=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:FCLOSE=5.0pt"],
            &[
                "TeX diagnostic: ! Missing \\right. inserted.",
                "TeX diagnostic: ! Extra }, or forgotten $.",
                "TeX diagnostic: ! Missing $ inserted.",
            ],
        ),
        (
            r"\setbox0=\hbox{${A\right.}$}\message{GC:RG=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:RG=5.0pt"],
            &[
                "TeX diagnostic: ! Missing } inserted.",
                "TeX diagnostic: ! Extra \\right.",
                "TeX diagnostic: ! Extra }, or forgotten $.",
            ],
        ),
        (
            r"\setbox0=\hbox{$\left.A}\right.$}\message{GC:FB=\ifvoid0 void\else\the\wd0\fi}\end",
            &["GC:FB=5.0pt"],
            &["TeX diagnostic: ! Extra }, or forgotten \\right."],
        ),
    ];
    for &(body, expected_messages, expected_diagnostics) in cases {
        let source = format!("{SETUP}{body}");
        let (count, messages, diagnostics) = recovered(&source);
        let messages: Vec<&str> = messages.iter().map(String::as_str).collect();
        let diagnostics: Vec<&str> = diagnostics.iter().map(String::as_str).collect();
        assert_eq!(count, expected_diagnostics.len(), "{body}");
        assert_eq!(messages, expected_messages, "{body}");
        assert_eq!(diagnostics, expected_diagnostics, "{body}");
    }
}

#[test]
fn recovered_alignment_group_closers_match_tex_insertions() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            r"\halign{\endgroup#\cr\kern1pt\cr}\message{GC:ALIGN}\end",
            &["GC:ALIGN"],
            &[
                "TeX diagnostic: ! Missing } inserted.",
                "TeX diagnostic: ! Missing \\cr inserted.",
                "TeX diagnostic: ! Extra \\endgroup.",
                "TeX diagnostic: ! Misplaced \\cr.",
                "TeX diagnostic: ! Too many }'s.",
            ],
        ),
        (
            r"\halign{#\cr\noalign{\endgroup}\cr}\message{GC:NOALIGN}\end",
            &["GC:NOALIGN"],
            &[
                "TeX diagnostic: ! Missing } inserted.",
                "TeX diagnostic: ! Missing } inserted.",
                "TeX diagnostic: ! Missing \\cr inserted.",
                "TeX diagnostic: ! Extra \\endgroup.",
                "TeX diagnostic: ! Too many }'s.",
                "TeX diagnostic: ! Misplaced \\cr.",
                "TeX diagnostic: ! Too many }'s.",
            ],
        ),
    ];
    for &(body, expected_messages, expected_diagnostics) in cases {
        let source = format!("{SETUP}{body}");
        let (count, messages, diagnostics) = recovered(&source);
        let messages: Vec<&str> = messages.iter().map(String::as_str).collect();
        let diagnostics: Vec<&str> = diagnostics.iter().map(String::as_str).collect();
        assert_eq!(count, expected_diagnostics.len(), "{body}");
        assert_eq!(messages, expected_messages, "{body}");
        assert_eq!(diagnostics, expected_diagnostics, "{body}");
    }
}
