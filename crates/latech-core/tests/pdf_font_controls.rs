use latech_core::{MemoryFiles, TexEngine, TexFormat, TexInputMode};

fn font_metrics(characters: &[u8]) -> Vec<u8> {
    let first = characters[0];
    let last = characters[characters.len() - 1];
    let count = characters.len();
    let widths = count + 1;
    let params = 22;
    let header = 2usize;
    let words = 6 + header + count + widths + 3 + params;
    let mut bytes = Vec::with_capacity(words * 4);
    for value in [
        words,
        header,
        usize::from(first),
        usize::from(last),
        widths,
        1,
        1,
        1,
        0,
        0,
        0,
        params,
    ] {
        bytes.extend_from_slice(&(u16::try_from(value).unwrap()).to_be_bytes());
    }
    let mut table = vec![0_u32, 10 << 20];
    for index in 0..count {
        table.push(u32::try_from(index + 1).unwrap() << 24);
    }
    table.push(0);
    table.extend(std::iter::repeat_n(1 << 19, count));
    table.extend([0, 0, 0]);
    table.resize(words - 6, 0);
    for word in table {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

fn files_with_font() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    files
        .insert_binary("single.tfm", font_metrics(&[65, 66]))
        .unwrap();
    files
}

fn initialization<'a>(source: &'a str, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = TexEngine::initialization_with_provider(source, "job.tex", files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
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
fn font_size_and_movechars_are_scoped_pdftex_controls() {
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\font\g=single at 12.345pt
\message{A=\the\pdfmovechars,\pdffontsize\f,\pdffontsize\g}
\pdfmovechars=2
\message{B=\the\pdfmovechars,\pdffontsize\f}
{\pdfmovechars=-3 \pdfmovechars=5 \message{C=\the\pdfmovechars}}
\message{D=\the\pdfmovechars}
\advance\pdfmovechars by 4
\message{E=\the\pdfmovechars}
\global\pdfmovechars=7
\message{F=\the\pdfmovechars}
\end";
    let mut files = files_with_font();
    let mut engine = initialization(source, &mut files);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0,10.0pt,12.345pt",
            "TeX message: B=2,10.0pt",
            "TeX message: C=5",
            "TeX message: D=2",
            "TeX message: E=6",
            "TeX message: F=7",
        ]
    );
}

#[test]
fn font_controls_require_pdftex_compatibility() {
    for command in ["pdffontsize", "pdfmovechars", "pdfincludechars"] {
        let source = format!(r"\catcode123=1 \catcode125=2 \{command}=1\end");
        let mut engine = TexEngine::new_initialization(&source);
        engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
        let mut surfaced = false;
        while let Some(token) = engine.next().unwrap() {
            if let latech_core::TexTokenKind::Control(id) = token.kind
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

#[test]
fn font_controls_survive_a_native_format_with_job_local_font_state() {
    let mut files = files_with_font();
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfmovechars=5
\dump",
        &mut files,
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\pdfoutput=1
\message{A=\the\pdfmovechars,\pdffontsize\f}
\pdfincludechars\f{A}
\message{B=\the\pdfmovechars}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    engine.enable_source_typesetting().unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=5,10.0pt",
            "Primitive \\pdfmovechars is obsolete.",
            "TeX message: B=0",
        ]
    );
    assert_eq!(
        engine.take_pdf_included_chars(),
        [(1, (10 * 65_536, ['A'].into_iter().collect()))]
            .into_iter()
            .collect()
    );

    let mut second = restored.start_job(job, "job.tex").unwrap();
    second.enable_source_typesetting().unwrap();
    drain(&mut second);
    assert_eq!(
        messages(&mut second),
        [
            "TeX message: A=5,10.0pt",
            "Primitive \\pdfmovechars is obsolete.",
            "TeX message: B=0",
        ]
    );
    assert_eq!(
        second.take_pdf_included_chars(),
        [(1, (10 * 65_536, ['A'].into_iter().collect()))]
            .into_iter()
            .collect()
    );
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn movechars_warns_at_font_use_restores_groups_and_resets_once() {
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfmovechars=6
{\pdfmovechars=2 \shipout\hbox{\f A}\message{IN=\the\pdfmovechars}}
\message{GROUP=\the\pdfmovechars}
\pdfmovechars=3
\shipout\hbox{\f B}
\message{OUT=\the\pdfmovechars}
\pdfincludechars\f{AB}
\message{INC=\the\pdfmovechars}
\shipout\hbox{\vrule width1bp height1bp}
\message{RULE=\the\pdfmovechars}
\end";
    let mut files = files_with_font();
    let mut engine = initialization(source, &mut files);
    drain(&mut engine);
    let warnings = messages(&mut engine);
    assert_eq!(
        warnings
            .iter()
            .filter(|line| *line == "Primitive \\pdfmovechars is obsolete.")
            .count(),
        1
    );
    assert!(
        warnings.contains(&"TeX message: IN=0".to_owned()),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&"TeX message: GROUP=6".to_owned()),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&"TeX message: OUT=3".to_owned()),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&"TeX message: INC=3".to_owned()),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&"TeX message: RULE=3".to_owned()),
        "{warnings:?}"
    );
}

