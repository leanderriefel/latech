use latech_core::{
    InputSnapshot, JobClock, MemoryFiles, PdfTrailerId, TexEngine, TexFormat, TexInputMode,
    TexPreamble,
};

fn initialization(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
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

fn seeded() -> PdfTrailerId {
    // MD5("2350CAD05F8A7AF0AA4058486855344F"), matching pdfTeX's trailer ID.
    PdfTrailerId::Seeded([
        0x9b, 0xd1, 0x8d, 0xf3, 0x35, 0x9c, 0x12, 0x16, 0xb8, 0x3a, 0xdb, 0x4a, 0xa4, 0x01, 0xcc,
        0x9a,
    ])
}

#[test]
fn suppress_ptex_info_is_a_scoped_integer_parameter() {
    let source = r"\catcode123=1 \catcode125=2
\message{A=\the\pdfsuppressptexinfo}
\pdfsuppressptexinfo=3
\message{B=\the\pdfsuppressptexinfo}
{\pdfsuppressptexinfo=0
 \message{C=\the\pdfsuppressptexinfo}}
\message{D=\the\pdfsuppressptexinfo}
\advance\pdfsuppressptexinfo by 2
\message{E=\the\pdfsuppressptexinfo}
\multiply\pdfsuppressptexinfo by 2
\message{F=\the\pdfsuppressptexinfo}
{\global\pdfsuppressptexinfo=7}
\message{G=\the\pdfsuppressptexinfo}
\end";
    let mut engine = initialization(source);
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=0",
            "TeX message: B=3",
            "TeX message: C=0",
            "TeX message: D=3",
            "TeX message: E=5",
            "TeX message: F=10",
            "TeX message: G=7",
        ]
    );
}

#[test]
fn pdf_output_primitives_survive_native_format_round_trip() {
    let mut init = initialization(r"\catcode123=1 \catcode125=2 \pdfsuppressptexinfo=3 \dump");
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let format = init.capture_format().unwrap();
    let bytes = format.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let job = r"\pdfoutput=1
\message{A=\the\pdfsuppressptexinfo}
{\pdfsuppressptexinfo=0 \message{B=\the\pdfsuppressptexinfo}}
\message{C=\the\pdfsuppressptexinfo}
\pdfmapfile{pdftex.map}
\pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}
\message{D=done}
\end";
    let mut engine = restored.start_job(job, "job.tex").unwrap();
    drain(&mut engine);
    assert_eq!(
        messages(&mut engine),
        [
            "TeX message: A=3",
            "TeX message: B=0",
            "TeX message: C=3",
            "TeX message: D=done",
        ]
    );
    assert_eq!(engine.pdf_trailer_id(), seeded());
    let mut second = restored.start_job(job, "job.tex").unwrap();
    drain(&mut second);
    assert_eq!(second.pdf_trailer_id(), seeded());
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn pdf_mapfile_accepts_the_default_map_and_rejects_other_maps() {
    let mut engine = initialization(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfmapfile{pdftex.map}\message{mapped}\end",
    );
    drain(&mut engine);
    assert_eq!(messages(&mut engine), ["TeX message: mapped"]);

    let mut engine =
        initialization(r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfmapfile{other.map}\end");
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("unsupported map file must fail"),
            Err(error) => break error,
        }
    };
    assert!(
        error
            .message
            .contains(r"\pdfmapfile{other.map} is unsupported"),
        "{}",
        error.message
    );

    let mut dvi =
        initialization(r"\catcode123=1 \catcode125=2 \pdfoutput=0 \pdfmapfile{pdftex.map}\end");
    let error = loop {
        match dvi.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("DVI mapfile must fail"),
            Err(error) => break error,
        }
    };
    assert!(
        error
            .message
            .contains(r"\pdfmapfile is unavailable in DVI mode"),
        "{}",
        error.message
    );
}

#[test]
fn pdf_trailer_id_empty_suppresses_and_nonempty_seeds_md5() {
    let mut empty = initialization(r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdftrailerid{}\end");
    drain(&mut empty);
    assert_eq!(empty.pdf_trailer_id(), PdfTrailerId::Suppressed);

    let mut seeded_engine = initialization(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}\end",
    );
    drain(&mut seeded_engine);
    assert_eq!(seeded_engine.pdf_trailer_id(), seeded());

    let mut appended = initialization(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdftrailerid{2350}\pdftrailerid{CAD05F8A7AF0AA4058486855344F}\end",
    );
    drain(&mut appended);
    assert_eq!(appended.pdf_trailer_id(), seeded());

    let mut dvi = initialization(
        r"\catcode123=1 \catcode125=2 \pdfoutput=0 \pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}\end",
    );
    drain(&mut dvi);
    assert_eq!(dvi.pdf_trailer_id(), PdfTrailerId::Default);
    assert_eq!(
        messages(&mut dvi),
        [r"\pdftrailerid not allowed in DVI mode (\pdfoutput <= 0), ignoring it"]
    );
}

const CHECKPOINT_LIMIT: usize = 4096;

fn checkpoint_format() -> TexFormat {
    let mut files = MemoryFiles::new();
    let mut init = TexEngine::initialization_with_provider(
        r"\catcode123=1 \catcode125=2 \catcode35=6
        \def\begin#1{}\dump",
        "init.tex",
        &mut files,
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    TexFormat::from_bytes(&init.capture_format().unwrap().to_bytes().unwrap()).unwrap()
}

fn checkpoint_input(prefix: &str) -> InputSnapshot {
    InputSnapshot {
        path: "main.tex".into(),
        text: latech_core::SourceText::utf8(format!(
            "\\input input.tex\n{prefix}\n\\begin{{document}}% tail\r\n\\end"
        )),
    }
}

fn checkpoint_files() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    files.insert("input.tex", r"\relax").unwrap();
    files
}

fn checkpoint_run(mut job: TexEngine<'_>) -> PdfTrailerId {
    while job.next().unwrap().is_some() {}
    job.pdf_trailer_id()
}

#[test]
fn checkpoint_retains_pdf_trailer_id_state() {
    let format = checkpoint_format();
    let clock = JobClock::new(2026, 1, 1, 15).unwrap();
    let input = checkpoint_input(r"\pdfoutput=1 \pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}");
    let mut provider = checkpoint_files();
    let mut saved = None;
    let mut job = format
        .start_job_with_source(input.clone(), &mut provider)
        .unwrap();
    job.set_job_clock(clock);
    job.set_execution_token_budget(CHECKPOINT_LIMIT).unwrap();
    job.enable_source_typesetting().unwrap();
    let offset = input
        .text
        .as_bytes()
        .windows(6)
        .position(|window| window == br"\begin")
        .unwrap();
    job.watch_startup_date();
    job.capture_preamble_at(offset, |point| saved = point.capture());
    checkpoint_run(job);
    let bytes = saved.unwrap().checkpoint_bytes(&format).unwrap();
    let restored =
        TexPreamble::restore_checkpoint(&bytes, &format, &input, clock, CHECKPOINT_LIMIT, |_| None)
            .unwrap();
    assert_eq!(
        checkpoint_run(restored.resume(&mut checkpoint_files())),
        seeded()
    );
}
