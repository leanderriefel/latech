use latech_core::{TexEngine, TexInputMode};
use latech_pdf::{SourceExecution, execute_source};
use std::collections::BTreeMap;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn execute(source: &str) -> SourceExecution {
    let mut engine = engine(source);
    execute_source(&mut engine)
        .unwrap_or_else(|error| panic!("source execution failed: {}", error.error.message))
}

fn render(source: &str) -> Vec<u8> {
    let mut job = execute(source);
    job.pages
        .render(&[], Default::default())
        .expect("source PDF rendering")
}

fn execution_error(source: &str) -> String {
    let mut engine = engine(source);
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

fn page_tree(objects: &BTreeMap<u32, String>) -> (u32, &str) {
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let root = parse_reference_after(catalog, "/Pages ");
    (root, objects[&root].as_str())
}

fn page_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let (_, tree) = page_tree(objects);
    let rest = tree.split_once("/Kids [").expect("page tree kids").1;
    let end = rest.find(']').expect("unterminated page kids");
    rest[..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(3)
        .filter_map(|window| {
            (window[1] == "0" && window[2] == "R")
                .then(|| window[0].parse().ok())
                .flatten()
        })
        .collect()
}

#[test]
fn pages_attr_fixture_matches_reference_pdftex() {
    let source = include_str!("fixtures/pages_attr.tex");
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let (_, tree) = page_tree(&objects);
    let tree = compact(tree);
    assert!(tree.contains("/Type /Pages"), "{tree}");
    assert!(tree.contains("/Count 3"), "{tree}");
    assert_eq!(page_ids(&objects).len(), 3);
    assert!(tree.contains("/CropBox [10 10 190 110]"), "{tree}");
    assert!(tree.contains("/Rotate 90"), "{tree}");
    assert!(tree.contains("/UserUnit 1.5"), "{tree}");
    assert!(tree.contains("/Title <726F6F74207061676573>"), "{tree}");
    assert!(!tree.contains("/Rotate 180"), "{tree}");
    assert!(!tree.contains("/Scoped"), "{tree}");
    let shared = parse_reference_after(&tree, "/ViewerPreferences ");
    let shared_object = compact(&objects[&shared]);
    for entry in [
        "/Type /ViewerPreferences",
        "/HideToolbar true",
        "/HideMenubar true",
    ] {
        assert!(shared_object.contains(entry), "{shared_object}");
    }
    for id in page_ids(&objects) {
        let page = compact(&objects[&id]);
        for inherited in [
            "/CropBox",
            "/Rotate",
            "/UserUnit",
            "/Title",
            "/ViewerPreferences",
        ] {
            assert!(
                !page.contains(inherited),
                "page {id} unexpectedly contains {inherited}: {page}"
            );
        }
    }
}

#[test]
fn pages_attr_uses_final_scoped_value_across_pages() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=160bp \pdfpageheight=100bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagesattr={/Rotate 90}
{\pdfpagesattr={/Rotate 180 /Inner true}
 \global\pdfpagesattr={/Custom (global wins) /Number 42}}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\shipout\hbox{\kern 10bp\vrule width 10bp height 10bp depth 0pt}
\end";
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let (_, tree) = page_tree(&objects);
    let tree = compact(tree);
    assert!(tree.contains("/Custom <676C6F62616C2077696E73>"), "{tree}");
    assert!(tree.contains("/Number 42"), "{tree}");
    assert!(!tree.contains("/Rotate"), "{tree}");
    assert!(!tree.contains("/Inner"), "{tree}");
    assert_eq!(page_ids(&objects).len(), 2);
}

#[test]
fn empty_pages_attr_adds_no_page_tree_entries() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=160bp \pdfpageheight=100bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagesattr={/Rotate 90}
\pdfpagesattr={}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let (_, tree) = page_tree(&objects);
    let page = page_ids(&objects)[0];
    assert_eq!(
        compact(tree),
        format!("<< /Type /Pages /Count 1 /Kids [ {page} 0 R ] >>")
    );
}

#[test]
fn pages_attr_rejects_generated_page_tree_conflicts() {
    for (key, value) in [
        ("Type", "/Pages"),
        ("Count", "1"),
        ("Kids", "[]"),
        ("Parent", "2 0 R"),
    ] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=160bp \pdfpageheight=100bp
\pdfpagesattr={{/{key} {value}}}
\shipout\hbox{{\vrule width 20bp height 10bp depth 0pt}}
\end"
        );
        let error = execution_error(&source);
        assert_eq!(
            error,
            format!("source PDF entry /{key} conflicts with a generated dictionary entry"),
            "reserved page-tree key {key}: {error}"
        );
    }
}

#[test]
fn malformed_pages_attr_entries_fail_at_source_origin() {
    let duplicate = execution_error(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagesattr={/Rotate 90 /Rotate 180}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end",
    );
    assert!(duplicate.starts_with(r"\pdfpagesattr:"), "{duplicate}");
    assert!(
        duplicate.contains("duplicate PDF dictionary key"),
        "{duplicate}"
    );

    let malformed = execution_error(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagesattr={/Rotate}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end",
    );
    assert!(malformed.starts_with(r"\pdfpagesattr:"), "{malformed}");
}

#[test]
fn pages_attr_rejects_unknown_indirect_references() {
    let error = execution_error(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagesattr={/PieceInfo 99 0 R}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end",
    );
    assert_eq!(error, "PDF reference 99 0 R has no emitted source object");
}

#[test]
fn pages_attr_follows_locked_pdf_output_mode() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\pdfoutput=0
\pdfpagesattr={/Rotate 90}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let (_, tree) = page_tree(&objects);
    assert!(compact(tree).contains("/Rotate 90"), "{}", compact(tree));
}

#[test]
fn pages_attr_is_ignored_for_explicit_dvi_output() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\pdfpagesattr={/not valid}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end"#;
    let mut engine = engine(source);
    let job = execute_source(&mut engine).expect("DVI execution");
    assert!(job.output_mode.is_some());
    assert!(
        job.render_dvi(&engine)
            .expect("DVI output")
            .starts_with(b"\xf7\x02")
    );
}

#[test]
fn pages_attr_requires_pdf_output_for_legacy_dvi_rendering() {
    let source = r#"\catcode123=1 \catcode125=2
\pdfpagesattr={/Rotate 90}
\shipout\hbox{\vrule width 20bp height 10bp depth 0pt}
\end"#;
    let mut engine = engine(source);
    let job = execute_source(&mut engine).expect("source execution");
    let error = job.render_dvi(&engine).expect_err("DVI page tree attrs");
    assert_eq!(
        error.message,
        "classic DVI cannot encode PDF page attributes or resources"
    );
}
