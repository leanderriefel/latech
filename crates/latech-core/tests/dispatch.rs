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
