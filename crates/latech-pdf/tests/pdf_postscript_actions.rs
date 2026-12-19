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
    let error = render(&source).expect_err("expected PostScript pdfmark action to fail");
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

fn thread_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let threads = parse_reference_after(catalog_object(objects), "/Threads ");
    parse_ref_list(&objects[&threads])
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
fn postscript_action_dictionaries_emit_bounded_actions_and_next_chains() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (here) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Title (Main Story) /Rect [10 10 120 80] /ARTICLE pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /Type /Action /S /Thread /D (Main Story) /B 0 /Next << /S /URI /URI (https://example.test/next) /IsMap true >> >> /ANN pdfmark}%
\special{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action << /Subtype /Thread /D 0 /B 1 /Next [<< /S /Named /N /Find >> << /S /Thread /D (Main Story) /B 0 /Next << /S /GoTo /D (here) >> >>] >> /ANN pdfmark}%
\special{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action << /S /URI /URI (https://example.test/a) /IsMap true /Next << /S /Named /N /GoBack >> >> /ANN pdfmark}%
\special{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action << /Subtype /Named /N /GoForward >> /ANN pdfmark}%
\special{ps: mark /Title (Thread next bookmark) /Action << /Subtype /Thread /D (Main Story) /B 0 /Next << /S /URI /URI (https://example.test/bookmark) >> >> /OUT pdfmark}%
\special{ps: mark /Title (Named bookmark) /Action << /Type /Action /S /Named /N /GoToPage >> /OUT pdfmark}%
\special{ps: mark /Title (GoTo bookmark) /Action /GoTo /Dest (here) /OUT pdfmark}%
}
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Title (Main Story) /Rect [20 20 100 70] /ARTICLE pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /S /GoToR /F (other.pdf) /D [2 /XYZ 10 20 null] /NewWindow true /Next << /S /GoToR /F (remote.pdf) /D (Remote Target) /NewWindow false >> >> /ANN pdfmark}%
\special{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action << /S /Launch /F (run.pdf) /NewWindow false /Win << /F (run.pdf) /P (arg) /O /Print >> >> /ANN pdfmark}%
\special{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action << /S /JavaScript /JS (app.alert(1)) >> /ANN pdfmark}%
\special{ps: mark /Rect [5 50 55 65] /Subtype /Link /Action << /S /Thread /F (remote.pdf) /D 2 /B 1 >> /ANN pdfmark}%
\special{ps: mark /Title (Remote page bookmark) /Action << /S /GoToR /F (other.pdf) /D [1 /FitH 50] /NewWindow false >> /OUT pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript action dictionaries render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);
    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 1, "{threads:?}");
    let main_thread = threads[0];

    let page1 = page_annotations(&objects, pages[0]);
    assert_eq!(page1.len(), 4, "{page1:?}");
    let thread_next = compact(&objects[&page1[0]]);
    let expected = compact(&format!(
        "/A << /Type /Action /S /Thread /D {} /B 0 /Next << /S /URI /URI {} /IsMap true >> >>",
        pdf_hex(b"Main Story"),
        pdf_hex(b"https://example.test/next")
    ));
    assert!(thread_next.contains(&expected), "{thread_next}");

    let index_next = compact(&objects[&page1[1]]);
    let expected = compact(&format!(
        "/A << /S /Thread /D {main_thread} 0 R /B 1 /Next [<< /S /Named /N /Find >> << /S /Thread /D {} /B 0 /Next << /S /GoTo /D {} >> >>] >>",
        pdf_hex(b"Main Story"),
        pdf_hex(b"here")
    ));
    assert!(index_next.contains(&expected), "{index_next}");

    let uri_next = compact(&objects[&page1[2]]);
    let expected = compact(&format!(
        "/A << /S /URI /URI {} /IsMap true /Next << /S /Named /N /GoBack >> >>",
        pdf_hex(b"https://example.test/a")
    ));
    assert!(uri_next.contains(&expected), "{uri_next}");

    let named = compact(&objects[&page1[3]]);
    assert!(
        named.contains("/A << /S /Named /N /GoForward >>"),
        "{named}"
    );

    let page2 = page_annotations(&objects, pages[1]);
    assert_eq!(page2.len(), 4, "{page2:?}");
    let remote_page = compact(&objects[&page2[0]]);
    let expected = compact(&format!(
        "/A << /F {} /NewWindow true /S /GoToR /D [2 /XYZ 10 20 null] /Next << /F {} /NewWindow false /S /GoToR /D {} >> >>",
        pdf_hex(b"other.pdf"),
        pdf_hex(b"remote.pdf"),
        pdf_hex(b"Remote Target")
    ));
    assert!(remote_page.contains(&expected), "{remote_page}");

    let launch = compact(&objects[&page2[1]]);
    let expected = compact(&format!(
        "/A << /S /Launch /F {} /NewWindow false /Win << /F {} /P {} /O /Print >> >>",
        pdf_hex(b"run.pdf"),
        pdf_hex(b"run.pdf"),
        pdf_hex(b"arg")
    ));
    assert!(launch.contains(&expected), "{launch}");

    let javascript = compact(&objects[&page2[2]]);
    let expected = compact(&format!(
        "/A << /S /JavaScript /JS {} >>",
        pdf_hex(b"app.alert(1)")
    ));
    assert!(javascript.contains(&expected), "{javascript}");

    let remote_thread = compact(&objects[&page2[3]]);
    let expected = compact(&format!(
        "/A << /F {} /S /Thread /D 2 /B 1 >>",
        pdf_hex(b"remote.pdf")
    ));
    assert!(remote_thread.contains(&expected), "{remote_thread}");

    let outline_root = parse_reference_after(catalog_object(&objects), "/Outlines ");
    let first = parse_reference_after(&objects[&outline_root], "/First ");
    let first_body = compact(&objects[&first]);
    let expected = compact(&format!(
        "/A << /S /Thread /D {} /B 0 /Next << /S /URI /URI {} >> >>",
        pdf_hex(b"Main Story"),
        pdf_hex(b"https://example.test/bookmark")
    ));
    assert!(first_body.contains(&expected), "{first_body}");

    let second = parse_reference_after_last(&objects[&first], "/Next ");
    let second_body = compact(&objects[&second]);
    assert!(
        second_body.contains("/A << /Type /Action /S /Named /N /GoToPage >>"),
        "{second_body}"
    );
    let third = parse_reference_after_last(&objects[&second], "/Next ");
    let third_body = compact(&objects[&third]);
    assert!(
        third_body.contains(&format!("/Dest {}", pdf_hex(b"here"))),
        "{third_body}"
    );
    let fourth = parse_reference_after_last(&objects[&third], "/Next ");
    let fourth_body = compact(&objects[&fourth]);
    let expected = compact(&format!(
        "/A << /F {} /NewWindow false /S /GoToR /D [1 /FitH 50] >>",
        pdf_hex(b"other.pdf")
    ));
    assert!(fourth_body.contains(&expected), "{fourth_body}");
}

#[test]
fn postscript_gotor_actions_emit_remote_structure_destinations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (here) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /S /GoToR /F (remote.pdf) /D (Target) /SD [(remote-id) /FitH 50] /NewWindow true >> /ANN pdfmark}%
\special{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action << /S /URI /URI (https://example.test/) /Next << /S /GoToR /F (next.pdf) /D [0 /Fit] /SD [(next-id) /XYZ 10 null 20] >> >> /ANN pdfmark}%
\special{ps: mark /Title (Remote struct) /Action << /S /GoToR /F (outline.pdf) /D [2 /FitB] /SD [(outline-id) /FitR 0 0 10 10] /NewWindow false >> /OUT pdfmark}%
}\end
"#;
    let pdf = render(source).expect("remote structure destinations render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 2);

    let first = compact(&objects[&annotations[0]]);
    let expected = compact(&format!(
        "/A << /F {} /NewWindow true /S /GoToR /D {} /SD [{} /FitH 50] >>",
        pdf_hex(b"remote.pdf"),
        pdf_hex(b"Target"),
        pdf_hex(b"remote-id")
    ));
    assert!(first.contains(&expected), "{first}");

    let second = compact(&objects[&annotations[1]]);
    let expected = compact(&format!(
        "/A << /S /URI /URI {} /Next << /F {} /S /GoToR /D [0 /Fit] /SD [{} /XYZ 10 null 20] >> >>",
        pdf_hex(b"https://example.test/"),
        pdf_hex(b"next.pdf"),
        pdf_hex(b"next-id")
    ));
    assert!(second.contains(&expected), "{second}");

    let outline_root = parse_reference_after(catalog_object(&objects), "/Outlines ");
    let first_outline = parse_reference_after(&objects[&outline_root], "/First ");
    let outline = compact(&objects[&first_outline]);
    let expected = compact(&format!(
        "/A << /F {} /NewWindow false /S /GoToR /D [2 /FitB] /SD [{} /FitR 0 0 10 10] >>",
        pdf_hex(b"outline.pdf"),
        pdf_hex(b"outline-id")
    ));
    assert!(outline.contains(&expected), "{outline}");
}

#[test]
fn postscript_gotor_structure_destinations_reject_malformed_inputs() {
    let cases = [
        (
            "/SD (id)",
            "pdfmark /GoToR action /SD requires an [identifier view] array",
        ),
        (
            "/SD []",
            "pdfmark /GoToR action /SD requires an identifier string and view",
        ),
        (
            "/SD [/id /Fit]",
            "pdfmark /GoToR action /SD requires a string identifier",
        ),
        (
            "/SD [() /Fit]",
            "pdfmark /GoToR action /SD identifier must not be empty",
        ),
        ("/SD [(id)]", "pdfmark /GoToR action /SD requires a view"),
        (
            "/SD [(id) /Bogus]",
            "unsupported pdfmark /GoToR action /SD view /Bogus",
        ),
        (
            "/SD [(id) /XYZ 1 2]",
            "pdfmark /GoToR action /SD: PDF opening view has the wrong number of operands",
        ),
        (
            "/SD [(id) /Fit] /NewWindow 1",
            "pdfmark /GoToR action /NewWindow requires a boolean",
        ),
    ];
    for (extra, expected) in cases {
        reject(
            &format!(
                r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D (x) {extra} >> /ANN pdfmark}}%"
            ),
            expected,
        );
    }
    reject(
        r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /URI /URI (https://example.test/) /SD [(id) /Fit] >> /ANN pdfmark}%",
        "unsupported pdfmark /URI action key /SD",
    );
}

