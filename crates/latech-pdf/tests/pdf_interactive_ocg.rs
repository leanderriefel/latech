use latech_core::{
    PdfLinkTarget, PdfOutlineTarget, PdfSubmitFormFile, ShippedPage, ShippedPdfMark, TexEngine,
    TexInputMode,
};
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

fn execution_error(source: &str) -> String {
    let mut engine = engine(source);
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected source error for {source}"),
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

fn annotation_ids(objects: &BTreeMap<u32, String>, page: u32) -> Vec<u32> {
    let Some(rest) = objects[&page].split_once("/Annots [").map(|(_, rest)| rest) else {
        return Vec::new();
    };
    let end = rest.find(']').expect("unterminated annotations");
    let mut ids = Vec::new();
    let tokens: Vec<_> = rest[..end].split_whitespace().collect();
    for window in tokens.windows(3) {
        if window[1] == "0" && window[2] == "R" {
            ids.push(window[0].parse().expect("annotation id"));
        }
    }
    ids
}

fn pdf_hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for &byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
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

#[test]
fn pdfstartlink_user_dictionary_accepts_link_annotation_attributes() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfhorigin=10bp \pdfvorigin=10bp
\shipout\hbox{\pdfdest name{dest} fit
  \pdfstartlink attr{/Border [0 0 2]}
    user{/Type /Annot /Subtype /Link /H /I /C [0.1 0.2 0.3] /F 4
      /Contents (full user attributes) /StructParent 3
      /A << /S /GoTo /D (dest) >>}
    \vrule width 20pt height 8pt depth 0pt\pdfendlink
  \vrule width 1pt height 1pt}
\end"#;
    let execution = execute(source);
    assert!(
        execution.pages.pages()[0]
            .pdf_marks()
            .iter()
            .any(|mark| matches!(
                mark,
                ShippedPdfMark::Destination { name, .. } if name.as_ref() == b"dest"
            )),
        "missing destination mark"
    );
    let page_links = links(&execution.pages.pages()[0]);
    assert_eq!(page_links.len(), 1);
    let link = page_links[0];
    assert_eq!(link.border, Some([0.0, 0.0, 2.0]));
    assert_eq!(link.color, Some([0.1, 0.2, 0.3]));
    assert_eq!(link.highlight, Some("I"));
    assert_eq!(link.flags, Some(4));
    assert_eq!(
        link.contents.as_deref().map(Vec::from),
        Some(b"full user attributes".to_vec())
    );
    assert_eq!(link.struct_parent, Some(3));
    assert!(matches!(
        &link.target,
        PdfLinkTarget::GoTo(name) if name.as_ref() == b"dest"
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 1, "{objects:?}");
    let annotation = &objects[&annotations[0]];
    assert!(
        annotation.contains("/Type /Annot /Subtype /Link"),
        "{annotation}"
    );
    assert!(
        annotation.contains("/Border [ 0.0000000000 0.0000000000 2.0000000000 ]"),
        "{annotation}"
    );
    assert!(
        annotation.contains("/C [ 0.1000000000 0.2000000000 0.3000000000 ]"),
        "{annotation}"
    );
    assert!(annotation.contains("/H /I"), "{annotation}");
    assert!(annotation.contains("/F 4"), "{annotation}");
    assert!(
        annotation.contains(&format!("/Contents {}", pdf_hex(b"full user attributes"))),
        "{annotation}"
    );
    assert!(annotation.contains("/StructParent 3"), "{annotation}");
    assert!(
        annotation.contains("/A << /S /GoTo /D <64657374> >>"),
        "{annotation}"
    );
}

#[test]
fn pdfstartlink_user_dictionary_validates_attribute_conflicts_and_forms() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\def\\space{ }\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink attr{/Border [0 0 1]} user{/Subtype /Link /Border [0 0 2] /A << /S /Named /N /Find >>}\vrule width 1pt\pdfendlink}",
            "PDF link attribute /Border conflicts between attr and user",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/A << /S /Named /N /Find >>} user{/Subtype /Link /A << /S /Named /N /Find >>}\vrule width 1pt\pdfendlink}",
            "PDF link attribute /A conflicts between attr and user",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Link /Border [0 0 1]}\vrule width 1pt\pdfendlink}",
            "expected /Subtype /Link and /A in PDF user action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Link /A (not a dictionary)}\vrule width 1pt\pdfendlink}",
            "missing /A dictionary in PDF user action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Link /A 1 1 R}\vrule width 1pt\pdfendlink}",
            "PDF user action reference requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Link /A << /S /Named /N /Find >> /Bogus 1}\vrule width 1pt\pdfendlink}",
            "unsupported or repeated PDF link attribute /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/Border [0 0 1]} user{}\vrule width 1pt\pdfendlink}",
            "\\pdfstartlink user action requires /A",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
}

#[test]
fn generic_annotations_precede_links_in_page_annots_like_pdftex() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp
\def\space{ }
\shipout\hbox{%
  \pdfstartlink attr{/Border [0 0 0]} user{/Subtype /Link /A << /S /Named /N /Find >>}%
    \vrule width 10pt height 4pt\pdfendlink
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Text /Contents (generic one)}%
  \pdfstartlink attr{/Border [0 0 0]} user{/Subtype /Link /A << /S /Named /N /GoBack >>}%
    \vrule width 10pt height 4pt\pdfendlink
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Text /Contents (generic two)}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 4, "{objects:?}");
    let types: Vec<_> = annotations
        .iter()
        .map(|id| {
            let body = &objects[id];
            if body.contains("/Subtype /Text") {
                "text"
            } else if body.contains("/Subtype /Link") {
                "link"
            } else {
                panic!("unexpected annotation: {body}")
            }
        })
        .collect();
    assert_eq!(types, ["text", "text", "link", "link"], "{objects:?}");
    assert!(
        objects[&annotations[0]].contains(&format!("/Contents {}", pdf_hex(b"generic one"))),
        "{}",
        objects[&annotations[0]]
    );
    assert!(
        objects[&annotations[1]].contains(&format!("/Contents {}", pdf_hex(b"generic two"))),
        "{}",
        objects[&annotations[1]]
    );
}

#[test]
fn acro_form_catalog_emits_direct_indirect_and_object_fields() {
    let direct = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (first)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (second)}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\first\space 0 R \second\space 0 R] /NeedAppearances true >>}
