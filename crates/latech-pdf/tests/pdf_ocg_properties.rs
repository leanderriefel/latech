use latech_core::{ShippedPage, TexEngine, TexInputMode};
use latech_pdf::execute_source;
use std::collections::BTreeMap;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn execute(source: &str) -> Vec<ShippedPage> {
    let mut engine = engine(source);
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(error) => panic!("source execution failed: {}", error.message),
        }
    }
    let pages = engine.take_shipped_pages();
    let warnings = engine.take_source_map().warnings;
    assert!(warnings.is_empty(), "unexpected warnings: {:?}", warnings);
    pages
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

fn compact(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
fn ocg_catalog_properties_emit_profiles_and_marked_content() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=200bp
\pdfhorigin=10bp \pdfvorigin=10bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgc{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) /Usage << /View << /ViewState /ON >> >> >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \ocgc {<< /Type /OCG /Name (Layer C) >>}
\edef\setup{\pdfpageresources={/Properties << /ocA \ocga\space 0 R /ocB \ocgb\space 0 R /ocC \ocgc\space 0 R >>}}
\setup
\pdfcatalog {/OCProperties <<
  /OCGs [\ocga\space 0 R \ocgb\space 0 R \ocgc\space 0 R]
  /D << /Name (Default) /BaseState /OFF
    /ON [\ocga\space 0 R] /OFF [\ocgb\space 0 R]
    /Order [\ocga\space 0 R [\ocgb\space 0 R \ocgc\space 0 R]]
    /RBGroups [[\ocga\space 0 R \ocgb\space 0 R]]
    /Locked [\ocgc\space 0 R] /ListMode /VisiblePages
    /AS [<< /Event /View /OCGs [\ocga\space 0 R \ocgb\space 0 R] /Category [/View /Print] >>] >>
  /Configs [<< /Name (Alternate) /BaseState /ON /ON [\ocgc\space 0 R] >>]
>>}
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC /ocB BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC /ocC BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}}
\end"#;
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
    let ocga = ocg_id(b"Layer A");
    let ocgb = ocg_id(b"Layer B");
    let ocgc = ocg_id(b"Layer C");
    let catalog_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/Type /Catalog").then_some(id))
        .expect("catalog object");
    let catalog = compact(&objects[&catalog_id]);
    let expected = compact(&format!(
        "/OCProperties << /OCGs [ {ocga} 0 R {ocgb} 0 R {ocgc} 0 R ] /D << \
         /Name {} /BaseState /OFF /ON [ {ocga} 0 R ] /OFF [ {ocgb} 0 R ] \
         /Order [ {ocga} 0 R [ {ocgb} 0 R {ocgc} 0 R ] ] \
         /RBGroups [ [ {ocga} 0 R {ocgb} 0 R ] ] /Locked [ {ocgc} 0 R ] \
         /ListMode /VisiblePages /AS [ << /Event /View /OCGs [ {ocga} 0 R {ocgb} 0 R ] \
         /Category [ /View /Print ] >> ] >> /Configs [ << /Name {} /BaseState /ON \
         /ON [ {ocgc} 0 R ] >> ] >>",
        pdf_hex(b"Default"),
        pdf_hex(b"Alternate"),
    ));
    assert!(
        catalog.contains(&expected),
        "catalog missing expected OCProperties:\n{catalog}\nexpected:\n{expected}"
    );
    let page_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Page ") || body.contains("/Type /Page\n")).then_some(id)
        })
        .expect("page object");
    let page = compact(&objects[&page_id]);
    assert!(
        page.contains(&format!(
            "/Properties << /ocA {ocga} 0 R /ocB {ocgb} 0 R /ocC {ocgc} 0 R >>"
        )),
        "page resources missing OCG properties: {page}"
    );
    let content_id = page
        .split("/Contents ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("page content object");
    let content = &objects[&content_id];
    assert!(content.contains("/OC /ocA BDC"), "{content}");
    assert!(content.contains("/OC /ocB BDC"), "{content}");
    assert!(content.contains("/OC /ocC BDC"), "{content}");
    assert_eq!(content.matches("EMC").count(), 3, "{content}");
    assert_eq!(
        objects
            .values()
            .filter(|body| body.contains("/Type /OCG"))
            .count(),
        3
    );
}

