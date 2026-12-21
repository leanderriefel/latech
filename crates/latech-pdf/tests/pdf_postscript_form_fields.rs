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
    let error = render(&source).expect_err("expected PostScript form field mark to fail");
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

const FIELD_DEFS: &str = r#"\special{ps: mark /_objdef {fieldA} /type /dict /OBJ pdfmark}%
\special{ps: mark {fieldA} << /T (First Name) /FT /Tx /Ff 2 /V (Ada) /DV (Grace) /DA (/Helv 10 Tf 0 g) /Q 1 /MaxLen 40 >> /PUT pdfmark}%
\special{ps: mark /_objdef {fieldB} /type /dict /OBJ pdfmark}%
\special{ps: mark {fieldB} << /T (Agree) /FT /Btn /V /Yes >> /PUT pdfmark}%
\special{ps: mark /_objdef {fieldC} /type /dict /OBJ pdfmark}%
\special{ps: mark {fieldC} << /T (Choice) >> /PUT pdfmark}%"#;

#[test]
fn postscript_reset_and_submit_actions_emit_named_form_fields() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{FIELD_DEFS}
\special{{ps: mark /_objdef {{submitUrl}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{submitUrl}} << /FS /URL /F (https://example.test/submit) >> /PUT pdfmark}}%
\special{{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /Type /Action /S /ResetForm /Fields [{{fieldA}} {{fieldB}}] /Flags 1 >> /ANN pdfmark}}%
\special{{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action << /S /SubmitForm /F << /FS /URL /F (https://example.test/direct) >> /Fields [{{fieldA}}] /Flags 0 >> /ANN pdfmark}}%
\special{{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action << /S /SubmitForm /F {{submitUrl}} /Fields [{{fieldA}} {{fieldB}} {{fieldC}}] /Flags 256 >> /ANN pdfmark}}%
\special{{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action << /S /URI /URI (https://example.test/a) /Next << /S /ResetForm /Fields [{{fieldB}}] >> >> /ANN pdfmark}}%
\special{{ps: mark /Title (Reset bookmark) /Action << /S /ResetForm /Fields [{{fieldA}}] /Flags 0 >> /OUT pdfmark}}%
\special{{ps: mark /Title (Submit bookmark) /Action << /S /SubmitForm /F << /FS /URL /F (https://example.test/outline) >> /Fields [{{fieldA}} {{fieldB}}] /Flags 4 >> /OUT pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("PostScript form actions render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);

    let field_a = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body)
                == compact(&format!(
                    "<< /T {} /FT /Tx /Ff 2 /V {} /DV {} /DA {} /Q 1 /MaxLen 40 >>",
                    pdf_hex(b"First Name"),
                    pdf_hex(b"Ada"),
                    pdf_hex(b"Grace"),
                    pdf_hex(b"/Helv 10 Tf 0 g")
                )))
            .then_some(id)
        })
        .expect("fieldA object");
    let field_b = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == compact(&format!("<< /T {} /FT /Btn /V /Yes >>", pdf_hex(b"Agree"))))
                .then_some(id)
        })
        .expect("fieldB object");
    let field_c = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == compact(&format!("<< /T {} >>", pdf_hex(b"Choice")))).then_some(id)
        })
        .expect("fieldC object");
    let submit_url = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body)
                == compact(&format!(
                    "<< /FS /URL /F {} >>",
                    pdf_hex(b"https://example.test/submit")
                )))
            .then_some(id)
        })
        .expect("submitUrl object");

    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 4, "{annotations:?}");

    let reset = compact(&objects[&annotations[0]]);
    let expected = compact(&format!(
        "/A << /Type /Action /S /ResetForm /Fields [ {field_a} 0 R {field_b} 0 R] /Flags 1 >>"
    ));
    assert!(reset.contains(&expected), "{reset}");

    let direct = compact(&objects[&annotations[1]]);
    let expected = compact(&format!(
        "/A << /S /SubmitForm /F << /FS /URL /F {} >> /Fields [ {field_a} 0 R] /Flags 0 >>",
        pdf_hex(b"https://example.test/direct")
    ));
    assert!(direct.contains(&expected), "{direct}");

    let named = compact(&objects[&annotations[2]]);
    let expected = compact(&format!(
        "/A << /S /SubmitForm /F {submit_url} 0 R /Fields [ {field_a} 0 R {field_b} 0 R {field_c} 0 R] /Flags 256 >>"
    ));
    assert!(named.contains(&expected), "{named}");

    let chained = compact(&objects[&annotations[3]]);
    let expected = compact(&format!(
        "/A << /S /URI /URI {} /Next << /S /ResetForm /Fields [ {field_b} 0 R] >> >>",
        pdf_hex(b"https://example.test/a")
    ));
    assert!(chained.contains(&expected), "{chained}");

    let outline_root = parse_reference_after(catalog_object(&objects), "/Outlines ");
    let reset_outline = parse_reference_after(&objects[&outline_root], "/First ");
    let reset_outline_body = compact(&objects[&reset_outline]);
    let expected = compact(&format!(
        "/A << /S /ResetForm /Fields [ {field_a} 0 R] /Flags 0 >>"
    ));
    assert!(
        reset_outline_body.contains(&expected),
        "{reset_outline_body}"
    );
    let submit_outline = parse_reference_after_last(&objects[&reset_outline], "/Next ");
    let submit_outline_body = compact(&objects[&submit_outline]);
    let expected = compact(&format!(
        "/A << /S /SubmitForm /F << /FS /URL /F {} >> /Fields [ {field_a} 0 R {field_b} 0 R] /Flags 4 >>",
        pdf_hex(b"https://example.test/outline")
    ));
    assert!(
        submit_outline_body.contains(&expected),
        "{submit_outline_body}"
    );
}

