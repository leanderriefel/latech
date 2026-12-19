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
    render_result(source).expect("source PDF rendering")
}

fn render_result(source: &str) -> Result<Vec<u8>, String> {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine)
        .map_err(|error| error.error.message)
        .map_err(|message| format!("execution: {message}"))?;
    job.pages
        .render(&[], Default::default())
        .map_err(|message| format!("render: {message}"))
}

fn render_error(source: &str) -> String {
    match render_result(source) {
        Ok(_) => panic!("expected PDF generation to fail"),
        Err(error) => error,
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

fn ocg_id(objects: &BTreeMap<u32, String>, name: &[u8]) -> u32 {
    objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /OCG") && body.contains(&format!("/Name {}", pdf_hex(name))))
                .then_some(id)
        })
        .unwrap_or_else(|| panic!("missing OCG object {:?}", String::from_utf8_lossy(name)))
}

fn catalog_body(objects: &BTreeMap<u32, String>) -> String {
    objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object")
        .clone()
}

#[test]
fn ocmd_property_resources_inline_oc_dictionaries_and_intent_emit() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=10bp \pdfvorigin=10bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocmdpolicy{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocmdve{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \ocmdpolicy {<< /Type /OCMD /P /AllOn /OCGs [\ocga\space 0 R \ocgb\space 0 R] >>}
\immediate\pdfobj useobjnum \ocmdve {<< /Type /OCMD /P /AnyOn /OCGs [\ocga\space 0 R \ocgb\space 0 R] /VE [/And [/Not \ocga\space 0 R] \ocgb\space 0 R] >>}
\edef\setup{\pdfpageresources={/Properties << /allOn \ocmdpolicy\space 0 R /ve \ocmdve\space 0 R >>}}
\setup
\pdfcatalog {/OCProperties <<
  /OCGs [\ocga\space 0 R \ocgb\space 0 R]
  /D << /Name (Default) /BaseState /ON /ON [\ocga\space 0 R] /OFF [\ocgb\space 0 R] /Intent [/View /Design] >>
  /Configs [<< /Name (Alt) /BaseState /OFF /Intent /View >>]
>>}
\shipout\hbox{\pdfliteral{/OC /allOn BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC /ve BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC << /Type /OCG /Name (Inline Layer) >> BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}%
  \pdfliteral{/OC << /Type /OCMD /P /AnyOff /OCGs [<< /Type /OCG /Name (Nested A) >> << /Type /OCG /Name (Nested B) >>] >> BDC}\vrule width 10pt height 4pt depth 0pt\pdfliteral{EMC}}
\end"#;
    let pages = execute(source);
    assert_eq!(pages.len(), 1);
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let ocga = ocg_id(&objects, b"Layer A");
    let ocgb = ocg_id(&objects, b"Layer B");
    let policy = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /OCMD") && body.contains("/P /AllOn")).then_some(id)
        })
        .expect("AllOn OCMD object");
    let ve = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /OCMD") && body.contains("/VE [")).then_some(id)
        })
        .expect("visibility-expression OCMD object");
    let policy_body = compact(&objects[&policy]);
    assert!(
        policy_body.contains(&format!("/OCGs [{ocga} 0 R {ocgb} 0 R]")),
        "{policy_body}"
    );
    let ve_body = compact(&objects[&ve]);
    assert!(
        ve_body.contains(&format!("/VE [/And [/Not {ocga} 0 R] {ocgb} 0 R]")),
        "{ve_body}"
    );
    let catalog = compact(&catalog_body(&objects));
    assert!(
        catalog.contains(&format!(
            "/D << /Name {} /Intent [ /View /Design ] /BaseState /ON /ON [ {ocga} 0 R ] /OFF [ {ocgb} 0 R ] >>",
            pdf_hex(b"Default")
        )),
        "{catalog}"
    );
    assert!(
        catalog.contains(&format!(
            "/Configs [ << /Name {} /Intent /View /BaseState /OFF >> ]",
            pdf_hex(b"Alt")
        )),
        "{catalog}"
    );
    let page = objects
        .iter()
        .find_map(|(_, body)| {
            (body.contains("/Type /Page ") || body.contains("/Type /Page\n")).then_some(body)
        })
        .expect("page object");
    let page = compact(page);
    assert!(
        page.contains(&format!("/allOn {policy} 0 R /ve {ve} 0 R")),
        "{page}"
    );
    let content_id = page
        .split("/Contents ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("page content object");
    let content = &objects[&content_id];
    assert!(content.contains("/OC /allOn BDC"), "{content}");
    assert!(content.contains("/OC /ve BDC"), "{content}");
    assert!(
        content.contains("/OC << /Type /OCG /Name (Inline Layer) >> BDC"),
        "{content}"
    );
    assert!(
        content.contains(
            "/OC << /Type /OCMD /P /AnyOff /OCGs [<< /Type /OCG /Name (Nested A) >> << /Type /OCG /Name (Nested B) >>] >> BDC"
        ),
        "{content}"
    );
    assert_eq!(content.matches("EMC").count(), 4, "{content}");
}

