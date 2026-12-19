use super::form::ImportSources;
use super::syntax::SourceRef;
use super::*;
use std::fmt::Write;

/// Objects 1 through N, where a body may carry an uncompressed stream.
struct Fixture(Vec<(String, Option<&'static [u8]>)>);

impl Fixture {
    /// Three pages reach one font, a transparent Form and a shared resource
    /// dictionary in different orders. Page 3 also points at a free object.
    fn pages() -> Self {
        let plain = |body: &str| (body.to_owned(), None);
        Self(vec![
            plain("<< /Type /Catalog /Pages 2 0 R >>"),
            plain(
                "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] /MediaBox [0 0 90 60]
                 /Resources 6 0 R >>",
            ),
            plain("<< /Type /Page /Parent 2 0 R /Contents 10 0 R /Group 9 0 R >>"),
            plain(
                "<< /Type /Page /Parent 2 0 R /Contents [10 0 R 10 0 R] /CropBox [5 5 80 50]
                 /Rotate 90 /Group << /S /Transparency /CS /DeviceRGB >> >>",
            ),
            plain(
                "<< /Type /Page /Parent 2 0 R /Contents 10 0 R /Resources << /XObject
                 << /X 8 0 R >> /Font 7 0 R /Properties << /Gone 99 0 R >> >> >>",
            ),
            plain("<< /Font << /A 7 0 R /B 7 0 R >> /XObject << /X 8 0 R >> >>"),
            plain("<< /Type /Font /Name /A#20b /Widths [1 2.50 -3 null true] /Note (x\\)y) >>"),
            (
                "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Group 9 0 R
                 /Resources << /Font << /A 7 0 R >> /XObject << /Self 8 0 R >> >> /Length 11 0 R >>"
                    .into(),
                Some(b"q 1 0 0 rg Q"),
            ),
            plain("<< /S /Transparency /I true /K false /CS /DeviceRGB >>"),
            ("<< /Length 5 >>".into(), Some(b"/X Do")),
            plain("12"),
        ])
    }

    fn body(&self, index: usize) -> Vec<u8> {
        let (head, stream) = &self.0[index];
        let mut body = head.clone().into_bytes();
        if let Some(stream) = stream {
            body.extend_from_slice(b"\nstream\n");
            body.extend_from_slice(stream);
            body.extend_from_slice(b"\nendstream");
        }
        body
    }

    fn classic(&self) -> Vec<u8> {
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let mut rows = "0000000000 65535 f \n".to_owned();
        for index in 0..self.0.len() {
            writeln!(rows, "{:010} 00000 n ", pdf.len()).unwrap();
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(&self.body(index));
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let (start, size) = (pdf.len(), self.0.len() + 1);
        pdf.extend_from_slice(
            format!(
                "xref\n0 {size}\n{rows}trailer\n<< /Size {size} /Root 1 0 R >>\n\
                 startxref\n{start}\n%%EOF\n"
            )
            .as_bytes(),
        );
        pdf
    }

    /// Plain bodies go into one object stream, indexed by an xref stream.
    fn packed(&self) -> Vec<u8> {
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let count = self.0.len();
        let [container, xref] = [count + 1, count + 2];
        let mut rows = vec![[0, 0, 0]; count + 3];
        let (mut header, mut members, mut packed) = (String::new(), Vec::new(), 0);
        let mut object = |number: usize, body: &[u8], rows: &mut Vec<[usize; 3]>| {
            rows[number] = [1, pdf.len(), 0];
            pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        };
        for index in 0..count {
            if self.0[index].1.is_some() {
                object(index + 1, &self.body(index), &mut rows);
            } else {
                write!(header, "{} {} ", index + 1, members.len()).unwrap();
                members.extend_from_slice(&self.body(index));
                members.push(b'\n');
                rows[index + 1] = [2, container, packed];
                packed += 1;
            }
        }
        let length = header.len() + members.len();
        let mut body = format!(
            "<< /Type /ObjStm /N {packed} /First {} /Length {length} >>\nstream\n{header}",
            header.len()
        )
        .into_bytes();
        body.extend_from_slice(&members);
        body.extend_from_slice(b"\nendstream");
        object(container, &body, &mut rows);
        let start = pdf.len();
        rows[xref] = [1, start, 0];
        pdf.extend_from_slice(
            format!(
                "{xref} 0 obj\n<< /Type /XRef /Size {} /W [1 3 1] /Root 1 0 R /Length {} >>\nstream\n",
                rows.len(),
                rows.len() * 5
            )
            .as_bytes(),
        );
        for [kind, field, index] in rows {
            pdf.push(kind as u8);
            pdf.extend_from_slice(&(field as u32).to_be_bytes()[1..]);
            pdf.push(index as u8);
        }
        pdf.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF\n").as_bytes(),
        );
        pdf
    }
}

fn request(number: u32, interpolate: Option<bool>) -> PageRequest {
    PageRequest {
        number: NonZeroU32::new(number).unwrap(),
        page_box: PageBox::Crop,
        attributes: ImageAttributes {
            interpolate,
            transparency: false,
        },
    }
}

fn encoded(image: &PdfPageImage) -> Vec<String> {
    let destinations: Vec<_> = (0..image.objects().len() as u32).map(|n| n + 20).collect();
    image
        .objects()
        .map(|object| {
            let mut body = Vec::new();
            let stream = match object.encode(&destinations, &mut body).unwrap() {
                EncodedBody::Plain => b"",
                EncodedBody::Stream(bytes) => bytes,
            };
            [body.as_slice(), b"|", stream]
                .concat()
                .escape_ascii()
                .to_string()
        })
        .collect()
}

type Outcome = (Result<Vec<String>, String>, [usize; 4]);

/// Import pages from one input. Without sharing, every page converts its
/// whole closure, which is the reference for output, errors and charges.
fn import(bytes: &[u8], order: &[PageRequest], retained: usize, share: bool) -> Vec<Outcome> {
    let mut budget = Budget::default();
    let mut input = match PdfInput::read(bytes.into(), &mut budget) {
        Ok(input) => Rc::new(input),
        Err(error) => return vec![(Err(error.to_string()), budget.checkpoint())],
    };
    budget.retained = budget.retained.max(retained);
    order
        .iter()
        .map(|&request| {
            if !share {
                Rc::make_mut(&mut input).imports = ImportSources::default();
            }
            let image = input.page(request, &mut budget);
            (
                image
                    .map(|image| encoded(&image))
                    .map_err(|e| e.to_string()),
                budget.checkpoint(),
            )
        })
        .collect()
}

#[test]
fn pages_sharing_objects_match_independent_imports() {
    let order = [
        request(1, None),
        request(2, None),
        request(3, None),
        request(2, Some(true)),
        request(1, Some(false)),
        request(1, None),
    ];
    let fixture = Fixture::pages();
    let [classic, packed] = [fixture.classic(), fixture.packed()].map(|bytes| {
        import(&bytes, &order, 0, true)
            .into_iter()
            .unzip::<_, _, Vec<_>, Vec<_>>()
    });
    assert_eq!(classic.0, packed.0);
    assert_eq!(
        classic.0[0].as_ref().unwrap(),
        &[
            " /BBox [0 0 90 60] /FormType 1 /Group 21 0 R /Resources 22 0 R \
             /Subtype /Form /Type /XObject|/X Do",
            "<< /CS /DeviceRGB /I true /K false /S /Transparency >>\\n|",
            "<< /Font << /A 23 0 R /B 23 0 R >> /XObject << /X 24 0 R >> >>\\n|",
            "<< /Name /A#20b /Note <782979> /Type /Font /Widths [1 2.50 -3 null true] >>\\n|",
            " /BBox [0 0 9 9] /Group 21 0 R /Resources << /Font << /A 23 0 R >> \
             /XObject << /Self 24 0 R >> >> /Subtype /Form /Type /XObject|q 1 0 0 rg Q",
        ]
    );
    let missing = classic.0[2].as_ref().unwrap_err();
    assert!(
        missing.contains("PDF object 99 0: missing or free PDF object"),
        "{missing}"
    );
    for bytes in [fixture.classic(), fixture.packed()] {
        assert_eq!(
            import(&bytes, &order, 0, true),
            import(&bytes, &order, 0, false)
        );
    }
}

#[test]
fn shared_imports_exhaust_the_budget_at_the_same_charge() {
    let order = [request(1, None), request(2, None), request(1, Some(true))];
    let bytes = Fixture::pages().packed();
    let mut failures = 0;
    for remaining in (0..12_000).step_by(8) {
        let start = MAX_JOB_STRUCTURE_BYTES - remaining;
        let shared = import(&bytes, &order, start, true);
        assert_eq!(shared, import(&bytes, &order, start, false), "{remaining}");
        failures += shared.iter().filter(|(image, _)| image.is_err()).count();
    }
    assert!((100..4400).contains(&failures), "{failures}");
}

#[test]
fn forked_inputs_number_new_objects_independently() {
    let bytes = Fixture::pages().classic();
    let mut budget = Budget::default();
    let mut input = Rc::new(PdfInput::read(bytes.as_slice().into(), &mut budget).unwrap());
    let first = input.page(request(1, None), &mut budget).unwrap();
    let mut fork = Rc::clone(&input);
    let left = input.page(request(2, None), &mut budget).unwrap();
    let right = fork.page(request(2, None), &mut budget).unwrap();
    assert_eq!(encoded(&left), encoded(&right));
    let keys = |image: &PdfPageImage| -> Vec<_> {
        image
            .objects()
            .map(|object| object.source_identity())
            .collect()
    };
    assert!(keys(&left) == keys(&right));
    let shared = keys(&left).into_iter().flatten();
    assert_eq!(
        shared
            .filter(|key| keys(&first).contains(&Some(*key)))
            .count(),
        4
    );
}

/// Objects 1 to 3 form a catalog and one page, object 4 holds its contents.
/// `rows` writes the xref sections from the offsets of objects 1 to 4.
fn with_index(contents: &str, rows: impl Fn(&[usize]) -> String) -> Vec<u8> {
    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>",
        contents,
    ]
    .into_iter()
    .enumerate()
    {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    pdf.extend_from_slice(rows(&offsets).as_bytes());
    pdf
}

fn first_error(bytes: &[u8]) -> Option<String> {
    import(bytes, &[request(1, None)], 0, true)[0]
        .0
        .clone()
        .err()
}

#[test]
fn xref_rows_resolve_in_any_order_and_reject_repeats() {
    let row = |offset: usize| format!("{offset:010} 00000 n \n");
    let finish = |start: usize, rows: String| {
        format!("{rows}trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n")
    };
    let stream = "<< /Length 1 >>\nstream\nn\nendstream";
    let start = with_index(stream, |_| String::new()).len();
    let unordered = with_index(stream, |at| {
        let rows = format!(
            "xref\n3 2\n{}{}1 1\n{}2 1\n{}",
            row(at[2]),
            row(at[3]),
            row(at[0]),
            row(at[1])
        );
        finish(start, rows)
    });
    assert_eq!(first_error(&unordered), None);
    for (rows, number) in [("3 2", 4), ("1 1", 3)] {
        let repeated = with_index(stream, |at| {
            let [a, b, c, d] = [at[0], at[1], at[2], at[3]].map(row);
            let rows = if number == 4 {
                format!("xref\n{rows}\n{c}{d}4 1\n{d}")
            } else {
                format!("xref\n4 1\n{d}3 1\n{c}{rows}\n{a}2 2\n{b}{c}")
            };
            finish(start, rows)
        });
        assert_eq!(
            first_error(&repeated).unwrap(),
            format!("duplicate PDF xref entry for object {number}")
        );
    }
}

#[test]
fn newest_revision_wins_for_each_object() {
    let old = "<< /Length 3 >>\nstream\nold\nendstream";
    let mut pdf = with_index(old, |at| {
        let rows: String = at.iter().map(|at| format!("{at:010} 00000 n \n")).collect();
        format!("xref\n1 4\n{rows}trailer\n<< /Size 5 /Root 1 0 R >>\n")
    });
    let first = with_index(old, |_| String::new()).len();
    pdf.extend_from_slice(format!("startxref\n{first}\n%%EOF\n").as_bytes());
    let object = pdf.len();
    pdf.extend_from_slice(b"4 0 obj\n<< /Length 3 >>\nstream\nnew\nendstream\nendobj\n");
    let second = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n4 1\n{object:010} 00000 n \ntrailer\n\
             << /Size 5 /Root 1 0 R /Prev {first} >>\nstartxref\n{second}\n%%EOF\n"
        )
        .as_bytes(),
    );
    let images = import(&pdf, &[request(1, None)], 0, true);
    assert!(images[0].0.as_ref().unwrap()[0].ends_with("|new"));
}

