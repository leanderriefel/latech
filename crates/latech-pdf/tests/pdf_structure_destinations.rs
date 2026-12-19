use latech_core::{
    PdfDestinationKey, PdfDestinationView, PdfLinkTarget, PdfOutline, PdfOutlineTarget,
    ShippedPage, ShippedPdfMark, TexEngine, TexInputMode,
};
use latech_pdf::execute_source;
use std::collections::BTreeMap;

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
        let cleaned: String = rest[..end]
            .chars()
            .map(|ch| if ch == '[' || ch == ']' { ' ' } else { ch })
            .collect();
        for window in cleaned.split_whitespace().collect::<Vec<_>>().windows(3) {
            if window[1] == "0" && window[2] == "R" {
                collect_pages(objects, window[0].parse().expect("page id"), pages);
            }
        }
    } else {
        pages.push(id);
    }
}

const STRUCTURE_OBJECTS: &str = r#"\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\edef\page{\pdfpageref 1}
"#;

#[test]
fn structure_destinations_resolve_links_outlines_and_open_action() {
    let source = format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp \pdfhorigin=72bp \pdfvorigin=72bp
\def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\pdfdest name{{reg}} fit \vrule width 1pt height 1pt}}
\shipout\hbox{{\pdfdest struct \elem name{{sec}} fitr width 30bp height 10bp depth 4bp
  \pdfdest struct \elem num 42 xyz zoom 1500 \vrule width 10pt height 4pt depth 2pt}}
\shipout\hbox{{\pdfstartlink goto struct name{{sec}} name{{reg}}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink goto struct num 42 num 7\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfdest num 7 fit}}
\pdfoutline goto struct name{{sec}} name{{reg}} count 0 {{Struct}}
\pdfcatalog{{/OpenAction << /S /GoTo /D [\page\space 0 R /Fit] /SD [\elem\space 0 R /Fit] >>}}
\end"
    );
    let execution = execute(&source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert_eq!(execution.pages.len(), 3);
    assert!(execution.pages[0].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::Destination { name, .. } if name.as_ref() == b"reg"
    )));
    let sect_key = PdfDestinationKey::Named(b"sec".to_vec().into());
    assert!(execution.pages[1].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::StructureDestination {
            key,
            target: latech_core::PdfStructureDestinationTarget::Object(_),
            view: PdfDestinationView::FitR { .. },
            ..
        } if key == &sect_key
    )));
    assert!(execution.pages[1].pdf_marks().iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::StructureDestination {
            key: PdfDestinationKey::Numeric(42),
            view: PdfDestinationView::Xyz { zoom: Some(1500) },
            ..
        }
    )));
    let links: Vec<_> = execution.pages[2]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 2);
    assert!(matches!(links[0].target, PdfLinkTarget::GoTo(ref name) if name.as_ref() == b"reg"));
    assert_eq!(links[0].structure.as_ref(), Some(&sect_key));
    assert!(matches!(links[1].target, PdfLinkTarget::GoToNumber(7)));
    assert_eq!(links[1].structure, Some(PdfDestinationKey::Numeric(42)));
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Named(name) if name.as_ref() == b"reg"
    ));
    assert_eq!(execution.outlines[0].structure.as_ref(), Some(&sect_key));
    let catalog = execution.catalog.as_deref().expect("catalog");
    assert!(matches!(
        catalog.open_action.as_ref(),
        Some(latech_core::pdf_catalog::OpenAction::GoToSource { .. })
    ));

    let mut engine = engine(&source);
    let mut job = execute_source(&mut engine).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let open = catalog.split_once("/OpenAction").expect("open action").1;
    assert!(
        open.contains(&format!("[{} 0 R /Fit]", pages[0])),
        "{catalog}"
    );
    let sd_target = parse_reference_after(open, "/SD [");
    assert!(sd_target != 0);
    // Both links and the outline share the same structure destination objects.
    let annotations: Vec<u32> = pages[2..]
        .iter()
        .flat_map(|page| {
            let body = &objects[page];
            let Some(rest) = body.split_once("/Annots [").map(|(_, rest)| rest) else {
                return Vec::new();
            };
            let end = rest.find(']').unwrap();
            rest[..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(3)
                .filter_map(|window| {
                    (window[1] == "0" && window[2] == "R")
                        .then(|| window[0].parse::<u32>().ok())
                        .flatten()
                })
                .collect()
        })
        .collect();
    assert_eq!(annotations.len(), 2);
    let first_sd = parse_reference_after(&objects[&annotations[0]], "/SD ");
    let second_sd = parse_reference_after(&objects[&annotations[1]], "/SD ");
    assert_ne!(first_sd, second_sd);
    assert!(
        objects[&first_sd].contains("/FitR"),
        "{}",
        objects[&first_sd]
    );
    assert!(
        objects[&second_sd].contains("/XYZ"),
        "{}",
        objects[&second_sd]
    );
    let outline_root = objects
        .values()
        .find(|body| body.contains("/Type /Outlines"))
        .expect("outline root");
    let first = parse_reference_after(outline_root, "/First ");
    let first_sd_outline = parse_reference_after(&objects[&first], "/SD ");
    assert!(first_sd_outline == first_sd || first_sd_outline == second_sd);
}

