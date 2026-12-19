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

fn render_fixture(source: &str) -> (Vec<u8>, SourceExecution) {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine)
        .unwrap_or_else(|error| panic!("source execution failed: {}", error.error.message));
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

fn parse_ref_list(text: &str) -> Vec<u32> {
    let cleaned: String = text
        .chars()
        .map(|ch| if matches!(ch, '[' | ']') { ' ' } else { ch })
        .collect();
    let tokens: Vec<_> = cleaned.split_whitespace().collect();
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

fn decode_hex(hex: &str) -> String {
    assert_eq!(hex.len() % 2, 0, "even hex length");
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

#[derive(Clone, Debug, PartialEq)]
enum Coord {
    Null,
    Value(f64),
}

fn parse_coord(text: &str) -> Coord {
    if text == "null" {
        Coord::Null
    } else {
        Coord::Value(
            text.parse()
                .unwrap_or_else(|_| panic!("PDF coordinate {text:?}")),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Destination {
    page: usize,
    view: String,
    coords: Vec<Coord>,
}

fn parse_destination_array(text: &str, pages: &[u32]) -> Destination {
    let inner = text
        .trim()
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
        .unwrap_or_else(|| panic!("destination array: {text}"));
    let tokens: Vec<_> = inner.split_whitespace().collect();
    assert!(tokens.len() >= 4, "destination array: {text}");
    let page_id: u32 = tokens[0].parse().expect("destination page id");
    assert_eq!(&tokens[1..3], ["0", "R"]);
    let page = pages
        .iter()
        .position(|&id| id == page_id)
        .map(|index| index + 1)
        .expect("destination page");
    let view = tokens[3].trim_start_matches('/').to_ascii_uppercase();
    let coords = tokens[4..].iter().map(|value| parse_coord(value)).collect();
    Destination { page, view, coords }
}

fn parse_named_destinations(
    objects: &BTreeMap<u32, String>,
    pages: &[u32],
) -> BTreeMap<String, Destination> {
    let names = objects
        .values()
        .find(|body| body.contains("/Names ["))
        .expect("named destinations object");
    let mut rest = names
        .split_once("/Names [")
        .expect("names array")
        .1
        .trim_start();
    let mut destinations = BTreeMap::new();
    loop {
        if rest.starts_with(']') {
            break;
        }
        let hex = rest
            .strip_prefix('<')
            .unwrap_or_else(|| panic!("named destination string: {rest}"));
        let end = hex.find('>').expect("unterminated destination name");
        let name = decode_hex(&hex[..end]);
        rest = hex[end + 1..].trim_start();
        let inner = rest
            .strip_prefix('[')
            .unwrap_or_else(|| panic!("named destination array: {rest}"));
        let end = inner.find(']').expect("unterminated destination array");
        let destination = parse_destination_array(&rest[..end + 2], pages);
        assert!(
            destinations.insert(name, destination).is_none(),
            "duplicate named destination"
        );
        rest = inner[end + 1..].trim_start();
    }
    destinations
}

fn parse_expected(source: &str) -> BTreeMap<String, Destination> {
    source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            assert!(fields.len() >= 3, "expected row: {line}");
            let destination = Destination {
                page: fields[1].parse().expect("expected page"),
                view: fields[2].to_ascii_uppercase(),
                coords: fields[3..].iter().map(|value| parse_coord(value)).collect(),
            };
            (fields[0].to_owned(), destination)
        })
        .collect()
}

fn assert_destination_matches(actual: &Destination, expected: &Destination, name: &str) {
    assert_eq!(actual.page, expected.page, "{name}: page");
    assert_eq!(actual.view, expected.view, "{name}: view");
    assert_eq!(
        actual.coords.len(),
        expected.coords.len(),
        "{name}: coordinate count"
    );
    for (index, (actual, expected)) in actual.coords.iter().zip(&expected.coords).enumerate() {
        match (actual, expected) {
            (Coord::Null, Coord::Null) => {}
            (Coord::Value(actual), Coord::Value(expected)) => assert!(
                (actual - expected).abs() <= 0.0011,
                "{name}: coordinate {index} {actual} differs from reference {expected}"
            ),
            _ => panic!("{name}: coordinate {index} {actual:?} differs from {expected:?}"),
        }
    }
}

fn assert_fixture_matches(source: &str, expected: &str) {
    let (pdf, job) = render_fixture(source);
    assert!(
        job.map.warnings.is_empty(),
        "unexpected warnings: {:?}",
        job.map
            .warnings
            .iter()
            .map(|warning| &warning.message)
            .collect::<Vec<_>>()
    );
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let actual = parse_named_destinations(&objects, &pages);
    let expected = parse_expected(expected);
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>(),
        "destination names"
    );
    for (name, expected) in &expected {
        let actual = actual.get(name).expect("destination");
        assert_destination_matches(actual, expected, name);
    }
}

#[test]
fn transformed_destinations_match_reference_pdftex() {
    assert_fixture_matches(
        include_str!("../../../conformance/fixtures/shipout/transformed_destinations.tex"),
        include_str!("../../../conformance/fixtures/shipout/transformed_destinations.expected.tsv"),
    );
}

#[test]
fn transformed_destination_margins_match_reference_pdftex() {
    assert_fixture_matches(
        include_str!("../../../conformance/fixtures/shipout/transformed_destination_margins.tex"),
        include_str!(
            "../../../conformance/fixtures/shipout/transformed_destination_margins.expected.tsv"
        ),
    );
}

#[test]
fn transformed_vertical_destinations_match_reference_pdftex() {
    let source = r"\catcode123=1 \catcode125=2 \catcode35=6 \pdfoutput=1
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\pdfdestmargin=2bp
\shipout\vbox{\pdfsave\pdfsetmatrix{2 0 0 2}\pdfdest name{vert_xyz} xyz zoom 1500
  \pdfdest name{vert_fith} fith
  \pdfdest name{vert_fitr} fitr width 20bp height 10bp depth 5bp
  \pdfdest name{vert_run} fitr\pdfrestore
  \hbox to 50bp{\vrule width 10pt height 4pt depth 9pt\hss}}
\end";
    let expected = "vert_fith\t1\tFitH\t722
vert_fitr\t1\tFitR\t70\t708\t114\t742
vert_run\t1\tFitR\t70\t692.097\t174\t722
vert_xyz\t1\tXYZ\t70\t722\t1.500
";
    assert_fixture_matches(source, expected);
}

#[test]
fn transformed_numeric_destinations_match_link_references() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\shipout\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\kern 10bp
  \pdfdest num 7 xyz zoom 1500
  \pdfdest num 8 fitr width 20bp height 10bp depth 5bp
  \kern -10bp\pdfrestore
  \pdfstartlink goto num 7 \vrule width 8pt height 4pt depth 0pt\pdfendlink
  \pdfstartlink goto num 8 \vrule width 8pt height 4pt depth 0pt\pdfendlink}
\end";
    let (pdf, job) = render_fixture(source);
    assert!(job.map.warnings.is_empty());
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let page = &objects[&pages[0]];
    let annotations = parse_ref_list(
        page.split_once("/Annots [")
            .expect("link annotations")
            .1
            .split_once(']')
            .expect("annotation list")
            .0,
    );
    assert_eq!(annotations.len(), 2);
    let xyz_id = parse_reference_after(&objects[&annotations[0]], "/D ");
    let fitr_id = parse_reference_after(&objects[&annotations[1]], "/D ");
    let xyz = parse_destination_array(&objects[&xyz_id], &pages);
    let fitr = parse_destination_array(&objects[&fitr_id], &pages);
    let expected_xyz = Destination {
        page: 1,
        view: "XYZ".into(),
        coords: vec![Coord::Value(92.0), Coord::Value(716.015), Coord::Value(1.5)],
    };
    let expected_fitr = Destination {
        page: 1,
        view: "FITR".into(),
        coords: vec![
            Coord::Value(92.0),
            Coord::Value(706.015),
            Coord::Value(132.0),
            Coord::Value(736.015),
        ],
    };
    assert_destination_matches(&xyz, &expected_xyz, "num7");
    assert_destination_matches(&fitr, &expected_fitr, "num8");
}

