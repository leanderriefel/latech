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

fn render_error(source: &str) -> String {
    render(source).expect_err("expected PostScript pdfmark rendering to fail")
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

fn page_beads(objects: &BTreeMap<u32, String>, page: u32) -> Vec<u32> {
    let Some(rest) = objects[&page].split_once("/B [").map(|(_, rest)| rest) else {
        return Vec::new();
    };
    let end = rest.find(']').expect("unterminated thread beads");
    parse_ref_list(&rest[..end])
}

fn thread_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let threads = parse_reference_after(catalog_object(objects), "/Threads ");
    parse_ref_list(&objects[&threads])
}

fn parse_rect(objects: &BTreeMap<u32, String>, body: &str) -> [f64; 4] {
    let rest = body
        .split_once("/R ")
        .unwrap_or_else(|| panic!("missing /R in {body}"))
        .1
        .trim_start();
    let text = if let Some((reference, _)) = rest.split_once(" 0 R")
        && !reference.is_empty()
        && reference.bytes().all(|byte| byte.is_ascii_digit())
    {
        let id: u32 = reference.parse().expect("PDF rect reference");
        objects
            .get(&id)
            .unwrap_or_else(|| panic!("missing rect object {id}"))
    } else {
        let end = rest.find(']').expect("unterminated /R");
        &rest[..end]
    };
    let values: Vec<_> = text
        .split_whitespace()
        .map(|value| value.trim_matches(|ch| matches!(ch, '[' | ']')))
        .filter(|value| !value.is_empty())
        .map(|value| value.parse::<f64>().expect("PDF rect coordinate"))
        .collect();
    values
        .try_into()
        .unwrap_or_else(|_| panic!("expected four /R coordinates in {body}"))
}

fn assert_rect_close(actual: [f64; 4], expected: [f64; 4], context: &str) {
    for (index, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() < 0.05,
            "{context}: coordinate {index} was {actual}, expected {expected} ({actual:?} vs {expected:?})"
        );
    }
}

fn pdf_hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for &byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
}

fn optional_reference_after(text: &str, marker: &str) -> Option<u32> {
    let (_, rest) = text.split_once(marker)?;
    let rest = rest.trim_start();
    let digits = rest.find(|ch: char| !ch.is_ascii_digit())?;
    if digits == 0 {
        return None;
    }
    let id = rest[..digits].parse().ok()?;
    rest[digits..].trim_start().starts_with("0 R").then_some(id)
}

fn bead_summary(
    objects: &BTreeMap<u32, String>,
    id: u32,
) -> (Option<u32>, u32, u32, u32, [f64; 4]) {
    let body = &objects[&id];
    let thread = optional_reference_after(body, "/T ");
    let previous = parse_reference_after(body, "/V ");
    let next = parse_reference_after(body, "/N ");
    let page = parse_reference_after(body, "/P ");
    (thread, previous, next, page, parse_rect(objects, body))
}