\end"#;
    let mut engine = engine(direct);
    while engine.next().unwrap().is_some() {}
    let catalog = engine.take_pdf_catalog().expect("catalog");
    assert!(matches!(
        catalog.acro_form.as_ref(),
        Some(latech_core::pdf_catalog::PdfAcroFormSource::Direct(form))
            if matches!(&form.fields, latech_core::pdf_catalog::PdfAcroFormFields::Direct(fields) if fields.len() == 2)
                && form.need_appearances == Some(true)
    ));
    let pdf = render(direct);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains(&format!(
            "/AcroForm << /Fields [ {} 0 R {} 0 R ] /NeedAppearances true >>",
            annotations[0], annotations[1]
        )),
        "{catalog}"
    );

    let indirect_fields = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\fields{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (first)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (second)}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \fields {[\first\space 0 R \second\space 0 R]}
\pdfcatalog {/AcroForm << /Fields \fields\space 0 R /NeedAppearances false >>}
\end"#;
    let pdf = render(indirect_fields);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let fields_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("[{} 0 R {} 0 R]", annotations[0], annotations[1]))
                .then_some(id)
        })
        .expect("relocated indirect fields array");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains(&format!(
            "/AcroForm << /Fields {fields_id} 0 R /NeedAppearances false >>"
        )),
        "{catalog}"
    );

    let indirect_form = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\form{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \form {<< /Fields [\field\space 0 R] /NeedAppearances true >>}
\pdfcatalog {/AcroForm \form\space 0 R}
\end"#;
    let pdf = render(indirect_form);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 1, "{objects:?}");
    let form_id = objects
        .iter()
        .find_map(|(&id, body)| {
            let body = compact(body);
            (body.contains(&format!("/Fields [ {} 0 R ]", annotations[0]))
                || body.contains(&format!("/Fields [{} 0 R]", annotations[0])))
            .then_some(id)
            .filter(|_| body.contains("/NeedAppearances true"))
        })
        .expect("relocated indirect AcroForm object");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        catalog.contains(&format!("/AcroForm {form_id} 0 R")),
        "{catalog}"
    );
}

#[test]
fn acro_form_catalog_validates_fields_and_references() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
"#;
    for (body, expected) in [
        (
            r"\pdfcatalog{/AcroForm 42}",
            "PDF catalog /AcroForm requires a dictionary or indirect reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << >>}",
            "PDF AcroForm requires /Fields",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /Bogus 1 >>}",
            "unsupported or invalid PDF AcroForm entry /Bogus",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields 42 >>}",
            "PDF AcroForm /Fields requires an array or indirect reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /NeedAppearances 1 >>}",
            "PDF AcroForm /NeedAppearances requires a boolean",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [] >>}",
            "PDF AcroForm /Fields requires 1..=4096 field references",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field] >>}",
            "PDF AcroForm /Fields entries require indirect field references",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 1 R] >>}",
            "PDF AcroForm /Fields entry requires generation zero",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R \field\space 0 R] >>}",
            "PDF AcroForm /Fields repeats field reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] >>}
\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] >>}",
            "duplicate PDF catalog /AcroForm",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    for (extra, body, expected) in [
        (
            r#"\pdfobj reserveobjnum \edef\bad{\the\pdflastobj}
\immediate\pdfobj useobjnum \bad {42}"#,
            r"\pdfcatalog{/AcroForm \bad\space 0 R}",
            "PDF AcroForm object requires a dictionary",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\fields{\the\pdflastobj}
\immediate\pdfobj useobjnum \fields {42}"#,
            r"\pdfcatalog{/AcroForm << /Fields \fields\space 0 R >>}",
            "PDF AcroForm /Fields object requires an array",
        ),
        (
            r"\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}",
            r"\pdfcatalog{/AcroForm << /Fields [\other\space 0 R] >>}",
            "does not describe an emitted annotation",
        ),
        (
            "",
            r"\pdfcatalog{/AcroForm << /Fields [99 0 R] >>}",
            "PDF reference 99 0 R does not describe an emitted annotation",
        ),
        (
            "",
            r"\pdfcatalog{/AcroForm << /Fields \field\space 0 R >>}",
            "/AcroForm /Fields reference",
        ),
    ] {
        let source = format!("{base}{extra}\n{body}\n\\end");
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }
}

#[test]
fn text_rendering_mode_literal_emits_ocg_colorlink_clipping_sequence() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfhorigin=10bp \pdfvorigin=10bp
\def\space{ }
\shipout\hbox{%
  \pdfliteral page{q 7 Tr}%
  \pdfliteral page{-88888 -88888 99999 99999 re f}%
  \pdfliteral page{0 1 0 0 k 0 1 0 0 K}%
  \pdfliteral page{-88888 -88888 99999 99999 re f}%
  \pdfliteral page{0 g 0 G}%
  \pdfliteral page{0 Tr Q}%
  \vrule width 1pt height 1pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let page = &objects[&pages[0]];
    let content_id = parse_reference_after(page, "/Contents ");
    let content = &objects[&content_id];
    let expected = [
        "q 7 Tr",
        "-88888 -88888 99999 99999 re f",
        "0 1 0 0 k 0 1 0 0 K",
        "0 g 0 G",
        "0 Tr Q",
    ];
    let mut offset = 0;
    for text in expected {
        let position = content[offset..]
            .find(text)
            .unwrap_or_else(|| panic!("missing {text:?} in {content}"))
            + offset;
        assert!(position >= offset, "{content}");
        offset = position + text.len();
    }

    for literal in [
        "Tr", "7.5 Tr", "8 Tr", "-1 Tr", "0 1 Tr", "7 7 Tr", "q 7 Tr",
    ] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{{\pdfliteral page{{{literal}}}\vrule width 1pt height 1pt}}\end"
        );
        let error = render_error(&source);
        assert!(
            error.contains("unsupported or malformed \\pdfliteral drawing operator")
                || error.contains("unmatched q in \\pdfliteral"),
            "{literal}: {error}"
        );
    }
}

