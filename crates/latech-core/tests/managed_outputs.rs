use latech_core::{
    BUNDLED_FONT, CatCode, CompileError, InputProvider, MemoryFiles, SourceMap, TexEngine,
    TexFormat, TexTokenKind,
};

const INIT: &str = "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\dump";
const OLD: &str = "\\def\\State{old}\n";

fn format(source: &str, files: &mut MemoryFiles) -> TexFormat {
    let mut engine = TexEngine::initialization_with_provider(source, "init.tex", files);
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

#[test]
fn metadata_probe_requires_explicit_managed_policy_and_never_publishes() {
    let mut files = MemoryFiles::new();
    files.insert("state.aux", OLD).unwrap();
    let format = format(INIT, &mut files);
    let source = "\\message{SIZE=\\pdffilesize{state.aux}}\\immediate\\openout0=state.aux \\immediate\\write0{replacement}\\immediate\\closeout0 \\end";
    let error = execute(&format, source, &mut files).unwrap_err();
    assert!(error.message.contains("overwrite a compiler input"));
    files.manage_output("state.aux").unwrap();
    let map = execute(&format, source, &mut files).unwrap();
    assert_eq!(map.metadata_sources, [0]);
    assert_eq!(map.managed_metadata_sources, [0]);
    assert_eq!(map.binary_main, 0);
    assert_eq!(map.generated_files[0].text, "replacement\n");
    assert_eq!(
        files.load("job.tex", "state.aux").unwrap().text.as_ref(),
        OLD
    );
}

#[test]
fn auxiliary_reinput_preserves_old_and_replacement_source_origins() {
    let mut files = MemoryFiles::new();
    files.insert("state.aux", OLD).unwrap();
    files.manage_output("state.aux").unwrap();
    let format = format(INIT, &mut files);
    let source = "\\message{SIZE=\\pdffilesize{state.aux}}\\input state.aux \\message{OLD=\\State}\\immediate\\openout0=state.aux \\immediate\\write0{\\string\\def\\string\\State{new}}\\immediate\\closeout0 \\input state.aux \\message{NEW=\\State}\\end";
    let map = execute(&format, source, &mut files).unwrap();
    let old = map.managed_sources[0];
    let new = map.generated_sources[0];
    assert_ne!(old, new);
    assert_eq!(map.sources[old].text.as_ref(), OLD);
    assert_eq!(map.sources[new].text.as_ref(), "\\def\\State{new}\n");
    assert!(map.sources[old].span.end < map.sources[new].span.start);
    assert_eq!(map.source_slice(map.sources[old].span), Some(OLD));
    assert_eq!(
        map.source_slice(map.sources[new].span),
        Some("\\def\\State{new}\n")
    );
    assert_eq!(map.generated_files.len(), 1);
    assert_eq!(map.managed_metadata_sources, map.metadata_sources);
    assert!(
        map.warnings
            .iter()
            .any(|message| message.message == "TeX message: OLD=old")
    );
    assert!(
        map.warnings
            .iter()
            .any(|message| message.message == "TeX message: NEW=new")
    );
}

#[test]
fn actual_font_bytes_stay_protected_after_a_managed_size_probe() {
    let mut files = MemoryFiles::new();
    files.insert_binary("guard.ttf", BUNDLED_FONT).unwrap();
    files.manage_output("guard.ttf").unwrap();
    let format = format(INIT, &mut files);
    let source = "\\message{SIZE=\\pdffilesize{guard.ttf}}\\font\\Guard=guard.ttf \\immediate\\openout0=guard.ttf \\end";
    let error = execute(&format, source, &mut files).unwrap_err();
    assert!(error.message.contains("overwrite a compiler input"));
    assert_eq!(
        files
            .load_binary("job.tex", "guard.ttf")
            .unwrap()
            .data
            .as_ref(),
        BUNDLED_FONT
    );
}

#[test]
fn metadata_retained_by_a_format_cannot_be_rewritten_by_a_job() {
    let mut files = MemoryFiles::new();
    files.insert("state.aux", OLD).unwrap();
    files.manage_output("state.aux").unwrap();
    let init = "\\catcode123=1 \\catcode125=2 \\message{SIZE=\\pdffilesize{state.aux}}\\dump";
    let format = format(init, &mut files);
    assert_eq!(format.source_map().metadata_sources, [0]);
    let error = execute(&format, "\\immediate\\openout0=state.aux \\end", &mut files).unwrap_err();
    assert!(error.message.contains("overwrite a compiler input"));
}

#[test]
fn native_bootstrap_does_not_accept_source_format_managed_input_policy() {
    let mut files = MemoryFiles::new();
    files.insert("state.aux", OLD).unwrap();
    files.manage_output("state.aux").unwrap();
    let source = "\\input state.aux \\immediate\\openout0=state.aux \\end";
    let mut engine = TexEngine::with_provider(source, "job.tex", &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("native input overwrite was accepted"),
            Err(error) => break error,
        }
    };
    assert!(error.message.contains("overwrite a compiler input"));
}
