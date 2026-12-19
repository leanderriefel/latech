use latech_core::{
    PdfLinkTarget, PdfOutline, PdfOutlineTarget, PdfRemoteDestination, ShippedPage, ShippedPdfMark,
    TexEngine, TexInputMode,
};
use latech_pdf::execute_source;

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
        .expect("PDF render")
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
fn remote_file_goto_actions_emit_goto_r_links_and_outlines() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\shipout\hbox{%
  \pdfstartlink goto file {f.pdf} name {remote dest}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink goto file {g.pdf} struct {[(external_element_id) /Fit]} name {remote dest} newwindow\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink goto file {h.pdf} struct {[<657874> /FitR 10 20 30 40]} page 2 {/XYZ 10 20 null} nonewwindow\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/Border [0 0 1] /Contents (file)} user{/Subtype /Link /A << /Type /Action /S /GoToR /F (legacy.pdf) /D (legacy dest) /SD [(legacy id) /Fit] /NewWindow false >>}\vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A << /Type /Action /S /GoToR /F (attr.pdf) /D [0 /Fit] /NewWindow true >>} user{}\vrule width 20pt height 8pt depth 0pt\pdfendlink
}
\pdfoutline goto file {f.pdf} struct {[(ext) /Fit]} name {odest} count 0 {Remote outline}
\end";
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    let links: Vec<_> = execution.pages[0]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 5);

    let PdfLinkTarget::GoToRemote(remote) = &links[0].target else {
        panic!("expected remote link");
    };
    assert_eq!(remote.file.as_ref(), b"f.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"remote dest"
    ));
    assert_eq!(remote.new_window, None);
    assert!(remote.structure.is_none());

    let PdfLinkTarget::GoToRemote(remote) = &links[1].target else {
        panic!("expected remote link");
    };
    assert_eq!(remote.file.as_ref(), b"g.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"remote dest"
    ));
    assert_eq!(remote.new_window, Some(true));
    let structure = remote.structure.as_ref().expect("remote /SD");
    assert_eq!(structure.id.as_ref(), b"external_element_id");
    assert_eq!(structure.view.encoded(), b"/Fit");

    let PdfLinkTarget::GoToRemote(remote) = &links[2].target else {
        panic!("expected remote link");
    };
    assert_eq!(remote.file.as_ref(), b"h.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Page { index: 1, view } if view.encoded() == b"/XYZ 10 20 null"
    ));
    assert_eq!(remote.new_window, Some(false));
    let structure = remote.structure.as_ref().expect("remote /SD");
    assert_eq!(structure.id.as_ref(), b"ext");
    assert_eq!(structure.view.encoded(), b"/FitR 10 20 30 40");

    let PdfLinkTarget::GoToRemote(remote) = &links[3].target else {
        panic!("expected remote user action");
    };
    assert_eq!(remote.file.as_ref(), b"legacy.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"legacy dest"
    ));
    assert_eq!(remote.new_window, Some(false));
    let structure = remote.structure.as_ref().expect("remote /SD");
    assert_eq!(structure.id.as_ref(), b"legacy id");
    assert_eq!(structure.view.encoded(), b"/Fit");
    assert_eq!(links[3].border, Some([0.0, 0.0, 1.0]));
    assert_eq!(links[3].contents.as_deref(), Some(&b"file"[..]));

    let PdfLinkTarget::GoToRemote(remote) = &links[4].target else {
        panic!("expected remote attribute action");
    };
    assert_eq!(remote.file.as_ref(), b"attr.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Page { index: 0, view } if view.encoded() == b"/Fit"
    ));
    assert_eq!(remote.new_window, Some(true));
    assert!(remote.structure.is_none());

    assert_eq!(execution.outlines.len(), 1);
    let PdfOutlineTarget::Remote(remote) = &execution.outlines[0].target else {
        panic!("expected remote outline");
    };
    assert_eq!(remote.file.as_ref(), b"f.pdf");
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"odest"
    ));
    let structure = remote.structure.as_ref().expect("remote /SD");
    assert_eq!(structure.id.as_ref(), b"ext");
    assert_eq!(structure.view.encoded(), b"/Fit");

    let pdf = render(source);
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/S /GoToR").count(), 6, "{text}");
    assert!(!text.contains("/S /GoTo "), "{text}");
    assert!(
        text.contains(&format!("/F {}", pdf_hex(b"f.pdf"))),
        "{text}"
    );
    assert!(
        text.contains(&format!("/F {}", pdf_hex(b"legacy.pdf"))),
        "{text}"
    );
    assert!(text.contains("/NewWindow true"), "{text}");
    assert!(text.contains("/NewWindow false"), "{text}");
    assert!(text.contains("/D [1 /XYZ 10 20 null]"), "{text}");
    assert!(
        text.contains(&format!("/SD [{} /Fit]", pdf_hex(b"external_element_id"))),
        "{text}"
    );
    assert!(
        text.contains(&format!("/SD [{} /FitR 10 20 30 40]", pdf_hex(b"ext"))),
        "{text}"
    );
    assert!(
        text.contains(&format!("/SD [{} /Fit]", pdf_hex(b"legacy id"))),
        "{text}"
    );
    assert!(
        text.contains("/Title <52656D6F7465206F75746C696E65>"),
        "{text}"
    );
}

