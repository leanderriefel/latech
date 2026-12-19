use latech_core::pdf_catalog::OpenAction;
use latech_core::{
    PdfDestinationView, PdfLinkTarget, PdfOutline, PdfOutlineTarget, ShippedPage, ShippedPdfMark,
    TexEngine, TexInputMode,
};
use latech_pdf::{SourceExecution, execute_source};
use std::collections::{BTreeMap, BTreeSet};

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

struct Execution {
    pages: Vec<ShippedPage>,
    outlines: Vec<PdfOutline>,
    catalog: Option<Box<latech_core::pdf_catalog::PdfCatalog>>,
    warnings: Vec<String>,
}

fn execute(source: &str) -> Execution {
    let mut engine = engine(source);
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(error) => panic!("source execution failed: {}", error.message),
        }
    }
    let outlines = engine.take_pdf_outlines();
    let catalog = engine.take_pdf_catalog();
    let pages = engine.take_shipped_pages();
    let warnings = engine
        .take_source_map()
        .warnings
        .into_iter()
        .map(|warning| warning.message)
        .collect();
    Execution {
        pages,
        outlines,
        catalog,
        warnings,
    }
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DestinationKey {
    Named(Vec<u8>),
    Number(u32),
}

impl DestinationKey {
    fn parse(text: &str) -> Self {
        if let Some(number) = text.strip_prefix("num:") {
            Self::Number(number.parse().expect("numeric destination key"))
        } else if let Some(name) = text.strip_prefix("name:") {
            Self::Named(name.as_bytes().to_vec())
        } else {
            panic!("invalid destination key {text:?}")
        }
    }
}

#[derive(Debug, PartialEq)]
struct DestinationRecord {
    page: usize,
    view: String,
    coordinates: Vec<f64>,
}

impl DestinationRecord {
    fn assert_close(&self, expected: &Self, key: &DestinationKey) {
        assert_eq!(self.page, expected.page, "{key:?} page");
        assert_eq!(self.view, expected.view, "{key:?} view");
        assert_eq!(
            self.coordinates.len(),
            expected.coordinates.len(),
            "{key:?} coordinate count"
        );
        for (actual, expected) in self.coordinates.iter().zip(&expected.coordinates) {
            assert!(
                (actual - expected).abs() <= 0.0011,
                "{key:?}: {actual} differs from reference {expected}"
            );
        }
    }
}

#[derive(Debug)]
enum Target {
    Named(Vec<u8>),
    Reference(u32),
}

fn parse_pdf_objects(pdf: &[u8]) -> BTreeMap<u32, String> {
    let text = String::from_utf8_lossy(pdf);
    let mut objects = BTreeMap::new();
    let mut current = None;
    let mut body = String::new();
    for line in text.lines() {
        if let Some(id) = current {
            if line == "endobj" {
                objects.insert(id, std::mem::take(&mut body));
                current = None;
            } else {
                body.push_str(line);
                body.push('\n');
            }
        } else if let Some(id) = line
            .strip_suffix(" 0 obj")
            .and_then(|id| id.parse::<u32>().ok())
        {
            current = Some(id);
            body.clear();
        }
    }
    objects
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let position = text
        .find(start)
        .unwrap_or_else(|| panic!("missing {start:?} in {text}"));
    let rest = &text[position + start.len()..];
    let end = rest
        .find(end)
        .unwrap_or_else(|| panic!("missing {end:?} after {start:?} in {text}"));
    &rest[..end]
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

fn parse_target_after(text: &str, marker: &str) -> Target {
    let rest = text
        .split_once(marker)
        .unwrap_or_else(|| panic!("missing {marker:?} in {text}"))
        .1
        .trim_start();
    if let Some(hex) = rest.strip_prefix('<') {
        let end = hex.find('>').expect("unterminated hex string");
        Target::Named(decode_hex(&hex[..end]))
    } else {
        let digits = rest
            .find(|ch: char| !ch.is_ascii_digit())
            .expect("reference digits");
        let id = rest[..digits].parse().expect("PDF reference number");
        assert!(rest[digits..].trim_start().starts_with("0 R"));
        Target::Reference(id)
    }
}

fn decode_hex(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0, "even hex length");
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn page_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let pages = parse_reference_after(catalog, "/Pages ");
    let tree = objects.get(&pages).expect("page tree object");
    parse_ref_list(between(tree, "/Kids [", "]"))
}

