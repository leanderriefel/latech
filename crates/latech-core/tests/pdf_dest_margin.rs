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
fn dest_margin_is_a_scoped_dimen_parameter() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfdestmargin}
\pdfdestmargin=3pt
\message{B=\the\pdfdestmargin}
{\pdfdestmargin=1pt \message{C=\the\pdfdestmargin}}
\message{D=\the\pdfdestmargin}
\advance\pdfdestmargin by 2pt
\message{E=\the\pdfdestmargin}
\multiply\pdfdestmargin by 2
\message{F=\the\pdfdestmargin}
{\global\pdfdestmargin=-2pt}
\message{G=\the\pdfdestmargin}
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
fn dest_margin_survives_native_format_round_trip() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \pdfdestmargin=3pt \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfdestmargin}
{\pdfdestmargin=1pt \message{B=\the\pdfdestmargin}}
\message{C=\the\pdfdestmargin}
\pdfdestmargin=-2pt
\message{D=\the\pdfdestmargin}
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
