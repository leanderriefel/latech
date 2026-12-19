use latech_core::{
    PdfActionStep, PdfDestinationKey, PdfLinkTarget, PdfOutline, PdfOutlineTarget, ShippedPage,
    ShippedPdfMark, TexEngine, TexInputMode,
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

fn render(source: &str) -> Vec<u8> {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).expect("source execution");
    job.pages
        .render(&[], Default::default())
        .expect("source PDF rendering")
}

fn render_error(source: &str) -> String {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).expect("source execution");
    job.pages
        .render(&[], Default::default())
        .expect_err("expected render failure")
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
        for window in rest[..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(3)
        {
            if window[1] == "0" && window[2] == "R" {
                collect_pages(objects, window[0].parse().expect("page id"), pages);
            }
        }
    } else {
        pages.push(id);
    }
}

fn links(page: &ShippedPage) -> Vec<&latech_core::PdfLink> {
    page.pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link.as_ref()),
            _ => None,
        })
        .collect()
}

fn annotations(objects: &BTreeMap<u32, String>, page: u32) -> Vec<u32> {
    let body = &objects[&page];
    let Some(rest) = body.split_once("/Annots [").map(|(_, rest)| rest) else {
        return Vec::new();
    };
    let end = rest.find(']').expect("unterminated annotations");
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
}

fn outline_objects(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let Some(root) = objects
        .values()
        .find(|body| body.contains("/Type /Outlines"))
    else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut next = Some(parse_reference_after(root, "/First "));
    while let Some(id) = next {
        result.push(id);
        next = objects[&id]
            .find("/Next ")
            .map(|_| parse_reference_after(&objects[&id], "/Next "));
    }
    result
}

#[test]
fn local_goto_page_links_and_outlines_emit_page_destinations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\edef\pagetwo{\pdfpageref 2}
\shipout\hbox{\pdfdest struct \elem name{sd} fit
  \pdfdest name{named} fit
  \pdfstartlink goto struct name{sd} page 2 {/FitV 40}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/A << /S /GoTo /D [\pagetwo\space 0 R /FitH 75] >>} user{}
    \vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\shipout\hbox{second
  \pdfstartlink goto page 1 {/FitH 100}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /A << /Type /Action /S /GoTo /D (named) >>}
    \vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/Border [0 0 1] /A << /S /GoTo /D (named) >>} user{}
    \vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\shipout\hbox{third
  \pdfstartlink goto page 2 {/XYZ 10 20 null}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink goto page 3 {/FitB}\vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline goto page 2 {/FitH 50} count 0 {Page Two}
\pdfoutline goto page 1 {/XYZ null 100 150} count 0 {Page One}
\pdfoutline goto struct name{sd} page 2 {/Fit} count 0 {Struct Page}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert_eq!(execution.pages.len(), 3);

    let first = links(&execution.pages[0]);
    assert_eq!(first.len(), 2);
    let PdfLinkTarget::GoToPage(destination) = &first[0].target else {
        panic!("expected local page action");
    };
    assert_eq!(destination.index, 1);
    assert_eq!(destination.view.encoded(), b"/FitV 40");
    let sd_key = PdfDestinationKey::Named(b"sd".to_vec().into());
    assert_eq!(first[0].structure.as_ref(), Some(&sd_key));
    assert!(matches!(
        &first[1].target,
        PdfLinkTarget::GoToSourcePage { source, view }
            if *source > 0 && view.encoded() == b"/FitH 75"
    ));

    let second = links(&execution.pages[1]);
    assert_eq!(second.len(), 3);
    let PdfLinkTarget::GoToPage(destination) = &second[0].target else {
        panic!("expected backward local page action");
    };
    assert_eq!(destination.index, 0);
    assert_eq!(destination.view.encoded(), b"/FitH 100");
    assert!(matches!(
        &second[1].target,
        PdfLinkTarget::GoTo(name) if name.as_ref() == b"named"
    ));
    assert!(matches!(
        &second[2].target,
        PdfLinkTarget::GoTo(name) if name.as_ref() == b"named"
    ));
    assert_eq!(second[2].border, Some([0.0, 0.0, 1.0]));

    let third = links(&execution.pages[2]);
    assert_eq!(third.len(), 2);
    let PdfLinkTarget::GoToPage(destination) = &third[0].target else {
        panic!("expected local page action");
    };
    assert_eq!(destination.index, 1);
    assert_eq!(destination.view.encoded(), b"/XYZ 10 20 null");
    let PdfLinkTarget::GoToPage(destination) = &third[1].target else {
        panic!("expected self local page action");
    };
    assert_eq!(destination.index, 2);
    assert_eq!(destination.view.encoded(), b"/FitB");

    assert_eq!(execution.outlines.len(), 3);
    let PdfOutlineTarget::Page(destination) = &execution.outlines[0].target else {
        panic!("expected page outline");
    };
    assert_eq!(destination.index, 1);
    assert_eq!(destination.view.encoded(), b"/FitH 50");
    let PdfOutlineTarget::Page(destination) = &execution.outlines[1].target else {
        panic!("expected page outline");
    };
    assert_eq!(destination.index, 0);
    assert_eq!(destination.view.encoded(), b"/XYZ null 100 150");
    let PdfOutlineTarget::Page(destination) = &execution.outlines[2].target else {
        panic!("expected structure page outline");
    };
    assert_eq!(destination.index, 1);
    assert_eq!(destination.view.encoded(), b"/Fit");
    assert_eq!(execution.outlines[2].structure.as_ref(), Some(&sd_key));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);

    let page_one_annots = annotations(&objects, pages[0]);
    assert_eq!(page_one_annots.len(), 2);
    let first_action = &objects[&page_one_annots[0]];
    assert!(
        first_action.contains(&format!(
            "/A << /S /GoTo /D [{} 0 R /FitV 40] /SD ",
            pages[1]
        )),
        "{first_action}"
    );
    let structure_destination = parse_reference_after(first_action, "/SD ");
    assert!(objects[&structure_destination].contains("/Fit"));
    assert!(
        objects[&page_one_annots[1]]
            .contains(&format!("/A << /S /GoTo /D [{} 0 R /FitH 75] >>", pages[1])),
        "{}",
        objects[&page_one_annots[1]]
    );

    let page_two_annots = annotations(&objects, pages[1]);
    assert_eq!(page_two_annots.len(), 3);
    assert!(
        objects[&page_two_annots[0]].contains(&format!(
            "/A << /S /GoTo /D [{} 0 R /FitH 100] >>",
            pages[0]
        )),
        "{}",
        objects[&page_two_annots[0]]
    );
    for id in &page_two_annots[1..] {
        assert!(
            objects[id].contains("/A << /S /GoTo /D <6E616D6564> >>"),
            "{}",
            objects[id]
        );
    }

    let page_three_annots = annotations(&objects, pages[2]);
    assert_eq!(page_three_annots.len(), 2);
    assert!(
        objects[&page_three_annots[0]].contains(&format!(
            "/A << /S /GoTo /D [{} 0 R /XYZ 10 20 null] >>",
            pages[1]
        )),
        "{}",
        objects[&page_three_annots[0]]
    );
    assert!(
        objects[&page_three_annots[1]]
            .contains(&format!("/A << /S /GoTo /D [{} 0 R /FitB] >>", pages[2])),
        "{}",
        objects[&page_three_annots[1]]
    );

    let outlines = outline_objects(&objects);
    assert_eq!(outlines.len(), 3);
    assert!(
        objects[&outlines[0]]
            .contains(&format!("/A << /S /GoTo /D [{} 0 R /FitH 50] >>", pages[1])),
        "{}",
        objects[&outlines[0]]
    );
    assert!(
        objects[&outlines[1]].contains(&format!(
            "/A << /S /GoTo /D [{} 0 R /XYZ null 100 150] >>",
            pages[0]
        )),
        "{}",
        objects[&outlines[1]]
    );
    assert!(
        objects[&outlines[2]].contains(&format!("/A << /S /GoTo /D [{} 0 R /Fit] /SD ", pages[1])),
        "{}",
        objects[&outlines[2]]
    );
    assert_eq!(
        parse_reference_after(&objects[&outlines[2]], "/SD "),
        structure_destination
    );
}