#[test]
fn link_attributes_accept_pdf_management_fields_and_legacy_user_actions() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfstartlink attr{/Subtype /Link /Border [0 0 1] /H /I /C [.7 .4 .7]
    /Contents <FEFF00480069> /StructParent 7
    /A << /Type /Action /S /URI /URI (https://example.com/) >>} user{}
  \vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/Border [0 0 1] /Contents (legacy)}
    user{/Subtype /Link /A << /S /URI /URI (mailto:a@example.com) >>}
  \vrule width 20pt height 8pt depth 0pt\pdfendlink}
\end";
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let links: Vec<_> = execution.pages[0]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 2);
    assert!(
        matches!(links[0].target, PdfLinkTarget::Uri(ref uri) if uri.uri.as_ref() == b"https://example.com/")
    );
    assert_eq!(
        links[0].contents.as_deref(),
        Some(&b"\xfe\xff\x00H\x00i"[..])
    );
    assert_eq!(links[0].struct_parent, Some(7));
    assert_eq!(links[1].contents.as_deref(), Some(&b"legacy"[..]));
    assert!(
        matches!(links[1].target, PdfLinkTarget::Uri(ref uri) if uri.uri.as_ref() == b"mailto:a@example.com")
    );

    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Contents <FEFF00480069>"), "{text}");
    assert!(text.contains("/StructParent 7"), "{text}");
    assert!(text.contains("/Contents <6C6567616379>"), "{text}");
}

#[test]
fn unresolved_and_duplicate_structure_destinations_warn_and_fallback() {
    let source = format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp \pdfhorigin=72bp \pdfvorigin=72bp
\def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\pdfdest struct \elem name{{dup}} fit
  \pdfdest struct \elem name{{dup}} xyz zoom 1500
  \vrule width 10pt height 4pt depth 2pt}}
\shipout\hbox{{\pdfdest name{{reg}} fit
  \pdfstartlink goto struct name{{missing}} name{{reg}}
  \vrule width 20pt height 8pt depth 0pt\pdfendlink}}
\pdfoutline goto struct name{{missing}} name{{reg}} count 0 {{Missing}}
\end"
    );
    let execution = execute(&source);
    assert_eq!(execution.warnings.len(), 2, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("duplicate PDF destination")
            && execution.warnings[0].contains("dup"),
        "{:?}",
        execution.warnings
    );
    assert!(
        execution.warnings[1].contains("structure destination")
            && execution.warnings[1].contains("missing"),
        "{:?}",
        execution.warnings
    );
    let marks = execution.pages[0].pdf_marks();
    assert!(marks.iter().any(|mark| matches!(
        mark,
        ShippedPdfMark::StructureDestination {
            key: PdfDestinationKey::Named(name),
            target: latech_core::PdfStructureDestinationTarget::FirstPage,
            view: PdfDestinationView::Fit,
            ..
        } if name.as_ref() == b"missing"
    )));

    let mut engine = engine(&source);
    let mut job = execute_source(&mut engine).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/SD "), "{text}");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);
    let page1 = pages[0];
    let page2 = pages[1];
    let sd = objects
        .values()
        .find(|body| {
            body.trim_start().starts_with('[') && body.contains(&format!("{page1} 0 R /Fit"))
        })
        .expect("fixed structure destination");
    assert!(sd.starts_with('['), "{sd}");
    // The unresolved structure destination is shared by the link and outline.
    let page2_body = &objects[&page2];
    let annots = page2_body.split_once("/Annots [").unwrap().1;
    let annot = annots[..annots.find(']').unwrap()]
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let sd_id = parse_reference_after(&objects[&annot], "/SD ");
    assert!(objects[&sd_id].contains(&format!("{} 0 R /Fit", pages[0])));
    let outline_root = objects
        .values()
        .find(|body| body.contains("/Type /Outlines"))
        .expect("outline root");
    let first = parse_reference_after(outline_root, "/First ");
    assert_eq!(parse_reference_after(&objects[&first], "/SD "), sd_id);
}

