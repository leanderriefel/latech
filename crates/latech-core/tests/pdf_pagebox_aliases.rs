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
fn obsolete_pagebox_parameters_are_scoped_pdftex_integers() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\pdfforcepagebox=4 \pdfoptionalwaysusepdfpagebox=5
\message{B=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
{\pdfforcepagebox=2 \pdfoptionalwaysusepdfpagebox=1
\message{C=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}}
\message{D=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\global\pdfoptionalwaysusepdfpagebox=7
\advance\pdfforcepagebox by 3
\message{E=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0,0",
            "TeX message: B=4,5",
            "TeX message: C=2,1",
            "TeX message: D=4,5",
            "TeX message: E=7,7",
        ]
    );
}

#[test]
fn obsolete_pagebox_parameters_survive_native_format_round_trip() {
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2
\pdfforcepagebox=4 \pdfoptionalwaysusepdfpagebox=5 \dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
{\pdfforcepagebox=2 \pdfoptionalwaysusepdfpagebox=1
\message{B=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}}
\message{C=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\pdfforcepagebox=-2
\message{D=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=4,5",
            "TeX message: B=2,1",
            "TeX message: C=4,5",
            "TeX message: D=-2,5",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=4,5");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn obsolete_pagebox_parameters_default_to_zero_in_a_fresh_format() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let mut engine = restored
        .start_job(
            r"\message{DEF=\the\pdfforcepagebox,\the\pdfoptionalwaysusepdfpagebox}
\end",
            "job.tex",
        )
        .unwrap();
    drain(&mut engine);
    assert_eq!(messages(&mut engine), ["TeX message: DEF=0,0"]);
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn obsolete_pagebox_parameters_require_pdftex_compatibility() {
    for command in ["pdfforcepagebox", "pdfoptionalwaysusepdfpagebox"] {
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