#[test]
fn direct_goto_named_actions_and_open_action_are_supported() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{\pdfdest name{start} fit \pdfstartlink attr{/A << /Type /Action /S /GoTo /D (start) >>} user{} \vrule width 10pt height 4pt\pdfendlink}
\shipout\hbox{second \vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction << /Type /Action /S /GoTo /D (start) >>}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert!(matches!(
        execution
            .catalog
            .as_deref()
            .and_then(|catalog| catalog.open_action.as_ref()),
        Some(latech_core::pdf_catalog::OpenAction::GoToSource {
            has_type: true,
            destination: latech_core::pdf_catalog::GoToSourceDestination::Named(name),
            structure: None,
            next,
        }) if name.as_ref() == b"start" && next.is_empty()
    ));
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let page_annots = annotations(&objects, pages[0]);
    assert_eq!(page_annots.len(), 1);
    assert!(
        objects[&page_annots[0]].contains("/A << /S /GoTo /D <7374617274> >>"),
        "{}",
        objects[&page_annots[0]]
    );
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains("/OpenAction << /Type /Action /S /GoTo /D <7374617274> >>"),
        "{catalog}"
    );
}

#[test]
fn direct_goto_action_dictionaries_validate_destinations_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\def\\space{ }\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action requires a destination /D",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D () >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /D",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D /start >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /D",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D 1 >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /D",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D [1 0 R] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /D requires a PDF view",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D [0 /Fit] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /D requires a page reference",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D [1 1 R /Fit] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /D page reference requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D [1 0 R /Bogus] >>}\vrule width 1pt\pdfendlink}",
            "unsupported PDF opening view /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D (start) /SD (start) >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /SD",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D (start) /SD [0 /Fit] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /SD requires an indirect reference",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D (start) /SD [1 1 R /Fit] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /SD requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D (start) /SD [] >>}\vrule width 1pt\pdfendlink}",
            "PDF GoTo action /SD requires a structure element and view",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /Type /Annot /S /GoTo /D (start) >>}\vrule width 1pt\pdfendlink}",
            "PDF link action /Type requires /Action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoTo /D (start) /Bogus 1 >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/A << /S /GoTo /D () >>} user{}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoTo action dictionary entry /D",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D () >>}",
            "unsupported or invalid PDF catalog /OpenAction dictionary",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D /start >>}",
            "unsupported or invalid PDF catalog /OpenAction dictionary",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let dangling_page = format!(
        r"{base}\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D [99 0 R /Fit] >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&dangling_page);
    assert!(
        error.contains("PDF GoTo action page reference 99 0 R has no shipped page"),
        "{error}"
    );

    let indirect_goto = format!(
        r"{base}\pdfobj reserveobjnum \edef\actionobj{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \actionobj {{<< /Type /Action /S /GoTo /D (start) >>}}
\shipout\hbox{{\pdfstartlink attr{{/A \actionobj\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
    );
    let error = render_error(&indirect_goto);
    assert!(
        error.contains("PDF action reference") && error.contains("undefined /GoTo destination"),
        "{error}"
    );
}

#[test]
fn local_goto_page_validates_numbers_views_and_newwindow() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink goto page 0 {/Fit}\vrule width 1pt\pdfendlink}",
            "PDF page destination must be positive",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page -1 {/Fit}\vrule width 1pt\pdfendlink}",
            "PDF page destination must be positive",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/Bogus}\vrule width 1pt\pdfendlink}",
            "PDF page destination: unsupported PDF opening view /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {}\vrule width 1pt\pdfendlink}",
            "PDF page destination",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/Fit} newwindow\vrule width 1pt\pdfendlink}",
            "newwindow options require a file action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/Fit} nonewwindow\vrule width 1pt\pdfendlink}",
            "newwindow options require a file action",
        ),
        (
            r"\pdfoutline goto page 0 {/Fit} count 0 {Bad}",
            "PDF page destination must be positive",
        ),
        (
            r"\pdfoutline goto page 1 {/Bogus} count 0 {Bad}",
            "PDF page destination: unsupported PDF opening view /Bogus",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
}

