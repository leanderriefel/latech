use latech_core::{
    PdfActionStep, PdfJavaScriptSource, PdfLinkTarget, PdfOcgStateOperation, PdfOutline,
    PdfOutlineTarget, ShippedPage, ShippedPdfMark, TexEngine, TexInputMode,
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

fn links(page: &ShippedPage) -> Vec<&latech_core::PdfLink> {
    page.pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link.as_ref()),
            _ => None,
        })
        .collect()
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

fn pdf_hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for &byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
}

#[test]
fn javascript_actions_emit_direct_and_indirect_scripts_in_links_outlines_and_chains() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\jsstring{\the\pdflastobj}
\pdfobj reserveobjnum \edef\jsstream{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \jsstring {(app.alert (1))}
\immediate\pdfobj useobjnum \jsstream stream {app.alert (2);}
\immediate\pdfobj useobjnum \actobj {<< /Type /Action /S /JavaScript /JS \jsstream\space 0 R /Next << /S /Named /N /Find >> >>}
\shipout\hbox{%
  \pdfstartlink attr{/Border [0 0 1] /A << /Type /Action /S /JavaScript /JS \jsstring\space 0 R /Next << /S /JavaScript /JS (next.alert (2)) >> >>} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /A << /S /JavaScript /JS (direct.alert (3)) >>}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A \actobj\space 0 R} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A << /S /JavaScript /JS \jsstream\space 0 R >>} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline attr{/F 2 /C [0.1 0.2 0.3]} user{<< /S /JavaScript /JS (outline.alert (4)) >>} count 0 {Script outline}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let page_links = links(&execution.pages[0]);
    assert_eq!(page_links.len(), 4);
    assert_eq!(page_links[0].border, Some([0.0, 0.0, 1.0]));
    let PdfLinkTarget::JavaScript(action) = &page_links[0].target else {
        panic!("expected indirect JavaScript link action");
    };
    assert!(matches!(action.script, PdfJavaScriptSource::Object(_)));
    assert_eq!(page_links[0].action_next.len(), 1);
    let PdfActionStep::Inline(next) = &page_links[0].action_next[0] else {
        panic!("expected inline chained JavaScript action");
    };
    assert!(matches!(
        &next.target,
        PdfLinkTarget::JavaScript(action)
            if matches!(&action.script, PdfJavaScriptSource::String(script) if script.as_ref() == b"next.alert (2)")
    ));

    let PdfLinkTarget::JavaScript(action) = &page_links[1].target else {
        panic!("expected direct JavaScript link action");
    };
    assert!(matches!(
        &action.script,
        PdfJavaScriptSource::String(script) if script.as_ref() == b"direct.alert (3)"
    ));
    assert!(matches!(
        page_links[2].target,
        PdfLinkTarget::ActionObject(_)
    ));
    let PdfLinkTarget::JavaScript(action) = &page_links[3].target else {
        panic!("expected stream JavaScript link action");
    };
    assert!(matches!(action.script, PdfJavaScriptSource::Object(_)));

    assert_eq!(execution.outlines.len(), 1);
    assert_eq!(execution.outlines[0].flags, Some(2));
    assert_eq!(execution.outlines[0].color, Some([0.1, 0.2, 0.3]));
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::JavaScript(action)
            if matches!(&action.script, PdfJavaScriptSource::String(script) if script.as_ref() == b"outline.alert (4)")
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let string_id = objects
        .iter()
        .find_map(|(&id, body)| (body.trim() == pdf_hex(b"app.alert (1)")).then_some(id))
        .expect("JavaScript string object");
    let stream_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("stream\napp.alert (2);") && !body.contains("/Type /Page")).then_some(id)
        })
        .expect("JavaScript stream object");
    let action_object_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Action")
                && body.contains("/S /JavaScript")
                && body.contains(&format!("/JS {stream_id} 0 R")))
            .then_some(id)
        })
        .expect("indirect JavaScript action object");
    let annotations: Vec<&String> = objects
        .values()
        .filter(|body| body.contains("/Type /Annot /Subtype /Link"))
        .collect();
    assert_eq!(annotations.len(), 4, "{objects:?}");
    assert!(
        annotations[0].contains(&format!(
            "/A << /S /JavaScript /JS {string_id} 0 R /Next << /S /JavaScript /JS {} >> >>",
            pdf_hex(b"next.alert (2)")
        )),
        "{}",
        annotations[0]
    );
    assert!(
        annotations[1].contains(&format!(
            "/A << /S /JavaScript /JS {} >>",
            pdf_hex(b"direct.alert (3)")
        )),
        "{}",
        annotations[1]
    );
    assert!(
        annotations[2].contains(&format!("/A {action_object_id} 0 R")),
        "{}",
        annotations[2]
    );
    assert!(
        annotations[3].contains(&format!("/A << /S /JavaScript /JS {stream_id} 0 R >>")),
        "{}",
        annotations[3]
    );
    let outline = objects
        .values()
        .find(|body| body.contains(&format!("/Title {}", pdf_hex(b"Script outline"))))
        .expect("script outline");
    assert!(
        outline.contains(&format!(
            "/A << /S /JavaScript /JS {} >>",
            pdf_hex(b"outline.alert (4)")
        )),
        "{outline}"
    );
    assert!(outline.contains("/F 2"), "{outline}");
}

