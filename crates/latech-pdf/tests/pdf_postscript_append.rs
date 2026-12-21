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
    let error = render(&source).expect_err("expected PostScript APPEND pdfmark to fail");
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

const APPEND_PREAMBLE: &str = r#"\special{ps: mark /_objdef {formFont} /type /dict /OBJ pdfmark}%
\special{ps: mark {formFont} << /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> /PUT pdfmark}%
\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g) /PUT pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << /Font << /Helv {formFont} >> >> >> /PUT pdfmark}%
\special{ps: mark /Rect [10 10 50 30] /Subtype /Widget /_objdef {w1} /P {ThisPage} /FT /Tx /T (First) /AP << /N {ap} >> /ANN pdfmark}%
\special{ps: mark /Rect [60 10 100 30] /Subtype /Widget /_objdef {w2} /P {ThisPage} /FT /Tx /T (Second) /AP << /N {ap} >> /ANN pdfmark}%
\special{ps: mark /_objdef {ocg1} /type /dict /OBJ pdfmark}%
\special{ps: mark {ocg1} << /Type /OCG /Name (First Layer) >> /PUT pdfmark}%
\special{ps: mark /_objdef {ocg2} /type /dict /OBJ pdfmark}%
\special{ps: mark {ocg2} << /Type /OCG /Name (Second Layer) >> /PUT pdfmark}%"#;

#[test]
fn postscript_append_builds_named_arrays_for_forms_and_optional_content() {
    let source = page(&format!(
        r#"{APPEND_PREAMBLE}
\special{{ps: mark /_objdef {{afields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{afields}} {{w1}} /APPEND pdfmark}}%
\special{{ps: mark {{afields}} {{w2}} /APPEND pdfmark}}%
\special{{ps: mark /_objdef {{corder}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{corder}} {{w1}} /APPEND pdfmark}}%
\special{{ps: mark /_objdef {{ocgs}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{ocgs}} 0 [ {{ocg1}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark {{ocgs}} {{ocg2}} /APPEND pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{ocgs}} /D << /Name (Default) /BaseState /ON >> >> /AcroForm << /Fields {{afields}} /CO {{corder}} /DR << /Font << /Helv {{formFont}} >> >> /DA (/Helv 10 Tf 0 g) /NeedAppearances false >> >> /PUT pdfmark}}%"#
    ));
    let pdf = render(&source).expect("PostScript APPEND renders");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{annotations:?}");
    let w1 = annotations[0];
    let w2 = annotations[1];

    let font_id = find_object(
        &objects,
        "<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    let ap_id = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            (compact.contains("/Type /XObject /Subtype /Form /BBox [ 0.0000000000 0.0000000000 20.0000000000 20.0000000000 ]")
                && compact.contains("/Resources << /Font << /Helv"))
                .then_some(id)
        })
        .expect("appearance stream");
    let ocg1 = find_object(&objects, "<< /Type /OCG /Name <4669727374204C61796572> >>");
    let ocg2 = find_object(
        &objects,
        "<< /Type /OCG /Name <5365636F6E64204C61796572> >>",
    );

    let fields_id = find_object(&objects, &format!("[ {w1} 0 R {w2} 0 R ]"));
    let corder_id = find_object(&objects, &format!("[ {w1} 0 R ]"));
    let ocgs_id = find_object(&objects, &format!("[ {ocg1} 0 R {ocg2} 0 R ]"));

    for (id, expected) in [
        (w1, format!("/AP << /N {ap_id} 0 R >>")),
        (w2, format!("/AP << /N {ap_id} 0 R >>")),
    ] {
        let body = compact(&objects[&id]);
        assert!(
            body.starts_with("<< /Type /Annot /Subtype /Widget /Rect "),
            "{body}"
        );
        assert!(body.contains(&expected), "missing {expected:?} in {body}");
        assert!(body.contains(&format!("/P {} 0 R", pages[0])), "{body}");
    }
    assert!(compact(&objects[&w1]).contains(&format!("/T {}", pdf_hex(b"First"))));
    assert!(compact(&objects[&w2]).contains(&format!("/T {}", pdf_hex(b"Second"))));
    assert!(
        compact(&objects[&ap_id])
            .contains(&format!("/Resources << /Font << /Helv {font_id} 0 R >> >>"))
    );

    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!(
            "/OCProperties << /OCGs {ocgs_id} 0 R /D << /Name {} /BaseState /ON >> >>",
            pdf_hex(b"Default")
        )),
        "{catalog}"
    );
    assert!(catalog.contains(&format!("/AcroForm << /Fields {fields_id} 0 R /CO {corder_id} 0 R /DR << /Font << /Helv {font_id} 0 R >> >> /DA {} /NeedAppearances false >>", pdf_hex(b"/Helv 10 Tf 0 g"))), "{catalog}");
}

