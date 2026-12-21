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
fn invalid_box_specifications_stop_strict_jobs_with_tex_diagnostic() {
    let cases = [
        (r"\setbox0=\end", "\\end"),
        (r"\setbox0=A", "A"),
        (r"\setbox0=\kern1pt", "\\kern"),
        (r"\setbox0=\hrule height1pt", "\\hrule"),
        (r"\setbox0=\vrule width1pt", "\\vrule"),
        (r"\setbox0=\unhbox0", "\\unhbox"),
        (r"\setbox0=\raise 1pt\hbox{A}", "\\raise"),
        (r"\setbox0=\moveleft 1pt\hbox{A}", "\\moveleft"),
        (r"\setbox0=\message{A}", "\\message"),
        (r"\setbox0=\relax\kern1pt", "\\kern"),
        (r"\def\BoxA{\hbox{A}}\setbox0=\noexpand\BoxA\end", "\\end"),
        (r"\shipout\end", "\\end"),
        (r"\shipout A", "A"),
        (r"\shipout\kern1pt", "\\kern"),
        (r"\shipout\raise 1pt\hbox{A}", "\\raise"),
        (r"\shipout\relax\kern1pt", "\\kern"),
        (r"\leaders\end", "\\end"),
        (r"\leaders A", "A"),
        (r"\leaders\kern1pt", "\\kern"),
        (r"\leaders\raise 1pt\hbox{A}", "\\raise"),
        (r"\leaders\relax\kern1pt", "\\kern"),
        (r"\moveleft 1pt\end", "\\end"),
        (r"\moveright 1pt A", "A"),
        (r"\moveleft 1pt\raise 1pt\hbox{A}", "\\raise"),
        (r"\setbox0=\hbox{\raise 1pt\end}", "\\end"),
        (r"\setbox0=\hbox{\lower 1pt A}", "A"),
        (r"\setbox0=\hbox{\raise 1pt\relax\kern1pt}", "\\kern"),
        (
            r"\setbox0=\hbox{\raise 1pt\moveleft 1pt\hbox{A}}",
            "\\moveleft",
        ),
    ];
    for (body, token) in cases {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(error.message, "A <box> was supposed to be here", "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }
}

#[test]
fn recovered_box_specifications_preserve_boxes_and_replay_offending_tokens() {
    let source = format!(
        "{SETUP}{}",
        r"\message{BS:START}
\setbox0=\hbox{A}\message{BS:OLD=\the\wd0}
\setbox0=\kern1pt\message{BS:KEEP=\the\wd0}
\setbox1=\relax\hbox{A}\message{BS:RELAX=\the\wd1}
\setbox2=\message{BS:REPLAY}\message{BS:VOID=\ifvoid2 void\else box\fi}
\setbox3=\hbox{\setbox0=\raise 1pt\hbox{A}\message{BS:IN=\the\wd0}}
\message{BS:OUTER=\the\wd3}
\setbox4=\hbox{\raise 1pt\relax\hbox{A}}\message{BS:SHIFT=\the\wd4}
\setbox5=\hbox{A}\moveleft 1pt\message{BS:SHIFTREPLAY}
\leaders\kern1pt\vskip2pt\message{BS:LEADV}
\setbox1=\hbox{\leaders\kern1pt\hskip2pt A}\message{BS:LEADH=\the\wd1}
\shipout\kern1pt\message{BS:SHIPREPLAY}
\setbox0=\hbox{AA}\shipout\box0
\message{BS:DONE}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "box-specs.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 7);
    assert_eq!(engine.shipped_pages().len(), 2);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "BS:START",
            "BS:OLD=5.0pt",
            "BS:KEEP=5.0pt",
            "BS:RELAX=5.0pt",
            "BS:REPLAY",
            "BS:VOID=void",
            "BS:IN=5.0pt",
            "BS:OUTER=5.0pt",
            "BS:SHIFT=5.0pt",
            "BS:SHIFTREPLAY",
            "BS:LEADV",
            "BS:LEADH=8.0pt",
            "BS:SHIPREPLAY",
            "BS:DONE",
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
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
            "TeX diagnostic: ! A <box> was supposed to be here.",
        ]
    );
}

#[test]
fn recovered_box_specification_still_runs_afterassignment() {
    let source = format!(
        "{SETUP}{}",
        r"\def\AFTER{\message{BS:AFTER}}
\setbox0=\hbox{A}
\afterassignment\AFTER\setbox0=\kern1pt\message{BS:KEEP=\the\wd0}
\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "after-box-spec.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 1);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["BS:AFTER", "BS:KEEP=5.0pt"]
    );
}