#[test]
fn invalid_structure_destination_targets_and_catalog_actions_fail() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1\n";
    for body in [
        r"\shipout\hbox{\pdfdest struct 0 name{a} fit \vrule width 1pt}",
        r"\shipout\hbox{\pdfdest struct -1 name{a} fit \vrule width 1pt}",
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains("positive PDF object number"), "{error}");
    }

    let missing_target = format!(
        "{} \\shipout\\hbox{{\\pdfdest struct 99 name{{a}} fit \\vrule width 1pt}}\\end",
        base
    );
    let error = render_error_contains(&missing_target, "no emitted source object");
    assert!(error.contains("PDF structure destination"), "{error}");

    let non_struct = format!(
        r"{base}\immediate\pdfobj{{<< /Type /Page /Contents [] >>}}
\shipout\hbox{{\pdfdest struct \the\pdflastobj name{{a}} fit \vrule width 1pt}}\end"
    );
    let error = render_error_contains(&non_struct, "does not describe an emitted /StructElem");
    assert!(error.contains("PDF structure destination"), "{error}");

    let invalid_catalog =
        format!(r#"{base}\pdfcatalog{{/OpenAction << /S /GoTo /D 1 1 R >>}}\end"#);
    let error = execution_error(&invalid_catalog);
    assert!(
        error.contains("/OpenAction") && error.contains("generation zero"),
        "{error}"
    );
}

#[test]
fn catalog_direct_open_action_arrays_and_errors_are_bounded() {
    let source = format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1
\def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\vrule width 1pt height 1pt}}
\pdfcatalog{{/OpenAction [\page\space 0 R /XYZ 12.5 34.25 null]}}
\end"
    );
    let execution = execute(&source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    assert!(matches!(
        execution
            .catalog
            .as_deref()
            .and_then(|catalog| catalog.open_action.as_ref()),
        Some(latech_core::pdf_catalog::OpenAction::PageSource { .. })
    ));
    let mut tex = engine(&source);
    let mut job = execute_source(&mut tex).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert!(text.contains(&format!(
        "/OpenAction [{} 0 R /XYZ 12.5 34.25 null]",
        pages[0]
    )));

    for (action, expected) in [
        (
            r"/OpenAction << /S /GoTo /D [\page\space 0 R /Fit] /SD [99\space 0 R /Fit] >>",
            "no emitted source object",
        ),
        (
            r"/OpenAction << /S /GoTo /D [\page\space 1 R /Fit] >>",
            "generation zero",
        ),
        (
            r"/OpenAction << /S /GoTo /D [\page\space 0 R /Fit] /X 1 >>",
            "unsupported or invalid PDF catalog /OpenAction",
        ),
    ] {
        let invalid = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\vrule width 1pt height 1pt}}
\pdfcatalog{{{action}}}
\end"
        );
        let mut tex = engine(&invalid);
        let failure = match execute_source(&mut tex) {
            Err(error) => error.error.message,
            Ok(mut job) => match job.pages.render(&[], Default::default()) {
                Ok(_) => panic!("expected {expected}"),
                Err(error) => error,
            },
        };
        assert!(failure.contains(expected), "{failure}");
    }
}

