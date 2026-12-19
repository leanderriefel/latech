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
        parse_rect(&objects, first_body),
        [70.0, 25.004, 94.0, 39.004],
        "first alpha bead",
    );

    let second_body = &objects[&second];
    assert_eq!(parse_reference_after(second_body, "/V "), first);
    assert_eq!(parse_reference_after(second_body, "/N "), first);
    assert_eq!(parse_reference_after(second_body, "/P "), pages[1]);
    assert!(
        !second_body.contains("/T "),
        "pdfTeX emits /T only on the first bead of a chain: {second_body}"
    );
    let rect = parse_rect(&objects, second_body);
    assert!((rect[2] - rect[0] - 34.0).abs() < 0.05, "{rect:?}");
    assert!((rect[3] - rect[1] - 14.0).abs() < 0.05, "{rect:?}");

    let beta_body = &objects[&beta_bead];
    assert_eq!(parse_reference_after(beta_body, "/T "), beta);
    assert_eq!(parse_reference_after(beta_body, "/P "), pages[1]);
    let rect = parse_rect(&objects, beta_body);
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
        parse_rect(&objects, &objects[&first[0]]),
        [70.0, 121.0, 124.0, 140.0],
        "explicit startthread",
    );

    let second = page_beads(&objects, pages[1]);
    assert_eq!(second.len(), 1);
    let rect = parse_rect(&objects, &objects[&second[0]]);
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
    let rect = parse_rect(&objects, &objects[&third[0]]);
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
        parse_rect(&objects, fallback),
        [0.0, 0.0, 200.0, 100.0],
        "fallback fixed bead",
    );
    assert!(
        fallback.contains("/R ["),
        "fallback fixed bead writes its rectangle inline: {fallback}"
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
            r"\shipout\vbox{\pdfstartthread name{x}\vbox{\pdfendthread}\vfil}",
            "\\pdfendthread ended up in different nesting level than \\pdfstartthread",
        ),
        (
            r"\shipout\vbox{\vbox{\pdfendthread}\vfil}",
            "\\pdfendthread ended up in different nesting level than \\pdfstartthread",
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
        bad_action.contains("PDF reference 7 0 R has no emitted source PDF object"),
        "{bad_action}"
    );
    let bead_action = render_error(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D (a) /B 7 0 R >>}\vrule width 1pt height 1pt\pdfendlink}\end"#,
    );
    assert!(
        bead_action.contains("PDF reference 7 0 R has no emitted source PDF object"),
        "{bead_action}"
    );
}

#[test]
fn thread_actions_support_indirect_thread_and_bead_references() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=7 \pdfpagewidth=300bp \pdfpageheight=200bp \pdfhorigin=20bp \pdfvorigin=20bp
\def\space{ }
\pdfobj reserveobjnum \edef\threadobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\beadobj{\the\pdflastobj}
\edef\pageone{\pdfpageref 1}
\immediate\pdfobj useobjnum \beadobj {<< /Type /Bead /T \threadobj\space 0 R /V \beadobj\space 0 R /N \beadobj\space 0 R /P \pageone\space 0 R /R [10 10 30 30] >>}
\immediate\pdfobj useobjnum \threadobj {<< /Type /Thread /I << /Title (manual) >> /F \beadobj\space 0 R >>}
\shipout\hbox{%
  \pdfstartlink width 30bp height 10bp depth 0bp user{/Subtype /Link /A << /S /Thread /D \threadobj\space 0 R /B \beadobj\space 0 R >>}\vrule width 1pt height 1pt\pdfendlink
  \pdfannot width 30bp height 10bp depth 0bp {/Subtype /Link /A << /S /Thread /D \threadobj\space 0 R >>}%
  \vrule width 1pt height 1pt}