#[test]
fn ocg_catalog_properties_accept_indirect_profiles_and_property_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=200bp
\pdfhorigin=10bp \pdfvorigin=10bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\props{\the\pdflastobj}
\pdfobj reserveobjnum \edef\profile{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \props {<< /ocA \ocga\space 0 R >>}
\immediate\pdfobj useobjnum \profile {<< /OCGs [\ocga\space 0 R] /D << /Name (Indirect) /BaseState /ON >> >>}
\edef\setup{\pdfpageresources={/Properties \props\space 0 R}}
\setup
\pdfcatalog {/OCProperties \profile\space 0 R}
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let ocga = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /OCG")
                && body.contains(&format!("/Name {}", pdf_hex(b"Layer A"))))
            .then_some(id)
        })
        .expect("OCG object");
    let profile = objects
        .iter()
        .find_map(|(&id, body)| body.contains("/OCGs [").then_some(id))
        .expect("indirect OCProperties object");
    let props = objects
        .iter()
        .find_map(|(&id, body)| body.trim_start().starts_with("<< /ocA ").then_some(id))
        .expect("indirect Properties dictionary");
    let catalog = objects
        .iter()
        .find_map(|(_, body)| body.contains("/Type /Catalog").then_some(body))
        .expect("catalog object");
    assert!(
        catalog.contains(&format!("/OCProperties {profile} 0 R")),
        "{catalog}"
    );
    let profile_body = compact(&objects[&profile]);
    assert_eq!(
        profile_body,
        compact(&format!(
            "<< /D << /BaseState /ON /Name {} >> /OCGs [{ocga} 0 R] >>",
            pdf_hex(b"Indirect")
        ))
    );
    assert!(
        compact(&objects[&props]).contains(&format!("/ocA {ocga} 0 R")),
        "{}",
        objects[&props]
    );
    let page = objects
        .iter()
        .find_map(|(_, body)| {
            (body.contains("/Type /Page ") || body.contains("/Type /Page\n")).then_some(body)
        })
        .expect("page object");
    assert!(
        compact(page).contains(&format!("/Properties {props} 0 R")),
        "{page}"
    );
    let content_id = compact(page)
        .split("/Contents ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("page content object");
    assert!(objects[&content_id].contains("/OC /ocA BDC"));
    assert!(objects[&content_id].contains("EMC"));
}

fn ocg_fixture(catalog: &str) -> String {
    format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{{ }}
\pdfobj reserveobjnum \edef\ocga{{\the\pdflastobj}}
\pdfobj reserveobjnum \edef\ocgb{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \ocga {{<< /Type /OCG /Name (Layer A) >>}}
\immediate\pdfobj useobjnum \ocgb {{<< /Type /OCG /Name (Layer B) >>}}
{catalog}
\shipout\hbox{{\vrule width 1pt height 1pt}}
\end"#
    )
}

