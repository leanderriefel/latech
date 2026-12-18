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
fn suppress_warning_dup_dest_is_a_scoped_integer_parameter() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfsuppresswarningdupdest}
\pdfsuppresswarningdupdest=3
\message{B=\the\pdfsuppresswarningdupdest}
{\pdfsuppresswarningdupdest=0
 \message{C=\the\pdfsuppresswarningdupdest}}
\message{D=\the\pdfsuppresswarningdupdest}
\advance\pdfsuppresswarningdupdest by 2
\message{E=\the\pdfsuppresswarningdupdest}
\multiply\pdfsuppresswarningdupdest by 2
\message{F=\the\pdfsuppresswarningdupdest}
{\global\pdfsuppresswarningdupdest=7}
\message{G=\the\pdfsuppresswarningdupdest}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0",
            "TeX message: B=3",
            "TeX message: C=0",
            "TeX message: D=3",
            "TeX message: E=5",
            "TeX message: F=10",
            "TeX message: G=7",
        ]
    );
}

#[test]
fn suppress_warning_dup_dest_survives_native_format_round_trip() {
    let mut init =
        initialization(r"\catcode123=1 \catcode125=2 \pdfsuppresswarningdupdest=3 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\message{A=\the\pdfsuppresswarningdupdest}
{\pdfsuppresswarningdupdest=0 \message{B=\the\pdfsuppresswarningdupdest}}
\message{C=\the\pdfsuppresswarningdupdest}
\pdfsuppresswarningdupdest=4
\message{D=\the\pdfsuppresswarningdupdest}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=3",
            "TeX message: B=0",
            "TeX message: C=3",
            "TeX message: D=4",
        ]
    );
    let second = restored.start_job(job, "job.tex").unwrap();
    let mut second = second;
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: A=3");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}
