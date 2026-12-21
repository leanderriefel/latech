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
    let error = render(&source).expect_err("expected PostScript annotation mark to fail");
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

#[test]
fn postscript_nonlink_annotations_emit_fields_actions_and_additional_actions() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (here) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /_objdef {noteAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {noteAction} << /Type /Action /S /URI /URI (https://example.test/named) /IsMap true >> /PUT pdfmark}%
\special{ps: mark /Title (Story) /Rect [10 60 60 80] /ARTICLE pdfmark}%
\special{ps: mark /Rect [5 5 25 15] /Subtype /Link /Dest (here) /ANN pdfmark}%
\special{ps: mark /Rect [10 10 30 20] /Subtype /Text /Contents (note text) /Title (Note Title) /ModDate (D:20260101120000Z) /Color [1 0 0] /F 4 /Open true /Name /Comment /Action << /Type /Action /S /URI /URI (https://example.test/note) /IsMap true /Next << /S /Named /N /GoBack >> >> /AA << /U << /S /JavaScript /JS (app.alert(1)) >> /D << /S /ResetForm /Flags 1 >> >> /ANN pdfmark}%
\special{ps: mark /Rect [40 10 60 20] /Subtype /FreeText /Contents (free text) /DA (/Helv 12 Tf 0 g) /Q 1 /C [1 0 0] /A {noteAction} /AA << /Fo << /S /Named /N /Find >> /Bl {noteAction} >> /ANN pdfmark}%
}
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Rect [10 10 30 20] /Subtype /Custom /X 1 /Nested << /A [1 2.5 (x) /Flag true false null] >> /Action /Article /Dest 0 /AA << /U << /S /Thread /D 0 >> >> /ANN pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript non-Link annotations render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);

    let page1 = page_annotations(&objects, pages[0]);
    assert_eq!(page1.len(), 3, "{page1:?}");
    let text = compact(&objects[&page1[0]]);
    assert!(
        text.starts_with("<< /Type /Annot /Subtype /Text /Rect "),
        "{text}"
    );
    for expected in [
        "/C [ 1.0000000000 0.0000000000 0.0000000000 ]".to_string(),
        format!("/Contents {}", pdf_hex(b"note text")),
        "/F 4".to_string(),
        format!("/M {}", pdf_hex(b"D:20260101120000Z")),
        "/Name /Comment".to_string(),
        "/Open true".to_string(),
        format!("/T {}", pdf_hex(b"Note Title")),
        format!(
            "/A << /Type /Action /S /URI /URI {} /IsMap true /Next << /S /Named /N /GoBack >> >>",
            pdf_hex(b"https://example.test/note")
        ),
        "/AA << /D << /S /ResetForm /Flags 1 >> /U << /S /JavaScript /JS ".to_string(),
        format!("{} >> >>", pdf_hex(b"app.alert(1)")),
    ] {
        assert!(text.contains(&expected), "missing {expected:?} in {text}");
    }

    let free = compact(&objects[&page1[1]]);
    let action_id = parse_reference_after(&free, "/A ");
    let named_action = compact(&objects[&action_id]);
    assert!(
        named_action
            == compact(&format!(
                "<< /Type /Action /S /URI /URI {} /IsMap true >>",
                pdf_hex(b"https://example.test/named")
            )),
        "{named_action}"
    );
    assert!(
        free.starts_with("<< /Type /Annot /Subtype /FreeText /Rect "),
        "{free}"
    );
    for expected in [
        "/C [ 1.0000000000 0.0000000000 0.0000000000 ]".to_string(),
        format!("/Contents {}", pdf_hex(b"free text")),
        format!("/DA {}", pdf_hex(b"/Helv 12 Tf 0 g")),
        "/Q 1".to_string(),
        format!("/A {action_id} 0 R"),
        format!("/AA << /Bl {action_id} 0 R /Fo << /S /Named /N /Find >> >>"),
    ] {
        assert!(free.contains(&expected), "missing {expected:?} in {free}");
    }

    let link = compact(&objects[&page1[2]]);
    assert!(
        link.starts_with("<< /Type /Annot /Subtype /Link /Rect "),
        "{link}"
    );
    assert!(
        link.contains(&format!("/Dest {}", pdf_hex(b"here"))),
        "{link}"
    );

    let threads = parse_reference_after(catalog_object(&objects), "/Threads ");
    let thread_ids = parse_ref_list(&objects[&threads]);
    assert_eq!(thread_ids.len(), 1);
    let page2 = page_annotations(&objects, pages[1]);
    assert_eq!(page2.len(), 1, "{page2:?}");
    let custom = compact(&objects[&page2[0]]);
    assert!(
        custom.starts_with("<< /Type /Annot /Subtype /Custom /Rect "),
        "{custom}"
    );
    for expected in [
        "/X 1".to_string(),
        format!(
            "/Nested << /A [ 1 2.5 {} /Flag true false null ] >>",
            pdf_hex(b"x")
        ),
        format!("/A << /S /Thread /D {} 0 R >>", thread_ids[0]),
        format!("/AA << /U << /S /Thread /D {} 0 R >> >>", thread_ids[0]),
    ] {
        assert!(
            custom.contains(&expected),
            "missing {expected:?} in {custom}"
        );
    }
}

#[test]
fn postscript_nonlink_annotations_support_named_structure_annotations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {root} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {elem} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {tree} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {objr} /type /dict /OBJ pdfmark}%
\special{ps: mark {root} << /Type /StructTreeRoot /K [{elem}] /ParentTree {tree} >> /PUT pdfmark}%
\special{ps: mark {tree} << /Nums [0 {elem}] >> /PUT pdfmark}%
\special{ps: mark {objr} << /Type /OBJR /Obj {note} /Pg {Page1} >> /PUT pdfmark}%
\special{ps: mark {elem} << /Type /StructElem /S /Document /P {root} /K [{objr}] >> /PUT pdfmark}%
\special{ps: mark {Catalog} << /StructTreeRoot {root} >> /PUT pdfmark}%
\special{ps: mark /Rect [10 10 30 20] /Subtype /Text /Contents (structured) /_objdef {note} /StructParent 0 /Action << /S /URI /URI (https://example.test/struct) >> /ANN pdfmark}%
}\end
"#;
    let pdf = render(source).expect("structured PostScript annotation renders");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1);
    let note_id = annotations[0];
    let note = compact(&objects[&note_id]);
    assert!(note.contains("/StructParent 0"), "{note}");
    let element = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("structure element");
    let element_body = compact(&objects[&element]);
    let objr = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /OBJR").then_some(id))
        .expect("OBJR object");
    let objr_body = compact(&objects[&objr]);
    assert!(
        objr_body.contains(&format!("/Obj {note_id} 0 R")),
        "{objr_body}"
    );
    assert!(
        objr_body.contains(&format!("/Pg {} 0 R", pages[0])),
        "{objr_body}"
    );
    assert!(
        element_body.contains(&format!("/K [ {objr} 0 R ]")),
        "{element_body}"
    );
    assert!(
        catalog_object(&objects).contains("/StructTreeRoot "),
        "{}",
        catalog_object(&objects)
    );
}

