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

fn page(body: &str) -> String {
    format!(
        "\\catcode123=1 \\catcode125=2 \\pdfoutput=0\n\\shipout\\hbox{{\\special{{papersize=200bp,100bp}}%\n{body}\n}}\n\\end\n"
    )
}

fn reject(body: &str, expected: &str) {
    let source = page(body);
    let error = render(&source).expect_err("expected PostScript optional-content mark to fail");
    assert!(
        error.contains(expected),
        "expected {expected:?} in {error:?} for source:\n{source}"
    );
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

fn catalog_object(objects: &BTreeMap<u32, String>) -> &str {
    objects
        .values()
        .find(|body| body.contains("/Type /Catalog"))
        .expect("catalog object")
}

fn page_ids(objects: &BTreeMap<u32, String>) -> Vec<u32> {
    let root = parse_reference_after(catalog_object(objects), "/Pages ");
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

fn pdf_hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for &byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out.push('>');
    out
}

const OCG_DEFS: &str = r#"\special{ps: mark /_objdef {layerA} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerA} << /Type /OCG /Name (Layer A) >> /PUT pdfmark}%
\special{ps: mark /_objdef {layerB} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerB} << /Type /OCG /Name (Layer B) >> /PUT pdfmark}%"#;

#[test]
fn postscript_ocproperties_and_oc_marked_content_emit_catalog_resources_and_content() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{OCG_DEFS}
\special{{ps: mark /_objdef {{layers}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{layers}} 0 [ {{layerA}} {{layerB}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark /_objdef {{order}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{order}} 0 [ {{layerB}} {{layerA}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{layers}} /D << /Name (Default) /BaseState /ON /OFF [{{layerB}}] /Order {{order}} /ListMode /VisiblePages /AS [<< /Event /View /OCGs {{layers}} /Category [/View] >> << /Event /Print /OCGs {{layers}} /Category [/Print] >>] >> >> >> /PUT pdfmark}}%
\special{{ps: mark /OC {{layerA}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
}}
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
\special{{ps: mark /OC {{layerB}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("PostScript optional content renders");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    assert_eq!(page_ids(&objects).len(), 2);
    let layer_a = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")))
                .then_some(id)
        })
        .expect("layerA object");
    let layer_b = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")))
                .then_some(id)
        })
        .expect("layerB object");
    let layers = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("[ {layer_a} 0 R {layer_b} 0 R ]")).then_some(id)
        })
        .expect("layers array");
    let order = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("[ {layer_b} 0 R {layer_a} 0 R ]")).then_some(id)
        })
        .expect("order array");

    let catalog = compact(catalog_object(&objects));
    let expected = format!(
        "/OCProperties << /OCGs {layers} 0 R /D << /Name {} /BaseState /ON /OFF [ {layer_b} 0 R ] /Order {order} 0 R /ListMode /VisiblePages /AS [ << /Event /View /OCGs {layers} 0 R /Category [ /View ] >> << /Event /Print /OCGs {layers} 0 R /Category [ /Print ] >> ] >> >>",
        pdf_hex(b"Default")
    );
    assert!(catalog.contains(&expected), "{catalog}");

    let pages = page_ids(&objects);
    let first_props_id = parse_reference_after(&compact(&objects[&pages[0]]), "/Properties ");
    let second_props_id = parse_reference_after(&compact(&objects[&pages[1]]), "/Properties ");
    assert_ne!(first_props_id, second_props_id);
    assert_eq!(
        compact(&objects[&first_props_id]),
        format!("<< /oc1 {layer_a} 0 R >>")
    );
    assert_eq!(
        compact(&objects[&second_props_id]),
        format!("<< /oc2 {layer_b} 0 R >>")
    );

    let first_content = parse_reference_after(&compact(&objects[&pages[0]]), "/Contents ");
    let second_content = parse_reference_after(&compact(&objects[&pages[1]]), "/Contents ");
    assert!(
        objects[&first_content].contains("/OC /oc1 BDC\nEMC\n"),
        "{}",
        objects[&first_content]
    );
    assert!(
        objects[&second_content].contains("/OC /oc2 BDC\nEMC\n"),
        "{}",
        objects[&second_content]
    );
}

#[test]
fn postscript_ocproperties_support_named_objects_and_full_bounded_configuration() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{OCG_DEFS}
\special{{ps: mark /_objdef {{ocprops}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{ocprops}} << /OCGs [{{layerA}} {{layerB}}] /D << /Name (Direct) /Intent [/View /Design] /BaseState /OFF /ON [{{layerA}}] /RBGroups [[{{layerA}} {{layerB}}]] /Locked [{{layerB}}] >> /Configs [<< /Name (Alt) /BaseState /ON >>] >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties {{ocprops}} >> /PUT pdfmark}}%
\special{{ps: mark /OC {{layerA}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("named PostScript OCProperties renders");
    let objects = parse_pdf_objects(&pdf);
    let layer_a = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")))
                .then_some(id)
        })
        .expect("layerA object");
    let layer_b = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")))
                .then_some(id)
        })
        .expect("layerB object");
    let props = objects
        .iter()
        .find_map(|(&id, body)| compact(body).starts_with("<< /OCGs [").then_some(id))
        .expect("OCProperties object");
    assert!(
        compact(catalog_object(&objects)).contains(&format!("/OCProperties {props} 0 R")),
        "{}",
        catalog_object(&objects)
    );
    let expected = format!(
        "<< /OCGs [ {layer_a} 0 R {layer_b} 0 R ] /D << /Name {} /Intent [ /View /Design ] /BaseState /OFF /ON [ {layer_a} 0 R ] /RBGroups [ [ {layer_a} 0 R {layer_b} 0 R ] ] /Locked [ {layer_b} 0 R ] >> /Configs [ << /Name {} /BaseState /ON >> ] >>",
        pdf_hex(b"Direct"),
        pdf_hex(b"Alt")
    );
    assert_eq!(compact(&objects[&props]), compact(&expected));

    let page_id = page_ids(&objects)[0];
    let props_id = parse_reference_after(&compact(&objects[&page_id]), "/Properties ");
    assert_eq!(
        compact(&objects[&props_id]),
        format!("<< /oc1 {layer_a} 0 R >>")
    );
}

