use latech_core::{CatCode, MathOptions, TexEngine, TexInteractionMode, TexTokenKind, render_math};

fn text(engine: &mut TexEngine<'_>) -> String {
    let mut result = String::new();
    while let Some(token) = engine.next().unwrap() {
        let TexTokenKind::Character(ch, _) = token.kind else {
            panic!("unexpected token {token:?}");
        };
        result.push(ch);
    }
    result
}

#[test]
fn assignments_replay_callbacks_before_the_next_command() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \countdef\c=9 \toksdef\t=9 \dimendef\d=2
\afterassignment A\c=1 \afterassignment B\t={X}\afterassignment C\d=2pt \afterassignment D\nullfont\the\t\the\c\the\d\end",
    );
    assert_eq!(text(&mut engine), "ABCDX12.0pt");
}

#[test]
fn box_assignment_callback_runs_inside_the_box_before_its_body() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \def\markit{\special{callback}}\afterassignment\markit\setbox0=\hbox{\special{inside}}\shipout\box0\end",
    );
    assert!(engine.next().unwrap().is_none());
    let specials = engine.shipped_pages()[0].specials();
    assert_eq!(specials.len(), 2);
    assert_eq!(specials[0].payload.as_ref(), b"callback");
    assert_eq!(specials[1].payload.as_ref(), b"inside");
}

#[test]
fn character_aliases_keep_their_kind_and_use_site_after_rebinding() {
    let source = r"\chardef\x=65 \let\saved=\x\mathchardef\x=66 \saved\x\char67 \end";
    let mut engine = TexEngine::new_initialization(source);
    for (kind, spelling) in [
        (TexTokenKind::Character('A', CatCode::Other), r"\saved"),
        (TexTokenKind::MathCharacter(66), r"\x"),
        (TexTokenKind::Character('C', CatCode::Other), r"\char"),
    ] {
        let token = engine.next().unwrap().unwrap();
        assert_eq!(token.kind, kind);
        assert_eq!(token.origin.span.start, source.rfind(spelling).unwrap());
        assert_eq!(
            engine.source_map().source_slice(token.origin.span),
            Some(spelling)
        );
    }
    assert!(engine.next().unwrap().is_none());
}

#[test]
fn replacement_scans_preserve_parameter_and_binding_origins() {
    let source = r"\def\a{X}\def\raw#1{\a#1}\edef\save#1{\a#1\noexpand\a}\def\a{Y}\raw{P}\save{Q}%";
    let mut engine = TexEngine::new(source);
    for (ch, owner) in [
        ('Y', "a"),
        ('P', "raw"),
        ('X', "save"),
        ('Q', "save"),
        ('Y', "a"),
    ] {
        let token = engine.next().unwrap().unwrap();
        let map = engine.source_map();
        assert_eq!(token.kind, TexTokenKind::Character(ch, CatCode::Letter));
        assert_eq!(token.origin.span.start, source.find(ch).unwrap());
        let expansion = map
            .expansions
            .get(token.origin.expansion.unwrap() as usize)
            .unwrap();
        assert_eq!(engine.name(expansion.name), owner);
    }
    assert!(engine.next().unwrap().is_none());
}

#[test]
fn expanded_definition_reports_the_call_and_undefined_replacement_token() {
    let source = r"\def\bad{\missing}\edef\f{\bad}";
    let mut engine = TexEngine::new(source);
    let error = engine.next().unwrap_err();
    assert_eq!(
        error.message,
        r"undefined control sequence in expanded definition: \missing"
    );
    assert_eq!(error.span.start, source.rfind(r"\bad").unwrap());
    assert_eq!(
        engine.source_map().source_slice(error.notes[0].span),
        Some(r"\missing")
    );
}

#[test]
fn protected_and_frozen_tokens_observe_the_correct_binding() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode126=13 \let~=\relax\let\a=~\chardef~=65 ~\a\chardef~=66 ~\protected\def\p{X}\edef\keep{\p}\def\p{Y}\keep\unless\iffalse Z\fi\noexpand\p Q\end",
    );
    assert_eq!(text(&mut engine), "ABYZQ");
}

#[test]
fn reserved_control_error_points_to_the_call_and_expansion() {
    let source = r"\def\bad{\ifmystery}\bad";
    let mut engine = TexEngine::new(source);
    let error = engine.next().unwrap_err();
    assert_eq!(error.message, r"unsupported TeX primitive \ifmystery");
    assert_eq!(error.span.start, source.rfind(r"\bad").unwrap());
    assert_eq!(
        engine.source_map().source_slice(error.notes[0].span),
        Some(r"\ifmystery")
    );
}

#[test]
fn extra_delimiter_recovers_and_continues_at_the_next_command() {
    let mut engine = TexEngine::new_initialization(r"\endcsname\relax Q\end");
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    assert_eq!(text(&mut engine), "Q");
    let diagnostics = engine
        .source_map()
        .execution_diagnostics()
        .collect::<Vec<_>>();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        engine.source_map().source_slice(diagnostics[0].1.span),
        Some(r"\endcsname")
    );
}

