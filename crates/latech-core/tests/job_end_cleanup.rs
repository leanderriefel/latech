use latech_core::{CompileError, MemoryFiles, SourceMap, TexEngine, TexFormat, TexInteractionMode};

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode36=3 \catcode94=7 \catcode95=8
";

fn finish(engine: &mut TexEngine<'_>) {
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
}

fn strict_error_with(source: &str, files: &mut MemoryFiles) -> CompileError {
    let mut engine = TexEngine::initialization_with_provider(source, "main.tex", files);
    loop {
        match engine.next() {
            Ok(Some(token)) => assert!(
                engine.initialization_output_allowed(token.kind),
                "{source:?} produced {:?}",
                token.kind
            ),
            Ok(None) => panic!("strict mode case should fail: {source:?}"),
            Err(error) => return error,
        }
    }
}

fn strict_error(source: &str) -> CompileError {
    let mut files = MemoryFiles::new();
    strict_error_with(source, &mut files)
}

fn recover(source: &str) -> SourceMap {
    let mut files = MemoryFiles::new();
    recover_with(source, &mut files)
}

fn recover_with(source: &str, files: &mut MemoryFiles) -> SourceMap {
    let mut engine = TexEngine::initialization_with_provider(source, "main.tex", files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    engine.into_source_map()
}

fn recovered_headlines(map: &SourceMap) -> Vec<&str> {
    map.recovered_errors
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

fn diagnostic_warnings(map: &SourceMap) -> Vec<&str> {
    map.warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .filter(|message| message.starts_with("TeX diagnostic:"))
        .collect()
}

#[test]
fn skipped_conditionals_stop_strict_jobs_with_incomplete_diagnostic() {
    let cases = [
        (r"\iffalse\end", r"\iffalse"),
        (r"\iffalse A", r"\iffalse"),
        (r"\iftrue\else\end", r"\iftrue"),
        (r"\unless\iftrue\end", r"\unless\iftrue"),
        (r"\unless\iffalse\else\end", r"\unless\iffalse"),
        (r"\if0\end", r"\if"),
        (r"\iftrue\iftrue\else\end", r"\iftrue"),
    ];
    for (body, label) in cases {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(
            error.message,
            format!("Incomplete {label}; all text was ignored after line 2"),
            "{body}"
        );
        assert_eq!(error.span.start, source.len(), "{body}");
    }

    let source = format!("{SETUP}{}\n", r"\outer\def\o{}\iffalse \o \fi\end");
    let error = strict_error(&source);
    assert_eq!(
        error.message,
        r"Incomplete \iffalse; all text was ignored after line 2"
    );
    assert_eq!(error.span.start, source.rfind(r"\o ").unwrap());
}

#[test]
fn skipped_conditional_at_nested_input_eof_stops_strict_jobs() {
    let mut files = MemoryFiles::new();
    files.insert("inner.tex", "\\iffalse hidden\n").unwrap();
    let source = format!("{SETUP}\\input inner \\message{{AFTER}}\\end\n");
    let error = strict_error_with(&source, &mut files);
    assert_eq!(
        error.message,
        r"Incomplete \iffalse; all text was ignored after line 1"
    );
}

#[test]
fn recovering_skipped_conditionals_reports_tex_message_and_resumes_parent() {
    let mut files = MemoryFiles::new();
    files.insert("inner.tex", "\\iffalse hidden\n").unwrap();
    let source = format!("{SETUP}\\input inner \\message{{AFTER}}\\end\n");
    let map = recover_with(&source, &mut files);
    assert_eq!(
        recovered_headlines(&map),
        [r"TeX diagnostic: ! Incomplete \iffalse; all text was ignored after line 1."]
    );
    let diagnostic = &map.recovered_errors[0].diagnostic.message;
    assert!(
        diagnostic.contains("The file ended while I was skipping conditional text."),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("I've inserted a `\\fi'; this might work."),
        "{diagnostic}"
    );
    assert!(
        map.warnings
            .iter()
            .any(|warning| { warning.message.starts_with("TeX message: AFTER") })
    );
}

#[test]
fn recovering_outer_interruption_in_skipped_text_uses_canonical_diagnostic() {
    let source = format!(
        "{SETUP}{}\n",
        r"\outer\def\o{}\iffalse \o \fi\message{AFTER}\end"
    );
    let map = recover(&source);
    assert_eq!(
        recovered_headlines(&map),
        [
            r"TeX diagnostic: ! Incomplete \iffalse; all text was ignored after line 2.",
            r"TeX diagnostic: ! Extra \fi.",
        ]
    );
    let diagnostic = &map.recovered_errors[0].diagnostic.message;
    assert!(
        diagnostic.contains("A forbidden control sequence occurred in skipped text."),
        "{diagnostic}"
    );
    assert!(
        map.warnings
            .iter()
            .any(|warning| warning.message.starts_with("TeX message: AFTER"))
    );
}

#[test]
fn recovering_skipped_conditional_at_main_eof_finishes_after_inserting_fi() {
    let source = format!("{SETUP}{}\n", r"\iffalse A");
    let map = recover(&source);
    assert_eq!(
        recovered_headlines(&map),
        [r"TeX diagnostic: ! Incomplete \iffalse; all text was ignored after line 2."]
    );
    let source = format!("{SETUP}{}\n", r"\iffalse\end");
    let map = recover(&source);
    assert_eq!(
        recovered_headlines(&map),
        [r"TeX diagnostic: ! Incomplete \iffalse; all text was ignored after line 2."]
    );
    assert!(diagnostic_warnings(&map).is_empty());
}

#[test]
fn end_of_job_cleanup_reports_open_groups_and_conditionals_in_both_modes() {
    let source = format!(
        "{SETUP}{}",
        "\\shipout\\vbox{\\hrule width 1pt}\n\
         {\\begingroup\n\
         \\iftrue \\unless\\iffalse\n\
         \\ifcase0\n\
         \\end\n"
    );
    let expected_diagnostics = [
        r"TeX diagnostic: (\end occurred inside a group at level 2)",
        "TeX diagnostic: \n### semi simple group (level 2) entered at line 3 (\\begingroup)\n### simple group (level 1) entered at line 3 ({)\n### bottom level",
        r"TeX diagnostic: (\end occurred when \ifcase on line 5 was incomplete)",
        r"TeX diagnostic: (\end occurred when \unless\iffalse on line 4 was incomplete)",
        r"TeX diagnostic: (\end occurred when \iftrue on line 4 was incomplete)",
    ];

    let mut files = MemoryFiles::new();
    let mut strict = TexEngine::initialization_with_provider(&source, "strict.tex", &mut files);
    while let Some(token) = strict.next().unwrap() {
        assert!(strict.initialization_output_allowed(token.kind));
    }
    assert_eq!(strict.shipped_pages().len(), 1);
    assert_eq!(strict.diagnostic_count(), 0);
    let strict_map = strict.take_source_map();
    assert!(strict_map.recovered_errors.is_empty());
    assert_eq!(
        diagnostic_warnings(&strict_map),
        expected_diagnostics,
        "{:?}",
        strict_map.warnings
    );

    let recovered_map = recover(&source);
    assert!(recovered_map.recovered_errors.is_empty());
    assert_eq!(
        diagnostic_warnings(&recovered_map),
        expected_diagnostics,
        "{:?}",
        recovered_map.warnings
    );
}

#[test]
fn end_and_dump_in_internal_vertical_report_illegal_mode() {
    for (body, token, message) in [
        (
            r"\setbox0=\vbox{\end}\end",
            r"\end",
            "You can't use `\\end' in internal vertical mode",
        ),
        (
            r"\setbox0=\vbox{\dump}\end",
            r"\dump",
            "You can't use `\\dump' in internal vertical mode",
        ),
    ] {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(error.message, message, "{body}");
        assert_eq!(error.span.start, source.find(token).unwrap(), "{body}");
    }

    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\vbox{\end}\message{E=\ifvoid0 VOID\else SET\fi}
\setbox1=\vbox{\dump}\message{D=\ifvoid1 VOID\else SET\fi}
\end"
    );
    let mut files = MemoryFiles::new();
    let mut engine = TexEngine::initialization_with_provider(&source, "modes.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    let map = engine.into_source_map();
    assert_eq!(
        recovered_headlines(&map),
        [
            "TeX diagnostic: ! You can't use `\\end' in internal vertical mode.",
            "TeX diagnostic: ! You can't use `\\dump' in internal vertical mode.",
        ]
    );
    assert!(
        map.warnings
            .iter()
            .any(|warning| warning.message == "TeX message: E=SET")
    );
    assert!(
        map.warnings
            .iter()
            .any(|warning| warning.message == "TeX message: D=SET")
    );
}

#[test]
fn dump_reports_conditionals_and_rejects_open_groups_after_cleanup() {
    let source = format!("{SETUP}{}", "\\iftrue\\dump\n");
    let mut files = MemoryFiles::new();
    let mut init = TexEngine::initialization_with_provider(&source, "init.tex", &mut files);
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format: TexFormat = init.capture_format().unwrap();
    let map = init.take_source_map();
    assert_eq!(
        diagnostic_warnings(&map),
        [r"TeX diagnostic: (\end occurred when \iftrue on line 2 was incomplete)"]
    );
    let bytes = format.to_bytes().unwrap();

    let mut job = format.start_job(r"\message{OK}\end", "job.tex").unwrap();
    finish(&mut job);
    assert!(
        job.take_source_map()
            .warnings
            .iter()
            .any(|warning| warning.message.starts_with("TeX message: OK"))
    );
    assert_eq!(
        TexFormat::from_bytes(&bytes).unwrap().to_bytes().unwrap(),
        bytes
    );

    let source = format!("{SETUP}{}", "{\\iftrue\\dump\n");
    let mut files = MemoryFiles::new();
    let mut init = TexEngine::initialization_with_provider(&source, "init.tex", &mut files);
    init.enable_format_capture().unwrap();
    let error = init.run_format_initialization().unwrap_err();
    assert_eq!(error.message, "You can't dump inside a group");
    let map = init.take_source_map();
    assert_eq!(
        diagnostic_warnings(&map),
        [
            r"TeX diagnostic: (\end occurred inside a group at level 1)",
            "TeX diagnostic: \n### simple group (level 1) entered at line 2 ({)\n### bottom level",
            r"TeX diagnostic: (\end occurred when \iftrue on line 2 was incomplete)",
        ]
    );
    assert!(init.capture_format().is_err());
}