#[test]
fn postscript_ocmd_membership_properties_emit_validated_objects() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{OCG_DEFS}
\special{{ps: mark /_objdef {{membership}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{membership}} << /Type /OCMD /OCGs [{{layerA}} {{layerB}}] /P /AllOff /VE [/And {{layerA}} [/Not {{layerB}}]] >> /PUT pdfmark}}%
\special{{ps: mark /_objdef {{single}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{single}} << /Type /OCMD /OCGs {{layerA}} /P /AnyOn >> /PUT pdfmark}}%
\special{{ps: mark /OC {{membership}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
\special{{ps: mark /OC {{single}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("PostScript OCMD marked content renders");
    let objects = parse_pdf_objects(&pdf);
    let layer_a = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")))
                .then_some(id)
        })
        .expect("layerA object");
    let layer_b = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")))
                .then_some(id)
        })
        .expect("layerB object");
    let membership = objects
        .iter()
        .find_map(|(&id, body)| compact(body).contains("/Type /OCMD").then_some(id))
        .expect("OCMD object");
    let single = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("<< /Type /OCMD /OCGs {layer_a} 0 R /P /AnyOn >>"))
                .then_some(id)
        })
        .expect("single-OCG OCMD object");
    assert_eq!(
        compact(&objects[&membership]),
        compact(&format!(
            "<< /Type /OCMD /OCGs [ {layer_a} 0 R {layer_b} 0 R ] /P /AllOff /VE [/And {layer_a} 0 R [/Not {layer_b} 0 R]] >>"
        ))
    );
    let page_id = page_ids(&objects)[0];
    let props_id = parse_reference_after(&compact(&objects[&page_id]), "/Properties ");
    assert_eq!(
        compact(&objects[&props_id]),
        format!("<< /oc1 {membership} 0 R /oc2 {single} 0 R >>")
    );
    let content = parse_reference_after(&compact(&objects[&page_id]), "/Contents ");
    assert!(
        objects[&content].contains("/OC /oc1 BDC\nEMC\n/OC /oc2 BDC\nEMC\n"),
        "{}",
        objects[&content]
    );
}

#[test]
fn postscript_ocmd_and_oc_properties_reject_malformed_inputs() {
    let with_ocgs = format!("{OCG_DEFS}\n");
    let reject_ocmd = |body: &str, expected: &str| {
        let source = format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{membership}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{membership}} {body} /PUT pdfmark}}%\n\\special{{ps: mark /OC {{membership}} /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        );
        reject(&source, expected);
    };
    reject_ocmd(
        "<< /Type /OCMD /P /Bogus >>",
        "pdfmark /OCMD /P requires /AllOn, /AnyOn, /AnyOff or /AllOff",
    );
    reject_ocmd(
        "<< /Type /OCMD /Bogus 1 >>",
        "unsupported or invalid pdfmark /OCMD entry /Bogus",
    );
    reject_ocmd(
        "<< /Type /OCMD /OCGs 1 >>",
        "pdfmark /OCMD /OCGs requires a {name} reference or array of {name} OCG references",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [] >>",
        "pdfmark /OCMD /VE requires an operator and operands",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [/Not] >>",
        "pdfmark /OCMD /VE /Not requires exactly one operand",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [/And] >>",
        "pdfmark /OCMD /VE /And requires at least one operand",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [/Xor {layerA}] >>",
        "pdfmark /OCMD /VE operator requires /And, /Or or /Not, not /Xor",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [/And (layerA)] >>",
        "pdfmark /OCMD /VE operands require {name} OCG references or nested expressions",
    );
    reject_ocmd(
        "<< /Type /OCMD /VE [/And {missing}] >>",
        "pdfmark /OCMD membership /VE OCG reference missing: undefined pdfmark structure object missing",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{other}} << /FS /URL /F (https://example.test/x) >> /PUT pdfmark}}%\n\\special{{ps: mark /_objdef {{membership}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{membership}} << /Type /OCMD /OCGs {{other}} >> /PUT pdfmark}}%\n\\special{{ps: mark /OC {{membership}} /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        ),
        "pdfmark /OCMD membership /OCGs reference other must be an OCG dictionary or OCG array",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /SetOCGState /State [/ON {{layerA}} {{layerB}}] >> /ANN pdfmark}}%\n\\special{{ps: mark /_objdef {{membership}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{membership}} << /Type /OCMD /OCGs [{{layerA}}] >> /PUT pdfmark}}%"
        ),
        "pdfmark OCMD object membership is unreachable from /OC marked content",
    );
}

