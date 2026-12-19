use latech_core::{ShippedPdfMark, TexEngine, TexInputMode};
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

fn render_error(source: &str) -> String {
    let mut engine = engine(source);
    let mut job = match execute_source(&mut engine) {
        Ok(job) => job,
        Err(error) => return error.error.message,
    };
    job.pages
        .render(&[], Default::default())
        .expect_err("expected PDF generation to fail")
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
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let threads = parse_reference_after(catalog, "/Threads ");
    parse_ref_list(&objects[&threads])
}

fn parse_rect(body: &str) -> [f64; 4] {
    let rest = body
        .split_once("/R [")
        .unwrap_or_else(|| panic!("missing /R in {body}"))
        .1;
    let end = rest.find(']').expect("unterminated /R");
    let values: Vec<_> = rest[..end]
        .split_whitespace()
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

#[test]
fn pdfthread_emits_beads_threads_margins_and_attributes() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp \def\space{ }
\pdfthreadmargin=2bp
\pdfobj reserveobjnum \edef\attrref{\the\pdflastobj}
\immediate\pdfobj useobjnum \attrref {<< /Kind (attr) >>}
\shipout\hbox{\pdfthread width 20bp height 10bp depth 0bp name{alpha}\vrule width 1pt height 1pt}
\shipout\vbox{\pdfthread width 30bp height 8bp depth 2bp attr{/I << /Title (Custom) >> /X \attrref\space 0 R} name{alpha}\pdfthread width 10bp height 5bp depth 0bp name{beta}\vrule width 1pt height 1pt}
\end"#;
    let execution = execute(source);
    let marks: Vec<_> = execution
        .pages
        .pages()
        .iter()
        .map(|page| {
            page.pdf_marks()
                .iter()
                .filter(|mark| matches!(mark, ShippedPdfMark::Thread { .. }))
                .count()
        })
        .collect();
    assert_eq!(marks, [1, 2]);

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);

    assert_eq!(page_beads(&objects, pages[0]).len(), 1);
    let page2_beads = page_beads(&objects, pages[1]);
    assert_eq!(page2_beads.len(), 2);

    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 2);
    let alpha = threads[1];
    let beta = threads[0];
    let alpha_body = &objects[&alpha];
    assert!(
        alpha_body.contains(&format!("/Title {}", pdf_hex(b"Custom"))),
        "{alpha_body}"
    );
    let attr_object = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Kind {}", pdf_hex(b"attr")))
                .then_some(id)
        })
        .expect("attribute reference object");
    assert!(
        alpha_body.contains(&format!("/X {attr_object} 0 R")),
        "{alpha_body}"
    );
    assert!(!alpha_body.contains(&pdf_hex(b"alpha")), "{alpha_body}");
    let beta_body = &objects[&beta];
    assert!(
        beta_body.contains(&format!("/I << /Title {} >>", pdf_hex(b"beta"))),
        "{beta_body}"
    );

    let first = page_beads(&objects, pages[0])[0];
    let second = page2_beads[0];
    let beta_bead = page2_beads[1];
    assert_eq!(parse_reference_after(alpha_body, "/F "), first);
    assert_eq!(parse_reference_after(beta_body, "/F "), beta_bead);

    let first_body = &objects[&first];
    assert_eq!(parse_reference_after(first_body, "/T "), alpha);
    assert_eq!(parse_reference_after(first_body, "/V "), second);
    assert_eq!(parse_reference_after(first_body, "/N "), second);
    assert_eq!(parse_reference_after(first_body, "/P "), pages[0]);
    assert_rect_close(
        parse_rect(first_body),
        [70.0, 25.004, 94.0, 39.004],
        "first alpha bead",
    );

    let second_body = &objects[&second];
    assert_eq!(parse_reference_after(second_body, "/T "), alpha);
    assert_eq!(parse_reference_after(second_body, "/V "), first);
    assert_eq!(parse_reference_after(second_body, "/N "), first);
    assert_eq!(parse_reference_after(second_body, "/P "), pages[1]);
    let rect = parse_rect(second_body);
    assert!((rect[2] - rect[0] - 34.0).abs() < 0.05, "{rect:?}");
    assert!((rect[3] - rect[1] - 14.0).abs() < 0.05, "{rect:?}");

    let beta_body = &objects[&beta_bead];
    assert_eq!(parse_reference_after(beta_body, "/T "), beta);
    assert_eq!(parse_reference_after(beta_body, "/P "), pages[1]);
    let rect = parse_rect(beta_body);
    assert!((rect[2] - rect[0] - 14.0).abs() < 0.05, "{rect:?}");
    assert!((rect[3] - rect[1] - 9.0).abs() < 0.05, "{rect:?}");
}