#[test]
fn object_stream_headers_report_the_first_malformed_member() {
    let repeated = "duplicate PDF object stream number or unordered member offset";
    for (header, expected) in [
        ("1 0 2 5 2 99 ", "member offset out of range"),
        ("1 0 1 5 x 9 ", repeated),
        ("1 0 2 5 1 9 ", repeated),
        ("1 0 2 9 3 5 ", repeated),
        ("1 1 2 5 3 9 ", repeated),
        ("1 0 2 5 3 9 4 ", "extra bytes in PDF object stream header"),
    ] {
        let mut pdf = b"%PDF-1.5\n4 0 obj\n".to_vec();
        pdf.extend_from_slice(
            format!(
                "<< /Type /ObjStm /N 3 /First {} /Length {} >>\nstream\n{header}null null null \
                 \nendstream\nendobj\n",
                header.len(),
                header.len() + 15
            )
            .as_bytes(),
        );
        let start = pdf.len();
        pdf.extend_from_slice(
            b"5 0 obj\n<< /Type /XRef /Size 6 /W [1 1 1] /Root 1 0 R /Length 18 >>\nstream\n",
        );
        for row in [[0; 3], [2, 4, 0], [2, 4, 1], [2, 4, 2], [1, 9, 0]] {
            pdf.extend_from_slice(&row);
        }
        pdf.extend_from_slice(&[1, start as u8, 0]);
        pdf.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF\n").as_bytes(),
        );
        let error = first_error(&pdf).unwrap();
        assert!(error.contains(expected), "{header:?}: {error}");
    }
}