#[test]
fn missing_local_goto_pages_warn_once_and_use_first_page_fit() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\shipout\hbox{one
  \pdfstartlink goto page 9 {/FitH 100}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/A << /S /GoTo /D (absent) >>} user{}
    \vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\shipout\hbox{two \vrule width 1pt height 1pt}
\pdfoutline goto page 9 {/XYZ 10 20 null} count 0 {Missing}
\pdfoutline goto page 9 {/Fit} count 0 {Missing Two}
\end"#;
    let execution = execute(source);
    assert_eq!(execution.warnings.len(), 2, "{:?}", execution.warnings);
    assert!(
        execution.warnings[0].contains("Page 9 has been referenced but does not exist!"),
        "{:?}",
        execution.warnings
    );
    assert!(
        execution.warnings[1].contains("PDF destination \"absent\"")
            && execution.warnings[1].contains("replaced by a fixed one"),
        "{:?}",
        execution.warnings
    );

    let first_links = links(&execution.pages[0]);
    assert_eq!(first_links.len(), 2);
    let PdfLinkTarget::GoToPage(destination) = &first_links[0].target else {
        panic!("expected local page target");
    };
    assert_eq!(destination.index, 8);
    assert_eq!(destination.view.encoded(), b"/FitH 100");
    assert!(matches!(
        &first_links[1].target,
        PdfLinkTarget::GoTo(name) if name.as_ref() == b"absent"
    ));
    assert_eq!(execution.outlines.len(), 2);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Page(destination)
            if destination.index == 8 && destination.view.encoded() == b"/XYZ 10 20 null"
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);
    let expected = format!("/A << /S /GoTo /D [{} 0 R /Fit] >>", pages[0]);
    let page_annots = annotations(&objects, pages[0]);
    assert_eq!(page_annots.len(), 2);
    assert!(
        objects[&page_annots[0]].contains(&expected),
        "{}",
        objects[&page_annots[0]]
    );
    assert!(
        objects[&page_annots[1]].contains("/A << /S /GoTo /D <616273656E74> >>"),
        "{}",
        objects[&page_annots[1]]
    );
    let names = objects
        .values()
        .find(|body| body.contains("/Names ["))
        .expect("named destination tree");
    assert!(names.contains("<616273656E74>"), "{names}");
    let outlines = outline_objects(&objects);
    assert_eq!(outlines.len(), 2);
    for id in outlines {
        assert!(objects[&id].contains(&expected), "{}", objects[&id]);
    }
}

