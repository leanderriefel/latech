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

fn render_error(source: &str) -> String {
    let mut engine = engine(source);
    let mut job = match execute_source(&mut engine) {
        Ok(job) => job,
        Err(error) => return error.error.message,
    };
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
fn pdfannot_emits_fixed_running_vertical_and_transformed_rectangles() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\pdflinkmargin=5bp
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Text /Contents (fixed)}%
  \pdfsave\pdfsetmatrix{2 0 0 2}%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Text /Contents (scaled)}%
  \pdfrestore
  \vrule width 1pt height 1pt}
\shipout\hbox to 100bp{\vrule width 10bp height 5bp depth 2bp
  \pdfannot {/Subtype /Text /Contents (horizontal running)}\hss}
\shipout\vbox to 100bp{\hrule width 100bp height 0pt depth 0pt
  \vskip 10bp
  \pdfannot {/Subtype /Text /Contents (vertical running)}
  \vskip 10bp
  \pdfannot width 15bp height 5bp depth 3bp {/Subtype /Text /Contents (vertical fixed)}
  \vfil}
\end"#;
    let execution = execute(source);
    let page_marks: Vec<_> = execution
        .pages
        .pages()
        .iter()
        .map(|page| {
            page.pdf_marks()
                .iter()
                .filter_map(|mark| match mark {
                    ShippedPdfMark::Annotation { annotation, .. } => Some(annotation.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(page_marks.len(), 3);
    assert_eq!(page_marks[0].len(), 2);
    assert_eq!(page_marks[1].len(), 1);
    assert_eq!(page_marks[2].len(), 2);
    assert!(
        page_marks
            .iter()
            .flatten()
            .all(|annotation| annotation.subtype.as_ref() == b"Text")
    );

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);

    let first: Vec<_> = page_annotations(&objects, pages[0])
        .into_iter()
        .map(|id| &objects[&id])
        .collect();
    assert_eq!(first.len(), 2);
    let fixed = parse_rect(first[0]);
    let scaled = parse_rect(first[1]);
    assert_rect_close(fixed, [72.0, 717.004, 92.0, 729.004], "fixed annotation");
    assert_rect_close(scaled, [72.0, 715.004, 112.0, 739.004], "scaled annotation");
    assert!(first[0].contains(&format!("/Contents {}", pdf_hex(b"fixed"))));
    assert!(first[1].contains(&format!("/Contents {}", pdf_hex(b"scaled"))));

    let horizontal: Vec<_> = page_annotations(&objects, pages[1])
        .into_iter()
        .map(|id| &objects[&id])
        .collect();
    assert_eq!(horizontal.len(), 1);
    let rect = parse_rect(horizontal[0]);
    assert_rect_close(rect, [82.0, 713.0, 172.0, 720.0], "horizontal running");
    assert!(horizontal[0].contains(&format!("/Contents {}", pdf_hex(b"horizontal running"))));

    let vertical: Vec<_> = page_annotations(&objects, pages[2])
        .into_iter()
        .map(|id| &objects[&id])
        .collect();
    assert_eq!(vertical.len(), 2);
    assert_rect_close(
        parse_rect(vertical[0]),
        [72.0, 620.0, 172.0, 720.0],
        "vertical running",
    );
    assert_rect_close(
        parse_rect(vertical[1]),
        [72.0, 697.0, 87.0, 705.0],
        "vertical fixed",
    );
    assert!(vertical[0].contains(&format!("/Contents {}", pdf_hex(b"vertical running"))));
    assert!(vertical[1].contains(&format!("/Contents {}", pdf_hex(b"vertical fixed"))));
}

#[test]
fn pdfannot_supports_widgets_appearance_actions_and_additional_actions() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\setbox0=\hbox{\vrule width 5bp height 5bp depth 0bp}
\immediate\pdfxform 0
\pdfobj reserveobjnum \edef\jsobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \jsobj {(app.alert (1))}
\pdfobj reserveobjnum \edef\actobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \actobj {<< /Type /Action /S /JavaScript /JS \jsobj\space 0 R >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Widget
    /Ff 65537 /FT /Btn /F 4
    /AP << /N << /On \the\pdflastxform\space 0 R >> >>
    /AS /On /T (pbs@ARFix@1)
    /A << /S /ResetForm >>}%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Link
    /A \actobj\space 0 R
    /AA << /U << /S /ResetForm /Flags 0 >>
           /D << /S /JavaScript /JS (direct.alert (2)) >> >>}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");

    let form_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Subtype /Form").then_some(id))
        .expect("form object");
    let widget = &objects[&annotations[0]];
    assert!(widget.contains("/Type /Annot /Subtype /Widget"), "{widget}");
    assert!(widget.contains("/Ff 65537"), "{widget}");
    assert!(widget.contains("/FT /Btn"), "{widget}");
    assert!(widget.contains("/F 4"), "{widget}");
    assert!(widget.contains("/AS /On"), "{widget}");
    assert!(
        widget.contains(&format!("/T {}", pdf_hex(b"pbs@ARFix@1"))),
        "{widget}"
    );
    assert!(
        widget.contains(&format!("/AP << /N << /On {form_id} 0 R >> >>")),
        "{widget}"
    );
    assert!(widget.contains("/A << /S /ResetForm >>"), "{widget}");

    let link = &objects[&annotations[1]];
    let action_id = parse_reference_after(link, " /A ");
    assert!(link.contains(&format!("/A {action_id} 0 R")), "{link}");
    let action = &objects[&action_id];
    assert!(action.contains("/S /JavaScript"), "{action}");
    let script_id = parse_reference_after(action, "/JS ");
    assert_eq!(
        script_id,
        objects
            .keys()
            .copied()
            .find(|id| {
                objects[id].contains("app.alert (1)")
                    || objects[id].contains(&pdf_hex(b"app.alert (1)"))
            })
            .expect("JavaScript source object")
    );
    assert!(
        link.contains(&format!(
            "/AA << /D << /S /JavaScript /JS {} >> /U << /S /ResetForm /Flags 0 >> >>",
            pdf_hex(b"direct.alert (2)")
        )),
        "{link}"
    );
}

#[test]
fn pdfannot_reset_form_fields_reference_other_annotations() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (field)}%
  \edef\fieldref{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Link
    /A << /S /ResetForm /Fields [\fieldref\space 0 R] /Flags 1 >>}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let first_id = annotations[0];
    let second = &objects[&annotations[1]];
    assert!(
        second.contains(&format!(
            "/A << /S /ResetForm /Fields [ {first_id} 0 R] /Flags 1 >>"
        )),
        "{second}"
    );
    assert!(
        objects[&first_id].contains("/Subtype /Widget"),
        "{}",
        objects[&first_id]
    );
}