#[test]
fn acro_form_extended_entries_emit_and_relocate_direct_and_indirect() {
    let direct = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\helv{\the\pdflastobj}
\pdfobj reserveobjnum \edef\zadb{\the\pdflastobj}
\immediate\pdfobj useobjnum \helv {<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica >>}
\immediate\pdfobj useobjnum \zadb {<< /Type /Font /Subtype /Type1 /Name /ZaDb /BaseFont /ZapfDingbats >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (first) /DA (/Helv 10 Tf 0 g)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (second) /DA (/Helv 10 Tf 0 g)}%
  \xdef\second{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (third)}%
  \xdef\third{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm <<
  /Fields [\first\space 0 R \second\space 0 R \third\space 0 R]
  /CO [\second\space 0 R \first\space 0 R]
  /DR << /Font << /Helv \helv\space 0 R /ZaDb \zadb\space 0 R >> >>
  /DA (/Helv 10 Tf 0 g)
  /NeedAppearances true
>>}
\end"#;
    let mut engine = engine(direct);
    while engine.next().unwrap().is_some() {}
    let catalog = engine.take_pdf_catalog().expect("catalog");
    let Some(latech_core::pdf_catalog::PdfAcroFormSource::Direct(form)) = catalog.acro_form else {
        panic!("expected a direct AcroForm");
    };
    assert!(matches!(
        &form.fields,
        latech_core::pdf_catalog::PdfAcroFormFields::Direct(fields) if fields.len() == 3
    ));
    assert!(matches!(
        &form.calculation_order,
        Some(latech_core::pdf_catalog::PdfAcroFormFields::Direct(order))
            if order.len() == 2 && order[0] != order[1]
    ));
    assert_eq!(
        form.default_appearance.as_deref(),
        Some(b"/Helv 10 Tf 0 g".as_slice())
    );
    assert_eq!(form.need_appearances, Some(true));
    let resources = form.default_resources.as_ref().expect("default resources");
    assert!(resources.keys().any(|key| key == b"Font"));
    assert_eq!(resources.references().count(), 2);

    let pdf = render(direct);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 3, "{objects:?}");
    let helv_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /Helvetica").then_some(id))
        .expect("Helvetica font object");
    let zadb_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /ZapfDingbats").then_some(id))
        .expect("ZapfDingbats font object");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let catalog = compact(catalog);
    let expected = format!(
        "/AcroForm << /Fields [ {} 0 R {} 0 R {} 0 R ] /CO [ {} 0 R {} 0 R ] /DR << /Font << /Helv {helv_id} 0 R /ZaDb {zadb_id} 0 R >> >> /DA {} /NeedAppearances true >>",
        annotations[0],
        annotations[1],
        annotations[2],
        annotations[1],
        annotations[0],
        pdf_hex(b"/Helv 10 Tf 0 g")
    );
    assert!(catalog.contains(&expected), "{catalog}\nmissing {expected}");

    let indirect_co = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (first)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (second)}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfobj reserveobjnum \edef\co{\the\pdflastobj}
\immediate\pdfobj useobjnum \co {[\second\space 0 R \first\space 0 R]}
\pdfcatalog {/AcroForm << /Fields [\first\space 0 R \second\space 0 R] /CO \co\space 0 R >>}
\end"#;
    let pdf = render(indirect_co);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let catalog = compact(catalog);
    assert!(
        catalog.contains(&format!(
            "/Fields [ {} 0 R {} 0 R ]",
            annotations[0], annotations[1]
        )),
        "{catalog}"
    );
    let co_id = parse_reference_after(&catalog, "/CO ");
    let co_body = compact(&objects[&co_id]);
    assert!(
        co_body.contains(&format!("[{} 0 R {} 0 R]", annotations[1], annotations[0])),
        "{co_body}"
    );

    let indirect = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\helv{\the\pdflastobj}
\pdfobj reserveobjnum \edef\zadb{\the\pdflastobj}
\immediate\pdfobj useobjnum \helv {<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica >>}
\immediate\pdfobj useobjnum \zadb {<< /Type /Font /Subtype /Type1 /Name /ZaDb /BaseFont /ZapfDingbats >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (first)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (second)}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfobj reserveobjnum \edef\form{\the\pdflastobj}
\immediate\pdfobj useobjnum \form {<<
  /Fields [\first\space 0 R \second\space 0 R]
  /CO [\second\space 0 R \first\space 0 R]
  /DR << /Font << /Helv \helv\space 0 R /ZaDb \zadb\space 0 R >> /ProcSet [/PDF /Text] >>
  /DA (/Helv 10 Tf 0 g)
  /NeedAppearances false
>>}
\pdfcatalog {/AcroForm \form\space 0 R}
\end"#;
    let pdf = render(indirect);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let helv_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /Helvetica").then_some(id))
        .expect("Helvetica font object");
    let zadb_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /ZapfDingbats").then_some(id))
        .expect("ZapfDingbats font object");
    let form = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/NeedAppearances false") && body.contains("/Fields "))
                .then_some((id, compact(body)))
        })
        .expect("indirect AcroForm object");
    let (form_id, form) = form;
    assert!(
        form.contains(&format!(
            "/Fields [{} 0 R {} 0 R]",
            annotations[0], annotations[1]
        )),
        "{form}"
    );
    assert!(
        form.contains(&format!(
            "/CO [{} 0 R {} 0 R]",
            annotations[1], annotations[0]
        )),
        "{form}"
    );
    assert!(
        form.contains(&format!(
            "/DR << /Font << /Helv {helv_id} 0 R /ZaDb {zadb_id} 0 R >> /ProcSet [/PDF /Text] >>"
        )),
        "{form}"
    );
    assert!(
        form.contains(&format!("/DA {}", pdf_hex(b"/Helv 10 Tf 0 g"))),
        "{form}"
    );
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        compact(catalog).contains(&format!("/AcroForm {form_id} 0 R")),
        "{catalog}"
    );
}

#[test]
fn acro_form_extended_entries_emit_sigflags_quadding_and_indirect_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\helv{\the\pdflastobj}
\pdfobj reserveobjnum \edef\fontdict{\the\pdflastobj}
\immediate\pdfobj useobjnum \helv {<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica >>}
\immediate\pdfobj useobjnum \fontdict {<< /Helv \helv\space 0 R >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (first) /DA (/Helv 10 Tf 0 g)}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (second) /DA (/Helv 10 Tf 0 g)}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm <<
  /Fields [\first\space 0 R \second\space 0 R]
  /SigFlags 3
  /Q 1
  /DR << /Font \fontdict\space 0 R /ProcSet [/PDF /Text] >>
  /DA (/Helv 10 Tf 0 g)
  /NeedAppearances true