#[test]
fn pdfstartthread_spans_vertical_content_and_unmatched_markers() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfthreadmargin=2bp
\shipout\vbox{\pdfstartthread width 50bp height 10bp depth 5bp name{w}\hbox to 30bp{\vrule width 30bp height 6bp depth 1bp}\pdfendthread\vskip 5bp\hbox to 20bp{\vrule width 20bp height 3bp depth 0bp}}
\shipout\vbox{\pdfstartthread name{n}\hbox to 40bp{\vrule width 40bp height 6bp depth 1bp}\pdfendthread\vfil}
\shipout\vbox{\pdfstartthread name{tail}\hbox to 30bp{\vrule width 30bp height 6bp depth 0bp}}
\shipout\vbox{\pdfendthread\vfil}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 4);

    let first = page_beads(&objects, pages[0]);
    assert_eq!(first.len(), 1);
    assert_rect_close(
        parse_rect(&objects[&first[0]]),
        [70.0, 121.0, 124.0, 140.0],
        "explicit startthread",
    );

    let second = page_beads(&objects, pages[1]);
    assert_eq!(second.len(), 1);
    let rect = parse_rect(&objects[&second[0]]);
    assert_rect_close(rect, [70.0, 118.974, 114.0, 130.0], "implicit startthread");
    assert_eq!(
        parse_reference_after(&objects[&second[0]], "/V "),
        second[0]
    );
    assert_eq!(
        parse_reference_after(&objects[&second[0]], "/N "),
        second[0]
    );

    let third = page_beads(&objects, pages[2]);
    assert_eq!(third.len(), 1);
    let rect = parse_rect(&objects[&third[0]]);
    assert!((rect[2] - rect[0] - 34.0).abs() < 0.05, "{rect:?}");
    assert!((rect[3] - rect[1] - 10.015).abs() < 0.05, "{rect:?}");

    assert!(page_beads(&objects, pages[3]).is_empty());
    let mut titles: Vec<_> = thread_ids(&objects)
        .into_iter()
        .map(|id| objects[&id].clone())
        .collect();
    titles.sort();
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert!(titles.iter().any(|body| body.contains(&pdf_hex(b"w"))));
    assert!(titles.iter().any(|body| body.contains(&pdf_hex(b"n"))));
    assert!(titles.iter().any(|body| body.contains(&pdf_hex(b"tail"))));
}