#[test]
fn outline_se_attributes_emit_relocated_structure_elements() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=120bp \pdfhorigin=20bp \pdfvorigin=20bp
\def\space{{ }}
{STRUCTURE_OBJECTS}
\pdfobj reserveobjnum \edef\child{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \child {{<< /Type /StructElem /S /Sect /P \elem\space 0 R >>}}
\shipout\hbox{{\pdfdest name{{x}} fit \pdfdest struct \elem name{{sd}} fit
  \vrule width 1pt height 1pt}}
\shipout\hbox{{\vrule width 1pt height 1pt}}
\pdfoutline attr{{/F 2 /C [0.1 0.2 0.3] /SE \elem\space 0 R}} goto name{{x}} count 0 {{SE outline}}
\pdfoutline attr{{/SE \child\space 0 R}} user{{<< /S /URI /URI (https://example.org/se) >>}} count 0 {{SE URI outline}}
\pdfoutline attr{{/F 1 /SE \elem\space 0 R}} goto page 2 {{/FitH 80}} count 1 {{SE parent}}
\pdfoutline attr{{/SE \child\space 0 R}} goto struct name{{sd}} name{{x}} count 0 {{SE nested struct}}
\end"#
    );
    let execution = execute(&source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert_eq!(execution.pages.len(), 2);
    assert_eq!(execution.outlines.len(), 4);
    assert!(
        execution
            .outlines
            .iter()
            .all(|outline| outline.structure_element.is_some())
    );
    assert_eq!(execution.outlines[0].flags, Some(2));
    assert_eq!(execution.outlines[0].color, Some([0.1, 0.2, 0.3]));
    assert!(
        matches!(&execution.outlines[1].target, PdfOutlineTarget::Uri(uri) if uri.uri.as_ref() == b"https://example.org/se")
    );

    let mut tex = engine(&source);
    let mut job = execute_source(&mut tex).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.7"), "{text}");
    let objects = parse_pdf_objects(&pdf);
    let document_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("document structure element");
    let section_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Sect")).then_some(id)
        })
        .expect("section structure element");
    let structure_ids = [document_id, section_id];
    let mut targets = Vec::new();
    for body in objects
        .values()
        .filter(|body| body.contains("/SE ") && body.contains("/Parent "))
    {
        let target = parse_reference_after(body, "/SE ");
        assert!(structure_ids.contains(&target), "{body}");
        targets.push(target);
    }
    assert_eq!(targets.len(), 4);
    assert!(targets.contains(&document_id));
    assert!(targets.contains(&section_id));
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let outline_root = parse_reference_after(catalog, "/Outlines ");
    let first = parse_reference_after(&objects[&outline_root], "/First ");
    let first_body = &objects[&first];
    assert!(first_body.contains("/F 2"), "{first_body}");
    assert!(
        first_body.contains("/C [ 0.1000000000 0.2000000000 0.3000000000 ]"),
        "{first_body}"
    );
    assert_eq!(
        parse_reference_after(first_body, "/SE "),
        document_id,
        "{first_body}"
    );
}

#[test]
fn outline_se_attributes_validate_references_and_version() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
"#;
    let shipout = r#"\shipout\hbox{\pdfdest name{x} fit \vrule width 1pt height 1pt}"#;
    for (attributes, expected) in [
        (
            r"/SE (not a reference)",
            "PDF outline /SE requires an indirect reference or direct dictionary",
        ),
        (
            r"/SE << /Type /Page /S /Document /P 1 0 R >>",
            "PDF outline /SE dictionary requires /Type /StructElem",
        ),
        (
            r"/SE << /Type /StructElem /S () /P 1 0 R >>",
            "PDF outline /SE dictionary requires a nonempty /S role name",
        ),
        (
            r"/SE << /Type /StructElem /S /Document >>",
            "PDF outline /SE dictionary requires a /P reference",
        ),
        (
            r"/SE << /Type /StructElem /S /Document /P 1 1 R >>",
            "PDF outline /SE dictionary /P reference requires generation zero",
        ),
        (
            r"/SE 2 1 R",
            "PDF outline /SE reference requires generation zero",
        ),
        (r"/SE 2 0 R /SE 3 0 R", "duplicate PDF dictionary key"),
    ] {
        let source = format!(
            "{base}{shipout}\n\\pdfoutline attr{{{attributes}}} goto name{{x}} count 0 {{Bad}}\n\\end"
        );
        let error = execution_error(&source);
        assert!(error.contains(expected), "{attributes}: {error}");
    }

    let dangling = format!(
        r"{base}{shipout}
\pdfoutline attr{{/SE 99 0 R}} goto name{{x}} count 0 {{Dangling}}
\end"
    );
    let error = render_error_contains(&dangling, "no emitted source object");
    assert!(
        error.contains("PDF outline /SE reference 99 0 R"),
        "{error}"
    );

    let dangling_direct = format!(
        r"{base}{shipout}
\pdfoutline attr{{/SE << /Type /StructElem /S /Document /P 99 0 R >>}} goto name{{x}} count 0 {{Dangling Direct}}
\end"
    );
    let error = render_error_contains(&dangling_direct, "no emitted source object");
    assert!(error.contains("PDF outline /SE dictionary"), "{error}");

    let non_structure = format!(
        r"{base}\pdfobj reserveobjnum \edef\other{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \other {{<< /Type /Page >>}}
{shipout}
\pdfoutline attr{{/SE \other\space 0 R}} goto name{{x}} count 0 {{Bad}}
\end"
    );
    let error = render_error_contains(&non_structure, "does not describe an emitted /StructElem");
    assert!(error.contains("PDF outline /SE reference"), "{error}");

    let malformed = format!(
        r"{base}\pdfobj reserveobjnum \edef\other{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \other {{<< /Type /StructElem /S /Document >>}}
{shipout}
\pdfoutline attr{{/SE \other\space 0 R}} goto name{{x}} count 0 {{Bad}}
\end"
    );
    let error = render_error_contains(&malformed, "does not describe an emitted /StructElem");
    assert!(error.contains("PDF outline /SE reference"), "{error}");

    let version = |minor: u32| {
        format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion={minor}
\def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\pdfdest name{{x}} fit \vrule width 1pt height 1pt}}
\pdfoutline attr{{/SE \elem\space 0 R}} goto name{{x}} count 0 {{SE}}
\end"
        )
    };
    let low = version(5);
    let error = render_error_contains(&low, "PDF outline /SE requires PDF 1.6");
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.5"),
        "{error}"
    );
    let exact = version(6);
    let mut tex = engine(&exact);
    let mut job = execute_source(&mut tex).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.6"), "{text}");
    assert!(text.contains("/SE "), "{text}");
}

