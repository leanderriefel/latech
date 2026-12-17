use latech_core::{
    CatCode, MemoryFiles, Span, TexEngine, TexFormat, TexInputMode, TexToken, TexTokenKind,
};

fn tokens(engine: &mut TexEngine<'_>) -> Vec<TexToken> {
    let mut result = Vec::new();
    while let Some(token) = engine.next().unwrap() {
        result.push(token);
    }
    result
}

#[test]
fn ascii_scanning_preserves_physical_origins_in_both_modes() {
    let source = "A^^42  \r\nC\rD\nE";
    let mut unicode = TexEngine::new(source);
    let mut classic = TexEngine::new(source);
    classic.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    let scanned = tokens(&mut unicode);
    assert_eq!(tokens(&mut classic), scanned);
    assert_eq!(
        unicode.execution_token_count(),
        classic.execution_token_count()
    );
    let letter = |ch| TexTokenKind::Character(ch, CatCode::Letter);
    let expected = [
        (letter('A'), 0, 1),
        (letter('B'), 1, 5),
        (TexTokenKind::Space, 7, 9),
        (letter('C'), 9, 10),
        (TexTokenKind::Space, 10, 11),
        (letter('D'), 11, 12),
        (TexTokenKind::Space, 12, 13),
        (letter('E'), 13, 14),
        (TexTokenKind::Space, 14, 14),
    ];
    assert_eq!(scanned.len(), expected.len());
    for (token, (kind, start, end)) in scanned.iter().zip(expected) {
        assert_eq!(token.kind, kind);
        assert_eq!(token.origin.span, Span { start, end });
        assert_eq!(token.origin.expansion, None);
    }
}