fn parse_destination_array(text: &str, pages: &[u32]) -> DestinationRecord {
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
    let coordinates = tokens[4..]
        .iter()
        .map(|value| value.parse::<f64>().expect("destination coordinate"))
        .collect();
    DestinationRecord {
        page,
        view,
        coordinates,
    }
}

fn parse_named_destinations(
    objects: &BTreeMap<u32, String>,
    pages: &[u32],
) -> BTreeMap<Vec<u8>, DestinationRecord> {
    let Some(names) = objects.values().find(|body| body.contains("/Names [")) else {
        return BTreeMap::new();
    };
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

fn parse_numeric_destinations(
    objects: &BTreeMap<u32, String>,
    pages: &[u32],
) -> BTreeMap<u32, DestinationRecord> {
    objects
        .iter()
        .filter_map(|(&id, body)| {
            let trimmed = body.trim();
            (trimmed.starts_with('[') && trimmed.ends_with(']'))
                .then(|| (id, parse_destination_array(trimmed, pages)))
        })
        .collect()
}

fn open_action_body(objects: &BTreeMap<u32, String>, catalog: &str) -> String {
    let rest = catalog
        .split_once("/OpenAction")
        .expect("catalog open action")
        .1
        .trim_start();
    if rest.starts_with(|ch: char| ch.is_ascii_digit()) {
        let digits = rest
            .find(|ch: char| !ch.is_ascii_digit())
            .expect("open action reference digits");
        let id = rest[..digits].parse().expect("open action reference");
        assert!(rest[digits..].trim_start().starts_with("0 R"));
        objects[&id].clone()
    } else {
        rest.to_owned()
    }
}

fn parse_title(body: &str) -> String {
    let rest = body
        .split_once("/Title ")
        .expect("outline title")
        .1
        .trim_start();
    let hex = rest.strip_prefix('<').expect("hex outline title");
    let end = hex.find('>').expect("unterminated outline title");
    String::from_utf8(decode_hex(&hex[..end])).expect("UTF-8 outline title")
}

#[test]
fn numeric_destinations_and_references_match_reference_pdftex() {
    let source = include_str!("../../../conformance/fixtures/shipout/numeric.tex");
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
    assert_eq!(pages.len(), 4);
    let named = parse_named_destinations(&objects, &pages);
    let numeric = parse_numeric_destinations(&objects, &pages);

    let expected = include_str!("../../../conformance/fixtures/shipout/numeric.expected.tsv");
    let mut expected_destinations = BTreeMap::new();
    let mut expected_links = Vec::new();
    let mut expected_outlines = Vec::new();
    let mut expected_open_action = None;
    for line in expected.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "dest" => {
                let key = DestinationKey::parse(fields[1]);
                let record = DestinationRecord {
                    page: fields[2].parse().expect("destination page"),
                    view: fields[3].to_ascii_uppercase(),
                    coordinates: fields[4..]
                        .iter()
                        .map(|value| value.parse().expect("reference coordinate"))
                        .collect(),
                };
                assert!(expected_destinations.insert(key, record).is_none());
            }
            "link" => {
                assert_eq!(fields.len(), 3, "link row: {line}");
                assert_eq!(fields[1], fields[2], "fixture link label: {line}");
                expected_links.push(DestinationKey::parse(fields[2]));
            }
            "outline" => {
                assert_eq!(fields.len(), 3, "outline row: {line}");
                expected_outlines.push((fields[1].to_owned(), DestinationKey::parse(fields[2])));
            }
            "openaction" => {
                assert_eq!(fields.len(), 2, "open action row: {line}");
                assert!(expected_open_action.is_none());
                expected_open_action = Some(DestinationKey::parse(fields[1]));
            }
            kind => panic!("unknown expected row {kind:?}"),
        }
    }

    let last_page = objects.get(&pages[3]).expect("link page");
    let annotations = parse_ref_list(between(last_page, "/Annots [", "]"));
    assert_eq!(annotations.len(), expected_links.len());
    let mut numeric_objects = BTreeMap::new();
    for (id, expected) in annotations.iter().zip(&expected_links) {
        let target = parse_target_after(&objects[id], "/D ");
        match (expected, target) {
            (DestinationKey::Named(name), Target::Named(actual)) => assert_eq!(&actual, name),
            (DestinationKey::Number(number), Target::Reference(object)) => {
                assert!(numeric.contains_key(&object), "numeric destination object");
                if let Some(previous) = numeric_objects.insert(*number, object) {
                    assert_eq!(previous, object, "numeric destination object reused");
                }
            }
            (expected, actual) => panic!("link target {expected:?} differs: {actual:?}"),
        }
    }

    let outline_root = objects
        .values()
        .find(|body| body.contains("/Type /Outlines"))
        .expect("outline root");
    let mut next = Some(parse_reference_after(outline_root, "/First "));
    let mut outline_entries = Vec::new();
    while let Some(id) = next {
        let body = &objects[&id];
        outline_entries.push((parse_title(body), parse_target_after(body, "/D ")));
        next = body
            .find("/Next ")
            .map(|_| parse_reference_after(body, "/Next "));
    }
    assert_eq!(outline_entries.len(), expected_outlines.len());
    for ((title, target), (expected_title, expected)) in
        outline_entries.iter().zip(&expected_outlines)
    {
        assert_eq!(title, expected_title);
        match (expected, target) {
            (DestinationKey::Named(name), Target::Named(actual)) => assert_eq!(actual, name),
            (DestinationKey::Number(number), Target::Reference(object)) => {
                assert!(numeric.contains_key(object), "numeric outline destination");
                if let Some(previous) = numeric_objects.insert(*number, *object) {
                    assert_eq!(previous, *object, "numeric destination object reused");
                }
            }
            (expected, actual) => panic!("outline target {expected:?} differs: {actual:?}"),
        }
    }

    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let open_slice = open_action_body(&objects, catalog);
    let open_target = parse_target_after(&open_slice, "/D ");
    let expected_open_action = expected_open_action.expect("expected open action");
    match (&expected_open_action, open_target) {
        (DestinationKey::Named(name), Target::Named(actual)) => assert_eq!(&actual, name),
        (DestinationKey::Number(number), Target::Reference(object)) => {
            assert!(
                numeric.contains_key(&object),
                "numeric open action destination"
            );
            if let Some(previous) = numeric_objects.insert(*number, object) {
                assert_eq!(previous, object, "numeric destination object reused");
            }
        }
        (expected, actual) => panic!("open action target {expected:?} differs: {actual:?}"),
    }

    let expected_named: BTreeSet<_> = expected_destinations
        .keys()
        .filter_map(|key| match key {
            DestinationKey::Named(name) => Some(name.clone()),
            DestinationKey::Number(_) => None,
        })
        .collect();
    assert_eq!(named.len(), expected_named.len());
    assert_eq!(
        named.keys().cloned().collect::<BTreeSet<_>>(),
        expected_named,
        "named destination names"
    );
    let expected_numeric_count = expected_destinations
        .keys()
        .filter(|key| matches!(key, DestinationKey::Number(_)))
        .count();
    assert_eq!(numeric.len(), expected_numeric_count);
    assert_eq!(numeric_objects.len(), expected_numeric_count);

    for (key, expected) in &expected_destinations {
        let actual = match key {
            DestinationKey::Named(name) => named.get(name),
            DestinationKey::Number(number) => numeric_objects
                .get(number)
                .and_then(|object| numeric.get(object)),
        }
        .unwrap_or_else(|| panic!("missing destination {key:?}"));
        actual.assert_close(expected, key);
    }
}

