use latech_core::{BinaryInputSource, MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{
    PdfResource, SourceBackend, SourcePaintError, SourcePaintOptions, execute_source, paint_source,
};
use std::collections::BTreeMap;
use std::rc::Rc;

const TEX_PRO: &[u8] = br#"/TeXDict 300 dict def TeXDict begin
/@start { pop pop pop pop pop pop } def
/bop { pop pop } def
/eop { showpage } def
/a { pop pop } def
/v { pop pop pop pop } def
/p {} def
end
"#;

const SPECIAL_PRO: &[u8] = br#"/@beginspecial {} def
/@setspecial {} def
/@endspecial {} def
"#;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn render(source: &str) -> Result<Vec<u8>, String> {
    let mut files = MemoryFiles::new();
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).map_err(|error| error.error.message)?;
    let data = job
        .prepare_render_data(&engine)
        .map_err(|error| error.message)?;
    drop(engine);
    let mut headers = BTreeMap::new();
    headers.insert("tex.pro".to_owned(), "tex.pro".to_owned());
    headers.insert("special.pro".to_owned(), "special.pro".to_owned());
    let options = SourcePaintOptions {
        backend: SourceBackend::Dvips {
            headers,
            eps: BTreeMap::new(),
        },
        ..Default::default()
    };
    paint_source(
        &mut job,
        &data,
        &options,
        &mut files,
        |_, _, resource: PdfResource<'_>, _| {
            let filename = resource.filename();
            let bytes: &[u8] = match filename {
                "tex.pro" => TEX_PRO,
                "special.pro" => SPECIAL_PRO,
                other => return Err(format!("unexpected resource {other}")),
            };
            Ok(Some(BinaryInputSource {
                path: filename.to_owned(),
                data: Rc::from(bytes),
            }))
        },
    )
    .map(|paint| paint.pdf)
    .map_err(|error| match error {
        SourcePaintError::Font(message) | SourcePaintError::Pdf { message, .. } => message,
    })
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

const STRUCTURE: &str = r#"\special{ps: mark /_objdef {root} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {elem} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {tree} /type /dict /OBJ pdfmark}%
\special{ps: mark {root} << /Type /StructTreeRoot /K [{elem}] /ParentTree {tree} >> /PUT pdfmark}%
\special{ps: mark {tree} << /Nums [0 [{elem}]] >> /PUT pdfmark}%
\special{ps: mark {elem} << /Type /StructElem /S /Document /P {root} /K [<< /Type /MCR /Pg {Page1} /MCID 0 >>] >> /PUT pdfmark}%
\special{ps: mark {ThisPage} << /StructParents 0 >> /PUT pdfmark}%
\special{ps: mark {Catalog} << /StructTreeRoot {root} >> /PUT pdfmark}%
\special{ps: mark /P << /MCID 0 >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}"#;

#[test]
fn postscript_outline_se_resolves_linked_structure_element() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Title (Named SE) /Dest (x) /SE {{elem}} /OUT pdfmark}}%
}}\end"#
    );
    let pdf = render(&source).expect("PostScript outline renders");
    let objects = parse_pdf_objects(&pdf);
    let catalog = objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object");
    assert!(catalog.contains("/StructTreeRoot "), "{catalog}");
    let outline_root = parse_reference_after(catalog, "/Outlines ");
    let first = parse_reference_after(&objects[&outline_root], "/First ");
    let element = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("structure element");
    let outline = &objects[&first];
    assert_eq!(parse_reference_after(outline, "/SE "), element, "{outline}");
}

