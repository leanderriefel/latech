use latech_core::{CatCode, TexEngine, TexFormat, TexTokenKind};

fn saved_format() -> TexFormat {
    let mut init = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\def\leaf{X}\def\save{\toks0={\leaf}}\save\dump",
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    init.capture_format().unwrap()
}

#[test]
fn restored_token_list_retains_its_call_site_per_invocation() {
    let format = saved_format();
    let bytes = format.to_bytes().unwrap();
    assert_eq!(format.to_bytes_with_limit(bytes.len()).unwrap(), bytes);
    assert!(format.to_bytes_with_limit(bytes.len() - 1).is_err());
    let restored = TexFormat::from_bytes(&bytes).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);

    for snapshot in [&format, &restored] {
        let mut job = snapshot
            .start_job(
                r"\the\toks0 \the\toks0 {\def\leaf{Y}\the\toks0 }\the\toks0 \end",
                "job.tex",
            )
            .unwrap();
        let mut origins = Vec::new();
        while let Some(token) = job.next().unwrap() {
            if matches!(token.kind, TexTokenKind::Character(_, CatCode::Letter)) {
                origins.push(token.origin);
            }
        }
        let map = job.source_map();
        assert_eq!(map.expansions.len(), 5);
        assert_eq!(origins.len(), 4);
        let first = map.expansions.get(1).unwrap();
        assert_eq!(first.call.expansion, Some(0));
        assert_eq!(job.name(first.name), "leaf");
        for (index, origin) in origins.iter().enumerate() {
            let id = index + 1;
            assert_eq!(origin.expansion, Some(id as u32));
            let trace = map.expansions.get(id).unwrap();
            assert_eq!(trace.call, first.call);
            assert_eq!(trace.name, first.name);
            if id == 3 {
                assert_ne!(trace.definition, first.definition);
                assert_ne!(origin.span, origins[0].span);
            } else {
                assert_eq!(trace.definition, first.definition);
                assert_eq!(origin.span, origins[0].span);
            }
        }
    }
}

#[test]
fn tail_recursion_keeps_each_parent_in_diagnostics() {
    let source = r"\def\walk#1{\ifx#1Z\errmessage{stop}\else\expandafter\walk\fi}\walk AABZ";
    let mut job = saved_format().start_job(source, "job.tex").unwrap();
    let error = job.next().unwrap_err();
    let map = job.source_map();
    assert_eq!(
        map.locate(error.span).unwrap().1.start,
        source.rfind(r"\walk").unwrap()
    );
    assert_eq!(map.expansions.len(), 5);
    let mut parent = None;
    for (id, trace) in map.expansions.iter().enumerate().skip(1) {
        assert_eq!(job.name(trace.name), "walk");
        assert_eq!(trace.call.expansion, parent);
        parent = Some(id as u32);
    }
    assert_eq!(
        error
            .notes
            .iter()
            .filter(|n| n.message == "while expanding macro \"walk\"")
            .count(),
        4
    );
}

#[test]
fn callback_and_deferred_special_keep_their_parent_after_shipout() {
    let source = r"\def\queue{\setbox0=\hbox{\special shipout{\leaf}}\afterassignment\leaf\count0=1 }\queue\shipout\copy0\shipout\box0\end";
    let mut job = saved_format().start_job(source, "job.tex").unwrap();
    let callback = job.next().unwrap().unwrap();
    assert!(matches!(callback.kind, TexTokenKind::Character('X', _)));
    assert_eq!(callback.origin.expansion, Some(2));
    assert!(job.next().unwrap().is_none());
    assert_eq!(job.shipped_pages().len(), 2);
    for page in job.shipped_pages() {
        let [special] = page.specials() else {
            panic!("expected one special")
        };
        assert_eq!(special.payload.as_ref(), b"X");
        assert_eq!(special.origin.expansion, Some(1));
    }
    let traces = &job.source_map().expansions;
    assert_eq!(traces.len(), 5);
    for trace in traces.iter().skip(2) {
        assert_eq!(job.name(trace.name), "leaf");
        assert_eq!(trace.call.expansion, Some(1));
    }
    assert_eq!(traces.get(3).unwrap().call, traces.get(4).unwrap().call);
}

#[test]
fn initialization_reuses_only_identical_call_and_definition_origins() {
    let source = r"\catcode123=1 \catcode125=2 \def\leaf{X}\def\call{\leaf}\toks0={\call}
\the\toks0 \the\toks0 \begingroup\def\leaf{Y}\the\toks0 \endgroup\the\toks0 \call\end";
    let mut engine = TexEngine::new_initialization(source);
    let mut origins = Vec::new();
    while let Some(token) = engine.next().unwrap() {
        if let TexTokenKind::Character(_, CatCode::Letter) = token.kind {
            origins.push(token.origin);
        }
    }
    assert_eq!(origins.len(), 5);
    assert_eq!(origins[0], origins[1]);
    assert_eq!(origins[0], origins[3]);
    let map = engine.source_map();
    let trace = |i: usize| {
        map.expansions
            .get(origins[i].expansion.unwrap() as usize)
            .unwrap()
    };
    assert_eq!(map.source_slice(origins[0].span), Some("X"));
    assert_eq!(map.source_slice(origins[2].span), Some("Y"));
    assert_eq!(trace(0).call, trace(2).call);
    assert_ne!(trace(0).definition, trace(2).definition);
    assert_eq!(trace(0).definition, trace(4).definition);
    assert_eq!(trace(0).call.span, trace(4).call.span);
    assert_ne!(trace(0).call.expansion, trace(4).call.expansion);
}

#[test]
fn wide_macro_origins_survive_format_replay_in_sibling_jobs() {
    let name = "a".repeat(300);
    let source = format!(
        r"\catcode123=1 \catcode125=2 \def\{name}{{X}}\def\call{{\{name}}}\toks0={{\call}}\edef\x{{\the\toks0}}\edef\y{{\x\x}}\dump"
    );
    let mut init = TexEngine::new_initialization(&source);
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    let bytes = init.capture_format().unwrap().to_bytes().unwrap();
    let format = TexFormat::from_bytes(&bytes).unwrap();
    let map = format.source_map();
    let spelling = format!(r"\{name}");
    for id in [2, 5] {
        let trace = map.expansions.get(id).unwrap();
        assert_eq!(trace.call.expansion, Some(id as u32 - 1));
        assert_eq!(trace.call.span.start, source.rfind(&spelling).unwrap());
        assert_eq!(trace.definition.span.start, source.find(&spelling).unwrap());
        for origin in [trace.call, trace.definition] {
            assert_eq!(map.source_slice(origin.span), Some(spelling.as_str()));
        }
    }

    for (input, letter, parent) in [
        (r"\the\toks0 \end", 'X', 7),
        (r"\def\call{Y}\the\toks0 \end", 'Y', 6),
        (r"\the\toks0 \end", 'X', 7),
    ] {
        let mut job = format.start_job(input, "job.tex").unwrap();
        let token = job.next().unwrap().unwrap();
        assert_eq!(token.kind, TexTokenKind::Character(letter, CatCode::Letter));
        assert_eq!(token.origin.expansion, Some(parent));
        assert!(job.next().unwrap().is_none());
    }
    assert_eq!(format.to_bytes().unwrap(), bytes);
}
