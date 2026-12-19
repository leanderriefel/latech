use latech_core::{TexEngine, TexFormat, TexInputMode};

fn initialization(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine
}

fn drain(engine: &mut TexEngine<'_>) {
    while engine.next().unwrap().is_some() {}
}

fn messages(engine: &mut TexEngine<'_>) -> Vec<String> {
    engine
        .take_source_map()
        .warnings
        .into_iter()
        .map(|warning| warning.message)
        .collect()
}

#[test]
fn thread_margin_is_a_scoped_dimen_parameter() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfthreadmargin}
\pdfthreadmargin=3pt
\message{B=\the\pdfthreadmargin}
{\pdfthreadmargin=1pt \message{C=\the\pdfthreadmargin}}
\message{D=\the\pdfthreadmargin}
\advance\pdfthreadmargin by 2pt
\message{E=\the\pdfthreadmargin}
\multiply\pdfthreadmargin by 2
\message{F=\the\pdfthreadmargin}
{\global\pdfthreadmargin=-2pt}
\message{G=\the\pdfthreadmargin}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0.0pt",
            "TeX message: B=3.0pt",
            "TeX message: C=1.0pt",
            "TeX message: D=3.0pt",
            "TeX message: E=5.0pt",
            "TeX message: F=10.0pt",
            "TeX message: G=-2.0pt",
        ]
    );
}

#[test]
fn thread_margin_survives_native_format_round_trip() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \pdfthreadmargin=3pt \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfthreadmargin}
{\pdfthreadmargin=1pt \message{B=\the\pdfthreadmargin}}
\message{C=\the\pdfthreadmargin}
\pdfthreadmargin=-2pt
\message{D=\the\pdfthreadmargin}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=3.0pt",
            "TeX message: B=1.0pt",
            "TeX message: C=3.0pt",
            "TeX message: D=-2.0pt",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=3.0pt");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}