#[test]
fn postscript_outline_se_rejects_invalid_targets() {
    let without_tree = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Title (Missing tree) /Dest (x) /SE {elem} /OUT pdfmark}}\end"#;
    let error = render(without_tree).unwrap_err();
    assert!(
        error.contains("pdfmark /OUT /SE requires a catalog /StructTreeRoot"),
        "{error}"
    );

    let malformed = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Title (Bad SE) /Dest (x) /SE /Document /OUT pdfmark}}%
}}\end"#
    );
    let error = render(&malformed).unwrap_err();
    assert!(error.contains("pdfmark /OUT /SE"), "{error}");

    let missing = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Title (Missing SE) /Dest (x) /SE {{missing}} /OUT pdfmark}}%
}}\end"#
    );
    let error = render(&missing).unwrap_err();
    assert!(error.contains("pdfmark /OUT /SE target missing"), "{error}");

    let not_element = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Title (Bad target) /Dest (x) /SE {{tree}} /OUT pdfmark}}%
}}\end"#
    );
    let error = render(&not_element).unwrap_err();
    assert!(
        error.contains("pdfmark /OUT /SE target tree must be a /StructElem"),
        "{error}"
    );

    let unlinked = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {root} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {elem} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {linked} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {tree} /type /dict /OBJ pdfmark}%
\special{ps: mark {root} << /Type /StructTreeRoot /K [{linked}] /ParentTree {tree} >> /PUT pdfmark}%
\special{ps: mark {tree} << /Nums [0 [{linked}]] >> /PUT pdfmark}%
\special{ps: mark {linked} << /Type /StructElem /S /Document /P {root} /K [<< /Type /MCR /Pg {Page1} /MCID 0 >>] >> /PUT pdfmark}%
\special{ps: mark {elem} << /Type /StructElem /S /Sect /P {root} >> /PUT pdfmark}%
\special{ps: mark {ThisPage} << /StructParents 0 >> /PUT pdfmark}%
\special{ps: mark {Catalog} << /StructTreeRoot {root} >> /PUT pdfmark}%
\special{ps: mark /P << /MCID 0 >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /Title (Unlinked) /Dest (x) /SE {elem} /OUT pdfmark}%
}\end"#;
    let error = render(unlinked).unwrap_err();
    assert!(
        error.contains("pdfmark /OUT /SE target elem must be linked through /StructTreeRoot /K"),
        "{error}"
    );

    let duplicate = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Title (Duplicate SE) /Dest (x) /SE {{elem}} /SE {{elem}} /OUT pdfmark}}%
}}\end"#
    );
    let error = render(&duplicate).unwrap_err();
    assert!(error.contains("duplicate pdfmark key /SE"), "{error}");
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

fn catalog_object(objects: &BTreeMap<u32, String>) -> &str {
    objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object")
}

fn outline_chain(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    fn walk(objects: &BTreeMap<u32, String>, id: u32, chain: &mut Vec<u32>) {
        chain.push(id);
        if objects[&id].contains("/First ") {
            walk(
                objects,
                parse_reference_after(&objects[&id], "/First "),
                chain,
            );
        }
        if objects[&id].contains("/Next ") {
            walk(
                objects,
                parse_reference_after(&objects[&id], "/Next "),
                chain,
            );
        }
    }
    let root = parse_reference_after(catalog_object(objects), "/Outlines ");
    let mut chain = Vec::new();
    if objects[&root].contains("/First ") {
        walk(
            objects,
            parse_reference_after(&objects[&root], "/First "),
            &mut chain,
        );
    }
    chain
}