#[test]
fn postscript_ocproperties_and_marked_content_reject_malformed_inputs() {
    let with_ocgs = format!("{OCG_DEFS}\n");
    let catalog = |properties: &str| {
        format!(
            "{with_ocgs}\\special{{ps: mark {{Catalog}} << /OCProperties {properties} >> /PUT pdfmark}}%"
        )
    };
    let direct_ocgs = "\\special{ps: mark /_objdef {layers} /type /array /OBJ pdfmark}%\n\\special{ps: mark {layers} 0 [{layerA}] /PUTINTERVAL pdfmark}%\n";
    let reject_catalog = reject;

    reject_catalog(
        "\\special{ps: mark {Catalog} << /OCProperties 1 >> /PUT pdfmark}%",
        "pdfmark /OCProperties requires a dictionary or {name} reference",
    );
    reject_catalog(
        &catalog("<< /D << >> >>"),
        "pdfmark /OCProperties requires /OCGs",
    );
    reject_catalog(
        &catalog("<< /OCGs [{layerA}] >>"),
        "pdfmark /OCProperties requires /D",
    );
    reject_catalog(
        &catalog("<< /OCGs [{layerA}] /D << >> /Bogus 1 >>"),
        "unsupported or invalid pdfmark /OCProperties entry /Bogus",
    );
    reject_catalog(
        &catalog("<< /OCGs [{layerA} {layerA}] /D << >> >>"),
        "pdfmark /OCProperties /OCGs repeats OCG reference layerA",
    );
    reject_catalog(
        &catalog("<< /OCGs [{layerA}] /D << /ON [{layerB}] >> >>"),
        "references OCG layerB not listed in /OCGs",
    );
    reject_catalog(
        &catalog("<< /OCGs [{layerA}] /D << /BaseState /Maybe >> >>"),
        "pdfmark /OCProperties /D /BaseState requires /ON or /OFF",
    );
    reject_catalog(
        &format!(
            "{direct_ocgs}{with_ocgs}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{layers}} /D << /AS [<< /Event /View /OCGs [{{layerB}}] >>] >> >> >> /PUT pdfmark}}%"
        ),
        "references OCG layerB not listed in /OCGs",
    );
    reject_catalog(
        &format!(
            "{direct_ocgs}{with_ocgs}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{missing}} /D << >> >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /OCGs reference missing: undefined pdfmark structure object missing",
    );
    reject_catalog(
        &catalog(
            "<< /OCGs [{layerA}] /D << /AS [<< /Event /View /OCGs [{layerA}] /Category [/Bogus] >>] >> >>",
        ),
        "/Category entry /Bogus is not a standard usage category",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /Rect [1 1 10 10] /Subtype /Link /Action << /S /SetOCGState /State [/ON {{layerA}} {{layerB}}] >> /ANN pdfmark}}%\n\\special{{ps: mark /_objdef {{ocprops}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{ocprops}} << /OCGs [{{layerA}}] /D << >> >> /PUT pdfmark}}%"
        ),
        "pdfmark OCProperties object ocprops is unreachable from catalog /OCProperties",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{ocprops}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{ocprops}} << /D << >> >> /PUT pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties {{ocprops}} >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties requires /OCGs",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{other}} << /Type /OCG /Name (Other) >> /PUT pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties {{other}} >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties reference other must be an OCProperties dictionary",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /OC {{missingLayer}} /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        ),
        "pdfmark /OC marked-content property reference missingLayer: undefined pdfmark structure object missingLayer",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{other}} << /FS /URL /F (https://example.test/x) >> /PUT pdfmark}}%\n\\special{{ps: mark /OC {{other}} /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        ),
        "must be a /Type /OCG or /Type /OCMD dictionary",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /Span {{layerA}} /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        ),
        "unsupported /BDC pdfmark named property: expected the /OC tag",
    );
    reject(
        &format!("{with_ocgs}\\special{{ps: mark /OC {{layerA}} /BDC pdfmark}}%"),
        "unclosed pdfmark marked-content sequence at end of page",
    );
    reject(
        &format!(
            "{direct_ocgs}{with_ocgs}\\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{other}} << /Type /OCG /Name (Other) >> /PUT pdfmark}}%\n\\special{{ps: mark /_objdef {{gap}} /type /array /OBJ pdfmark}}%\n\\special{{ps: mark {{gap}} 1 [{{layerA}}] /PUTINTERVAL pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{gap}} /D << >> >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /OCGs array gap has an empty slot",
    );
}

#[test]
fn postscript_ocg_usage_dictionaries_emit_standard_categories() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {layerA} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerA} << /Type /OCG /Name (Layer A) /Usage << /View << /ViewState /ON >> /Print << /PrintState /OFF /Subtype /Watermark >> /Export << /ExportState /ON >> /Zoom << /min 0.5 /max 2.5 >> /Language << /Lang (en-US) /Preferred /ON >> /User << /Type /Ind /Name [(Alice) (Bob)] >> /PageElement << /Subtype /BG >> /CreatorInfo << /Creator (Latech) /Subtype /Artwork /Vendor (Example) >> >> >> /PUT pdfmark}%
\special{ps: mark /_objdef {layerB} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerB} << /Type /OCG /Name (Layer B) /Usage << /View << /ViewState /OFF >> /User << /Type /Org /Name (Acme) >> /CreatorInfo << /Creator (Latech) /Subtype /Logo /Approved true /Label /Final /Meta << /Empty << >> /Owner (Team) >> /Note -2 /Notes (ok) /Rank 3 /Ratio 1.5 /Tags [null (x) 3] >> >> >> /PUT pdfmark}%
\special{ps: mark /_objdef {layerC} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerC} << /Type /OCG /Name (Layer C) /Usage << >> >> /PUT pdfmark}%
\special{ps: mark /_objdef {layers} /type /array /OBJ pdfmark}%
\special{ps: mark {layers} 0 [ {layerA} {layerB} {layerC} ] /PUTINTERVAL pdfmark}%
\special{ps: mark {Catalog} << /OCProperties << /OCGs {layers} /D << /Name (Default) /BaseState /ON /Order [{layerA} {layerB} {layerC}] >> >> >> /PUT pdfmark}%
\special{ps: mark /OC {layerA} /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("PostScript OCG usage renders");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    let expected_a = format!(
        "<< /Type /OCG /Name {} /Usage << /View << /ViewState /ON >> /Print << /PrintState /OFF /Subtype /Watermark >> /Export << /ExportState /ON >> /Zoom << /min 0.5 /max 2.5 >> /Language << /Lang {} /Preferred /ON >> /User << /Type /Ind /Name [ {} {} ] >> /PageElement << /Subtype /BG >> /CreatorInfo << /Creator {} /Subtype /Artwork /Vendor {} >> >> >>",
        pdf_hex(b"Layer A"),
        pdf_hex(b"en-US"),
        pdf_hex(b"Alice"),
        pdf_hex(b"Bob"),
        pdf_hex(b"Latech"),
        pdf_hex(b"Example"),
    );
    let expected_b = format!(
        "<< /Type /OCG /Name {} /Usage << /View << /ViewState /OFF >> /User << /Type /Org /Name {} >> /CreatorInfo << /Creator {} /Subtype /Logo /Approved true /Label /Final /Meta << /Empty << >> /Owner {} >> /Note -2 /Notes {} /Rank 3 /Ratio 1.5 /Tags [ null {} 3 ] >> >> >>",
        pdf_hex(b"Layer B"),
        pdf_hex(b"Acme"),
        pdf_hex(b"Latech"),
        pdf_hex(b"Team"),
        pdf_hex(b"ok"),
        pdf_hex(b"x"),
    );
    let expected_c = format!(
        "<< /Type /OCG /Name {} /Usage << >> >>",
        pdf_hex(b"Layer C")
    );
    let find_object = |expected: &str| {
        objects
            .iter()
            .find_map(|(&id, body)| (compact(body) == expected).then_some(id))
            .unwrap_or_else(|| panic!("missing PDF object body {expected}"))
    };
    let layer_a = find_object(&expected_a);
    let layer_b = find_object(&expected_b);
    let layer_c = find_object(&expected_c);
    assert_eq!(
        objects
            .values()
            .filter(|body| body.contains("/Type /OCG"))
            .count(),
        3
    );
    let layers = objects
        .iter()
        .find_map(|(&id, body)| {
            (compact(body) == format!("[ {layer_a} 0 R {layer_b} 0 R {layer_c} 0 R ]"))
                .then_some(id)
        })
        .expect("layers array");
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!("/OCProperties << /OCGs {layers} 0 R /D <<")),
        "{catalog}"
    );
    let page_id = page_ids(&objects)[0];
    let props_id = parse_reference_after(&compact(&objects[&page_id]), "/Properties ");
    assert_eq!(
        compact(&objects[&props_id]),
        format!("<< /oc1 {layer_a} 0 R >>")
    );
    let content = parse_reference_after(&compact(&objects[&page_id]), "/Contents ");
    assert!(
        objects[&content].contains("/OC /oc1 BDC\nEMC\n"),
        "{}",
        objects[&content]
    );
}

