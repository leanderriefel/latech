use latech_core::{CompileError, MemoryFiles, TexEngine, TexInputMode, TexInteractionMode};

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
    files.insert("data.txt", "lb-data\n").unwrap();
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

fn engine<'a>(source: &'a str, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = TexEngine::initialization_with_provider(source, "source.tex", files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine
}

fn strict_error(source: &str) -> CompileError {
    let mut files = fonts();
    let mut engine = engine(source, &mut files);
    loop {
        match engine.next() {
            Ok(Some(token)) => assert!(
                engine.initialization_output_allowed(token.kind),
                "{source:?} produced {:?}",
                token.kind
            ),
            Ok(None) => panic!("strict mode case should fail: {source}"),
            Err(error) => return error,
        }
    }
}

struct RecoveryRun {
    diagnostic_count: usize,
    diagnostics: Vec<String>,
    messages: Vec<String>,
    warnings: Vec<String>,
    pages: usize,
    specials: Vec<Vec<u8>>,
}

fn run_recovered(source: &str) -> RecoveryRun {
    let mut files = fonts();
    let mut engine = engine(source, &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    let diagnostic_count = engine.diagnostic_count();
    let pages = engine.shipped_pages().len();
    let specials = engine
        .shipped_pages()
        .iter()
        .flat_map(|page| page.specials())
        .map(|special| special.payload.to_vec())
        .collect();
    let source_map = engine.take_source_map();
    let diagnostics = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
                .to_owned()
        })
        .collect();
    let warnings: Vec<String> = source_map
        .warnings
        .iter()
        .map(|warning| warning.message.clone())
        .collect();
    let messages = warnings
        .iter()
        .filter_map(|warning| warning.strip_prefix("TeX message: "))
        .map(str::to_owned)
        .collect();
    RecoveryRun {
        diagnostic_count,
        diagnostics,
        messages,
        warnings,
        pages,
        specials,
    }
}

#[test]
fn remaining_missing_left_braces_stop_strict_jobs_with_tex_diagnostic() {
    let cases = [
        (r"\mark A", "A"),
        (r"\mark\end", "\\end"),
        (r"\marks1 A", "A"),
        (r"\toks0 A", "A"),
        (r"\toks1=\end", "\\end"),
        (r"\output A", "A"),
        (r"\everypar A", "A"),
        (r"\special A", "A"),
        (r"\special\end", "\\end"),
        (r"\special shipout A", "A"),
        (r"\pdfescapehex A", "A"),
        (r"\pdfescapehex\end", "\\end"),
        (r"\pdfescapename A", "A"),
        (r"\pdfmatch A", "A"),
        (r"\pdfcolorstackinit A", "A"),
        (r"\pdfliteral A", "A"),
        (r"\pdfstrcmp A", "A"),
        (r"\strcmp A", "A"),
        (r"\pdffilesize A", "A"),
        (r"\pdfmdfivesum A", "A"),
        (r"\mdfivesum A", "A"),
        (r"\expanded A", "A"),
        (r"\detokenize A", "A"),
        (r"\unexpanded A", "A"),
        (r"\lowercase A", "A"),
        (r"\uppercase A", "A"),
        (r"\showtokens A", "A"),
    ];
    for (body, token) in cases {
        let source = format!("{SETUP}{body}\n");
        let error = strict_error(&source);
        assert_eq!(error.message, "Missing { inserted", "{body}");
        assert_eq!(error.span.start, source.rfind(token).unwrap(), "{body}");
    }

    let source = format!(
        "{SETUP}\\toks0={{\\shipout\\box255}}\\output=\\toks0\\vsize=10pt \\topskip=0pt \\hbox{{A}}\\penalty-10000\\end\n"
    );
    let error = strict_error(&source);
    assert_eq!(error.message, "Missing { inserted");
    assert_eq!(error.span.start, source.rfind("\\penalty").unwrap());
    let origin = error
        .notes
        .iter()
        .find(|note| note.message == "expanded token originated here")
        .expect("output token origin note");
    assert_eq!(origin.span.start, source.rfind("\\shipout").unwrap());
}

#[test]
fn recovered_left_brace_scanners_match_tex_and_continue() {
    let source = format!(
        "{SETUP}{}",
        r"\lccode66=65 \uccode97=65
\message{LB:START}
\toks0=A}\message{LB:T=\the\toks0}
\toks1=\relax B}\message{LB:R=\the\toks1}
\message{LB:C=\pdfstrcmp A}B}}
\message{LB:H=\pdfescapehex E}}
\message{LB:M=\pdfmdfivesum A}}
\message{LB:F=\pdffilesize data.txt}}
\message{LB:E=\expanded A}}
\message{LB:D=\detokenize A}}
\message{LB:U=\unexpanded A}}
\showtokens A}
\setbox0=\hbox{\lowercase B}}\message{LB:LW=\the\wd0}
\setbox1=\hbox{\uppercase a}}\message{LB:UW=\the\wd1}
\output=\shipout\box255\message{LB:MARK=\botmark}}\mark A}
\vsize=10pt \topskip=0pt
\hbox{A}\penalty-10000
\shipout\box0
\shipout\box1
\message{LB:DONE}
\end"
    );
    let run = run_recovered(&source);
    assert_eq!(run.diagnostic_count, 16);
    assert_eq!(run.pages, 3);
    assert_eq!(
        run.messages,
        [
            "LB:START",
            "LB:T=A",
            "LB:R=B",
            "LB:C=-1",
            "LB:H=45",
            "LB:M=7FC56270E7A70FA81A5935B72EACBE29",
            "LB:F=8",
            "LB:E=A",
            "LB:D=A",
            "LB:U=A",
            "LB:LW=5.0pt",
            "LB:UW=5.0pt",
            "LB:MARK=A",
            "LB:DONE",
        ]
    );
    assert_eq!(
        run.diagnostics,
        vec!["TeX diagnostic: ! Missing { inserted."; 15]
    );
    assert!(
        run.warnings
            .iter()
            .any(|warning| warning.starts_with("TeX diagnostic: > A."))
    );
}

#[test]
fn utility_aliases_use_the_same_missing_brace_recovery() {
    let source = format!(
        "{SETUP}{}",
        r"\message{AL:S=\strcmp A}B}}
\message{AL:F=\filesize data.txt}}
\message{AL:M=\mdfivesum A}}
\end"
    );
    let run = run_recovered(&source);
    assert_eq!(run.diagnostic_count, 4);
    assert_eq!(
        run.messages,
        ["AL:S=-1", "AL:F=8", "AL:M=7FC56270E7A70FA81A5935B72EACBE29",]
    );
    assert_eq!(
        run.diagnostics,
        vec!["TeX diagnostic: ! Missing { inserted."; 4]
    );
}

#[test]
fn recovered_special_missing_brace_keeps_payload_and_box_width() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\hbox{\special A}\kern2pt\vrule width1pt height1pt depth0pt}
\message{SP:W=\the\wd0}
\shipout\box0
\end"
    );
    let run = run_recovered(&source);
    assert_eq!(run.diagnostic_count, 1);
    assert_eq!(run.diagnostics, ["TeX diagnostic: ! Missing { inserted."]);
    assert_eq!(run.messages, ["SP:W=3.0pt"]);
    assert_eq!(run.pages, 1);
    assert_eq!(run.specials, [b"A".to_vec()]);
}