fn render_error_contains(source: &str, expected: &str) -> String {
    let mut engine = engine(source);
    match execute_source(&mut engine) {
        Ok(mut job) => match job.pages.render(&[], Default::default()) {
            Ok(_) => panic!("expected render error"),
            Err(error) => {
                assert!(error.contains(expected), "{error}");
                error
            }
        },
        Err(error) => panic!("unexpected source error: {}", error.error.message),
    }
}

#[test]
fn outline_direct_se_dictionaries_emit_relocated_references() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=7 \pdfpagewidth=300bp \pdfpageheight=120bp \def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\pdfdest name{{x}} fit \vrule width 1pt height 1pt}}
\pdfoutline attr{{/SE << /Type /StructElem /S /Sect /P \root\space 0 R /K [\elem\space 0 R] /T (Direct Section) >>}} goto name{{x}} count 0 {{Direct SE}}
\pdfoutline attr{{/SE \elem\space 0 R}} goto name{{x}} count 0 {{Indirect SE}}
\end"#
    );
    let mut tex = engine(&source);
    let mut job = execute_source(&mut tex).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let objects = parse_pdf_objects(&pdf);
    let root_id = objects
        .iter()
        .find_map(|(&id, body)| (body.contains("/Type /StructTreeRoot")).then_some(id))
        .expect("structure tree root");
    let elem_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("structure element");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let outline_root = parse_reference_after(catalog, "/Outlines ");
    let first = parse_reference_after(&objects[&outline_root], "/First ");
    let second = parse_reference_after(&objects[&first], "/Next ");
    let direct = &objects[&first];
    assert!(
        direct.contains(&format!(
            " /SE << /K [{elem_id} 0 R] /P {root_id} 0 R /S /Sect /T <4469726563742053656374696F6E> /Type /StructElem >>"
        )),
        "{direct}"
    );
    assert_eq!(parse_reference_after(&objects[&second], "/SE "), elem_id);

    let low = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=5 \def\space{{ }}
{STRUCTURE_OBJECTS}
\shipout\hbox{{\pdfdest name{{x}} fit \vrule width 1pt height 1pt}}
\pdfoutline attr{{/SE << /Type /StructElem /S /Sect /P \root\space 0 R >>}} goto name{{x}} count 0 {{Direct}}
\end"#
    );
    let error = render_error_contains(&low, "PDF outline /SE requires PDF 1.6");
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.5"),
        "{error}"
    );
}