#[test]
fn postscript_article_threads_emit_beads_metadata_and_actions() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: [ /Title (Main Story) /Author (Ada Lovelace) /Subject (Thread test) /Keywords (alpha beta) /Custom (tag) /CreationDate (D:20260101120000Z) /ModDate (D:20260102120000Z) /Trapped /Unknown /Rect [10 10 120 80] /ARTICLE pdfmark}%
\special{ps: mark /Title (Main Story) /Rect [20 20 110 90] /Page 2 /ARTICLE pdfmark}%
\special{ps: mark /Title (Sidebar) /Rect [30 30 90 70] /Page 2 /ARTICLE pdfmark}%
}
\shipout\hbox{%
\special{ps: mark /Title (Sidebar) /Rect [40 15 80 60] /ARTICLE pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action /Article /Dest (Main Story) /ANN pdfmark}%
\special{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action << /Subtype /Thread /D 1 >> /ANN pdfmark}%
}
\shipout\hbox{%
\special{ps: mark /Title (Late) /Rect [15 15 95 75] /Page 1 /ARTICLE pdfmark}%
\special{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action /Article /File (other.pdf) /Dest (Remote Story) /ANN pdfmark}%
\special{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action << /S /Thread /D 0 /F (remote.pdf) >> /ANN pdfmark}%
\special{ps: mark /Title (Article bookmark) /Action /Article /Dest (Main Story) /OUT pdfmark}%
\special{ps: mark /Title (Sidebar bookmark) /Action << /Subtype /Thread /D (Sidebar) >> /OUT pdfmark}%
}\end
"#;
    let pdf = render(source).expect("PostScript article threads render");
    let objects = parse_pdf_objects(&pdf);
    let catalog = catalog_object(&objects);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);

    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 3, "{threads:?}");
    let main_thread = threads[0];
    let sidebar_thread = threads[1];
    let late_thread = threads[2];
    let main_thread_body = &objects[&main_thread];
    assert!(
        compact(main_thread_body).contains(&format!(
            "/I << /Author {} /CreationDate {} /Custom {} /Keywords {} /ModDate {} /Subject {} /Title {} /Trapped /Unknown >>",
            pdf_hex(b"Ada Lovelace"),
            pdf_hex(b"D:20260101120000Z"),
            pdf_hex(b"tag"),
            pdf_hex(b"alpha beta"),
            pdf_hex(b"D:20260102120000Z"),
            pdf_hex(b"Thread test"),
            pdf_hex(b"Main Story"),
        )),
        "{main_thread_body}"
    );
    assert!(
        compact(&objects[&sidebar_thread])
            .contains(&format!("/I << /Title {} >>", pdf_hex(b"Sidebar"))),
        "{}",
        objects[&sidebar_thread]
    );
    assert!(
        compact(&objects[&late_thread]).contains(&format!("/I << /Title {} >>", pdf_hex(b"Late"))),
        "{}",
        objects[&late_thread]
    );

    let page1_beads = page_beads(&objects, pages[0]);
    let page2_beads = page_beads(&objects, pages[1]);
    let page3_beads = page_beads(&objects, pages[2]);
    assert_eq!(page1_beads.len(), 2, "{page1_beads:?}");
    assert_eq!(page2_beads.len(), 3, "{page2_beads:?}");
    assert!(page3_beads.is_empty(), "{page3_beads:?}");
    assert_eq!(
        parse_reference_after(&objects[&main_thread], "/F "),
        page1_beads[0]
    );
    assert_eq!(
        parse_reference_after(&objects[&sidebar_thread], "/F "),
        page2_beads[1]
    );
    assert_eq!(
        parse_reference_after(&objects[&late_thread], "/F "),
        page1_beads[1]
    );

    // Main Story bead 1 -> bead 2 -> bead 1. The first bead alone owns /T.
    let main_first = page1_beads[0];
    let main_second = page2_beads[0];
    let (thread, prev, next, page, rect1) = bead_summary(&objects, main_first);
    assert_eq!(
        (thread, prev, next, page),
        (Some(main_thread), main_second, main_second, pages[0])
    );
    assert!(!objects[&main_second].contains(&format!("/T {main_thread} 0 R")));
    let (thread, prev, next, page, rect2) = bead_summary(&objects, main_second);
    assert_eq!(
        (thread, prev, next, page),
        (None, main_first, main_first, pages[1])
    );
    assert_rect_close(rect1, [10.0, 10.0, 120.0, 80.0], "main bead 1");
    assert_rect_close(rect2, [20.0, 20.0, 110.0, 90.0], "main bead 2");

    // Sidebar's two beads were created on page 2 in order.
    let sidebar_first = page2_beads[1];
    let sidebar_second = page2_beads[2];
    let (thread, prev, next, page, _) = bead_summary(&objects, sidebar_first);
    assert_eq!(
        (thread, prev, next, page),
        (
            Some(sidebar_thread),
            sidebar_second,
            sidebar_second,
            pages[1]
        )
    );
    let (thread, prev, next, page, _) = bead_summary(&objects, sidebar_second);
    assert_eq!(
        (thread, prev, next, page),
        (None, sidebar_first, sidebar_first, pages[1])
    );

    let page2_annots = page_annotations(&objects, pages[1]);
    assert_eq!(page2_annots.len(), 2);
    let first = compact(&objects[&page2_annots[0]]);
    assert!(
        first.contains(&format!("/S /Thread /D {}", pdf_hex(b"Main Story"))),
        "{first}"
    );
    let second = compact(&objects[&page2_annots[1]]);
    assert!(
        second.contains(&format!("/S /Thread /D {sidebar_thread} 0 R")),
        "{second}"
    );

    let page3_annots = page_annotations(&objects, pages[2]);
    assert_eq!(page3_annots.len(), 2);
    let remote_named = compact(&objects[&page3_annots[0]]);
    assert!(
        remote_named.contains(&format!(
            "/A << /F {} /S /Thread /D {} >>",
            pdf_hex(b"other.pdf"),
            pdf_hex(b"Remote Story")
        )),
        "{remote_named}"
    );
    let remote_index = compact(&objects[&page3_annots[1]]);
    assert!(
        remote_index.contains(&format!(
            "/A << /F {} /S /Thread /D 0 >>",
            pdf_hex(b"remote.pdf")
        )),
        "{remote_index}"
    );
    assert_eq!(
        threads.len(),
        3,
        "remote actions do not create fallback threads"
    );

    let outline_root = parse_reference_after(catalog, "/Outlines ");
    let first_outline = parse_reference_after(&objects[&outline_root], "/First ");
    let first_outline_body = compact(&objects[&first_outline]);
    assert!(
        first_outline_body.contains(&format!("/S /Thread /D {}", pdf_hex(b"Main Story"))),
        "{first_outline_body}"
    );
    let second_outline = parse_reference_after(&objects[&first_outline], "/Next ");
    let second_outline_body = compact(&objects[&second_outline]);
    assert!(
        second_outline_body.contains(&format!("/S /Thread /D {}", pdf_hex(b"Sidebar"))),
        "{second_outline_body}"
    );
}

