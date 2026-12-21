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
    let error = render(&source).expect_err("expected PostScript named action rendering to fail");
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

fn parse_reference_after_last(text: &str, marker: &str) -> u32 {
    let rest = text
        .rsplit_once(marker)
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
fn postscript_named_action_objects_emit_references_and_reachable_dependencies() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (here) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /_objdef {uriAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {uriAction} << /Type /Action /S /URI /URI (https://example.test/object) >> /PUT pdfmark}%
\special{ps: mark /_objdef {nextAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {nextAction} << /S /Named /N /Find >> /PUT pdfmark}%
\special{ps: mark /_objdef {fieldA} /type /dict /OBJ pdfmark}%
\special{ps: mark {fieldA} << /T (First Name) /FT /Tx >> /PUT pdfmark}%
\special{ps: mark /_objdef {gotoAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {gotoAction} << /S /GoTo /D (here) /Next {nextAction} >> /PUT pdfmark}%
\special{ps: mark /_objdef {resetAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {resetAction} << /S /ResetForm /Fields [{fieldA}] /Flags 1 /Next [{nextAction} << /S /Named /N /GoBack >>] >> /PUT pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action {uriAction} /ANN pdfmark}%
\special{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action {gotoAction} /ANN pdfmark}%
\special{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action << /S /URI /URI (https://example.test/chained) /Next [{nextAction} << /S /Named /N /GoBack >>] >> /ANN pdfmark}%
\special{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action {resetAction} /ANN pdfmark}%
\special{ps: mark /Title (Object bookmark) /Action {uriAction} /OUT pdfmark}%
\special{ps: mark /Title (Inline bookmark) /Action << /S /GoTo /D (here) /Next {nextAction} >> /OUT pdfmark}%
\special{ps: mark {Catalog} << /OpenAction {gotoAction} >> /PUT pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript named action objects render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);

    let uri_action = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body)
                == compact(&format!(
                    "<< /Type /Action /S /URI /URI {} >>",
                    pdf_hex(b"https://example.test/object")
                )))
            .then_some(id)
        })
        .expect("named URI action object");
    let next_action = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == compact("<< /S /Named /N /Find >>")).then_some(id)
        })
        .expect("named next action object");
    let field_a = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == compact(&format!("<< /T {} /FT /Tx >>", pdf_hex(b"First Name"))))
                .then_some(id)
        })
        .expect("named field object");
    let goto_action = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            (compact.contains("/S /GoTo")
                && compact.contains(&format!("/D {}", pdf_hex(b"here")))
                && compact.contains(&format!("/Next {next_action} 0 R")))
            .then_some(id)
        })
        .expect("named GoTo action object");
    let reset_action = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            (compact.contains("/S /ResetForm")
                && compact.contains(&format!("/Fields [ {field_a} 0 R]"))
                && compact.contains("/Flags 1")
                && compact.contains(&format!(
                    "/Next [{next_action} 0 R << /S /Named /N /GoBack >>]"
                )))
            .then_some(id)
        })
        .expect("named ResetForm action object");

    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 4, "{annotations:?}");
    let direct_uri = compact(&objects[&annotations[0]]);
    assert!(
        direct_uri.contains(&format!("/A {uri_action} 0 R")) && !direct_uri.contains("/A <<"),
        "{direct_uri}"
    );
    let direct_goto = compact(&objects[&annotations[1]]);
    assert!(
        direct_goto.contains(&format!("/A {goto_action} 0 R")),
        "{direct_goto}"
    );
    let chained = compact(&objects[&annotations[2]]);
    assert!(
        chained.contains(&format!(
            "/Next [{next_action} 0 R << /S /Named /N /GoBack >>]"
        )),
        "{chained}"
    );
    let direct_reset = compact(&objects[&annotations[3]]);
    assert!(
        direct_reset.contains(&format!("/A {reset_action} 0 R")),
        "{direct_reset}"
    );

    let outline_root = parse_reference_after(catalog_object(&objects), "/Outlines ");
    let object_outline = parse_reference_after(&objects[&outline_root], "/First ");
    let object_outline_body = compact(&objects[&object_outline]);
    assert!(
        object_outline_body.contains(&format!("/A {uri_action} 0 R")),
        "{object_outline_body}"
    );
    let inline_outline = parse_reference_after_last(&objects[&object_outline], "/Next ");
    let inline_outline_body = compact(&objects[&inline_outline]);
    assert!(
        inline_outline_body.contains(&format!(
            "/A << /S /GoTo /D {} /Next {next_action} 0 R >>",
            pdf_hex(b"here")
        )),
        "{inline_outline_body}"
    );
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!("/OpenAction {goto_action} 0 R")),
        "{catalog}"
    );
}

