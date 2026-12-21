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
fn pages_attr_is_a_scoped_token_parameter() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfpagesattr}
\pdfpagesattr={/Rotate 90}
\message{B=\the\pdfpagesattr}
{\pdfpagesattr={/Rotate 180}\message{C=\the\pdfpagesattr}}
\message{D=\the\pdfpagesattr}
\global\pdfpagesattr={/Custom (global)}
\message{E=\the\pdfpagesattr}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=",
            "TeX message: B=/Rotate 90",
            "TeX message: C=/Rotate 180",
            "TeX message: D=/Rotate 90",
            r"TeX message: E=/Custom (global)",
        ]
    );
}

#[test]
fn pages_attr_survives_native_format_round_trip() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \pdfpagesattr={/Rotate 90} \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfpagesattr}
{\pdfpagesattr={/Rotate 180}\message{B=\the\pdfpagesattr}}
\message{C=\the\pdfpagesattr}
\pdfpagesattr={}
\message{D=\the\pdfpagesattr}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=/Rotate 90",
            "TeX message: B=/Rotate 180",
            "TeX message: C=/Rotate 90",
            "TeX message: D=",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=/Rotate 90");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}