#[test]
fn transformed_destinations_and_margins_do_not_leak_across_pages() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\pdfdestmargin=2bp
\shipout\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\kern 10bp
  \pdfdest name{first} xyz \pdfdest name{first_fitr} fitr width 20bp height 10bp depth 5bp
  \kern -10bp\pdfrestore\vrule width 4pt height 2pt depth 0pt}
{\pdfdestmargin=-1bp
 \shipout\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\kern 10bp
   \pdfdest name{second} xyz \pdfdest name{second_fitr} fitr width 20bp height 10bp depth 5bp
   \kern -10bp\pdfrestore\vrule width 4pt height 2pt depth 0pt}}
\shipout\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\kern 10bp
  \pdfdest name{third} xyz \pdfdest name{third_fitr} fitr width 20bp height 10bp depth 5bp
  \kern -10bp\pdfrestore\vrule width 4pt height 2pt depth 0pt}
\end";
    let (pdf, job) = render_fixture(source);
    assert!(job.map.warnings.is_empty());
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let actual = parse_named_destinations(&objects, &pages);
    let value = |name: &str, index: usize| match &actual[name].coords[index] {
        Coord::Value(value) => *value,
        Coord::Null => panic!("expected numeric coordinate for {name}"),
    };
    assert_eq!(actual["first"].page, 1);
    assert_eq!(actual["second"].page, 2);
    assert_eq!(actual["third"].page, 3);
    assert!((value("first", 0) - 90.0).abs() <= 0.0011);
    assert!((value("second", 0) - 93.0).abs() <= 0.0011);
    assert!((value("second", 1) - (value("first", 1) - 3.0)).abs() <= 0.0011);
    assert!((value("third", 0) - value("first", 0)).abs() <= 0.0011);
    assert!((value("third", 1) - value("first", 1)).abs() <= 0.0011);
    let fitr_width = |name: &str| value(name, 2) - value(name, 0);
    let fitr_height = |name: &str| value(name, 3) - value(name, 1);
    assert!(
        (fitr_width("first_fitr") - 44.0).abs() <= 0.0011,
        "first width with 2bp margin"
    );
    assert!(
        (fitr_height("first_fitr") - 34.0).abs() <= 0.0011,
        "first height with 2bp margin"
    );
    assert!(
        (fitr_width("second_fitr") - 38.0).abs() <= 0.0011,
        "second width with -1bp margin"
    );
    assert!(
        (fitr_height("second_fitr") - 28.0).abs() <= 0.0011,
        "second height with -1bp margin"
    );
    assert!(
        (fitr_width("third_fitr") - 44.0).abs() <= 0.0011,
        "third restores margin"
    );
    assert!(
        (fitr_height("third_fitr") - 34.0).abs() <= 0.0011,
        "third height restores margin"
    );
}

#[test]
fn transformed_destination_overflow_is_reported() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfsave\pdfsetmatrix{100000000000000000000000000000000000000 0 0 1}
  \kern 1bp\pdfdest name{here} xyz\kern -1bp\pdfrestore\vrule width 1pt height 1pt}
\end";
    let error = execution_error(source);
    assert!(
        error.contains("PDF destination rectangle overflow"),
        "{error}"
    );
}

#[test]
fn duplicate_transformed_destination_is_ignored_before_geometry() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfdest name{same} fit
  \pdfsave\pdfsetmatrix{100000000000000000000000000000000000000 0 0 1}\kern 1bp
  \pdfdest name{same} xyz\kern -1bp\pdfrestore\vrule width 1pt height 1pt}
\end";
    let (pdf, job) = render_fixture(source);
    assert_eq!(job.map.warnings.len(), 1);
    assert!(
        job.map.warnings[0]
            .message
            .contains("duplicate PDF destination ignored")
    );
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(
        parse_named_destinations(&objects, &pages)["same"].view,
        "FIT"
    );
}