>>}
\end"#;
    let mut engine = engine(source);
    while engine.next().unwrap().is_some() {}
    let catalog = engine.take_pdf_catalog().expect("catalog");
    let Some(latech_core::pdf_catalog::PdfAcroFormSource::Direct(form)) = catalog.acro_form else {
        panic!("expected a direct AcroForm");
    };
    assert_eq!(form.sig_flags, Some(3));
    assert_eq!(form.quadding, Some(1));
    let resources = form.default_resources.as_ref().expect("default resources");
    assert!(resources.indirect_reference(b"Font").is_some());
    assert_eq!(resources.references().count(), 1);

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let helv_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /Helvetica").then_some(id))
        .expect("Helvetica font object");
    let fontdict_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Helv {helv_id} 0 R >>")).then_some(id)
        })
        .expect("relocated Font resource dictionary object");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let expected = format!(
        "/AcroForm << /Fields [ {} 0 R {} 0 R ] /DR << /Font {fontdict_id} 0 R /ProcSet [/PDF /Text] >> /DA {} /NeedAppearances true /SigFlags 3 /Q 1 >>",
        annotations[0],
        annotations[1],
        pdf_hex(b"/Helv 10 Tf 0 g")
    );
    assert!(
        compact(catalog).contains(&expected),
        "{catalog}\n{expected}"
    );

    let indirect = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\helv{\the\pdflastobj}
\pdfobj reserveobjnum \edef\fontdict{\the\pdflastobj}
\immediate\pdfobj useobjnum \helv {<< /Type /Font /Subtype /Type1 /Name /Helv /BaseFont /Helvetica >>}
\immediate\pdfobj useobjnum \fontdict {<< /Helv \helv\space 0 R >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Btn /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfobj reserveobjnum \edef\form{\the\pdflastobj}
\immediate\pdfobj useobjnum \form {<<
  /Fields [\field\space 0 R]
  /SigFlags 2
  /Q 0
  /DR << /Font \fontdict\space 0 R >>
>>}
\pdfcatalog {/AcroForm \form\space 0 R}
\end"#;
    let pdf = render(indirect);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 1, "{objects:?}");
    let helv_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/BaseFont /Helvetica").then_some(id))
        .expect("Helvetica font object");
    let fontdict_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Helv {helv_id} 0 R >>")).then_some(id)
        })
        .expect("relocated Font resource dictionary object");
    let form_id = objects
        .iter()
        .find_map(|(&id, body)| {
            let body = compact(body);
            (body.contains("/SigFlags 2") && body.contains("/Q 0") && body.contains("/Fields "))
                .then_some(id)
        })
        .expect("indirect AcroForm object with extended entries");
    let form_body = compact(&objects[&form_id]);
    assert!(
        form_body.contains(&format!("/Fields [{} 0 R]", annotations[0])),
        "{form_body}"
    );
    assert!(
        form_body.contains(&format!("/DR << /Font {fontdict_id} 0 R >>")),
        "{form_body}"
    );
    assert!(form_body.contains("/SigFlags 2"), "{form_body}");
    assert!(form_body.contains("/Q 0"), "{form_body}");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        compact(catalog).contains(&format!("/AcroForm {form_id} 0 R")),
        "{catalog}"
    );
}

#[test]
fn acro_form_extended_entries_validate_dictionaries_and_references() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\fontobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \fontobj {<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
"#;
    for (body, expected) in [
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO 42 >>}",
            "PDF AcroForm /CO requires an array or indirect reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO \field\space 1 R >>}",
            "PDF AcroForm /CO reference requires generation zero",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO [] >>}",
            "PDF AcroForm /CO requires 1..=4096 field references",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO [\field] >>}",
            "PDF AcroForm /CO entries require indirect field references",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO [\field\space 1 R] >>}",
            "PDF AcroForm /CO entry requires generation zero",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /CO [\field\space 0 R \field\space 0 R] >>}",
            "PDF AcroForm /CO repeats field reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR 42 >>}",
            "PDF AcroForm /DR requires a dictionary",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR << /Bogus << >> >> >>}",
            "unsupported or invalid PDF AcroForm /DR entry /Bogus",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR << /Font 42 >> >>}",
            "PDF AcroForm /DR /Font requires a dictionary",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR << /Font << /Helv (bad) >> >> >>}",
            "PDF AcroForm /DR /Font entry /Helv requires a name, dictionary, array or indirect reference",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR << /ProcSet [42] >> >>}",
            "PDF AcroForm /DR /ProcSet requires 1..=64 non-empty names",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DA 42 >>}",
            "PDF AcroForm /DA requires a string",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /SigFlags 4 >>}",
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /SigFlags -1 >>}",
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /SigFlags (x) >>}",
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /Q 3 >>}",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /Q -1 >>}",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /Q (left) >>}",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DR << /Font \field\space 1 R >> >>}",
            "PDF AcroForm /DR /Font reference requires generation zero",
        ),
        (
            r"\pdfcatalog{/AcroForm << /Fields [\field\space 0 R] /DA [/Helv] >>}",
            "PDF AcroForm /DA requires a string",
        ),
    ] {
        let source = format!("{base}{body}\n\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let bad_co = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\badco{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\badco {{42}}\n\
         \\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /CO \\badco\\space 0 R >>}}\n\\end"
    );
    let error = render_error(&bad_co);
    assert!(
        error.contains("PDF AcroForm /CO object requires an array"),
        "{error}"
    );

    let font_as_co = format!(
        "{base}\\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /CO [\\fontobj\\space 0 R] >>}}\n\\end"
    );
    let error = render_error(&font_as_co);
    assert!(
        error.contains("/AcroForm /CO")
            && error.contains("does not describe an emitted annotation"),
        "{error}"
    );

    let missing_dr = format!(
        "{base}\\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /DR << /Font << /Helv 99 0 R >> >> >>}}\n\\end"
    );
    let error = render_error(&missing_dr);
    assert!(
        error.contains("/AcroForm /DR") && error.contains("99 0 R"),
        "{error}"
    );

    let indirect_bad_dr = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\form{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\form {{<< /Fields [\\field\\space 0 R] /DR 42 >>}}\n\
         \\pdfcatalog{{/AcroForm \\form\\space 0 R}}\n\\end"
    );
    let error = render_error(&indirect_bad_dr);
    assert!(
        error.contains("PDF AcroForm /DR requires a dictionary"),
        "{error}"
    );

    let indirect_bad_co = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\form{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\form {{<< /Fields [\\field\\space 0 R] /CO [\\fontobj\\space 0 R] >>}}\n\
         \\pdfcatalog{{/AcroForm \\form\\space 0 R}}\n\\end"
    );
    let error = render_error(&indirect_bad_co);
    assert!(
        error.contains("/CO") && error.contains("does not describe an emitted annotation"),
        "{error}"
    );

    let bad_category_object = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\badcat{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\badcat {{42}}\n\
         \\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /DR << /Font \\badcat\\space 0 R >> >>}}\n\\end"
    );
    let error = render_error(&bad_category_object);
    assert!(
        error.contains("/DR /Font") && error.contains("object requires a dictionary"),
        "{error}"
    );

    let bad_category_entry = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\badcat{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\badcat {{<< /Helv (bad) >>}}\n\
         \\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /DR << /Font \\badcat\\space 0 R >> >>}}\n\\end"
    );
    let error = render_error(&bad_category_entry);
    assert!(
        error.contains("/DR /Font")
            && error.contains("/Helv requires a name, dictionary, array or indirect reference"),
        "{error}"
    );

    let missing_category_reference = format!(
        "{base}\\pdfcatalog{{/AcroForm << /Fields [\\field\\space 0 R] /DR << /Font 99 0 R >> >>}}\n\\end"
    );
    let error = render_error(&missing_category_reference);
    assert!(
        error.contains("/AcroForm /DR") && error.contains("99 0 R"),
        "{error}"
    );
}