\shipout\hbox{%
  \pdfstartlink width 30bp height 10bp depth 0bp thread file{(other.pdf)} num 12 \vrule width 1pt height 1pt\pdfendlink
  \hskip 5bp
  \pdfstartlink width 30bp height 10bp depth 0bp thread num 7 \vrule width 1pt height 1pt\pdfendlink
  \hskip 5bp
  \pdfstartlink width 30bp height 10bp depth 0bp thread name{missing} \vrule width 1pt height 1pt\pdfendlink
  \hskip 5bp
  \vrule width 1pt height 1pt}
\pdfoutline thread file{(other.pdf)} num 13 count 0 {Remote numeric}
\end"#;
    let mut first = engine(source);
    let first_job = execute_source(&mut first).expect("source execution");
    assert_eq!(
        first_job.map.warnings.len(),
        2,
        "{:?}",
        first_job.map.warnings
    );
    assert!(
        first_job.map.warnings[0]
            .message
            .contains("PDF thread destination name{missing} has been referenced but does not exist, replaced by a fixed one"),
        "{:?}",
        first_job.map.warnings
    );
    assert!(
        first_job.map.warnings[1]
            .message
            .contains("PDF thread destination num7 has been referenced but does not exist, replaced by a fixed one"),
        "{:?}",
        first_job.map.warnings
    );

    let mut second = engine(source);
    let mut job = execute_source(&mut second).expect("source execution");
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);

    let thread = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Thread").then_some(id))
        .expect("manual thread object");
    let bead = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Bead").then_some(id))
        .expect("manual bead object");
    assert_ne!(thread, bead);
    assert!(
        objects[&thread].contains(&format!("/F {bead} 0 R")),
        "{}",
        objects[&thread]
    );
    assert!(
        objects[&bead].contains(&format!("/T {thread} 0 R"))
            && objects[&bead].contains(&format!("/P {} 0 R", pages[0])),
        "{}",
        objects[&bead]
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&bead]),
        [10.0, 10.0, 30.0, 30.0],
        "manual bead rect",
    );

    let first_page_annotations = page_annotations(&objects, pages[0]);
    assert_eq!(first_page_annotations.len(), 2);
    let first_page_bodies: Vec<_> = first_page_annotations
        .iter()
        .map(|id| objects[id].as_str())
        .collect();
    assert!(
        first_page_bodies.iter().any(|body| body.contains(&format!(
            "/A << /S /Thread /D {thread} 0 R /B {bead} 0 R >>"
        ))),
        "{first_page_bodies:?}"
    );
    assert!(
        first_page_bodies
            .iter()
            .any(|body| body.contains(&format!("/A << /S /Thread /D {thread} 0 R >>"))),
        "{first_page_bodies:?}"
    );

    let second_page_annotations = page_annotations(&objects, pages[1]);
    assert_eq!(second_page_annotations.len(), 3);
    let second_page_bodies: Vec<_> = second_page_annotations
        .iter()
        .map(|id| objects[id].as_str())
        .collect();
    assert!(
        second_page_bodies.iter().any(|body| body.contains(&format!(
            "/A << /F {} /S /Thread /D 12 >>",
            pdf_hex(b"other.pdf")
        ))),
        "{second_page_bodies:?}"
    );
    assert!(
        second_page_bodies
            .iter()
            .any(|body| body.contains(&format!("/A << /S /Thread /D {} >>", pdf_hex(b"missing")))),
        "{second_page_bodies:?}"
    );

    let threads = thread_ids(&objects);
    assert_eq!(threads.len(), 2, "{threads:?}");
    assert!(
        objects[&threads[0]].contains(&format!("/Title {}", pdf_hex(b"missing")))
            && objects[&threads[1]].contains(&format!("/Title {}", pdf_hex(b"7"))),
        "{threads:?}: {objects:?}"
    );
    let numeric_body = second_page_bodies
        .iter()
        .find(|body| {
            body.contains("/S /Thread /D ")
                && body.contains(" 0 R >>")
                && !body.contains("other.pdf")
                && !body.contains(&pdf_hex(b"missing"))
        })
        .expect("numeric fallback link");
    let fallback_thread = parse_reference_after(numeric_body, "/D ");
    let fallback_bead = parse_reference_after(&objects[&fallback_thread], "/F ");
    assert_eq!(fallback_thread, threads[1]);
    assert_eq!(
        parse_reference_after(&objects[&fallback_bead], "/T "),
        threads[1]
    );
    assert_eq!(
        parse_reference_after(&objects[&fallback_bead], "/P "),
        pages[0]
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&fallback_bead]),
        [0.0, 0.0, 300.0, 200.0],
        "fallback fixed bead",
    );

    let outlines: Vec<_> = objects
        .values()
        .filter(|body| body.contains("/Parent ") && body.contains("/Title "))
        .collect();
    assert_eq!(outlines.len(), 1, "{objects:?}");
    assert!(
        outlines[0].contains(&format!(
            "/A << /F {} /S /Thread /D 13 >>",
            pdf_hex(b"other.pdf")
        )),
        "{}",
        outlines[0]
    );
}

