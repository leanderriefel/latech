use latech_core::{
    CatCode, CompileError, MemoryFiles, SourceMap, TexEngine, TexFormat, TexTokenKind,
};

const INIT: &str = "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\dump";

fn format(files: &mut MemoryFiles) -> TexFormat {
    let mut engine = TexEngine::initialization_with_provider(INIT, "init.tex", files);
    engine.enable_format_capture().unwrap();
    while engine.next().unwrap().is_some() {}
    engine.capture_format().unwrap()
}

fn execute(
    format: &TexFormat,
    source: &str,
    files: &mut MemoryFiles,
) -> Result<SourceMap, CompileError> {
    let mut engine = format.start_job_with_provider(source, "job.tex", files)?;
    while let Some(token) = engine.next()? {
        assert!(
            matches!(
                token.kind,
                TexTokenKind::Space
                    | TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
            ) || matches!(token.kind, TexTokenKind::Control(id) if engine.name(id) == "par"),
            "unexecuted source token: {:?}",
            token.kind
        );
    }
    Ok(engine.take_source_map())
}

fn has_message(map: &SourceMap, message: &str) -> bool {
    let line = format!("TeX message: {message}");
    map.warnings.iter().any(|warning| warning.message == line)
}

#[test]
fn source_input_and_file_queries_follow_extension_rule() {
    let mut files = MemoryFiles::new();
    files.insert("foo.ltd.tex", "\\message{INPUT-LTD}").unwrap();
    files.insert("foo.ltd", "\\message{INPUT-EXACT}").unwrap();
    files.insert("plain.tex", "\\message{INPUT-PLAIN}").unwrap();
    files
        .insert("plain", "\\message{INPUT-PLAIN-EXACT}")
        .unwrap();
    files
        .insert("z.sty.tex", "\\message{SHOULD-NOT-LOAD}")
        .unwrap();
    files.insert("size.ltd.tex", "AB").unwrap();
    files.insert("size.ltd", "LONGER").unwrap();
    files.insert("size.sty.tex", "XYZ").unwrap();
    files.insert("size.sty", "12345").unwrap();
    files.insert("hash.ltd.tex", "A").unwrap();
    files.insert("hash.ltd", "B").unwrap();
    let format = format(&mut files);
    let source = "\\input foo.ltd \\input plain \
        \\message{SIZE1=\\pdffilesize{size.ltd}} \
        \\message{SIZE2=\\pdffilesize{size.sty}} \
        \\message{HASH=\\pdfmdfivesum file{hash.ltd}}\\end";
    let map = execute(&format, source, &mut files).unwrap();
    assert!(has_message(&map, "INPUT-LTD"));
    assert!(has_message(&map, "INPUT-PLAIN"));
    assert!(!has_message(&map, "INPUT-EXACT"));
    assert!(!has_message(&map, "INPUT-PLAIN-EXACT"));
    assert!(!has_message(&map, "SHOULD-NOT-LOAD"));
    assert!(has_message(&map, "SIZE1=2"));
    assert!(has_message(&map, "SIZE2=5"));
    assert!(has_message(&map, "HASH=7FC56270E7A70FA81A5935B72EACBE29"));

    let error = execute(&format, "\\input z.sty \\end", &mut files).unwrap_err();
    assert!(error.message.contains("z.sty"), "{}", error.message);
}

#[test]
fn read_streams_follow_extension_rule() {
    let mut files = MemoryFiles::new();
    files.insert("stream.ltd.tex", "STREAM-LINE").unwrap();
    files.insert("stream.sty.tex", "STYLE-LINE").unwrap();
    let format = format(&mut files);
    let source = "\\openin0=stream.ltd \\read0 to\\line \\message{READ=\\line}\\closein0 \\end";
    let map = execute(&format, source, &mut files).unwrap();
    assert!(
        map.warnings
            .iter()
            .any(|warning| warning.message.starts_with("TeX message: READ=STREAM-LINE"))
    );
    let source = "\\openin0=stream.sty \\ifeof0 \\message{STY-EOF}\\else\\message{STY-OPEN}\\fi \\closein0 \\end";
    let map = execute(&format, source, &mut files).unwrap();
    assert!(has_message(&map, "STY-EOF"));
    assert!(!has_message(&map, "STY-OPEN"));
}

#[test]
fn staged_generated_inputs_follow_extension_rule() {
    let mut files = MemoryFiles::new();
    let format = format(&mut files);
    let source = "\\immediate\\openout0=staged.ltd.tex \
        \\immediate\\write0{\\string\\message{STAGED-LTD}} \
        \\immediate\\closeout0 \\input{staged.ltd} \\end";
    let map = execute(&format, source, &mut files).unwrap();
    assert!(has_message(&map, "STAGED-LTD"));
    assert_eq!(map.generated_files[0].path, "staged.ltd.tex");

    let source = "\\immediate\\openout0=staged.sty.tex \
        \\immediate\\write0{\\string\\message{STAGED-STY}} \
        \\immediate\\closeout0 \\input{staged.sty} \\end";
    let error = execute(&format, source, &mut files).unwrap_err();
    assert!(error.message.contains("staged.sty"), "{}", error.message);
}