#[test]
fn pdfstartlink_widgets_emit_hyperref_style_forms_and_additional_actions() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\def\space{ }
\setbox0=\hbox{\vrule width 5bp height 5bp depth 0bp}
\immediate\pdfxform 0
\edef\formobj{\the\pdflastxform}
\shipout\hbox{%
  \pdfstartlink user{/Subtype /Widget /FT /Tx /T (name) /Ff 0 /Q 0 /F 4
    /BS << /W 1 /S /S >>
    /MK << /BC [1 0 0] /BG [1 1 1] >>
    /DA (/Helv 10 Tf 0 0 0 rg) /DV () /V (hello) /MaxLen 20
    /AP << /N \formobj\space 0 R >>
    /AA << /C << /S /JavaScript /JS (calculate.field) >>
           /Fo << /S /JavaScript /JS (focus.field) >>
           /Bl << /S /JavaScript /JS (blur.field) >> >>}%
    \vrule width 40pt height 10pt depth 0pt\pdfendlink
  \xdef\first{\the\pdflastlink}%
  \pdfstartlink user{/Subtype /Widget /FT /Btn /T (reset) /F 4 /H /P
    /A << /S /ResetForm /Fields [\first\space 0 R] /Flags 1 >>}%
    \vrule width 20pt height 10pt depth 0pt\pdfendlink
  \xdef\second{\the\pdflastlink}%
  \pdfstartlink user{/Subtype /Widget /FT /Btn /T (check) /Ff 1 /AS /Off
    /AA << /Bl << /S /JavaScript /JS (blur.check) >> >>}%
    \vrule width 20pt height 10pt depth 0pt\pdfendlink
  \xdef\third{\the\pdflastlink}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm <<
  /Fields [\first\space 0 R \second\space 0 R \third\space 0 R]
  /CO [\second\space 0 R \first\space 0 R]
  /DA (/Helv 10 Tf 0 g) /NeedAppearances true
>>}
\end"#;
    let execution = execute(source);
    let page_links = links(&execution.pages.pages()[0]);
    assert_eq!(page_links.len(), 3);
    assert!(
        page_links
            .iter()
            .all(|link| link.subtype == latech_core::PdfLinkSubtype::Widget)
    );
    assert!(matches!(page_links[0].target, PdfLinkTarget::NoAction));
    assert!(matches!(page_links[2].target, PdfLinkTarget::NoAction));
    let PdfLinkTarget::ResetForm(reset) = &page_links[1].target else {
        panic!("expected ResetForm widget action");
    };
    assert_eq!(reset.fields, vec![page_links[0].source_id]);
    assert_eq!(reset.flags, Some(1));
    let events: Vec<_> = page_links[0]
        .additional_actions
        .iter()
        .map(|entry| entry.event.as_ref())
        .collect();
    assert_eq!(
        events,
        vec![b"Bl".as_slice(), b"C".as_slice(), b"Fo".as_slice()]
    );
    let entries = page_links[0]
        .entries
        .as_ref()
        .expect("widget generic entries");
    for key in [
        b"FT".as_slice(),
        b"T".as_slice(),
        b"DA".as_slice(),
        b"DV".as_slice(),
        b"V".as_slice(),
        b"AP".as_slice(),
        b"MaxLen".as_slice(),
    ] {
        assert!(
            entries.keys().any(|candidate| candidate == key),
            "missing widget entry /{}",
            String::from_utf8_lossy(key)
        );
    }
    assert!(!entries.keys().any(|key| {
        [
            b"A".as_slice(),
            b"AA".as_slice(),
            b"Rect".as_slice(),
            b"Type".as_slice(),
            b"Subtype".as_slice(),
        ]
        .contains(&key)
    }));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 3, "{objects:?}");
    let first = compact(&objects[&annotations[0]]);
    assert!(
        first.contains("/Type /Annot /Subtype /Widget /Rect"),
        "{first}"
    );
    assert!(!first.contains(" /A "), "{first}");
    assert!(first.contains("/FT /Tx"), "{first}");
    assert!(
        first.contains(&format!("/T {}", pdf_hex(b"name"))),
        "{first}"
    );
    assert!(first.contains("/Ff 0"), "{first}");
    assert!(first.contains("/MaxLen 20"), "{first}");
    assert!(
        first.contains(&format!("/DA {}", pdf_hex(b"/Helv 10 Tf 0 0 0 rg"))),
        "{first}"
    );
    assert!(
        first.contains(&format!("/V {}", pdf_hex(b"hello"))),
        "{first}"
    );
    assert!(first.contains("/BS << /S /S /W 1 >>"), "{first}");
    assert!(
        first.contains("/MK << /BC [1 0 0] /BG [1 1 1] >>"),
        "{first}"
    );
    let form_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Subtype /Form").then_some(id))
        .expect("appearance form object");
    assert!(
        first.contains(&format!("/AP << /N {form_id} 0 R >>")),
        "{first}"
    );
    let aa = format!(
        "/AA << /Bl << /S /JavaScript /JS {} >> /C << /S /JavaScript /JS {} >> /Fo << /S /JavaScript /JS {} >> >>",
        pdf_hex(b"blur.field"),
        pdf_hex(b"calculate.field"),
        pdf_hex(b"focus.field")
    );
    assert!(first.contains(&aa), "{first}\nmissing {aa}");

    let second = compact(&objects[&annotations[1]]);
    assert!(second.contains("/Subtype /Widget"), "{second}");
    assert!(
        second.contains(&format!(
            "/A << /S /ResetForm /Fields [ {} 0 R] /Flags 1 >>",
            annotations[0]
        )),
        "{second}"
    );
    let third = compact(&objects[&annotations[2]]);
    assert!(!third.contains(" /A "), "{third}");
    assert!(third.contains("/Ff 1"), "{third}");
    assert!(third.contains("/AS /Off"), "{third}");
    assert!(
        third.contains(&format!(
            "/AA << /Bl << /S /JavaScript /JS {} >> >>",
            pdf_hex(b"blur.check")
        )),
        "{third}"
    );

    let catalog = compact(
        objects
            .values()
            .find(|body| body.contains("/Type /Catalog"))
            .expect("catalog"),
    );
    for expected in [
        format!(
            "/Fields [ {} 0 R {} 0 R {} 0 R ]",
            annotations[0], annotations[1], annotations[2]
        ),
        format!("/CO [ {} 0 R {} 0 R ]", annotations[1], annotations[0]),
        format!("/DA {}", pdf_hex(b"/Helv 10 Tf 0 g")),
        "/NeedAppearances true".into(),
    ] {
        assert!(catalog.contains(&expected), "{catalog}\nmissing {expected}");
    }
}

