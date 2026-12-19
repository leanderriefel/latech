use latech_core::{TexEngine, TexInputMode};
use latech_pdf::execute_source;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn render(source: &str) -> Result<Vec<u8>, String> {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine)
        .map_err(|error| error.error.message)
        .map_err(|message| format!("execution: {message}"))?;
    job.pages
        .render(&[], Default::default())
        .map_err(|message| format!("render: {message}"))
}

fn render_error(source: &str) -> String {
    match render(source) {
        Ok(_) => panic!("expected PDF generation to fail"),
        Err(error) => error,
    }
}

fn render_text(source: &str) -> String {
    let pdf = render(source).expect("source PDF renders");
    String::from_utf8_lossy(&pdf).into_owned()
}

#[test]
fn tagged_property_dictionaries_are_preserved_in_page_content() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{\pdfliteral direct{/P <</MCID 0>> BDC}\pdfliteral direct{/Span <</ActualText<FEFF220E>>> BDC}\vrule width 12pt height 6pt depth 0pt\pdfliteral direct{EMC EMC}}\end";
    let text = render_text(source);
    assert!(text.contains("/P <</MCID 0>> BDC\n"), "{text}");
    assert!(
        text.contains("/Span <</ActualText<FEFF220E>>> BDC\n"),
        "{text}"
    );
    assert_eq!(text.matches("\nEMC EMC\n").count(), 1, "{text}");
}

#[test]
fn nested_direct_property_values_are_preserved_verbatim() {
    let literal = "/Artifact <</Type /Pagination /Lang (en-US) /Alt (tide) \
                   /E (expanded) /ActualText <FEFF0054> \
                   /Nested <</Array [1 2.5 /Name true false null (text)]>> /MCID 3>> BDC";
    let source = format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{{\pdfliteral direct{{{literal}}}\vrule width 4pt height 2pt depth 0pt\pdfliteral direct{{EMC}}}}\end"
    );
    let text = render_text(&source);
    assert!(text.contains(literal), "{text}");
    assert_eq!(text.matches(literal).count(), 1, "{text}");
    assert_eq!(text.matches("\nEMC\n").count(), 1, "{text}");
}

#[test]
fn tagged_property_errors_keep_source_diagnostics() {
    let duplicate = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfliteral direct{/P <</MCID 0>> BDC}\pdfliteral direct{/P <</MCID 0>> BDC}\vrule width 1pt\pdfliteral direct{EMC EMC}}\end";
    let error = render_error(duplicate);
    assert!(error.contains("duplicate /MCID"), "{error}");

    for literal in [
        "/Span <</ActualText <FEFFG>>> BDC",
        "/Span <</ActualText 1 0 R>> BDC",
        "/Span <</MCID -1>> BDC",
        "/Span <</Alt (title) /Type (Pagination)>> BDC",
    ] {
        let malformed = format!(
            r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{{\pdfliteral direct{{{literal}}}\vrule width 1pt\pdfliteral direct{{EMC}}}}\end"
        );
        let error = render_error(&malformed);
        assert!(
            error.contains("invalid marked content in \\pdfliteral"),
            "{literal}: {error}"
        );
    }

    let unclosed = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfliteral direct{/Span <</ActualText (tide)>> BDC}\vrule width 1pt}\end";
    let error = render_error(unclosed);
    assert!(error.contains("unclosed marked content"), "{error}");

    let unmatched =
        r"\catcode123=1 \catcode125=2 \pdfoutput=1\shipout\hbox{\pdfliteral direct{EMC}}\end";
    let error = render_error(unmatched);
    assert!(error.contains("unmatched EMC in \\pdfliteral"), "{error}");

    let nested = format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1\shipout\hbox{{\pdfliteral direct{{{}}}}}\end",
        "/A BMC ".repeat(257)
    );
    let error = render_error(&nested);
    assert!(error.contains("nesting exceeds 256 levels"), "{error}");
}
