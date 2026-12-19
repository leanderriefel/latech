use latech_core::{
    PdfActionStep, PdfLaunchOperation, PdfLinkTarget, PdfOutline, PdfOutlineTarget,
    PdfRemoteDestination, PdfRemoteFile, ShippedPage, ShippedPdfMark, TexEngine, TexInputMode,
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
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"f.pdf"));
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"remote dest"
    ));
    assert_eq!(remote.new_window, None);
    assert!(remote.structure.is_none());

    let PdfLinkTarget::GoToRemote(remote) = &links[1].target else {
        panic!("expected remote link");
    };
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"g.pdf"));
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
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"h.pdf"));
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
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"legacy.pdf"));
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
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"attr.pdf"));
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
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"f.pdf"));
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
            r"\shipout\hbox{\pdfstartlink goto page 0 {/Fit}\vrule width 1pt\pdfendlink}",
            "must be positive",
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

fn render_error(source: &str) -> String {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine)
        .map_err(|error| error.error.message)
        .unwrap_or_else(|message| panic!("expected render failure, executed: {message}"));
    job.pages
        .render(&[], Default::default())
        .expect_err("expected render failure")
}

fn parse_pdf_objects(pdf: &[u8]) -> std::collections::BTreeMap<u32, String> {
    let text = String::from_utf8_lossy(pdf);
    let mut objects = std::collections::BTreeMap::new();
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

fn reference_at(body: &str, marker: &str) -> u32 {
    let rest = body
        .split_once(marker)
        .unwrap_or_else(|| panic!("missing {marker:?} in {body}"))
        .1
        .trim_start();
    let digits = rest
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(rest.len());
    let id = rest[..digits].parse().expect("PDF reference number");
    assert!(rest[digits..].trim_start().starts_with("0 R"), "{body}");
    id
}

#[test]
fn indirect_actions_and_filespec_references_emit_relocated_remote_links() {
    let source = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\fileobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actionobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \fileobj {<< /Type /Filespec /AFRelationship /Unspecified /F (other.pdf) /UF <FEFF006F0074006800650072002E007000640066> >>}
\immediate\pdfobj useobjnum \actionobj {<< /Type /Action /S /GoToR /F \fileobj\space 0 R /D [0 /Fit] >>}
\shipout\hbox{%
  \pdfstartlink attr{/Subtype /Link /Border [0 0 1] /H /I /C [.4 .4 .6]
    /Contents (other file) /A \actionobj\space 0 R /StructParent 7} user{}
    \vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/Border [0 0 1]}
    user{/Subtype /Link /A \actionobj\space 0 R /F 4}
    \vrule width 20pt height 8pt depth 0pt\pdfendlink
  \pdfstartlink attr{/A << /Type /Action /S /GoToR /F \fileobj\space 0 R
    /D [1 /Fit] /NewWindow true >>} user{}
    \vrule width 20pt height 8pt depth 0pt\pdfendlink}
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
    assert_eq!(links.len(), 3);
    let PdfLinkTarget::ActionObject(action_source) = links[0].target else {
        panic!("expected indirect action attribute");
    };
    let PdfLinkTarget::ActionObject(user_action_source) = links[1].target else {
        panic!("expected indirect user action");
    };
    assert_eq!(action_source, user_action_source);
    assert_eq!(links[0].struct_parent, Some(7));
    assert_eq!(links[1].flags, Some(4));
    let PdfLinkTarget::GoToRemote(remote) = &links[2].target else {
        panic!("expected direct remote action with FileSpec reference");
    };
    let PdfRemoteFile::Object(file_source) = &remote.file else {
        panic!("expected indirect FileSpec reference");
    };
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Page { index: 1, view } if view.encoded() == b"/Fit"
    ));
    assert_eq!(remote.new_window, Some(true));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let annotations: Vec<&String> = objects
        .values()
        .filter(|body| body.contains("/Type /Annot /Subtype /Link"))
        .collect();
    assert_eq!(annotations.len(), 3, "{objects:?}");
    let attribute_action = reference_at(annotations[0], " /A ");
    assert_eq!(reference_at(annotations[1], " /A "), attribute_action);
    let action = &objects[&attribute_action];
    assert!(action.contains("/Type /Action"), "{action}");
    assert!(action.contains("/S /GoToR"), "{action}");
    assert!(action.contains("/D [0 /Fit]"), "{action}");
    let file = reference_at(action, " /F ");
    let filespec = &objects[&file];
    assert!(filespec.contains("/Type /Filespec"), "{filespec}");
    assert!(filespec.contains("/F <6F746865722E706466>"), "{filespec}");
    assert!(
        annotations[2].contains(&format!(" /F {file} 0 R ")),
        "{}",
        annotations[2]
    );
    assert!(annotations[2].contains("/D [1 /Fit]"), "{}", annotations[2]);
    assert!(
        annotations[2].contains("/NewWindow true"),
        "{}",
        annotations[2]
    );
    assert_eq!(
        annotations[0].matches("/A ").count(),
        1,
        "{}",
        annotations[0]
    );
    assert_eq!(
        annotations[1].matches("/A ").count(),
        1,
        "{}",
        annotations[1]
    );
    assert!(*file_source > 0);
}

