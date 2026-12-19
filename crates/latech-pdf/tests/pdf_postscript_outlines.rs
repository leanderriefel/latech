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