#[test]
fn postscript_outlines_emit_nested_counts_colors_and_flags() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Title (Root Open) /Count 2 /Color [0.1 0.2 0.3] /F 2 /Dest (x) /OUT pdfmark}%
\special{ps: mark /Title (Child A) /Count 0 /C [0.4 0.5 0.6] /F 1 /Dest (x) /OUT pdfmark}%
\special{ps: mark /Title (Child B) /Count -1 /C [1 0 0] /Dest (x) /OUT pdfmark}%
\special{ps: mark /Title (Grandchild) /Dest (x) /OUT pdfmark}%
\special{ps: mark /Title (Closed Root) /Count -1 /Color [0 1 0] /F 3 /Dest (x) /OUT pdfmark}%
\special{ps: mark /Title (Closed Child) /Dest (x) /OUT pdfmark}%
}\end
"#;
    let pdf = render(source).expect("nested PostScript outlines render");
    let objects = parse_pdf_objects(&pdf);
    let chain = outline_chain(&objects);
    assert_eq!(chain.len(), 6, "{chain:?}");

    let root_open = compact(&objects[&chain[0]]);
    assert!(
        root_open.contains(&format!("/Title {}", pdf_hex(b"Root Open"))),
        "{root_open}"
    );
    assert!(root_open.contains("/Count 2"), "{root_open}");
    assert!(
        root_open.contains("/C [ 0.1000000000 0.2000000000 0.3000000000 ]"),
        "{root_open}"
    );
    assert!(root_open.contains("/F 2"), "{root_open}");

    let child_a = compact(&objects[&chain[1]]);
    assert!(
        child_a.contains(&format!("/Title {}", pdf_hex(b"Child A"))),
        "{child_a}"
    );
    assert!(!child_a.contains("/Count "), "{child_a}");
    assert!(
        child_a.contains("/C [ 0.4000000000 0.5000000000 0.6000000000 ]"),
        "{child_a}"
    );
    assert!(child_a.contains("/F 1"), "{child_a}");
    assert_eq!(
        parse_reference_after(&objects[&chain[0]], "/First "),
        chain[1]
    );
    assert_eq!(
        parse_reference_after(&objects[&chain[0]], "/Next "),
        chain[4]
    );

    let child_b = compact(&objects[&chain[2]]);
    assert!(
        child_b.contains(&format!("/Title {}", pdf_hex(b"Child B"))),
        "{child_b}"
    );
    assert!(child_b.contains("/Count -1"), "{child_b}");
    assert!(
        child_b.contains("/C [ 1.0000000000 0.0000000000 0.0000000000 ]"),
        "{child_b}"
    );
    assert!(!child_b.contains("/Next "), "{child_b}");
    assert_eq!(
        parse_reference_after(&objects[&chain[1]], "/Next "),
        chain[2]
    );
    assert_eq!(
        parse_reference_after(&objects[&chain[2]], "/First "),
        chain[3]
    );
    assert_eq!(
        parse_reference_after(&objects[&chain[2]], "/Last "),
        chain[3]
    );
    assert_eq!(
        parse_reference_after(&objects[&chain[2]], "/Parent "),
        chain[0]
    );

    let grandchild = compact(&objects[&chain[3]]);
    assert!(
        grandchild.contains(&format!("/Title {}", pdf_hex(b"Grandchild"))),
        "{grandchild}"
    );
    assert!(!grandchild.contains("/Count "), "{grandchild}");
    assert!(!grandchild.contains("/Next "), "{grandchild}");
    assert_eq!(
        parse_reference_after(&objects[&chain[3]], "/Parent "),
        chain[2]
    );

    let closed_root = compact(&objects[&chain[4]]);
    assert!(
        closed_root.contains(&format!("/Title {}", pdf_hex(b"Closed Root"))),
        "{closed_root}"
    );
    assert!(closed_root.contains("/Count -1"), "{closed_root}");
    assert!(
        closed_root.contains("/C [ 0.0000000000 1.0000000000 0.0000000000 ]"),
        "{closed_root}"
    );
    assert!(closed_root.contains("/F 3"), "{closed_root}");
    assert_eq!(
        parse_reference_after(&objects[&chain[4]], "/First "),
        chain[5]
    );
    assert_eq!(
        parse_reference_after(&objects[&chain[5]], "/Parent "),
        chain[4]
    );
    assert!(
        !objects[&chain[5]].contains("/Next "),
        "{}",
        objects[&chain[5]]
    );
}