#[test]
fn indirect_actions_validate_references_and_filespec_objects() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\def\\space{ }\n";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink attr{/A 1 1 R} user{}\vrule width 1pt\pdfendlink}",
            "PDF link action reference requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink user{/Subtype /Link /A 1 1 R}\vrule width 1pt\pdfendlink}",
            "PDF user action reference requires generation zero",
        ),
        (
            r"\shipout\hbox{\pdfstartlink attr{/A << /S /GoToR /F 1 1 R /D [0 /Fit] >>} user{}\vrule width 1pt\pdfendlink}",
            "PDF GoToR action /F reference requires generation zero",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        let error = execution_error(&source);
        assert!(error.contains(expected), "{body}: {error}");
    }

    let dangling = format!(
        "{base}\\shipout\\hbox{{\\pdfstartlink attr{{/A 99 0 R}} user{{}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&dangling);
    assert!(
        error.contains("PDF action reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );

    let not_dictionary = format!(
        r"{base}\pdfobj reserveobjnum \edef\action{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \action {{42}}
\shipout\hbox{{\pdfstartlink attr{{/A \action\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
    );
    let error = render_error(&not_dictionary);
    assert!(
        error.contains("PDF action reference") && error.contains("requires a dictionary"),
        "{error}"
    );

    let wrong_action = format!(
        r"{base}\pdfobj reserveobjnum \edef\action{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \action {{<< /Type /Action /S /Sound /Sound (bell) >>}}
\shipout\hbox{{\pdfstartlink attr{{/A \action\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
    );
    let error = render_error(&wrong_action);
    assert!(
        error.contains("PDF action reference")
            && error.contains(
                "unsupported PDF link action (expected /URI, /GoTo, /GoToR, /Launch, /Named, /JavaScript, /SetOCGState, /ResetForm, /SubmitForm or /Thread)"
            ),
        "{error}"
    );

    let missing_destination = format!(
        r"{base}\pdfobj reserveobjnum \edef\action{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \action {{<< /Type /Action /S /GoToR /F (other.pdf) >>}}
\shipout\hbox{{\pdfstartlink attr{{/A \action\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
    );
    let error = render_error(&missing_destination);
    assert!(
        error.contains("PDF action reference") && error.contains("requires a destination /D"),
        "{error}"
    );

    for (file_body, expected) in [
        (
            r"<< /Type /Action /F (other.pdf) >>",
            "PDF FileSpec object /Type requires /Filespec",
        ),
        (
            r"<< /Type /Filespec /F () >>",
            "PDF FileSpec object requires a non-empty file string /F",
        ),
        (
            r"<< /Type /Filespec >>",
            "PDF FileSpec object requires a non-empty file string /F",
        ),
    ] {
        let indirect_file = format!(
            r"{base}\pdfobj reserveobjnum \edef\fileobj{{\the\pdflastobj}}
\pdfobj reserveobjnum \edef\actionobj{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \fileobj {{{file_body}}}
\immediate\pdfobj useobjnum \actionobj {{<< /Type /Action /S /GoToR /F \fileobj\space 0 R /D [0 /Fit] >>}}
\shipout\hbox{{\pdfstartlink attr{{/A \actionobj\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
        );
        let error = render_error(&indirect_file);
        assert!(
            error.contains("PDF FileSpec reference") && error.contains(expected),
            "{error}"
        );
        let direct_file = format!(
            r"{base}\pdfobj reserveobjnum \edef\fileobj{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \fileobj {{{file_body}}}
\shipout\hbox{{\pdfstartlink attr{{/A << /Type /Action /S /GoToR /F \fileobj\space 0 R /D (dest) >>}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
        );
        let error = render_error(&direct_file);
        assert!(
            error.contains("PDF FileSpec reference") && error.contains(expected),
            "{error}"
        );
    }

    let missing_filespec = format!(
        r"{base}\pdfobj reserveobjnum \edef\actionobj{{\the\pdflastobj}}
\pdfobj reserveobjnum \edef\pageobj{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \actionobj {{<< /Type /Action /S /GoToR /F \pageobj\space 0 R /D [0 /Fit] >>}}
\immediate\pdfobj useobjnum \pageobj {{42}}
\shipout\hbox{{\pdfstartlink attr{{/A \actionobj\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
    );
    let error = render_error(&missing_filespec);
    assert!(
        error.contains("PDF FileSpec reference") && error.contains("requires a dictionary"),
        "{error}"
    );
}

#[test]
fn indirect_goto_uri_and_named_action_objects_and_user_outlines_are_supported() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\pdfobj reserveobjnum \edef\sdest{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actgoto{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actpage{\the\pdflastobj}
\pdfobj reserveobjnum \edef\acturi{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actnamed{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\edef\pageone{\pdfpageref 1}
\immediate\pdfobj useobjnum \sdest {[\elem\space 0 R /FitH 70]}
\immediate\pdfobj useobjnum \actgoto {<< /Type /Action /S /GoTo /D (here) /SD \sdest\space 0 R >>}
\immediate\pdfobj useobjnum \actpage {<< /Type /Action /S /GoTo /D [\pageone\space 0 R /FitV 45] /SD [\elem\space 0 R /Fit] >>}
\immediate\pdfobj useobjnum \acturi {<< /Type /Action /S /URI /URI (https://example.com/path) >>}
\immediate\pdfobj useobjnum \actnamed {<< /Type /Action /S /Named /N /GoToPage >>}
\shipout\hbox{\pdfdest name{here} fit
  \pdfstartlink attr{/Border [0 0 1] /Contents (goto) /A \actgoto\space 0 R} user{}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /F 4 /A \actpage\space 0 R}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/Border [0 0 3] /Contents (uri) /A \acturi\space 0 R} user{}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /A \actnamed\space 0 R}\vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline user{<< /S /URI /URI (https://example.org/outline) >>} count 0 {Web outline}
\pdfoutline user{<< /S /Named /N /Find >>} count 0 {Find outline}
\pdfoutline user{<< /S /GoTo /D [\pageone\space 0 R /XYZ 1 2 null] /SD [\elem\space 0 R /FitB] >>} count 0 {Page outline}
\pdfoutline user{<< /S /GoToR /F (other.pdf) /D [0 /Fit] /NewWindow true >>} count 0 {Remote outline}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let links: Vec<_> = execution.pages[0]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 4);
    for (index, link) in links.iter().enumerate() {
        assert!(
            matches!(link.target, PdfLinkTarget::ActionObject(source) if source > 0),
            "link {index}: {:?}",
            link.target
        );
    }
    assert_eq!(links[1].flags, Some(4));

    assert_eq!(execution.outlines.len(), 4);
    assert!(matches!(
        &execution.outlines[0].target,
        PdfOutlineTarget::Uri(uri)
            if uri.uri.as_ref() == b"https://example.org/outline"
    ));
    assert!(matches!(
        &execution.outlines[1].target,
        PdfOutlineTarget::Viewer(action) if action.name() == "Find"
    ));
    assert!(matches!(
        &execution.outlines[2].target,
        PdfOutlineTarget::GoToSourcePage { view, .. } if view.encoded() == b"/XYZ 1 2 null"
    ));
    assert!(matches!(
        execution.outlines[2].action_structure,
        Some(latech_core::PdfActionStructureDestination::Inline { .. })
    ));
    assert!(matches!(
        &execution.outlines[3].target,
        PdfOutlineTarget::Remote(remote)
            if matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"other.pdf")
                && matches!(&remote.destination, PdfRemoteDestination::Page { index: 0, .. })
                && remote.new_window == Some(true)
    ));

    let pdf = render(source);
    let text = String::from_utf8_lossy(&pdf);
    let objects = parse_pdf_objects(&pdf);
    let annotations: Vec<&String> = objects
        .values()
        .filter(|body| body.contains("/Type /Annot /Subtype /Link"))
        .collect();
    assert_eq!(annotations.len(), 4, "{objects:?}");
    let annotation = |marker: &str| {
        annotations
            .iter()
            .find(|body| body.contains(marker))
            .unwrap_or_else(|| panic!("missing annotation {marker}"))
    };
    let goto_id = reference_at(annotation("/Contents <676F746F>"), " /A ");
    let page_id = reference_at(annotation("/F 4"), " /A ");
    let uri_id = reference_at(annotation("/Contents <757269>"), " /A ");
    let named_annotation = annotations
        .iter()
        .find(|body| !body.contains("/Contents") && !body.contains("/F 4"))
        .expect("named annotation");
    let named_id = reference_at(named_annotation, " /A ");

    let elem_id = parse_pdf_objects(&pdf)
        .into_iter()
        .find_map(|(id, body)| body.contains("/Type /StructElem").then_some(id))
        .expect("structure element");
    let sdest_id = objects
        .iter()
        .find_map(|(&id, body)| {
            body.trim()
                .starts_with(&format!("[{elem_id} 0 R /FitH 70]"))
                .then_some(id)
        })
        .expect("structure destination object");
    let goto_body = &objects[&goto_id];
    assert!(goto_body.contains("/S /GoTo"), "{goto_body}");
    assert!(goto_body.contains("/D <68657265>"), "{goto_body}");
    assert!(
        goto_body.contains(&format!("/SD {sdest_id} 0 R")),
        "{goto_body}"
    );
    let page_body = &objects[&page_id];
    let page_object = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Page") && !body.contains("/Type /Pages")).then_some(id)
        })
        .expect("page");
    assert!(
        page_body.contains(&format!("/D [{page_object} 0 R /FitV 45]")),
        "{page_body}"
    );
    assert!(
        page_body.contains(&format!("/SD [{elem_id} 0 R /Fit]")),
        "{page_body}"
    );
    let uri_body = &objects[&uri_id];
    assert!(uri_body.contains("/S /URI"), "{uri_body}");
    assert!(
        uri_body.contains("/URI <68747470733A2F2F6578616D706C652E636F6D2F70617468>"),
        "{uri_body}"
    );
    let named_body = &objects[&named_id];
    assert!(named_body.contains("/S /Named"), "{named_body}");
    assert!(named_body.contains("/N /GoToPage"), "{named_body}");
    assert!(text.contains("/Title <576562206F75746C696E65>"), "{text}");
    assert!(
        text.contains(
            "/A << /S /URI /URI <68747470733A2F2F6578616D706C652E6F72672F6F75746C696E65> >>"
        ),
        "{text}"
    );
    assert!(text.contains("/A << /S /Named /N /Find >>"), "{text}");
    assert!(
        text.contains("/A << /S /GoTo /D [") && text.contains("/FitB] >>"),
        "{text}"
    );
    assert!(
        text.contains("/F <6F746865722E706466> /NewWindow true /S /GoToR /D [0 /Fit]"),
        "{text}"
    );
}

#[test]
fn indirect_local_actions_and_user_outlines_validate_references_and_actions() {
    let base = r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\root{\the\pdflastobj}
\pdfobj reserveobjnum \edef\elem{\the\pdflastobj}
\immediate\pdfobj useobjnum \root {<< /Type /StructTreeRoot >>}
\immediate\pdfobj useobjnum \elem {<< /Type /StructElem /S /Document /P \root\space 0 R >>}
\shipout\hbox{\pdfdest name{here} fit \vrule width 1pt height 1pt}
";
    for (body, expected) in [
        (
            r"\shipout\hbox{\pdfstartlink attr{/A << /S /GoTo /D [99 0 R /Fit] >>} user{}\vrule width 1pt\pdfendlink}",
            "",
        ),
        (
            r"\pdfoutline user{<< /S /GoTo >>} count 0 {Bad}",
            "PDF GoTo action requires a destination /D",
        ),
        (
            r"\pdfoutline user{<< /S /Sound /Sound (bell) >>} count 0 {Bad}",
            "unsupported PDF link action (expected /URI, /GoTo, /GoToR, /Launch, /Named, /JavaScript, /SetOCGState, /ResetForm, /SubmitForm or /Thread)",
        ),
        (
            r"\pdfoutline user{(not a dictionary)} count 0 {Bad}",
            "PDF user action requires a dictionary",
        ),
    ] {
        let source = format!("{base}{body}\\end");
        if expected.is_empty() {
            let error = render_error(&source);
            assert!(
                error.contains("PDF GoTo action page reference 99 0 R has no shipped page"),
                "{body}: {error}"
            );
        } else {
            let error = execution_error(&source);
            assert!(error.contains(expected), "{body}: {error}");
        }
    }

    let action = |body: &str| {
        format!(
            r"{base}\pdfobj reserveobjnum \edef\other{{\the\pdflastobj}}
\pdfobj reserveobjnum \edef\action{{\the\pdflastobj}}
\immediate\pdfobj useobjnum \other {{42}}
\immediate\pdfobj useobjnum \action {{{body}}}
\shipout\hbox{{\pdfstartlink attr{{/A \action\space 0 R}} user{{}}\vrule width 1pt\pdfendlink}}
\end"
        )
    };
    let error = render_error(&action("<< /S /GoTo /D [\\other\\space 0 R /Fit] >>"));
    assert!(
        error.contains("PDF action reference")
            && error.contains("PDF GoTo action page reference")
            && error.contains("has no shipped page"),
        "{error}"
    );
    let error = render_error(&action(
        "<< /S /GoTo /D (here) /SD [\\other\\space 0 R /Fit] >>",
    ));
    assert!(
        error.contains("PDF action reference")
            && error.contains("/SD")
            && error.contains("does not describe an emitted /StructElem"),
        "{error}"
    );
    let error = render_error(&format!(
        r"{base}\pdfdest name{{here}} fit
\shipout\hbox{{\pdfstartlink attr{{/A << /S /GoTo /D (here) /SD 99 0 R >>}} user{{}}\vrule width 1pt\pdfendlink}}
\pdfoutline user{{<< /S /GoTo /D (here) /SD [99 0 R /Fit] >>}} count 0 {{Dangling}}
\end"
    ));
    assert!(
        error.contains("PDF structure destination reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );
}

#[test]
fn launch_ismap_and_chained_next_actions_emit_direct_and_indirect_forms() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\def\space{ }
\pdfobj reserveobjnum \edef\fileobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\nextobj{\the\pdflastobj}
\pdfobj reserveobjnum \edef\actobj{\the\pdflastobj}
\immediate\pdfobj useobjnum \fileobj {<< /Type /Filespec /F (payload.sh) >>}
\immediate\pdfobj useobjnum \nextobj {<< /Type /Action /S /URI /URI (https://example.org/next) /IsMap true >>}
\immediate\pdfobj useobjnum \actobj {<< /Type /Action /S /GoToR /F (remote.pdf) /D [0 /Fit] /NewWindow true /Next \nextobj\space 0 R >>}
\shipout\hbox{%
  \pdfstartlink attr{/Subtype /Link /A << /S /Launch /F (run.sh) /NewWindow true /Win << /F (run.sh) /P (--flag) /O /Print >> /Next << /S /URI /URI (https://example.org/next-direct) /IsMap true >> >>} user{}\vrule width 20pt height 8pt\pdfendlink
  \pdfstartlink user{/Subtype /Link /A << /S /URI /URI (https://example.org/chain) /Next [<< /S /Named /N /Find >> << /S /GoToR /F (other.pdf) /D (target) >>] >>}\vrule width 20pt height 8pt\pdfendlink
  \pdfstartlink attr{/A \actobj\space 0 R} user{}\vrule width 20pt height 8pt\pdfendlink
  \pdfstartlink attr{/A << /S /Launch /F \fileobj\space 0 R /Next \nextobj\space 0 R >>} user{}\vrule width 20pt height 8pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline attr{/F 2 /C [0.2 0.3 0.4]} user{<< /S /Launch /F (outline.sh) /NewWindow false /Win << /F (outline.exe) /P (--print) /O /Open >> /Next << /S /URI /URI (https://example.org/outline-next) /IsMap false >> >>} count 0 {Launch outline}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let links: Vec<_> = execution.pages[0]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 4);

    let PdfLinkTarget::Launch(launch) = &links[0].target else {
        panic!("expected direct launch action");
    };
    assert!(matches!(&launch.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"run.sh"));
    assert_eq!(launch.new_window, Some(true));
    let win = launch.win.as_ref().expect("launch /Win");
    assert!(matches!(&win.file, Some(file) if file.as_ref() == b"run.sh"));
    assert!(matches!(&win.parameter, Some(parameter) if parameter.as_ref() == b"--flag"));
    assert_eq!(win.operation, Some(PdfLaunchOperation::Print));
    assert_eq!(links[0].action_next.len(), 1);
    let PdfActionStep::Inline(next) = &links[0].action_next[0] else {
        panic!("expected inline next action");
    };
    assert!(matches!(
        &next.target,
        PdfLinkTarget::Uri(uri)
            if uri.uri.as_ref() == b"https://example.org/next-direct" && uri.is_map
    ));

    let PdfLinkTarget::Uri(uri) = &links[1].target else {
        panic!("expected chained URI action");
    };
    assert_eq!(uri.uri.as_ref(), b"https://example.org/chain");
    assert!(!uri.is_map);
    assert_eq!(links[1].action_next.len(), 2);
    let PdfActionStep::Inline(first) = &links[1].action_next[0] else {
        panic!("expected inline named action");
    };
    assert!(matches!(first.target, PdfLinkTarget::Viewer(_)));
    let PdfActionStep::Inline(second) = &links[1].action_next[1] else {
        panic!("expected inline remote action");
    };
    let PdfLinkTarget::GoToRemote(remote) = &second.target else {
        panic!("expected chained GoToR action");
    };
    assert!(matches!(&remote.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"other.pdf"));
    assert!(matches!(
        &remote.destination,
        PdfRemoteDestination::Named(name) if name.as_ref() == b"target"
    ));
    assert!(matches!(links[2].target, PdfLinkTarget::ActionObject(_)));
    assert!(links[2].action_next.is_empty());

    let PdfLinkTarget::Launch(launch) = &links[3].target else {
        panic!("expected indirect FileSpec launch");
    };
    assert!(matches!(&launch.file, PdfRemoteFile::Object(_)));
    assert_eq!(links[3].action_next.len(), 1);
    assert!(matches!(links[3].action_next[0], PdfActionStep::Object(_)));

    assert_eq!(execution.outlines.len(), 1);
    let PdfOutlineTarget::Launch(launch) = &execution.outlines[0].target else {
        panic!("expected launch outline");
    };
    assert!(matches!(&launch.file, PdfRemoteFile::Direct(file) if file.as_ref() == b"outline.sh"));
    assert_eq!(launch.new_window, Some(false));
    let win = launch.win.as_ref().expect("outline launch /Win");
    assert!(matches!(&win.file, Some(file) if file.as_ref() == b"outline.exe"));
    assert!(matches!(&win.parameter, Some(parameter) if parameter.as_ref() == b"--print"));
    assert_eq!(win.operation, Some(PdfLaunchOperation::Open));
    assert_eq!(execution.outlines[0].action_next.len(), 1);
    let PdfActionStep::Inline(next) = &execution.outlines[0].action_next[0] else {
        panic!("expected inline outline next action");
    };
    assert!(matches!(
        &next.target,
        PdfLinkTarget::Uri(uri)
            if uri.uri.as_ref() == b"https://example.org/outline-next" && !uri.is_map
    ));

    let pdf = render(source);
    let text = String::from_utf8_lossy(&pdf);
    let run = pdf_hex(b"run.sh");
    let flag = pdf_hex(b"--flag");
    assert!(
        text.contains(&format!(
            "/A << /S /Launch /F {run} /NewWindow true /Win << /F {run} /P {flag} /O /Print >> /Next << /S /URI /URI {} /IsMap true >> >>",
            pdf_hex(b"https://example.org/next-direct")
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "/A << /S /URI /URI {} /Next [<< /S /Named /N /Find >> << /F {} /S /GoToR /D {} >>] >>",
            pdf_hex(b"https://example.org/chain"),
            pdf_hex(b"other.pdf"),
            pdf_hex(b"target")
        )),
        "{text}"
    );
    let objects = parse_pdf_objects(&pdf);
    let launch_ref = objects
        .values()
        .find(|body| {
            body.contains("/Type /Annot")
                && body.contains("/S /Launch /F ")
                && body.contains(" 0 R /Next ")
        })
        .expect("inline launch with indirect file and next");
    let file_id = reference_at(launch_ref, " /F ");
    assert!(
        objects[&file_id].contains("/Type /Filespec"),
        "{}",
        objects[&file_id]
    );
    let next_id = reference_at(launch_ref, "/Next ");
    assert!(
        objects[&next_id].contains("/S /URI") && objects[&next_id].contains("/IsMap true"),
        "{}",
        objects[&next_id]
    );
    let indirect_goto_r = objects
        .values()
        .find(|body| body.contains("/S /GoToR") && body.contains("/Next "))
        .expect("indirect action object with next reference");
    let chained_next = reference_at(indirect_goto_r, "/Next ");
    assert!(
        objects[&chained_next].contains("/S /URI")
            && objects[&chained_next].contains("/IsMap true"),
        "{}",
        objects[&chained_next]
    );
    let outline = objects
        .values()
        .find(|body| body.contains(&format!("/Title {}", pdf_hex(b"Launch outline"))))
        .expect("launch outline");
    assert!(
        outline.contains(&format!(
            "/A << /S /Launch /F {} /NewWindow false /Win << /F {} /P {} /O /Open >> /Next << /S /URI /URI {} >> >>",
            pdf_hex(b"outline.sh"),
            pdf_hex(b"outline.exe"),
            pdf_hex(b"--print"),
            pdf_hex(b"https://example.org/outline-next")
        )),
        "{outline}"
    );
}

#[test]
fn launch_ismap_and_chained_actions_validate_bounds_and_references() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\def\\space{ }\n";
    let user = |action: &str| {
        format!(
            "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype /Link /A {action}}}\\vrule width 1pt\\pdfendlink}}\\end"
        )
    };
    for (action, expected) in [
        (
            "<< /S /Launch >>",
            "PDF Launch action requires a non-empty file string or FileSpec reference /F",
        ),
        (
            "<< /S /Launch /F () >>",
            "PDF Launch action requires a non-empty file string or FileSpec reference /F",
        ),
        (
            "<< /S /Launch /F (x) /NewWindow 1 >>",
            "unsupported or invalid PDF Launch action dictionary entry /NewWindow",
        ),
        (
            "<< /S /Launch /F (x) /Win << >> >>",
            "PDF Launch action /Win dictionary must not be empty",
        ),
        (
            "<< /S /Launch /F (x) /Win << /X (y) >> >>",
            "unsupported or invalid PDF Launch /Win dictionary entry /X",
        ),
        (
            "<< /S /Launch /F (x) /Win << /O /Delete >> >>",
            "unsupported or invalid PDF Launch /Win entry /O /Delete",
        ),
        (
            "<< /S /Launch /F (x) /SD [1 0 R /Fit] >>",
            "unsupported or invalid PDF Launch action dictionary entry /SD",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /IsMap (yes) >>",
            "unsupported or invalid PDF URI action dictionary entry /IsMap",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /Next 1 >>",
            "PDF action /Next requires an action dictionary, action array or indirect action reference",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /Next [] >>",
            "PDF action /Next array must contain 1..=64 actions",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /Next [[<< /S /Named /N /Find >>]] >>",
            "PDF action /Next array entries require action dictionaries or indirect action references",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /Next 1 1 R >>",
            "PDF action /Next reference requires generation zero",
        ),
        (
            "<< /S /URI /URI (https://example.com/) /Next << /S /Sound /Sound (bell) >> >>",
            "unsupported PDF link action (expected /URI, /GoTo, /GoToR, /Launch, /Named, /JavaScript, /SetOCGState, /ResetForm, /SubmitForm or /Thread)",
        ),
    ] {
        let error = execution_error(&user(action));
        assert!(error.contains(expected), "{action}: {error}");
    }

    let mut deep = "<< /S /Named /N /Find >>".to_string();
    for _ in 0..20 {
        deep = format!("<< /S /URI /URI (https://example.com/depth) /Next {deep} >>");
    }
    let error = execution_error(&user(&deep));
    assert!(
        error.contains("PDF action chain depth exceeds 16 actions"),
        "{error}"
    );

    let dangling = user("<< /S /URI /URI (https://example.com/) /Next 99 0 R >>");
    let error = render_error(&dangling);
    assert!(
        error.contains("PDF action reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );

    let not_action = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\next{{\\the\\pdflastobj}}\n\
\\immediate\\pdfobj useobjnum \\next {{42}}\n\
\\shipout\\hbox{{\\pdfstartlink user{{/Subtype/Link /A << /S /Named /N /Find /Next \\next\\space 0 R >>}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&not_action);
    assert!(
        error.contains("PDF action reference") && error.contains("requires a dictionary"),
        "{error}"
    );

    let cycle = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\a{{\\the\\pdflastobj}}\n\
\\pdfobj reserveobjnum \\edef\\b{{\\the\\pdflastobj}}\n\
\\immediate\\pdfobj useobjnum \\a {{<< /S /URI /URI (https://example.com/a) /Next \\b\\space 0 R >>}}\n\
\\immediate\\pdfobj useobjnum \\b {{<< /S /URI /URI (https://example.com/b) /Next \\a\\space 0 R >>}}\n\
\\shipout\\hbox{{\\pdfstartlink attr{{/A \\a\\space 0 R}} user{{}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&cycle);
    assert!(error.contains("action chain contains a cycle"), "{error}");

    let bad_launch_file = format!(
        "{base}\\pdfobj reserveobjnum \\edef\\fileobj{{\\the\\pdflastobj}}\n\
\\immediate\\pdfobj useobjnum \\fileobj {{42}}\n\
\\shipout\\hbox{{\\pdfstartlink attr{{/A << /S /Launch /F \\fileobj\\space 0 R >>}} user{{}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&bad_launch_file);
    assert!(
        error.contains("PDF FileSpec reference") && error.contains("requires a dictionary"),
        "{error}"
    );

    let missing_next_destination =
        user("<< /S /URI /URI (https://example.com/) /Next << /S /GoTo /D (missing) >> >>");
    let error = render_error(&missing_next_destination);
    assert!(
        error.contains("undefined /GoTo destination \"missing\""),
        "{error}"
    );
}

#[test]
fn remote_actions_accept_indirect_destination_objects() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=612bp \pdfpageheight=792bp
\pdfhorigin=72bp \pdfvorigin=72bp
\def\space{ }
\pdfobj reserveobjnum \edef\rdest{\the\pdflastobj}
\pdfobj reserveobjnum \edef\rname{\the\pdflastobj}
\pdfobj reserveobjnum \edef\ract{\the\pdflastobj}
\immediate\pdfobj useobjnum \rdest {[1 /FitH 20]}
\immediate\pdfobj useobjnum \rname {(remote dest)}
\immediate\pdfobj useobjnum \ract {<< /Type /Action /S /GoToR /F (remote.pdf) /D \rdest\space 0 R /NewWindow true >>}
\shipout\hbox{
  \pdfstartlink attr{/Contents (array) /A << /S /GoToR /F (a.pdf) /D \rdest\space 0 R >>} user{}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/Contents (name) /A << /S /GoToR /F (b.pdf) /D \rname\space 0 R >>} user{}\vrule width 10pt height 4pt\pdfendlink
  \pdfstartlink attr{/Contents (object) /A \ract\space 0 R} user{}\vrule width 10pt height 4pt\pdfendlink
  \vrule width 1pt height 1pt}
\pdfoutline user{<< /S /GoToR /F (o.pdf) /D \rdest\space 0 R >>} count 0 {Remote dest object outline}
\end"#;
    let execution = execute(source);
    assert!(execution.warnings.is_empty(), "{:?}", execution.warnings);
    let links: Vec<_> = execution.pages[0]
        .pdf_marks()
        .iter()
        .filter_map(|mark| match mark {
            ShippedPdfMark::Link { link, .. } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 3);
    for link in &links[..2] {
        let PdfLinkTarget::GoToRemote(remote) = &link.target else {
            panic!("expected remote destination object link");
        };
        assert!(matches!(
            remote.destination,
            PdfRemoteDestination::Object(_)
        ));
    }
    assert!(matches!(links[2].target, PdfLinkTarget::ActionObject(_)));
    assert_eq!(execution.outlines.len(), 1);
    let PdfOutlineTarget::Remote(remote) = &execution.outlines[0].target else {
        panic!("expected remote destination object outline");
    };
    assert!(matches!(
        remote.destination,
        PdfRemoteDestination::Object(_)
    ));

    let pdf = render(source);
    let objects = parse_pdf_objects(&pdf);
    let rdest_id = objects
        .iter()
        .find_map(|(&id, body)| body.contains("[1 /FitH 20]").then_some(id))
        .expect("remote destination array object");
    let rname_id = objects
        .iter()
        .find_map(|(&id, body)| (body.trim() == pdf_hex(b"remote dest")).then_some(id))
        .expect("remote destination name object");
    let ract_id = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /Action")
                && body.contains("/S /GoToR")
                && body.contains("/NewWindow true"))
            .then_some(id)
        })
        .expect("remote action object");

    let annotation = |contents: &[u8]| {
        objects
            .values()
            .find(|body| {
                body.contains("/Type /Annot")
                    && body.contains(&format!("/Contents {}", pdf_hex(contents)))
            })
            .unwrap_or_else(|| panic!("missing annotation {contents:?}"))
    };
    assert!(
        annotation(b"array").contains(&format!(
            "/F {} /S /GoToR /D {rdest_id} 0 R",
            pdf_hex(b"a.pdf")
        )),
        "{}",
        annotation(b"array")
    );
    assert!(
        annotation(b"name").contains(&format!(
            "/F {} /S /GoToR /D {rname_id} 0 R",
            pdf_hex(b"b.pdf")
        )),
        "{}",
        annotation(b"name")
    );
    assert!(
        annotation(b"object").contains(&format!("/A {ract_id} 0 R")),
        "{}",
        annotation(b"object")
    );
    assert!(
        objects[&ract_id].contains(&format!("/D {rdest_id} 0 R")),
        "{}",
        objects[&ract_id]
    );
    let outline = objects
        .values()
        .find(|body| body.contains("/Title"))
        .expect("remote outline");
    assert!(outline.contains(&format!("/D {rdest_id} 0 R")), "{outline}");
}

#[test]
fn remote_destination_objects_validate_references_and_bodies() {
    let base = "\\catcode123=1 \\catcode125=2 \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\def\\space{ }\n\\shipout\\hbox{\\vrule width 1pt}\n";
    for (action, expected) in [
        (
            "<< /S /GoToR /F (a.pdf) /D 1 1 R >>",
            "PDF GoToR action /D destination reference requires generation zero",
        ),
        (
            "<< /S /GoToR /F (a.pdf) /D 0 0 R >>",
            "PDF reference object number out of range",
        ),
    ] {
        let source = format!(
            "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype/Link /A {action}}}\\vrule width 1pt\\pdfendlink}}\\end"
        );
        let error = execution_error(&source);
        assert!(error.contains(expected), "{action}: {error}");
    }

    for (object_body, expected) in [
        (
            "42",
            "requires a non-empty string or page destination array",
        ),
        (
            "()",
            "requires a non-empty string or page destination array",
        ),
        ("[-1 /Fit]", "page index must be nonnegative"),
        ("[/Name /Fit]", "requires an integer page index"),
        ("[1 /Bogus]", "unsupported PDF opening view /Bogus"),
    ] {
        let source = format!(
            "{base}\\immediate\\pdfobj{{{object_body}}}\n\\edef\\destobj{{\\the\\pdflastobj}}\n\\shipout\\hbox{{\\pdfstartlink user{{/Subtype/Link /A << /S /GoToR /F (a.pdf) /D \\destobj\\space 0 R >>}}\\vrule width 1pt\\pdfendlink}}\\end"
        );
        let error = render_error(&source);
        assert!(error.contains(expected), "{object_body}: {error}");
    }

    let source = format!(
        "{base}\\shipout\\hbox{{\\pdfstartlink user{{/Subtype/Link /A << /S /GoToR /F (a.pdf) /D 99 0 R >>}}\\vrule width 1pt\\pdfendlink}}\\end"
    );
    let error = render_error(&source);
    assert!(
        error.contains("PDF remote destination reference 99 0 R")
            && error.contains("no emitted source PDF object"),
        "{error}"
    );
}