#[test]
fn indirect_thread_references_work_in_action_and_catalog_objects() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=7 \pdfpagewidth=300bp \pdfpageheight=200bp \pdfhorigin=20bp \pdfvorigin=20bp
\def\space{ }
\pdfobj reserveobjnum \edef\threadobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\beadobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actobj{\the\pdflastobj}
\edef\pageone{\pdfpageref 1}
\immediate\pdfobj useobjnum \beadobj {<< /Type /Bead /T \threadobj\space 0 R /V \beadobj\space 0 R /N \beadobj\space 0 R /P \pageone\space 0 R /R [5 6 25 26] >>}
\immediate\pdfobj useobjnum \threadobj {<< /Type /Thread /I << /Title (Manual Action) >> /F \beadobj\space 0 R >>}
\immediate\pdfobj useobjnum \actobj {<< /S /Thread /D \threadobj\space 0 R /B \beadobj\space 0 R >>}
\shipout\hbox{%
  \pdfannot width 26bp height 9bp depth 0bp {/Subtype /Link /A \actobj\space 0 R}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/OpenAction << /S /Thread /D \threadobj\space 0 R /B \beadobj\space 0 R >>}
\end"#;
    let execution = execute(source);
    assert_eq!(
        execution.map.warnings.len(),
        0,
        "{:?}",
        execution.map.warnings
    );
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let thread = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Thread").then_some(id))
        .expect("manual thread object");
    let bead = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Bead").then_some(id))
        .expect("manual bead object");
    let action = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/S /Thread") && body.contains("/D ") && !body.contains("/Type"))
                .then_some(id)
        })
        .expect("action object");
    assert!(
        objects[&action].contains("/S /Thread")
            && objects[&action].contains(&format!("/D {thread} 0 R"))
            && objects[&action].contains(&format!("/B {bead} 0 R")),
        "{}",
        objects[&action]
    );
    let annotation = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Annot").then_some(id))
        .expect("annotation object");
    assert!(
        objects[&annotation].contains(&format!("/A {action} 0 R")),
        "{}",
        objects[&annotation]
    );
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    assert!(
        catalog.contains("/OpenAction <<")
            && catalog.contains("/S /Thread")
            && catalog.contains(&format!("/D {thread} 0 R"))
            && catalog.contains(&format!("/B {bead} 0 R")),
        "{catalog}"
    );
}