#[test]
fn direct_goto_actions_accept_inline_and_indirect_structure_destinations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\edef\pageone{\pdfpageref 1}
\immediate\pdfobj useobjnum \sdest {[\elem\space 0 R /FitH 60]}
\shipout\hbox{\pdfdest name{here} fit
  \pdfstartlink attr{/Border [0 0 1] /A << /S /GoTo /D (here) /SD [\elem\space 0 R /XYZ 10 20 null] >>} user{}
    \vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /A << /Type /Action /S /GoTo /D [\pageone\space 0 R /Fit] /SD \sdest\space 0 R >>}
    \vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline user{<< /S /GoTo /D (here) /SD [\elem\space 0 R /FitV 30] >>} count 0 {Struct Outline}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let first = links(&execution.pages[0]);
    assert_eq!(first.len(), 2);
    assert!(matches!(
        &first[0].target,
        PdfLinkTarget::GoTo(name) if name.as_ref() == b"here"
    ));
    assert!(matches!(
        first[0].action_structure,
        Some(latech_core::PdfActionStructureDestination::Inline { .. })
    ));
    assert!(matches!(
        &first[1].target,
        PdfLinkTarget::GoToSourcePage { view, .. } if view.encoded() == b"/Fit"
    ));
    assert!(matches!(
        first[1].action_structure,
        Some(latech_core::PdfActionStructureDestination::Object(_))
    ));
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Named(name) if name.as_ref() == b"here"
    ));
    assert!(matches!(
        execution.outlines[0].action_structure,
        Some(latech_core::PdfActionStructureDestination::Inline { .. })
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 1);
    let page_annots = annotations(&objects, pages[0]);
    assert_eq!(page_annots.len(), 2);
    let first_action = &objects[&page_annots[0]];
    assert!(
        first_action.contains("/A << /S /GoTo /D <68657265> /SD ["),
        "{first_action}"
    );
    let elem_id = parse_reference_after(first_action, "/SD [");
    let elem_body = &objects[&elem_id];
    assert!(elem_body.contains("/Type /StructElem"), "{elem_body}");
    assert!(
        first_action.contains(&format!("/SD [{elem_id} 0 R /XYZ 10 20 null] >>")),
        "{first_action}"
    );
    let second_action = &objects[&page_annots[1]];
    assert!(
        second_action.contains(&format!("/A << /S /GoTo /D [{} 0 R /Fit] /SD ", pages[0])),
        "{second_action}"
    );
    let sdest_id = parse_reference_after(second_action, "/SD ");
    assert!(
        objects[&sdest_id].contains(&format!("[{elem_id} 0 R /FitH 60]")),
        "{}",
        objects[&sdest_id]
    );
    let outlines = outline_objects(&objects);
    assert_eq!(outlines.len(), 1);
    let outline = &objects[&outlines[0]];
    assert!(
        outline.contains(&format!(
            "/A << /S /GoTo /D <68657265> /SD [{elem_id} 0 R /FitV 30] >>"
        )),
        "{outline}"
    );
}

#[test]
fn direct_goto_structure_destinations_validate_referenced_objects() {
    let base = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\shipout\hbox{\pdfdest name{here} fit \vrule width 1pt height 1pt}
";
    let dangling = format!(
        r"{base}\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD [99 0 R /Fit] >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&dangling);
    assert!(
        error.contains("PDF structure destination reference 99 0 R")
            && error.contains("no emitted source object"),
        "{error}"
    );

    let non_structure = format!(
        r"{base}\pdfobj reserveobjnum \edef\other{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \other {{42}}
\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD [\other\space 0 R /Fit] >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&non_structure);
    assert!(
        error.contains("PDF structure destination reference")
            && error.contains("does not describe an emitted /StructElem"),
        "{error}"
    );

    let bad_object = format!(
        r"{base}\pdfobj reserveobjnum \edef\sdest{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \sdest {{42}}
\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD \sdest\space 0 R >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&bad_object);
    assert!(
        error.contains("PDF structure destination reference")
            && error.contains("requires an array"),
        "{error}"
    );

    let dangling_object = format!(
        r"{base}\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD 99 0 R >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&dangling_object);
    assert!(
        error.contains("PDF structure destination reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );

    let non_structure_object = format!(
        r"{base}\pdfobj reserveobjnum \edef\other{{\the\pdflastobj}}
\pdfobj reserveobjnum \edef\sdest{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \other {{42}}
\immediate\pdfobj useobjnum \sdest {{[\other\space 0 R /Fit]}}
\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD \sdest\space 0 R >>}} user{{}}\vrule width 1pt\pdfendlink}}\end"
    );
    let error = render_error(&non_structure_object);
    assert!(
        error.contains("PDF structure destination reference")
            && error.contains("does not describe an emitted /StructElem"),
        "{error}"
    );
}

#[test]
fn chained_next_actions_preserve_local_goto_structure_and_outline_forms() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\edef\pageone{\pdfpageref 1}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\shipout\hbox{\pdfdest name{next} fit
  \pdfdest struct \elem name{sd} fit
  \pdfstartlink attr{/A << /S /URI /URI (https://example.com/) /Next [<< /S /GoTo /D (next) >> << /S /GoTo /D [\pageone\space 0 R /Fit] /SD [\elem\space 0 R /FitH 70] >>] >>} user{}
    \vrule width 20pt height 8pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline user{<< /S /GoTo /D (next) /Next << /S /Named /N /Find >> >>} count 0 {Chained outline}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let first = links(&execution.pages[0]);
    assert_eq!(first.len(), 1);
    assert!(matches!(
        &first[0].target,
        PdfLinkTarget::Uri(uri) if uri.uri.as_ref() == b"https://example.com/"
    ));
    assert_eq!(first[0].action_next.len(), 2);
    let PdfActionStep::Inline(named_goto) = &first[0].action_next[0] else {
        panic!("expected inline GoTo");
    };
    assert!(matches!(&named_goto.target, PdfLinkTarget::GoTo(name) if name.as_ref() == b"next"));
    let PdfActionStep::Inline(page_goto) = &first[0].action_next[1] else {
        panic!("expected inline page GoTo");
    };
    assert!(matches!(
        &page_goto.target,
        PdfLinkTarget::GoToSourcePage { view, .. } if view.encoded() == b"/Fit"
    ));
    assert!(matches!(
        page_goto.structure,
        Some(latech_core::PdfActionStructureDestination::Inline { .. })
    ));
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Named(name) if name.as_ref() == b"next"
    ));
    assert_eq!(execution.outlines[0].action_next.len(), 1);
    let PdfActionStep::Inline(find) = &execution.outlines[0].action_next[0] else {
        panic!("expected inline named outline action");
    };
    assert!(matches!(find.target, PdfLinkTarget::Viewer(_)));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let elem_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /StructElem").then_some(id))
        .expect("structure element");
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains(&format!(
            "/A << /S /URI /URI <68747470733A2F2F6578616D706C652E636F6D2F> /Next [<< /S /GoTo /D <6E657874> >> << /S /GoTo /D [{} 0 R /Fit] /SD [{} 0 R /FitH 70] >>] >>",
            pages[0], elem_id
        )),
        "{text}"
    );
    let outline = objects
        .values()
        .find(|body| body.contains("/Title <436861696E6564206F75746C696E65>"))
        .expect("chained outline item");
    assert!(
        outline.contains("/A << /S /GoTo /D <6E657874> /Next << /S /Named /N /Find >> >>"),
        "{outline}"
    );
}