#[test]
fn ocg_catalog_properties_validate_profiles_and_references() {
    let catalog =
        |properties: &str| ocg_fixture(&format!(r"\pdfcatalog {{/OCProperties {properties}}}"));
    for (source, expected) in [
        (
            catalog("<< /D << >> >>"),
            "PDF /OCProperties requires /OCGs",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] >>"),
            "PDF /OCProperties requires /D",
        ),
        (
            catalog("<< /OCGs [\\ocga] /D << >> >>"),
            "PDF /OCProperties /OCGs entry requires an indirect reference",
        ),
        (
            catalog("<< /OCGs (bad) /D << >> >>"),
            "PDF /OCProperties /OCGs requires an array",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 1 R] /D << >> >>"),
            "PDF /OCProperties /OCGs entry requires generation zero",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /BaseState /Maybe >> >>"),
            "PDF /OCProperties /D /BaseState requires /ON or /OFF",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /Bogus 1 >> >>"),
            "unsupported or invalid PDF /OCProperties /D entry /Bogus",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << >> /Configs [] >>"),
            "PDF /OCProperties /Configs requires at least one configuration dictionary",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << >> /Configs [42] >>"),
            "PDF /OCProperties /Configs entries require dictionaries",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /ON [\\ocgb\\space 0 R] >> >>"),
            "not listed in /OCGs",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /ListMode /Some >> >>"),
            "PDF /OCProperties /D /ListMode requires /AllPages or /VisiblePages",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /AS [<< /Event /Bogus >>] >> >>"),
            "PDF /OCProperties /D /AS entry /Event requires /View, /Print or /Export",
        ),
        (
            catalog("<< /OCGs [\\ocga\\space 0 R] /D << /AS [<< /Event /View >>] >> >>"),
            "PDF /OCProperties /D /AS entry requires /OCGs",
        ),
        (
            catalog("<< /OCGs [] /D << /AS [<< /Event /View /OCGs [] /Category [] >>] >> >>"),
            "PDF /OCProperties /D /AS entry /Category requires at least one name",
        ),
        (
            ocg_fixture(
                r"\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << >> >>}
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << >> >>}",
            ),
            "duplicate PDF catalog /OCProperties",
        ),
    ] {
        let error = execution_error(&source);
        assert!(
            error.contains(expected),
            "expected {expected:?} in error {error:?}"
        );
    }

    for (source, expected) in [
        (
            ocg_fixture(r"\pdfcatalog {/OCProperties << /OCGs [99 0 R] /D << >> >>}"),
            "PDF OCG object reference 99 0 R",
        ),
        (
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}
\pdfcatalog {/OCProperties << /OCGs [\other\space 0 R] /D << >> >>}
\shipout\hbox{\vrule width 1pt height 1pt}\end"
                .to_string(),
            "PDF OCG object reference",
        ),
        (
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {<< /Type /OCG >>}
\pdfcatalog {/OCProperties << /OCGs [\other\space 0 R] /D << >> >>}
\shipout\hbox{\vrule width 1pt height 1pt}\end"
                .to_string(),
            "PDF OCG object requires a name string /Name",
        ),
        (
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\profile{\the\pdflastobj}
\immediate\pdfobj useobjnum \profile {42}
\pdfcatalog {/OCProperties \profile\space 0 R}
\shipout\hbox{\vrule width 1pt height 1pt}\end"
                .to_string(),
            "PDF OCProperties object requires a dictionary",
        ),
        (
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {<< /Type /OCG /Name (Other) >>}
\edef\setup{\pdfpageresources {/Properties << /other \other\space 0 R >>}}
\setup
\shipout\hbox{\pdfliteral{/OC /missing BDC}\vrule width 1pt height 1pt\pdfliteral{EMC}}\end"
                .to_string(),
            "missing PDF literal /Properties resource",
        ),
        (
            r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}
\edef\setup{\pdfpageresources {/Properties << /ocA \other\space 0 R >>}}
\setup
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 1pt height 1pt\pdfliteral{EMC}}\end"
                .to_string(),
            "PDF literal /OC marked content requires an OCG /Properties resource",
        ),
    ] {
        let error = render_error(&source);
        assert!(
            error.contains(expected),
            "expected {expected:?} in error {error:?}"
        );
    }
}

#[test]
fn ocg_catalog_accepts_empty_ocgs_for_rerun_passes() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfcatalog {/OCProperties << /OCGs [] /D << /BaseState /ON /Order [] /OFF [] /AS [<< /Event /View /OCGs [] /Category [/View] >>] >> >>}
\shipout\hbox{\vrule width 1pt height 1pt}\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let catalog = objects
        .iter()
        .find_map(|(_, body)| body.contains("/Type /Catalog").then_some(body))
        .expect("catalog object");
    let compact = compact(catalog);
    assert!(
        compact.contains(
            "/OCProperties << /OCGs [ ] /D << /BaseState /ON /OFF [ ] /Order [ ] /AS [ << /Event /View /OCGs [ ] /Category [ /View ] >> ] >> >>"
        ),
        "{compact}"
    );
}

#[test]
fn ocg_marked_content_accepts_form_property_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\setbox0=\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 5pt height 5pt depth 0pt\pdfliteral{EMC}}
\pdfxform resources{/Properties << /ocA \ocga\space 0 R >>} 0
\shipout\hbox{\pdfrefxform \the\pdflastxform}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let form = objects
        .iter()
        .find_map(|(_, body)| body.contains("/Subtype /Form").then_some(body))
        .expect("form object");
    assert!(form.contains("/Properties"), "{form}");
    assert!(form.contains("/ocA "), "{form}");
    let content_id = form
        .split("/Contents ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok());
    if let Some(content_id) = content_id {
        assert!(objects[&content_id].contains("/OC /ocA BDC"));
    } else {
        // Form content is written as a stream object; scan all non-form objects.
        assert!(
            objects.values().any(|body| body.contains("/OC /ocA BDC")),
            "form content missing OCG marked content"
        );
    }
}

