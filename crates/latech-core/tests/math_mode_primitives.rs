use latech_core::{MemoryFiles, ShippedItem, TexEngine, TexInteractionMode};

fn fonts() -> MemoryFiles {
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
    files
}

const SETUP: &str = r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode36=3
\font\face=single \mathcode65=65
\textfont0=\face \scriptfont0=\face \scriptscriptfont0=\face
\textfont1=\face \scriptfont1=\face \scriptscriptfont1=\face
\textfont2=\face \scriptfont2=\face \scriptscriptfont2=\face
\textfont3=\face \scriptfont3=\face \scriptscriptfont3=\face";

fn finish(engine: &mut TexEngine<'_>) {
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
}

fn messages(warnings: &[latech_core::CompileError]) -> Vec<&str> {
    warnings
        .iter()
        .filter_map(|warning| warning.message.strip_prefix("TeX message: "))
        .collect()
}

#[test]
fn math_specials_are_zero_size_nodes_with_late_expansion() {
    let source = format!(
        "{SETUP}{}",
        r"\def\word{first}
\setbox0=\hbox{$\vrule width5pt height1pt depth0pt
  \special{inline}\special shipout{deferred:\word}\special{\number\lastnodetype}$}
\def\word{second}\shipout\box0\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "specials.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let page = &engine.shipped_pages()[0];
    let mut rules = Vec::new();
    let mut specials = Vec::new();
    for item in page.display_list().unwrap() {
        match item {
            ShippedItem::Rule {
                x_sp,
                y_sp,
                width_sp,
                height_sp,
                ..
            } => rules.push((x_sp, y_sp, width_sp, height_sp)),
            ShippedItem::Special {
                payload,
                x_sp,
                y_sp,
                ..
            } => specials.push((String::from_utf8(payload.to_vec()).unwrap(), x_sp, y_sp)),
            ShippedItem::MathBoundary { .. } => {}
            other => panic!("unexpected math shipout item: {other:?}"),
        }
    }
    assert_eq!(rules, [(0, 0, 5 * 65_536, 65_536)]);
    assert_eq!(
        specials,
        [
            ("inline".into(), 5 * 65_536, 65_536),
            ("deferred:second".into(), 5 * 65_536, 65_536),
            ("9".into(), 5 * 65_536, 65_536),
        ]
    );
}

#[test]
fn noboundary_in_math_is_a_no_op() {
    let source = format!(
        "{SETUP}{}",
        r"\setbox0=\hbox{$AA$}\message{PLAIN=\the\wd0}
\setbox0=\hbox{$A\noboundary A$}\message{BOUND=\the\wd0}\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "boundary.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["PLAIN=10.0pt", "BOUND=10.0pt"]
    );
}

#[test]
fn setlanguage_reports_illegal_mode_without_scanning_its_argument() {
    let source = format!(
        "{SETUP}{}",
        r"\def\Marker{\global\count0=5}
\setbox0=\hbox{$\setlanguage\Marker$}\message{MATH=\the\count0}
\setbox0=\hbox{\vbox{\setlanguage\Marker}}\message{VERTICAL=\the\count0}
\setbox0=\hbox{\setlanguage3\message{HORIZONTAL=\the\language}}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "language.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 2);
    let source_map = engine.take_source_map();
    let diagnostics: Vec<_> = source_map
        .recovered_errors
        .iter()
        .map(|error| error.diagnostic.message.as_str())
        .collect();
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("You can't use `\\setlanguage' in math mode.")),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|message| message
                .contains("You can't use `\\setlanguage' in internal vertical mode.")),
        "{diagnostics:?}"
    );
    assert_eq!(
        messages(&source_map.warnings),
        ["MATH=5", "VERTICAL=5", "HORIZONTAL=0"]
    );
}

#[test]
fn shipout_in_math_ships_consumed_box_without_adding_a_math_node() {
    let source = format!(
        "{SETUP}{}",
        r"\face \mathcode65=65
\setbox1=\hbox{\kern2pt\special{shipped}}
\setbox0=\hbox{$A\shipout\box1\global\count0=\number\lastnodetype A$}
\message{WIDTH=\the\wd0;NODE=\the\count0;VOID=\ifvoid1 yes\else no\fi}
\shipout\box0\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "shipout-math.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["WIDTH=10.0pt;NODE=15;VOID=yes"]
    );
    let pages = engine.shipped_pages();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].width_sp, 2 * 65_536);
    assert_eq!(pages[1].width_sp, 10 * 65_536);
    let items = pages[0].display_list().unwrap();
    assert!(
        items.iter().any(|item| matches!(
            item,
            ShippedItem::Special { payload, x_sp, y_sp, .. }
                if payload.as_ref() == b"shipped" && *x_sp == 2 * 65_536 && *y_sp == 0
        )),
        "{items:?}"
    );
}