#[test]
fn postscript_ocg_usage_rejects_malformed_entries() {
    let reject_usage = |usage: &str, expected: &str| {
        let body = [
            "\\special{ps: mark /_objdef {layer} /type /dict /OBJ pdfmark}%\n",
            "\\special{ps: mark {layer} << /Type /OCG /Name (Layer) ",
            usage,
            " >> /PUT pdfmark}%",
        ]
        .concat();
        reject(&body, expected);
    };
    for (usage, expected) in [
        ("/Usage 1", "pdfmark /OCG /Usage requires a dictionary"),
        (
            "/Usage {other}",
            "pdfmark /OCG /Usage requires a dictionary",
        ),
        (
            "/Usage << /Bogus << >> >>",
            "unsupported or invalid pdfmark /OCG /Usage entry /Bogus",
        ),
        (
            "/Usage << /View [] >>",
            "pdfmark /OCG /Usage /View requires a dictionary",
        ),
        (
            "/Usage << /View << /ViewState /Maybe >> >>",
            "pdfmark /OCG /Usage /View /ViewState requires /ON or /OFF",
        ),
        (
            "/Usage << /View << /ViewState /ON /Extra 1 >> >>",
            "unsupported or invalid pdfmark /OCG /Usage /View entry /Extra",
        ),
        (
            "/Usage << /View << >> >>",
            "pdfmark /OCG /Usage /View requires /ViewState",
        ),
        (
            "/Usage << /Print << /PrintState 1 >> >>",
            "pdfmark /OCG /Usage /Print /PrintState requires /ON or /OFF",
        ),
        (
            "/Usage << /Print << /Subtype () >> >>",
            "pdfmark /OCG /Usage /Print /Subtype requires a nonempty name",
        ),
        (
            "/Usage << /Export << >> >>",
            "pdfmark /OCG /Usage /Export requires /ExportState",
        ),
        (
            "/Usage << /Export << /ExportState /Nope >> >>",
            "pdfmark /OCG /Usage /Export /ExportState requires /ON or /OFF",
        ),
        (
            "/Usage << /Zoom << >> >>",
            "pdfmark /OCG /Usage /Zoom requires /min or /max",
        ),
        (
            "/Usage << /Zoom << /min -1 >> >>",
            "pdfmark /OCG /Usage /Zoom /min requires a finite nonnegative number",
        ),
        (
            "/Usage << /Zoom << /min 2 /max 1 >> >>",
            "pdfmark /OCG /Usage /Zoom requires /min less than or equal to /max",
        ),
        (
            "/Usage << /Zoom << /min (x) >> >>",
            "pdfmark /OCG /Usage /Zoom /min requires a finite nonnegative number",
        ),
        (
            "/Usage << /Language << /Lang () >> >>",
            "pdfmark /OCG /Usage /Language /Lang requires a nonempty string",
        ),
        (
            "/Usage << /Language << /Lang (en-US) /Preferred /Maybe >> >>",
            "pdfmark /OCG /Usage /Language /Preferred requires /ON or /OFF",
        ),
        (
            "/Usage << /Language << /Preferred /ON >> >>",
            "pdfmark /OCG /Usage /Language requires /Lang",
        ),
        (
            "/Usage << /User << /Type /Ind >> >>",
            "pdfmark /OCG /Usage /User requires /Name",
        ),
        (
            "/Usage << /User << /Type /Ind /Name [] >> >>",
            "pdfmark /OCG /Usage /User /Name requires a nonempty string or array of strings",
        ),
        (
            "/Usage << /User << /Type /Ind /Name () >> >>",
            "pdfmark /OCG /Usage /User /Name requires a nonempty string or array of strings",
        ),
        (
            "/Usage << /User << /Type /Ind /Name [(A) 1] >> >>",
            "pdfmark /OCG /Usage /User /Name entries require nonempty strings",
        ),
        (
            "/Usage << /User << /Type /Other /Name (A) >> >>",
            "pdfmark /OCG /Usage /User /Type requires /Ind, /Ttl or /Org",
        ),
        (
            "/Usage << /User << /Name (A) >> >>",
            "pdfmark /OCG /Usage /User requires /Type",
        ),
        (
            "/Usage << /PageElement << /Subtype /Bad >> >>",
            "pdfmark /OCG /Usage /PageElement /Subtype requires /HF, /FG, /BG or /L",
        ),
        (
            "/Usage << /PageElement << >> >>",
            "pdfmark /OCG /Usage /PageElement requires /Subtype",
        ),
        (
            "/Usage << /CreatorInfo << /Subtype /Artwork >> >>",
            "pdfmark /OCG /Usage /CreatorInfo requires /Creator",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) >> >>",
            "pdfmark /OCG /Usage /CreatorInfo requires /Subtype",
        ),
        (
            "/Usage << /CreatorInfo << /Creator () /Subtype /Artwork >> >>",
            "pdfmark /OCG /Usage /CreatorInfo /Creator requires a nonempty string",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) /Subtype () >> >>",
            "pdfmark /OCG /Usage /CreatorInfo /Subtype requires a nonempty name",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) /Subtype /Artwork /Vendor {other} >> >>",
            "pdfmark /OCG /Usage /CreatorInfo cannot contain indirect references",
        ),
        (
            "/Usage << /CreatorInfo << /Creator (App) /Subtype /Artwork /Meta << /Vendor {other} >> >> >>",
            "pdfmark /OCG /Usage /CreatorInfo cannot contain indirect references",
        ),
    ] {
        reject_usage(usage, expected);
    }
}

