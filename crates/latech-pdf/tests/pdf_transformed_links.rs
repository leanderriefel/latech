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

fn render_fixture(source: &str) -> (Vec<u8>, SourceExecution) {
    let mut job = execute(source);
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    (pdf, job)
}

fn execution_error(source: &str) -> String {
    let mut engine = engine(source);
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected source error"),
            Err(error) => return error.message,
        }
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

fn page_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let root = parse_reference_after(catalog, "/Pages ");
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

fn parse_rect(body: &str) -> [f64; 4] {
    let rest = body
        .split_once("/Rect [")
        .unwrap_or_else(|| panic!("missing /Rect in {body}"))
        .1;
    let end = rest.find(']').expect("unterminated /Rect");
    let values: Vec<_> = rest[..end]
        .split_whitespace()
        .map(|value| value.parse::<f64>().expect("PDF rect coordinate"))
        .collect();
    values
        .try_into()
        .unwrap_or_else(|_| panic!("expected four /Rect coordinates in {body}"))
}

struct ExpectedLink {
    page: usize,
    rect: [f64; 4],
}

fn expected_links() -> Vec<ExpectedLink> {
    include_str!("../../../conformance/fixtures/shipout/transformed_links.expected.tsv")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields[0], "link", "expected link row: {line}");
            assert_eq!(fields.len(), 6, "link row fields: {line}");
            ExpectedLink {
                page: fields[1].parse().expect("expected page"),
                rect: [
                    fields[2].parse().expect("left"),
                    fields[3].parse().expect("bottom"),
                    fields[4].parse().expect("right"),
                    fields[5].parse().expect("top"),
                ],
            }
        })
        .collect()
}

fn actual_links(pdf: &[u8]) -> Vec<ExpectedLink> {
    let objects = parse_pdf_objects(pdf);
    let pages = page_ids(&objects);
    let mut links = Vec::new();
    for (index, page_id) in pages.iter().enumerate() {
        let page = &objects[page_id];
        let Some(rest) = page.split_once("/Annots [").map(|(_, rest)| rest) else {
            continue;
        };
        let end = rest.find(']').expect("unterminated /Annots");
        for annotation_id in parse_ref_list(&rest[..end]) {
            let annotation = &objects[&annotation_id];
            assert!(
                annotation.contains("/Subtype /Link"),
                "unexpected annotation: {annotation}"
            );
            assert!(
                annotation.contains("/A << /S /GoTo /D <68657265> >>"),
                "unexpected link action: {annotation}"
            );
            links.push(ExpectedLink {
                page: index + 1,
                rect: parse_rect(annotation),
            });
        }
    }
    links
}

#[test]
fn transformed_links_fixture_matches_reference_pdftex() {
    let source = include_str!("../../../conformance/fixtures/shipout/transformed_links.tex");
    let (pdf, _) = render_fixture(source);
    let expected = expected_links();
    let actual = actual_links(&pdf);
    assert_eq!(actual.len(), expected.len(), "link annotation count");
    for (index, (actual, expected)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(actual.page, expected.page, "link {index} page");
        for (side, (actual_value, expected_value)) in
            actual.rect.iter().zip(expected.rect.iter()).enumerate()
        {
            assert!(
                (actual_value - expected_value).abs() <= 0.0011,
                "link {index} page {} side {side}: {:?} differs from reference {:?}",
                actual.page,
                actual.rect,
                expected.rect
            );
        }
    }
}

#[test]
fn transformed_destinations_remain_rejected() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\pdfdest name{here} fit
  \vrule width 1pt height 1pt\pdfrestore}
\end";
    let error = execution_error(source);
    assert!(
        error.contains("PDF destinations inside a transformed graphics state are unsupported"),
        "{error}"
    );
}

#[test]
fn transformed_links_report_rectangle_overflow() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfsave\pdfsetmatrix{100000000000000000000000000000000000000 0 0 1}
  \pdfstartlink goto name{here}\vrule width 1pt height 1pt\pdfendlink\pdfrestore}
\end";
    let error = execution_error(source);
    assert!(error.contains("PDF link rectangle overflow"), "{error}");
}