#[test]
fn postscript_outline_counts_and_attributes_reject_malformed_inputs() {
    let render_with_outline = |outline: &str| {
        let source = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
\special{{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}}%
\special{{ps: {outline}}}%
}}\end"#
        );
        render(&source)
    };

    let cases = [
        (
            "mark /Title (Missing child) /Count 2 /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /Count expects more child bookmarks",
        ),
        (
            "mark /Title (Missing child) /Count -1 /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /Count expects more child bookmarks",
        ),
        (
            "mark /Title (Bad count) /Count (x) /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /Count requires a 32-bit integer",
        ),
        (
            "mark /Title (Bad count) /Count 1.5 /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /Count requires a 32-bit integer",
        ),
        (
            "mark /Title (Short color) /C [1 0] /Dest (x) /OUT pdfmark",
            "pdfmark array must contain exactly 3 numbers",
        ),
        (
            "mark /Title (Range color) /C [1.1 0 0] /Dest (x) /OUT pdfmark",
            "pdfmark /Color components must be in 0..1",
        ),
        (
            "mark /Title (Bad color) /C 1 /Dest (x) /OUT pdfmark",
            "pdfmark requires a literal array",
        ),
        (
            "mark /Title (Two colors) /C [0 0 1] /Color [0 1 0] /Dest (x) /OUT pdfmark",
            "pdfmark /OUT cannot combine /C and /Color",
        ),
        (
            "mark /Title (Negative flags) /F -1 /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /F requires a nonnegative 32-bit integer",
        ),
        (
            "mark /Title (Bad flags) /F (x) /Dest (x) /OUT pdfmark",
            "pdfmark /OUT /F requires a nonnegative 32-bit integer",
        ),
    ];
    for (outline, expected) in cases {
        let error = render_with_outline(outline).expect_err("expected malformed outline to fail");
        assert!(
            error.contains(expected),
            "expected {expected:?} in {error:?} for {outline}"
        );
    }
}

#[test]
fn postscript_actions_emit_named_structure_destinations() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}}%
\special{{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /Type /Action /S /GoTo /D (x) /SD [{{elem}} /XYZ 10 20 null] >> /ANN pdfmark}}%
\special{{ps: mark /Rect [5 30 55 45] /Subtype /Link /Action << /S /GoTo /D (x) /SD [{{elem}} /FitH 50] /Next << /S /GoTo /D (x) /SD [{{elem}} /FitV 30] >> >> /ANN pdfmark}}%
\special{{ps: mark /Title (Struct bookmark) /Action << /S /GoTo /D (x) /SD [{{elem}} /FitR 1 2 30 40] >> /OUT pdfmark}}%
}}\end"#
    );
    let pdf = render(&source).expect("PostScript structure destinations render");
    let objects = parse_pdf_objects(&pdf);
    let element = objects
        .iter()
        .find_map(|(&id, body)| {
            (body.contains("/Type /StructElem") && body.contains("/S /Document")).then_some(id)
        })
        .expect("structure element");
    let element_body = compact(&objects[&element]);
    assert!(
        element_body.contains("/K [ << /Type /MCR /Pg "),
        "{element_body}"
    );
    assert!(element_body.ends_with(">> ] >>"), "{element_body}");
    let mut annotations: Vec<u32> = objects
        .iter()
        .filter_map(|(&id, body)| body.contains("/Type /Annot /Subtype /Link").then_some(id))
        .collect();
    annotations.sort_unstable();
    assert_eq!(annotations.len(), 2, "{annotations:?}");

    let first = compact(&objects[&annotations[0]]);
    assert!(
        first.contains(&format!(
            "/A << /Type /Action /S /GoTo /D {} /SD [{element} 0 R /XYZ 10 20 null] >>",
            pdf_hex(b"x")
        )),
        "{first}"
    );
    let second = compact(&objects[&annotations[1]]);
    assert!(
        second.contains(&format!(
            "/A << /S /GoTo /D {} /SD [{element} 0 R /FitH 50] /Next << /S /GoTo /D {} /SD [{element} 0 R /FitV 30] >> >>",
            pdf_hex(b"x"),
            pdf_hex(b"x")
        )),
        "{second}"
    );

    let chain = outline_chain(&objects);
    assert_eq!(chain.len(), 1);
    let bookmark = compact(&objects[&chain[0]]);
    assert!(
        bookmark.contains(&format!(
            "/A << /S /GoTo /D {} /SD [{element} 0 R /FitR 1 2 30 40] >>",
            pdf_hex(b"x")
        )),
        "{bookmark}"
    );
}

