use latech_core::{CatCode, TexEngine, TexInteractionMode, TexTokenKind};

fn messages_with_width(source: &str, width: Option<usize>) -> (usize, Vec<String>) {
    let mut engine = TexEngine::new_initialization(source);
    if let Some(width) = width {
        engine.set_max_print_line(width).unwrap();
    }
    while let Some(token) = engine.next().unwrap() {
        assert!(
            matches!(
                token.kind,
                TexTokenKind::Space
                    | TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
            ) || matches!(token.kind, TexTokenKind::Control(id) if engine.name(id) == "par"),
            "unexecuted token: {:?}",
            token.kind
        );
    }
    (
        engine.diagnostic_count(),
        engine
            .take_source_map()
            .warnings
            .into_iter()
            .map(|warning| warning.message)
            .collect(),
    )
}

fn messages(source: &str) -> (usize, Vec<String>) {
    messages_with_width(source, None)
}

#[test]
fn csname_context_is_live_nested_and_restored_after_both_name_scanners() {
    let (_, actual) = messages(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\def\Context{\ifincsname name\else outside\fi}
\message{\Context}
\expandafter\def\csname\Context\endcsname{found}
\message{\name}
\message{\ifcsname\Context\endcsname yes\else no\fi}
\message{\Context}
\let\Alias\ifincsname
\message{\unless\Alias out\else bad\fi}
\iftrue\else\ifincsname bad\fi\fi
\message{finished}\end",
    );
    assert_eq!(
        actual,
        [
            "TeX message: outside",
            "TeX message: found",
            "TeX message: yes",
            "TeX message: outside",
            "TeX message: out",
            "TeX message: finished",
        ]
    );
}

#[test]
fn conversion_brace_seek_expands_and_skips_temporary_relax_commands() {
    let (_, actual) = messages(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\def\Gap{ }\def\Bad{bad}
\message{\expanded\relax\Gap\noexpand\Bad{\ifincsname bad\else good\fi}}
\message{\detokenize\relax{\Bad}}
\message{\unexpanded\relax{literal}}
\end",
    );
    assert_eq!(
        actual,
        [
            "TeX message: good",
            r"TeX message: \Bad ",
            "TeX message: literal",
        ]
    );
}

#[test]
fn parameter_characters_survive_meaning_and_macro_equality() {
    let (_, actual) = messages(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\def\Hash#1{#1}\catcode33=6 \def\Bang!1{!1}
\message{\ifx\Hash\Bang bad\else distinct\fi}
\message{\meaning\Bang}
\catcode33=12 \show\Bang
\message{continued}\end",
    );
    assert_eq!(actual[0], "TeX message: distinct");
    assert_eq!(actual[1], "TeX message: macro:!1->!1");
    assert!(actual[2].starts_with("TeX diagnostic: > \\Bang=macro:\n!1->!1.\n"));
    assert_eq!(actual[3], "TeX message: continued");
}

#[test]
fn shows_keep_raw_tokens_and_continue_without_the_error_count_limit() {
    let source = format!(
        "\\catcode123=1 \\catcode125=2 \\catcode35=6 \\def\\Target{{expanded}}\n{}\\showtokens{{\\Target#}}\n\\message{{completed}}\\end",
        "\\show\\Target\n".repeat(120)
    );
    let (count, actual) = messages(&source);
    assert_eq!(count, 121);
    assert!(actual[120].starts_with("TeX diagnostic: > \\Target ##.\n"));
    assert_eq!(actual.last().unwrap(), "TeX message: completed");
}

#[test]
fn meaning_retains_raw_characters_while_building_an_internal_string() {
    let source = "\\catcode123=1 \\catcode125=2 \\catcode0=12 \\def\\Raw{\0}\\edef\\Saved{\\meaning\\Raw}\\Saved\\end";
    let mut engine = TexEngine::new_initialization(source);
    let mut actual = String::new();
    while let Some(token) = engine.next().unwrap() {
        match token.kind {
            TexTokenKind::Character(ch, _) => actual.push(ch),
            TexTokenKind::Space => actual.push(' '),
            other => panic!("unexpected token: {other:?}"),
        }
    }
    assert_eq!(actual.trim_matches(' '), "macro:->\0");
}

fn recover(source: &str) -> latech_core::SourceMap {
    let mut engine = TexEngine::new_initialization(source);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    while engine.next().unwrap().is_some() {}
    engine.into_source_map()
}