#[test]
fn pdfannot_preserves_explicit_rect_and_duplicate_entries() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\action{\the\pdflastobj}
\immediate\pdfobj useobjnum \action {<< /Type /Action /S /JavaScript /JS (dup.action) >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Text /Rect [1 2 30 40] /Contents (explicit)}%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Text /Subtype /Square /Contents (dup) /Contents (again) /X 1 /X 2}%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Link /A \action\space 0 R /A << /S /URI /URI (https://a.example/) >> /AA << /U << /S /ResetForm /Flags 1 >> >> /AA << /D << /S /JavaScript /JS (direct.action) >> >>}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 3, "{objects:?}");

    let explicit = &objects[&annotations[0]];
    assert!(
        explicit.contains("/Type /Annot /Subtype /Text /Rect [1 2 30 40] /Contents"),
        "{explicit}"
    );
    assert_eq!(explicit.matches("/Rect [").count(), 2, "{explicit}");
    let raw_rect = explicit.find("/Rect [1 2 30 40]").expect("explicit /Rect");
    let generated_rect = explicit.rfind("/Rect [").expect("generated /Rect");
    assert!(raw_rect < generated_rect, "{explicit}");

    let duplicate = &objects[&annotations[1]];
    assert!(
        duplicate.contains(
            "/Type /Annot /Subtype /Text /Subtype /Square /Contents <647570> /Contents <616761696E> /X 1 /X 2"
        ),
        "{duplicate}"
    );
    assert_eq!(duplicate.matches("/Contents").count(), 2, "{duplicate}");
    assert_eq!(duplicate.matches("/Subtype").count(), 2, "{duplicate}");
    assert_eq!(duplicate.matches("/Rect [").count(), 1, "{duplicate}");

    let action = &objects[&annotations[2]];
    let action_object_id = action
        .split_once("/A ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("indirect action reference");
    assert!(
        objects.values().any(|body| body.contains("/S /JavaScript")
            && body.contains(&format!("/JS {}", pdf_hex(b"dup.action")))),
        "{objects:?}"
    );
    assert!(
        action.contains(&format!("/A {action_object_id} 0 R")),
        "{action}"
    );
    assert!(
        action.contains(&format!(
            "/A << /S /URI /URI {} >>",
            pdf_hex(b"https://a.example/")
        )),
        "{action}"
    );
    assert_eq!(action.matches("/A << /S /URI").count(), 1, "{action}");
    assert_eq!(action.matches("/AA <<").count(), 2, "{action}");
    assert!(
        action.contains("/AA << /U << /S /ResetForm /Flags 1 >> >>"),
        "{action}"
    );
    assert!(
        action.contains(&format!(
            "/AA << /D << /S /JavaScript /JS {} >> >>",
            pdf_hex(b"direct.action")
        )),
        "{action}"
    );
}

#[test]
fn pdfannot_validates_dictionary_actions_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n";
    for (body, expected) in [
        (
            r"\pdfannot width 10bp height 5bp {/Contents (x)}",
            "PDF annotation dictionary requires /Subtype",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /}",
            "PDF annotation requires a non-empty /Subtype name",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype ()}",
            "PDF annotation /Subtype requires a name",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Type /Widget /Subtype /Text}",
            "PDF annotation /Type requires /Annot",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /Rect [0 0 1]}",
            "PDF annotation /Rect requires an array of four numbers",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /Rect (bad)}",
            "PDF annotation /Rect requires an array of four numbers",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /Bogus >>}",
            "unsupported PDF link action",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /A 1 1 R}",
            "requires generation zero",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /A (x)}",
            "PDF annotation /A requires an action dictionary or indirect reference",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /ResetForm /Flags 2 >>}",
            "PDF ResetForm action /Flags requires 0 or 1",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /ResetForm /Fields [(x)] >>}",
            "PDF ResetForm action /Fields entries require indirect field references",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /AA << >>}",
            "PDF annotation /AA requires 1..=32 additional actions",
        ),
        (
            r"\pdfannot width 10bp height 5bp {/Subtype /Text /AA << /Bogus << /S /ResetForm >> >>}",
            "unsupported PDF annotation /AA event /Bogus",
        ),
    ] {
        let source = format!("{base}\\shipout\\hbox{{{body}\\vrule width 1pt height 1pt}}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
    let dvi = "\\catcode123=1 \\catcode125=2 \\pdfoutput=0 \\pdfannot width 10bp height 5bp {/Subtype /Text}\\end";
    let error = execution_error(dvi);
    assert!(
        error.contains("\\pdfannot is unavailable in DVI mode"),
        "{error}"
    );

    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfannot width 10bp height 5bp {/Subtype /Text /A 99 0 R}\vrule width 1pt height 1pt}\end",
            "PDF action reference 99 0 R",
        ),
        (
            r"\shipout\hbox{\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /GoTo /D (missing) >>}\vrule width 1pt height 1pt}\end",
            "undefined /GoTo destination \"missing\"",
        ),
        (
            r"\shipout\hbox{\pdfannot width 10bp height 5bp {/Subtype /Text /AP << /N << /On 99 0 R >> >>}\vrule width 1pt height 1pt}\end",
            "PDF reference 99 0 R",
        ),
        (
            r"\shipout\hbox{\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /ResetForm /Fields [99 0 R] >>}\vrule width 1pt height 1pt}\end",
            "PDF reference 99 0 R",
        ),
        (
            r"\shipout\hbox{\pdfannot width 10bp height 5bp {/Subtype /Text /A << /S /JavaScript /JS 99 0 R >>}\vrule width 1pt height 1pt}\end",
            "PDF JavaScript object reference 99 0 R",
        ),
    ] {
        let source = format!("{base}{body}");
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let form_source = format!(
        r"{base}\setbox0=\hbox{{\pdfannot width 10bp height 5bp {{/Subtype /Text /Contents (x)}}}}
\pdfxform 0
\shipout\hbox{{\pdfrefxform \the\pdflastxform}}
\end"
    );
    let error = execution_error(&form_source);
    assert!(
        error.contains("PDF links, annotations and destinations are not allowed in a PDF form"),
        "{error}"
    );
}