#[test]
fn indirect_thread_and_bead_objects_are_validated() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \def\space{ }
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfobj reserveobjnum \edef\bad{\the\pdflastobj}
"#;
    for (object, action, expected) in [
        (
            r"{<< /Type /Bad >>}",
            r"/D \bad\space 0 R",
            "PDF thread object /Type requires /Thread",
        ),
        (
            r"{<< /Type /Thread >>}",
            r"/D \bad\space 0 R",
            "PDF thread object requires a first bead /F reference",
        ),
        (
            r"{<< /Type /Bead /V \bad\space 0 R /N \bad\space 0 R /P \bad\space 0 R /R [0 0 1 1] >>}",
            r"/D \bad\space 0 R",
            "PDF thread object /Type requires /Thread",
        ),
        (
            r"{<< /Type /Bad >>}",
            r"/D (missing) /B \bad\space 0 R",
            "PDF bead object /Type requires /Bead",
        ),
        (
            r"{<< /Type /Bead /V \bad\space 0 R /N \bad\space 0 R /P \bad\space 0 R >>}",
            r"/D (missing) /B \bad\space 0 R",
            "PDF bead object requires a four-number /R array or reference",
        ),
    ] {
        let source = format!(
            r#"{base}\immediate\pdfobj useobjnum \bad {object}
\shipout\hbox{{\pdfstartlink width 30bp height 10bp depth 0bp user{{/Subtype /Link /A << /S /Thread {action} >>}}\vrule width 1pt height 1pt\pdfendlink}}\end"#
        );
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "{object}: expected {expected:?}, got {error:?}"
        );
    }
}

fn bead_rect_is_indirect(objects: &BTreeMap<u32, String>, body: &str) -> bool {
    let rest = body
        .split_once("/R ")
        .unwrap_or_else(|| panic!("missing /R in {body}"))
        .1
        .trim_start();
    let digits = rest
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits == 0 || !rest[digits..].trim_start().starts_with("0 R") {
        return false;
    }
    let id: u32 = rest[..digits].parse().expect("PDF rect reference number");
    objects
        .get(&id)
        .is_some_and(|rect| rect.trim_start().starts_with("[ "))
}

#[test]
fn nested_and_cross_vbox_startthread_spans_match_pdftex() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp \pdfhorigin=10bp \pdfvorigin=10bp
\baselineskip=12pt
\shipout\vbox{%
  \vbox{\pdfstartthread name{sib}\hbox{\vrule width 10bp height 10bp depth 0bp}}%
  \vbox{\hbox{\vrule width 20bp height 10bp depth 0bp}\pdfendthread}%
  \hbox{\vrule width 5bp height 10bp depth 0bp}\vfil}
\shipout\vbox{%
  \pdfstartthread name{outer}\hbox{\vrule width 10bp height 10bp depth 0bp}%
  \pdfstartthread name{inner}\hbox{\vrule width 10bp height 10bp depth 0bp}\pdfendthread
  \hbox{\vrule width 12bp height 10bp depth 0bp}\pdfendthread\vfil}
\shipout\vbox{%
  \hbox{\vrule width 5bp height 5bp depth 0bp}\vskip 10bp
  \pdfstartthread name{mid}\hbox{\vrule width 20bp height 5bp depth 0bp}\pdfendthread\vfil}
\shipout\vbox{%
  \pdfstartthread height 7bp name{explicit}\hbox{\vrule width 5bp height 5bp depth 0bp}%
  \vskip 3bp\hbox{\vrule width 10bp height 5bp depth 0bp}\pdfendthread\vfil}
