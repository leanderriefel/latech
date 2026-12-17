use super::form::ImportSources;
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
