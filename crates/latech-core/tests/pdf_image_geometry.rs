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
fn pagebox_and_px_dimen_are_scoped_pdftex_parameters() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfpagebox,\the\pdfpxdimen,\number\pdfpxdimen}
\pdfpagebox=4 \pdfpxdimen=2pt
\message{B=\the\pdfpagebox,\the\pdfpxdimen}
{\pdfpagebox=1 \pdfpxdimen=3sp \message{C=\the\pdfpagebox,\the\pdfpxdimen,\number\dimexpr 2px\relax}}
\message{D=\the\pdfpagebox,\the\pdfpxdimen}
\advance\pdfpxdimen by 1pt \message{E=\the\pdfpxdimen}
\multiply\pdfpxdimen by 2 \message{F=\the\pdfpxdimen}
{\global\pdfpagebox=5 \pdfpxdimen=1in \divide\pdfpxdimen by 96 \message{G=\the\pdfpagebox,\the\pdfpxdimen}}
\message{G2=\the\pdfpagebox,\the\pdfpxdimen}
\pdfpxdimen=1in \divide\pdfpxdimen by 96
\message{H=\the\pdfpxdimen,\number\dimexpr 1200px\relax,\number\dimexpr 0.7px\relax}
\pdfpxdimen=65782sp
\message{I=\number\dimexpr 0.7px\relax,\number\dimexpr 1.5px\relax,\number\dimexpr 0.001px\relax,\number\dimexpr 123.456789px\relax}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0,1.00375pt,65782",
            "TeX message: B=4,2.0pt",
            "TeX message: C=1,0.00005pt,6",
            "TeX message: D=4,2.0pt",
            "TeX message: E=3.0pt",
            "TeX message: F=6.0pt",
            "TeX message: G=5,0.7528pt",
            "TeX message: G2=5,6.0pt",
            "TeX message: H=0.7528pt,59203200,34535",
            "TeX message: I=46047,98673,66,8121234",
        ]
    );
}

#[test]
fn page_geometry_parameters_survive_native_format_round_trip() {
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2
\pdfpagebox=4 \pdfpxdimen=2pt \dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfpagebox,\the\pdfpxdimen}
{\pdfpagebox=1 \pdfpxdimen=3sp \message{B=\the\pdfpagebox,\the\pdfpxdimen,\number\dimexpr 2px\relax}}
\message{C=\the\pdfpagebox,\the\pdfpxdimen}
\pdfpagebox=5 \pdfpxdimen=1pt
\message{D=\the\pdfpagebox,\the\pdfpxdimen}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=4,2.0pt",
            "TeX message: B=1,0.00005pt,6",
            "TeX message: C=4,2.0pt",
            "TeX message: D=5,1.0pt",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=4,2.0pt");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn page_geometry_parameters_keep_defaults_in_a_fresh_format() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let mut engine = restored
        .start_job(
            r"\message{INIT=\the\pdfpagebox,\the\pdfpxdimen}
\pdfpxdimen=1in \divide\pdfpxdimen by 96
\message{PX=\number\dimexpr 1200px\relax}
\end",
            "job.tex",
        )
        .unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        ["TeX message: INIT=0,1.00375pt", "TeX message: PX=59203200",]
    );
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn px_unit_requires_pdftex_compatibility() {
    let mut engine = TexEngine::new_initialization(r"\catcode123=1 \catcode125=2 \dimen0=1px \end");
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("px unit must not work without pdfTeX compatibility"),
            Err(error) => break error,
        }
    };
    assert!(
        error.message.contains("dimension unit"),
        "{}",
        error.message
    );
}