#[test]
fn marked_content_depends_on_the_shipped_page_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\edef\setup{\pdfpageresources {/Properties << /ocA \ocga\space 0 R >>}}
\setup
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 1pt height 1pt\pdfliteral{EMC}}
{\edef\setup{\pdfpageresources {}} \setup
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 1pt height 1pt\pdfliteral{EMC}}}
\end"#;
    let engine_pages = execute(source);
    assert_eq!(engine_pages.len(), 2);
    let error = render_error(source);
    assert!(
        error.contains("missing PDF literal /Properties resource")
            || error.contains("missing PDF literal resources"),
        "{error}"
    );
}

#[test]
fn ocg_usage_entries_validate_and_preserve_standard_categories() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=150bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) /Usage <<
  /View << /ViewState /ON >>
  /Print << /PrintState /OFF /Subtype /Watermark >>
  /Export << /ExportState /ON >>
  /Zoom << /min 0.5 /max 2.5 >>
  /Language << /Lang (en-US) /Preferred /ON >>
  /User << /Type /Ind /Name [(Alice) (Bob)] >>
  /PageElement << /Subtype /BG >>
  /CreatorInfo << /Creator (Latech) /Subtype /Artwork /Vendor (Example) >>
>> >>}
\edef\setup{\pdfpageresources={/Properties << /ocA \ocga\space 0 R >>}}
\setup
\pdfcatalog {/OCProperties <<
  /OCGs [\ocga\space 0 R]
  /D << /BaseState /ON /ON [\ocga\space 0 R] /AS [
    << /Event /View /OCGs [\ocga\space 0 R]
       /Category [/View /Print /Export /Zoom /Language /User /PageElement /CreatorInfo] >>
  ] >>
>>}
\shipout\hbox{\pdfliteral{/OC /ocA BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC << /Type /OCG /Name (Inline) /Usage << /View << /ViewState /OFF >> /Print << /PrintState /ON >> >> >> BDC}%
  \vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let ocga = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /OCG")
                && body.contains(&format!("/Name {}", pdf_hex(b"Layer A"))))
            .then_some(id)
        })
        .expect("OCG object");
    let ocga_body = compact(&objects[&ocga]);
    for expected in [
        "/Usage <<".to_string(),
        "/View << /ViewState /ON >>".to_string(),
        "/Print << /PrintState /OFF /Subtype /Watermark >>".to_string(),
        "/Export << /ExportState /ON >>".to_string(),
        "/Zoom << /max 2.5 /min 0.5 >>".to_string(),
        format!("/Language << /Lang {} /Preferred /ON >>", pdf_hex(b"en-US")),
        format!(
            "/User << /Name [{} {}] /Type /Ind >>",
            pdf_hex(b"Alice"),
            pdf_hex(b"Bob")
        ),
        "/PageElement << /Subtype /BG >>".to_string(),
        format!(
            "/CreatorInfo << /Creator {} /Subtype /Artwork /Vendor {} >>",
            pdf_hex(b"Latech"),
            pdf_hex(b"Example")
        ),
    ] {
        assert!(ocga_body.contains(&expected), "{ocga_body}");
    }
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    let catalog = compact(catalog);
    assert!(
        catalog.contains(
            "/Category [ /View /Print /Export /Zoom /Language /User /PageElement /CreatorInfo ]"
        ),
        "{catalog}"
    );
    let page = objects
        .values()
        .find(|body| body.contains("/Type /Page "))
        .or_else(|| objects.values().find(|body| body.contains("/Type /Page\n")))
        .expect("page object");
    let content_id = compact(page)
        .split("/Contents ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("page content object");
    let content = &objects[&content_id];
    assert!(
        content.contains(
            "/OC << /Type /OCG /Name (Inline) /Usage << /View << /ViewState /OFF >> /Print << /PrintState /ON >> >> >> BDC"
        ),
        "{content}"
    );
}