#[test]
fn postscript_action_dictionaries_reject_malformed_and_out_of_bounds_inputs() {
    let cases = [
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /D (x) >> /ANN pdfmark}%",
            "pdfmark /Action dictionary requires /S or /Subtype",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /Subtype /GoTo /D (x) >> /ANN pdfmark}%",
            "pdfmark /Action dictionary must not contain both /Subtype and /S",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /Type /Named /D (x) >> /ANN pdfmark}%",
            "pdfmark /GoTo action /Type requires /Action",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Bogus 1 >> /ANN pdfmark}%",
            "unsupported pdfmark /GoTo action key /Bogus",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo >> /ANN pdfmark}%",
            "pdfmark /GoTo action requires /D",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /URI >> /ANN pdfmark}%",
            "pdfmark /URI action requires /URI",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /URI /URI (ftp://example.test) >> /ANN pdfmark}%",
            "pdfmark URI must be an ASCII http, https, or mailto URI",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /URI /URI (https://example.test) /IsMap 1 >> /ANN pdfmark}%",
            "pdfmark /URI action /IsMap requires a boolean",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Named >> /ANN pdfmark}%",
            "pdfmark /Named action requires /N",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Named /N /NextPage >> /ANN pdfmark}%",
            "unsupported pdfmark /Named action /NextPage",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (x) /B -1 >> /ANN pdfmark}%",
            "pdfmark /Thread action /B requires a nonnegative integer bead index",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (x) /B (0) >> /ANN pdfmark}%",
            "pdfmark /Thread action /B requires a nonnegative integer bead index",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /D (x) >> /ANN pdfmark}%",
            "pdfmark /GoToR action requires /F",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F () /D (x) >> /ANN pdfmark}%",
            "pdfmark /GoToR action /F requires a nonempty file string",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) >> /ANN pdfmark}%",
            "pdfmark /GoToR action requires /D",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D [-1 /Fit] >> /ANN pdfmark}%",
            "pdfmark /GoToR action /D page index requires a nonnegative integer",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D [(0) /Fit] >> /ANN pdfmark}%",
            "pdfmark /GoToR action /D page index requires a nonnegative integer",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D [0 /Bogus] >> /ANN pdfmark}%",
            "unsupported pdfmark page destination view /Bogus",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D [0 /XYZ 1 2] >> /ANN pdfmark}%",
            "pdfmark page destination: PDF opening view has the wrong number of operands",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D [0 /XYZ 1 2 -1] >> /ANN pdfmark}%",
            "pdfmark page destination: invalid PDF opening view coordinate or zoom",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoToR /F (o.pdf) /D (x) /NewWindow 1 >> /ANN pdfmark}%",
            "pdfmark /GoToR action /NewWindow requires a boolean",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch >> /ANN pdfmark}%",
            "pdfmark /Launch action requires /F",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F () >> /ANN pdfmark}%",
            "pdfmark /Launch action /F requires a nonempty file string",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /Win 1 >> /ANN pdfmark}%",
            "pdfmark /Launch action /Win requires a dictionary",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /Win << >> >> /ANN pdfmark}%",
            "pdfmark /Launch action /Win dictionary must not be empty",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /Win << /X 1 >> >> /ANN pdfmark}%",
            "unsupported pdfmark /Launch action /Win key /X",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /Win << /O /Run >> >> /ANN pdfmark}%",
            "unsupported pdfmark /Launch action /Win /O /Run",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /Win << /F () >> >> /ANN pdfmark}%",
            "pdfmark /Launch action /Win /F requires a nonempty file string",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Launch /F (a) /NewWindow 1 >> /ANN pdfmark}%",
            "pdfmark /Launch action /NewWindow requires a boolean",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /JavaScript >> /ANN pdfmark}%",
            "pdfmark /JavaScript action requires /JS",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /JavaScript /JS 1 >> /ANN pdfmark}%",
            "pdfmark requires a byte string",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Sound >> /ANN pdfmark}%",
            "unsupported pdfmark /Action subtype /Sound",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action /URI /ANN pdfmark}%",
            "unsupported pdfmark /Action: expected a dictionary or /Article",
        ),
        (
            r"\special{ps: mark /Title (x) /Action << /S /GoTo /D (x) >> /Dest (y) /OUT pdfmark}%",
            "/OUT pdfmark action dictionary cannot be combined with /Dest or /File",
        ),
        (
            r"\special{ps: mark /Title (x) /Action /URI /OUT pdfmark}%",
            "unsupported /OUT pdfmark action: expected /GoTo, /Article or an action dictionary",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Next [] >> /ANN pdfmark}%",
            "pdfmark /Next array requires 1..=64 action dictionaries",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Next (x) >> /ANN pdfmark}%",
            "pdfmark /Next requires an action dictionary or an array of action dictionaries",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Next [(x)] >> /ANN pdfmark}%",
            "pdfmark /Next array entries must be action dictionaries",
        ),
        (
            r"\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Next << /S /GoTo >> >> /ANN pdfmark}%",
            "pdfmark /GoTo action requires /D",
        ),
    ];
    for (body, expected) in cases {
        reject(body, expected);
    }

    let many = "<< /S /Named /N /Find >> ".repeat(65);
    reject(
        &format!(
            r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /GoTo /D (x) /Next [{many}] >> /ANN pdfmark}}%"
        ),
        "pdfmark /Next array requires 1..=64 action dictionaries",
    );

    let mut nested = String::from("<< /S /Named /N /Find >>");
    for _ in 0..16 {
        nested = format!("<< /S /Named /N /Find /Next {nested} >>");
    }
    reject(
        &format!(
            r"\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {nested} /ANN pdfmark}}%"
        ),
        "pdfmark /Next action chain depth exceeds 16 actions",
    );
}
