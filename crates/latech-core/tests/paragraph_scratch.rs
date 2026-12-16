use latech_core::{MemoryFiles, ShippedItem, TexEngine};

fn fonts() -> MemoryFiles {
    // At 10pt both glyphs advance 5pt. The sole ligature instruction turns AA into B.
    let mut tfm: Vec<_> = [23_u16, 2, 65, 66, 2, 1, 1, 1, 1, 0, 0, 7]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    tfm.extend(
        [
            0_u32,
            10 << 20,
            0x01000100,
            0x01000000,
            0,
            1 << 19,
            0,
            0,
            0,
            0x80410042,
        ]
        .into_iter()
        .flat_map(u32::to_be_bytes),
    );
    tfm.resize(23 * 4, 0);
    let mut files = MemoryFiles::new();
    files.insert_binary("pair.tfm", tfm).unwrap();
    files
}

const SETUP: &str = r"\catcode123=1 \catcode125=2 \font\face=pair \face ";

#[test]
fn successive_lines_preserve_ligature_origins_and_discretionary_fragments() {
    let source = format!(
        r"{SETUP}\shipout\vbox{{\hsize=10pt \rightskip=0pt plus1fil
        \noindent AA\penalty-10000\penalty-10000 A\par
        \noindent A\discretionary{{A}}{{B}}{{B}}B\par
        \noindent AA\par}}\end"
    );
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "lines.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    while let Some(token) = engine.next().unwrap() {
        assert!(engine.initialization_output_allowed(token.kind));
    }
    let mut painted = String::new();
    let mut ligatures = Vec::new();
    for item in engine.shipped_pages()[0].display_list().unwrap() {
        if let ShippedItem::Glyph {
            character,
            components,
            origin,
            advance_sp,
            ..
        } = item
        {
            painted.push(character);
            assert_eq!(advance_sp, 5 * 65536);
            if let Some(parts) = components {
                assert_eq!(engine.source_map().source_slice(origin.span), Some("AA"));
                assert_eq!(parts.len(), 2);
                for (offset, part) in parts.iter().enumerate() {
                    assert_eq!(part.character, 'A');
                    assert_eq!(part.origin.span.start, origin.span.start + offset);
                }
                ligatures.push(origin.span.start);
            }
        }
    }
    assert_eq!(painted, "BAAABBB");
    assert_eq!(
        ligatures,
        [source.find("AA").unwrap(), source.rfind("AA").unwrap()]
    );
    assert_eq!(engine.paragraph_statistics().lines, 6);
}

#[test]
fn a_long_word_still_stops_at_the_glyph_budget() {
    let source = format!(r"{SETUP}\shipout\hbox{{{}}}\end", "A".repeat(131_073));
    let mut files = fonts();
    let mut engine = TexEngine::initialization_with_provider(&source, "long.tex", &mut files);
    engine.enable_source_typesetting().unwrap();
    let error = loop {
        match engine.next() {
            Ok(Some(_)) => continue,
            Ok(None) => panic!("oversized word was accepted"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.message, "box word glyph budget exceeded");
    assert_eq!(error.span.start, source.rfind('A').unwrap());
}