#[test]
fn ocg_usage_rejects_malformed_entries_and_categories() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
"#;
    let source = |usage: &str| {
        format!(
            r#"{base}\pdfobj reserveobjnum \edef\ocga{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \ocga {{<< /Type /OCG /Name (Layer A) {usage} >>}}
\pdfcatalog {{/OCProperties << /OCGs [\ocga\space 0 R] /D << /ON [\ocga\space 0 R] >> >>}}
\shipout\hbox{{\vrule width 1pt height 1pt}}\end"#
        )
    };
    for (usage, expected) in [
        ("/Usage 1", "/Usage requires a dictionary"),
        (
            "/Usage << /Bogus << >> >>",
            "unsupported or invalid PDF OCG object /Usage entry /Bogus",
        ),
        (
            "/Usage << /View << /ViewState /Maybe >> >>",
            "/Usage /View /ViewState requires /ON or /OFF",
        ),
        (
            "/Usage << /View << /ViewState /ON /Extra 1 >> >>",
            "unsupported or invalid PDF OCG object /Usage /View entry /Extra",
        ),
        (
            "/Usage << /Print << /PrintState 1 >> >>",
            "/Usage /Print /PrintState requires /ON or /OFF",
        ),
        (
            "/Usage << /Print << /Subtype () >> >>",
            "/Usage /Print /Subtype requires a nonempty name",
        ),
        (
            "/Usage << /Export << >> >>",
            "/Usage /Export requires /ExportState",
        ),
        (
            "/Usage << /Zoom << >> >>",
            "/Usage /Zoom requires /min or /max",
        ),
        (
            "/Usage << /Zoom << /min -1 >> >>",
            "/Usage /Zoom /min requires a finite nonnegative number",
        ),
        (
            "/Usage << /Zoom << /min 2 /max 1 >> >>",
            "/Usage /Zoom requires /min less than or equal to /max",
        ),
        (
            "/Usage << /Language << /Lang () >> >>",
            "/Usage /Language /Lang requires a nonempty string",
        ),
        (
            "/Usage << /Language << /Lang (en-US) /Preferred /Maybe >> >>",
            "/Usage /Language /Preferred requires /ON or /OFF",
        ),
        (
            "/Usage << /User << /Type /Ind >> >>",
            "/Usage /User requires /Name",
        ),
        (
            "/Usage << /User << /Type /Ind /Name [] >> >>",
            "/Usage /User /Name requires a nonempty string or array of strings",
        ),
        (
            "/Usage << /User << /Type /Ind /Name [(A) 1] >> >>",
            "/Usage /User /Name entries require nonempty strings",
        ),
        (
            "/Usage << /PageElement << /Subtype /Bad >> >>",
            "/Usage /PageElement /Subtype requires /HF, /FG, /BG or /L",
        ),
        (
            "/Usage << /CreatorInfo << /Subtype /Artwork >> >>",
            "/Usage /CreatorInfo requires /Creator",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) /Subtype () >> >>",
            "/Usage /CreatorInfo /Subtype requires a nonempty name",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) /Subtype /Artwork /Vendor 1 0 R >> >>",
            "/Usage /CreatorInfo cannot contain indirect references",
        ),
    ] {
        let error = render_error(&source(usage));
        assert!(error.contains(expected), "{usage}: {error}");
    }

    let category = format!(
        r#"{base}\pdfobj reserveobjnum \edef\ocga{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \ocga {{<< /Type /OCG /Name (Layer A) >>}}
\pdfcatalog {{/OCProperties << /OCGs [\ocga\space 0 R] /D << /AS [
  << /Event /View /OCGs [\ocga\space 0 R] /Category [/Bogus] >>
] >> >>}}
\shipout\hbox{{\vrule width 1pt height 1pt}}\end"#
    );
    let error = execution_error(&category);
    assert!(
        error.contains("/Category entry /Bogus is not a standard usage category"),
        "{error}"
    );

    let inline_base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfliteral direct{/OC << /Type /OCG /Name (A) /Usage << /View << /ViewState /Maybe >> >> >> BDC}\vrule width 1pt\pdfliteral direct{EMC}}\end"#;
    let error = render_error(inline_base);
    assert!(
        error.contains("/Usage /View /ViewState requires /ON or /OFF"),
        "{error}"
    );

    let resource = format!(
        r#"{base}\pdfobj reserveobjnum \edef\ocga{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \ocga {{<< /Type /OCG /Name (A) /Usage << /View << /ViewState /Maybe >> >> >>}}
\edef\setup{{\pdfpageresources {{/Properties << /ocA \ocga\space 0 R >>}}}}
\setup
\shipout\hbox{{\pdfliteral{{/OC /ocA BDC}}\vrule width 1pt height 1pt\pdfliteral{{EMC}}}}\end"#
    );
    let error = render_error(&resource);
    assert!(
        error.contains("/Usage /View /ViewState requires /ON or /OFF"),
        "{error}"
    );
}
