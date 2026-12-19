use latech_core::{MAX_EXPANSION_DEPTH, Severity, TexEngine, TexInteractionMode, TexTokenKind};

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
fn body_and_argument_frame_tokens_keep_origins_and_work_counts() {
    let source = r"\def\wrap#1{P#1S}\def\body{A\wrap{B}C}\body";
    let mut engine = TexEngine::new(source);
    let mut scanned = Vec::new();
    while let Some(token) = engine.next().unwrap() {
        scanned.push(token);
    }
    let text: String = scanned
        .iter()
        .map(|token| match token.kind {
            TexTokenKind::Character(ch, _) => ch,
            other => panic!("unexpected token {other:?}"),
        })
        .collect();
    assert_eq!(text, "APBSC");
    let map = engine.source_map();
    let body_trace = map
        .expansions
        .get(scanned[0].origin.expansion.unwrap() as usize)
        .unwrap();
    assert_eq!(engine.name(body_trace.name), "body");
    assert!(scanned[0].origin.expansion == scanned[4].origin.expansion);
    let wrapped = map
        .expansions
        .get(scanned[2].origin.expansion.unwrap() as usize)
        .unwrap();
    assert_eq!(engine.name(wrapped.name), "wrap");
    assert_eq!(wrapped.call.expansion, scanned[0].origin.expansion);
    // None of the expanded tokens adds a file-level origin.
    assert!(scanned.iter().all(|token| token.origin.expansion.is_some()));
}

#[test]
fn overlapping_delimiters_strip_only_a_single_enclosing_group() {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode35=6 \def\f#1aab{[\detokenize{#1}]}\f{aab{Z}}aab\f{A}{B}aab\f{C}aaab\f{}aab\f aab\end",
    );
    assert_eq!(text(&mut engine), "[aab{Z}][{A}{B}][{C}a][][]");
}

#[test]
fn nested_argument_replay_preserves_source_spans_and_charges_each_read() {
    let source = r"\def\pass#1{#1}\def\twice#1{\pass{#1}#1}\twice{Q}";
    let mut engine = TexEngine::new(source);
    let first = engine.next().unwrap().unwrap();
    let before_second = engine.execution_token_count();
    let second = engine.next().unwrap().unwrap();
    assert_eq!(engine.execution_token_count(), before_second + 1);
    assert_eq!(
        engine.source_map().source_slice(first.origin.span),
        Some("Q")
    );
    assert_eq!(first.origin.span, second.origin.span);
    for (token, name) in [(first, "pass"), (second, "twice")] {
        let trace = engine
            .source_map()
            .expansions
            .get(token.origin.expansion.unwrap() as usize)
            .unwrap();
        assert_eq!(engine.name(trace.name), name);
    }
    let mut limited = TexEngine::new(source);
    limited.set_execution_token_budget(before_second).unwrap();
    assert_eq!(limited.next().unwrap(), Some(first));
    assert_eq!(
        limited.next().unwrap_err().message,
        "TeX token budget exceeded"
    );
}

#[test]
fn recursive_single_token_argument_needs_stack_space_before_a_suffix() {
    let mut engine = TexEngine::new(r"\def\again#1{#1\again#1Z}\again Q");
    for _ in 1..MAX_EXPANSION_DEPTH {
        let token = engine.next().unwrap().unwrap();
        assert_eq!(
            engine.source_map().source_slice(token.origin.span),
            Some("Q")
        );
    }
    assert_eq!(
        engine.next().unwrap_err().message,
        "macro expansion depth exceeded"
    );
}

#[test]
fn runaway_argument_recovery_discards_partial_input_before_the_next_call() {
    let source = r"\catcode123=1 \catcode125=2 \catcode35=6 \def\f#1;{[#1]}\f bad\par\f{OK};\end";
    let mut engine = TexEngine::new_initialization(source);
    engine
        .enable_error_recovery(TexInteractionMode::Nonstop)
        .unwrap();
    let paragraph = engine.next().unwrap().unwrap();
    let TexTokenKind::Control(id) = paragraph.kind else {
        panic!("missing backed-up paragraph token");
    };
    assert_eq!(engine.name(id), "par");
    assert_eq!(
        engine.source_map().source_slice(paragraph.origin.span),
        Some(r"\par")
    );
    assert_eq!(text(&mut engine), "[OK]");
    let map = engine.into_source_map();
    let errors = map
        .execution_diagnostics()
        .filter(|(severity, _)| *severity == Severity::Error)
        .map(|(_, error)| map.source_slice(error.span))
        .collect::<Vec<_>>();
    assert_eq!(errors, [Some(r"\par")]);
}