#[test]
fn ocmd_accepts_form_property_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocmb{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocmb {<< /Type /OCMD /P /AllOn /OCGs [\ocga\space 0 R] >>}
\setbox0=\hbox{\pdfliteral{/OC /allOn BDC}\vrule width 5pt height 5pt depth 0pt\pdfliteral{EMC}}
\pdfxform resources{/Properties << /allOn \ocmb\space 0 R >>} 0
\shipout\hbox{\pdfrefxform \the\pdflastxform}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let form = objects
        .iter()
        .find_map(|(_, body)| body.contains("/Subtype /Form").then_some(body))
        .expect("form object");
    assert!(form.contains("/Properties"), "{form}");
    assert!(form.contains("/allOn "), "{form}");
    assert!(
        objects.values().any(|body| body.contains("/OC /allOn BDC")),
        "form content missing OCMD marked content"
    );
}

#[test]
fn oc_properties_accept_indirect_configurations_arrays_and_intent() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=10bp \pdfvorigin=10bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\registry{\the\pdflastobj}
\pdfobj reserveobjnum \edef\off{\the\pdflastobj}
\pdfobj reserveobjnum \edef\order{\the\pdflastobj}
\pdfobj reserveobjnum \edef\rb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\usage{\the\pdflastobj}
\pdfobj reserveobjnum \edef\defaultcfg{\the\pdflastobj}
\pdfobj reserveobjnum \edef\altcfg{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \registry {[\ocga\space 0 R \ocgb\space 0 R]}
\immediate\pdfobj useobjnum \off {[\ocgb\space 0 R]}
\immediate\pdfobj useobjnum \order {[\ocga\space 0 R [\ocgb\space 0 R]]}
\immediate\pdfobj useobjnum \rb {[[\ocga\space 0 R \ocgb\space 0 R]]}
\immediate\pdfobj useobjnum \usage {[<< /Event /View /OCGs \registry\space 0 R /Category [/View] >>]}
\immediate\pdfobj useobjnum \defaultcfg {<< /Name (Indirect Default) /Intent [/View /Design] /BaseState /ON /OFF \off\space 0 R /Order \order\space 0 R /RBGroups \rb\space 0 R /AS \usage\space 0 R >>}
\immediate\pdfobj useobjnum \altcfg {<< /Name (Indirect Alt) /BaseState /OFF /ON \registry\space 0 R /Intent /View >>}
\pdfcatalog {/OCProperties << /OCGs \registry\space 0 R /D \defaultcfg\space 0 R /Configs [\altcfg\space 0 R << /Name (Direct Alt) /BaseState /ON >>] >>}
\shipout\hbox{\vrule width 10pt height 4pt depth 0pt}
\end"#;
    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let ocga = ocg_id(&objects, b"Layer A");
    let ocgb = ocg_id(&objects, b"Layer B");
    let registry = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            (compact.starts_with(&format!("[{ocga} 0 R {ocgb} 0 R]"))).then_some(id)
        })
        .expect("indirect OCG registry array object");
    let defaultcfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Indirect Default")))
                .then_some(id)
        })
        .expect("indirect default configuration object");
    let altcfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Indirect Alt")))
                .then_some(id)
        })
        .expect("indirect alternate configuration object");
    let rb = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            compact
                .starts_with(&format!("[[{ocga} 0 R {ocgb} 0 R]]"))
                .then_some(id)
        })
        .expect("indirect RBGroups array object");
    let usage = objects
        .iter()
        .find_map(|(&id, body)| {
            let compact = compact(body);
            compact
                .starts_with(&format!(
                    "[<< /Category [/View] /Event /View /OCGs {registry} 0 R >>]"
                ))
                .then_some(id)
        })
        .expect("indirect usage application array object");
    let default_body = compact(&objects[&defaultcfg]);
    assert!(
        default_body.contains(&format!("/AS {usage} 0 R")),
        "{default_body}"
    );
    assert!(
        default_body.contains(&format!("/RBGroups {rb} 0 R")),
        "{default_body}"
    );
    assert!(
        default_body.contains("/Intent [/View /Design]"),
        "{default_body}"
    );
    let catalog = compact(&catalog_body(&objects));
    assert!(
        catalog.contains(&format!(
            "/OCProperties << /OCGs {registry} 0 R /D {defaultcfg} 0 R /Configs [ {altcfg} 0 R << /Name {} /BaseState /ON >> ] >>",
            pdf_hex(b"Direct Alt")
        )),
        "{catalog}"
    );
    let ocgs = objects[&registry].as_str();
    assert_eq!(compact(ocgs), format!("[{ocga} 0 R {ocgb} 0 R]"));
}