#[test]
fn shipout_copy_and_constructed_box_resume_the_active_math_list() {
    let source = format!(
        "{SETUP}{}",
        r"\face \mathcode65=65
\setbox1=\hbox{A}
\setbox0=\hbox{$A\shipout\copy1 A$}
\message{COPYVOID=\ifvoid1 yes\else no\fi;WIDTH=\the\wd0}
\setbox0=\hbox{$A\shipout\hbox{A}\global\count1=\ifmmode 1\else 0\fi A$}
\message{BUILT=\the\wd0;MMODE=\the\count1}
\shipout\box1
\shipout\box0
\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "shipout-resume.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        ["COPYVOID=no;WIDTH=10.0pt", "BUILT=10.0pt;MMODE=1"]
    );
    let widths: Vec<i64> = engine
        .shipped_pages()
        .iter()
        .map(|page| page.width_sp)
        .collect();
    assert_eq!(widths, [5 * 65_536, 5 * 65_536, 5 * 65_536, 10 * 65_536]);
}

#[test]
fn shipout_in_math_ignores_a_void_box() {
    let source = format!(
        "{SETUP}{}",
        r"\face \mathcode65=65
\setbox0=\hbox{$A\shipout\box7 A$}
\message{WIDTH=\the\wd0;VOID=\ifvoid7 yes\else no\fi}
\shipout\box0\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "shipout-void.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let source_map = engine.take_source_map();
    assert_eq!(messages(&source_map.warnings), ["WIDTH=10.0pt;VOID=yes"]);
    assert_eq!(engine.shipped_pages().len(), 1);
    assert_eq!(engine.shipped_pages()[0].width_sp, 10 * 65_536);
}

#[test]
fn math_runtime_assignments_follow_tex_scoping_and_global_interaction_rules() {
    let source = format!(
        "{SETUP}{}",
        r"\year=2000 \month=1 \day=2 \time=3
\message{OUT=\the\year-\the\month-\the\day-\the\time}
\setbox0=\hbox{$A\year=2010 \month=4 \day=5 \time=6 A\message{IN=\the\year-\the\month-\the\day-\the\time}$}
\message{BACK=\the\year-\the\month-\the\day-\the\time;WIDTH=\the\wd0}
\pdfsetrandomseed 42
\setbox0=\hbox{$\pdfsetrandomseed 7 \message{SEED=\the\pdfrandomseed}$}
\message{SEEDOUT=\the\pdfrandomseed}
\interactionmode=2 \message{IMODE=\the\interactionmode}
\setbox0=\hbox{$\errorstopmode \message{INMODE=\the\interactionmode}$}
\message{IMODEOUT=\the\interactionmode}
\setbox0=\hbox{$\scrollmode$}
\message{IMODESCROLL=\the\interactionmode}
\setbox0=\hbox{$\batchmode\nonstopmode$}
\message{IMODENONSTOP=\the\interactionmode}
\setbox0=\hbox{$\errorstopmode$}
\end"
    );
    let mut files = fonts();
    let mut engine =
        TexEngine::initialization_with_provider(&source, "math-runtime.tex", &mut files);
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 0);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "OUT=2000-1-2-3",
            "IN=2010-4-5-6",
            "BACK=2000-1-2-3;WIDTH=10.0pt",
            "SEED=7",
            "SEEDOUT=7",
            "IMODE=2",
            "INMODE=3",
            "IMODEOUT=3",
            "IMODESCROLL=2",
            "IMODENONSTOP=1",
        ]
    );
}

#[test]
fn invalid_setlanguage_still_stops_strict_jobs() {
    let source = format!("{SETUP}{}", r"\setbox0=\hbox{$\setlanguage1$}\end");
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "strict.tex", &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(token)) => {
                assert!(engine.initialization_output_allowed(token.kind));
            }
            Ok(None) => panic!("strict math setlanguage should fail"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "setlanguage is unavailable in math mode");
    assert_eq!(error.span.start, source.rfind("\\setlanguage").unwrap());
}

