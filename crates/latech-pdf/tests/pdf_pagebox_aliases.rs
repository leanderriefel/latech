use latech_core::{MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{SourceExecution, execute_source};
use std::collections::BTreeMap;

const PAGEBOXES: &[u8] = include_bytes!("fixtures/pageboxes.pdf");
const PIXEL: &[u8] = include_bytes!("fixtures/pixel.png");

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

fn render_with_files(source: &str, files: &mut MemoryFiles) -> Vec<u8> {
    let mut job = execute_with_files(source, files);
    job.pages
        .render(&[], Default::default())
        .expect("source PDF rendering")
}

fn pagebox_files() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    files
        .insert_binary("pageboxes.pdf", PAGEBOXES.to_vec())
        .unwrap();
    files
}

fn parse_pdf_objects(pdf: &[u8]) -> BTreeMap<u32, String> {
    let text = String::from_utf8_lossy(pdf);
    let mut objects = BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(id) = line
            .strip_suffix(" 0 obj")
            .and_then(|id| id.parse::<u32>().ok())
        else {
            continue;
        };
        let mut body = String::new();
        for line in lines.by_ref() {
            if line == "endobj" {
                break;
            }
            body.push_str(line);
            body.push('\n');
        }
        objects.insert(id, body);
    }
    objects
}

fn form_boxes(pdf: &[u8]) -> Vec<String> {
    let objects = parse_pdf_objects(pdf);
    let mut boxes = objects
        .values()
        .filter(|body| body.contains("/Subtype /Form"))
        .map(|body| {
            let (_, rest) = body.split_once("/BBox [").expect("form BBox");
            let end = rest.find(']').expect("unterminated form BBox");
            rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect::<Vec<_>>();
    boxes.sort();
    boxes
}

fn warnings(execution: &SourceExecution) -> Vec<&str> {
    execution
        .map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .collect()
}

const FORCE_WARNING: &str =
    r"PDF inclusion: Primitive \pdfforcepagebox is obsolete; use \pdfpagebox instead.";
const OPTIONALWAYS_WARNING: &str =
    r"PDF inclusion: Primitive \pdfoptionalwaysusepdfpagebox is obsolete; use \pdfpagebox instead.";

#[test]
fn force_pagebox_alias_overrides_defaults_and_keywords_once() {
    let source = include_str!("fixtures/pagebox_aliases.tex");
    let mut files = pagebox_files();
    let mut job = execute_with_files(source, &mut files);
    assert_eq!(
        job.map.generated_files[0].text,
        "INIT=0,0\nF1=4,0\nOUT=0,0\nNEG=-2\nOVR=5,6\n"
    );
    assert_eq!(warnings(&job), [FORCE_WARNING]);
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    let mut boxes = form_boxes(&pdf);
    boxes.dedup();
    assert_eq!(
        boxes,
        [
            "0 0 300 200",
            "10 5 290 195",
            "30 20 270 180",
            "40 30 260 170"
        ]
    );
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page /").count(), 6);
}

#[test]
fn optionalways_use_alias_transfers_values_and_warns_per_image() {
    let source = include_str!("fixtures/pagebox_alias_transfer.tex");
    let mut files = pagebox_files();
    let mut job = execute_with_files(source, &mut files);
    assert_eq!(
        job.map.generated_files[0].text,
        "INIT=0,0\nT1=0,5\nT2=0,5\nING=0,2\nOUT=0,2\nNEG=0,-1\nZERO=0,-1\n"
    );
    assert_eq!(
        warnings(&job),
        [
            OPTIONALWAYS_WARNING,
            OPTIONALWAYS_WARNING,
            OPTIONALWAYS_WARNING,
        ]
    );
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    let mut boxes = form_boxes(&pdf);
    boxes.dedup();
    assert_eq!(boxes, ["0 0 300 200", "20 10 280 190", "40 30 260 170"]);
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page /").count(), 5);
}

#[test]
fn pagebox_aliases_warn_for_raster_images_without_changing_output() {
    let alias_source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\immediate\openout0=alias.aux
\pdfoptionalwaysusepdfpagebox=4
\pdfximage width 10bp height 10bp {pixel.png}
\immediate\write0{P=\the\pdfoptionalwaysusepdfpagebox,\the\pdfforcepagebox}
\shipout\hbox{\pdfrefximage\pdflastximage}
\immediate\closeout0
\end";
    let plain_source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfximage width 10bp height 10bp {pixel.png}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end";
    let mut files = pagebox_files();
    files.insert_binary("pixel.png", PIXEL.to_vec()).unwrap();
    let mut job = execute_with_files(alias_source, &mut files);
    assert_eq!(job.map.generated_files[0].text, "P=0,4\n");
    assert_eq!(warnings(&job), [OPTIONALWAYS_WARNING]);
    let alias_pdf = job
        .pages
        .render(&[], Default::default())
        .expect("alias raster rendering");
    let plain_pdf = render_with_files(plain_source, &mut files);
    assert_eq!(alias_pdf, plain_pdf);
}

#[test]
fn unknown_force_pagebox_overrides_unknown_default_but_fails_alone() {
    let override_source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagebox=9 \pdfforcepagebox=4
\pdfximage {pageboxes.pdf}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end";
    let mut files = pagebox_files();
    let mut job = {
        let mut engine = engine_with_files(override_source, &mut files);
        execute_source(&mut engine).expect("positive force overrides unknown default")
    };
    assert_eq!(warnings(&job), [FORCE_WARNING]);
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    assert_eq!(form_boxes(&pdf), ["30 20 270 180"]);

    for (assignments, expected) in [
        ("\\pdfforcepagebox=9", "unknown value of pagebox spec (9)"),
        (
            "\\pdfoptionalwaysusepdfpagebox=7",
            "unknown value of pagebox spec (7)",
        ),
        (
            "\\pdfforcepagebox=-1 \\pdfpagebox=6",
            "unknown value of pagebox spec (6)",
        ),
    ] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
{assignments}
\pdfximage {{pageboxes.pdf}}
\shipout\hbox{{\pdfrefximage\pdflastximage}}
\end"
        );
        let mut engine = engine_with_files(&source, &mut files);
        let error = match execute_source(&mut engine) {
            Ok(_) => panic!("invalid pagebox must fail: {assignments}"),
            Err(error) => error.error.message,
        };
        drop(engine);
        assert!(error.contains(expected), "{assignments}: {error}");
    }
}