#[test]
fn catalog_keyword_open_actions_emit_indirect_goto_objects() {
    for (action, expected_header) in [
        (r"\pdfcatalog{} openaction goto page 2 {/FitH 100}", "Page"),
        (r"\pdfcatalog{} openaction goto name{start}", "Named"),
        (r"\pdfcatalog{} openaction goto num 7", "Numeric"),
    ] {
        let source = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\shipout\hbox{{\pdfdest name{{start}} fit \pdfdest num 7 fit \vrule width 1pt height 1pt}}
\shipout\hbox{{second \vrule width 1pt height 1pt}}
{action}
\end"#
        );
        let execution = execute(&source);
        assert!(
            execution.warnings.is_empty(),
            "unexpected warnings: {:?}",
            execution.warnings
        );
        match expected_header {
            "Page" => assert!(matches!(
                execution
                    .catalog
                    .as_deref()
                    .and_then(|c| c.open_action.as_ref()),
                Some(latech_core::pdf_catalog::OpenAction::Page { index: 1, .. })
            )),
            "Named" => assert!(matches!(
                execution.catalog.as_deref().and_then(|c| c.open_action.as_ref()),
                Some(latech_core::pdf_catalog::OpenAction::Named(name))
                    if name.as_ref() == b"start"
            )),
            "Numeric" => assert!(matches!(
                execution
                    .catalog
                    .as_deref()
                    .and_then(|c| c.open_action.as_ref()),
                Some(latech_core::pdf_catalog::OpenAction::Numeric(7))
            )),
            _ => unreachable!(),
        }
        let pdf = render(&source);
        let objects = parse_pdf_objects(&pdf);
        let pages = page_ids(&objects);
        let catalog = objects
            .values()
            .find(|body| body.contains("/Type /Catalog"))
            .expect("catalog");
        assert!(catalog.contains("/OpenAction "), "{catalog}");
        assert!(!catalog.contains("/OpenAction <<"), "{catalog}");
        let action_id = parse_reference_after(catalog, "/OpenAction ");
        let action = &objects[&action_id];
        assert!(action.starts_with("<< /S /GoTo /D "), "{action}");
        assert!(!action.contains("/Type /Action"), "{action}");
        match expected_header {
            "Page" => assert!(
                action.contains(&format!("/D [{} 0 R /FitH 100] >>", pages[1])),
                "{action}"
            ),
            "Named" => assert!(action.contains("/D <7374617274> >>"), "{action}"),
            "Numeric" => {
                assert!(action.contains(" 0 R >>"), "{action}");
                assert!(!action.contains("/D ["), "{action}");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn catalog_open_action_indirect_actions_and_destination_objects_are_relocated() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\pageone{\pdfpageref 1}
\pdfobj reserveobjnum \edef\dest{\the\pdflastobj}
\pdfobj reserveobjnum \edef\destname{\the\pdflastobj}
\pdfobj reserveobjnum \edef\nextobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\immediate\pdfobj useobjnum \dest {[\pageone\space 0 R /FitH 50]}
\immediate\pdfobj useobjnum \destname {(here)}
\immediate\pdfobj useobjnum \nextobj {<< /S /URI /URI (https://example.org/next) >>}
\immediate\pdfobj useobjnum \act {<< /Type /Action /S /GoTo /D \dest\space 0 R /Next [<< /S /Named /N /Find >> \nextobj\space 0 R] >>}
\shipout\hbox{\pdfdest name{here} fit
  \pdfstartlink user{/Subtype/Link /A << /S /GoTo /D \dest\space 0 R >>}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype/Link /A << /S /GoTo /D \destname\space 0 R >>}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype/Link /A \act\space 0 R}\vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction \act\space 0 R}
\pdfoutline user{<< /S /GoTo /D \destname\space 0 R >>} count 0 {Dest object outline}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert!(matches!(
        execution
            .catalog
            .as_deref()
            .and_then(|catalog| catalog.open_action.as_ref()),
        Some(latech_core::pdf_catalog::OpenAction::ActionObject(_))
    ));
    let first = links(&execution.pages[0]);
    assert_eq!(first.len(), 3);
    assert!(matches!(
        first[0].target,
        PdfLinkTarget::GoToDestinationObject(_)
    ));
    assert!(matches!(
        first[1].target,
        PdfLinkTarget::GoToDestinationObject(_)
    ));
    assert!(matches!(first[2].target, PdfLinkTarget::ActionObject(_)));
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        execution.outlines[0].target,
        PdfOutlineTarget::GoToDestinationObject(_)
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 3);

    let first_action = &objects[&annotations[0]];
    let dest_id = parse_reference_after(first_action, "/D ");
    assert!(objects[&dest_id].contains(&format!("[{} 0 R /FitH 50]", pages[0])));
    assert!(
        first_action.contains(&format!("/A << /S /GoTo /D {dest_id} 0 R >>")),
        "{first_action}"
    );

    let second_action = &objects[&annotations[1]];
    let destname_id = parse_reference_after(second_action, "/D ");
    assert!(
        objects[&destname_id].contains("<68657265>"),
        "{}",
        objects[&destname_id]
    );
    assert!(
        second_action.contains(&format!("/A << /S /GoTo /D {destname_id} 0 R >>")),
        "{second_action}"
    );

    let act_id = parse_reference_after(&objects[&annotations[2]], " /A ");
    let act_body = &objects[&act_id];
    assert!(
        act_body.contains(&format!(
            "/D {dest_id} 0 R /Next [<< /N /Find /S /Named >> "
        )),
        "{act_body}"
    );
    assert!(act_body.contains("/S /GoTo /Type /Action"), "{act_body}");
    let next_id = parse_reference_after(act_body, "/Next [<< /N /Find /S /Named >> ");
    assert!(
        objects[&next_id]
            .contains("/S /URI /URI <68747470733A2F2F6578616D706C652E6F72672F6E657874>"),
        "{}",
        objects[&next_id]
    );
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains(&format!("/OpenAction {act_id} 0 R")),
        "{catalog}"
    );
    let outlines = outline_objects(&objects);
    assert_eq!(outlines.len(), 1);
    assert!(
        objects[&outlines[0]].contains(&format!("/A << /S /GoTo /D {destname_id} 0 R >>")),
        "{}",
        objects[&outlines[0]]
    );
}