#[test]
fn postscript_ocg_usage_requires_pdf_1_5() {
    let source = |minor: u32| {
        format!(
            r#"\catcode123=1 \catcode125=2 \pdfminorversion={minor}
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
\special{{ps: mark /_objdef {{layer}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{layer}} << /Type /OCG /Name (Layer) /Usage << /View << /ViewState /ON >> >> >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layer}}] /D << >> >> >> /PUT pdfmark}}%
}}
\end
"#
        )
    };
    let error = render(&source(4)).expect_err("PDF 1.4 must reject OCG /Usage");
    assert!(
        error.contains("pdfmark /OCG /Usage requires PDF 1.5"),
        "{error}"
    );
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.4"),
        "{error}"
    );
    let pdf = render(&source(5)).expect("PDF 1.5 accepts OCG /Usage");
    assert!(pdf.starts_with(b"%PDF-1.5"));
}

const NAMED_CONFIG_DEFS: &str = r#"\special{ps: mark /_objdef {layerA} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerA} << /Type /OCG /Name (Layer A) >> /PUT pdfmark}%
\special{ps: mark /_objdef {layerB} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerB} << /Type /OCG /Name (Layer B) >> /PUT pdfmark}%
\special{ps: mark /_objdef {layers} /type /array /OBJ pdfmark}%
\special{ps: mark {layers} 0 [ {layerA} {layerB} ] /PUTINTERVAL pdfmark}%"#;

fn find_object(objects: &BTreeMap<u32, String>, body: &str) -> u32 {
    objects
        .iter()
        .find_map(|(&id, actual)| (compact(actual) == compact(body)).then_some(id))
        .unwrap_or_else(|| panic!("missing PDF object body {body}"))
}

#[test]
fn postscript_ocproperties_accept_named_configuration_objects() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{NAMED_CONFIG_DEFS}
\special{{ps: mark /_objdef {{defaultCfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{defaultCfg}} << /Name (Named Default) /Intent [/View /Design] /BaseState /ON /ON {{layers}} /OFF [{{layerB}}] /Order [{{layerA}} [{{layerB}}]] /RBGroups [[{{layerA}} {{layerB}}]] /Locked [{{layerB}}] /ListMode /AllPages /AS [<< /Event /View /OCGs {{layers}} /Category [/View] >>] >> /PUT pdfmark}}%
\special{{ps: mark /_objdef {{altCfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{altCfg}} << /Name (Named Alt) /Intent /Print /BaseState /OFF /ON [{{layerA}}] >> /PUT pdfmark}}%
\special{{ps: mark /_objdef {{emptyCfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{emptyCfg}} << >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{layers}} /D {{defaultCfg}} /Configs [{{altCfg}} {{emptyCfg}} << /Name (Direct Alt) /BaseState /ON >>] >> >> /PUT pdfmark}}%
\special{{ps: mark /OC {{layerA}} /BDC pdfmark}}%
\special{{ps: mark /EMC pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("named PostScript OC configurations render");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    let layer_a = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")),
    );
    let layer_b = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")),
    );
    let layers = find_object(&objects, &format!("[ {layer_a} 0 R {layer_b} 0 R ]"));
    let default_cfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Named Default")))
                .then_some(id)
        })
        .expect("named default configuration object");
    assert_eq!(
        compact(&objects[&default_cfg]),
        compact(&format!(
            "<< /Name {} /Intent [ /View /Design ] /BaseState /ON /ON {} 0 R /OFF [ {layer_b} 0 R ] /Order [ {layer_a} 0 R [ {layer_b} 0 R ] ] /RBGroups [ [ {layer_a} 0 R {layer_b} 0 R ] ] /Locked [ {layer_b} 0 R ] /ListMode /AllPages /AS [ << /Event /View /OCGs {} 0 R /Category [ /View ] >> ] >>",
            pdf_hex(b"Named Default"),
            layers,
            layers,
        ))
    );
    let alt_cfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Named Alt")))
                .then_some(id)
        })
        .expect("named alternate configuration object");
    assert_eq!(
        compact(&objects[&alt_cfg]),
        compact(&format!(
            "<< /Name {} /Intent /Print /BaseState /OFF /ON [ {layer_a} 0 R ] >>",
            pdf_hex(b"Named Alt")
        ))
    );
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!(
            "/OCProperties << /OCGs {layers} 0 R /D {default_cfg} 0 R /Configs ["
        )),
        "{catalog}"
    );
    let configs_part = catalog.split_once("/Configs [").expect("Configs array").1;
    let end = configs_part.find("<<").unwrap_or(configs_part.len());
    let refs = parse_ref_list(&configs_part[..end]);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0], alt_cfg);
    let empty_cfg = refs[1];
    assert_eq!(compact(&objects[&empty_cfg]), "<< >>");
    assert!(
        catalog.contains(&format!(
            "/Configs [ {alt_cfg} 0 R {empty_cfg} 0 R << /Name {} /BaseState /ON >> ] >>",
            pdf_hex(b"Direct Alt")
        )),
        "{catalog}"
    );
    assert!(
        objects.values().all(|body| compact(body)
            != format!("<< /Name {} /BaseState /ON >>", pdf_hex(b"Direct Alt"))),
        "direct configuration must stay inline"
    );
    let page_id = page_ids(&objects)[0];
    let props_id = parse_reference_after(&compact(&objects[&page_id]), "/Properties ");
    assert_eq!(
        compact(&objects[&props_id]),
        format!("<< /oc1 {layer_a} 0 R >>")
    );
    let content = parse_reference_after(&compact(&objects[&page_id]), "/Contents ");
    assert!(
        objects[&content].contains("/OC /oc1 BDC\nEMC\n"),
        "{}",
        objects[&content]
    );
}