#[test]
fn postscript_append_accepts_forward_object_references() {
    let source = page(&format!(
        r#"{AP_DEFS}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{fields}} {{late}} /APPEND pdfmark}}%
\special{{ps: mark /Rect [10 10 50 30] /Subtype /Widget /_objdef {{late}} /P {{ThisPage}} /FT /Tx /T (Late) /AP << /N {{ap}} >> /ANN pdfmark}}%
\special{{ps: mark {{Catalog}} << /AcroForm << /Fields {{fields}} >> >> /PUT pdfmark}}%"#
    ));
    let pdf = render(&source).expect("PostScript APPEND forward reference renders");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1);
    let fields_id = find_object(&objects, &format!("[ {} 0 R ]", annotations[0]));
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!("/AcroForm << /Fields {fields_id} 0 R >>")),
        "{catalog}"
    );
}

const AP_DEFS: &str = r#"\special{ps: mark /_objdef {ap} /type /stream /OBJ pdfmark}%
\special{ps: mark {ap} (0 g 0 0 10 10 re f) /PUT pdfmark}%
\special{ps: mark {ap} << /Type /XObject /Subtype /Form /BBox [0 0 10 10] >> /PUT pdfmark}%"#;

const WIDGET_ONE: &str = r#"\special{ps: mark /Rect [10 10 50 30] /Subtype /Widget /_objdef {w1} /P {ThisPage} /FT /Tx /T (A) /AP << /N {ap} >> /ANN pdfmark}%"#;

#[test]
fn postscript_append_rejects_malformed_arrays_and_values() {
    reject(
        r"\special{ps: mark /APPEND pdfmark}%",
        "/APPEND pdfmark requires a named array reference and a value",
    );
    reject(
        r"\special{ps: mark {array} /APPEND pdfmark}%",
        "/APPEND pdfmark requires a named array reference and a value",
    );
    reject(
        r#"\special{ps: mark /_objdef {array} /type /array /OBJ pdfmark}%
\special{ps: mark 1 {w1} /APPEND pdfmark}%"#,
        "/APPEND pdfmark array target: pdfmark requires a {name} object reference",
    );
    reject(
        r#"\special{ps: mark {Catalog} {w1} /APPEND pdfmark}%"#,
        "/APPEND pdfmark array target: reserved pdfmark object name {Catalog}",
    );
    reject(
        r#"\special{ps: mark /_objdef {array} /type /array /OBJ pdfmark}%
\special{ps: mark {array} 1 /APPEND pdfmark}%"#,
        "/APPEND pdfmark appended value: pdfmark requires a {name} object reference",
    );
    reject(
        r#"\special{ps: mark /_objdef {array} /type /array /OBJ pdfmark}%
\special{ps: mark {array} {ThisPage} /APPEND pdfmark}%"#,
        "/APPEND pdfmark appended value: reserved pdfmark object name {ThisPage}",
    );
    reject(
        r#"\special{ps: mark {array} {item} /APPEND pdfmark}%"#,
        "/APPEND for array precedes its /_objdef",
    );
    reject(
        r#"\special{ps: mark /_objdef {array} /type /dict /OBJ pdfmark}%
\special{ps: mark {array} << /Type /OCG /Name (Layer) >> /PUT pdfmark}%
\special{ps: mark {array} {array} /APPEND pdfmark}%"#,
        "/APPEND for array requires an /array object",
    );
    reject(
        r#"\special{ps: mark /_objdef {array} /type /stream /OBJ pdfmark}%
\special{ps: mark {array} (data) /PUT pdfmark}%
\special{ps: mark {array} {array} /APPEND pdfmark}%"#,
        "/APPEND for array requires an /array object",
    );
    reject(
        &format!(
            r#"{AP_DEFS}
{WIDGET_ONE}
\special{{ps: mark /_objdef {{array}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{array}} 65535 [ {{w1}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark {{array}} {{w1}} /APPEND pdfmark}}%"#
        ),
        "pdfmark /APPEND exceeds 65536 named array entries",
    );
    reject(
        &format!(
            r#"{AP_DEFS}
{WIDGET_ONE}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{fields}} {{w1}} /APPEND pdfmark}}%
\special{{ps: mark {{fields}} {{w1}} /APPEND pdfmark}}%
\special{{ps: mark {{Catalog}} << /AcroForm << /Fields {{fields}} >> >> /PUT pdfmark}}%"#
        ),
        "pdfmark /AcroForm /Fields array fields repeats field reference w1",
    );
    reject(
        &format!(
            r#"{AP_DEFS}
{WIDGET_ONE}
\special{{ps: mark /_objdef {{fields}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{fields}} {{ap}} /APPEND pdfmark}}%
\special{{ps: mark {{Catalog}} << /AcroForm << /Fields {{fields}} >> >> /PUT pdfmark}}%"#
        ),
        "pdfmark /AcroForm /Fields reference ap must be a named /Subtype /Widget annotation",
    );
}