#[test]
fn pdfannot_copies_and_leaders_follow_shipout_rules() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\setbox0=\hbox{\pdfannot width 10bp height 10bp depth 0bp {/Subtype /Text /Contents (copied)}}
\shipout\vbox{\hbox{\copy0}\hbox{\copy0}}
\shipout\vbox{\hbox{\box0}}
\shipout\hbox to 100bp{\leaders\hbox to 10bp{\vrule width 2bp height 2bp
  \pdfannot width 5bp height 5bp depth 0bp {/Subtype /Text /Contents (leader)}\hss}\hfill}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);
    let first = page_annotations(&objects, pages[0]);
    let second = page_annotations(&objects, pages[1]);
    let third = page_annotations(&objects, pages[2]);
    assert_eq!(first.len(), 2, "{objects:?}");
    assert_eq!(second.len(), 1, "{objects:?}");
    assert!(
        third.is_empty(),
        "leaders must not emit annotations: {objects:?}"
    );
    for id in first.into_iter().chain(second) {
        assert!(
            objects[&id].contains(&format!("/Contents {}", pdf_hex(b"copied"))),
            "{}",
            objects[&id]
        );
    }
    assert_eq!(
        objects
            .values()
            .filter(|body| body.contains("/Type /Annot"))
            .count(),
        3
    );
}