#[test]
fn postscript_article_thread_metadata_merges_across_beads() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Title (Main Story) /Author (First Author) /Subject (Initial subject) /Keywords (keep these) /Trapped /Unknown /Rect [10 10 120 80] /ARTICLE pdfmark}%
\special{ps: mark /Title (Sidebar) /Rect [30 30 90 70] /ARTICLE pdfmark}%
}
\shipout\hbox{%
\special{ps: mark /Title (Main Story) /Author (Second Author) /Subject (Updated subject) /Reviewer (Second Pass) /Trapped /False /Rect [20 20 110 90] /ARTICLE pdfmark}%
\special{ps: mark /Title (Sidebar) /Author (Sidebar Author) /Trapped /True /Rect [40 15 80 60] /ARTICLE pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript article metadata merges across beads");
    let objects = parse_pdf_objects(&pdf);
    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 2, "{threads:?}");
    assert!(
        compact(&objects[&threads[0]]).contains(&format!(
            "/I << /Author {} /Keywords {} /Reviewer {} /Subject {} /Title {} /Trapped /False >>",
            pdf_hex(b"Second Author"),
            pdf_hex(b"keep these"),
            pdf_hex(b"Second Pass"),
            pdf_hex(b"Updated subject"),
            pdf_hex(b"Main Story"),
        )),
        "{}",
        objects[&threads[0]]
    );
    assert!(
        compact(&objects[&threads[1]]).contains(&format!(
            "/I << /Author {} /Title {} /Trapped /True >>",
            pdf_hex(b"Sidebar Author"),
            pdf_hex(b"Sidebar"),
        )),
        "{}",
        objects[&threads[1]]
    );
    let pages = page_ids(&objects);
    assert_eq!(page_beads(&objects, pages[0]).len(), 2);
    assert_eq!(page_beads(&objects, pages[1]).len(), 2);
}

