use latech_core::{
    CompileError, PdfDestinationView, PdfDeviceColor, PdfGraphicsOperation, PdfLinkTarget,
    PdfLiteralOp, ShippedItem, ShippedPage, ShippedPdfMark, TexEngine, TexInputMode,
};
use latech_pdf::render_source;

fn ship_source(source: &str) -> Result<Vec<ShippedPage>, CompileError> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    while engine.next()?.is_some() {}
    Ok(engine.take_shipped_pages())
}

fn ship(body: &str) -> Result<Vec<ShippedPage>, CompileError> {
    let source = format!(r"\catcode123=1 \catcode125=2 \pdfoutput=1 {body}\end");
    ship_source(&source)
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
fn fitr_destination_views_resolve_reference_geometry_and_pages() {
    let source = include_str!("../../../conformance/fixtures/shipout/fitr.tex");
    let pages = ship_source(source).unwrap();
    assert_eq!(pages.len(), 4);
    for (page, name) in pages
        .iter()
        .zip(["explicit", "running", "partial", "vertical"])
    {
        let marks: Vec<_> = page
            .pdf_marks()
            .iter()
            .filter_map(|mark| match mark {
                ShippedPdfMark::Destination {
                    name,
                    point_sp,
                    view,
                    ..
                } => Some((name, *point_sp, view)),
                ShippedPdfMark::NumericDestination { .. } | ShippedPdfMark::Link { .. } => None,
            })
            .collect();
        assert_eq!(marks.len(), 1, "page {name} should have one destination");
        let (actual_name, _point_sp, view) = marks[0];
        assert_eq!(actual_name.as_ref(), name.as_bytes());
        assert!(matches!(view, PdfDestinationView::FitR { .. }));
    }
}

#[test]
fn fitr_destination_pdf_matches_reference_pdftex_rectangles() {
    let source = include_str!("../../../conformance/fixtures/shipout/fitr.tex");
    let pages = ship_source(source).unwrap();
    let pdf = render_source(&pages, &[], Default::default()).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    let names = pdf
        .find("/Names [")
        .map(|offset| &pdf[offset + "/Names [".len()..])
        .expect("source PDF should contain named destinations");
    let mut actual = std::collections::BTreeMap::new();
    let mut rest = names;
    loop {
        let trimmed = rest.trim_start();
        if trimmed.starts_with(']') {
            break;
        }
        let hex = trimmed
            .strip_prefix('<')
            .expect("destination name should be a hex string");
        let end = hex.find('>').expect("unterminated destination name");
        let name = decode_hex(&hex[..end]);
        rest = &hex[end + 1..];
        let start = rest.find('[').expect("destination entry array");
        let end = rest[start..]
            .find(']')
            .expect("unterminated destination entry");
        let entry = &rest[start + 1..start + end];
        rest = &rest[start + end + 1..];
        let fields: Vec<_> = entry.split_whitespace().collect();
        assert_eq!(fields.len(), 8, "unexpected destination entry: {entry}");
        assert_eq!(&fields[1..4], ["0", "R", "/FitR"]);
        let values = fields[4..]
            .iter()
            .map(|value| value.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert!(actual.insert(name, values).is_none());
    }
    let expected = include_str!("../../../conformance/fixtures/shipout/fitr.expected.tsv");
    let mut expected = expected
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next().unwrap().to_owned();
            let values = fields
                .map(|value| value.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            (name, values)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(actual.len(), expected.len());
    while let Some((name, values)) = expected.pop_first() {
        let actual_values = actual.remove(&name).expect("missing reference destination");
        assert_eq!(actual_values.len(), 4);
        for (actual, expected) in actual_values.iter().zip(&values) {
            assert!(
                (actual - expected).abs() <= 0.0011,
                "{name}: {actual_values:?} differs from reference {values:?}"
            );
        }
    }
    assert!(actual.is_empty());
}

fn decode_hex(hex: &str) -> String {
    assert_eq!(hex.len() % 2, 0);
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect::<Vec<_>>();
    String::from_utf8(bytes).unwrap()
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
