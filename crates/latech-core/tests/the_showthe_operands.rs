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

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode36=3
\font\face=single";

fn finish(engine: &mut TexEngine<'_>) {
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
}

fn strict_error(source: &str) -> CompileError {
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

fn messages(warnings: &[CompileError]) -> Vec<&str> {
    warnings
        .iter()
        .filter_map(|warning| warning.message.strip_prefix("TeX message: "))
        .collect()
}

#[test]
fn strict_the_and_showthe_invalid_operands_use_tex_wording() {
    let cases = [
        (
            r"\the\relax",
            r"\relax",
            r"You can't use `\relax' after \the",
        ),
        (
            r"\showthe\relax",
            r"\relax",
            r"You can't use `\relax' after \the",
        ),
        (r"\the A", "A", r"You can't use `the letter A' after \the"),
        (
            r"\showthe .",
            ".",
            r"You can't use `the character .' after \the",
        ),
        (
            r"\the\advance",
            r"\advance",
            r"You can't use `\advance' after \the",
        ),
        (
            r"\showthe\show",
            r"\show",
            r"You can't use `\show' after \the",
        ),
        (
            r"\the\showthe",
            r"\showthe",
            r"You can't use `\showthe' after \the",
        ),
        (r"\the\end", r"\end", r"You can't use `\end' after \the"),
        (
            r"\showthe\noexpand\relax",
            r"\relax",
            r"You can't use `\relax' after \the",
        ),
        (
            r"\setbox0=\hbox{\the\relax}",
            r"\relax",
            r"You can't use `\relax' after \the",
        ),
        (
            r"\setbox0=\hbox{$\showthe A$}",
            "A",
            r"You can't use `the letter A' after \the",
        ),
        (
            r"\edef\x{\the\relax}\end",
            r"\relax",
            r"You can't use `\relax' after \the",
        ),
        (
            r"\message{TS=\the\advance}\end",
            r"\advance",
            r"You can't use `\advance' after \the",
        ),
    ];
    for (body, token, expected) in cases {
        let source = format!("{SETUP}{body}");
        let error = strict_error(&source);
        assert_eq!(error.message, expected, "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }

    for (body, expected) in [
        (r"\the\count\end", "Missing number, treated as zero"),
        (r"\showthe\count\end", "Missing number, treated as zero"),
        (r"\the\bad\end", "Undefined control sequence"),
        (r"\showthe\bad\end", "Undefined control sequence"),
    ] {
        let source = format!("{SETUP}{body}");
        let error = strict_error(&source);
        assert!(
            error.message.contains(expected),
            "{body}: {}",
            error.message
        );
    }
}

#[test]
fn strict_invalid_arithmetic_targets_use_tex_wording() {
    for (body, operation) in [
        (r"\advance\relax by 1", "advance"),
        (r"\multiply\relax by 1", "multiply"),
        (r"\divide\relax by 1", "divide"),
    ] {
        let source = format!("{SETUP}{body}\\end");
        let error = strict_error(&source);
        assert_eq!(
            error.message,
            format!(r"You can't use `\relax' after \{operation}"),
            "{body}"
        );
        assert_eq!(error.span.start, source.rfind(r"\relax").unwrap(), "{body}");
    }
}

#[test]
fn recovered_the_and_showthe_invalid_operands_report_and_use_zero() {
    let source = format!(
        "{SETUP}{}",
        r"\message{TS:START}
\message{TS:A=\the\relax}
\message{TS:B=\the A}
\message{TS:C=\the\advance}
\showthe\relax
\showthe\show
\edef\x{\the\relax}\message{TS:D=\meaning\x}
\message{TS:E=\the\noexpand\relax}
\message{TS:F=\the\count0}\showthe\count0
\message{TS:G=\the\toks0}\showthe\toks0
\message{TS:H=\the\face}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "recovering.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "TS:START",
            "TS:A=0",
            "TS:B=0",
            "TS:C=0",
            "TS:D=macro:->0",
            "TS:E=0",
            "TS:F=0",
            "TS:G=",
            "TS:H=\\face ",
        ]
    );
    assert_eq!(engine.diagnostic_count(), 11);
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
            "TeX diagnostic: ! You can't use `\\relax' after \\the.",
            "TeX diagnostic: ! You can't use `the letter A' after \\the.",
            "TeX diagnostic: ! You can't use `\\advance' after \\the.",
            "TeX diagnostic: ! You can't use `\\relax' after \\the.",
            "TeX diagnostic: ! You can't use `\\show' after \\the.",
            "TeX diagnostic: ! You can't use `\\relax' after \\the.",
            "TeX diagnostic: ! You can't use `\\relax' after \\the.",
        ]
    );
    assert!(
        source_map
            .warnings
            .iter()
            .filter(|warning| warning.message.starts_with("TeX diagnostic: > 0."))
            .count()
            >= 2,
        "{:?}",
        source_map.warnings
    );
}

#[test]
fn valid_the_and_showthe_operands_keep_their_execution() {
    let source = format!(
        "{SETUP}{}",
        r"\count0=7 \dimen0=2.5pt \skip0=3pt plus 1pt \toks0={AB}
\message{TV=\the\count0;\the\dimen0;\the\skip0;\the\toks0;\the\face}
\showthe\count0\showthe\dimen0\showthe\skip0\showthe\toks0\showthe\face
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "valid.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 5);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [r"TV=7;2.5pt;3.0pt plus 1.0pt;AB;\face "]
    );
    let shown: Vec<&str> = source_map
        .warnings
        .iter()
        .filter_map(|warning| warning.message.strip_prefix("TeX diagnostic: > "))
        .collect();
    assert_eq!(shown.len(), 5);
    for (actual, expected) in
        shown
            .iter()
            .zip(["7.", "2.5pt.", "3.0pt plus 1.0pt.", "AB.", "\\face ."])
    {
        assert!(actual.starts_with(expected), "{actual:?}");
        assert!(actual.contains("\\showthe"), "{actual:?}");
    }
}
