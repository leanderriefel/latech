use latech_core::{CatCode, ShippedItem, TexEngine, TexTokenKind};
use std::fmt::Write;

fn execute(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    while let Some(token) = engine.next().expect("source execution") {
        assert!(
            matches!(
                token.kind,
                TexTokenKind::Space
                    | TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
            ) || matches!(token.kind, TexTokenKind::Control(id) if engine.name(id) == "par"),
            "unconsumed source token: {:?}",
            token.kind
        );
    }
    engine
}

#[test]
fn positions_match_independent_etex_dvi_golden() {
    let source = include_str!("../../../conformance/fixtures/shipout/layout.tex");
    let engine = execute(source);
    assert_eq!(engine.shipped_pages().len(), 1);
    let mut actual = String::new();
    for item in engine.shipped_pages()[0]
        .display_list()
        .expect("positioned list")
    {
        let origin = match item {
            ShippedItem::Rule {
                x_sp,
                y_sp,
                width_sp,
                height_sp,
                origin,
            } => {
                writeln!(actual, "rule\t{x_sp}\t{y_sp}\t{width_sp}\t{height_sp}").unwrap();
                origin
            }
            ShippedItem::Special {
                payload,
                x_sp,
                y_sp,
                origin,
            } => {
                writeln!(
                    actual,
                    "special\t{}\t{x_sp}\t{y_sp}",
                    std::str::from_utf8(&payload).unwrap()
                )
                .unwrap();
                origin
            }
            ShippedItem::PdfGraphics { .. } => {
                panic!("rule-only fixture unexpectedly changed PDF graphics state")
            }
            ShippedItem::Glyph { .. } => panic!("rule-only fixture unexpectedly painted a glyph"),
            ShippedItem::Image { .. } => panic!("rule-only fixture unexpectedly painted an image"),
            ShippedItem::Language { .. } => {
                panic!("rule-only fixture unexpectedly changed language")
            }
            ShippedItem::MathBoundary { .. } => {
                panic!("rule-only fixture unexpectedly entered math")
            }
        };
        assert!(engine.source_map().locate(origin.span).is_some());
    }
    assert_eq!(
        actual,
        include_str!("../../../conformance/fixtures/shipout/layout.expected.tsv")
    );
}

#[test]
fn each_display_list_retains_its_own_shipout_bytes() {
    let engine = execute(
        "\\catcode123=1 \\catcode125=2 \\setbox0=\\hbox{\\kern3pt\\special{\\noexpand\\relax}}\\escapechar=33 \\shipout\\copy0\\escapechar=63 \\shipout\\box0\\end",
    );
    assert_eq!(engine.shipped_pages().len(), 2);
    for (page, expected) in engine.shipped_pages().iter().zip(["!relax ", "?relax "]) {
        let items = page.display_list().unwrap();
        assert_eq!(items.len(), 1);
        let ShippedItem::Special {
            payload,
            x_sp,
            y_sp,
            ..
        } = &items[0]
        else {
            panic!("missing special")
        };
        assert_eq!(payload.as_ref(), expected.as_bytes());
        assert_eq!((*x_sp, *y_sp), (3 * 65536, 0));
    }
}

#[test]
fn output_material_precedes_the_selected_break_and_unread_contributions() {
    let engine = execute(
        r"\catcode123=1 \catcode125=2
\vsize=10pt \topskip=0pt \maxdepth=0pt
\output={\global\advance\count0 by1
  \count1=\outputpenalty \count2=\botmark\relax
  \shipout\box255
  \ifnum\count0<3 \hrule width9pt height1pt\fi}
\setbox0=\vbox{
  \mark{1}\hrule width1pt height10pt\penalty-99
  \mark{2}\hrule width2pt height7pt\penalty-10000
  \mark{3}\hrule width3pt height9pt\penalty-10000}
\unvbox0\penalty-10000\end",
    );
    let pages = engine.shipped_pages();
    assert_eq!(pages.len(), 3);
    for (page, (number, penalty, widths)) in pages.iter().zip([
        (1, -99, &[1][..]),
        (2, -10000, &[9, 2]),
        (3, -10000, &[9, 3]),
    ]) {
        assert_eq!(&page.counts[..3], &[number, penalty, number]);
        assert_eq!(page.height_sp, 10 * 65536);
        let items = page.display_list().unwrap();
        assert_eq!(items.len(), widths.len());
        for (item, width) in items.iter().zip(widths) {
            let ShippedItem::Rule { width_sp, .. } = item else {
                panic!("unexpected page item {item:?}");
            };
            assert_eq!(*width_sp, width * 65536);
        }
    }
}
