use latech_core::{TexEngine, TexInputMode};
use latech_pdf::execute_source;
use std::collections::BTreeMap;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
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

#[test]
fn savepos_fixture_matches_reference_values_and_painted_content() {
    let source = include_str!("fixtures/savepos.tex");
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).expect("savepos fixture execution");
    assert_eq!(job.map.generated_files.len(), 1);
    let aux = &job.map.generated_files[0];
    assert_eq!(aux.path, "savepos.aux");
    assert_eq!(
        aux.text,
        concat!(
            "P1=2039234,10919773\n",
            "A1=2039234,10919773\n",
            "A2=1644543,10722428\n",
            "P3=1512980,11051337\n",
            "F=460472,0\n",
            "A3=460472,0\n",
            "I=328908,0\n",
            "A4=328908,0\n",
        )
    );
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Count 4"));
    assert_eq!(text.matches("/Type /Page /").count(), 4);
    assert_eq!(text.matches("/MediaBox [0 0 300 200]").count(), 4);
    assert!(!text.contains("/Annots"));
    for snippet in [
        "44 166 8 4 re f",
        "25 163 6 3 re f",
        "25 168 cm",
        "12 0 4 2 re f",
        "6 0 2 2 re f",
        "22 159 cm",
        "33 159 5 5 re f",
        "/BBox [0 0 16 2]",
        "/BBox [0 0 8 11]",
    ] {
        assert!(
            text.contains(snippet),
            "missing painted content {snippet:?}"
        );
    }
    let objects = parse_pdf_objects(&pdf);
    let form_objects = objects
        .values()
        .filter(|body| body.contains("/Subtype /Form"))
        .count();
    assert_eq!(form_objects, 2);
}

#[test]
fn savepos_does_not_change_painted_pdf_bytes() {
    let plain = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp \pdfhorigin=20bp \pdfvorigin=30bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{\kern11bp\vrule width 8bp height 4bp depth 0pt}
\end";
    let saved = r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp \pdfhorigin=20bp \pdfvorigin=30bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0
\shipout\hbox{\kern11bp\pdfsavepos\vrule width 8bp height 4bp depth 0pt}
\end";
    let render = |source: &str| {
        let mut engine = engine(source);
        let mut job = execute_source(&mut engine).expect("source execution");
        job.pages
            .render(&[], Default::default())
            .expect("source PDF rendering")
    };
    assert_eq!(render(saved), render(plain));
}

#[test]
fn savepos_dvi_fixture_records_values_and_renders_dvi() {
    let source = include_str!("fixtures/savepos_dvi.tex");
    let mut engine = engine(source);
    let job = execute_source(&mut engine).expect("DVI savepos fixture execution");
    assert_eq!(job.map.generated_files.len(), 1);
    let aux = &job.map.generated_files[0];
    assert_eq!(aux.path, "savepos_dvi.aux");
    assert_eq!(
        aux.text,
        concat!(
            "D1=5788793,7696467\n",
            "A1=5788793,7696467\n",
            "D2=5394102,7499122\n",
            "A2=5394102,7499122\n",
        )
    );
    let dvi = job.render_dvi(&engine).expect("classic DVI output");
    assert!(dvi.starts_with(&[0xf7, 0x02]));
    assert_eq!(dvi.iter().filter(|byte| **byte == 139).count(), 2);
    assert_eq!(dvi.iter().filter(|byte| **byte == 140).count(), 2);
    assert!(dvi.ends_with(&[0xdf, 0xdf, 0xdf, 0xdf]));
}