#[test]
fn postscript_named_ocproperties_accept_named_configuration_objects() {
    let source = format!(
        r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{NAMED_CONFIG_DEFS}
\special{{ps: mark /_objdef {{order}} /type /array /OBJ pdfmark}}%
\special{{ps: mark {{order}} 0 [ {{layerB}} {{layerA}} ] /PUTINTERVAL pdfmark}}%
\special{{ps: mark /_objdef {{altCfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{altCfg}} << /Name (Named Alt) /BaseState /OFF /Order {{order}} /ON {{layers}} >> /PUT pdfmark}}%
\special{{ps: mark /_objdef {{defaultCfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{defaultCfg}} << /Name (Named Default) /BaseState /ON >> /PUT pdfmark}}%
\special{{ps: mark /_objdef {{ocprops}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{ocprops}} << /OCGs {{layers}} /D {{defaultCfg}} /Configs [{{altCfg}}] >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties {{ocprops}} >> /PUT pdfmark}}%
}}
\end
"#
    );
    let pdf = render(&source).expect("named OCProperties with named configurations render");
    let objects = parse_pdf_objects(&pdf);
    let layer_a = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")),
    );
    let layer_b = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")),
    );
    let layers = find_object(&objects, &format!("[ {layer_a} 0 R {layer_b} 0 R ]"));
    let order = find_object(&objects, &format!("[ {layer_b} 0 R {layer_a} 0 R ]"));
    let default_cfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Named Default")))
                .then_some(id)
        })
        .expect("named default configuration object");
    let alt_cfg = objects
        .iter()
        .find_map(|(&id, body)| {
            body.contains(&format!("/Name {}", pdf_hex(b"Named Alt")))
                .then_some(id)
        })
        .expect("named alternate configuration object");
    assert_eq!(
        compact(&objects[&alt_cfg]),
        compact(&format!(
            "<< /Name {} /BaseState /OFF /ON {layers} 0 R /Order {order} 0 R >>",
            pdf_hex(b"Named Alt")
        ))
    );
    let props = find_object(
        &objects,
        &format!("<< /OCGs {layers} 0 R /D {default_cfg} 0 R /Configs [ {alt_cfg} 0 R ] >>"),
    );
    let catalog = compact(catalog_object(&objects));
    assert!(
        catalog.contains(&format!("/OCProperties {props} 0 R")),
        "{catalog}"
    );
}

#[test]
fn postscript_named_configurations_reject_malformed_references_and_bodies() {
    let with_layers = format!("{NAMED_CONFIG_DEFS}\n");
    let config_source = |config: &str, properties: &str| {
        format!(
            "{with_layers}\\special{{ps: mark /_objdef {{cfg}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{cfg}} {config} /PUT pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties {properties} >> /PUT pdfmark}}%"
        )
    };
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D {{missing}} >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /D reference missing: undefined pdfmark structure object missing",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D {{layerA}} >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /D reference layerA must be a configuration dictionary",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark /_objdef {{mapping}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{mapping}} << /Custom /P >> /PUT pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D {{mapping}} >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /D reference mapping must be a configuration dictionary",
    );
    reject(
        &config_source("<< /BaseState /Maybe >>", "<< /OCGs [{layerA}] /D {cfg} >>"),
        "pdfmark /OCProperties configuration /BaseState requires /ON or /OFF",
    );
    reject(
        &config_source(
            "<< /BaseState /ON /Bogus 1 >>",
            "<< /OCGs [{layerA}] /D {cfg} >>",
        ),
        "unsupported or invalid pdfmark /OCProperties configuration entry /Bogus",
    );
    reject(
        &config_source(
            "<< /BaseState /ON /Name 5 >>",
            "<< /OCGs [{layerA}] /D {cfg} >>",
        ),
        "pdfmark /OCProperties configuration /Name requires a string",
    );
    reject(
        &config_source("<< /OFF [{layerB}] >>", "<< /OCGs [{layerA}] /D {cfg} >>"),
        "pdfmark /OCProperties /D reference cfg /OFF references OCG layerB not listed in /OCGs",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D << >> /Configs [{{layerA}}] >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /Configs[0] reference layerA must be a configuration dictionary",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D 5 >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /D requires a configuration dictionary or {name} reference",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D << >> /Configs [(x)] >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /Configs entry requires a configuration dictionary or {name} reference",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D << >> /Configs [{{missing}}] >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /Configs[0] reference missing: undefined pdfmark structure object missing",
    );
    reject(
        &format!(
            "{with_layers}\\special{{ps: mark /_objdef {{cfg}} /type /array /OBJ pdfmark}}%\n\\special{{ps: mark {{cfg}} 0 [] /PUTINTERVAL pdfmark}}%\n\\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs [{{layerA}}] /D {{cfg}} >> >> /PUT pdfmark}}%"
        ),
        "pdfmark /OCProperties /D reference cfg: pdfmark structure reference cfg must be a /dict object",
    );
    reject(
        "\\special{ps: mark /_objdef {orphanCfg} /type /dict /OBJ pdfmark}%\n\\special{ps: mark {orphanCfg} << /BaseState /ON >> /PUT pdfmark}%",
        "pdfmark OC configuration object orphanCfg is unreachable from catalog /OCProperties /D or /Configs",
    );
}