#[test]
fn pdfstartlink_widgets_validate_entries_actions_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /Rect [0 0 1 1] /FT /Tx}\vrule width 1pt\pdfendlink}",
            "PDF annotation /Rect is generated automatically",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /Type /Widget /FT /Tx}\vrule width 1pt\pdfendlink}",
            "PDF annotation /Type requires /Annot",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /T (a) /T (b)}\vrule width 1pt\pdfendlink}",
            "duplicate PDF dictionary key",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /AA << /Bogus << /S /ResetForm >> >>}\vrule width 1pt\pdfendlink}",
            "unsupported PDF annotation /AA event /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /AA << >>}\vrule width 1pt\pdfendlink}",
            "PDF annotation /AA requires 1..=32 additional actions",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /AA 1}\vrule width 1pt\pdfendlink}",
            "PDF annotation /AA requires a dictionary",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /A 1 1 R}\vrule width 1pt\pdfendlink}",
            "PDF user action reference requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /AP 1 1 R}\vrule width 1pt\pdfendlink}",
            "PDF object reference 1 1 R requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/Subtype /Link} user{/Subtype /Widget /FT /Tx}\vrule width 1pt\pdfendlink}",
            "PDF link attribute /Subtype conflicts between attr and user",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/AA << /D << /S /ResetForm >> >>} user{/Subtype /Widget /AA << /Fo << /S /ResetForm >> >>}\vrule width 1pt\pdfendlink}",
            "PDF link attribute /AA conflicts between attr and user",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/FT /Tx}\vrule width 1pt\pdfendlink}",
            "expected /Subtype /Link and /A in PDF user action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Tx /A << /S /Bogus >>}\vrule width 1pt\pdfendlink}",
            "unsupported PDF link action",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let dangling = format!(
        "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Widget /FT /Tx /AP 99 0 R}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&dangling);
    assert!(
        error.contains("99 0 R") && error.contains("no emitted source object"),
        "{error}"
    );
}

