use latech_core::{MemoryFiles, TexEngine, TexFormat, TexInputMode, TexInteractionMode};

fn initialization(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn fonts() -> MemoryFiles {
    let mut tfm: Vec<_> = [36_u16, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 22]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    tfm.extend(
        [0_u32, 10 << 20, 1 << 24, 0, 1 << 19]
            .into_iter()
            .flat_map(u32::to_be_bytes),
    );
    tfm.resize(36 * 4, 0);
    let mut files = MemoryFiles::new();
    files.insert_binary("single.tfm", tfm).unwrap();
    files
}

const MATH_SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode36=3
\font\face=single \mathcode65=65
\textfont0=\face \scriptfont0=\face \scriptscriptfont0=\face
\textfont1=\face \scriptfont1=\face \scriptscriptfont1=\face
\textfont2=\face \scriptfont2=\face \scriptscriptfont2=\face
\textfont3=\face \scriptfont3=\face \scriptscriptfont3=\face \face";

fn math_initialization<'a>(source: &'a str, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = TexEngine::initialization_with_provider(source, "job.tex", files);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn drain(engine: &mut TexEngine<'_>) {
    while engine.next().unwrap().is_some() {}
}

fn messages(engine: &mut TexEngine<'_>) -> Vec<String> {
    engine
        .take_source_map()
        .warnings
        .into_iter()
        .map(|warning| warning.message)
        .collect()
}

fn run_messages(source: &str) -> Vec<String> {
    let mut engine = initialization(source);
    drain(&mut engine);
    messages(&mut engine)
}

#[test]
fn savepos_tracks_page_vbox_form_and_immediate_coordinates() {
    let messages = run_messages(
        r"\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\message{INIT=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\hbox{\kern11bp \pdfsavepos\kern13bp}
\shipout\box0
\message{PAGE=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\vbox{\kern4bp\hbox{\kern5bp\pdfsavepos}\kern6bp}
\shipout\box0
\message{VBOX=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\hbox{\kern7bp\pdfsavepos\kern5bp}
\pdfxform0
\message{FORMREG=\the\pdflastxpos,\the\pdflastypos}
\shipout\hbox{\kern4bp \pdfrefxform\pdflastxform}
\message{FORMSHIP=\the\pdflastxpos,\the\pdflastypos}
\setbox1=\vbox{\kern9bp\hbox{\kern5bp\pdfsavepos}}
\immediate\pdfxform1
\message{IMM=\the\pdflastxpos,\the\pdflastypos}
\end",
    );
    assert_eq!(
        messages,
        [
            "TeX message: INIT=0,0",
            "TeX message: PAGE=2039234,11182900",
            "TeX message: VBOX=1644543,10919773",
            "TeX message: FORMREG=1644543,10919773",
            "TeX message: FORMSHIP=460472,0",
            "TeX message: IMM=328908,0",
        ]
    );
}

#[test]
fn savepos_deferred_write_observes_shipout_order() {
    let source = r"\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\immediate\openout0=savepos.aux
\setbox0=\hbox{\kern11bp \pdfsavepos\write0{W=\the\pdflastxpos,\the\pdflastypos}}
\shipout\box0
\immediate\closeout0
\message{AFTER=\the\pdflastxpos,\the\pdflastypos}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    let map = engine.take_source_map();
    assert_eq!(map.generated_files.len(), 1);
    assert_eq!(map.generated_files[0].path, "savepos.aux");
    assert_eq!(map.generated_files[0].text, "W=2039234,11182900\n");
    assert!(
        map.warnings
            .iter()
            .any(|warning| warning.message == "TeX message: AFTER=2039234,11182900")
    );
}

#[test]
fn savepos_dvi_mode_uses_tex_inch_origin_and_hoffset() {
    let messages = run_messages(
        r"\catcode123=1 \catcode125=2
\pdfoutput=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\hoffset=5bp \voffset=7bp
\setbox0=\hbox{\kern11bp \pdfsavepos\kern13bp}
\shipout\box0
\message{DVIH=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\vbox{\kern9bp\hbox{\kern5bp\pdfsavepos}}
\shipout\box0
\message{DVIV=\the\pdflastxpos,\the\pdflastypos}
\end",
    );
    assert_eq!(
        messages,
        [
            "TeX message: DVIH=5788793,7959594",
            "TeX message: DVIV=5394102,7367559",
        ]
    );
}

#[test]
fn savepos_legacy_geometry_matches_a4_fallback() {
    let actual = run_messages(
        r"\catcode123=1 \catcode125=2
\setbox0=\hbox{\kern11bp \pdfsavepos}
\shipout\box0
\message{LEGACY=\the\pdflastxpos,\the\pdflastypos}
\end",
    );
    assert_eq!(actual, ["TeX message: LEGACY=5459886,50644703"]);
}

#[test]
fn savepos_explicit_pdf_auto_page_uses_extent_and_origin() {
    let actual = run_messages(
        r"\catcode123=1 \catcode125=2
\pdfoutput=1
\setbox0=\hbox{\kern11bp \pdfsavepos}
\shipout\box0
\message{AUTO=\the\pdflastxpos,\the\pdflastypos}
\end",
    );
    assert_eq!(actual, ["TeX message: AUTO=5459886,4736287"]);
}

#[test]
fn last_position_queries_are_read_only_integers() {
    let actual = run_messages(
        r"\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\message{INIT=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\hbox{\pdfsavepos}
\shipout\box0
\message{THE=\the\pdflastxpos,\the\pdflastypos}
\message{NUM=\number\pdflastxpos,\number\pdflastypos}
\edef\saved{\the\pdflastxpos,\the\pdflastypos}
\message{EDEF=\saved}
\end",
    );
    assert_eq!(
        actual,
        [
            "TeX message: INIT=0,0",
            "TeX message: THE=1315635,11182900",
            "TeX message: NUM=1315635,11182900",
            "TeX message: EDEF=1315635,11182900",
        ]
    );

    let strict = r"\catcode123=1 \catcode125=2 \setbox0=\hbox{\pdflastxpos}\end";
    let mut engine = initialization(strict);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("strict standalone query unexpectedly succeeded"),
            Err(error) => break error,
        }
    };
    assert_eq!(
        error.message,
        "You can't use `\\pdflastxpos' in restricted horizontal mode"
    );

    let math = format!("{MATH_SETUP}\\setbox0=\\hbox{{$\\pdflastypos$}}\\end");
    let mut files = fonts();
    let mut engine = math_initialization(&math, &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("strict math query unexpectedly succeeded"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "You can't use `\\pdflastypos' in math mode");

    let recovered_source = format!(
        "{MATH_SETUP}\\setbox0=\\hbox{{\\pdflastxpos A}}\\message{{W=\\the\\wd0}}
\\setbox1=\\hbox{{$\\pdflastypos A$}}\\message{{V=\\the\\wd1}}
\\end"
    );
    let mut files = fonts();
    let mut recovered = math_initialization(&recovered_source, &mut files);
    recovered
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    drain(&mut recovered);
    assert_eq!(recovered.diagnostic_count(), 2);
    let recovered_messages = messages(&mut recovered);
    assert!(
        recovered_messages
            .iter()
            .any(|message| message == "TeX message: W=5.0pt")
    );
    assert!(
        recovered_messages
            .iter()
            .any(|message| message == "TeX message: V=5.0pt")
    );
}

#[test]
fn savepos_in_math_passthrough_records_when_shipped() {
    let source = format!(
        "{MATH_SETUP}\\pdfoutput=1
\\pdfpagewidth=300bp \\pdfpageheight=200bp
\\pdfhorigin=20bp \\pdfvorigin=30bp
\\setbox0=\\hbox{{$\\pdfsavepos$}}
\\shipout\\box0
\\message{{MATH=\\the\\pdflastxpos,\\the\\pdflastypos}}
\\end"
    );
    let mut files = fonts();
    let mut engine = math_initialization(&source, &mut files);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        ["TeX message: MATH=1315635,11182900"]
    );
}

#[test]
fn savepos_primitives_survive_native_format_round_trip() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\pdfoutput=1 \pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\message{INIT=\the\pdflastxpos,\the\pdflastypos}
\setbox0=\hbox{\kern11bp \pdfsavepos}
\shipout\box0
\message{AFTER=\the\pdflastxpos,\the\pdflastypos}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: INIT=0,0",
            "TeX message: AFTER=2039234,11182900",
        ]
    );
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(messages(&mut second)[0], "TeX message: INIT=0,0");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn savepos_whatsit_survives_saved_box_format() {
    let mut init = initialization(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp \pdfhorigin=20bp \pdfvorigin=30bp
\setbox0=\hbox{\kern11bp\pdfsavepos}
\dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\shipout\box0\message{AFTER=\the\pdflastxpos,\the\pdflastypos}\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        ["TeX message: AFTER=2039234,11182900"]
    );
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}