#[test]
fn postscript_article_actions_parse_goto_thread_and_article_variants() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (named) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Title (One) /Rect [10 10 50 50] /ARTICLE pdfmark}%
\special{ps: mark /Title (Two) /Rect [60 10 100 50] /ARTICLE pdfmark}%
\special{ps: mark /Rect [1 1 20 20] /Subtype /Link /Action << /S /Thread /D 0 >> /ANN pdfmark}%
\special{ps: mark /Rect [21 1 40 20] /Subtype /Link /Action << /Type /Action /Subtype /Thread /D 1 /F (far.pdf) >> /ANN pdfmark}%
\special{ps: mark /Rect [41 1 60 20] /Subtype /Link /Dest (named) /ANN pdfmark}%
\special{ps: mark /Rect [61 1 80 20] /Subtype /Link /Action << /S /GoTo /D (named) >> /ANN pdfmark}%
}\end
"#;
    let pdf = render(source).expect("PostScript article actions render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let threads = thread_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 4);
    let icon = compact(&objects[&annotations[0]]);
    assert!(
        icon.contains(&format!("/S /Thread /D {} 0 R", threads[0])),
        "{icon}"
    );
    let remote = compact(&objects[&annotations[1]]);
    assert!(
        remote.contains(&format!("/F {} /S /Thread /D 1", pdf_hex(b"far.pdf"))),
        "{remote}"
    );
    let named = compact(&objects[&annotations[2]]);
    assert!(
        named.contains(&format!("/Dest {}", pdf_hex(b"named"))),
        "{named}"
    );
    let goto = compact(&objects[&annotations[3]]);
    assert!(
        goto.contains(&format!("/S /GoTo /D {}", pdf_hex(b"named"))),
        "{goto}"
    );
}

#[test]
fn postscript_article_threads_reject_malformed_inputs() {
    let page = "\\catcode123=1 \\catcode125=2 \\pdfoutput=0\n\\shipout\\hbox{\\special{papersize=200bp,100bp}%\n";
    let cases = [
        (
            format!("{page}\\special{{ps: mark /Rect [1 1 10 10] /ARTICLE pdfmark}}}}\\end"),
            "pdfmark requires /Title",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title () /Rect [1 1 10 10] /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE /Title requires a nonempty text string",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /Page 0 /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /Page requires an integer in 1..10000",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /Page 2 /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE page 2 has no shipped page",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /Bogus << /A 1 >> /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE metadata /Bogus does not support dictionary values",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /BadKey! (y) /ARTICLE pdfmark}}}}\\end"
            ),
            "unsupported pdfmark /ARTICLE key /BadKey!",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /ARTICLE pdfmark}}%\n\\special{{ps: mark /Title (x) /Rect [2 2 9 9] /Trapped /Yes /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE /Trapped requires /True, /False or /Unknown",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /Trapped /Yes /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE /Trapped requires /True, /False or /Unknown",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Rect [1 1 10 10] /ModDate (not-a-date) /ARTICLE pdfmark}}}}\\end"
            ),
            "pdfmark /ARTICLE /ModDate requires a PDF date string",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action /Article /ANN pdfmark}}}}\\end"
            ),
            "/ANN pdfmark /Action /Article requires /Dest",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action /Article /Dest (missing) /ANN pdfmark}}}}\\end"
            ),
            "undefined pdfmark article thread name \"missing\"",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action /Article /Dest 0 /ANN pdfmark}}}}\\end"
            ),
            "undefined pdfmark article index 0",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action /Article /Dest -1 /ANN pdfmark}}}}\\end"
            ),
            "/ANN pdfmark /Action /Article /Dest integer must be nonnegative",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Action /Article /Dest (x) /OUT pdfmark}}}}\\end"
            ),
            "undefined pdfmark article thread name \"x\"",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /Subtype /Thread >> /ANN pdfmark}}}}\\end"
            ),
            "pdfmark /Thread action requires /D",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /Subtype /Thread /D (x) /Z 1 >> /ANN pdfmark}}}}\\end"
            ),
            "unsupported pdfmark /Thread action key /Z",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /Subtype /Thread /D 0 /F () >> /ANN pdfmark}}}}\\end"
            ),
            "pdfmark /Thread action /File requires a nonempty file string",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Action << /Subtype /Sound >> /OUT pdfmark}}}}\\end"
            ),
            "unsupported pdfmark /Action subtype /Sound",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (x) /Dest (y) /File (other.pdf) /OUT pdfmark}}}}\\end"
            ),
            "/OUT pdfmark /File requires /Action /Article",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Dest (named) /File (other.pdf) /ANN pdfmark}}}}\\end"
            ),
            "/ANN pdfmark /File requires /Action /Article",
        ),
    ];
    for (source, expected) in cases {
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "expected {expected:?} in {error:?} for source:\n{source}"
        );
    }
}

