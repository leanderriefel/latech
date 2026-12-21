use latech_core::{MemoryFiles, TexEngine, TexInputMode};
use latech_pdf::{SourceExecution, SourceGlyphMapping, SourceType1Font, execute_source};
use std::collections::BTreeMap;

const CMR10_PFB: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");
const MAIN_JOB: &str = include_str!("fixtures/font_controls.tex");
const UNREFERENCED_JOB: &str = include_str!("fixtures/font_include_unreferenced.tex");
const DVI_JOB: &str = include_str!("fixtures/font_controls_dvi.tex");
const DVI_FAIL_JOB: &str = include_str!("fixtures/font_include_dvi_fail.tex");

const MAIN_AUX: &str = "INIT=0,10.0pt,7.0pt,12.345pt\nAFTERF=0\nGROUP=2\nAFTERG=3\n";
const UNREFERENCED_AUX: &str = "AFTER=0,10.0pt\n";
const DVI_AUX: &str = "INIT=0,10.0pt,7.0pt\nAFTER=5,10.0pt\nIN=2\nOUT=5\n";
const WARNING: &str = r"Primitive \pdfmovechars is obsolete.";

fn font_metrics(first: u8, last: u8) -> Vec<u8> {
    let count = usize::from(last - first + 1);
    let widths = count + 1;
    let params = 22;
    let header = 2usize;
    let words = 6 + header + count + widths + 3 + params;
    let mut bytes = Vec::with_capacity(words * 4);
    for value in [
        words,
        header,
        usize::from(first),
        usize::from(last),
        widths,
        1,
        1,
        1,
        0,
        0,
        0,
        params,
    ] {
        bytes.extend_from_slice(&(u16::try_from(value).unwrap()).to_be_bytes());
    }
    let mut table = vec![0_u32, 10 << 20];
    for index in 0..count {
        table.push(u32::try_from(index + 1).unwrap() << 24);
    }
    table.push(0);
    table.extend(std::iter::repeat_n(1 << 19, count));
    table.extend([0, 0, 0]);
    table.resize(words - 6, 0);
    for word in table {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

fn files(metrics: &[(&str, u8, u8)]) -> MemoryFiles {
    let mut files = MemoryFiles::new();
    for &(name, first, last) in metrics {
        files
            .insert_binary(name, font_metrics(first, last))
            .unwrap();
    }
    files
}

fn engine<'a>(source: &'a str, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = TexEngine::initialization_with_provider(source, "job.tex", files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn execute<'a>(source: &'a str, files: &'a mut MemoryFiles) -> SourceExecution {
    let mut engine = engine(source, files);
    execute_source(&mut engine)
        .unwrap_or_else(|error| panic!("source execution failed: {}", error.error.message))
}

fn glyphs(characters: &str) -> BTreeMap<char, SourceGlyphMapping> {
    characters
        .chars()
        .map(|character| {
            let name = character.to_string();
            (
                character,
                SourceGlyphMapping {
                    glyph_name: name.clone(),
                    unicode: name,
                },
            )
        })
        .collect()
}

fn warnings(job: &SourceExecution) -> Vec<&str> {
    job.map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .collect()
}

#[test]
fn font_controls_fixture_includes_glyphs_and_queries_sizes() {
    let mut files = files(&[("cmr10.tfm", 65, 67), ("cmr7.tfm", 88, 90)]);
    let mut job = execute(MAIN_JOB, &mut files);
    assert_eq!(job.map.generated_files[0].path, "font_controls.aux");
    assert_eq!(job.map.generated_files[0].text, MAIN_AUX);
    assert_eq!(warnings(&job), [WARNING, WARNING]);

    let font = latech_core::Type1Font::parse_pfb(CMR10_PFB).unwrap();
    let first_glyphs = glyphs("ABC");
    let second_glyphs = glyphs("XYZ");
    let bindings = [
        SourceType1Font {
            id: 1,
            font: &font,
            glyphs: &first_glyphs,
        },
        SourceType1Font {
            id: 2,
            font: &font,
            glyphs: &second_glyphs,
        },
    ];
    let pdf = job
        .pages
        .render(&bindings, Default::default())
        .expect("source PDF rendering");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.7\n"), "{text}");
    assert_eq!(text.matches("/Type /Page /").count(), 3);
    assert!(
        text.contains("/Encoding << /Type /Encoding /Differences [0 /A /B /C ] >>"),
        "{text}"
    );
    assert!(
        text.contains("/Encoding << /Type /Encoding /Differences [0 /X /Y /Z ] >>"),
        "{text}"
    );
    assert_eq!(text.matches("/Type /FontDescriptor ").count(), 1);
    assert_eq!(text.matches("/Type /Font /").count(), 2);
}

#[test]
fn includechars_emits_an_unreferenced_font_without_painting() {
    let mut files = files(&[("cmr10.tfm", 65, 66)]);
    let mut job = execute(UNREFERENCED_JOB, &mut files);
    assert_eq!(job.map.generated_files[0].text, UNREFERENCED_AUX);
    assert_eq!(warnings(&job), [WARNING]);

    let font = latech_core::Type1Font::parse_pfb(CMR10_PFB).unwrap();
    let glyphs = glyphs("AB");
    let bindings = [SourceType1Font {
        id: 1,
        font: &font,
        glyphs: &glyphs,
    }];
    let pdf = job
        .pages
        .render(&bindings, Default::default())
        .expect("source PDF rendering");
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("/Encoding << /Type /Encoding /Differences [0 /A /B ] >>"),
        "{text}"
    );
    assert_eq!(text.matches("/Type /Font /").count(), 1);
    assert!(text.contains("/Resources << >>"), "{text}");
    assert!(!text.contains("/Font <<"), "{text}");
}

#[test]
fn dvi_font_controls_keep_movechars_without_warning() {
    let mut files = files(&[("cmr10.tfm", 65, 65), ("cmr7.tfm", 88, 90)]);
    let mut engine = engine(DVI_JOB, &mut files);
    let job = execute_source(&mut engine).expect("DVI source execution");
    assert_eq!(job.map.generated_files[0].text, DVI_AUX);
    assert!(job.map.warnings.is_empty(), "{:?}", job.map.warnings);
    let dvi = job.render_dvi(&engine).expect("classic DVI output");
    assert!(dvi.starts_with(&[0xf7, 0x02]));
    assert!(dvi.len() > 20);
}

#[test]
fn dvi_includechars_is_an_explicit_error() {
    let mut files = files(&[("cmr10.tfm", 65, 65)]);
    let mut engine = engine(DVI_FAIL_JOB, &mut files);
    let error = match execute_source(&mut engine) {
        Ok(_) => panic!("DVI \\pdfincludechars must fail"),
        Err(error) => error.error.message,
    };
    assert!(
        error.contains(r"\pdfincludechars is unavailable in DVI mode"),
        "{error}"
    );
}