#[test]
fn postscript_nonlink_annotations_reject_malformed_inputs() {
    let deep = format!("/Bad {}1{}", "<< /A ".repeat(17), " >>".repeat(17));
    let cases = vec![
        (
            r"\special{ps: mark /Rect [1 1 10 10] /ANN pdfmark}%".to_string(),
            "pdfmark requires /Subtype",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype () /ANN pdfmark}%".to_string(),
            "pdfmark requires a literal name",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Widget /FT /Bad /ANN pdfmark}%".to_string(),
            "pdfmark /ANN /Widget /FT requires /Btn, /Tx, /Ch or /Sig",
        ),
        (
            r"\special{ps: mark /Subtype /Text /ANN pdfmark}%".to_string(),
            "pdfmark requires /Rect",
        ),
        (
            r"\special{ps: mark /Rect [1 1 1 1] /Subtype /Text /ANN pdfmark}%".to_string(),
            "/ANN pdfmark requires a nonempty /Rect",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Border [0 -1 1] /ANN pdfmark}%".to_string(),
            "pdfmark /Border must have nonnegative components",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /C [1 0 0] /Color [0 1 0] /ANN pdfmark}%".to_string(),
            "pdfmark /ANN cannot combine /C and /Color",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Color [2 0 0] /ANN pdfmark}%".to_string(),
            "pdfmark /Color components must be in 0..1",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Action << /S /ResetForm >> /A << /S /ResetForm >> /ANN pdfmark}%".to_string(),
            "pdfmark /ANN cannot combine /Action and /A",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Dest (x) /ANN pdfmark}%".to_string(),
            "pdfmark /ANN non-Link annotation /Dest requires /Action /Article",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /File (x) /ANN pdfmark}%".to_string(),
            "/ANN pdfmark /File requires /Action /Article",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Action << /S /URI /URI (https://example.test/) >> /Dest (x) /ANN pdfmark}%".to_string(),
            "pdfmark /ANN action dictionary cannot be combined with /Dest or /File",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Action /Article /ANN pdfmark}%".to_string(),
            "/ANN pdfmark /Action /Article requires /Dest",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /AA (x) /ANN pdfmark}%".to_string(),
            "pdfmark /ANN /AA requires a dictionary",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /AA << >> /ANN pdfmark}%".to_string(),
            "pdfmark /ANN /AA requires 1..=32 additional actions",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /AA << /Bogus << /S /ResetForm >> >> /ANN pdfmark}%".to_string(),
            "unsupported pdfmark /ANN /AA event /Bogus",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /AA << /U 1 >> /ANN pdfmark}%".to_string(),
            "unsupported pdfmark /Action: expected a dictionary or /Article or {name} reference",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Type /Annot /ANN pdfmark}%".to_string(),
            "unsupported pdfmark /ANN annotation key /Type",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Title (a) /T (b) /ANN pdfmark}%".to_string(),
            "duplicate pdfmark /ANN annotation key /T",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Bogus {other} /ANN pdfmark}%".to_string(),
            "pdfmark /ANN annotation direct values cannot contain {name} object references",
        ),
        (
            format!(r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Text {deep} /ANN pdfmark}}%"),
            "pdfmark /ANN annotation value nesting exceeds 16 levels",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Action {missing} /ANN pdfmark}%".to_string(),
            "pdfmark action object reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Text /Action /Article /Dest (missing) /ANN pdfmark}%".to_string(),
            "undefined pdfmark article thread name \"missing\"",
        ),
        (
            r"\special{ps: mark /_objdef {orphan} /type /dict /OBJ pdfmark}%
\special{ps: mark {orphan} << /Type /Action /S /ResetForm >> /PUT pdfmark}%".to_string(),
            "pdfmark action object orphan is unreachable from actions",
        ),
    ];
    for (body, expected) in cases {
        reject(&body, expected);
    }
}
