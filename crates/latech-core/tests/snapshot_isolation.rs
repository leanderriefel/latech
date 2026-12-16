use latech_core::{MemoryFiles, ShippedItem, TexEngine, TexFormat, TexInteractionMode};

fn format() -> TexFormat {
    // One 5pt-wide A at 10pt, with enough font dimensions for all math families.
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
    let mut init = TexEngine::initialization_with_provider(
        r"\catcode123=1 \catcode125=2 \catcode36=3 \mathcode65=65
          \font\face=single \face \textfont0=\face
          \textfont2=\face \scriptfont2=\face \scriptscriptfont2=\face
          \textfont3=\face \scriptfont3=\face \scriptscriptfont3=\face
          \count0=1 \toks0={old}\toks1=\toks0 \def\word{initial}\let\alias=\word
          \setbox0=\hbox{\kern1pt}\fontdimen6\face=10pt \dump",
        "init.tex",
        &mut files,
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    init.capture_format().unwrap()
}

const JOB: &str = r"\def\prefix{preamble}\count0=2 \relax\relax
    \input branch
    \message{\prefix/\word/\alias/\the\toks0/\the\toks1/\the\catcode64/\the\wd0/\the\fontdimen6\face}
    \shipout\vbox{\hsize=50pt \noindent A\box0$A$\par}\end";

fn branch(changed: bool) -> MemoryFiles {
    let source = if changed {
        r"\begingroup\count0=9 \global\count0=3 \global\def\word{new}
          \global\toks0={changed}\global\catcode64=11 \global\setbox0=\hbox{\kern4pt}
          \fontdimen6\face=7pt \fontdimen64\face=3pt \fontdimen0\face=1pt
          \endgroup\def\onlyHere{local}"
    } else {
        r"\begingroup\def\word{temporary}\count0=4 \catcode64=11
          \setbox0=\hbox{\kern8pt}\endgroup\def\other{local}\fontdimen48\face=9pt"
    };
    let mut files = MemoryFiles::new();
    files.insert("branch.tex", source).unwrap();
    files
}

fn start<'a>(format: &TexFormat, files: &'a mut MemoryFiles) -> TexEngine<'a> {
    let mut engine = format
        .start_job_with_provider(JOB, "main.tex", files)
        .unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    engine
}

#[derive(Debug, PartialEq)]
struct Output {
    count: i64,
    glyph_positions: Vec<i64>,
    messages: Vec<String>,
    errors: usize,
    names: Vec<String>,
    tokens: usize,
}

fn finish(mut engine: TexEngine<'_>) -> Output {
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
    assert_eq!(engine.group_depth(), 0);
    assert_eq!(engine.shipped_pages().len(), 1);
    let page = &engine.shipped_pages()[0];
    let count = page.counts[0];
    let glyph_positions = page
        .display_list()
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            ShippedItem::Glyph {
                x_sp,
                character: 'A',
                ..
            } => Some(x_sp),
            _ => None,
        })
        .collect();
    let tokens = engine.execution_token_count();
    let map = engine.take_source_map();
    Output {
        count,
        glyph_positions,
        messages: map.warnings.into_iter().map(|w| w.message).collect(),
        errors: map.recovered_errors.len(),
        names: map.names.iter().cloned().collect(),
        tokens,
    }
}

#[test]
fn format_and_repeated_preamble_forks_isolate_writes_and_recovery() {
    let captured = format();
    let bytes = captured.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    let fresh = |changed| {
        finish(start(
            &TexFormat::from_bytes(&bytes).unwrap(),
            &mut branch(changed),
        ))
    };
    let changed = fresh(true);
    let original = fresh(false);
    assert_eq!((changed.count, changed.errors), (3, 1));
    assert_eq!((original.count, original.errors), (2, 0));
    assert_eq!(original.glyph_positions.len(), 2);
    assert_eq!(
        changed.glyph_positions[1] - original.glyph_positions[1],
        3 * 65536
    );
    assert_eq!(
        changed.messages[0],
        "TeX message: preamble/new/initial/changed/old/11/4.0pt/7.0pt"
    );
    assert_eq!(
        original.messages[0],
        "TeX message: preamble/initial/initial/old/old/12/1.0pt/10.0pt"
    );
    for snapshot in [&captured, &restored] {
        let mut checkpoint = None;
        let mut left = branch(true);
        let mut right = branch(false);
        let mut job = start(snapshot, &mut left);
        let sibling = start(snapshot, &mut right);
        job.capture_preamble_at(JOB.find(r"\relax").unwrap(), |point| {
            checkpoint = point.capture()
        });
        assert_eq!(finish(job), changed);
        assert_eq!(finish(sibling), original);
        let checkpoint = checkpoint.unwrap();
        for _ in 0..2 {
            let mut nested = None;
            let mut left = branch(true);
            let mut right = branch(false);
            let mut job = checkpoint.resume(&mut left);
            job.capture_preamble_at(JOB.rfind(r"\relax").unwrap(), |point| {
                nested = point.capture()
            });
            let sibling = checkpoint.resume(&mut right);
            assert_eq!(finish(job), changed);
            assert_eq!(finish(sibling), original);
            assert_eq!(finish(nested.unwrap().resume(&mut branch(false))), original);
        }
        assert_eq!(snapshot.to_bytes().unwrap(), bytes);
    }
}