#[test]
fn remote_file_actions_validate_file_identifiers_and_destinations() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink goto file {} name {x}\vrule width 1pt\pdfendlink}",
            "must not be empty",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {<zz>} name {x}\vrule width 1pt\pdfendlink}",
            "",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} struct {[(id)]} name {x}\vrule width 1pt\pdfendlink}",
            "requires a PDF view",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} struct {[/Name /Fit]} name {x}\vrule width 1pt\pdfendlink}",
            "requires a string structure identifier",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} struct {[() /Fit]} name {x}\vrule width 1pt\pdfendlink}",
            "identifier must not be empty",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} struct {[(id) /Fit] extra} name {x}\vrule width 1pt\pdfendlink}",
            "unexpected text after PDF remote structure destination",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} struct {[(id) /Bogus]} name {x}\vrule width 1pt\pdfendlink}",
            "unsupported PDF opening view /Bogus",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} num 3\vrule width 1pt\pdfendlink}",
            "cannot use a numeric destination",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} page 0 {/Fit}\vrule width 1pt\pdfendlink}",
            "must be positive",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} page 1 {/Bogus}\vrule width 1pt\pdfendlink}",
            "PDF remote page destination",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto file {f.pdf} page 1 {}\vrule width 1pt\pdfendlink}",
            "PDF remote page destination",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto name{x} newwindow\vrule width 1pt\pdfendlink}",
            "newwindow options require a file action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink goto page 1 {/Fit}\vrule width 1pt\pdfendlink}",
            "goto page is only supported with a file action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoToR /F (x) >>}\vrule width 1pt\pdfendlink}",
            "requires a destination /D",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoToR /D (x) >>}\vrule width 1pt\pdfendlink}",
            "requires a non-empty file string /F",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoToR /F () /D (x) >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoToR action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoToR /F (x) /D (d) /Bogus 1 >>}\vrule width 1pt\pdfendlink}",
            "unsupported or invalid PDF GoToR action",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype/Link /A << /S /GoToR /F (x) /D [1 /Fit] /SD [(id) /Fit] >>}\vrule width 1pt\pdfendlink}",
            "",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        if expected.is_empty() {
            let execution = execute(&source);
            assert!(
                execution.warnings.is_empty(),
                "{body}: {:?}",
                execution.warnings
            );
        } else {
            let error = execution_error(&source);
            assert!(error.contains(expected), "{body}: {error}");
        }
    }
}

#[test]
fn remote_actions_are_independent_of_local_destinations() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\shipout\hbox{\pdfstartlink goto file {f.pdf} name {missing}\vrule width 20pt height 8pt depth 0pt\pdfendlink}
\pdfoutline goto file {f.pdf} struct {[(id) /Fit]} name {missing} count 0 {Remote}
\end";
    let execution = execute(source);
    assert!(
        execution.warnings.is_empty(),
        "unexpected warnings: {:?}",
        execution.warnings
    );
    assert_eq!(execution.pages.len(), 1);
    assert_eq!(execution.outlines.len(), 1);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Remote(remote)
            if matches!(&remote.destination, PdfRemoteDestination::Named(name) if name.as_ref() == b"missing")
    ));
    let pdf = render(source);
    let text = String::from_utf8_lossy(&pdf);
    assert!(!text.contains("/Dests"), "{text}");
    assert!(text.contains("/Type /Outlines"), "{text}");
}