#[test]
fn grouped_active_meanings_survive_format_round_trips_and_fresh_jobs() {
    let mut init = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode33=13 \catcode233=13 \defé{U}\def!{A}\dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let captured = init.capture_format().unwrap();
    let bytes = captured.to_bytes().unwrap();
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
    let source = r"!é\begingroup\def!{B}!!\endgroup!\catcode33=12 !\catcode33=13 \def!{C}!\end";
    let mut original = captured.start_job(source, "job.tex").unwrap();
    let expected = tokens(&mut original);
    let text: String = expected
        .iter()
        .map(|t| match t.kind {
            TexTokenKind::Character(ch, _) => ch,
            other => panic!("unexpected token {other:?}"),
        })
        .collect();
    assert_eq!(text, "AUBBA!C");
    for _ in 0..2 {
        let mut job = restored.start_job(source, "job.tex").unwrap();
        assert_eq!(tokens(&mut job), expected);
    }
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn included_bytes_and_unicode_have_distinct_physical_and_display_ranges() {
    for (mode, bytes, kind, display_end) in [
        (
            TexInputMode::Unicode,
            "é".as_bytes(),
            TexTokenKind::Character('é', CatCode::Letter),
            3,
        ),
        (
            TexInputMode::ClassicBytes,
            &[0xff][..],
            TexTokenKind::Character('ÿ', CatCode::Other),
            5,
        ),
    ] {
        let mut files = MemoryFiles::new();
        files
            .insert_bytes("part.tex", [b"B", bytes, b"^^43  \r\n"].concat())
            .unwrap();
        let mut engine = TexEngine::with_provider(r"A\input part.tex Z", "root.tex", &mut files);
        engine.set_input_mode(mode).unwrap();
        let scanned = tokens(&mut engine);
        let map = engine.source_map();
        assert_eq!(scanned.len(), 7);
        let span = scanned[2].origin.span;
        assert_eq!(scanned[2].kind, kind);
        assert_eq!(map.source_bytes(span), Some(bytes));
        let (file, display) = map.locate_display(span).unwrap();
        assert_eq!(file.path, "part.tex");
        assert_eq!(
            display,
            Span {
                start: 1,
                end: display_end
            }
        );
        assert_eq!(map.source_slice(scanned[3].origin.span), Some("^^43"));
        assert_eq!(map.source_slice(scanned[4].origin.span), Some("\r\n"));
        assert_eq!(map.source_slice(scanned[5].origin.span), Some("Z"));
    }
}

#[test]
fn control_words_stop_before_invalid_lookahead_and_keep_decoded_call_ranges() {
    let source = r"\def\café{Q}\caf^^e9^^7f";
    let mut engine = TexEngine::new(source);
    let token = engine.next().unwrap().unwrap();
    let error = engine.next().unwrap_err();
    let map = engine.source_map();
    let trace = map
        .expansions
        .get(token.origin.expansion.unwrap() as usize)
        .unwrap();
    assert_eq!(map.source_slice(token.origin.span), Some("Q"));
    assert_eq!(map.source_slice(trace.call.span), Some(r"\caf^^e9"));
    assert_eq!(map.source_slice(trace.definition.span), Some(r"\café"));
    assert_eq!(error.message, "invalid TeX character");
    assert_eq!(map.source_slice(error.span), Some("^^7f"));
    assert!(error.notes.is_empty());
}

#[test]
fn changed_superscripts_decode_again_and_consume_synthetic_endlines() {
    let mut engine = TexEngine::new("\\catcode33=7 !!5e^41 ^^");
    let scanned = tokens(&mut engine);
    assert_eq!(
        scanned[0].kind,
        TexTokenKind::Character('A', CatCode::Letter)
    );
    assert_eq!(scanned[0].origin.span, Span { start: 13, end: 20 });
    assert_eq!(
        scanned[2].kind,
        TexTokenKind::Character('M', CatCode::Letter)
    );
    assert_eq!(scanned[2].origin.span, Span { start: 21, end: 23 });
}

#[test]
fn a_letter_endline_joins_the_control_word_once_on_the_next_line() {
    let mut engine = TexEngine::new("\\endlinechar=65 \n\\macro\r\nZ");
    let scanned = tokens(&mut engine);
    let TexTokenKind::Control(id) = scanned[0].kind else {
        panic!("expected a control word")
    };
    assert_eq!(engine.name(id), "macroA");
    assert_eq!(scanned[0].origin.span, Span { start: 17, end: 25 });
    assert_eq!(
        scanned[1].kind,
        TexTokenKind::Character('Z', CatCode::Letter)
    );
}

#[test]
fn classic_control_symbols_can_end_between_bytes_of_a_valid_scalar() {
    let mut engine = TexEngine::new("\\éZ");
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    let scanned = tokens(&mut engine);
    let TexTokenKind::Control(id) = scanned[0].kind else {
        panic!("expected a control symbol");
    };
    assert_eq!(engine.name(id), "Ã");
    assert_eq!(scanned[0].origin.span, Span { start: 0, end: 2 });
    assert_eq!(
        scanned[1].kind,
        TexTokenKind::Character('©', CatCode::Other)
    );
    let continuation = scanned[1].origin.span;
    assert_eq!(continuation, Span { start: 2, end: 3 });
    assert_eq!(
        engine.source_map().locate_display(continuation).unwrap().1,
        Span { start: 1, end: 3 }
    );
}

#[test]
fn budgets_and_cancellation_stop_at_the_whole_decoded_control_word() {
    for cancel in [false, true] {
        let mut engine = TexEngine::new(r"A\Long^^4eame");
        engine.next().unwrap().unwrap();
        if cancel {
            engine.set_cancellation_check(&|| true);
        } else {
            engine.set_execution_token_budget(1).unwrap();
        }
        let error = engine.next().unwrap_err();
        assert_eq!(engine.execution_token_count(), 2);
        assert_eq!(error.span, Span { start: 1, end: 13 });
        assert_eq!(
            error.message,
            if cancel {
                "TeX execution cancelled"
            } else {
                "TeX token budget exceeded"
            }
        );
    }
}

#[test]
fn repeated_arguments_keep_file_bytes_and_nested_expansion_traces() {
    for (mode, bytes, letter) in [
        (TexInputMode::Unicode, "é".as_bytes(), 'é'),
        (TexInputMode::ClassicBytes, &[0xff][..], 'ÿ'),
    ] {
        let mut files = MemoryFiles::new();
        files
            .insert_bytes(
                "part.tex",
                [b"\\twice{", bytes, b"^^41}\\twice{}Z  \r\n"].concat(),
            )
            .unwrap();
        let mut engine = TexEngine::with_provider(
            r"\def\pass#1{#1}\def\twice#1{#1\pass{#1}}\input part.tex W",
            "root.tex",
            &mut files,
        );
        engine.set_input_mode(mode).unwrap();
        let scanned = tokens(&mut engine);
        let map = engine.source_map();
        assert_eq!(scanned.len(), 8);
        for pair in [&scanned[..2], &scanned[2..4]] {
            assert!(matches!(pair[0].kind, TexTokenKind::Character(ch, _) if ch == letter));
            assert_eq!(pair[1].kind, TexTokenKind::Character('A', CatCode::Letter));
            assert_eq!(map.source_bytes(pair[0].origin.span), Some(bytes));
            assert_eq!(map.source_slice(pair[1].origin.span), Some("^^41"));
            assert_eq!(pair[0].origin.expansion, pair[1].origin.expansion);
        }
        let trace = |token: TexToken| {
            map.expansions
                .get(token.origin.expansion.unwrap() as usize)
                .unwrap()
        };
        assert_eq!(
            map.source_slice(trace(scanned[0]).call.span),
            Some(r"\twice")
        );
        assert_eq!(
            map.source_slice(trace(scanned[2]).call.span),
            Some(r"\pass")
        );
        assert_eq!(
            trace(scanned[2]).call.expansion,
            scanned[0].origin.expansion
        );
        for (token, source) in scanned[4..].iter().zip(["Z", "\r\n", "W", ""]) {
            assert_eq!(map.source_slice(token.origin.span), Some(source));
            assert_eq!(token.origin.expansion, None);
        }
    }
}

#[test]
fn frozen_register_replay_preserves_the_call_until_the_new_definition_runs() {
    let source = r"\def\f#1{#1}\toksdef\t=9 \t={\f{Q}}\edef\x{\the\t}\def\f#1{Z}\x";
    let mut engine = TexEngine::new(source);
    let scanned = tokens(&mut engine);
    let map = engine.source_map();
    assert_eq!(scanned.len(), 1);
    assert_eq!(
        scanned[0].kind,
        TexTokenKind::Character('Z', CatCode::Letter)
    );
    let expansion = map
        .expansions
        .get(scanned[0].origin.expansion.unwrap() as usize)
        .unwrap();
    assert_eq!(expansion.call.span.start, source.find(r"\f{Q}").unwrap());
    assert_eq!(
        expansion.definition.span.start,
        source.rfind(r"\f#1").unwrap()
    );
    let parent = map
        .expansions
        .get(expansion.call.expansion.unwrap() as usize)
        .unwrap();
    assert_eq!(parent.call.span.start, source.rfind(r"\x").unwrap());
}

#[test]
fn final_argument_token_checks_limits_with_its_macro_context() {
    for cancel in [false, true] {
        let source = r"\def\f#1{X#1}\f{^^41}";
        let mut engine = TexEngine::new(source);
        assert_eq!(
            engine.next().unwrap().unwrap().kind,
            TexTokenKind::Character('X', CatCode::Letter)
        );
        let before = engine.execution_token_count();
        if cancel {
            engine.set_cancellation_check(&|| true);
        } else {
            engine.set_execution_token_budget(before).unwrap();
        }
        let error = engine.next().unwrap_err();
        assert_eq!(engine.execution_token_count(), before + 1);
        assert_eq!(
            error.message,
            if cancel {
                "TeX execution cancelled"
            } else {
                "TeX token budget exceeded"
            }
        );
        assert_eq!(error.span.start, source.rfind(r"\f").unwrap());
        assert_eq!(
            engine.source_map().source_slice(error.notes[0].span),
            Some("^^41")
        );
    }
}

#[test]
fn an_outer_call_at_the_end_of_a_body_keeps_its_origin_during_recovery() {
    let source =
        r"\catcode123=1 \catcode125=2 \def\o{A}\def\emit{\o}\outer\def\o{B}\edef\x{\emit}\x\end";
    let mut strict = TexEngine::new_initialization(source);
    let error = strict.next().unwrap_err();
    assert!(
        error
            .message
            .contains(r"forbidden outer control sequence \o")
    );
    assert_eq!(error.span.start, source.rfind(r"\emit").unwrap());
    let original = source.find(r"\o}").unwrap();
    assert_eq!(error.notes[0].span.start, original);

    let mut recovering = TexEngine::new_initialization(source);
    recovering
        .enable_error_recovery(latech_core::TexInteractionMode::Nonstop)
        .unwrap();
    let scanned = tokens(&mut recovering);
    let map = recovering.source_map();
    assert_eq!(scanned.len(), 2);
    assert_eq!(
        scanned[0].kind,
        TexTokenKind::Character('B', CatCode::Letter)
    );
    assert_eq!(scanned[1].kind, TexTokenKind::Space);
    assert_eq!(scanned[1].origin.span, error.notes[0].span);
    let trace = |token: TexToken| {
        map.expansions
            .get(token.origin.expansion.unwrap() as usize)
            .unwrap()
    };
    assert_eq!(trace(scanned[0]).call.span, scanned[1].origin.span);
    assert_eq!(
        trace(scanned[1]).call.span.start,
        source.rfind(r"\x").unwrap()
    );
}

#[test]
fn interrupted_argument_replays_the_outer_command_with_its_original_call() {
    for command in [r"\o", "!"] {
        let source = format!(
            r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode33=13 \def\eat#1{{Z}}\def\emit{{\eat {command}}}\outer\def {command}{{B}}\emit W\end"
        );
        let mut engine = TexEngine::new_initialization(&source);
        engine
            .enable_error_recovery(latech_core::TexInteractionMode::Nonstop)
            .unwrap();
        let scanned = tokens(&mut engine);
        let map = engine.source_map();
        assert_eq!(scanned.len(), 2);
        assert_eq!(
            scanned[0].kind,
            TexTokenKind::Character('B', CatCode::Letter)
        );
        assert_eq!(
            scanned[1].kind,
            TexTokenKind::Character('W', CatCode::Letter)
        );
        assert_eq!(scanned[1].origin.expansion, None);
        let outer = map
            .expansions
            .get(scanned[0].origin.expansion.unwrap() as usize)
            .unwrap();
        assert_eq!(map.source_slice(outer.call.span), Some(command));
        assert_eq!(outer.call.span.start, source.find(command).unwrap());
        let parent = map
            .expansions
            .get(outer.call.expansion.unwrap() as usize)
            .unwrap();
        assert_eq!(parent.call.span.start, source.rfind(r"\emit").unwrap());
    }
}

#[test]
fn splitting_arguments_preserves_alias_origins_and_execution_cost() {
    let scan = |args: &str| {
        let source = format!(r"\def\f#1#2{{#1#2}}\let\alias=A\f{args}\relax K");
        let mut engine = TexEngine::new(&source);
        let scanned = tokens(&mut engine);
        let map = engine.source_map();
        let trace = scanned[0].origin.expansion.unwrap();
        let call = map.expansions.get(trace as usize).unwrap().call;
        assert_eq!(call.span.start, source.rfind(r"\f").unwrap());
        assert_eq!(
            scanned[0].origin.span.start,
            source.rfind(r"\alias").unwrap()
        );
        assert_eq!(scanned[1].origin.expansion, Some(trace));
        assert_eq!(map.source_slice(scanned[1].origin.span), Some("Z"));
        assert_eq!(scanned[2].origin.expansion, None);
        let kinds: Vec<_> = scanned.iter().map(|token| token.kind).collect();
        (kinds, engine.execution_token_count())
    };
    let split = scan(r"{\alias}{Z}");
    assert_eq!(split.0[0], TexTokenKind::Character('A', CatCode::Letter));
    assert_eq!(scan(r"{\alias Z}{}"), split);
    assert_eq!(scan(r"{}{\alias Z}"), split);
}