#[test]
fn contents_validated_alone_can_still_be_joined() {
    let data = crate::deflate::encode_zlib_level(b"0 0 9 9 re f", 6);
    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut rows = String::new();
    let contents = [
        format!(
            "<< /Filter /FlateDecode /Length {} >>\nstream\n",
            data.len()
        )
        .as_bytes(),
        &data,
        b"\nendstream",
    ]
    .concat();
    for (index, body) in [
        b"<< /Type /Catalog /Pages 2 0 R >>".as_slice(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 9 9] >>",
        b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
        b"<< /Type /Page /Parent 2 0 R /Contents [5 0 R 5 0 R] >>",
        &contents,
    ]
    .into_iter()
    .enumerate()
    {
        writeln!(rows, "{:010} 00000 n ", pdf.len()).unwrap();
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let start = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n1 5\n{rows}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n")
            .as_bytes(),
    );
    for order in [[1, 2], [2, 1]] {
        let images = import(&pdf, &order.map(|page| request(page, None)), 0, true);
        let joined = order.iter().position(|&page| page == 2).unwrap();
        assert!(images[joined].0.as_ref().unwrap()[0].ends_with("|0 0 9 9 re f\\n0 0 9 9 re f"));
        assert_eq!(images[1].1[2], 12, "one decoded copy is charged");
    }
}

#[test]
fn numbers_references_and_names_keep_their_boundaries() {
    let parse = |text: &str| {
        let mut syntax = Syntax::new(text.as_bytes(), 0);
        syntax
            .value(&mut Budget::default())
            .map(|value| (value, syntax.offset))
    };
    let reference = |number, generation| Value::Ref(SourceRef { number, generation });
    for (text, value, end) in [
        ("-9223372036854775808", Value::Integer(i64::MIN), 20),
        ("+9223372036854775807]", Value::Integer(i64::MAX), 20),
        ("-0", Value::Integer(0), 2),
        ("12 0 R", reference(12, 0), 6),
        ("12 % note\n 65535 R>>", reference(12, 65535), 18),
        ("12 0 RG", Value::Integer(12), 2),
        ("12 0", Value::Integer(12), 2),
        ("12 R", Value::Integer(12), 2),
        ("+.5", Value::Real(b"+.5".as_slice().into()), 3),
        ("7.", Value::Real(b"7.".as_slice().into()), 2),
        ("/", Value::Name(b"".as_slice().into()), 1),
        ("/A#42/C", Value::Name(b"AB".as_slice().into()), 5),
        ("/Plain(x)", Value::Name(b"Plain".as_slice().into()), 6),
    ] {
        assert_eq!(parse(text), Ok((value, end)), "{text}");
    }
    let zeros = format!("{}1", "0".repeat(127));
    assert_eq!(parse(&zeros), Ok((Value::Integer(1), 128)));
    for (text, error) in [
        ("9223372036854775808", "PDF integer out of range at byte 19"),
        (
            "-9223372036854775809",
            "PDF integer out of range at byte 20",
        ),
        (
            "99999999999999999999999",
            "PDF integer out of range at byte 23",
        ),
        (
            "0 0 R",
            "PDF reference object number out of range at byte 5",
        ),
        (
            "+1 0 R",
            "PDF reference object number out of range at byte 6",
        ),
        (
            "1 65536 R",
            "PDF reference generation out of range at byte 9",
        ),
        ("1.2.3", "expected a PDF value at byte 5"),
        ("1-", "expected a PDF value at byte 2"),
        ("--1", "expected a PDF value at byte 3"),
        (".", "expected a PDF value at byte 1"),
        ("", "expected a PDF value at byte 0"),
        ("/A#4", "truncated PDF name escape at byte 3"),
        ("/A#00", "invalid PDF name escape at byte 3"),
    ] {
        assert_eq!(parse(text), Err(error.to_owned()), "{text}");
    }
    assert!(parse(&format!("/{}", "n".repeat(4096))).is_ok());
    assert_eq!(
        parse(&format!("/{}", "n".repeat(4097))),
        Err("PDF name exceeds 4096 bytes at byte 4098".into())
    );
    assert_eq!(
        parse(&format!("0{zeros}")),
        Err("PDF number exceeds 128 bytes at byte 129".into())
    );
}

#[test]
fn name_charges_stop_at_the_exhausted_byte() {
    for (remaining, left) in [(size_of::<Value>() + 4, 0), (size_of::<Value>() + 5, 0)] {
        let mut budget = Budget {
            retained: MAX_JOB_STRUCTURE_BYTES - remaining,
            ..Budget::default()
        };
        let result = Syntax::new(b"/Names", 0).value(&mut budget);
        assert_eq!(result.is_ok(), remaining == size_of::<Value>() + 5);
        assert_eq!(MAX_JOB_STRUCTURE_BYTES - budget.retained, left);
    }
}

#[test]
fn annotation_dictionaries_parse_ordered_entries_and_actions() {
    use super::annotations::{PdfAnnotation, PdfAnnotationAction};
    let mut budget = Budget::default();
    let annotation = PdfAnnotation::parse(
        b"/Type /Annot /Subtype /Widget /F 4 /A << /S /ResetForm /Flags 1 >> /AA << /U << /S /JavaScript /JS (x) >> >>",
        9,
        &mut budget,
        None,
    )
    .unwrap();
    assert_eq!(annotation.source_id, 9);
    assert_eq!(annotation.subtype.as_ref(), b"Widget");
    assert!(annotation.entries.contains(b"Type"));
    assert!(annotation.entries.contains(b"Subtype"));
    assert!(!annotation.entries.contains(b"A"));
    assert!(!annotation.entries.contains(b"AA"));
    assert!(annotation.entries.contains(b"F"));
    match &annotation.action {
        Some(PdfAnnotationAction::Direct(action)) => match &action.target {
            crate::pdf_input::links::PdfLinkTarget::ResetForm(reset) => {
                assert_eq!(reset.fields, Vec::<u32>::new());
                assert_eq!(reset.flags, Some(1));
            }
            _ => panic!("expected a ResetForm annotation action"),
        },
        _ => panic!("expected a direct annotation action"),
    }
    assert_eq!(annotation.additional_actions.len(), 1);
    assert_eq!(annotation.additional_actions[0].event.as_ref(), b"U");
    let indirect =
        PdfAnnotation::parse(b"/Subtype /Link /A 7 0 R", 3, &mut Budget::default(), None).unwrap();
    assert!(matches!(
        indirect.action,
        Some(PdfAnnotationAction::Object(7))
    ));

    for (dictionary, expected) in [
        (b"/Contents (x)".as_slice(), "requires /Subtype"),
        (b"/Type /Widget /Subtype /Text", "/Type requires /Annot"),
        (
            b"/Subtype /Text /Rect [0 0 1]",
            "PDF annotation /Rect requires an array of four numbers",
        ),
        (
            b"/Subtype /Text /Rect [0 0 1 (x)]",
            "PDF annotation /Rect requires an array of four numbers",
        ),
        (b"/Subtype /Text /Subtype /", "non-empty /Subtype name"),
        (b"/Subtype /Text /A 1 1 R", "requires generation zero"),
        (
            b"/Subtype /Text /AA << /Bogus << /S /ResetForm >> >>",
            "/AA event /Bogus",
        ),
        (
            b"/Subtype /Text /A << /S /ResetForm /Fields [(x)] >>",
            "/Fields entries require indirect field references",
        ),
        (
            b"/Subtype /Text /A << /S /ResetForm /Flags 2 >>",
            "/Flags requires 0 or 1",
        ),
    ] {
        let mut budget = Budget::default();
        let error = PdfAnnotation::parse(dictionary, 1, &mut budget, None).unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }

    let error = PdfAnnotation::parse(
        b"/Subtype /Text /AA << /D << /S /ResetForm >> /D << /S /ResetForm >> >>",
        1,
        &mut Budget::default(),
        None,
    )
    .unwrap_err();
    assert!(error.contains("duplicate PDF dictionary key"), "{error}");
}