#[test]
fn postscript_action_structure_destinations_reject_invalid_targets_and_forms() {
    let without_tree = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /S /GoTo /D (x) /SD [{elem} /Fit] >> /ANN pdfmark}%
}\end"#;
    let error = render(without_tree).unwrap_err();
    assert!(
        error.contains("pdfmark action /SD requires a catalog /StructTreeRoot"),
        "{error}"
    );

    let with_tree = |action: &str| {
        let source = format!(
            r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{STRUCTURE}%
\special{{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}}%
\special{{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action {action} /ANN pdfmark}}%
}}\end"#
        );
        render(&source)
    };
    let cases = [
        (
            "<< /S /GoTo /D (x) /SD [{missing} /Fit] >>",
            "pdfmark action /SD target missing",
        ),
        (
            "<< /S /GoTo /D (x) /SD [{tree} /Fit] >>",
            "pdfmark action /SD target tree must be a /StructElem",
        ),
        (
            "<< /S /GoTo /D (x) /SD [] >>",
            "pdfmark /GoTo action /SD requires a structure element and view",
        ),
        (
            "<< /S /GoTo /D (x) /SD (x) >>",
            "pdfmark /GoTo action /SD requires a [",
        ),
        (
            "<< /S /GoTo /D (x) /SD [{elem}] >>",
            "pdfmark /GoTo action /SD requires a view",
        ),
        (
            "<< /S /GoTo /D (x) /SD [/Document /Fit] >>",
            "pdfmark /GoTo action /SD requires a {name} structure element reference",
        ),
        (
            "<< /S /GoTo /D (x) /SD [{elem} /Bogus] >>",
            "unsupported pdfmark /GoTo action /SD view /Bogus",
        ),
        (
            "<< /S /GoTo /D (x) /SD [{elem} /XYZ 1 2] >>",
            "pdfmark /GoTo action /SD: PDF opening view has the wrong number of operands",
        ),
        (
            "<< /S /GoTo /D (x) /SD [{elem} /XYZ 1 2 -1] >>",
            "pdfmark /GoTo action /SD: invalid PDF opening view coordinate or zoom",
        ),
    ];
    for (action, expected) in cases {
        let error = with_tree(action).expect_err("expected malformed /SD to fail");
        assert!(
            error.contains(expected),
            "expected {expected:?} in {error:?} for {action}"
        );
    }

    let unlinked = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {root} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {elem} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {linked} /type /dict /OBJ pdfmark}%
\special{ps: mark /_objdef {tree} /type /dict /OBJ pdfmark}%
\special{ps: mark {root} << /Type /StructTreeRoot /K [{linked}] /ParentTree {tree} >> /PUT pdfmark}%
\special{ps: mark {tree} << /Nums [0 [{linked}]] >> /PUT pdfmark}%
\special{ps: mark {linked} << /Type /StructElem /S /Document /P {root} /K [<< /Type /MCR /Pg {Page1} /MCID 0 >>] >> /PUT pdfmark}%
\special{ps: mark {elem} << /Type /StructElem /S /Sect /P {root} >> /PUT pdfmark}%
\special{ps: mark {ThisPage} << /StructParents 0 >> /PUT pdfmark}%
\special{ps: mark {Catalog} << /StructTreeRoot {root} >> /PUT pdfmark}%
\special{ps: mark /P << /MCID 0 >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /Dest (x) /Page 1 /View [/Fit] /DEST pdfmark}%
\special{ps: mark /Rect [5 5 55 25] /Subtype /Link /Action << /S /GoTo /D (x) /SD [{elem} /Fit] >> /ANN pdfmark}%
}\end"#;
    let error = render(unlinked).expect_err("unlinked /SD target must fail");
    assert!(
        error.contains("pdfmark action /SD target elem must be linked through /StructTreeRoot /K"),
        "{error}"
    );
}