#[test]
fn postscript_form_fields_reject_malformed_actions_and_objects() {
    let many: String = "{fieldA} ".repeat(1025);
    let cases = [
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields (x) >> /ANN pdfmark}%".to_string(),
            "pdfmark /ResetForm action /Fields requires an array of field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [] >> /ANN pdfmark}%".to_string(),
            "pdfmark /ResetForm action /Fields requires 1..=1024 field references",
        ),
        (
            format!(
                r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [{many}] >> /ANN pdfmark}}%"
            ),
            "pdfmark /ResetForm action /Fields requires 1..=1024 field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [(x)] >> /ANN pdfmark}%".to_string(),
            "pdfmark /ResetForm action /Fields entries require {name} field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [/fieldA] >> /ANN pdfmark}%".to_string(),
            "pdfmark /ResetForm action /Fields entries require {name} field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields (x) >> /ANN pdfmark}%".to_string(),
            "pdfmark /SubmitForm action /Fields requires an array of field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [] >> /ANN pdfmark}%".to_string(),
            "pdfmark /SubmitForm action /Fields requires 1..=1024 field references",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [{missing}] >> /ANN pdfmark}%".to_string(),
            "pdfmark form field reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [{missing}] >> /ANN pdfmark}%".to_string(),
            "pdfmark form field reference missing: undefined pdfmark structure object missing",
        ),
        (
            r"\special{ps: mark /_objdef {layer} /type /dict /OBJ pdfmark}%
\special{ps: mark {layer} << /Type /OCG /Name (Layer) >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /ResetForm /Fields [{layer}] >> /ANN pdfmark}%".to_string(),
            "pdfmark form field reference layer must be a field dictionary",
        ),
        (
            r"\special{ps: mark /_objdef {orphan} /type /dict /OBJ pdfmark}%
\special{ps: mark {orphan} << /T (Orphan) /FT /Tx >> /PUT pdfmark}%".to_string(),
            "pdfmark form field orphan is unreachable from form actions",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T () /FT /Tx >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /T requires a nonempty string",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T 1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /T requires a byte string",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /FT /Bad >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /FT requires /Btn, /Tx, /Ch or /Sig",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /FT 1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /FT requires a literal name",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /Ff -1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /Ff requires a nonnegative 32-bit integer",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /V 1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /V requires a PDF text string or literal name",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /DV / >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /DV name requires 1..=127 bytes without NUL",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /DA 1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /DA requires a byte string",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /Q 3 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /Q requires 0, 1 or 2",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /MaxLen -1 >> /PUT pdfmark}%".to_string(),
            "pdfmark form field /MaxLen requires a nonnegative 32-bit integer",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /T (x) /Bogus 1 >> /PUT pdfmark}%".to_string(),
            "unsupported pdfmark form field key /Bogus",
        ),
        (
            r"\special{ps: mark /_objdef {bad} /type /dict /OBJ pdfmark}%
\special{ps: mark {bad} << /V () >> /PUT pdfmark}%".to_string(),
            "pdfmark form field dictionary requires /T or /FT",
        ),
    ];
    for (body, expected) in cases {
        reject(&body, expected);
    }
}