#[test]
fn annotation_dictionaries_preserve_explicit_rect_and_duplicate_entries() {
    use super::annotations::PdfAnnotation;
    let annotation = PdfAnnotation::parse(
        b"/Subtype /Text /Rect [1 2 30 40] /Contents (a) /Contents (b) /X 1 /X 2 /Subtype /Square /A << /S /URI /URI (https://a.example/) >> /A << /S /ResetForm /Flags 1 >> /AA << /U << /S /ResetForm >> >> /AA << /D << /S /JavaScript /JS (x) >> >>",
        1,
        &mut Budget::default(),
        None,
    )
    .unwrap();
    assert_eq!(annotation.subtype.as_ref(), b"Square");
    assert_eq!(annotation.actions.len(), 2);
    assert!(matches!(
        annotation.actions[0].clone(),
        super::annotations::PdfAnnotationAction::Direct(action)
            if matches!(action.target, crate::pdf_input::links::PdfLinkTarget::Uri(_))
    ));
    assert!(matches!(
        annotation.action,
        Some(super::annotations::PdfAnnotationAction::Direct(action))
            if matches!(action.target, crate::pdf_input::links::PdfLinkTarget::ResetForm(_))
    ));
    assert_eq!(annotation.additional_action_groups.len(), 2);
    assert_eq!(annotation.additional_actions.len(), 2);
    assert_eq!(annotation.additional_actions[0].event.as_ref(), b"U");
    assert_eq!(annotation.additional_actions[1].event.as_ref(), b"D");
    let encoded = annotation.entries.encode(Ok).unwrap();
    let text = String::from_utf8(encoded).unwrap();
    assert!(
        text.starts_with(
            " /Subtype /Text /Rect [1 2 30 40] /Contents <61> /Contents <62> /X 1 /X 2 /Subtype /Square"
        ),
        "{text}"
    );
    assert!(!text.contains(" /A "), "{text}");
    assert!(!text.contains(" /AA "), "{text}");

    let empty = PdfAnnotation::parse(b"/Subtype /Text", 1, &mut Budget::default(), None)
        .unwrap()
        .entries
        .encode(Ok)
        .unwrap();
    assert_eq!(String::from_utf8(empty).unwrap(), " /Subtype /Text");
}

#[test]
fn outline_se_attributes_parse_structure_element_references() {
    use super::links::{PdfOutlineTarget, outline};
    use crate::PdfOutlineStructureElement;
    let target = || PdfOutlineTarget::Named(b"dest".to_vec().into());
    let parsed = outline(
        b"/F 2 /C [0.1 0.2 0.3] /SE 17 0 R",
        target(),
        None,
        None,
        Vec::new(),
        0,
        b"SE outline",
        &mut Budget::default(),
    )
    .unwrap();
    assert!(matches!(
        parsed.structure_element,
        Some(PdfOutlineStructureElement::Reference(17))
    ));
    assert_eq!(parsed.flags, Some(2));
    assert_eq!(parsed.color, Some([0.1, 0.2, 0.3]));

    let direct = outline(
        b"/SE << /K [3 0 R] /P 1 0 R /S /Sect /T (Section) /Type /StructElem >>",
        target(),
        None,
        None,
        Vec::new(),
        0,
        b"Direct SE outline",
        &mut Budget::default(),
    )
    .unwrap();
    let Some(PdfOutlineStructureElement::Direct(entries)) = direct.structure_element else {
        panic!("expected direct /SE dictionary");
    };
    assert!(entries.contains(b"Type"));
    assert!(entries.contains(b"S"));
    assert_eq!(entries.indirect_reference(b"P"), Some(1));
    assert_eq!(
        String::from_utf8(entries.encode(Ok).unwrap()).unwrap(),
        " /K [3 0 R] /P 1 0 R /S /Sect /T <53656374696F6E> /Type /StructElem"
    );

    for (attributes, expected) in [
        (
            b"/SE (not a reference)".as_slice(),
            "PDF outline /SE requires an indirect reference or direct dictionary",
        ),
        (
            b"/SE << /Type /Page /S /Document /P 1 0 R >>",
            "PDF outline /SE dictionary requires /Type /StructElem",
        ),
        (
            b"/SE << /Type /StructElem >>",
            "PDF outline /SE dictionary requires a nonempty /S role name",
        ),
        (
            b"/SE << /Type /StructElem /S () /P 1 0 R >>",
            "PDF outline /SE dictionary requires a nonempty /S role name",
        ),
        (
            b"/SE << /Type /StructElem /S /Document >>",
            "PDF outline /SE dictionary requires a /P reference",
        ),
        (
            b"/SE << /Type /StructElem /S /Document /P (parent) >>",
            "PDF outline /SE dictionary requires a /P reference",
        ),
        (
            b"/SE << /Type /StructElem /S /Document /P 1 1 R >>",
            "PDF outline /SE dictionary /P reference requires generation zero",
        ),
        (
            b"/SE << /K 2 1 R /P 1 0 R /S /Document /Type /StructElem >>",
            "PDF object reference 2 1 R requires generation zero",
        ),
        (
            b"/SE 17 1 R",
            "PDF outline /SE reference requires generation zero",
        ),
        (b"/SE 17 0 R /SE 18 0 R", "duplicate PDF dictionary key"),
        (b"/SE 0 0 R", "PDF reference object number out of range"),
    ] {
        let error = outline(
            attributes,
            target(),
            None,
            None,
            Vec::new(),
            0,
            b"SE outline",
            &mut Budget::default(),
        )
        .unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(attributes)
        );
    }
}