#[test]
fn thread_actions_links_outlines_fallbacks_and_remote_files() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp
\shipout\hbox{\pdfthread width 10bp height 5bp depth 0bp attr{/I (alpha info)} name{alpha}\vrule width 1pt height 1pt}
\shipout\hbox{%
  \pdfstartlink width 30bp height 10bp depth 0bp thread name{alpha}\vrule width 1pt height 1pt\pdfendlink
  \pdfstartlink width 30bp height 10bp depth 0bp thread num 7 \vrule width 1pt height 1pt\pdfendlink
  \pdfstartlink width 30bp height 10bp depth 0bp thread file{(other.pdf)} name{remote}\vrule width 1pt height 1pt\pdfendlink}
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D (user-missing) /Next << /S /Thread /D (alpha) >> >>}\vrule width 1pt height 1pt\pdfendlink}
\pdfoutline thread name{alpha} count 0 {Alpha outline}
\pdfoutline thread num 7 count 0 {Num outline}
\pdfoutline thread file{(other.pdf)} name{remote} count 0 {Remote outline}
\pdfoutline thread name{missing} count 0 {Missing outline}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);
    assert_eq!(page_beads(&objects, pages[0]).len(), 1);
    assert_eq!(page_beads(&objects, pages[1]).len(), 0);

    let page2_annotations = page_annotations(&objects, pages[1]);
    assert_eq!(page2_annotations.len(), 3);
    let first_link = &objects[&page2_annotations[0]];
    assert!(
        first_link.contains(&format!("/A << /S /Thread /D {} >>", pdf_hex(b"alpha"))),
        "{first_link}"
    );
    let second_link = &objects[&page2_annotations[1]];
    let numeric_thread = parse_reference_after(second_link, "/D ");
    assert!(
        second_link.contains(&format!("/A << /S /Thread /D {numeric_thread} 0 R >>")),
        "{second_link}"
    );
    let third_link = &objects[&page2_annotations[2]];
    assert!(
        third_link.contains(&format!(
            "/A << /F {} /S /Thread /D {} >>",
            pdf_hex(b"other.pdf"),
            pdf_hex(b"remote")
        )),
        "{third_link}"
    );

    let page3_annotations = page_annotations(&objects, pages[2]);
    assert_eq!(page3_annotations.len(), 1);
    let chained = &objects[&page3_annotations[0]];
    assert!(
        chained.contains(&format!(
            "/A << /S /Thread /D {} /Next << /S /Thread /D {} >> >>",
            pdf_hex(b"user-missing"),
            pdf_hex(b"alpha")
        )),
        "{chained}"
    );

    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 4, "{threads:?}");
    let numeric = &objects[&numeric_thread];
    assert!(
        numeric.contains(&format!("/I << /Title {} >>", pdf_hex(b"7"))),
        "{numeric}"
    );
    let fallback_bead = parse_reference_after(numeric, "/F ");
    let fallback = &objects[&fallback_bead];
    assert_eq!(parse_reference_after(fallback, "/T "), numeric_thread);
    assert_eq!(parse_reference_after(fallback, "/V "), fallback_bead);
    assert_eq!(parse_reference_after(fallback, "/N "), fallback_bead);
    assert_eq!(parse_reference_after(fallback, "/P "), pages[0]);
    assert_rect_close(
        parse_rect(fallback),
        [0.0, 0.0, 200.0, 100.0],
        "fallback fixed bead",
    );
    assert!(
        threads
            .iter()
            .any(|&id| objects[&id].contains(&format!("/Title {}", pdf_hex(b"missing")))),
        "{objects:?}"
    );
    assert!(
        threads
            .iter()
            .any(|&id| objects[&id].contains(&format!("/Title {}", pdf_hex(b"user-missing")))),
        "{objects:?}"
    );
    assert!(
        threads
            .iter()
            .any(|&id| objects[&id].contains(&pdf_hex(b"alpha info"))),
        "{objects:?}"
    );

    let outlines: Vec<_> = objects
        .values()
        .filter(|body| body.contains("/Title ") && body.contains("/Parent "))
        .collect();
    assert_eq!(outlines.len(), 4, "{objects:?}");
    assert!(
        objects.values().any(|body| {
            body.contains("/Parent ")
                && body.contains(&format!(
                    "/A << /F {} /S /Thread /D {} >>",
                    pdf_hex(b"other.pdf"),
                    pdf_hex(b"remote")
                ))
        }),
        "{objects:?}"
    );
}

#[test]
fn thread_actions_cover_annotations_indirect_objects_and_open_action() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\immediate\pdfobj useobjnum \act {<< /S /Thread /D (indirect) >>}
\shipout\hbox{\pdfthread width 10bp height 5bp depth 0bp name{alpha}\vrule width 1pt height 1pt}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Link /A << /S /Thread /D (alpha) >>}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Link /A \act\space 0 R}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/OpenAction << /S /Thread /D (alpha) >>}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(page_beads(&objects, pages[0]).len(), 1);
    let annotations = page_annotations(&objects, pages[1]);
    assert_eq!(annotations.len(), 2);
    assert!(
        objects[&annotations[0]].contains(&format!("/A << /S /Thread /D {} >>", pdf_hex(b"alpha"))),
        "{}",
        objects[&annotations[0]]
    );
    let action_object = parse_reference_after(&objects[&annotations[1]], "/A ");
    assert!(
        objects[&annotations[1]].contains(&format!("/A {action_object} 0 R")),
        "{}",
        objects[&annotations[1]]
    );
    assert!(
        objects[&action_object].contains("/S /Thread")
            && objects[&action_object].contains(&pdf_hex(b"indirect")),
        "{}",
        objects[&action_object]
    );
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    assert!(
        catalog.contains(&format!(
            "/OpenAction << /S /Thread /D {} >>",
            pdf_hex(b"alpha")
        )),
        "{catalog}"
    );
    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 2);
    assert!(
        threads
            .iter()
            .any(|&id| objects[&id].contains(&format!("/Title {}", pdf_hex(b"indirect")))),
        "{objects:?}"
    );
}