\shipout\vbox{%
  \pdfstartthread name{s}\hbox{\vrule width 5bp height 5bp depth 0bp}\pdfendthread
  \vbox{\pdfthread name{t}\hbox{\vrule width 7bp height 5bp depth 0bp}}\vfil}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 5);

    let sibling = page_beads(&objects, pages[0]);
    assert_eq!(sibling.len(), 2);
    let sibling_thread = parse_reference_after(&objects[&sibling[0]], "/T ");
    assert!(
        !objects[&sibling[1]].contains("/T "),
        "pdfTeX emits /T only on the first bead of a chain"
    );
    assert!(objects[&sibling_thread].contains(&pdf_hex(b"sib")));
    assert_rect_close(
        parse_rect(&objects, &objects[&sibling[0]]),
        [10.0, 80.0, 20.0, 90.0],
        "cross-vbox first bead",
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&sibling[1]]),
        [10.0, 68.045, 30.0, 78.045],
        "cross-vbox second bead",
    );
    assert!(
        sibling
            .iter()
            .all(|bead| bead_rect_is_indirect(&objects, &objects[bead])),
        "native bead rectangles must be indirect arrays"
    );
    assert_eq!(
        parse_reference_after(&objects[&sibling[0]], "/N "),
        sibling[1]
    );
    assert_eq!(
        parse_reference_after(&objects[&sibling[1]], "/N "),
        sibling[0]
    );

    let nested = page_beads(&objects, pages[1]);
    assert_eq!(nested.len(), 2);
    let outer_thread = parse_reference_after(&objects[&nested[0]], "/T ");
    let inner_thread = parse_reference_after(&objects[&nested[1]], "/T ");
    assert_ne!(outer_thread, inner_thread);
    assert!(objects[&outer_thread].contains(&pdf_hex(b"outer")));
    assert!(objects[&inner_thread].contains(&pdf_hex(b"inner")));
    assert_rect_close(
        parse_rect(&objects, &objects[&nested[0]]),
        [10.0, 56.09, 22.0, 90.0],
        "outer nested span",
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&nested[1]]),
        [10.0, 68.045, 22.0, 90.0],
        "inner nested span",
    );
    let threads = thread_ids(&objects);
    let inner_position = threads
        .iter()
        .position(|&id| id == inner_thread)
        .expect("inner thread in catalog");
    let outer_position = threads
        .iter()
        .position(|&id| id == outer_thread)
        .expect("outer thread in catalog");
    assert!(
        inner_position < outer_position,
        "threads list must reverse creation order: {threads:?}"
    );

    let mid = page_beads(&objects, pages[2]);
    assert_eq!(mid.len(), 1);
    assert_rect_close(
        parse_rect(&objects, &objects[&mid[0]]),
        [10.0, 63.045, 30.0, 90.0],
        "mid-vbox default span",
    );

    let explicit = page_beads(&objects, pages[3]);
    assert_eq!(explicit.len(), 1);
    assert_rect_close(
        parse_rect(&objects, &objects[&explicit[0]]),
        [10.0, 70.045, 20.0, 97.0],
        "explicit height with default width and depth",
    );

    let mixed = page_beads(&objects, pages[4]);
    assert_eq!(mixed.len(), 2);
    let s_thread = parse_reference_after(&objects[&mixed[0]], "/T ");
    let t_thread = parse_reference_after(&objects[&mixed[1]], "/T ");
    assert!(objects[&s_thread].contains(&pdf_hex(b"s")));
    assert!(objects[&t_thread].contains(&pdf_hex(b"t")));
    assert_rect_close(
        parse_rect(&objects, &objects[&mixed[0]]),
        [10.0, 85.0, 17.0, 90.0],
        "closed default startthread",
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&mixed[1]]),
        [10.0, 73.045, 17.0, 78.045],
        "vertical default pdfthread",
    );
}