#[test]
fn submit_form_actions_parse_url_filespecs_fields_flags_and_next() {
    use super::links::{PdfLinkTarget, PdfSubmitFormFile};
    let mut budget = Budget::default();
    let action = super::links::action_dictionary(
        b"<< /Type /Action /S /SubmitForm /F << /Type /Filespec /FS /URL /F (https://example.com/submit) >> /Fields [12 0 R] /Flags 514 /Next << /S /ResetForm >> >>",
        &mut budget,
    )
    .unwrap();
    let PdfLinkTarget::SubmitForm(submit) = action.target else {
        panic!("expected SubmitForm action");
    };
    match submit.file {
        PdfSubmitFormFile::Direct(url) => {
            assert_eq!(url.as_ref(), b"https://example.com/submit");
        }
        _ => panic!("expected direct URL file specification"),
    }
    assert_eq!(submit.fields, vec![12]);
    assert_eq!(submit.flags, Some(514));
    assert_eq!(action.next.len(), 1);

    let action =
        super::links::action_dictionary(b"<< /S /SubmitForm /F 7 0 R >>", &mut budget).unwrap();
    let PdfLinkTarget::SubmitForm(submit) = action.target else {
        panic!("expected SubmitForm action");
    };
    assert!(matches!(submit.file, PdfSubmitFormFile::Object(7)));
    assert!(submit.fields.is_empty());
    assert_eq!(submit.flags, None);

    for (dictionary, expected) in [
        (
            b"<< /S /SubmitForm >>".as_slice(),
            "PDF SubmitForm action requires a URL file specification dictionary or indirect reference /F",
        ),
        (
            b"<< /S /SubmitForm /F (https://example.com) >>",
            "PDF SubmitForm action /F requires a URL file specification dictionary or indirect reference",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL >> >>",
            "PDF SubmitForm /F URL file specification requires a non-empty string /F",
        ),
        (
            b"<< /S /SubmitForm /F << /F (x) >> >>",
            "PDF SubmitForm /F file specification requires /FS /URL",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F () >> >>",
            "PDF SubmitForm /F URL file specification requires a non-empty string /F",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) /Type /Wrong >> >>",
            "PDF SubmitForm /F URL file specification /Type requires /Filespec",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) /Bogus 1 >> >>",
            "unsupported or invalid PDF SubmitForm /F URL file specification entry /Bogus",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) >> /Flags -1 >>",
            "PDF SubmitForm action /Flags requires a nonnegative 32-bit integer",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) >> /Flags 4294967296 >>",
            "PDF SubmitForm action /Flags requires a nonnegative 32-bit integer",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [] >>",
            "PDF SubmitForm action /Fields requires an array of 1..=1024 field references",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [(x)] >>",
            "PDF SubmitForm action /Fields entries require indirect field references",
        ),
        (
            b"<< /S /SubmitForm /F << /FS /URL /F (x) >> /Fields [1 1 R] >>",
            "PDF SubmitForm action /Fields reference requires generation zero",
        ),
        (
            b"<< /S /SubmitForm /F 1 1 R >>",
            "PDF SubmitForm action /F reference requires generation zero",
        ),
    ] {
        let error =
            super::links::action_dictionary(dictionary, &mut Budget::default()).unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }
}

#[test]
fn direct_open_action_accepts_non_goto_action_dictionaries() {
    let origin = crate::Origin {
        span: crate::Span { start: 0, end: 0 },
        expansion: None,
    };
    let parse = |action: &[u8]| -> Result<catalog::PdfCatalog, String> {
        let mut text = b"/OpenAction ".to_vec();
        text.extend_from_slice(action);
        let mut catalog = catalog::PdfCatalog::default();
        catalog.append(&text, origin, &mut Budget::default())?;
        Ok(catalog)
    };

    let uri = parse(
        b"<< /Type /Action /S /URI /URI (https://example.org/open) /IsMap true /Next [<< /S /Named /N /Find >> << /S /Launch /F (readme.txt) /NewWindow true >>] >>",
    )
    .unwrap();
    let Some(catalog::OpenAction::Action {
        has_type: true,
        action,
    }) = uri.open_action
    else {
        panic!("expected a direct URI opening action");
    };
    assert!(matches!(
        &action.target,
        crate::PdfLinkTarget::Uri(uri)
            if uri.uri.as_ref() == b"https://example.org/open" && uri.is_map
    ));
    let [
        crate::PdfActionStep::Inline(find),
        crate::PdfActionStep::Inline(launch),
    ] = action.next.as_slice()
    else {
        panic!("expected two inline /Next actions");
    };
    assert!(matches!(
        find.target,
        crate::PdfLinkTarget::Viewer(crate::PdfViewerAction::Find)
    ));
    assert!(matches!(
        &launch.target,
        crate::PdfLinkTarget::Launch(launch) if launch.new_window == Some(true)
    ));

    let launch = parse(
        b"<< /S /Launch /F (readme.txt) /NewWindow true /Win << /F (readme.txt) /P (-open) /O /Print >> >>",
    )
    .unwrap();
    let Some(catalog::OpenAction::Action {
        has_type: false,
        action,
    }) = launch.open_action
    else {
        panic!("expected a direct Launch opening action");
    };
    let crate::PdfLinkTarget::Launch(launch) = action.target else {
        panic!("expected a Launch target");
    };
    assert!(matches!(
        &launch.file,
        crate::PdfRemoteFile::Direct(file) if file.as_ref() == b"readme.txt"
    ));
    let win = launch.win.expect("Launch /Win");
    assert_eq!(win.parameter.as_deref(), Some(b"-open".as_slice()));
    assert_eq!(win.operation, Some(crate::PdfLaunchOperation::Print));

    let remote = parse(b"<< /S /GoToR /F (other.pdf) /D [0 /Fit] /NewWindow false >>").unwrap();
    let Some(catalog::OpenAction::Action { action, .. }) = remote.open_action else {
        panic!("expected a direct GoToR opening action");
    };
    assert!(matches!(
        &action.target,
        crate::PdfLinkTarget::GoToRemote(remote)
            if remote.new_window == Some(false)
                && matches!(&remote.file, crate::PdfRemoteFile::Direct(file) if file.as_ref() == b"other.pdf")
                && matches!(&remote.destination, crate::PdfRemoteDestination::Page { index: 0, view } if view.encoded() == b"/Fit")
    ));

    let named = parse(b"<< /S /Named /N /GoForward >>").unwrap();
    assert!(matches!(
        named.open_action,
        Some(catalog::OpenAction::Action { action, .. })
            if matches!(action.target, crate::PdfLinkTarget::Viewer(crate::PdfViewerAction::GoForward))
    ));

    let javascript = parse(b"<< /S /JavaScript /JS 7 0 R >>").unwrap();
    assert!(matches!(
        javascript.open_action,
        Some(catalog::OpenAction::Action { action, .. })
            if matches!(&action.target, crate::PdfLinkTarget::JavaScript(action) if matches!(&action.script, crate::PdfJavaScriptSource::Object(7)))
    ));

    let ocg =
        parse(b"<< /S /SetOCGState /State [/ON 5 0 R /Toggle 6 0 R] /PreserveRB false >>").unwrap();
    assert!(matches!(
        ocg.open_action,
        Some(catalog::OpenAction::Action { action, .. })
            if matches!(&action.target, crate::PdfLinkTarget::SetOcgState(action)
                if action.preserve_rb == Some(false)
                    && action.changes.len() == 2
                    && action.changes[0].groups == [5]
                    && action.changes[1].groups == [6])
    ));

    let reset = parse(b"<< /S /ResetForm /Fields [12 0 R] /Flags 1 >>").unwrap();
    assert!(matches!(
        reset.open_action,
        Some(catalog::OpenAction::Action { action, .. })
            if matches!(&action.target, crate::PdfLinkTarget::ResetForm(action)
                if action.fields == [12] && action.flags == Some(1))
    ));

    let submit = parse(
        b"<< /S /SubmitForm /F << /Type /Filespec /FS /URL /F (https://example.com/submit) >> /Fields [12 0 R] /Flags 256 >>",
    )
    .unwrap();
    assert!(matches!(
        submit.open_action,
        Some(catalog::OpenAction::Action { action, .. })
            if matches!(&action.target, crate::PdfLinkTarget::SubmitForm(action)
                if matches!(&action.file, crate::PdfSubmitFormFile::Direct(url) if url.as_ref() == b"https://example.com/submit")
                    && action.fields == [12]
                    && action.flags == Some(256))
    ));

    for (dictionary, expected) in [
        (
            b"<< /S /Sound /Sound (bell) >>".as_slice(),
            "PDF catalog /OpenAction: unsupported PDF link action",
        ),
        (
            b"<< /S /URI /URI (ftp://example.org) >>",
            "PDF catalog /OpenAction: PDF link URI must be an ASCII http, https, or mailto URI",
        ),
        (
            b"<< /Type /Annot /S /URI /URI (https://example.org) >>",
            "PDF catalog /OpenAction: PDF link action /Type requires /Action",
        ),
        (
            b"<< /S /ResetForm /Fields [(x)] >>",
            "/Fields entries require indirect field references",
        ),
        (
            b"<< /S /SetOCGState /State [/ON] >>",
            "sequence requires at least one OCG reference",
        ),
        (
            b"<< /S /SubmitForm /F (https://example.com) >>",
            "requires a URL file specification dictionary or indirect reference",
        ),
    ] {
        let Err(error) = parse(dictionary) else {
            panic!(
                "expected an error for {}",
                String::from_utf8_lossy(dictionary)
            );
        };
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }
}