#[test]
fn postscript_named_configurations_require_pdf_1_5() {
    let source = |minor: u32| {
        format!(
            r#"\catcode123=1 \catcode125=2 \pdfminorversion={minor}
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{NAMED_CONFIG_DEFS}
\special{{ps: mark /_objdef {{cfg}} /type /dict /OBJ pdfmark}}%
\special{{ps: mark {{cfg}} << /Name (Named Config) /BaseState /ON >> /PUT pdfmark}}%
\special{{ps: mark {{Catalog}} << /OCProperties << /OCGs {{layers}} /D {{cfg}} >> >> /PUT pdfmark}}%
}}
\end
"#
        )
    };
    let error = render(&source(4)).expect_err("PDF 1.4 must reject named OC configurations");
    assert!(
        error.contains("pdfmark /OCProperties requires PDF 1.5"),
        "{error}"
    );
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.4"),
        "{error}"
    );
    let pdf = render(&source(5)).expect("PDF 1.5 accepts named OC configurations");
    assert!(pdf.starts_with(b"%PDF-1.5"));
}

#[test]
fn postscript_direct_inline_oc_property_dictionaries_emit_direct_resources() {
    let source = r#"\catcode123=1 \catcode125=2 \pdfoutput=0
\shipout\hbox{\special{papersize=200bp,100bp}%
\special{ps: mark /_objdef {layerA} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerA} << /Type /OCG /Name (Layer A) >> /PUT pdfmark}%
\special{ps: mark /_objdef {layerB} /type /dict /OBJ pdfmark}%
\special{ps: mark {layerB} << /Type /OCG /Name (Layer B) >> /PUT pdfmark}%
\special{ps: mark /OC << /Type /OCG /Name (Inline Layer) /Usage << /View << /ViewState /OFF >> /Print << /PrintState /ON /Subtype /Watermark >> >> >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /OC << /Type /OCMD /OCGs [{layerA} {layerB}] /P /AllOff /VE [/And {layerA} [/Not {layerB}]] >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /OC << /Type /OCMD /P /AnyOff /OCGs [<< /Type /OCG /Name (Nested A) >> << /Type /OCG /Name (Nested B) >>] /VE [/Or << /Type /OCG /Name (Vis A) >> {layerA}] >> /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
\special{ps: mark /_objdef {namedNested} /type /dict /OBJ pdfmark}%
\special{ps: mark {namedNested} << /Type /OCMD /OCGs [<< /Type /OCG /Name (Named Inline) >>] /P /AllOn /VE [/And << /Type /OCG /Name (Named Vis) >>] >> /PUT pdfmark}%
\special{ps: mark /OC {namedNested} /BDC pdfmark}%
\special{ps: mark /EMC pdfmark}%
}
\end
"#;
    let pdf = render(source).expect("direct inline OC property dictionaries render");
    assert!(pdf.starts_with(b"%PDF-1.7"));
    let objects = parse_pdf_objects(&pdf);
    let layer_a = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer A")),
    );
    let layer_b = find_object(
        &objects,
        &format!("<< /Type /OCG /Name {} >>", pdf_hex(b"Layer B")),
    );
    assert_eq!(
        objects
            .values()
            .filter(|body| compact(body).starts_with("<< /Type /OCG /Name "))
            .count(),
        2,
        "direct inline OCG dictionaries must not become indirect OCG objects"
    );
    let named_nested = objects
        .iter()
        .find_map(|(&id, body)| body.contains(&pdf_hex(b"Named Inline")).then_some(id))
        .expect("named OCMD object with direct OCG dictionary");
    assert_eq!(
        compact(&objects[&named_nested]),
        compact(&format!(
            "<< /Type /OCMD /OCGs [ << /Type /OCG /Name {} >> ] /P /AllOn /VE [/And << /Type /OCG /Name {} >>] >>",
            pdf_hex(b"Named Inline"),
            pdf_hex(b"Named Vis"),
        ))
    );
    let page_id = page_ids(&objects)[0];
    let props_id = parse_reference_after(&compact(&objects[&page_id]), "/Properties ");
    let expected_props = format!(
        "<< /oc1 << /Type /OCG /Name {} /Usage << /View << /ViewState /OFF >> /Print << /PrintState /ON /Subtype /Watermark >> >> >> /oc2 << /Type /OCMD /OCGs [ {} 0 R {} 0 R ] /P /AllOff /VE [/And {} 0 R [/Not {} 0 R]] >> /oc3 << /Type /OCMD /OCGs [ << /Type /OCG /Name {} >> << /Type /OCG /Name {} >> ] /P /AnyOff /VE [/Or << /Type /OCG /Name {} >> {} 0 R] >> /oc4 {} 0 R >>",
        pdf_hex(b"Inline Layer"),
        layer_a,
        layer_b,
        layer_a,
        layer_b,
        pdf_hex(b"Nested A"),
        pdf_hex(b"Nested B"),
        pdf_hex(b"Vis A"),
        layer_a,
        named_nested,
    );
    assert_eq!(
        compact(&objects[&props_id]),
        compact(&expected_props),
        "{}",
        objects[&props_id]
    );
    let content = parse_reference_after(&compact(&objects[&page_id]), "/Contents ");
    assert!(
        objects[&content].contains(
            "/OC /oc1 BDC\nEMC\n/OC /oc2 BDC\nEMC\n/OC /oc3 BDC\nEMC\n/OC /oc4 BDC\nEMC\n"
        ),
        "{}",
        objects[&content]
    );
}