#[test]
fn numeric_and_named_destinations_have_distinct_namespaces_and_first_duplicate_wins() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfdest num 5 fit \pdfdest name{num5} fit \vrule width 12pt height 6pt depth 3pt}
\shipout\hbox{\pdfdest num 5 xyz zoom 1500 \vrule width 12pt height 6pt depth 3pt}
\shipout\hbox{\pdfstartlink goto num 5 \vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink goto name{num5} \vrule width 20pt height 8pt depth 0pt\pdfendlink}
\pdfoutline goto num 5 count 0 {Number}
\pdfoutline goto name{num5} count 0 {Name}
\end";
    let execution = execute(source);
    assert_eq!(execution.pages.len(), 3);
    assert_eq!(execution.warnings.len(), 1, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("duplicate PDF destination num5"),
        "{:?}",
        execution.warnings
    );
    let marks = execution.pages[0].pdf_marks();
    assert!(marks.iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::NumericDestination {
            number: 5,
            view: PdfDestinationView::Fit,
            ..
        }
    )));
    assert!(marks.iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Destination { name, view: PdfDestinationView::Fit, .. }
            if name.as_ref() == b"num5"
    )));
    assert!(execution.pages[1].pdf_marks().is_empty());

    let links: Vec<_> = execution.pages[2]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(&link.target),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 2);
    assert!(matches!(links[0], PdfLinkTarget::GoToNumber(5)));
    assert!(matches!(links[1], PdfLinkTarget::GoTo(name) if name.as_ref() == b"num5"));

    assert_eq!(execution.outlines.len(), 2);
    assert!(matches!(
        execution.outlines[0].target,
        PdfOutlineTarget::Numeric(5)
    ));
    assert!(matches!(
        &execution.outlines[1].target,
        PdfOutlineTarget::Named(name) if name.as_ref() == b"num5"
    ));
}