#[test]
fn ocg_usage_and_ocmd_visibility_report_requirements() {
    use super::objects::PdfObject;
    let valid = PdfObject::parse(
        b"<< /Type /OCG /Name (Layer) /Usage <<
            /View << /ViewState /ON >>
            /Print << /PrintState /OFF /Subtype /Watermark >>
            /Export << /ExportState /ON >>
            /Zoom << /min 0.25 /max 4 >>
            /Language << /Lang (en-US) /Preferred /OFF >>
            /User << /Type /Ind /Name [(Alice) (Bob)] >>
            /PageElement << /Subtype /FG >>
            /CreatorInfo << /Creator (Example) /Subtype /Artwork /Vendor (Acme) >>
        >> >>",
    )
    .unwrap();
    assert!(valid.ocg().is_ok());
    assert_eq!(valid.minimum_version(), None);
    assert_eq!(
        PdfObject::parse(b"<< /Type /OCMD /VE [/And 1 0 R] >>")
            .unwrap()
            .minimum_version(),
        Some(crate::PdfVersion::V1_6)
    );
    assert_eq!(
        PdfObject::parse(b"<< /Type /OCMD /P /AllOn /OCGs [1 0 R] >>")
            .unwrap()
            .minimum_version(),
        None
    );
    assert_eq!(
        super::objects::validate_inline_oc_dictionary_version(
            b"<< /Type /OCMD /VE [/Not << /Type /OCG /Name (A) >>] >>"
        )
        .unwrap(),
        Some(crate::PdfVersion::V1_6)
    );

    for (body, expected) in [
        (
            b"<< /Type /OCG /Name (A) /Usage 1 >>".as_slice(),
            "/Usage requires a dictionary",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /Bogus << >> >> >>",
            "unsupported or invalid PDF OCG object /Usage entry /Bogus",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /View << /ViewState /Maybe >> >> >>",
            "/Usage /View /ViewState requires /ON or /OFF",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /View << >> >> >>",
            "/Usage /View requires /ViewState",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /Print << /Subtype () >> >> >>",
            "/Usage /Print /Subtype requires a nonempty name",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /Export << >> >> >>",
            "/Usage /Export requires /ExportState",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /Zoom << /min 2 /max 1 >> >> >>",
            "/Usage /Zoom requires /min less than or equal to /max",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /Language << /Lang () >> >> >>",
            "/Usage /Language /Lang requires a nonempty string",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /User << /Type /Bogus /Name (A) >> >> >>",
            "/Usage /User /Type requires /Ind, /Ttl or /Org",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /PageElement << /Subtype /Bad >> >> >>",
            "/Usage /PageElement /Subtype requires /HF, /FG, /BG or /L",
        ),
        (
            b"<< /Type /OCG /Name (A) /Usage << /CreatorInfo << /Creator (App) >> >> >>",
            "/Usage /CreatorInfo requires /Subtype",
        ),
    ] {
        let parsed = PdfObject::parse(body).unwrap();
        let error = parsed.ocg().unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn acro_form_extended_entries_parse_quadding_flags_and_indirect_resource_categories() {
    let origin = crate::Origin {
        span: crate::Span { start: 0, end: 0 },
        expansion: None,
    };
    let parse = |dictionary: &[u8]| -> Result<catalog::PdfCatalog, String> {
        let mut text = b"/AcroForm ".to_vec();
        text.extend_from_slice(dictionary);
        let mut catalog = catalog::PdfCatalog::default();
        catalog.append(&text, origin, &mut Budget::default())?;
        Ok(catalog)
    };

    let catalog = parse(
        b"<< /Fields [12 0 R] /SigFlags 3 /Q 2
            /DR << /ExtGState 20 0 R /Font 21 0 R /ProcSet [/PDF /Text] >> >>",
    )
    .unwrap();
    let Some(catalog::PdfAcroFormSource::Direct(form)) = catalog.acro_form else {
        panic!("expected a direct AcroForm");
    };
    assert_eq!(form.sig_flags, Some(3));
    assert_eq!(form.quadding, Some(2));
    let resources = form.default_resources.as_ref().expect("default resources");
    assert_eq!(resources.indirect_reference(b"ExtGState"), Some(20));
    assert_eq!(resources.indirect_reference(b"Font"), Some(21));
    assert_eq!(resources.indirect_reference(b"ProcSet"), None);

    for (dictionary, expected) in [
        (
            b"<< /Fields [12 0 R] /SigFlags 4 >>".as_slice(),
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            b"<< /Fields [12 0 R] /SigFlags -1 >>",
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            b"<< /Fields [12 0 R] /SigFlags (active) >>",
            "PDF AcroForm /SigFlags requires an integer 0..=3",
        ),
        (
            b"<< /Fields [12 0 R] /Q 3 >>",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            b"<< /Fields [12 0 R] /Q -1 >>",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            b"<< /Fields [12 0 R] /Q (right) >>",
            "PDF AcroForm /Q requires 0, 1 or 2",
        ),
        (
            b"<< /Fields [12 0 R] /DR << /Font 21 1 R >> >>",
            "PDF AcroForm /DR /Font reference requires generation zero",
        ),
        (
            b"<< /Fields [12 0 R] /DR << /Font 0 0 R >> >>",
            "PDF reference object number out of range",
        ),
        (
            b"<< /Fields [12 0 R] /DR << /Font true >> >>",
            "PDF AcroForm /DR /Font requires a dictionary or indirect reference",
        ),
        (
            b"<< /Fields [12 0 R] /DR << /Font << /Helv (bad) >> >> >>",
            "PDF AcroForm /DR /Font entry /Helv requires a name, dictionary, array or indirect reference",
        ),
    ] {
        let error = match parse(dictionary) {
            Ok(_) => panic!(
                "expected an error for {}",
                String::from_utf8_lossy(dictionary)
            ),
            Err(error) => error,
        };
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }
}

#[test]
fn acro_form_hierarchy_and_xfa_parse_bounded_definitions() {
    use super::objects::{PdfAcroFormXfaObject, PdfObject};
    let origin = crate::Origin {
        span: crate::Span { start: 0, end: 0 },
        expansion: None,
    };
    let parse = |dictionary: &[u8]| -> Result<catalog::PdfCatalog, String> {
        let mut text = b"/AcroForm ".to_vec();
        text.extend_from_slice(dictionary);
        let mut catalog = catalog::PdfCatalog::default();
        catalog.append(&text, origin, &mut Budget::default())?;
        Ok(catalog)
    };

    let catalog = parse(
        b"<< /Fields [12 0 R 13 0 R] /CO [13 0 R]
            /XFA [ (preamble) 20 0 R (template) 21 0 R ] >>",
    )
    .unwrap();
    assert_eq!(catalog.minimum_version(), crate::PdfVersion::V1_5);
    let Some(catalog::PdfAcroFormSource::Direct(form)) = catalog.acro_form else {
        panic!("expected a direct AcroForm");
    };
    assert!(matches!(
        &form.fields,
        catalog::PdfAcroFormFields::Direct(fields) if fields == &[12, 13]
    ));
    assert!(matches!(
        &form.calculation_order,
        Some(catalog::PdfAcroFormFields::Direct(order)) if order == &[13]
    ));
    let Some(catalog::PdfAcroFormXfa::Packets(packets)) = &form.xfa else {
        panic!("expected direct XFA packets");
    };
    assert_eq!(packets.len(), 2);
    assert_eq!(packets[0].name.as_ref(), b"preamble");
    assert_eq!(packets[0].stream, 20);
    assert_eq!(packets[1].name.as_ref(), b"template");
    assert_eq!(packets[1].stream, 21);

    let catalog = parse(b"<< /Fields [12 0 R] /XFA 20 0 R >>").unwrap();
    assert_eq!(catalog.minimum_version(), crate::PdfVersion::V1_5);
    let Some(catalog::PdfAcroFormSource::Direct(form)) = catalog.acro_form else {
        panic!("expected a direct AcroForm");
    };
    assert!(matches!(
        form.xfa,
        Some(catalog::PdfAcroFormXfa::Object(20))
    ));

    let field =
        PdfObject::parse(b"<< /T (group) /FT /Tx /Parent 12 0 R /Kids [13 0 R 14 0 R] >>").unwrap();
    let field = field.acro_form_field().unwrap();
    assert_eq!(field.partial_name.as_deref(), Some(b"group".as_slice()));
    assert_eq!(field.field_type.as_deref(), Some(b"Tx".as_slice()));
    assert_eq!(field.parent, Some(12));
    assert_eq!(field.kids, [13, 14]);
    assert!(
        PdfObject::parse(b"<< /T (leaf) /FT /Btn >>")
            .unwrap()
            .acro_form_field()
            .unwrap()
            .kids
            .is_empty()
    );

    let xfa = PdfObject::parse(b"<< /Length 6 >>\nstream\n<xdp/>\nendstream").unwrap();
    assert!(matches!(
        xfa.acro_form_xfa().unwrap(),
        PdfAcroFormXfaObject::Stream
    ));
    let packets = PdfObject::parse(b"[ (template) 21 0 R (datasets) 22 0 R ]").unwrap();
    assert!(matches!(
        packets.acro_form_xfa().unwrap(),
        PdfAcroFormXfaObject::Packets(streams) if streams == [21, 22]
    ));
    assert_eq!(
        PdfObject::parse(b"<< /Fields [12 0 R] /XFA 20 0 R >>")
            .unwrap()
            .version_requirement(),
        Some((crate::PdfVersion::V1_5, "PDF AcroForm /XFA"))
    );

    for (dictionary, expected) in [
        (
            b"<< /Fields [12 0 R] /XFA () >>".as_slice(),
            "PDF AcroForm /XFA requires a stream reference or an array of name/stream pairs",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [] >>",
            "PDF AcroForm /XFA requires 1..=64 name/stream pairs",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ (template) ] >>",
            "PDF AcroForm /XFA requires 1..=64 name/stream pairs",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ /template 20 0 R ] >>",
            "PDF AcroForm /XFA packet names require strings",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ () 20 0 R ] >>",
            "PDF AcroForm /XFA packet names must contain 1..=255 bytes without NUL",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ (template) 20 0 R (template) 21 0 R ] >>",
            "PDF AcroForm /XFA repeats packet name \"template\"",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ (template) 20 ] >>",
            "PDF AcroForm /XFA packet streams require indirect references",
        ),
        (
            b"<< /Fields [12 0 R] /XFA [ (template) 20 1 R ] >>",
            "PDF AcroForm /XFA packet reference requires generation zero",
        ),
        (
            b"<< /Fields [12 0 R] /XFA 20 1 R >>",
            "PDF AcroForm /XFA reference requires generation zero",
        ),
    ] {
        let error = parse(dictionary)
            .err()
            .expect("expected malformed AcroForm XFA");
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }

    for (body, expected) in [
        (
            b"42".as_slice(),
            "PDF AcroForm field object requires a dictionary",
        ),
        (
            b"<< /Type /Annot /Subtype /Widget /T (x) >>",
            "PDF AcroForm field /Type /Annot requires an emitted widget annotation",
        ),
        (
            b"<< /Type /Font /T (x) >>",
            "PDF AcroForm field object must not contain /Type",
        ),
        (
            b"<< /T () /FT /Tx >>",
            "PDF AcroForm field /T requires a nonempty string",
        ),
        (
            b"<< /T 1 /FT /Tx >>",
            "PDF AcroForm field /T requires a string",
        ),
        (
            b"<< /T (x) /FT /Bad >>",
            "PDF AcroForm field /FT requires /Btn, /Tx, /Ch or /Sig",
        ),
        (
            b"<< /T (x) /FT 1 >>",
            "PDF AcroForm field /FT requires a name",
        ),
        (
            b"<< /T (x) /FT /Tx /Kids 1 >>",
            "PDF AcroForm field /Kids requires an array",
        ),
        (
            b"<< /T (x) /FT /Tx /Kids [] >>",
            "PDF AcroForm field /Kids requires 1..=4096 references",
        ),
        (
            b"<< /T (x) /FT /Tx /Kids [(x)] >>",
            "PDF AcroForm field /Kids entries require indirect references",
        ),
        (
            b"<< /T (x) /FT /Tx /Kids [13 0 R 13 0 R] >>",
            "PDF AcroForm field /Kids repeats reference 13 0 R",
        ),
        (
            b"<< /Custom (x) >>",
            "PDF AcroForm field dictionary requires /T, /FT or /Kids",
        ),
    ] {
        let parsed = PdfObject::parse(body).unwrap();
        let error = parsed.acro_form_field().unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(body)
        );
    }

    for (body, expected) in [
        (
            b"<< /Type /Metadata >>".as_slice(),
            "PDF AcroForm /XFA object requires a stream or an array of name/stream pairs",
        ),
        (
            b"[ (template) 20 0 R (template) 21 0 R ]",
            "PDF AcroForm /XFA object repeats packet name \"template\"",
        ),
    ] {
        let parsed = PdfObject::parse(body).unwrap();
        let error = parsed.acro_form_xfa().unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(body)
        );
    }
    assert!(matches!(
        PdfObject::parse(b"<< /Length 0 >>\nstream\n\nendstream")
            .unwrap()
            .acro_form_xfa()
            .unwrap(),
        PdfAcroFormXfaObject::Stream
    ));
}