#[test]
fn postscript_thread_action_b_supports_indirect_beads_and_local_range_checks() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Title (Main Story) /Rect [10 10 100 80] /ARTICLE pdfmark}%
\special{ps: mark /_objdef {manualBead} /type /dict /OBJ pdfmark}%
\special{ps: mark {manualBead} << /Type /Bead /V {manualBead} /N {manualBead} /P {Page1} /R [5 10 45 40] >> /PUT pdfmark}%
\special{ps: mark /_objdef {outlineBead} /type /dict /OBJ pdfmark}%
\special{ps: mark {outlineBead} << /Type /Bead /V {outlineBead} /N {outlineBead} /P {Page1} /R [1 2 30 35] >> /PUT pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /S /Thread /D (Main Story) /B {manualBead} >> /ANN pdfmark}%
\special{ps: mark /Rect [60 5 120 25] /Subtype /Link /Action << /S /Thread /D 0 /B 0 >> /ANN pdfmark}%
\special{ps: mark /Rect [60 30 120 45] /Subtype /Link /Action << /S /Thread /F (remote.pdf) /D 3 /B 7 >> /ANN pdfmark}%
\special{ps: mark /Title (Beaded bookmark) /Action << /S /Thread /D (Main Story) /B {outlineBead} >> /OUT pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript indirect bead action renders");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);
    let bead_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Bead").then_some(id))
        .expect("manual bead object");
    let bead = compact(&objects[&bead_id]);
    let page_id = pages[0];
    assert!(
        bead.contains(&format!(
            "/Type /Bead /V {bead_id} 0 R /N {bead_id} 0 R /P {page_id} 0 R /R [ 5.0000000000 10.0000000000 45.0000000000 40.0000000000 ]"
        )),
        "{bead}"
    );

    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 3, "{objects:?}");
    let thread_id = thread_ids(&objects)[0];
    let indirect = compact(&objects[&annotations[0]]);
    assert!(
        indirect.contains(&format!(
            "/S /Thread /D {} /B {bead_id} 0 R",
            pdf_hex(b"Main Story")
        )),
        "{indirect}"
    );
    let indexed = compact(&objects[&annotations[1]]);
    assert!(
        indexed.contains(&format!("/S /Thread /D {thread_id} 0 R /B 0")),
        "{indexed}"
    );
    let remote = compact(&objects[&annotations[2]]);
    assert!(
        remote.contains(&format!(
            "/F {} /S /Thread /D 3 /B 7",
            pdf_hex(b"remote.pdf")
        )),
        "{remote}"
    );

    let outline_bead = objects
        .iter()
        .find_map(|(&id, body)| (id != bead_id && body.contains("/Type /Bead")).then_some(id))
        .expect("outline bead object");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let outline_root = parse_reference_after(catalog, "/Outlines ");
    let first_outline = parse_reference_after(&objects[&outline_root], "/First ");
    let outline = compact(&objects[&first_outline]);
    assert!(
        outline.contains(&format!(
            "/S /Thread /D {} /B {outline_bead} 0 R",
            pdf_hex(b"Main Story")
        )),
        "{outline}"
    );
}