#[test]
fn unresolved_numeric_destinations_share_one_fixed_fit_destination() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfstartlink goto num 99 \vrule width 20pt height 8pt depth 0pt\pdfendlink}
\pdfoutline goto num 99 count 0 {Missing}
\pdfcatalog{} openaction goto num 99
\end";
    let execution = execute(source);
    assert_eq!(execution.warnings.len(), 1, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("num99")
            && execution.warnings[0].contains("replaced by a fixed one"),
        "{:?}",
        execution.warnings
    );
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        execution.outlines[0].target,
        PdfOutlineTarget::Numeric(99)
    ));
    assert!(matches!(
        execution
            .catalog
            .as_deref()
            .and_then(|catalog| catalog.open_action.as_ref()),
        Some(OpenAction::Numeric(99))
    ));
    let marks = execution.pages[0].pdf_marks();
    assert!(marks.iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::NumericDestination {
            number: 99,
            view: PdfDestinationView::Fit,
            ..
        }
    )));

    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).unwrap();
    let pdf = job.pages.render(&[], Default::default()).unwrap();
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let numeric = parse_numeric_destinations(&objects, &pages);
    assert_eq!(numeric.len(), 1);
    let (fixed_id, fixed) = numeric.first_key_value().unwrap();
    assert_eq!(fixed.page, 1);
    assert_eq!(fixed.view, "FIT");
    let page = objects.get(&pages[0]).unwrap();
    let annotations = parse_ref_list(between(page, "/Annots [", "]"));
    assert_eq!(annotations.len(), 1);
    assert!(matches!(
        parse_target_after(&objects[&annotations[0]], "/D "),
        Target::Reference(id) if id == *fixed_id
    ));
    let outline_root = objects
        .values()
        .find(|body| body.contains("/Type /Outlines"))
        .unwrap();
    let outline = parse_reference_after(outline_root, "/First ");
    assert!(matches!(
        parse_target_after(&objects[&outline], "/D "),
        Target::Reference(id) if id == *fixed_id
    ));
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .unwrap();
    let open_action = open_action_body(&objects, catalog);
    assert!(matches!(
        parse_target_after(&open_action, "/D "),
        Target::Reference(id) if id == *fixed_id
    ));
}