#[test]
fn ocg_state_actions_emit_grouped_state_preserve_rb_and_relocated_refs() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgc{\the\pdflastobj}
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\pdfobj reserveobjnum \edef\next{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \ocgc {<< /Type /OCG /Name (Layer C) >>}
\immediate\pdfobj useobjnum \next {<< /S /JavaScript /JS (next.state ()) >>}
\immediate\pdfobj useobjnum \act {<< /Type /Action /S /SetOCGState /State [/ON \ocga\space 0 R \ocgb\space 0 R /OFF \ocgc\space 0 R] /PreserveRB false /Next \next\space 0 R >>}
\shipout\hbox{%
  \pdfstartlink user{/Subtype /Link /A << /Type /Action /S /SetOCGState /State [/Toggle \ocga\space 0 R /OFF \ocgb\space 0 R] /PreserveRB true >>}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A \act\space 0 R} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A << /S /SetOCGState /State [/ON \ocgc\space 0 R /Toggle \ocga\space 0 R] >>} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline attr{/F 2 /C [0.2 0.3 0.4]} user{<< /S /SetOCGState /State [/ON \ocgb\space 0 R] >>} count 0 {Layer outline}
\end"#;
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let page_links = links(&execution.pages[0]);
    assert_eq!(page_links.len(), 3);

    let PdfLinkTarget::SetOcgState(action) = &page_links[0].target else {
        panic!("expected direct SetOCGState link action");
    };
    assert_eq!(action.preserve_rb, Some(true));
    assert_eq!(action.changes.len(), 2);
    assert_eq!(action.changes[0].operation, PdfOcgStateOperation::Toggle);
    assert_eq!(action.changes[0].groups.len(), 1);
    assert_eq!(action.changes[1].operation, PdfOcgStateOperation::Off);
    assert_eq!(action.changes[1].groups.len(), 1);
    assert_ne!(action.changes[0].groups[0], action.changes[1].groups[0]);

    assert!(matches!(
        page_links[1].target,
        PdfLinkTarget::ActionObject(_)
    ));
    let PdfLinkTarget::SetOcgState(action) = &page_links[2].target else {
        panic!("expected inline SetOCGState attribute action");
    };
    assert_eq!(action.preserve_rb, None);
    assert_eq!(action.changes.len(), 2);
    assert_eq!(action.changes[0].operation, PdfOcgStateOperation::On);
    assert_eq!(action.changes[1].operation, PdfOcgStateOperation::Toggle);

    assert_eq!(execution.outlines.len(), 1);
    assert_eq!(execution.outlines[0].flags, Some(2));
    assert_eq!(execution.outlines[0].color, Some([0.2, 0.3, 0.4]));
    let PdfOutlineTarget::SetOcgState(action) = &execution.outlines[0].target else {
        panic!("expected SetOCGState outline");
    };
    assert_eq!(action.preserve_rb, None);
    assert_eq!(action.changes.len(), 1);
    assert_eq!(action.changes[0].operation, PdfOcgStateOperation::On);
    assert_eq!(action.changes[0].groups.len(), 1);

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let ocg_id = |name: &[u8]| {
        objects
            .iter()
            .find_map(|(&id, body)| {
                (body.contains("/Type /OCG") && body.contains(&format!("/Name {}", pdf_hex(name))))
                    .then_some(id)
            })
            .unwrap_or_else(|| panic!("missing OCG object {:?}", String::from_utf8_lossy(name)))
    };
    let ocga_id = ocg_id(b"Layer A");
    let ocgb_id = ocg_id(b"Layer B");
    let ocgc_id = ocg_id(b"Layer C");
    let next_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/S /JavaScript")
                && body.contains(&format!("/JS {}", pdf_hex(b"next.state ()"))))
            .then_some(id)
        })
        .expect("chained next JavaScript object");
    let action_object_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Action")
                && body.contains("/S /SetOCGState")
                && body.contains(&format!("/Next {next_id} 0 R")))
            .then_some(id)
        })
        .expect("indirect SetOCGState action object");
    let action_object = &objects[&action_object_id];
    assert!(
        action_object.contains(&format!(
            "/State [/ON {ocga_id} 0 R {ocgb_id} 0 R /OFF {ocgc_id} 0 R]"
        )),
        "{action_object}"
    );
    assert!(
        action_object.contains("/PreserveRB false"),
        "{action_object}"
    );

    let annotations: Vec<&String> = objects
        .values()
        .filter(|body| body.contains("/Type /Annot /Subtype /Link"))
        .collect();
    assert_eq!(annotations.len(), 3, "{objects:?}");
    assert!(
        annotations[0].contains(&format!(
            "/S /SetOCGState /State [ /Toggle {ocga_id} 0 R /OFF {ocgb_id} 0 R] /PreserveRB true"
        )),
        "{}",
        annotations[0]
    );
    assert!(
        annotations[1].contains(&format!("/A {action_object_id} 0 R")),
        "{}",
        annotations[1]
    );
    assert!(
        annotations[2].contains(&format!(
            "/S /SetOCGState /State [ /ON {ocgc_id} 0 R /Toggle {ocga_id} 0 R]"
        )),
        "{}",
        annotations[2]
    );
    assert!(
        !annotations[2].contains("/PreserveRB"),
        "{}",
        annotations[2]
    );

    let outline = objects
        .values()
        .find(|body| body.contains(&format!("/Title {}", pdf_hex(b"Layer outline"))))
        .expect("layer outline");
    assert!(
        outline.contains(&format!(
            "/A << /S /SetOCGState /State [ /ON {ocgb_id} 0 R] >>"
        )),
        "{outline}"
    );
}