#[test]
fn explicit_group_aliases_reach_math_as_group_markers() {
    let aliased = render_math(
        r"\let\b=\begingroup\let\e=\endgroup\b\color{red}x\e y",
        MathOptions::default(),
    )
    .unwrap();
    assert!(aliased.mathml.contains("<mi>x</mi></mstyle><mi>y</mi>"));
}

#[test]
fn vertical_alignment_starts_the_paragraph_before_its_first_template() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode38=4
\setbox0=\vbox{\everypar{\special{paragraph}}\let\vertical=\valign
\vertical{#&#\cr\special{a}&\special{b}\cr}\par}\shipout\box0\end",
    );
    assert!(engine.next().unwrap().is_none());
    let specials = engine.shipped_pages()[0].specials();
    let payloads = specials
        .iter()
        .map(|s| s.payload.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(payloads, [b"paragraph".as_slice(), b"a", b"b"]);
}

#[test]
fn outer_aliases_survive_format_loading_and_local_rebinding() {
    let mut init = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode33=13 \catcode233=13
\outer\def\guard{G}\let\alias=\guard\let!=\alias\leté=\alias\dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let bytes = init.capture_format().unwrap().to_bytes().unwrap();
    let restored = latech_core::TexFormat::from_bytes(&bytes).unwrap();
    for control in [r"\guard", r"\alias", "!", "é"] {
        let source = format!(
            r"\begingroup\def{control}{{L}}\def\use{{{control}}}\use\endgroup\def\bad{{{control}}}\end"
        );
        let mut job = restored.start_job(&source, "job.tex").unwrap();
        assert_eq!(
            job.next().unwrap().unwrap().kind,
            TexTokenKind::Character('L', CatCode::Letter)
        );
        let error = job.next().unwrap_err();
        assert!(error.message.contains("forbidden outer control sequence"));
        assert_eq!(job.source_map().source_slice(error.span), Some(control));
    }
    let mut job = restored
        .start_job(
            r"\begingroup\global\let\alias=\missing\endgroup\ifdefined\alias X\else Y\fi\def\ok{\alias}\def\alias{Z}\ok\end",
            "other.tex",
        )
        .unwrap();
    assert_eq!(text(&mut job), "YZ");
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn nested_name_tests_leave_missing_names_uninterned() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \def\inner{ner}\def\winner{W}\relax
\ifcsname win\csname inner\endcsname\endcsname A\fi
\ifcsname absent\endcsname X\else B\fi
\begingroup\let\winner=\undefined\ifcsname winner\endcsname X\else C\fi\endgroup
\csname winner\endcsname\end",
    );
    assert_eq!(text(&mut engine), "ABCW");
    assert!(
        !engine
            .source_map()
            .names
            .iter()
            .any(|name| name == "absent")
    );
}

#[test]
fn active_calls_use_the_printed_control_id_without_sharing_meanings() {
    let source = r"\catcode123=1 \catcode125=2 \catcode33=13 \catcode233=13
\def\!{P}\def\é{Q}\def!{A}\defé{B}!\!é\é\end";
    let mut engine = TexEngine::new_initialization(source);
    assert_eq!(text(&mut engine), "APBQ");
    let map = engine.source_map();
    let calls: Vec<_> = map.expansions.iter().map(|trace| trace.name).collect();
    assert_eq!(calls.len(), 4);
    for (pair, name) in calls.chunks_exact(2).zip(["!", "é"]) {
        assert_eq!(pair[0], pair[1]);
        assert_eq!(map.names[pair[0] as usize], name);
    }
}

#[test]
fn outer_checks_distinguish_many_aliases_and_frozen_tokens() {
    let mut source = String::from(r"\catcode123=1 \catcode125=2 \outer\def\guard{A}");
    for i in 0..130 {
        let name = format!(
            "alias{}{}",
            char::from(b'a' + i / 26),
            char::from(b'a' + i % 26)
        );
        source.push_str(&format!(r"\let\{name}=\guard\let\{name}=\relax"));
    }
    source.push_str(
        r"\def\pass{\aliasaa\aliasez}\pass\edef\saved{\noexpand\guard}\def\guard{B}\saved\end",
    );
    let mut engine = TexEngine::new_initialization(&source);
    assert_eq!(text(&mut engine), "B");
    let limit = engine.execution_token_count();
    for budget in [limit - 1, limit] {
        let mut job = TexEngine::new_initialization(&source);
        job.set_execution_token_budget(budget).unwrap();
        assert_eq!(
            job.next().unwrap().unwrap().kind,
            TexTokenKind::Character('B', CatCode::Letter)
        );
        if budget < limit {
            assert_eq!(job.next().unwrap_err().message, "TeX token budget exceeded");
        } else {
            assert!(job.next().unwrap().is_none());
        }
    }
}
