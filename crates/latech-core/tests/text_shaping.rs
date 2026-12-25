use latech_core::{MemoryFiles, ShippedItem, TexEngine};

fn shape(op: u8, text: &str) -> Vec<ShippedItem> {
    // At 10pt each glyph advances 5pt. AB makes C, CD extends C, and CB adds 2.5pt.
    let mut tfm: Vec<_> = [28_u16, 2, 65, 68, 2, 1, 1, 1, 3, 1, 0, 7]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    tfm.extend(
        [
            0_u32,
            10 << 20,
            0x01000100,
            0x01000000,
            0x01000101,
            0x01000000,
            0,
            1 << 19,
            0,
            0,
            0,
        ]
        .into_iter()
        .flat_map(u32::to_be_bytes),
    );
    tfm.extend([128, b'B', op, b'C']);
    tfm.extend([0, b'D', 0, b'C']);
    tfm.extend([128, b'B', 128, 0]);
    tfm.extend((1_u32 << 18).to_be_bytes());
    tfm.resize(28 * 4, 0);
    let mut files = MemoryFiles::new();
    files.insert_binary("pair.tfm", tfm).unwrap();
    files.insert("tail.tex", "BDD").unwrap();
    let source =
        format!(r"\catcode123=1 \catcode125=2 \font\f=pair \f \shipout\hbox{{{text}}}\end");
    let mut engine = TexEngine::initialization_with_provider(&source, "shape.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
    engine.shipped_pages()[0].display_list().unwrap()
}

#[test]
fn retained_operands_keep_their_sources_and_kern_positions() {
    for (op, painted, owned, last_x) in [
        (0, "C", "AB", 0),
        (1, "CB", "A", 15),
        (2, "AC", "B", 10),
        (3, "ACB", "", 25),
        (5, "CB", "A", 10),
        (6, "AC", "B", 10),
        (7, "ACB", "", 25),
        (11, "ACB", "", 20),
    ] {
        let items = shape(op, "AB");
        assert_eq!(items.len(), painted.len());
        for (i, (item, expected)) in items.iter().zip(painted.chars()).enumerate() {
            let ShippedItem::Glyph {
                character,
                components,
                x_sp,
                ..
            } = item
            else {
                panic!("unexpected item for operation {op}: {item:?}")
            };
            assert_eq!(*character, expected);
            if expected == 'C' {
                assert_eq!(
                    components
                        .as_ref()
                        .unwrap()
                        .iter()
                        .map(|g| g.character)
                        .collect::<String>(),
                    owned
                );
            } else {
                assert!(components.is_none());
            }
            let half_points = if i + 1 == items.len() {
                last_x
            } else {
                i as i64 * 10
            };
            assert_eq!(*x_sp, half_points * 32_768, "operation {op}");
        }
    }
}

#[test]
fn cascades_keep_cross_file_components_and_anchor_the_first_origin() {
    let items = shape(0, r"A\input tail.tex ");
    let [
        ShippedItem::Glyph {
            character: 'C',
            components: Some(parts),
            origin,
            ..
        },
    ] = items.as_slice()
    else {
        panic!("{items:?}")
    };
    assert_eq!(
        parts.iter().map(|g| g.character).collect::<String>(),
        "ABDD"
    );
    assert_eq!(origin.span, parts[0].origin.span);
    assert!(parts[1].origin.span.start > parts[0].origin.span.end);
    assert_eq!(parts[3].origin.span.start, parts[1].origin.span.start + 2);
}

#[test]
fn long_cascade_preserves_every_original_across_the_scratch_limit() {
    let source = format!("AB{}", "D".repeat(1024));
    let items = shape(0, &source);
    let [
        ShippedItem::Glyph {
            character: 'C',
            components: Some(parts),
            origin,
            ..
        },
    ] = items.as_slice()
    else {
        panic!("expected a single ligature");
    };
    assert_eq!(parts.len(), source.len());
    assert_eq!(origin.span.end - origin.span.start, source.len());
    for (offset, part) in parts.iter().enumerate() {
        assert_eq!(part.character, char::from(source.as_bytes()[offset]));
        assert_eq!(part.origin.span.start, origin.span.start + offset);
    }
}

#[test]
fn literal_text_runs_match_token_by_token_execution() {
    // Command tracing keeps every character on the ordinary main loop. The
    // two sources have equal lengths, so all origins must agree as well.
    let body = r"\catcode35=6 \def\m#1{AB#1 BA CBD}\toks0{AB  AB}\sfcode65=999 \sfcode66=3000 \xspaceskip=9pt
        AB  AB AzB CB\m{ABD CBD AB} \the\toks0 A\noboundary B CB% skipped AB
          CB AB{AB}CD \m{A}\m{} ABDDD AB
        ABDD ABDD A\input tail.tex \hyphenchar\f=66 AB AB AB \hyphenchar\f=-1 AB AB AB
        AB ABD\vrule AB CBCB AB";
    for op in [0, 1, 2, 3, 5, 6, 7, 11] {
        for list in [
            format!(r"\spaceskip=3pt plus1pt minus1pt {body}"),
            format!(
                r"\vbox{{\hsize=90pt \tolerance=10000 \parfillskip=0pt plus1fil
                  \spaceskip=3pt plus9pt minus1pt \noindent {body}\par
                  \noindent ABD \m{{CB}} AB AB\par}}"
            ),
        ] {
            let direct = shape(op, &format!(r"\tracingcommands=0 {list}"));
            let traced = shape(op, &format!(r"\tracingcommands=1 {list}"));
            assert!(direct.len() > 40, "operation {op}: {}", direct.len());
            assert_eq!(
                format!("{direct:?}"),
                format!("{traced:?}"),
                "operation {op}"
            );
        }
    }
}