#[test]
fn ocmd_and_oc_properties_validate_memberships_intents_and_references() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocmd{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
"#;
    for (body, expected) in [
        (
            "<< /Name (Not an OCMD) >>",
            "PDF OCMD object requires /Type /OCMD",
        ),
        (
            "<< /Type /OCMD /P /Bogus >>",
            "PDF OCMD object /P requires /AllOn, /AnyOn, /AnyOff or /AllOff",
        ),
        (
            "<< /Type /OCMD /P 1 >>",
            "PDF OCMD object /P requires /AllOn, /AnyOn, /AnyOff or /AllOff",
        ),
        (
            "<< /Type /OCMD /OCGs (x) >>",
            "PDF OCMD object /OCGs requires an OCG dictionary or array",
        ),
        (
            "<< /Type /OCMD /OCGs [42] >>",
            "PDF OCMD object /OCGs entries require OCG dictionaries or indirect references",
        ),
        (
            "<< /Type /OCMD /VE (x) >>",
            "PDF OCMD object /VE requires an array",
        ),
        (
            "<< /Type /OCMD /VE [] >>",
            "PDF OCMD object /VE requires an operator and operands",
        ),
        (
            "<< /Type /OCMD /VE [/And] >>",
            "PDF OCMD object /VE /And requires at least one operand",
        ),
        (
            "<< /Type /OCMD /VE [/Not 1 0 R 2 0 R] >>",
            "PDF OCMD object /VE /Not requires exactly one operand",
        ),
        (
            "<< /Type /OCMD /VE [/Bogus 1 0 R] >>",
            "PDF OCMD object /VE operator requires /And, /Or or /Not, not /Bogus",
        ),
        (
            "<< /Type /OCMD /Bogus 1 >>",
            "unsupported or invalid PDF OCMD object entry /Bogus",
        ),
    ] {
        let source = format!(
            "{base}\\immediate\\pdfobj useobjnum \\ocmd {{{body}}}
\\edef\\setup{{\\pdfpageresources {{/Properties << /m \\ocmd\\space 0 R >>}}}}
\\setup
\\shipout\\hbox{{\\pdfliteral{{/OC /m BDC}}\\vrule width 1pt height 1pt\\pdfliteral{{EMC}}}}\\end"
        );
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    for (extra, body, expected) in [
        (
            r"\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \other {42}"
                .to_string(),
            r"\immediate\pdfobj useobjnum \ocmd {<< /Type /OCMD /OCGs [\other\space 0 R] >>}",
            "PDF OCMD references invalid OCG object",
        ),
        (
            String::new(),
            r"\immediate\pdfobj useobjnum \ocmd {<< /Type /OCMD /OCGs [\ocmd\space 0 R] >>}",
            "PDF OCMD references invalid OCG object",
        ),
        (
            String::new(),
            r"\immediate\pdfobj useobjnum \ocmd {<< /Type /OCMD /VE [/Not \ocmd\space 0 R] >>}",
            "PDF OCMD references invalid OCG object",
        ),
    ] {
        let source = format!(
            "{base}{extra}
{body}
\\edef\\setup{{\\pdfpageresources {{/Properties << /m \\ocmd\\space 0 R >>}}}}
\\setup
\\shipout\\hbox{{\\pdfliteral{{/OC /m BDC}}\\vrule width 1pt height 1pt\\pdfliteral{{EMC}}}}\\end"
        );
        let error = render_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    for (literal, expected) in [
        (
            "/OC << /Type /Bogus >> BDC",
            "inline PDF optional-content dictionary requires /Type /OCG or /Type /OCMD",
        ),
        (
            "/OC << /Type /OCG /Name () >> BDC",
            "PDF OCG object requires a non-empty name string /Name",
        ),
        (
            "/OC << /Type /OCMD /P /Bogus >> BDC",
            "inline PDF optional-content dictionary /P requires /AllOn, /AnyOn, /AnyOff or /AllOff",
        ),
        (
            "/OC << /Type /OCMD /VE [/Not] >> BDC",
            "inline PDF optional-content dictionary /VE /Not requires exactly one operand",
        ),
        (
            "/OC << /Type /OCMD /OCGs [1 0 R] >> BDC",
            "invalid marked content in \\pdfliteral",
        ),
    ] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{{\pdfliteral direct{{{literal}}}\vrule width 1pt\pdfliteral direct{{EMC}}}}\end"
        );
        let error = render_error(&source);
        assert!(error.contains(expected), "{literal}: {error}");
    }
}