#[test]
fn thread_actions_parse_and_validate_bounded_dictionaries() {
    use super::links::PdfLinkTarget;
    use super::threads::PdfThreadDestination;

    let mut budget = Budget::default();
    let action =
        super::links::action_dictionary(b"<< /Type /Action /S /Thread /D (alpha) >>", &mut budget)
            .unwrap();
    let PdfLinkTarget::Thread(thread) = action.target else {
        panic!("expected a Thread action");
    };
    assert!(matches!(
        thread.destination,
        PdfThreadDestination::Named(ref name) if name.as_ref() == b"alpha"
    ));
    assert!(thread.file.is_none());
    assert!(action.next.is_empty());

    let action = super::links::action_dictionary(
        b"<< /S /Thread /D (alpha) /F 7 0 R /Next [<< /S /Thread /D (beta) /F (other.pdf) >>] >>",
        &mut budget,
    )
    .unwrap();
    let PdfLinkTarget::Thread(thread) = action.target else {
        panic!("expected a Thread action");
    };
    assert!(matches!(
        thread.destination,
        PdfThreadDestination::Named(ref name) if name.as_ref() == b"alpha"
    ));
    assert!(matches!(
        thread.file,
        Some(super::links::PdfRemoteFile::Object(7))
    ));
    assert_eq!(action.next.len(), 1);
    let crate::PdfActionStep::Inline(next) = &action.next[0] else {
        panic!("expected inline chained action");
    };
    let PdfLinkTarget::Thread(next) = &next.target else {
        panic!("expected chained Thread action");
    };
    assert!(matches!(
        next.destination,
        PdfThreadDestination::Named(ref name) if name.as_ref() == b"beta"
    ));
    assert!(matches!(
        next.file,
        Some(super::links::PdfRemoteFile::Direct(ref file)) if file.as_ref() == b"other.pdf"
    ));

    let action =
        super::links::action_dictionary(b"<< /S /Thread /D 7 0 R /B 9 0 R >>", &mut budget)
            .unwrap();
    let PdfLinkTarget::Thread(thread) = action.target else {
        panic!("expected an indirect Thread action");
    };
    assert!(matches!(
        thread.destination,
        PdfThreadDestination::Object(7)
    ));
    assert_eq!(thread.bead, Some(9));

    let action =
        super::links::action_dictionary(b"<< /S /Thread /F (remote.pdf) /D 12 >>", &mut budget)
            .unwrap();
    let PdfLinkTarget::Thread(thread) = action.target else {
        panic!("expected a remote numeric Thread action");
    };
    assert!(matches!(
        thread.destination,
        PdfThreadDestination::Numeric(12)
    ));
    assert!(matches!(
        thread.file,
        Some(super::links::PdfRemoteFile::Direct(ref file)) if file.as_ref() == b"remote.pdf"
    ));

    for (dictionary, expected) in [
        (
            b"<< /S /Thread >>".as_slice(),
            "PDF Thread action requires /D",
        ),
        (
            b"<< /S /Thread /D () >>",
            "PDF Thread action /D requires a non-empty string",
        ),
        (
            b"<< /S /Thread /D 0 /F (remote.pdf) >>",
            "PDF Thread action /D numeric identifier must be in 1..=268435455",
        ),
        (
            b"<< /S /Thread /D 268435456 /F (remote.pdf) >>",
            "PDF Thread action /D numeric identifier must be in 1..=268435455",
        ),
        (
            b"<< /S /Thread /D 7 >>",
            "PDF Thread action /D requires a non-empty string or indirect thread reference",
        ),
        (
            b"<< /S /Thread /D 7 0 R /F (remote.pdf) >>",
            "PDF Thread action /F cannot use an indirect local thread reference",
        ),
        (
            b"<< /S /Thread /D (alpha) /F () >>",
            "PDF Thread action /F requires a non-empty file string",
        ),
        (
            b"<< /S /Thread /D (alpha) /F 7 1 R >>",
            "PDF Thread action /F reference requires generation zero",
        ),
        (
            b"<< /S /Thread /D (alpha) /B (bead) >>",
            "PDF Thread action /B requires an indirect bead reference",
        ),
        (
            b"<< /S /Thread /D (alpha) /B 7 1 R >>",
            "PDF Thread action /B reference requires generation zero",
        ),
        (
            b"<< /S /Thread /D (alpha) /Bogus 1 >>",
            "unsupported or invalid PDF Thread action dictionary entry /Bogus",
        ),
        (
            b"<< /S /Thread /D (alpha) /D (beta) >>",
            "duplicate PDF dictionary key",
        ),
    ] {
        let error =
            super::links::action_dictionary(dictionary, &mut Budget::default()).unwrap_err();
        assert!(
            error.contains(expected),
            "{:?}: {error}",
            String::from_utf8_lossy(dictionary)
        );
    }
}

