use latech_core::{MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{SourceExecution, execute_source};

const VERSION17: &[u8] = include_bytes!("fixtures/version17.pdf");
const GROUPED: &[u8] = include_bytes!("fixtures/grouped.pdf");
const ERRORLEVEL_JOB: &str = include_str!("fixtures/inclusion_errorlevel.tex");
const ALIAS_JOB: &str = include_str!("fixtures/inclusion_errorlevel_alias.tex");
const ERRORLEVEL_FAIL_JOB: &str = include_str!("fixtures/inclusion_errorlevel_fail.tex");
const GROUP_WARNING_JOB: &str = include_str!("fixtures/page_group_warning.tex");
const GROUP_SUPPRESSED_JOB: &str = include_str!("fixtures/page_group_suppressed.tex");

const VERSION_WARNING: &str =
    "PDF inclusion: found PDF version <1.7>, but at most version <1.4> allowed";
const ALIAS_WARNING: &str = r"PDF inclusion: Primitive \pdfoptionpdfinclusionerrorlevel is obsolete; use \pdfinclusionerrorlevel instead.";
const GROUP_WARNING: &str =
    "PDF inclusion: multiple pdfs with page group included in a single page";

fn engine_with_files<'a>(source: &'a str, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = TexEngine::initialization_with_provider(source, "job.tex", files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn execute_with_files(source: &str, files: &mut MemoryFiles) -> SourceExecution {
    let mut engine = engine_with_files(source, files);
    execute_source(&mut engine)
        .unwrap_or_else(|error| panic!("source execution failed: {}", error.error.message))
}

fn inclusion_files() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    files
        .insert_binary("version17.pdf", VERSION17.to_vec())
        .unwrap();
    files
        .insert_binary("grouped.pdf", GROUPED.to_vec())
        .unwrap();
    files
}

fn warnings(execution: &SourceExecution) -> Vec<&str> {
    execution
        .map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .collect()
}

fn render(execution: &mut SourceExecution) -> Vec<u8> {
    execution
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering")
}

#[test]
fn inclusion_errorlevel_warns_for_newer_pdf_but_negative_value_is_silent() {
    let mut files = inclusion_files();
    let mut job = execute_with_files(ERRORLEVEL_JOB, &mut files);
    assert_eq!(
        job.map.generated_files[0].text,
        "INIT=0,0\nW1=0,0\nW2=0,0\nNEG=-1,0\nING=5,0\nOUT=-1,0\n"
    );
    assert_eq!(warnings(&job), [VERSION_WARNING, VERSION_WARNING]);
    let pdf = render(&mut job);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.4\n"), "{text}");
    assert_eq!(text.matches("/Type /Page /").count(), 3);
    assert!(text.contains("/BBox [0 0 120 80]"), "{text}");
}

#[test]
fn obsolete_inclusion_errorlevel_alias_transfers_and_warns_each_nonzero_value() {
    let mut files = inclusion_files();
    let mut job = execute_with_files(ALIAS_JOB, &mut files);
    assert_eq!(
        job.map.generated_files[0].text,
        "INIT=0,0\nA=1,0\nB=1,0\nC=-2,0\nD=-2,0\nE=-2,0\n"
    );
    assert_eq!(warnings(&job), [ALIAS_WARNING, ALIAS_WARNING]);
    let pdf = render(&mut job);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.4\n"), "{text}");
    assert_eq!(text.matches("/Type /Page /").count(), 3);
}

#[test]
fn positive_inclusion_errorlevel_fails_on_newer_pdf() {
    let mut files = inclusion_files();
    {
        let mut engine = engine_with_files(ERRORLEVEL_FAIL_JOB, &mut files);
        let Err(error) = execute_source(&mut engine) else {
            panic!("errorlevel=1 must fail");
        };
        assert_eq!(error.error.message, VERSION_WARNING);
    }

    let alias_source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfmajorversion=1 \pdfminorversion=4
\pdfoptionpdfinclusionerrorlevel=1
\pdfximage {version17.pdf}
\end";
    let mut engine = engine_with_files(alias_source, &mut files);
    let Err(error) = execute_source(&mut engine) else {
        panic!("transferred errorlevel must fail");
    };
    assert_eq!(error.error.message, VERSION_WARNING);
    let alias_warnings: Vec<_> = error
        .source_map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .collect();
    assert_eq!(alias_warnings, [ALIAS_WARNING]);
}

#[test]
fn multiple_pdf_page_groups_warn_once_per_job_and_honor_suppression() {
    let mut files = inclusion_files();
    let mut job = execute_with_files(GROUP_WARNING_JOB, &mut files);
    assert_eq!(
        job.map.generated_files[0].text,
        "INIT=0\nSET=1\nIN=-2\nOUT=1\n"
    );
    assert_eq!(warnings(&job), [GROUP_WARNING]);
    let pdf = render(&mut job);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.4\n"), "{text}");
    assert_eq!(text.matches("/Type /Page /").count(), 1);
    assert!(text.contains("/Group "), "{text}");

    let mut job = execute_with_files(GROUP_SUPPRESSED_JOB, &mut files);
    assert_eq!(job.map.generated_files[0].text, "SUP=1\n");
    assert!(warnings(&job).is_empty(), "{:?}", warnings(&job));
    assert!(render(&mut job).starts_with(b"%PDF-1.4\n"));
}

#[test]
fn page_group_warning_is_emitted_once_even_across_pages() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfmajorversion=1 \pdfminorversion=4
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfximage width 60bp height 40bp {grouped.pdf}
\pdfximage width 60bp height 40bp {grouped.pdf}
\shipout\hbox{\pdfrefximage 1\pdfrefximage 2}
\shipout\hbox{\pdfrefximage 1\pdfrefximage 2}
\end";
    let mut files = inclusion_files();
    let job = execute_with_files(source, &mut files);
    assert_eq!(warnings(&job), [GROUP_WARNING]);

    let without_compat = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfmajorversion=1 \pdfminorversion=4
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfximage width 60bp height 40bp {grouped.pdf}
\pdfximage width 60bp height 40bp {grouped.pdf}
\shipout\hbox{\pdfrefximage 1\pdfrefximage 2}
\end";
    let mut engine = TexEngine::initialization_with_provider(without_compat, "job.tex", &mut files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_source_typesetting().unwrap();
    let job = execute_source(&mut engine).expect("non-compatible source execution");
    assert!(
        warnings(&job).is_empty(),
        "page-group warning requires pdfTeX compatibility: {:?}",
        warnings(&job)
    );
}