#[test]
fn direct_catalog_open_action_accepts_indirect_structure_destination_object() {
    let source = [
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfmajorversion=2 \pdfminorversion=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
"#,
        STRUCTURE_OBJECTS,
        r#"\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \sdest {[\elem\space 0 R /FitH 60]}
\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction << /Type /Action /S /GoTo /D [\page\space 0 R /Fit] /SD \sdest\space 0 R >>}
\end"#,
    ]
    .concat();
    let execution = execute(&source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let Some(latech_core::pdf_catalog::OpenAction::GoToSource {
        has_type: true,
        structure: Some(latech_core::PdfActionStructureDestination::Object(source_object)),
        ..
    }) = execution
        .catalog
        .as_deref()
        .and_then(|catalog| catalog.open_action.as_ref())
    else {
        panic!("expected direct catalog GoTo action with an indirect structure destination");
    };
    assert_ne!(*source_object, 0);

    let mut tex = engine(&source);
    let mut job = execute_source(&mut tex).expect("source execution");
    let pdf = job.pages.render(&[], Default::default()).expect("render");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-2.0"), "{text}");
    let objects = parse_pdf_objects(&pdf);
    assert_eq!(page_ids(&objects).len(), 1);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let open = catalog.split_once("/OpenAction ").expect("open action").1;
    assert!(
        open.starts_with("<< /Type /Action /S /GoTo /D "),
        "{catalog}"
    );
    let sd_id = parse_reference_after(open, "/SD ");
    let sd_body = &objects[&sd_id];
    assert!(sd_body.trim_start().starts_with('['), "{sd_body}");
    assert!(sd_body.contains("/FitH 60"), "{sd_body}");
    let elem_id = parse_reference_after(sd_body, "[");
    assert!(
        objects[&elem_id].contains("/Type /StructElem"),
        "{}",
        objects[&elem_id]
    );
}

#[test]
fn direct_catalog_indirect_structure_destination_validates_object_body() {
    let prefix = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfmajorversion=2 \pdfminorversion=0
\def\space{ }
"#;
    let shipout = r#"\shipout\hbox{\vrule width 1pt height 1pt}"#;
    let action = r#"\pdfcatalog{/OpenAction << /S /GoTo /D [\page\space 0 R /Fit] /SD \sdest\space 0 R >>}\end"#;
    let missing = format!(
        r"{prefix}{STRUCTURE_OBJECTS}{shipout}
\pdfcatalog{{/OpenAction << /S /GoTo /D [\page\space 0 R /Fit] /SD 99 0 R >>}}\end"
    );
    let error = render_error_contains(&missing, "no emitted source PDF object");
    assert!(
        error.contains("PDF structure destination reference 99 0 R"),
        "{error}"
    );

    for (definitions, expected) in [
        (
            r#"\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \sdest {42}
"#,
            "requires an array",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}
\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \sdest {[\other\space 0 R /Fit]}
"#,
            "does not describe an emitted /StructElem",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \sdest {[]}
"#,
            "requires a structure element and view",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \sdest {[\elem\space 0 R /Bogus]}
"#,
            "unsupported PDF opening view /Bogus",
        ),
    ] {
        let source = format!("{prefix}{STRUCTURE_OBJECTS}{definitions}{shipout}{action}");
        let error = render_error_contains(&source, expected);
        assert!(error.contains("/OpenAction /SD"), "{error}");
    }
}