#[test]
fn numeric_destination_ranges_and_reference_limits() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1\n";
    for (body, message) in [
        (
            r"\shipout\hbox{\pdfdest num 0 fit \vrule width 1pt}",
            "positive",
        ),
        (
            r"\shipout\hbox{\pdfdest num -1 fit \vrule width 1pt}",
            "positive",
        ),
        (
            r"\shipout\hbox{\pdfdest num 268435456 fit \vrule width 1pt}",
            "268435455",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto num 0 \vrule width 1pt\pdfendlink}",
            "positive",
        ),
        (r"\pdfoutline goto num -1 count 0 {X}", "positive"),
        (r"\pdfcatalog{} openaction goto num 0", "positive"),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(message), "{body}: {error}");
    }

    let boundary = format!(
        r#"{base}\shipout\hbox{{\pdfdest num 268435455 fit \vrule width 12pt height 6pt depth 3pt}}
\shipout\hbox{{\pdfstartlink goto num 268435455 \vrule width 20pt height 8pt depth 0pt\pdfendlink}}
\pdfoutline goto num 268435455 count 0 {{Maximum}}\end"#
    );
    let execution = execute(&boundary);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    assert!(matches!(
        execution.outlines[0].target,
        PdfOutlineTarget::Numeric(268_435_455)
    ));
    assert!(execution.pages[1].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Link { link, .. }
            if matches!(link.target, PdfLinkTarget::GoToNumber(268_435_455))
    )));

    let out_of_definition_range = format!(
        r"{base}\shipout\hbox{{\pdfstartlink goto num 268435456 \vrule width 20pt height 8pt depth 0pt\pdfendlink}}\end"
    );
    let execution = execute(&out_of_definition_range);
    assert_eq!(execution.warnings.len(), 1, "{:?}", execution.warnings);
    assert!(execution.warnings[0].contains("num268435456"));
    assert!(execution.pages[0].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::NumericDestination {
            number: 268_435_456,
            view: PdfDestinationView::Fit,
            ..
        }
    )));
}

#[test]
fn suppress_dup_dest_fixture_matches_reference_pdftex() {
    let source = include_str!("../../../conformance/fixtures/shipout/suppress_dup_dest.tex");
    let (pdf, job) = render_fixture(source);
    let warnings: Vec<_> = job
        .map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .all(|warning| warning.contains("duplicate PDF destination ignored")),
        "{warnings:?}"
    );

    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 6);
    let named = parse_named_destinations(&objects, &pages);
    let numeric = parse_numeric_destinations(&objects, &pages);

    let expected =
        include_str!("../../../conformance/fixtures/shipout/suppress_dup_dest.expected.tsv");
    let mut expected_destinations = BTreeMap::new();
    let mut expected_links = Vec::new();
    for line in expected.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "dest" => {
                let key = DestinationKey::parse(fields[1]);
                let record = DestinationRecord {
                    page: fields[2].parse().expect("destination page"),
                    view: fields[3].to_ascii_uppercase(),
                    coordinates: fields[4..]
                        .iter()
                        .map(|value| value.parse().expect("reference coordinate"))
                        .collect(),
                };
                assert!(expected_destinations.insert(key, record).is_none());
            }
            "link" => {
                assert_eq!(fields.len(), 3, "link row: {line}");
                assert_eq!(fields[1], fields[2], "fixture link label: {line}");
                expected_links.push(DestinationKey::parse(fields[2]));
            }
            kind => panic!("unknown expected row {kind:?}"),
        }
    }

    let last_page = objects.get(&pages[5]).expect("link page");
    let annotations = parse_ref_list(between(last_page, "/Annots [", "]"));
    assert_eq!(annotations.len(), expected_links.len());
    let mut numeric_objects = BTreeMap::new();
    for (id, expected) in annotations.iter().zip(&expected_links) {
        let target = parse_target_after(&objects[id], "/D ");
        match (expected, target) {
            (DestinationKey::Named(name), Target::Named(actual)) => assert_eq!(&actual, name),
            (DestinationKey::Number(number), Target::Reference(object)) => {
                assert!(numeric.contains_key(&object), "numeric destination object");
                if let Some(previous) = numeric_objects.insert(*number, object) {
                    assert_eq!(previous, object, "numeric destination object reused");
                }
            }
            (expected, actual) => panic!("link target {expected:?} differs: {actual:?}"),
        }
    }

    let expected_named: BTreeSet<_> = expected_destinations
        .keys()
        .filter_map(|key| match key {
            DestinationKey::Named(name) => Some(name.clone()),
            DestinationKey::Number(_) => None,
        })
        .collect();
    assert_eq!(named.len(), expected_named.len());
    assert_eq!(
        named.keys().cloned().collect::<BTreeSet<_>>(),
        expected_named,
        "named destination names"
    );
    let expected_numeric_count = expected_destinations
        .keys()
        .filter(|key| matches!(key, DestinationKey::Number(_)))
        .count();
    assert_eq!(numeric.len(), expected_numeric_count);
    assert_eq!(numeric_objects.len(), expected_numeric_count);

    for (key, expected) in &expected_destinations {
        let actual = match key {
            DestinationKey::Named(name) => named.get(name),
            DestinationKey::Number(number) => numeric_objects
                .get(number)
                .and_then(|object| numeric.get(object)),
        }
        .unwrap_or_else(|| panic!("missing destination {key:?}"));
        actual.assert_close(expected, key);
    }
}