#[test]
fn pdfstartlink_widgets_emit_submit_form_actions_with_url_filespecs_fields_and_flags() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\def\space{ }
\setbox0=\hbox{\vrule width 5bp height 5bp depth 0bp}
\immediate\pdfxform 0
\edef\formobj{\the\pdflastxform}
\pdfobj reserveobjnum \edef\urlspec{\the\pdflastobj}
\immediate\pdfobj useobjnum \urlspec {<< /Type /Filespec /FS /URL /F (https://example.com/indirect) >>}
\shipout\hbox{%
  \pdfstartlink user{/Subtype /Widget /FT /Btn /T (submit) /Ff 65540 /F 4 /H /P
    /BS << /W 1 /S /S >>
    /MK << /BC [1 0 0] >>
    /AP << /N \formobj\space 0 R >>
    /A << /S /SubmitForm /F << /FS /URL /F (https://example.com/direct) >> /Flags 514 >>}%
    \vrule width 40pt height 10pt depth 0pt\pdfendlink
  \xdef\first{\the\pdflastlink}%
  \pdfstartlink user{/Subtype /Widget /FT /Btn /T (submit-indirect)
    /A << /S /SubmitForm /F \urlspec\space 0 R
            /Fields [\first\space 0 R] /Flags 28 >>}%
    \vrule width 40pt height 10pt depth 0pt\pdfendlink
  \xdef\second{\the\pdflastlink}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\first\space 0 R \second\space 0 R] >>}
\pdfoutline user{<< /S /SubmitForm /F << /FS /URL /F (https://example.com/outline) >> /Flags 256 >>} count 0 {Submit outline}
\end"#;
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
    let page_links = links(&pages[0]);
    assert_eq!(page_links.len(), 2);
    let PdfLinkTarget::SubmitForm(first) = &page_links[0].target else {
        panic!("expected SubmitForm widget action");
    };
    assert!(matches!(
        &first.file,
        PdfSubmitFormFile::Direct(url) if url.as_ref() == b"https://example.com/direct"
    ));
    assert!(first.fields.is_empty());
    assert_eq!(first.flags, Some(514));
    let PdfLinkTarget::SubmitForm(second) = &page_links[1].target else {
        panic!("expected indirect SubmitForm widget action");
    };
    assert!(matches!(second.file, PdfSubmitFormFile::Object(_)));
    assert_eq!(second.fields, vec![page_links[0].source_id]);
    assert_eq!(second.flags, Some(28));
    assert_eq!(outlines.len(), 1);
    let PdfOutlineTarget::SubmitForm(outline) = &outlines[0].target else {
        panic!("expected SubmitForm outline action");
    };
    assert!(matches!(
        &outline.file,
        PdfSubmitFormFile::Direct(url) if url.as_ref() == b"https://example.com/outline"
    ));
    assert_eq!(outline.flags, Some(256));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{objects:?}");
    let first = compact(&objects[&annotations[0]]);
    assert!(
        first.contains(&format!(
            "/A << /S /SubmitForm /F << /FS /URL /F {} >> /Flags 514 >>",
            pdf_hex(b"https://example.com/direct")
        )),
        "{first}"
    );
    let url_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Filespec")
                && body.contains(&format!("/F {}", pdf_hex(b"https://example.com/indirect"))))
            .then_some(id)
        })
        .expect("indirect URL file specification object");
    let second = compact(&objects[&annotations[1]]);
    assert!(
        second.contains(&format!(
            "/A << /S /SubmitForm /F {url_id} 0 R /Fields [ {} 0 R] /Flags 28 >>",
            annotations[0]
        )),
        "{second}"
    );
    let outline = objects
        .values()
        .find(|body| body.contains(&format!("/Title {}", pdf_hex(b"Submit outline"))))
        .expect("SubmitForm outline object");
    assert!(
        outline.contains(&format!(
            "/A << /S /SubmitForm /F << /FS /URL /F {} >> /Flags 256 >>",
            pdf_hex(b"https://example.com/outline")
        )),
        "{outline}"
    );
    let catalog = compact(
        objects
            .values()
            .find(|body| body.contains("/Type /Catalog"))
            .expect("catalog"),
    );
    assert!(
        catalog.contains(&format!(
            "/Fields [ {} 0 R {} 0 R ]",
            annotations[0], annotations[1]
        )),
        "{catalog}"
    );
}

#[test]
fn submit_form_actions_validate_url_filespecs_fields_flags_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\\def\\space{ }\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm action requires a URL file specification dictionary or indirect reference /F",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F (https://example.com) >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm action /F requires a URL file specification dictionary or indirect reference",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /F (x) >> >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm /F file specification requires /FS /URL",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /FS /URL /F () >> >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm /F URL file specification requires a non-empty string /F",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /FS /URL /F (x) >> /Flags -1 >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm action /Flags requires a nonnegative 32-bit integer",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [] >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm action /Fields requires an array of 1..=1024 field references",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [(x)] >>}\vrule width 1pt\pdfendlink}",
            "PDF SubmitForm action /Fields entries require indirect field references",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let dangling_file = format!(
        "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F 99 0 R >>}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&dangling_file);
    assert!(
        error.contains("PDF SubmitForm URL file specification reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );
    let dangling_field = format!(
        "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [99 0 R] >>}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&dangling_field);
    assert!(
        error.contains("PDF reference 99 0 R") && error.contains("no emitted source object"),
        "{error}"
    );
    let bad_indirect_file = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\spec{{\\the\\pdflastobj}}\n\
         \\immediate\\pdfobj useobjnum \\spec {{<< /FS /URL /F (x) /Type /Wrong >>}}\n\
         \\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Widget /FT /Btn /A << /S /SubmitForm /F \\spec\\space 0 R >>}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&bad_indirect_file);
    assert!(
        error.contains("PDF SubmitForm URL file specification reference")
            && error.contains("/Type requires /Filespec"),
        "{error}"
    );
}

#[test]
fn acro_form_hierarchy_and_xfa_emit_and_relocate_direct_and_indirect() {
    let direct = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfpagewidth=200bp \pdfpageheight=100bp
\pdfobj reserveobjnum \edef\group{\the\pdflastobj}
\pdfobj reserveobjnum \edef\template{\the\pdflastobj}
\pdfobj reserveobjnum \edef\datasets{\the\pdflastobj}
\immediate\pdfobj useobjnum \template stream {<xdp:xdp><template/></xdp:xdp>}
\immediate\pdfobj useobjnum \datasets stream {<xfa:datasets/>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (first) /Parent \group\space 0 R}%
  \xdef\first{\the\pdflastannot}%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (second) /Parent \group\space 0 R}%
  \xdef\second{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \group {<< /T (group) /FT /Tx /Kids [\first\space 0 R \second\space 0 R] >>}
\pdfcatalog {/AcroForm <<
  /Fields [\group\space 0 R]
  /CO [\second\space 0 R \first\space 0 R]
  /XFA [ (template) \template\space 0 R (datasets) \datasets\space 0 R ]
  /NeedAppearances true
>>}
\end"#;
    let pdf = render(direct);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 2, "{annotations:?}");
    let first = annotations
        .iter()
        .copied()
        .find(|id| objects[id].contains(&format!("/T {}", pdf_hex(b"first"))))
        .expect("first widget");
    let second = annotations
        .iter()
        .copied()
        .find(|id| objects[id].contains(&format!("/T {}", pdf_hex(b"second"))))
        .expect("second widget");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let group = parse_reference_after(catalog, "/Fields [");
    let template = objects
        .iter()
        .find_map(|(&id, body)| body.contains("<xdp:xdp>").then_some(id))
        .expect("template stream");
    let datasets = objects
        .iter()
        .find_map(|(&id, body)| body.contains("<xfa:datasets/>").then_some(id))
        .expect("datasets stream");
    let expected = compact(&format!(
        "/AcroForm << /Fields [ {group} 0 R ] /CO [ {second} 0 R {first} 0 R ] /NeedAppearances true /XFA [ {} {template} 0 R {} {datasets} 0 R ] >>",
        pdf_hex(b"template"),
        pdf_hex(b"datasets"),
    ));
    assert!(
        compact(catalog).contains(&expected),
        "{catalog}\nmissing {expected}"
    );
    let group_body = compact(&objects[&group]);
    assert!(
        group_body.contains(&format!("/T {}", pdf_hex(b"group"))),
        "{group_body}"
    );
    assert!(group_body.contains("/FT /Tx"), "{group_body}");
    assert!(
        group_body.contains(&format!("{first} 0 R"))
            && group_body.contains(&format!("{second} 0 R")),
        "{group_body}"
    );
    for id in [first, second] {
        let body = compact(&objects[&id]);
        assert!(body.contains(&format!("/Parent {group} 0 R")), "{body}");
    }

    let indirect_form = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\template{\the\pdflastobj}
\pdfobj reserveobjnum \edef\xfa{\the\pdflastobj}
\pdfobj reserveobjnum \edef\form{\the\pdflastobj}
\immediate\pdfobj useobjnum \template stream {<xdp:xdp/>}
\immediate\pdfobj useobjnum \xfa {[ (template) \template\space 0 R ]}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (only)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \form {<< /Fields [\field\space 0 R] /XFA \xfa\space 0 R /DA (/Helv 10 Tf) >>}
\pdfcatalog {/AcroForm \form\space 0 R}
\end"#;
    let pdf = render(indirect_form);
    let objects = parse_pdf_objects(&pdf);
    let pages = page_ids(&objects);
    let annotations = annotation_ids(&objects, pages[0]);
    assert_eq!(annotations.len(), 1, "{annotations:?}");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    let form = parse_reference_after(catalog, "/AcroForm ");
    let form_body = compact(&objects[&form]);
    assert!(
        form_body.contains(&format!("{} 0 R", annotations[0])),
        "{form_body}"
    );
    let xfa = parse_reference_after(&form_body, "/XFA ");
    assert!(
        form_body.contains(&format!("/XFA {xfa} 0 R")),
        "{form_body}"
    );
    let xfa_body = compact(&objects[&xfa]);
    let template = objects
        .iter()
        .find_map(|(&id, body)| body.contains("<xdp:xdp/>").then_some(id))
        .expect("template stream");
    assert!(
        xfa_body.contains(&pdf_hex(b"template")) && xfa_body.contains(&format!("{template} 0 R")),
        "{xfa_body}"
    );

    let direct_stream_xfa = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\template{\the\pdflastobj}
\immediate\pdfobj useobjnum \template stream {<xdp:xdp/>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (only)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /XFA \template\space 0 R >>}
\end"#;
    let pdf = render(direct_stream_xfa);
    let objects = parse_pdf_objects(&pdf);
    let template = objects
        .iter()
        .find_map(|(&id, body)| body.contains("<xdp:xdp/>").then_some(id))
        .expect("template stream");
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog");
    assert!(
        compact(catalog).contains(&format!("/XFA {template} 0 R")),
        "{catalog}"
    );
}