#[test]
fn catalog_direct_open_action_accepts_next_chains_and_destination_references() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\pageone{\pdfpageref 1}
\pdfobj reserveobjnum \edef\dest{\the\pdflastobj}
\pdfobj reserveobjnum \edef\nextobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \dest {[\pageone\space 0 R /Fit]}
\immediate\pdfobj useobjnum \nextobj {<< /S /URI /URI (https://example.org/next) >>}
\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction << /Type /Action /S /GoTo /D \dest\space 0 R /Next [<< /S /Named /N /Find >> \nextobj\space 0 R] >>}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let Some(latech_core::pdf_catalog::OpenAction::GoToSource {
        has_type: true,
        destination: latech_core::pdf_catalog::GoToSourceDestination::Object(_),
        structure: None,
        next,
    }) = execution
        .catalog
        .as_deref()
        .and_then(|catalog| catalog.open_action.as_ref())
    else {
        panic!("expected direct GoTo source action with a destination object and next chain");
    };
    assert_eq!(next.len(), 2);
    let PdfActionStep::Inline(find) = &next[0] else {
        panic!("expected inline next action");
    };
    assert!(matches!(find.target, PdfLinkTarget::Viewer(_)));
    assert!(matches!(next[1], PdfActionStep::Object(_)));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let open = catalog.split_once("/OpenAction ").expect("open action").1;
    assert!(open.starts_with("<<"), "{catalog}");
    let dest_id = parse_reference_after(open, "/D ");
    assert!(objects[&dest_id].contains(&format!("[{} 0 R /Fit]", pages[0])));
    let next_id = parse_reference_after(open, "/Next [<< /S /Named /N /Find >> ");
    assert!(
        objects[&next_id]
            .contains("/S /URI /URI <68747470733A2F2F6578616D706C652E6F72672F6E657874>"),
        "{}",
        objects[&next_id]
    );
    assert!(
        open.contains(&format!(
            "/S /GoTo /D {dest_id} 0 R /Next [<< /S /Named /N /Find >> {next_id} 0 R] >>"
        )),
        "{open}"
    );
}

#[test]
fn direct_open_action_accepts_non_goto_action_dictionaries() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\jsobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \jsobj {(open.action)}
\shipout\hbox{\vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction << /Type /Action /S /JavaScript /JS \jsobj\space 0 R /Next [<< /S /URI /URI (https://example.org/next) /IsMap true >> << /S /Named /N /Find >>] >>}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let Some(latech_core::pdf_catalog::OpenAction::Action {
        has_type: true,
        action,
    }) = execution
        .catalog
        .as_deref()
        .and_then(|catalog| catalog.open_action.as_ref())
    else {
        panic!("expected a direct JavaScript opening action");
    };
    assert!(matches!(
        action.target,
        PdfLinkTarget::JavaScript(latech_core::PdfJavaScriptAction {
            script: latech_core::PdfJavaScriptSource::Object(_)
        })
    ));
    assert_eq!(action.next.len(), 2);

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let script_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("open.action")
                || body.contains("6F70656E2E616374696F6E")
                || body.contains("6f70656e2e616374696f6e"))
            .then_some(id)
        })
        .expect("JavaScript string object");
    assert!(
        catalog.contains(&format!(
            "/OpenAction << /Type /Action /S /JavaScript /JS {script_id} 0 R /Next [<< /S /URI /URI <68747470733A2F2F6578616D706C652E6F72672F6E657874> /IsMap true >> << /S /Named /N /Find >>] >>"
        )),
        "{catalog}"
    );

    for (action, expected) in [
        (
            r#"<< /S /Launch /F (readme.txt) /NewWindow true /Win << /F (readme.txt) /P (-open) /O /Print >> >>"#,
            "/OpenAction << /S /Launch /F <726561646D652E747874> /NewWindow true /Win << /F <726561646D652E747874> /P <2D6F70656E> /O /Print >> >>",
        ),
        (
            r#"<< /S /GoToR /F (other.pdf) /D [0 /Fit] /NewWindow false >>"#,
            "/OpenAction << /F <6F746865722E706466> /NewWindow false /S /GoToR /D [0 /Fit] >>",
        ),
        (
            r#"<< /S /Named /N /GoForward >>"#,
            "/OpenAction << /S /Named /N /GoForward >>",
        ),
        (
            r#"<< /S /SubmitForm /F << /FS /URL /F (https://example.com/submit) >> /Flags 256 >>"#,
            "/OpenAction << /S /SubmitForm /F << /FS /URL /F <68747470733A2F2F6578616D706C652E636F6D2F7375626D6974> >> /Flags 256 >>",
        ),
    ] {
        let document = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{{\vrule width 1pt height 1pt}}
\pdfcatalog{{/OpenAction {action}}}
\end"#
        );
        let pdf = render(&document);
        let objects = parse_pdf_objects(&pdf);
        let catalog = objects
            .values()
            .find(|body| body.contains("/Type /Catalog"))
            .expect("catalog");
        assert!(catalog.contains(expected), "{action}: {catalog}");
    }
}