#[test]
fn postscript_thread_action_b_rejects_out_of_range_and_malformed_beads() {
    let page = "\\catcode123=1 \\catcode125=2 \\pdfoutput=0\n\\shipout\\hbox{\\special{papersize=200bp,100bp}%\n";
    let cases = [
        (
            format!(
                "{page}\\special{{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /B 1 >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Thread action /B bead index 1 exceeds local article thread bead count 1",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D 0 /B 1 >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Thread action /B bead index 1 exceeds local article thread bead count 1",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}}%\n\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{manualBead}} /N {{manualBead}} /P {{Page1}} /R [5 10 45 40] >> /PUT pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /F (remote.pdf) /B {{manualBead}} >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Thread action /B bead object reference cannot combine with /F",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /B {{missing}} >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Thread action /B bead reference missing: undefined pdfmark structure object missing",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /_objdef {{notBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{notBead}} << /Type /OCG /Name (Layer) >> /PUT pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /B {{notBead}} >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Thread action /B bead reference notBead must be a /Type /Bead dictionary",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{manualBead}} /P {{Page1}} /R [5 10 45 40] >> /PUT pdfmark}}%\n}}\\end"
            ),
            "/PUT pdfmark dictionary requires /N",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{manualBead}} /N {{manualBead}} /P {{Page1}} /R [5 10 45] >> /PUT pdfmark}}%\n}}\\end"
            ),
            "pdfmark array must contain exactly 4 numbers",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{manualBead}} /N {{manualBead}} /P {{Page2}} /R [5 10 45 40] >> /PUT pdfmark}}%\n}}\\end"
            ),
            "pdfmark bead object manualBead is unreachable",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}}%\n\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{manualBead}} /N {{manualBead}} /P {{Page2}} /R [5 10 45 40] >> /PUT pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /B {{manualBead}} >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Bead manualBead /P page 2 has no shipped page",
        ),
        (
            format!(
                "{page}\\special{{ps: mark /_objdef {{notBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{notBead}} << /Type /OCG /Name (Layer) >> /PUT pdfmark}}%\n\\special{{ps: mark /_objdef {{manualBead}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{manualBead}} << /Type /Bead /V {{notBead}} /N {{manualBead}} /P {{Page1}} /R [5 10 45 40] >> /PUT pdfmark}}%\n\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /Thread /D (Story) /B {{manualBead}} >> /ANN pdfmark}}%\n}}\\end"
            ),
            "pdfmark /Bead manualBead /V reference notBead must be a /Type /Bead dictionary",
        ),
    ];
    for (source, expected) in cases {
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "expected {expected:?} in {error:?} for source:\n{source}"
        );
    }
}

#[test]
fn postscript_thread_action_b_indirect_bead_resolves_through_named_action_objects() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Title (Story) /Rect [10 10 100 80] /ARTICLE pdfmark}%
\special{ps: mark /_objdef {actionBead} /type /dict /OBJ pdfmark}%
\special{ps: mark {actionBead} << /Type /Bead /V {actionBead} /N {actionBead} /P {Page1} /R [1 2 3 4] >> /PUT pdfmark}%
\special{ps: mark /_objdef {threadAction} /type /dict /OBJ pdfmark}%
\special{ps: mark {threadAction} << /S /Thread /D (Story) /B {actionBead} >> /PUT pdfmark}%
\special{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action {threadAction} /ANN pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript named action with indirect bead renders");
    let objects = parse_pdf_objects(&pdf);
    let bead_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Bead").then_some(id))
        .expect("bead object");
    let action_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/S /Thread") && body.contains(&format!("/B {bead_id} 0 R")))
                .then_some(id)
        })
        .expect("named thread action object");
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1);
    assert!(
        objects[&annotations[0]].contains(&format!("/A {action_id} 0 R")),
        "{}",
        objects[&annotations[0]]
    );
}
