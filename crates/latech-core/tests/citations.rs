use latech_core::{CitationSlotKind::*, Span, parse};

#[test]
fn citation_arguments_follow_notes_and_trivia_and_stop_at_their_own_group() {
    let source = "😀 \\citep* [see {x,y}][p. 7] % before\r\n { alpha_1, ,{x,y},β}\\nocite{*,tail}\\cite{open";
    let syntax = parse(source).citation_syntax(source);
    let slice = |span: Span| &source[span.start..span.end];
    let key = |name: &str| {
        let start = source.find(name).unwrap();
        Key(Span {
            start,
            end: start + name.len(),
        })
    };
    let calls = &syntax.citations;
    let arguments: Vec<_> = calls
        .iter()
        .map(|call| (slice(call.command), slice(call.argument), call.closed))
        .collect();
    assert_eq!(
        arguments,
        [
            ("\\citep", " alpha_1, ,{x,y},β", true),
            ("\\nocite", "*,tail", true),
            ("\\cite", "open", false),
        ]
    );
    let slots: Vec<_> = calls
        .iter()
        .flat_map(|call| &call.slots)
        .map(|slot| (slice(slot.span), slot.kind))
        .collect();
    assert_eq!(
        slots,
        [
            (" alpha_1", key("alpha_1")),
            (" ", Empty),
            ("{x,y}", Dynamic),
            ("β", key("β")),
            ("*", All),
            ("tail", key("tail")),
            ("open", key("open")),
        ]
    );
}