#[test]
fn batch_mode_routes_xray_list_and_error_reports_to_the_log_only() {
    let map = recover(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\batchmode\showthe\count0\showlists
\errmessage{Boom}\end",
    );
    assert!(
        map.warnings
            .iter()
            .all(|warning| !warning.message.starts_with("TeX diagnostic")),
        "{:?}",
        map.warnings
            .iter()
            .map(|warning| warning.message.as_str())
            .collect::<Vec<_>>()
    );
    let logged: Vec<_> = map
        .log_messages
        .iter()
        .map(|message| message.diagnostic.message.as_str())
        .filter(|message| message.starts_with("TeX diagnostic"))
        .collect();
    assert!(
        logged
            .iter()
            .any(|message| message.starts_with("TeX diagnostic (log): > 0."))
    );
    assert!(
        logged
            .iter()
            .any(|message| message.starts_with("TeX diagnostic (log): ! OK."))
    );
    assert_eq!(map.recovered_errors.len(), 1);
    assert!(
        map.recovered_errors[0]
            .diagnostic
            .message
            .starts_with("TeX diagnostic (log): ! Boom.")
    );
}

#[test]
fn batch_mode_runaway_preview_is_log_only() {
    let map = recover(
        r"\catcode123=1 \catcode125=2 \batchmode
\outer\def\bad{}\def\wrap{\def\g{abcd\bad ef}}\wrap",
    );
    assert!(
        map.warnings
            .iter()
            .all(|warning| !warning.message.starts_with("TeX diagnostic")),
        "{:?}",
        map.warnings
            .iter()
            .map(|warning| warning.message.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        map.log_messages.iter().any(|message| message
            .diagnostic
            .message
            .starts_with("TeX diagnostic (log): Runaway definition?")),
        "{:?}",
        map.log_messages
            .iter()
            .map(|message| message.diagnostic.message.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn leaving_batch_mode_restores_terminal_diagnostic_routing() {
    let map = recover(
        r"\count0=10 \count1=11 \count2=12
\batchmode\showthe\count0\nonstopmode\showthe\count1\scrollmode\showthe\count2\end",
    );
    let logged: Vec<_> = map
        .log_messages
        .iter()
        .map(|message| message.diagnostic.message.as_str())
        .filter(|message| message.starts_with("TeX diagnostic"))
        .collect();
    assert_eq!(logged.len(), 1);
    assert!(
        logged[0].starts_with("TeX diagnostic (log): > 10."),
        "{logged:?}"
    );
    let terminal: Vec<_> = map
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .filter(|message| message.starts_with("TeX diagnostic"))
        .collect();
    assert_eq!(terminal.len(), 2, "{terminal:?}");
    assert!(
        terminal[0].starts_with("TeX diagnostic: > 11."),
        "{terminal:?}"
    );
    assert!(
        terminal[1].starts_with("TeX diagnostic: > 12."),
        "{terminal:?}"
    );
}

#[test]
fn literal_lf_tokens_are_distinct_from_the_diagnostic_printers_line_breaks() {
    let (count, actual) = messages(
        r"\catcode123=1 \catcode125=2 \catcode94=7 \catcode10=12
\newlinechar=-1 \showtokens{L^^JR}
\newlinechar=10 \showtokens{L^^JR}
\end",
    );
    assert_eq!(count, 2);
    assert!(actual[0].starts_with("TeX diagnostic: > L^^JR.\n"));
    assert!(actual[1].starts_with("TeX diagnostic: > L\nR.\n"));
}

#[test]
fn max_print_line_controls_diagnostic_wrapping_and_validates_bounds() {
    let source = r"\catcode123=1 \catcode125=2 \catcode35=6
\def\Long{abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz}
\show\Long
\end";
    let (_, narrow) = messages_with_width(source, Some(60));
    let (_, wide) = messages_with_width(source, Some(120));
    assert!(
        narrow[0].contains(
            "> \\Long=macro:\n->abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345\n6789abcdefghijklmnopqrstuvwxyz."
        ),
        "{:?}",
        narrow[0]
    );
    assert!(
        wide[0].contains(
            "> \\Long=macro:\n->abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz."
        ),
        "{:?}",
        wide[0]
    );
    let mut engine = TexEngine::new_initialization("");
    for invalid in [0, 1, 59, 1_000_001] {
        assert!(engine.set_max_print_line(invalid).is_err(), "{invalid}");
    }
    assert!(engine.set_max_print_line(60).is_ok());
    assert!(engine.set_max_print_line(1_000_000).is_ok());
}