#[test]
fn javascript_and_ocg_state_actions_validate_scripts_groups_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\def\\space{ }\n";
    for (action, expected) in [
        ("<< /S /JavaScript >>", "PDF JavaScript action requires /JS"),
        (
            "<< /S /JavaScript /JS /Name >>",
            "PDF JavaScript action /JS requires a string or indirect reference",
        ),
        (
            "<< /S /JavaScript /JS 1 1 R >>",
            "PDF JavaScript action /JS reference requires generation zero",
        ),
        (
            "<< /S /JavaScript /JS (app.alert (1)) /Bogus 1 >>",
            "unsupported or invalid PDF JavaScript action dictionary entry /Bogus",
        ),
        (
            "<< /S /SetOCGState >>",
            "PDF SetOCGState action requires /State",
        ),
        (
            "<< /S /SetOCGState /State (x) >>",
            "PDF SetOCGState action /State requires an array",
        ),
        (
            "<< /S /SetOCGState /State [] >>",
            "PDF SetOCGState action /State requires at least one state sequence",
        ),
        (
            "<< /S /SetOCGState /State [/ON] >>",
            "PDF SetOCGState action /State sequence requires at least one OCG reference",
        ),
        (
            "<< /S /SetOCGState /State [/Bogus 1 0 R] >>",
            "unsupported PDF SetOCGState action /State operation /Bogus",
        ),
        (
            "<< /S /SetOCGState /State [1 0 R] >>",
            "PDF SetOCGState action /State sequences require /ON, /OFF or /Toggle names",
        ),
        (
            "<< /S /SetOCGState /State [/ON (x)] >>",
            "PDF SetOCGState action /State sequence requires at least one OCG reference",
        ),
        (
            "<< /S /SetOCGState /State [/ON 1 1 R] >>",
            "PDF SetOCGState action /State OCG reference requires generation zero",
        ),
        (
            "<< /S /SetOCGState /State [/ON 1 0 R] /PreserveRB 1 >>",
            "PDF SetOCGState action /PreserveRB requires a boolean",
        ),
        (
            "<< /S /SetOCGState /State [/ON 1 0 R] /Bogus 1 >>",
            "unsupported or invalid PDF SetOCGState action dictionary entry /Bogus",
        ),
        (
            "<< /Type /Action /S /JavaScript /JS (x) /Next << /S /JavaScript /JS /Name >> >>",
            "PDF JavaScript action /JS requires a string or indirect reference",
        ),
        (
            "<< /S /SetOCGState /State [/ON 1 0 R] /Next << /S /SetOCGState >> >>",
            "PDF SetOCGState action requires /State",
        ),
    ] {
        let source = format!(
            "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Link /A {action}}}\\vrule width 1pt\\pdfendlink}}\\end"
        );
        let error = execution_error(&source);
        assert!(error.contains(expected), "{action}: {error}");
    }

    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\def\\space{ }\n";
    for (body, expected) in [
        (
            r"\immediate\pdfobj{42}\edef\other{\the\pdflastobj}
\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /JavaScript /JS \other\space 0 R >>}\vrule width 1pt\pdfendlink}\end",
            "PDF JavaScript object reference",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/A << /S /JavaScript /JS 99 0 R >>} user{}\vrule width 1pt\pdfendlink}\end",
            "PDF JavaScript object reference 99 0 R",
        ),
        (
            r"\immediate\pdfobj{42}\edef\other{\the\pdflastobj}
\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /SetOCGState /State [/ON \other\space 0 R] >>}\vrule width 1pt\pdfendlink}\end",
            "PDF OCG object reference",
        ),
        (
            r"\immediate\pdfobj{<< /Type /OCMD >>}\edef\other{\the\pdflastobj}
\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /SetOCGState /State [/ON \other\space 0 R] >>}\vrule width 1pt\pdfendlink}\end",
            "PDF OCG object requires /Type /OCG",
        ),
        (
            r"\immediate\pdfobj{<< /Type /OCG >>}\edef\other{\the\pdflastobj}
\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /SetOCGState /State [/ON \other\space 0 R] >>}\vrule width 1pt\pdfendlink}\end",
            "PDF OCG object requires a name string /Name",
        ),
        (
            r"\immediate\pdfobj{<< /Type /OCG /Name () >>}\edef\other{\the\pdflastobj}
\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /SetOCGState /State [/ON \other\space 0 R] >>}\vrule width 1pt\pdfendlink}\end",
            "PDF OCG object requires a non-empty name string /Name",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /SetOCGState /State [/ON 99 0 R] >>}\vrule width 1pt\pdfendlink}\end",
            "PDF OCG object reference 99 0 R",
        ),
        (
            r"\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}
\immediate\pdfobj useobjnum \act {<< /S /JavaScript /JS \other\space 0 R >>}
\shipout\hbox{\pdfstartlink attr{/A \act\space 0 R} user{}\vrule width 1pt\pdfendlink}\end",
            "PDF action reference",
        ),
        (
            r"\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\pdfobj reserveobjnum \edef\act{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}
\immediate\pdfobj useobjnum \act {<< /S /SetOCGState /State [/ON \other\space 0 R] >>}
\shipout\hbox{\pdfstartlink attr{/A \act\space 0 R} user{}\vrule width 1pt\pdfendlink}\end",
            "PDF action reference",
        ),
    ] {
        let source = format!("{base}{body}");
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
}