#[test]
fn oc_properties_validate_indirect_arrays_configurations_and_intent() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\other{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \other {42}
"#;
    let source =
        |body: &str| format!("{base}{body}\\shipout\\hbox{{\\vrule width 1pt height 1pt}}\\end");
    for (body, expected) in [
        (
            r"\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /Intent [] >> >>}",
            "PDF /OCProperties /D /Intent requires at least one name",
        ),
        (
            r"\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /Intent 42 >> >>}",
            "PDF /OCProperties /D /Intent requires a name or array of names",
        ),
        (
            r"\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /Intent [/View 42] >> >>}",
            "PDF /OCProperties /D /Intent entries require names",
        ),
        (
            r"\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /Intent / >> >>}",
            "PDF /OCProperties /D /Intent requires a name or array of names",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\off{\the\pdflastobj}
\immediate\pdfobj useobjnum \off {[]}
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /OFF \off\space 0 R >>
/Configs [<< /ON [\ocgb\space 0 R] >>] >>}"#,
            "not listed in /OCGs",
        ),
    ] {
        let error = execution_error(&source(body));
        assert!(error.contains(expected), "{expected}: {error}");
    }

    for (body, expected) in [
        (
            r#"\pdfobj reserveobjnum \edef\bad{\the\pdflastobj}
\immediate\pdfobj useobjnum \bad {42}
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D \bad\space 0 R >>}"#,
            "PDF OC configuration object requires a dictionary",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\profile{\the\pdflastobj}
\immediate\pdfobj useobjnum \profile {<< /OCGs \ocga\space 0 R /D << >> >>}
\pdfcatalog {/OCProperties \profile\space 0 R}"#,
            "PDF OC array object requires an array",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\cfg{\the\pdflastobj}
\immediate\pdfobj useobjnum \cfg {<< /ON [\ocgb\space 0 R] >>}
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D \cfg\space 0 R >>}"#,
            "not listed in /OCGs",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\profile{\the\pdflastobj}