#[test]
fn direct_open_action_relocates_form_field_references() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (field)}%
  \xdef\fieldref{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog{/OpenAction << /S /ResetForm /Fields [\fieldref\space 0 R] /Flags 1 >>}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let Some(latech_core::pdf_catalog::OpenAction::Action { action, .. }) = execution
        .catalog
        .as_deref()
        .and_then(|catalog| catalog.open_action.as_ref())
    else {
        panic!("expected a direct ResetForm opening action");
    };
    assert!(matches!(
        &action.target,
        PdfLinkTarget::ResetForm(action) if action.fields.len() == 1 && action.flags == Some(1)
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let page_annotations = annotations(&objects, pages[0]);
    assert_eq!(page_annotations.len(), 1, "{objects:?}");
    let field = page_annotations[0];
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains(&format!(
            "/OpenAction << /S /ResetForm /Fields [ {field} 0 R] /Flags 1 >>"
        )),
        "{catalog}"
    );
}

#[test]
fn direct_open_action_validates_non_goto_actions_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\def\\space{ }\n";
    for (action, expected) in [
        (
            r"\pdfcatalog{/OpenAction << /S /Sound /Sound (bell) >>}",
            "PDF catalog /OpenAction: unsupported PDF link action",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /URI /URI (ftp://example.org) >>}",
            "PDF catalog /OpenAction: PDF link URI must be an ASCII http, https, or mailto URI",
        ),
        (
            r"\pdfcatalog{/OpenAction << /Type /Annot /S /URI /URI (https://example.org) >>}",
            "PDF catalog /OpenAction: PDF link action /Type requires /Action",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /ResetForm /Fields [(x)] >>}",
            "/Fields entries require indirect field references",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /SetOCGState /State [/ON] >>}",
            "sequence requires at least one OCG reference",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /SubmitForm /F (https://example.com) >>}",
            "requires a URL file specification dictionary or indirect reference",
        ),
        (
            r#"\pdfcatalog{/OpenAction << /S /URI /URI (https://example.org) >>}\pdfcatalog{/OpenAction << /S /URI /URI (https://example.org) >>}"#,
            "duplicate PDF catalog /OpenAction",
        ),
    ] {
        let source = format!("{base}{action}\n\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{action}: {error}");
    }

    let shipout = "\\shipout\\hbox{\\vrule width 1pt height 1pt}\n";
    for (action, expected) in [
        (
            r"\pdfcatalog{/OpenAction << /S /JavaScript /JS 99 0 R >>}",
            "PDF JavaScript object reference 99 0 R",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoToR /F 99 0 R /D [0 /Fit] >>}",
            "PDF FileSpec reference 99 0 R",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /SetOCGState /State [/ON 99 0 R] >>}",
            "PDF OCG object reference 99 0 R",
        ),
    ] {
        let source = format!("{base}{shipout}{action}\n\\end");
        let error = render_error(&source);
        assert!(error.contains(expected), "{action}: {error}");
    }
}

#[test]
fn catalog_open_action_objects_validate_references_destinations_and_cycles() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\def\\space{ }\n";
    let execution_cases = [
        (r"\pdfcatalog{/OpenAction 1 1 R}", "generation zero"),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D 1 1 R >>}",
            "generation zero",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D (start) /Next [] >>}",
            "PDF action /Next array must contain",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D (start) /SD [1 1 R /Fit] >>}",
            "generation zero",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D (start) /SD 1 1 R >>}",
            "generation zero",
        ),
    ];
    for (body, expected) in execution_cases {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let rendered_cases = [
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{42}
\pdfcatalog{/OpenAction \the\pdflastobj\space 0 R}",
            "requires a dictionary",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{<< /S /Sound /Sound (bell) >>}
\pdfcatalog{/OpenAction \the\pdflastobj\space 0 R}",
            "unsupported PDF link action",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{<< /S /GoTo /D (missing) >>}
\pdfcatalog{/OpenAction \the\pdflastobj\space 0 R}",
            "undefined /GoTo destination",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{42}
\pdfcatalog{/OpenAction << /S /GoTo /D \the\pdflastobj\space 0 R >>}",
            "PDF destination reference",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{(missing)}
\pdfcatalog{/OpenAction << /S /GoTo /D \the\pdflastobj\space 0 R >>}",
            "undefined /GoTo destination",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\immediate\pdfobj{42}
\edef\other{\the\pdflastobj}
\immediate\pdfobj{[\other\space 0 R /Fit]}
\pdfcatalog{/OpenAction << /S /GoTo /D \the\pdflastobj\space 0 R >>}",
            "no shipped page",
        ),
        (
            r"\shipout\hbox{\pdfdest name{start} fit \vrule width 1pt}
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\immediate\pdfobj useobjnum \act {<< /S /GoTo /D (start) /Next \act\space 0 R >>}
\pdfcatalog{/OpenAction \act\space 0 R}",
            "action chain contains a cycle",
        ),
    ];
    for (body, expected) in rendered_cases {
        let source = format!("{base}{body}\\end");
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let missing_ref =
        format!(r"{base}\shipout\hbox{{\vrule width 1pt}}\pdfcatalog{{/OpenAction 2 0 R}}\end");
    let error = render_error(&missing_ref);
    assert!(
        error.contains("PDF reference 2 0 R") || error.contains("2 0 R"),
        "{error}"
    );
}