#[test]
fn suppress_warning_dup_dest_is_scoped_and_positive_only() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfdest name{dup} fit \vrule width 1pt height 1pt}
\shipout\hbox{\pdfdest name{dup} xyz zoom 1500 \vrule width 1pt height 1pt}
\pdfsuppresswarningdupdest=2
\shipout\hbox{\pdfdest name{dup} fitr width 2bp \vrule width 1pt height 1pt}
\shipout\hbox{\pdfdest num 7 fit \vrule width 1pt height 1pt}
\shipout\hbox{\pdfdest num 7 xyz zoom 2000 \vrule width 1pt height 1pt}
{\pdfsuppresswarningdupdest=0
 \shipout\hbox{\pdfdest num 7 fit \vrule width 1pt height 1pt}}
\shipout\hbox{\pdfdest num 7 fit \vrule width 1pt height 1pt}
\pdfsuppresswarningdupdest=-1
\shipout\hbox{\pdfdest num 7 fit \vrule width 1pt height 1pt}
\end";
    let execution = execute(source);
    assert_eq!(execution.pages.len(), 8);
    assert_eq!(execution.warnings.len(), 3, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("duplicate PDF destination ignored"),
        "{:?}",
        execution.warnings
    );
    for warning in &execution.warnings[1..] {
        assert!(
            warning.contains("duplicate PDF destination num7"),
            "{warning}"
        );
    }
    assert!(execution.pages[0].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Destination { name, view: PdfDestinationView::Fit, .. }
            if name.as_ref() == b"dup"
    )));
    for page in &execution.pages[1..3] {
        assert!(page.pdf_marks().is_empty());
    }
    assert!(execution.pages[3].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::NumericDestination {
            number: 7,
            view: PdfDestinationView::Fit,
            ..
        }
    )));
    for page in &execution.pages[4..] {
        assert!(page.pdf_marks().is_empty());
    }
}

#[test]
fn suppress_warning_dup_dest_is_read_at_shipout() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\setbox0=\hbox{\pdfdest name{dup} fit \vrule width 1pt height 1pt}
\pdfsuppresswarningdupdest=0
\shipout\copy0
\pdfsuppresswarningdupdest=1
\shipout\copy0
\shipout\copy0
\pdfsuppresswarningdupdest=0
\shipout\copy0
\setbox1=\hbox{\pdfdest name{other} fit \vrule width 1pt height 1pt}
\pdfsuppresswarningdupdest=1
\shipout\copy1
\pdfsuppresswarningdupdest=0
\shipout\copy1
\end";
    let execution = execute(source);
    assert_eq!(execution.pages.len(), 6);
    assert_eq!(execution.warnings.len(), 2, "{:?}", execution.warnings);
    assert!(
        execution
            .warnings
            .iter()
            .all(|warning| warning.contains("duplicate PDF destination ignored")),
        "{:?}",
        execution.warnings
    );
    assert!(execution.pages[0].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Destination { name, view: PdfDestinationView::Fit, .. }
            if name.as_ref() == b"dup"
    )));
    for page in &execution.pages[1..4] {
        assert!(page.pdf_marks().is_empty());
    }
    assert!(execution.pages[4].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Destination { name, view: PdfDestinationView::Fit, .. }
            if name.as_ref() == b"other"
    )));
    assert!(execution.pages[5].pdf_marks().is_empty());
}

#[test]
fn suppress_warning_dup_dest_keeps_unresolved_destination_warnings() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfsuppresswarningdupdest=5
\shipout\hbox{\pdfstartlink goto name{absent} \vrule width 1pt height 1pt\pdfendlink}
\shipout\hbox{\pdfstartlink goto num 99 \vrule width 1pt height 1pt\pdfendlink}
\end";
    let execution = execute(source);
    assert_eq!(execution.warnings.len(), 2, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("absent")
            && execution.warnings[0].contains("replaced by a fixed one"),
        "{:?}",
        execution.warnings
    );
    assert!(
        execution.warnings[1].contains("num99")
            && execution.warnings[1].contains("replaced by a fixed one"),
        "{:?}",
        execution.warnings
    );
}