#[test]
fn pdfannot_accepts_widget_focus_and_blur_additional_actions() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 2bp {/Subtype /Widget /FT /Tx
    /AA << /Fo << /S /JavaScript /JS (focus.field) >>
           /Bl << /S /ResetForm /Flags 0 >> >>}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 1, "{objects:?}");
    let widget = &objects[&annotations[0]];
    assert!(
        widget.contains(&format!(
            "/AA << /Bl << /S /ResetForm /Flags 0 >> /Fo << /S /JavaScript /JS {} >> >>",
            pdf_hex(b"focus.field")
        )),
        "{widget}"
    );
}

#[test]
fn pdfannot_submits_form_actions_with_fields_flags_and_indirect_objects() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\urlspec{\the\pdflastobj}
\immediate\pdfobj useobjnum \urlspec {<< /FS /URL /F (https://example.com/annot-indirect) >>}
\pdfobj reserveobjnum \edef\submitact{\the\pdflastobj}
\immediate\pdfobj useobjnum \submitact {<< /Type /Action /S /SubmitForm /F \urlspec\space 0 R /Flags 514 >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (submit)
    /A << /S /SubmitForm /F << /FS /URL /F (https://example.com/annot-direct) >> /Flags 256 >>}%
  \edef\fieldref{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Link
    /A << /S /SubmitForm /F \urlspec\space 0 R /Fields [\fieldref\space 0 R] /Flags 28 >>}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Link /A \submitact\space 0 R}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = page_annotations(&objects, pages[0]);
    assert_eq!(annotations.len(), 3, "{objects:?}");
    let widget = &objects[&annotations[0]];
    assert!(
        widget.contains(&format!(
            "/A << /S /SubmitForm /F << /FS /URL /F {} >> /Flags 256 >>",
            pdf_hex(b"https://example.com/annot-direct")
        )),
        "{widget}"
    );
    let url_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/FS /URL")
                && body.contains(&format!(
                    "/F {}",
                    pdf_hex(b"https://example.com/annot-indirect")
                )))
            .then_some(id)
        })
        .expect("indirect SubmitForm URL file specification object");
    let link = &objects[&annotations[1]];
    assert!(
        link.contains(&format!(
            "/A << /S /SubmitForm /F {url_id} 0 R /Fields [ {} 0 R] /Flags 28 >>",
            annotations[0]
        )),
        "{link}"
    );
    let action_id = parse_reference_after(&objects[&annotations[2]], " /A ");
    assert!(
        objects[&annotations[2]].contains(&format!("/A {action_id} 0 R")),
        "{}",
        objects[&annotations[2]]
    );
    let action = &objects[&action_id];
    assert!(
        action.contains("/S /SubmitForm")
            && action.contains(&format!("/F {url_id} 0 R"))
            && action.contains("/Flags 514"),
        "{action}"
    );
}