#[test]
fn hyperref_bare_opening_views_are_preserved() {
    for view in [
        "/Fit", "/FitB", "/FitH", "/FitV", "/FitBH", "/FitBV", "/XYZ", "/FitR",
    ] {
        let source = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{{ }}
\edef\pageone{{\pdfpageref 1}}
\shipout\hbox{{\pdfdest name{{start}} fit
  \pdfstartlink goto page 1 {{{view}}}\vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}}
\pdfoutline goto page 1 {{{view}}} count 0 {{Bare view}}
\pdfcatalog{{/OpenAction << /Type /Action /S /GoTo /D [\pageone\space 0 R {view}] >>}}
\end"#
        );
        let execution = execute(&source);
        assert!(
            execution.warnings.is_empty(),
            "{view}: {:?}",
            execution.warnings
        );
        let Some(latech_core::pdf_catalog::OpenAction::GoToSource {
            has_type: true,
            destination:
                latech_core::pdf_catalog::GoToSourceDestination::PageSource {
                    view: catalog_view, ..
                },
            structure: None,
            ..
        }) = execution
            .catalog
            .as_deref()
            .and_then(|catalog| catalog.open_action.as_ref())
        else {
            panic!("expected direct catalog GoTo action for {view}");
        };
        assert_eq!(catalog_view.encoded(), view.as_bytes(), "{view}");
        let page_links = links(&execution.pages[0]);
        assert_eq!(page_links.len(), 1, "{view}");
        assert!(
            matches!(
                &page_links[0].target,
                PdfLinkTarget::GoToPage(destination)
                    if destination.view.encoded() == view.as_bytes()
            ),
            "{view}: {:?}",
            page_links[0].target
        );
        assert_eq!(execution.outlines.len(), 1, "{view}");
        assert!(
            matches!(
                &execution.outlines[0].target,
                PdfOutlineTarget::Page(destination)
                    if destination.view.encoded() == view.as_bytes()
            ),
            "{view}: {:?}",
            execution.outlines[0].target
        );

        let pdf = render(&source);
        let objects = parse_pdf_objects(&pdf);
        let pages = page_ids(&objects);
        let page = pages[0];
        let catalog = objects
            .values()
            .find(|body| body.contains("/Type /Catalog"))
            .expect("catalog");
        assert!(
            catalog.contains(&format!(
                "/OpenAction << /Type /Action /S /GoTo /D [{page} 0 R {view}] >>"
            )),
            "{view}: {catalog}"
        );
        let annots = annotations(&objects, page);
        assert_eq!(annots.len(), 1, "{view}");
        assert!(
            objects[&annots[0]].contains(&format!("/A << /S /GoTo /D [{page} 0 R {view}] >>")),
            "{view}: {}",
            objects[&annots[0]]
        );
        let outlines = outline_objects(&objects);
        assert_eq!(outlines.len(), 1, "{view}");
        assert!(
            objects[&outlines[0]].contains(&format!("/A << /S /GoTo /D [{page} 0 R {view}] >>")),
            "{view}: {}",
            objects[&outlines[0]]
        );
    }
}

#[test]
fn keyword_open_action_emits_indirect_bare_opening_view() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\shipout\hbox{\vrule width 1pt height 1pt}
\pdfcatalog{} openaction goto page 1 {/FitH}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let Some(latech_core::pdf_catalog::OpenAction::Page { index: 0, view }) = execution
        .catalog
        .as_deref()
        .and_then(|catalog| catalog.open_action.as_ref())
    else {
        panic!("expected page opening action");
    };
    assert_eq!(view.encoded(), b"/FitH");

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(!catalog.contains("/OpenAction <<"), "{catalog}");
    let action_id = parse_reference_after(catalog, "/OpenAction ");
    assert!(
        objects[&action_id].contains(&format!("/D [{} 0 R /FitH] >>", pages[0])),
        "{}",
        objects[&action_id]
    );
}

#[test]
fn partial_opening_views_are_rejected() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1\n";
    for (body, expected) in [
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D [1 0 R /XYZ 10] >>}",
            "wrong number of view operands",
        ),
        (
            r"\pdfcatalog{/OpenAction << /S /GoTo /D [1 0 R /FitH 10 20] >>}",
            "wrong number of view operands",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/XYZ 10}\vrule width 1pt\pdfendlink}",
            "wrong number of operands",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/FitH 10 20}\vrule width 1pt\pdfendlink}",
            "unexpected text after PDF opening view",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
}