#[test]
fn start_view_constructor_validates_and_encodes_operands() {
    let view = crate::pdf_catalog::StartView::from_pdf_view("Fit", &[]).unwrap();
    assert_eq!(view.encoded(), b"/Fit");
    let view = crate::pdf_catalog::StartView::from_pdf_view("XYZ", &[Some(10.0), Some(20.5), None])
        .unwrap();
    assert_eq!(view.encoded(), b"/XYZ 10 20.5 null");
    let view = crate::pdf_catalog::StartView::from_pdf_view("FitH", &[Some(50.0)]).unwrap();
    assert_eq!(view.encoded(), b"/FitH 50");
    let view = crate::pdf_catalog::StartView::from_pdf_view(
        "FitR",
        &[Some(1.0), Some(2.0), Some(3.0), Some(4.0)],
    )
    .unwrap();
    assert_eq!(view.encoded(), b"/FitR 1 2 3 4");
    let view =
        crate::pdf_catalog::StartView::from_pdf_view("XYZ", &[None, None, Some(0.0)]).unwrap();
    assert_eq!(view.encoded(), b"/XYZ null null 0");

    let invalid: &[(&str, &[Option<f64>], &str)] = &[
        ("Bogus", &[], "unsupported PDF opening view /Bogus"),
        (
            "FitH",
            &[],
            "PDF opening view has the wrong number of operands",
        ),
        (
            "FitR",
            &[Some(1.0), Some(2.0), Some(3.0), None],
            "invalid PDF opening view coordinate or zoom",
        ),
        (
            "XYZ",
            &[Some(1.0), Some(2.0), Some(-1.0)],
            "invalid PDF opening view coordinate or zoom",
        ),
    ];
    for (kind, operands, expected) in invalid {
        let error = crate::pdf_catalog::StartView::from_pdf_view(kind, operands).unwrap_err();
        assert!(error.contains(expected), "{kind} {operands:?}: {error}");
    }
}
