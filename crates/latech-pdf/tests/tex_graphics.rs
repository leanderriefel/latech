use latech_core::{
    CompileError, PdfDeviceColor, PdfGraphicsOperation, PdfLinkTarget, PdfLiteralOp, ShippedItem,
    ShippedPage, ShippedPdfMark, TexEngine, TexInputMode,
};
use latech_pdf::render_source;

fn ship(body: &str) -> Result<Vec<ShippedPage>, CompileError> {
    let source = format!(r"\catcode123=1 \catcode125=2 \pdfoutput=1 {body}\end");
    let mut engine = TexEngine::new_initialization(&source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    while engine.next()?.is_some() {}
    Ok(engine.take_shipped_pages())
}

#[test]
fn literal_matrix_rounding_and_state_survive_shipout() {
    let pages = ship(r"\shipout\hbox{
        \pdfcolorstack0 push{.1 .2 .3 rg /Opacity gs}
        \pdfliteral direct{q +1. -.0 .25 0.0000000000001 999999999999999 -1.234567890123456 cm 0 0 m 1 1 l S Q}
        \pdfcolorstack0 pop
        \pdfdest name{here} fit
        \pdfstartlink attr{/Border [0 0 1]} goto name{here}\vrule width3pt height2pt\pdfendlink
    }").unwrap();
    let items = pages[0].display_list().unwrap();
    let graphics: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            ShippedItem::PdfGraphics { operation, .. } => Some(operation),
            _ => None,
        })
        .collect();
    let [
        PdfGraphicsOperation::Color(paint),
        PdfGraphicsOperation::Literal(literal),
        PdfGraphicsOperation::Color(restored),
    ] = graphics.as_slice()
    else {
        panic!("unexpected graphics operations: {graphics:?}");
    };
    assert_eq!(paint.fill, Some(PdfDeviceColor::Rgb([0.1, 0.2, 0.3])));
    assert!(paint.graphics_states().eq([b"Opacity".as_slice()]));
    let mut matrix = None;
    literal
        .visit(|op| {
            if let PdfLiteralOp::Matrix(m) = op {
                matrix = Some(m.map(f64::to_bits));
            }
            Ok(())
        })
        .unwrap();
    let expected = [
        1.0,
        -0.0,
        0.25,
        1e-13,
        999999999999999.0,
        -1.234567890123456,
    ];
    assert_eq!(matrix, Some(expected.map(f64::to_bits)));
    assert_eq!(restored.fill, Some(PdfDeviceColor::Gray(0.0)));
    assert_eq!(restored.graphics_states().count(), 0);
    let [
        ShippedPdfMark::Destination { name, .. },
        ShippedPdfMark::Link { link, rect_sp, .. },
    ] = pages[0].pdf_marks()
    else {
        panic!("expected a destination followed by a link")
    };
    assert_eq!(name.as_ref(), b"here");
    assert!(matches!(&link.target, PdfLinkTarget::GoTo(target) if target == name));
    assert_eq!(link.border, Some([0., 0., 1.]));
    assert_eq!(rect_sp[2] - rect_sp[0], 3 * 65536);
}

#[test]
fn invalid_literal_numbers_and_excessive_operands_fail_at_shipout() {
    for number in [
        "+",
        "-.",
        ".",
        "1.2.3",
        "1e2",
        "++1",
        &"9".repeat(39),
        &"0".repeat(65),
    ] {
        let body = format!(r"\shipout\hbox{{\pdfliteral{{{number} 0 m}}}}");
        let Err(error) = ship(&body) else {
            panic!("accepted {number}")
        };
        assert!(
            error.message.contains("invalid or out-of-range"),
            "{number}"
        );
    }
    let body = format!(
        r"\shipout\hbox{{\pdfliteral{{[{}] 0 d}}}}",
        "1 ".repeat(257)
    );
    let Err(error) = ship(&body) else {
        panic!("accepted 257 dash lengths")
    };
    assert!(error.message.contains("dash array"));
}

#[test]
fn special_expansion_and_native_rejection_preserve_the_payload() {
    let pages = ship(
        r"\def\size{612bp}\setbox0=\hbox{\special{papersize=\size,792bp}
        \special shipout{papersize=\size,792bp}}\def\size{wrong}\shipout\box0",
    )
    .unwrap();
    let specials = pages[0].specials();
    assert_eq!(specials[0].payload.as_ref(), b"papersize=612bp,792bp");
    assert_eq!(specials[1].payload.as_ref(), b"papersize=wrong,792bp");
    let error = render_source(&pages, &[], Default::default()).unwrap_err();
    assert!(error.contains("paper dimension"), "{error}");
    let pages = ship(r"\shipout\hbox{\special{driver:\noexpand\relax}}").unwrap();
    let error = render_source(&pages, &[], Default::default()).unwrap_err();
    assert!(
        error.contains(r"unsupported source-page special on page 1: driver:\\relax "),
        "{error}"
    );
}

#[test]
fn special_byte_limit_counts_the_printed_control_name_and_escape() {
    let name = "a".repeat(254);
    let controls = format!(r"\noexpand\{name} ").repeat(4096);
    let exact = format!(r"\shipout\hbox{{\special{{{controls}}}}}");
    let pages = ship(&exact).unwrap();
    let payload = &pages[0].specials()[0].payload;
    assert_eq!(payload.len(), 1024 * 1024);
    assert_eq!(&payload[..256], format!("\\{name} ").as_bytes());

    let oversized = format!(r"\shipout\hbox{{\special{{{controls}x}}}}");
    let Err(error) = ship(&oversized) else {
        panic!("accepted an oversized special")
    };
    assert!(error.message.contains("special payload budget exceeded"));
}