#[test]
fn thread_nesting_levels_and_cross_page_end_diagnostics() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=200bp \pdfpageheight=100bp \pdfhorigin=10bp \pdfvorigin=10bp
\baselineskip=12pt
"#;
    let level_error = "\\pdfendthread ended up in different nesting level than \\pdfstartthread";
    for (body, expected) in [
        (
            r#"\shipout\vbox{\pdfstartthread name{x}\vbox{\pdfendthread}\vfil}"#,
            level_error,
        ),
        (r#"\shipout\vbox{\vbox{\pdfendthread}\vfil}"#, level_error),
        (
            r#"\shipout\vbox{\pdfstartthread name{x}\vbox{\pdfstartthread name{y}\hbox{\vrule width 5bp height 5bp depth 0bp}\pdfendthread}\pdfendthread\vfil}"#,
            level_error,
        ),
        (
            r#"\shipout\vbox{\vbox{\pdfstartthread name{x}\hbox{\vrule width 5bp height 5bp depth 0bp}\pdfendthread}\vfil}
\shipout\vbox{\hbox{\vrule width 5bp height 5bp depth 0bp}\pdfendthread\vfil}"#,
            level_error,
        ),
        (
            r#"\shipout\hbox{\pdfstartthread name{x}}"#,
            "\\pdfstartthread ended up in hlist",
        ),
        (
            r#"\shipout\hbox{\pdfendthread}"#,
            "\\pdfendthread ended up in hlist",
        ),
    ] {
        let source = format!("{base}{body}\n\\end");
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "{body}: expected {expected:?}, got {error:?}"
        );
    }

    let cross_page = format!(
        r#"{base}\shipout\vbox{{\pdfstartthread name{{cross}}\hbox{{\vrule width 10bp height 10bp depth 0bp}}\vfil}}
\shipout\vbox{{\hbox{{\vrule width 5bp height 5bp depth 0bp}}\pdfendthread\vfil}}
\shipout\vbox{{\hbox{{\vrule width 5bp height 5bp depth 0bp}}\pdfendthread\vfil}}
\end"#
    );
    let pdf = render(&cross_page);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);
    assert_eq!(page_beads(&objects, pages[0]).len(), 1);
    assert!(page_beads(&objects, pages[1]).is_empty());
    assert!(page_beads(&objects, pages[2]).is_empty());
    assert_eq!(thread_ids(&objects).len(), 1);
}

#[test]
fn thread_beads_in_repeated_leaders_are_suppressed() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp \pdfhorigin=10bp \pdfvorigin=10bp
\baselineskip=12pt
\setbox0=\hbox{\pdfthread width 5bp height 5bp depth 0bp name{lead}\vrule width 5bp height 5bp depth 0bp}
\shipout\hbox{\leaders\box0\hskip 40bp\vrule width 1bp height 1bp depth 0bp}
\end"#;
    let execution = execute(source);
    assert!(
        execution
            .pages
            .pages()
            .iter()
            .flat_map(|page| page.pdf_marks())
            .all(|mark| !matches!(mark, ShippedPdfMark::Thread { .. }))
    );
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    assert!(!objects.values().any(|body| body.contains("/Threads")));
    let pages = page_ids(&objects);
    assert!(page_beads(&objects, pages[0]).is_empty());
}

#[test]
fn transformed_thread_end_trim_matches_pdftex() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp \pdfhorigin=10bp \pdfvorigin=10bp
\baselineskip=12pt
\shipout\vbox{\pdfsave\pdfsetmatrix{2 0 0 2}\pdfstartthread name{x}\hbox{\vrule width 10bp height 5bp depth 0bp}\pdfendthread\pdfrestore\vfil}
\shipout\vbox{\vbox{\pdfstartthread name{y}\hbox{\vrule width 10bp height 5bp depth 0bp}}\vbox{\pdfsave\pdfsetmatrix{2 0 0 2}\hbox{\vrule width 10bp height 5bp depth 0bp}\pdfendthread\pdfrestore}\vfil}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 2);
    let first = page_beads(&objects, pages[0]);
    assert_eq!(first.len(), 1);
    assert_rect_close(
        parse_rect(&objects, &objects[&first[0]]),
        [10.0, 85.0, 30.0, 90.0],
        "transformed start thread end trim",
    );
    let second = page_beads(&objects, pages[1]);
    assert_eq!(second.len(), 2);
    assert_rect_close(
        parse_rect(&objects, &objects[&second[0]]),
        [10.0, 85.0, 20.0, 90.0],
        "cross-vbox first bead",
    );
    assert_rect_close(
        parse_rect(&objects, &objects[&second[1]]),
        [10.0, 73.045, 20.0, 78.045],
        "cross-vbox bead entered before matrix",
    );
}
