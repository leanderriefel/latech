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
fn missing_numbers_stop_strict_jobs_with_tex_diagnostic() {
    let cases = [
        (r"\count\end", "\\count"),
        (r"\count0=\end", "\\count"),
        (r"\dimen0=\end", "\\dimen"),
        (r"\skip0=\end", "\\skip"),
        (r"\muskip0=\end", "\\muskip"),
        (r"\setbox0=\hbox{A}\wd0=\end", "\\wd"),
        (r"\setbox0=\hbox{A}\ht0=\end", "\\ht"),
        (r"\setbox0=\hbox{A}\dp0=\end", "\\dp"),
        (r"\prevdepth=\end", "\\prevdepth"),
        (r"\sfcode65=\end", "\\sfcode"),
        (r"\lccode65=\end", "\\lccode"),
        (r"\mathcode65=\end", "\\mathcode"),
        (r"\delcode65=\end", "\\delcode"),
        (r"\prevgraf=\end", "\\prevgraf"),
        (r"\language=\end", "\\language"),
        (r"\escapechar=\end", "\\escapechar"),
        (r"\penalty\end", "\\penalty"),
        (r"\kern\end", "\\kern"),
        (r"\setbox0=\hbox{\hskip\end}", "\\hskip"),
        (r"\setbox0=\vbox{\vskip\end}", "\\vskip"),
        (r"\setbox0=\hbox{$\mkern\end A$}", "\\mkern"),
        (r"\setbox0=\hbox{\vrule width\end}", "\\vrule"),
        (r"\advance\count0 by\end", "\\advance"),
        (r"\multiply\count0 by\end", "\\multiply"),
        (r"\advance\dimen0 by\end", "\\advance"),
        (r"\ifnum\end", "\\ifnum"),
        (r"\ifcase\end", "\\ifcase"),
        (r"\ifodd\end", "\\ifodd"),
        (r"\char\end", "\\char"),
        (r"\number\end", "\\number"),
        (r"\romannumeral\end", "\\romannumeral"),
        (r"\font\foo=single at\end", "\\font"),
        (r"\openin\end", "\\openin"),
        (r"\closein\end", "\\closein"),
        (r"\openout\end", "\\openout"),
        (r"\ifeof\end", "\\ifeof"),
        (r"\toks\end", "\\toks"),
        (r"\toksdef\a=\end", "\\toksdef"),
        (r"\countdef\a=\end", "\\countdef"),
        (r"\parshape=\end", "\\parshape"),
    ];
    for (body, token) in cases {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(error.message, "Missing number, treated as zero", "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
}

#[test]
fn missing_left_braces_stop_strict_jobs_with_tex_diagnostic() {
    let cases = [
        r"\setbox0=\hbox\end",
        r"\setbox0=\hbox{\discretionary\end}",
        r"\setbox0=\hbox{$\overline\end$}",
        r"\setbox0=\hbox{$\underline\end$}",
        r"\setbox0=\hbox{$\mathchoice\end$}",
        r"\setbox0=\hbox{$\mathord\end$}",
        r"\message\end",
        r"\setbox0=\hbox{\message\end}",
        r"\write1\end",
        r"\insert1\end",
        r"\hyphenation\end",
    ];
    for body in cases {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(error.message, "Missing { inserted", "{body}");
        assert_eq!(error.span.start, source.rfind("\\end").unwrap(), "{body}");
    }
}

#[test]
fn recovered_missing_numbers_report_use_zero_and_replay_the_token() {
    let source = format!(
        "{SETUP}{}",
        r"\count0=7 \setbox0=\hbox{\count0=A\message{M:C=\the\count0}}\message{M:CW=\the\wd0}
\dimen0=5pt \setbox0=\hbox{\dimen0=A\message{M:D=\the\dimen0}}\message{M:DW=\the\wd0}
\skip0=1pt \setbox0=\hbox{\skip0=A\message{M:S=\the\skip0}}\message{M:SW=\the\wd0}
\muskip0=1mu \setbox0=\hbox{$\muskip0=A\message{M:U=\the\muskip0}$}\message{M:UW=\the\wd0}
\count0=5 \setbox0=\hbox{\advance\count0 by A\message{M:A=\the\count0}}\message{M:AW=\the\wd0}
\setbox0=\hbox{\prevgraf=A\message{M:P=\the\prevgraf}}\message{M:PW=\the\wd0}
\setbox0=\hbox{A\vrule width A}\message{M:R=\the\wd0}
\message{M:N=\number A}
\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "missing-numbers.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 12);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "M:C=0",
            "M:CW=5.0pt",
            "M:D=0.0pt",
            "M:DW=5.0pt",
            "M:S=0.0pt",
            "M:SW=5.0pt",
            "M:U=0.0mu",
            "M:UW=5.0pt",
            "M:A=5",
            "M:AW=5.0pt",
            "M:P=0",
            "M:PW=5.0pt",
            "M:R=10.0pt",
            "M:N=0A",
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
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Illegal unit of measure (pt inserted).",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Illegal unit of measure (pt inserted).",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Illegal unit of measure (mu inserted).",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Missing number, treated as zero.",
            "TeX diagnostic: ! Illegal unit of measure (pt inserted).",
            "TeX diagnostic: ! Missing number, treated as zero.",
        ]
    );
}

#[test]
fn recovered_missing_left_brace_continues_in_restricted_lists() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\hbox{\discretionary{A}}\message{M:W=\the\wd0}
\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "missing-braces.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 5);
    let source_map = engine.take_source_map();
    assert_eq!(messages(&source_map.warnings), ["M:W=0.0pt"]);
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
            "TeX diagnostic: ! Missing { inserted.",
            "TeX diagnostic: ! Missing { inserted.",
            "TeX diagnostic: ! Missing } inserted.",
            "TeX diagnostic: ! Improper discretionary list.",
            "TeX diagnostic: ! Missing } inserted.",
        ]
    );
}