#[test]
fn postscript_direct_inline_oc_property_dictionaries_reject_malformed_inputs() {
    let with_ocgs = format!("{OCG_DEFS}\n");
    let reject_inline = |dict: &str, expected: &str| {
        let body = format!(
            "{with_ocgs}\\special{{ps: mark /OC << {dict} >> /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        );
        reject(&body, expected);
    };
    reject_inline(
        "/Name (No Type)",
        "pdfmark /BDC /OC dictionary requires /Type /OCG or /Type /OCMD",
    );
    reject_inline(
        "/Type /Bogus",
        "pdfmark /BDC /OC dictionary requires /Type /OCG or /Type /OCMD",
    );
    reject_inline("/Type /OCG", "pdfmark /BDC /OC OCG requires /Name");
    reject_inline(
        "/Type /OCG /Name ()",
        "pdfmark /BDC /OC OCG /Name requires a non-empty string",
    );
    reject_inline(
        "/Type /OCG /Name 5",
        "pdfmark /BDC /OC OCG /Name requires a byte string",
    );
    reject_inline(
        "/Type /OCG /Name (A) /Usage << /View << /ViewState /Maybe >> >>",
        "pdfmark /BDC /OC OCG /Usage /View /ViewState requires /ON or /OFF",
    );
    reject_inline(
        "/Type /OCG /Name (A) /Usage {other}",
        "pdfmark /BDC /OC OCG /Usage requires a dictionary",
    );
    reject_inline(
        "/Type /OCG /Name (A) /Extra 1",
        "unsupported pdfmark /BDC /OC OCG entry /Extra",
    );
    reject_inline(
        "/Type /OCMD /P /Bogus",
        "pdfmark /BDC /OC OCMD /P requires /AllOn, /AnyOn, /AnyOff or /AllOff",
    );
    reject_inline(
        "/Type /OCMD /OCGs 1",
        "pdfmark /BDC /OC OCMD /OCGs requires a {name} reference or array of {name} OCG references or direct /Type /OCG dictionaries",
    );
    reject_inline(
        "/Type /OCMD /OCGs [1]",
        "pdfmark /BDC /OC OCMD /OCGs entries require {name} OCG references or direct /Type /OCG dictionaries",
    );
    reject_inline(
        "/Type /OCMD /OCGs [<< /Type /OCMD /P /AllOn >>]",
        "pdfmark /BDC /OC OCMD /OCGs requires /Type /OCG",
    );
    reject_inline(
        "/Type /OCMD /OCGs [<< /Type /OCG /Name (Nested) /Bogus 1 >>]",
        "unsupported pdfmark /BDC /OC OCMD /OCGs entry /Bogus",
    );
    reject_inline(
        "/Type /OCMD /VE []",
        "pdfmark /BDC /OC OCMD /VE requires an operator and operands",
    );
    reject_inline(
        "/Type /OCMD /VE [/Not]",
        "pdfmark /BDC /OC OCMD /VE /Not requires exactly one operand",
    );
    reject_inline(
        "/Type /OCMD /VE [/And (layerA)]",
        "pdfmark /BDC /OC OCMD /VE operands require {name} OCG references or nested expressions or direct /Type /OCG dictionaries",
    );
    reject_inline(
        "/Type /OCMD /VE [/And << /Type /OCMD /P /AllOn >>]",
        "pdfmark /BDC /OC OCMD /VE OCG requires /Type /OCG",
    );
    reject_inline(
        "/Type /OCMD /OCGs [{missing}]",
        "pdfmark /BDC /OC OCMD /OCGs OCG reference missing: undefined pdfmark structure object missing",
    );
    reject_inline(
        "/Type /OCMD /VE [/And {missing}]",
        "pdfmark /BDC /OC OCMD /VE OCG reference missing: undefined pdfmark structure object missing",
    );
    reject(
        &format!(
            "{with_ocgs}\\special{{ps: mark /_objdef {{other}} /type /dict /OBJ pdfmark}}%\n\\special{{ps: mark {{other}} << /FS /URL /F (https://example.test/x) >> /PUT pdfmark}}%\n\\special{{ps: mark /OC << /Type /OCMD /OCGs [{{other}}] >> /BDC pdfmark}}%\n\\special{{ps: mark /EMC pdfmark}}%"
        ),
        "pdfmark /BDC /OC OCMD /OCGs OCG reference other must be a /Type /OCG dictionary",
    );
}

#[test]
fn postscript_direct_inline_oc_property_dictionaries_enforce_pdf_versions() {
    let source = |minor: u32, body: &str| {
        format!(
            r#"\catcode123=1 \catcode125=2 \pdfminorversion={minor}
\shipout\hbox{{\special{{papersize=200bp,100bp}}%
{body}
}}
\end
"#
        )
    };
    let ocg = "\\special{ps: mark /OC << /Type /OCG /Name (Inline) >> /BDC pdfmark}%\n\\special{ps: mark /EMC pdfmark}%";
    let error = render(&source(4, ocg)).expect_err("PDF 1.4 must reject inline OC properties");
    assert!(
        error.contains("pdfmark /OC marked content requires PDF 1.5"),
        "{error}"
    );
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.4"),
        "{error}"
    );
    let pdf = render(&source(5, ocg)).expect("PDF 1.5 accepts inline OCG properties");
    assert!(pdf.starts_with(b"%PDF-1.5"));

    let ocmd = "\\special{ps: mark /OC << /Type /OCMD /OCGs [<< /Type /OCG /Name (Nested) >>] /P /AnyOn >> /BDC pdfmark}%\n\\special{ps: mark /EMC pdfmark}%";
    let pdf = render(&source(5, ocmd)).expect("PDF 1.5 accepts inline OCMD without /VE");
    assert!(pdf.starts_with(b"%PDF-1.5"));

    let ocmd_ve = "\\special{ps: mark /OC << /Type /OCMD /VE [/And << /Type /OCG /Name (A) >>] >> /BDC pdfmark}%\n\\special{ps: mark /EMC pdfmark}%";
    let error = render(&source(5, ocmd_ve)).expect_err("PDF 1.5 must reject inline OCMD /VE");
    assert!(
        error.contains("pdfmark /OCMD /VE requires PDF 1.6"),
        "{error}"
    );
    assert!(
        error.contains("\\pdfminorversion selected PDF 1.5"),
        "{error}"
    );
    let pdf = render(&source(6, ocmd_ve)).expect("PDF 1.6 accepts inline OCMD /VE");
    assert!(pdf.starts_with(b"%PDF-1.6"));
}
