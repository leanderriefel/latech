use latech_core::{BinaryInputSource, MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{
    PdfResource, SourceBackend, SourcePaintError, SourcePaintOptions, execute_source, paint_source,
};
use std::collections::BTreeMap;
use std::rc::Rc;

const TEX_PRO: &[u8] = br#"/TeXDict 300 dict def TeXDict begin
/@start { pop pop pop pop pop pop } def
/bop { pop pop } def
/eop { showpage } def
/a { pop pop } def
/v { pop pop pop pop } def
/p {} def
end
"#;

const SPECIAL_PRO: &[u8] = br#"/@beginspecial {} def
/@setspecial {} def
/@endspecial {} def
"#;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn render(source: &str) -> Result<Vec<u8>, String> {
    let mut files = MemoryFiles::new();
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).map_err(|error| error.error.message)?;
    let data = job
        .prepare_render_data(&engine)
        .map_err(|error| error.message)?;
    drop(engine);
    let mut headers = BTreeMap::new();
    headers.insert("tex.pro".to_owned(), "tex.pro".to_owned());
    headers.insert("special.pro".to_owned(), "special.pro".to_owned());
    let options = SourcePaintOptions {
        backend: SourceBackend::Dvips {
            headers,
            eps: BTreeMap::new(),
        },
        ..Default::default()
    };
    paint_source(
        &mut job,
        &data,
        &options,
        &mut files,
        |_, _, resource: PdfResource<'_>, _| {
            let filename = resource.filename();
            let bytes: &[u8] = match filename {
                "tex.pro" => TEX_PRO,
                "special.pro" => SPECIAL_PRO,
                other => return Err(format!("unexpected resource {other}")),
            };
            Ok(Some(BinaryInputSource {
                path: filename.to_owned(),
                data: Rc::from(bytes),
            }))
        },
    )
    .map(|paint| paint.pdf)
    .map_err(|error| match error {
        SourcePaintError::Font(message) | SourcePaintError::Pdf { message, .. } => message,
    })
}

fn page(body: &str) -> String {
    format!(
        "\\catcode123=1 \\catcode125=2 \\pdfoutput=0\n\\shipout\\hbox{{\\special{{papersize=200bp,100bp}}%\n{body}\n}}\n\\end\n"
    )
}

fn reject(body: &str, expected: &str) {
    let source = page(body);
    let error = render(&source).expect_err("expected PostScript form mark to fail");
    assert!(
        error.contains(expected),
        "expected {expected:?} in {error:?} for source:\n{source}"
    );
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

fn compact(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_reference_after(text: &str, marker: &str) -> u32 {
    let rest = text
        .split_once(marker)
        .unwrap_or_else(|| panic!("missing {marker:?} in {text}"))
        .1
        .trim_start();
    let digits = rest
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(rest.len());
    let id = rest[..digits].parse().expect("PDF reference number");
    assert!(rest[digits..].trim_start().starts_with("0 R"));
    id
}

fn parse_ref_list(text: &str) -> Vec<u32> {
    let tokens: Vec<_> = text
        .split_whitespace()
        .map(|token| token.trim_matches(|ch| matches!(ch, '[' | ']')))
        .collect();
    tokens
        .windows(3)
        .filter_map(|window| {
            (window[1] == "0" && window[2] == "R")
                .then(|| window[0].parse().ok())
                .flatten()
        })
        .collect()
}

fn catalog_object(objects: &BTreeMap<u32, String>) -> &str {
    objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object")
}

fn page_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let root = parse_reference_after(catalog_object(objects), "/Pages ");
    let mut pages = Vec::new();
    collect_pages(objects, root, &mut pages);
    pages
}

fn collect_pages(objects: &BTreeMap<u32, String>, id: u32, pages: &mut Vec<u32>) {
    let body = objects.get(&id).expect("page tree object");
    if body.contains("/Type /Pages") {
        let rest = body
            .split_once("/Kids [")
            .unwrap_or_else(|| panic!("missing /Kids in page tree {id}"))
            .1;
        let end = rest.find(']').expect("unterminated page kids");
        for child in parse_ref_list(&rest[..end]) {
            collect_pages(objects, child, pages);
        }
    } else {
        pages.push(id);
    }
}

fn page_annotations(objects: &BTreeMap<u32, String>, page: u32) -> Vec<u32> {
    let Some(rest) = objects[&page].split_once("/Annots [").map(|(_, rest)| rest) else {
        return Vec::new();
    };
    let end = rest.find(']').expect("unterminated annotations");
    parse_ref_list(&rest[..end])
}

fn pdf_hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for &byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
}