\immediate\pdfobj useobjnum \profile {<< /OCGs [\ocga\space 0 R \ocga\space 0 R] /D << >> >>}
\pdfcatalog {/OCProperties \profile\space 0 R}"#,
            "repeats OCG reference",
        ),
        (
            r#"\pdfobj reserveobjnum \edef\profile{\the\pdflastobj}
\immediate\pdfobj useobjnum \profile {<< /OCGs [\other\space 0 R] /D << >> >>}
\pdfcatalog {/OCProperties \profile\space 0 R}"#,
            "PDF OCG object reference",
        ),
    ] {
        let error = render_error(&source(body));
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn visibility_expressions_require_pdf_16() {
    let base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=200bp \pdfpageheight=100bp
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocgb{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ve{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocgb {<< /Type /OCG /Name (Layer B) >>}
\immediate\pdfobj useobjnum \ve {<< /Type /OCMD /P /AnyOn /OCGs [\ocga\space 0 R \ocgb\space 0 R] /VE [/Or [/And \ocga\space 0 R \ocgb\space 0 R] [/Not \ocgb\space 0 R]] >>}
\edef\setup{\pdfpageresources={/Properties << /ve \ve\space 0 R >>}}
\setup
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R \ocgb\space 0 R] /D << /BaseState /ON /OFF [\ocgb\space 0 R] >> >>}
\shipout\hbox{\pdfliteral{/OC /ve BDC}VE visible\pdfliteral{EMC}\vrule width 1pt height 1pt}
\end"#;
    let versioned = |minor: u32| format!("\\pdfminorversion={minor}\n{base}");
    let error = render_error(&versioned(5));
    assert!(
        error.contains("PDF optional content /VE requires PDF 1.6"),
        "{error}"
    );
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.5"),
        "{error}"
    );
    let pdf = render(&versioned(6));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.6"), "{text}");
    assert!(text.contains("/VE "), "{text}");

    let without_ve = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfminorversion=5
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ocmb{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ocmb {<< /Type /OCMD /P /AllOn /OCGs [\ocga\space 0 R] >>}
\edef\setup{\pdfpageresources={/Properties << /m \ocmb\space 0 R >>}}
\setup
\pdfcatalog {/OCProperties << /OCGs [\ocga\space 0 R] /D << /BaseState /ON >> >>}
\shipout\hbox{\pdfliteral{/OC /m BDC}Member\pdfliteral{EMC}\vrule width 1pt height 1pt}
\end"#;
    let pdf = render(without_ve);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.5"), "{text}");

    let inline_base = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfliteral{/OC << /Type /OCMD /VE [/And << /Type /OCG /Name (A) >>] >> BDC}Inline VE\pdfliteral{EMC}\vrule width 1pt height 1pt}\end"#;
    let error = render_error(&format!("\\pdfminorversion=5\n{inline_base}"));
    assert!(
        error.contains("PDF optional content /VE requires PDF 1.6"),
        "{error}"
    );
    let pdf = render(&format!("\\pdfminorversion=6\n{inline_base}"));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.6"), "{text}");
    assert!(text.contains("/VE "), "{text}");

    let unreferenced = r#"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfminorversion=5
\def\space{ }
\pdfobj reserveobjnum \edef\ocga{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ve{\the\pdflastobj}
\immediate\pdfobj useobjnum \ocga {<< /Type /OCG /Name (Layer A) >>}
\immediate\pdfobj useobjnum \ve {<< /Type /OCMD /VE [/Not \ocga\space 0 R] >>}
\shipout\hbox{\vrule width 1pt height 1pt}\end"#;
    let error = render_error(unreferenced);
    assert!(
        error.contains("PDF optional content /VE requires PDF 1.6"),
        "{error}"
    );
}