#[test]
fn read_only_runtime_queries_follow_tex_last_item_recovery() {
    let source = format!(
        "{SETUP}\\face {}",
        r"\eTeXversion \message{TOP}
\year=2000 \month=1 \day=2 \time=3 \pdfsetrandomseed 42
\message{LEGAL=\the\year-\the\month-\the\day-\the\time;\the\eTeXversion;\the\pdfrandomseed;\the\pdfshellescape}
\setbox0=\hbox{$\message{IN=\the\year;\the\eTeXversion;\the\pdfrandomseed;\the\currentgrouplevel;\the\currentgrouptype;\the\currentiflevel;\the\currentiftype;\the\currentifbranch;\the\pdfshellescape}A$}
\message{W0=\the\wd0}
\setbox1=\hbox{$\eTeXversion A$}
\message{W1=\the\wd1}
\setbox2=\hbox{$\currentgrouplevel A$}
\message{W2=\the\wd2}
\setbox3=\hbox{$\currentgrouptype A$}
\message{W3=\the\wd3}
\setbox4=\hbox{$\currentiflevel A$}
\message{W4=\the\wd4}
\setbox5=\hbox{$\currentiftype A$}
\message{W5=\the\wd5}
\setbox6=\hbox{$\currentifbranch A$}
\message{W6=\the\wd6}
\setbox7=\hbox{$\pdfrandomseed A$}
\message{W7=\the\wd7}
\setbox8=\hbox{$\pdfshellescape A$}
\message{W8=\the\wd8}
\setbox9=\hbox{$\shellescape A$}
\message{W9=\the\wd9}
\setbox10=\hbox{$\ifnum\eTeXversion=2\message{IF=yes}\else\message{IF=no}\fi A$}
\message{W10=\the\wd10}
\setbox11=\hbox{\eTeXversion A}
\message{W11=\the\wd11}
\setbox12=\vbox{\pdfrandomseed}
\setbox13=\hbox{$\pdflastximage A$}
\message{W13=\the\wd13}
\setbox14=\hbox{\pdflastximagepages A}
\message{W14=\the\wd14}
\setbox15=\hbox{$\showthe\eTeXversion A$}
\message{W15=\the\wd15}
\let\alias\pdfrandomseed
\setbox16=\hbox{$\alias A$}
\message{W16=\the\wd16}
\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "last-item.tex", &mut files);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    finish(&mut engine);
    assert_eq!(engine.diagnostic_count(), 16);
    let source_map = engine.take_source_map();
    assert_eq!(
        messages(&source_map.warnings),
        [
            "TOP",
            "LEGAL=2000-1-2-3;2;42;0",
            "IN=2000;2;42;2;15;0;0;0;0",
            "W0=5.0pt",
            "W1=5.0pt",
            "W2=5.0pt",
            "W3=5.0pt",
            "W4=5.0pt",
            "W5=5.0pt",
            "W6=5.0pt",
            "W7=5.0pt",
            "W8=5.0pt",
            "W9=5.0pt",
            "IF=yes",
            "W10=5.0pt",
            "W11=5.0pt",
            "W13=5.0pt",
            "W14=5.0pt",
            "W15=5.0pt",
            "W16=5.0pt",
        ]
    );
    assert!(
        source_map
            .warnings
            .iter()
            .any(|warning| warning.message.starts_with("TeX diagnostic: > 2.")),
        "{:?}",
        messages(&source_map.warnings)
    );
    let diagnostics: Vec<&str> = source_map
        .recovered_errors
        .iter()
        .map(|error| {
            error
                .diagnostic
                .message
                .lines()
                .next()
                .expect("diagnostic headline")
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            "TeX diagnostic: ! You can't use `\\eTeXversion' in vertical mode.",
            "TeX diagnostic: ! You can't use `\\eTeXversion' in math mode.",
            "TeX diagnostic: ! You can't use `\\currentgrouplevel' in math mode.",
            "TeX diagnostic: ! You can't use `\\currentgrouptype' in math mode.",
            "TeX diagnostic: ! You can't use `\\currentiflevel' in math mode.",
            "TeX diagnostic: ! You can't use `\\currentiftype' in math mode.",
            "TeX diagnostic: ! You can't use `\\currentifbranch' in math mode.",
            "TeX diagnostic: ! You can't use `\\pdfrandomseed' in math mode.",
            "TeX diagnostic: ! You can't use `\\pdfshellescape' in math mode.",
            "TeX diagnostic: ! You can't use `\\pdfshellescape' in math mode.",
            "TeX diagnostic: ! You can't use `\\eTeXversion' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\pdfrandomseed' in internal vertical mode.",
            "TeX diagnostic: ! You can't use `\\pdflastximage' in math mode.",
            "TeX diagnostic: ! You can't use `\\pdflastximagepages' in restricted horizontal mode.",
            "TeX diagnostic: ! You can't use `\\pdfrandomseed' in math mode.",
        ]
    );
}

#[test]
fn read_only_runtime_query_in_math_still_stops_strict_jobs() {
    let source = format!("{SETUP}{}", r"\setbox0=\hbox{$\eTeXversion A$}\end");
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "strict.tex", &mut files);
    let error = loop {
        match engine.next() {
            Ok(Some(token)) => {
                assert!(engine.initialization_output_allowed(token.kind));
            }
            Ok(None) => panic!("strict math runtime query should fail"),
            Err(error) => break error,
        }
    };
    assert_eq!(
        error.message,
        "read-only runtime quantity is unavailable in math mode"
    );
    assert_eq!(error.span.start, source.rfind("\\eTeXversion").unwrap());
}