fn find_object(objects: &BTreeMap<u32, String>, body: &str) -> u32 {
    objects
        .iter()
        .find_map(|(&id, actual)| (compact(actual) == compact(body)).then_some(id))
        .unwrap_or_else(|| panic!("missing PDF object body {body}"))
}

const FORM_PREAMBLE: &str = r#"\special{ps: mark /_objdef {formFont} /type /dict /OBJ pdfmark}%
\special{ps: mark {formFont} << /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> /PUT pdfmark}%
\special{ps: mark /_objdef {textAppearance} /type /stream /OBJ pdfmark}%
\special{ps: mark {textAppearance} (0 0 0.8 rg 0 0 80 20 re f) /PUT pdfmark}%
\special{ps: mark {textAppearance} << /Type /XObject /Subtype /Form /BBox [0 0 80 20] /Matrix [1 0 0 1 10 60] /FormType 1 /Resources << /Font << /Helv {formFont} >> /ExtGState << /Fade << /Type /ExtGState /ca 0.5 >> >> >> >> /PUT pdfmark}%"#;

const CHECK_PREAMBLE: &str = r#"\special{ps: mark /_objdef {checkAppearance} /type /stream /OBJ pdfmark}%
\special{ps: mark {checkAppearance} (0 0.5 0 rg 0 0 20 20 re f ) /PUT pdfmark}%
\special{ps: mark {checkAppearance} (0 0 1 rg 2 2 16 16 re f) /PUT pdfmark}%
\special{ps: mark {checkAppearance} << /Type /XObject /Subtype /Form /BBox [0 0 20 20] >> /PUT pdfmark}%"#;

fn text_widget() -> &'static str {
    r#"\special{ps: mark /Rect [10 60 90 80] /Subtype /Widget /_objdef {nameWidget} /P {ThisPage} /FT /Tx /T (Name) /TU (Your name) /V (Ada) /DV (Grace) /DA (/Helv 10 Tf 0 g) /Q 1 /MaxLen 40 /F 4 /BS << /W 1 /S /S >> /MK << /BC [1 0 0] /BG [1 1 1] >> /AP << /N {textAppearance} >> /A << /S /URI /URI (https://example.test/form) >> /AA << /Fo << /S /JavaScript /JS (app.focus()) >> >> /ANN pdfmark}%"#
}

fn check_widget() -> &'static str {
    r#"\special{ps: mark /Rect [110 60 130 80] /Subtype /Widget /_objdef {agreeWidget} /P {Page1} /FT /Btn /Ff 65536 /T (Agree) /V /Yes /AS /Yes /F 4 /H /P /AP << /N << /Yes {checkAppearance} /Off {checkAppearance} >> >> /ANN pdfmark}%"#
}

