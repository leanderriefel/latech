use latech_core::{MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{SourceExecution, execute_source};
use std::collections::BTreeMap;

const PAGEBOXES: &[u8] = include_bytes!("fixtures/pageboxes.pdf");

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

fn error_with_files(source: &str, files: &mut MemoryFiles) -> String {
    let mut engine = engine_with_files(source, files);
    match execute_source(&mut engine) {
        Ok(_) => panic!("expected source error"),
        Err(error) => error.error.message,
    }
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

#[test]
fn pagebox_selects_default_inclusion_box_and_explicit_keywords_override() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=20bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\immediate\openout0=pagebox.aux
\pdfximage {pageboxes.pdf}\immediate\write0{D=\the\pdfpagebox}%
\shipout\hbox{\pdfrefximage\pdflastximage}
\pdfpagebox=1 \pdfximage {pageboxes.pdf}\immediate\write0{M=\the\pdfpagebox}%
\shipout\hbox{\pdfrefximage\pdflastximage}
\pdfpagebox=2 \pdfximage {pageboxes.pdf}%
\shipout\hbox{\pdfrefximage\pdflastximage}
\pdfpagebox=3 \pdfximage {pageboxes.pdf}%
\shipout\hbox{\pdfrefximage\pdflastximage}
\pdfpagebox=4 \pdfximage {pageboxes.pdf}%
\shipout\hbox{\pdfrefximage\pdflastximage}
\pdfpagebox=5 \pdfximage {pageboxes.pdf}%
\shipout\hbox{\pdfrefximage\pdflastximage}
{\pdfpagebox=1 \pdfximage trimbox {pageboxes.pdf}%
\shipout\hbox{\pdfrefximage\pdflastximage}}
\pdfpagebox=3 \pdfximage {pageboxes.pdf}%
\pdfpagebox=1 \shipout\hbox{\pdfrefximage\pdflastximage}
\immediate\closeout0
\end";
    let mut files = pagebox_files();
    let mut job = execute_with_files(source, &mut files);
    assert_eq!(job.map.generated_files.len(), 1);
    assert_eq!(job.map.generated_files[0].text, "D=0\nM=1\n");
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    assert_eq!(
        form_boxes(&pdf),
        [
            "0 0 300 200",
            "10 5 290 195",
            "20 10 280 190",
            "30 20 270 180",
            "40 30 260 170",
        ]
    );
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page /").count(), 8);
}

#[test]
fn pagebox_rejects_unknown_values_only_for_pdf_inclusions() {
    for value in [6, -1, 99] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagebox={value}
\pdfximage {{pageboxes.pdf}}
\shipout\hbox{{\pdfrefximage\pdflastximage}}
\end"
        );
        let mut files = pagebox_files();
        let error = error_with_files(&source, &mut files);
        assert!(
            error.contains(&format!("unknown value of pagebox spec ({value})")),
            "{error}"
        );
    }
    let explicit_override = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagebox=7 \pdfximage trimbox {pageboxes.pdf}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end";
    let mut files = pagebox_files();
    let pdf = render_with_files(explicit_override, &mut files);
    assert_eq!(form_boxes(&pdf), ["30 20 270 180"]);
}

#[test]
fn pagebox_default_leaves_raster_images_unchanged() {
    const PIXEL: &[u8] = include_bytes!("fixtures/pixel.png");
    let mut files = MemoryFiles::new();
    files
        .insert_binary("pageboxes.pdf", PAGEBOXES.to_vec())
        .unwrap();
    files.insert_binary("pixel.png", PIXEL.to_vec()).unwrap();
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagebox=6
\pdfximage width 10bp height 10bp {pixel.png}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end";
    {
        let mut engine = engine_with_files(source, &mut files);
        execute_source(&mut engine).expect("raster inclusion ignores default pagebox");
    }
    let explicit = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfximage width 10bp height 10bp mediabox {pixel.png}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end";
    let mut engine = engine_with_files(explicit, &mut files);
    let error = match execute_source(&mut engine) {
        Ok(_) => panic!("explicit pagebox on raster must fail"),
        Err(error) => error.error.message,
    };
    assert!(
        error.contains(r"\pdfximage mediabox is unsupported for raster images"),
        "{error}"
    );
}

#[test]
fn px_dimen_controls_pdf_page_and_image_geometry() {
    let source = include_str!("fixtures/page_geometry_px.tex");
    let mut files = pagebox_files();
    let mut job = execute_with_files(source, &mut files);
    assert_eq!(job.map.generated_files[0].text, "PX=0.7528pt\nD=59203200\n");
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 899.994 449.997]"), "{text}");
    assert!(text.contains("/BBox [20 10 280 190]"), "{text}");
    assert!(
        text.contains("0.865379 0 0 0.833328 -12.308 286.665 cm"),
        "{text}"
    );
}

#[test]
fn compressed_output_retains_png_streams_and_raw_output_stores_samples() {
    const PIXEL: &[u8] = include_bytes!("fixtures/pixel.png");
    let render = |level| {
        let mut files = MemoryFiles::new();
        files.insert_binary("pixel.png", PIXEL.to_vec()).unwrap();
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel={level}
\pdfximage width 10bp height 10bp {{pixel.png}}
\shipout\hbox{{\pdfrefximage\pdflastximage}}
\end"
        );
        render_with_files(&source, &mut files)
    };
    let contains = |pdf: &[u8], part: &[u8]| pdf.windows(part.len()).any(|w| w == part);
    let start = PIXEL.windows(4).position(|w| w == b"IDAT").unwrap();
    let length = u32::from_be_bytes(PIXEL[start - 4..start].try_into().unwrap()) as usize;
    let stream = &PIXEL[start + 4..start + 4 + length];

    let compressed = render(9);
    assert!(contains(&compressed, stream));
    assert!(contains(&compressed, b"/DecodeParms << /Predictor 15 "));
    let raw = render(0);
    assert!(!contains(&raw, stream));
    assert!(!contains(&raw, b"/DecodeParms"));
}