#[test]
fn thread_actions_validate_references_and_filespecs() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfobj reserveobjnum \edef\spec{\the\pdflastobj}
\immediate\pdfobj useobjnum \spec {<< /Type /Filespec /F (other.pdf) >>}
\shipout\hbox{\pdfthread width 10bp height 5bp depth 0bp name{alpha}\vrule width 1pt height 1pt}
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D (alpha) /F \spec\space 0 R >>}\vrule width 1pt height 1pt\pdfendlink}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[1]);
    assert_eq!(annotations.len(), 1);
    let annotation = &objects[&annotations[0]];
    let filespec = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Filespec").then_some(id))
        .expect("FileSpec object");
    assert!(
        annotation.contains(&format!(
            "/A << /F {filespec} 0 R /S /Thread /D {} >>",
            pdf_hex(b"alpha")
        )),
        "{annotation}"
    );

    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\vrule width 1pt height 1pt}"#;
    for (tail, expected) in [
        (
            r"\shipout\hbox{\pdfstartthread name{x}}",
            "\\pdfstartthread ended up in hlist",
        ),
        (
            r"\shipout\hbox{\pdfendthread}",
            "\\pdfendthread ended up in hlist",
        ),
        (
            r"\shipout\vbox{\pdfstartthread name{x}\pdfstartthread name{y}\hbox{A}\pdfendthread}",
            "PDF startthread spans cannot be nested",
        ),
        (
            r"\shipout\hbox{\pdfthread num 0 width 1bp height 1bp depth 0bp A}",
            "PDF thread num identifier must be positive",
        ),
        (
            r"\shipout\hbox{\pdfthread num 268435456 width 1bp height 1bp depth 0bp A}",
            "PDF thread num number too big (maximum 268435455)",
        ),
        (
            r"\shipout\hbox{\pdfthread attr{/F 1} name{x} width 1bp height 1bp depth 0bp A}",
            "\\pdfthread attr cannot contain /F",
        ),
        (
            r"\shipout\hbox{\pdfthread width 1bp height 1bp depth 0bp A}",
            "expected a named or numeric PDF thread identifier",
        ),
    ] {
        let source = format!("{base}{tail}\\end");
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "{tail:?}: expected {expected:?}, got {error:?}"
        );
    }

    let dvi = render_error(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\pdfthread name{x} width 1bp height 1bp depth 0bp A}\end"#,
    );
    assert!(
        dvi.contains("\\pdfthread is unavailable in DVI mode"),
        "{dvi}"
    );

    let bad_filespec = render_error(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \def\space{ }
\pdfobj reserveobjnum \edef\bad{\the\pdflastobj}
\immediate\pdfobj useobjnum \bad {<< /Type /Bad /F (bad.pdf) >>}
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D (alpha) /F \bad\space 0 R >>}\vrule width 1pt height 1pt\pdfendlink}\end"#,
    );
    assert!(
        bad_filespec.contains("PDF FileSpec object /Type requires /Filespec"),
        "{bad_filespec}"
    );

    let bad_action = render_error(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D 7 0 R >>}\vrule width 1pt height 1pt\pdfendlink}\end"#,
    );
    assert!(
        bad_action.contains("PDF Thread action /D indirect thread references are unsupported"),
        "{bad_action}"
    );
    let bead_action = render_error(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D (a) /B 7 0 R >>}\vrule width 1pt height 1pt\pdfendlink}\end"#,
    );
    assert!(
        bead_action.contains("PDF Thread action /B bead references are unsupported"),
        "{bead_action}"
    );
}