#[test]
fn postscript_forms_widgets_appearances_and_named_acroform_emit_objects() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{FORM_PREAMBLE}
{CHECK_PREAMBLE}
{}
{}
\special{{ps: mark /_objdef {{form}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{form}} << /Fields [ {{nameWidget}} {{agreeWidget}} ] /CO [ {{nameWidget}} ] /DR << /Font << /Helv {{formFont}} >> >> /DA (/Helv 10 Tf 0 g) /NeedAppearances true /SigFlags 3 /Q 1 >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /AcroForm {{form}} >> /PUT pdfmark}}%
}}
\end
"#,
        text_widget(),
        check_widget()
    );
    let pdf = render(&source).expect("PostScript form widgets render");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{annotations:?}");

    let font_id = find_object(
        &objects,
        "<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    let text_ap_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains(
                "/Subtype /Form /BBox [ 0.0000000000 0.0000000000 80.0000000000 20.0000000000 ]",
            ))
            .then_some(id)
        })
        .expect("text appearance stream");
    let check_ap_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains(
                "/Subtype /Form /BBox [ 0.0000000000 0.0000000000 20.0000000000 20.0000000000 ]",
            ))
            .then_some(id)
        })
        .expect("checkbox appearance stream");
    assert!(objects[&check_ap_id].contains("0 0 1 rg 2 2 16 16 re f"));
    let check_stream = compact(&objects[&check_ap_id]);
    assert!(
        check_stream.contains("/Type /XObject /Subtype /Form /BBox [ 0.0000000000 0.0000000000 20.0000000000 20.0000000000 ]"),
        "{check_stream}"
    );
    let text_stream = compact(&objects[&text_ap_id]);
    assert!(
        text_stream.contains(&format!(
            "/Resources << /Font << /Helv {font_id} 0 R >> /ExtGState << /Fade << /Type /ExtGState /ca 0.5 >> >> >>"
        )),
        "{text_stream}"
    );

    let text = compact(&objects[&annotations[0]]);
    assert!(
        text.starts_with("<< /Type /Annot /Subtype /Widget /Rect "),
        "{text}"
    );
    for expected in [
        "/FT /Tx".to_string(),
        format!("/T {}", pdf_hex(b"Name")),
        format!("/TU {}", pdf_hex(b"Your name")),
        format!("/V {}", pdf_hex(b"Ada")),
        format!("/DV {}", pdf_hex(b"Grace")),
        format!("/DA {}", pdf_hex(b"/Helv 10 Tf 0 g")),
        "/Q 1".to_string(),
        "/MaxLen 40".to_string(),
        "/F 4".to_string(),
        "/BS << /S /S /W 1 >>".to_string(),
        "/MK << /BC [ 1 0 0 ] /BG [ 1 1 1 ] >>".to_string(),
        format!("/P {} 0 R", pages[0]),
        format!("/AP << /N {text_ap_id} 0 R >>"),
        "/A << /S /URI /URI ".to_string(),
        "/AA << /Fo << /S /JavaScript /JS ".to_string(),
    ] {
        assert!(text.contains(&expected), "missing {expected:?} in {text}");
    }

    let check = compact(&objects[&annotations[1]]);
    for expected in [
        "/FT /Btn".to_string(),
        "/Ff 65536".to_string(),
        format!("/T {}", pdf_hex(b"Agree")),
        "/V /Yes".to_string(),
        "/AS /Yes".to_string(),
        "/H /P".to_string(),
        format!("/P {} 0 R", pages[0]),
        format!("/AP << /N << /Off {check_ap_id} 0 R /Yes {check_ap_id} 0 R >> >>"),
    ] {
        assert!(check.contains(&expected), "missing {expected:?} in {check}");
    }

    let form_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body).starts_with("<< /Fields [") && compact(body).contains(" /SigFlags 3"))
                .then_some(id)
        })
        .expect("AcroForm object");
    let form_body = compact(&objects[&form_id]);
    assert!(
        form_body.contains(&format!(
            "/Fields [ {} 0 R {} 0 R ] /CO [ {} 0 R ] /DR << /Font << /Helv {font_id} 0 R >> >> /DA {} /NeedAppearances true /SigFlags 3 /Q 1",
            annotations[0],
            annotations[1],
            annotations[0],
            pdf_hex(b"/Helv 10 Tf 0 g")
        )),
        "{form_body}"
    );
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!("/AcroForm {form_id} 0 R")),
        "{catalog}"
    );
}

#[test]
fn postscript_direct_acroform_accepts_named_field_arrays() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{FORM_PREAMBLE}
{}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{fields}} 0 [ {{nameWidget}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark {{Catalog}} << /AcroForm << /Fields {{fields}} /DA (/Helv 10 Tf 0 g) /NeedAppearances false >> >> /PUT pdfmark}}%
}}
\end
"#,
        text_widget()
    );
    let pdf = render(&source).expect("PostScript direct AcroForm renders");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1);
    let fields_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("[ {} 0 R ]", annotations[0])).then_some(id)
        })
        .expect("named Fields array");
    let catalog = compact(catalog_object(&objects));
    let expected = format!(
        "/AcroForm << /Fields {fields_id} 0 R /DA {} /NeedAppearances false >>",
        pdf_hex(b"/Helv 10 Tf 0 g")
    );
    assert!(catalog.contains(&expected), "{catalog}");
    assert!(
        objects.values().all(|body| !body.contains("/SigFlags")),
        "unexpected /SigFlags object"
    );
}

const AP_DEFS: &str = r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g 0 0 10 10 re f) /PUT pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] >> /PUT pdfmark}%"#;