#[test]
fn acro_form_hierarchy_and_xfa_validate_trees_references_and_version() {
    let missing_parent = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (child)}%
  \xdef\child{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids [\child\space 0 R] >>}
\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}
\end"#;
    let error = render_error(missing_parent);
    assert!(
        error.contains("/Fields child field") && error.contains("requires /Parent"),
        "{error}"
    );

    let parent_mismatch = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (child) /Parent \other\space 0 R}%
  \xdef\child{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \other {<< /T (other) /FT /Tx >>}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids [\child\space 0 R] >>}
\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}
\end"#;
    let error = render_error(parent_mismatch);
    assert!(error.contains("does not match containing field"), "{error}");

    let top_level_parent = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Parent \field\space 0 R >>}
\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}
\end"#;
    let error = render_error(top_level_parent);
    assert!(
        error.contains("/Fields top-level reference") && error.contains("must not have /Parent"),
        "{error}"
    );

    let cycle = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\a{\the\pdflastobj}
\pdfobj reserveobjnum \edef\b{\the\pdflastobj}
\immediate\pdfobj useobjnum \b {<< /T (b) /Parent \a\space 0 R /Kids [\a\space 0 R] >>}
\immediate\pdfobj useobjnum \a {<< /T (a) /Kids [\b\space 0 R] >>}
\shipout\hbox{\vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\a\space 0 R] >>}
\end"#;
    let error = render_error(cycle);
    assert!(error.contains("cycle"), "{error}");

    for (extra, body, expected) in [
        (
            r#"\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids 1 >>}"#,
            r#"\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}"#,
            "PDF AcroForm field /Kids requires an array",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids [] >>}"#,
            r#"\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}"#,
            "PDF AcroForm field /Kids requires 1..=4096 references",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids [\field\space 0 R \field\space 0 R] >>}"#,
            r#"\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] >>}"#,
            "PDF AcroForm field /Kids repeats reference",
        ),
    ] {
        let source = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{{ }}
\shipout\hbox{{%
  \pdfannot width 20bp height 10bp depth 0bp {{/Subtype /Widget /FT /Tx /T (field)}}%
  \xdef\field{{\the\pdflastannot}}%
  \vrule width 1pt height 1pt}}
{extra}
{body}
\end"#
        );
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let co_parent = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\parent{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (child) /Parent \parent\space 0 R}%
  \xdef\child{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \parent {<< /T (parent) /FT /Tx /Kids [\child\space 0 R] >>}
\pdfcatalog {/AcroForm << /Fields [\parent\space 0 R] /CO [\parent\space 0 R] >>}
\end"#;
    let error = render_error(co_parent);
    assert!(
        error.contains("/CO entry") && error.contains("must reference a terminal field"),
        "{error}"
    );

    let co_missing_from_tree = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \other {<< /T (other) /FT /Tx >>}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /CO [\other\space 0 R] >>}
\end"#;
    let error = render_error(co_missing_from_tree);
    assert!(
        error.contains("/CO field reference") && error.contains("is not in the /Fields tree"),
        "{error}"
    );

    let bad_xfa_stream = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /XFA [ (template) \field\space 0 R ] >>}
\end"#;
    let error = render_error(bad_xfa_stream);
    assert!(
        error.contains("/XFA packet 0 reference")
            && error.contains("does not describe an emitted PDF stream"),
        "{error}"
    );

    let bad_xfa_object = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\xfa{\the\pdflastobj}
\immediate\pdfobj useobjnum \xfa {<< /Type /Metadata >>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /XFA \xfa\space 0 R >>}
\end"#;
    let error = render_error(bad_xfa_object);
    assert!(
        error.contains("/XFA reference")
            && error.contains("requires a stream or an array of name/stream pairs"),
        "{error}"
    );

    let absent_xfa = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /XFA 99 0 R >>}
\end"#;
    let error = render_error(absent_xfa);
    assert!(
        error.contains("/XFA reference 99 0 R")
            && error.contains("has no emitted source PDF object"),
        "{error}"
    );

    let low_version = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=4
\def\space{ }
\pdfobj reserveobjnum \edef\template{\the\pdflastobj}
\immediate\pdfobj useobjnum \template stream {<xdp:xdp/>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\pdfcatalog {/AcroForm << /Fields [\field\space 0 R] /XFA \template\space 0 R >>}
\end"#;
    let error = render_error(low_version);
    assert!(
        error.contains("PDF 1.5") && error.contains("selected PDF 1.4"),
        "{error}"
    );

    let low_indirect = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=4
\def\space{ }
\pdfobj reserveobjnum \edef\template{\the\pdflastobj}
\pdfobj reserveobjnum \edef\form{\the\pdflastobj}
\immediate\pdfobj useobjnum \template stream {<xdp:xdp/>}
\shipout\hbox{%
  \pdfannot width 20bp height 10bp depth 0bp {/Subtype /Widget /FT /Tx /T (field)}%
  \xdef\field{\the\pdflastannot}%
  \vrule width 1pt height 1pt}
\immediate\pdfobj useobjnum \form {<< /Fields [\field\space 0 R] /XFA \template\space 0 R >>}
\pdfcatalog {/AcroForm \form\space 0 R}
\end"#;
    let error = render_error(low_indirect);
    assert!(
        error.contains("PDF AcroForm /XFA requires PDF 1.5") && error.contains("selected PDF 1.4"),
        "{error}"
    );
}