#[test]
fn format_capture_rejects_pdf_font_use_state() {
    let mut files = files_with_font();
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfincludechars\f{A}
\dump",
        &mut files,
    );
    init.enable_format_capture().unwrap();
    let error = init.run_format_initialization().unwrap_err();
    assert!(
        error
            .message
            .contains("after PDF font use or character inclusion"),
        "{}",
        error.message
    );
}

#[test]
fn includechars_merges_marked_chars_and_ignores_absent_metric_glyphs() {
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfmovechars=2
\pdfincludechars\f{A}
\pdfincludechars\f{ABZ}
\message{AFTER=\the\pdfmovechars}
\end";
    let mut files = files_with_font();
    let mut engine = initialization(source, &mut files);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "Primitive \\pdfmovechars is obsolete.",
            "TeX message: AFTER=0",
        ]
    );
    assert_eq!(
        engine.take_pdf_included_chars(),
        [(1, (10 * 65_536, ['A', 'B'].into_iter().collect()))]
            .into_iter()
            .collect()
    );
}

#[test]
fn empty_includechars_marks_font_use_without_retaining_glyphs() {
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfmovechars=1
\pdfincludechars\f{}
\message{AFTER=\the\pdfmovechars}
\end";
    let mut files = files_with_font();
    let mut engine = initialization(source, &mut files);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "Primitive \\pdfmovechars is obsolete.",
            "TeX message: AFTER=0",
        ]
    );
    assert!(engine.take_pdf_included_chars().is_empty());
}

#[test]
fn invalid_dvi_and_nullfont_font_controls_report_errors() {
    let mut files = files_with_font();
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=0
\pdfincludechars\f{A}
\end";
    let mut engine = initialization(source, &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("DVI \\pdfincludechars must fail"),
            Err(error) => break error,
        }
    };
    assert!(
        error
            .message
            .contains(r"\pdfincludechars is unavailable in DVI mode"),
        "{}",
        error.message
    );

    let mut files = files_with_font();
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfincludechars\nullfont{A}
\end";
    let mut engine = initialization(source, &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("nullfont inclusion must fail"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, r"\pdfincludechars: invalid font identifier");

    let mut files = files_with_font();
    let source = r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=0
\message{SIZE=\pdffontsize\f}
\message{BAD=\pdffontsize\nullfont}
\end";
    let mut engine = initialization(source, &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("nullfont size must fail"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, r"\pdffontsize: invalid font identifier");
    let warnings = engine
        .take_source_map()
        .warnings
        .into_iter()
        .map(|warning| warning.message)
        .collect::<Vec<_>>();
    assert_eq!(warnings, ["TeX message: SIZE=10.0pt"]);
}