const WIDGET_ONE: &str = r#"\special{ps: mark /Rect [10 10 50 30] /Subtype /Widget /_objdef {w1} /P {ThisPage} /FT /Tx /T (A) /AP << /N {ap} >> /ANN pdfmark}%"#;

fn acro_form_source(body: &str) -> String {
    format!(r#"\special{{ps: mark {{Catalog}} << /AcroForm {body} >> /PUT pdfmark}}%"#)
}

#[test]
fn postscript_forms_reject_malformed_widgets_appearances_and_streams() {
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP 1 /ANN pdfmark}%",
        "pdfmark /ANN /Widget /AP requires a dictionary",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << >> /ANN pdfmark}%",
        "pdfmark /ANN /Widget /AP requires /N, /R or /D",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /Bogus /X >> /ANN pdfmark}%",
        "unsupported pdfmark /ANN /Widget /AP entry /Bogus",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N 1 >> /ANN pdfmark}%",
        "pdfmark /ANN /Widget /AP /N requires a {name} stream reference or state dictionary",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N << /Yes 1 >> >> /ANN pdfmark}%",
        "pdfmark /ANN /Widget /AP /N state /Yes requires a {name} stream reference",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N {missing} >> /ANN pdfmark}%",
        "pdfmark widget appearance reference missing: undefined pdfmark structure object missing",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /dict /OBJ pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N {ap} >> /ANN pdfmark}%"#,
        "pdfmark widget appearance reference ap must be a Form XObject stream",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g) /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N {ap} >> /ANN pdfmark}%"#,
        "pdfmark form XObject ap requires /Type /XObject /Subtype /Form /BBox attributes",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g) /PUT pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form >> /PUT pdfmark}%"#,
        "pdfmark form XObject requires /BBox",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Image /BBox [0 0 10 10] >> /PUT pdfmark}%"#,
        "pdfmark form XObject /Subtype requires /Form",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 0 10] >> /PUT pdfmark}%"#,
        "pdfmark form XObject /BBox requires four numbers with positive extents",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Matrix [1 0 0] >> /PUT pdfmark}%"#,
        "pdfmark form XObject /Matrix: pdfmark array must contain exactly 6 numbers",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] /FormType 2 >> /PUT pdfmark}%"#,
        "pdfmark form XObject /FormType requires 1",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Bogus 1 >> /PUT pdfmark}%"#,
        "unsupported pdfmark form XObject key /Bogus",
    );
    reject(
        r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /Bogus << >> >> >> /PUT pdfmark}%"#,
        "unsupported or invalid pdfmark form XObject /Resources entry /Bogus",
    );
    reject(
        r#"\special{ps: mark /_objdef {other} /type /dict /OBJ pdfmark}%
\special{ps: mark {other} << /Type /OCG /Name (Other) >> /PUT pdfmark}%
\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g) /PUT pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /Font << /F {other} >> >> >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AP << /N {ap} >> /ANN pdfmark}%"#,
        "pdfmark form XObject ap /Resources /Font reference other must be a /Type /Font dictionary",
    );
    reject(
        r"\special{ps: mark /_objdef {font} /type /dict /OBJ pdfmark}%
\special{ps: mark {font} << /Type /Font /Subtype /TrueType /BaseFont /Helvetica >> /PUT pdfmark}%",
        "pdfmark font /Subtype requires /Type1",
    );
    reject(
        r"\special{ps: mark /_objdef {font} /type /dict /OBJ pdfmark}%
\special{ps: mark {font} << /Type /Font /Subtype /Type1 >> /PUT pdfmark}%",
        "pdfmark font requires /BaseFont",
    );
    reject(
        r"\special{ps: mark /_objdef {font} /type /dict /OBJ pdfmark}%
\special{ps: mark {font} << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Bogus 1 >> /PUT pdfmark}%",
        "unsupported pdfmark font key /Bogus",
    );
    for (entry, expected) in [
        (
            "/FT /Bad",
            "pdfmark /ANN /Widget /FT requires /Btn, /Tx, /Ch or /Sig",
        ),
        (
            "/Ff -1",
            "pdfmark /ANN /Widget /Ff requires a nonnegative 32-bit integer",
        ),
        ("/Q 3", "pdfmark /ANN /Widget /Q requires 0, 1 or 2"),
        (
            "/MaxLen -1",
            "pdfmark /ANN /Widget /MaxLen requires a nonnegative 32-bit integer",
        ),
        (
            "/T ()",
            "pdfmark /ANN /Widget /T requires a nonempty string",
        ),
        ("/DA 1", "pdfmark /ANN /Widget /DA requires a string"),
        (
            "/V 1",
            "pdfmark /ANN /Widget /V requires a PDF text string or literal name",
        ),
        (
            "/AS ()",
            "pdfmark /ANN /Widget /AS requires a literal appearance state name",
        ),
        (
            "/H /Bad",
            "pdfmark /ANN /Widget /H requires /N, /I, /O or /P",
        ),
        ("/BS 1", "pdfmark /ANN /Widget /BS requires a dictionary"),
        ("/MK 1", "pdfmark /ANN /Widget /MK requires a dictionary"),
        (
            "/P (x)",
            "pdfmark /ANN /Widget /P requires {ThisPage} or {PageN}",
        ),
        (
            "/P {Page2}",
            "pdfmark /ANN /Widget /P reference Page2 does not match active page 1",
        ),
        (
            "/P {Page0}",
            "pdfmark /ANN /Widget /P requires {ThisPage} or {PageN}",
        ),
        (
            "/F -1",
            "pdfmark /ANN /Widget /F requires a nonnegative 32-bit integer",
        ),
    ] {
        reject(
            &format!(
                r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Widget {entry} /ANN pdfmark}}%"
            ),
            expected,
        );
    }
    reject(
        &format!(
            r#"{AP_DEFS}
\special{{ps: mark /Rect [1 1 10 10] /Subtype /Widget /AS /Off /AP << /N << /Yes {{ap}} >> >> /ANN pdfmark}}%"#
        ),
        "pdfmark /ANN /Widget /AS state /Off is missing from /AP /N",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /_objdef {note} /ANN pdfmark}%",
        "/ANN pdfmark requires /_objdef and /StructParent together",
    );
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /_objdef {orphan} /ANN pdfmark}%",
        "pdfmark widget annotation orphan is unreachable from catalog /AcroForm",
    );
    reject(
        r#"\special{ps: mark /_objdef {font} /type /dict /OBJ pdfmark}%
\special{ps: mark {font} << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> /PUT pdfmark}%"#,
        "pdfmark font object font is unreachable from form resources",
    );
    reject(
        AP_DEFS,
        "pdfmark form XObject stream ap is unreachable from widget /AP appearances",
    );
}