#[test]
fn postscript_named_action_objects_resolve_structure_destinations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {root} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {elem} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {tree} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {sdAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {root} << /Type /StructTreeRoot /K [{elem}] /ParentTree {tree} >> /PUT pdfmark}%
\special{ps: mark {tree} << /Nums [0 [{elem}]] >> /PUT pdfmark}%
\special{ps: mark {elem} << /Type /StructElem /S /Document /P {root} /K [<< /Type /MCR /Pg {Page1} /MCID 0 >>] >> /PUT pdfmark}%
\special{ps: mark {sdAction} << /S /GoTo /D (x) /SD [{elem} /Fit] >> /PUT pdfmark}%
\special{ps: mark {ThisPage} << /StructParents 0 >> /PUT pdfmark}%
\special{ps: mark {Catalog} << /StructTreeRoot {root} >> /PUT pdfmark}%
\special{ps: mark /P << /MCID 0 >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action {sdAction} /ANN pdfmark}%
}\end
"#;
    let pdf = render(source).expect("named action with /SD renders");
    let objects = parse_pdf_objects(&pdf);
    let element = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("linked structure element");
    let action = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains("/S /GoTo")
                .then_some(id)
                .filter(|_| body.contains(&format!("/SD [{element} 0 R /Fit]")))
        })
        .expect("named /SD action object");
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1);
    assert!(
        compact(&objects[&annotations[0]]).contains(&format!("/A {action} 0 R")),
        "{}",
        objects[&annotations[0]]
    );
}

#[test]
fn postscript_named_action_objects_reject_malformed_references_and_bodies() {
    let cases = [
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {missing} /ANN pdfmark}%"
                .to_string(),
            "pdfmark action object reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /Title (x) /Action {missing} /OUT pdfmark}%".to_string(),
            "pdfmark action object reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark {Catalog} << /OpenAction {missing} >> /PUT pdfmark}%".to_string(),
            "pdfmark action object reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /_objdef {layer} /type /dict /OBJ pdfmark}%
\special{ps: mark {layer} << /Type /OCG /Name (Layer) >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {layer} /ANN pdfmark}%"
                .to_string(),
            "pdfmark action object reference layer must be an action dictionary",
        ),
        (
            r"\special{ps: mark /_objdef {nobody} /type /dict /OBJ pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {nobody} /ANN pdfmark}%"
                .to_string(),
            "pdfmark action object reference nobody: pdfmark structure object nobody has no /PUT body",
        ),
        (
            r"\special{ps: mark /_objdef {orphan} /type /dict /OBJ pdfmark}%
\special{ps: mark {orphan} << /S /Named /N /Find >> /PUT pdfmark}%"
                .to_string(),
            "pdfmark action object orphan is unreachable from actions",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {Catalog} /ANN pdfmark}%"
                .to_string(),
            "reserved pdfmark object name {Catalog}",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /Type /Action /S /Sound >> /PUT pdfmark}%"
                .to_string(),
            "unsupported pdfmark /Action subtype /Sound",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /Type /Action >> /PUT pdfmark}%"
                .to_string(),
            "pdfmark /Action dictionary requires /S or /Subtype",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /S /URI /URI (https://example.test/) /Bogus 1 >> /PUT pdfmark}%"
                .to_string(),
            "unsupported pdfmark /URI action key /Bogus",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /S /URI /URI (https://example.test/) /Next {missing} >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {bad} /ANN pdfmark}%"
                .to_string(),
            "pdfmark action object reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /_objdef {a} /type /dict /OBJ pdfmark}%
\special{ps: mark {a} << /S /URI /URI (https://example.test/) /Next {b} >> /PUT pdfmark}%
\special{ps: mark /_objdef {b} /type /dict /OBJ pdfmark}%
\special{ps: mark {b} << /S /Named /N /Find /Next {a} >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {a} /ANN pdfmark}%"
                .to_string(),
            "pdfmark action object reference a forms a chain cycle",
        ),
    ];
    for (body, expected) in cases {
        reject(&body, expected);
    }
}
