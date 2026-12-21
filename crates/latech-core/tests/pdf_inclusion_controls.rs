use latech_core::{TexEngine, TexFormat, TexInputMode, TexTokenKind};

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
fn inclusion_controls_are_scoped_pdftex_integers() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
\pdfinclusionerrorlevel=2 \pdfoptionpdfinclusionerrorlevel=-3 \pdfsuppresswarningpagegroup=4
\message{B=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
{\pdfinclusionerrorlevel=-1 \pdfoptionpdfinclusionerrorlevel=5 \pdfsuppresswarningpagegroup=-2
\message{C=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}}
\message{D=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
\global\pdfinclusionerrorlevel=7
\advance\pdfsuppresswarningpagegroup by 3
\message{E=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0,0,0",
            "TeX message: B=2,-3,4",
            "TeX message: C=-1,5,-2",
            "TeX message: D=2,-3,4",
            "TeX message: E=7,-3,7",
        ]
    );
}

#[test]
fn inclusion_controls_survive_native_format_round_trip() {
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2
\pdfinclusionerrorlevel=-1 \pdfoptionpdfinclusionerrorlevel=2 \pdfsuppresswarningpagegroup=3 \dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
{\pdfinclusionerrorlevel=4 \pdfoptionpdfinclusionerrorlevel=5 \pdfsuppresswarningpagegroup=6
\message{B=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}}
\message{C=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=-1,2,3",
            "TeX message: B=4,5,6",
            "TeX message: C=-1,2,3",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=-1,2,3");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn inclusion_controls_default_to_zero_in_a_fresh_format() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let mut engine = restored
        .start_job(
            r"\message{DEF=\the\pdfinclusionerrorlevel,\the\pdfoptionpdfinclusionerrorlevel,\the\pdfsuppresswarningpagegroup}
\end",
            "job.tex",
        )
        .unwrap();
    drain(&mut engine);
    assert_eq!(messages(&mut engine), ["TeX message: DEF=0,0,0"]);
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn inclusion_controls_require_pdftex_compatibility() {
    for command in [
        "pdfinclusionerrorlevel",
        "pdfoptionpdfinclusionerrorlevel",
        "pdfsuppresswarningpagegroup",
    ] {
        let source = format!(r"\catcode123=1 \catcode125=2 \{command}=1\end");
        let mut engine = TexEngine::new_initialization(&source);
        engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
        let mut surfaced = false;
        while let Some(token) = engine.next().unwrap() {
            if let TexTokenKind::Control(id) = token.kind
                && engine.name(id) == command
            {
                surfaced = true;
            }
        }
        assert!(
            surfaced,
            "\\{command} must stay undefined without pdfTeX compatibility"
        );
    }
}