#[test]
fn postscript_forms_reject_malformed_acroform_objects_and_resources() {
    let base = format!("{AP_DEFS}\n{WIDGET_ONE}");
    let with_form = |form: &str| {
        format!("{base}\n\\special{{ps: mark {{Catalog}} << /AcroForm {form} >> /PUT pdfmark}}%")
    };
    let reject_form = |form: &str, expected: &str| {
        reject(&with_form(form), expected);
    };

    reject(
        acro_form_source("1").as_str(),
        "pdfmark /AcroForm requires a dictionary or {name} reference",
    );
    reject_form("<< >>", "pdfmark /AcroForm requires /Fields");
    reject_form(
        "<< /Fields 1 >>",
        "pdfmark /AcroForm /Fields requires an array or {name} array reference",
    );
    reject_form(
        "<< /Fields [] >>",
        "pdfmark /AcroForm /Fields requires 1..=4096 field references",
    );
    reject_form(
        "<< /Fields [ {w1} {w1} ] >>",
        "pdfmark /AcroForm /Fields repeats field reference w1",
    );
    reject_form(
        "<< /Fields [ {missing} ] >>",
        "pdfmark /AcroForm /Fields reference missing: undefined pdfmark structure object missing",
    );
    reject_form(
        "<< /Fields [ {ap} ] >>",
        "pdfmark /AcroForm /Fields reference ap must be a named /Subtype /Widget annotation",
    );
    reject_form(
        "<< /Fields [ {w1} ] /CO [ {w1} {w1} ] >>",
        "pdfmark /AcroForm /CO repeats field reference w1",
    );
    reject_form(
        "<< /Fields [ {w1} ] /DR 1 >>",
        "pdfmark /AcroForm /DR requires a dictionary",
    );
    reject_form(
        "<< /Fields [ {w1} ] /DR << /Bogus << >> >> >>",
        "unsupported or invalid pdfmark /AcroForm /DR entry /Bogus",
    );
    reject_form(
        "<< /Fields [ {w1} ] /DR << /Font << /Helv 1 >> >> >>",
        "pdfmark /AcroForm /DR /Font /Helv requires a {name} font reference",
    );
    reject_form(
        "<< /Fields [ {w1} ] /DA 1 >>",
        "pdfmark /AcroForm /DA requires a string",
    );
    reject_form(
        "<< /Fields [ {w1} ] /NeedAppearances 1 >>",
        "pdfmark /AcroForm /NeedAppearances requires a boolean",
    );
    reject_form(
        "<< /Fields [ {w1} ] /SigFlags 4 >>",
        "pdfmark /AcroForm /SigFlags requires an integer 0..=3",
    );
    reject_form(
        "<< /Fields [ {w1} ] /Q 3 >>",
        "pdfmark /AcroForm /Q requires 0, 1 or 2",
    );
    reject_form(
        "<< /Fields [ {w1} ] /Bogus 1 >>",
        "unsupported or invalid pdfmark /AcroForm entry /Bogus",
    );

    let with_widget_two = format!(
        r#"{base}
\special{{ps: mark /Rect [60 10 100 30] /Subtype /Widget /_objdef {{w2}} /P {{ThisPage}} /FT /Tx /T (B) /AP << /N {{ap}} >> /ANN pdfmark}}%"#
    );
    reject(
        &format!(
            r#"{with_widget_two}
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm << /Fields [ {w1} ] /CO [ {w2} ] >> >> /PUT pdfmark}%"
        ),
        "pdfmark /AcroForm /CO field reference w2 is not in the /Fields tree",
    );

    reject(
        &with_form("<< /Fields {missing} >>"),
        "pdfmark /AcroForm /Fields reference missing: undefined pdfmark structure object missing",
    );
    reject(
        &format!(
            r#"{base}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{fields}} 1 [ {{w1}} ] /PUTINTERVAL pdfmark}}%
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm << /Fields {fields} >> >> /PUT pdfmark}%"
        ),
        "pdfmark /AcroForm /Fields array fields has an empty slot",
    );
    reject(
        &format!(
            r#"{base}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm << /Fields {fields} >> >> /PUT pdfmark}%"
        ),
        "pdfmark /AcroForm /Fields array fields requires 1..=4096 field references",
    );

    let with_other = format!(
        r#"{base}
\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{other}} << /Type /OCG /Name (Other) >> /PUT pdfmark}}%"#
    );
    reject(
        &format!(
            r#"{with_other}
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm << /Fields [ {w1} ] /DR << /Font << /Helv {other} >> >> >> >> /PUT pdfmark}%"
        ),
        "pdfmark /AcroForm /DR /Font reference other must be a /Type /Font dictionary",
    );
    reject(
        &format!(
            r#"{with_other}
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm {other} >> /PUT pdfmark}%"
        ),
        "pdfmark /AcroForm reference other must be an AcroForm dictionary",
    );
    reject(
        &with_form("{ap}"),
        "pdfmark /AcroForm reference ap: pdfmark structure reference ap must be a /dict object",
    );
    reject(
        &with_form("{missing}"),
        "pdfmark /AcroForm reference missing: undefined pdfmark structure object missing",
    );
    reject(
        r#"\special{ps: mark /_objdef {form} /type /dict /OBJ pdfmark}%
\special{ps: mark {form} << /Fields {fields} >> /PUT pdfmark}%"#,
        "pdfmark AcroForm object form is unreachable from catalog /AcroForm",
    );

    let structured_widget = format!(
        r#"{AP_DEFS}
\special{{ps: mark /Rect [10 10 50 30] /Subtype /Widget /_objdef {{w1}} /StructParent 0 /P {{ThisPage}} /FT /Tx /T (A) /AP << /N {{ap}} >> /ANN pdfmark}}%"#
    );
    reject(
        &format!(
            r#"{structured_widget}
{}"#,
            r"\special{ps: mark {Catalog} << /AcroForm << /Fields [ {w1} ] >> >> /PUT pdfmark}%"
        ),
        "linked pdfmark annotation w1 requires a catalog /StructTreeRoot",
    );
}
