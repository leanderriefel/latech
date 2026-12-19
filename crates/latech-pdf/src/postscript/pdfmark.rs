use super::{Draw, Value, Vm, number};
use crate::{
    MAX_PAGE_POINTS,
    pdfmark::{
        Destination, DocumentView, Link, LinkTarget, NamedAnnotation, OpenAction, Outline,
        OutlineStructureElement, PageMode, PdfMark, SourcePdfMarks, View,
        structure::AttachmentInputs,
    },
};
use std::collections::BTreeMap;

mod structure;

#[derive(Default)]
pub(super) struct PdfMarkOutput {
    page_index: Option<usize>,
    pending: SourcePdfMarks,
    attachment_inputs: AttachmentInputs,
}

impl Vm {
    pub(crate) fn enable_pdf_marks(&mut self, attachment_inputs: AttachmentInputs) {
        self.pdf_marks = Some(PdfMarkOutput {
            attachment_inputs,
            ..PdfMarkOutput::default()
        });
    }

    pub(crate) fn set_pdf_mark_page(&mut self, page_index: Option<usize>) {
        self.pdf_marks
            .as_mut()
            .expect("native dvips enables pdfmark")
            .page_index = page_index;
    }

    pub(super) fn pdf_mark_page_active(&self) -> bool {
        self.pdf_marks
            .as_ref()
            .is_some_and(|output| output.page_index.is_some())
    }

    pub(crate) fn take_pdf_marks(&mut self) -> SourcePdfMarks {
        std::mem::take(
            &mut self
                .pdf_marks
                .as_mut()
                .expect("native dvips enables pdfmark")
                .pending,
        )
    }

    pub(super) fn pdfmark(&mut self) -> Result<(), String> {
        let output = self
            .pdf_marks
            .as_ref()
            .ok_or("pdfmark requires native document transport")?;
        let start = self
            .stack
            .iter()
            .rposition(|v| *v == Value::Mark)
            .ok_or("pdfmark requires an opening mark")?;
        let (kind, args) = self.stack[start + 1..]
            .split_last()
            .ok_or("pdfmark requires a type")?;
        let kind = name(kind)?;
        let mark = match kind {
            "BMC" | "BDC" | "EMC" => {
                if output.page_index.is_none() {
                    return Err(format!("/{kind} pdfmark must run on an active page"));
                }
                let draw = self.marked_content(kind, args)?;
                self.draw(draw)?;
                None
            }
            "ANN" => Some(self.annotation(Fields::new(args)?, output.page_index)?),
            "DEST" => Some(self.destination(Fields::new(args)?, output.page_index)?),
            "OUT" => Some(self.outline(Fields::new(args)?)?),
            "DOCINFO" => Some(self.document_info(Fields::new(args)?)?),
            "DOCVIEW" => Some(self.document_view(Fields::new(args)?)?),
            "OBJ" => Some(self.structure_define(args)?),
            "PUT" => self.structure_put(args, output.page_index)?,
            "PUTINTERVAL" => Some(self.structure_put_interval(args)?),
            _ => return Err(format!("unsupported pdfmark type /{kind}")),
        };
        if let Some((mark, bytes)) = mark {
            self.charge(std::mem::size_of::<PdfMark>() * 2 + bytes)?;
            self.pdf_marks.as_mut().unwrap().pending.marks.push(mark);
        }
        self.stack.truncate(start);
        Ok(())
    }

    fn marked_content(&self, kind: &str, args: &[Value]) -> Result<Draw, String> {
        let (tag, mcid) = match (kind, args) {
            ("EMC", []) => return Ok(Draw::EndMarkedContent),
            ("BMC", [tag]) => (tag, None),
            ("BDC", [tag, Value::Dict(id)]) => {
                let properties = &self.dictionaries[*id].value;
                let Some(Value::Int(mcid)) = properties.get("MCID") else {
                    return Err("/BDC pdfmark requires an integer /MCID".into());
                };
                if properties.len() != 1 {
                    return Err("unsupported /BDC pdfmark properties alongside /MCID".into());
                }
                let mcid = u32::try_from(*mcid)
                    .map_err(|_| "/BDC pdfmark requires a nonnegative /MCID")?;
                (tag, Some(mcid))
            }
            ("BDC", _) => return Err("/BDC pdfmark requires a tag and an /MCID dictionary".into()),
            _ => return Err(format!("invalid /{kind} pdfmark operands")),
        };
        let Value::Name(tag, false) = tag else {
            return Err(format!("/{kind} pdfmark requires a literal tag name"));
        };
        if tag.is_empty() || tag.as_bytes().contains(&0) {
            return Err("pdfmark tag name must be nonempty and contain no NUL".into());
        }
        Ok(Draw::BeginMarkedContent {
            tag: tag.clone(),
            mcid,
        })
    }

    fn annotation(
        &self,
        mut fields: Fields<'_>,
        page_index: Option<usize>,
    ) -> Result<(PdfMark, usize), String> {
        if page_index.is_none() {
            return Err("/ANN pdfmark must run on an active page".into());
        }
        if name(fields.require("Subtype")?)? != "Link" {
            return Err("unsupported /ANN pdfmark subtype: expected /Link".into());
        }
        let annotation = match (fields.0.remove("_objdef"), fields.0.remove("StructParent")) {
            (Some(object), Some(parent)) => Some(NamedAnnotation {
                name: self.structure_object_name(object)?,
                struct_parent: structure::nonnegative(parent, "StructParent")?,
            }),
            (None, None) => None,
            _ => return Err("/ANN pdfmark requires /_objdef and /StructParent together".into()),
        };
        let rect = self.numeric_array(fields.require("Rect")?)?;
        let rect = self.pdfmark_rect(rect)?;
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Err("/ANN pdfmark requires a nonempty /Rect".into());
        }
        let border = fields
            .0
            .remove("Border")
            .map(|value| {
                let border = self.numeric_array(value)?;
                if border.into_iter().any(|n| n < 0.) {
                    return Err("pdfmark /Border must have nonnegative components".into());
                }
                if annotation.is_none() {
                    return self.pdfmark_border(border);
                }
                for component in border {
                    checked_pdf_number(component)?;
                }
                Ok(border)
            })
            .transpose()?;
        let color = fields
            .0
            .remove("C")
            .or_else(|| fields.0.remove("Color"))
            .map(|value| {
                let rgb = self.numeric_array(value)?;
                if rgb.into_iter().any(|n| !(0. ..=1.).contains(&n)) {
                    return Err("pdfmark /Color components must be in 0..1".into());
                }
                Ok::<_, String>(rgb)
            })
            .transpose()?;
        let highlight = fields
            .0
            .remove("H")
            .map(|value| choice(value, &["N", "I", "O", "P"]))
            .transpose()?;
        let (target, bytes) = match (fields.0.remove("Dest"), fields.0.remove("Action")) {
            (Some(value), None) => {
                let name = self.destination_name(value)?;
                let len = name.len();
                (LinkTarget::Named(name), len)
            }
            (None, Some(value)) => self.link_action(value)?,
            _ => return Err("/ANN pdfmark requires exactly one of /Dest and /Action".into()),
        };
        fields.finish()?;
        Ok((
            PdfMark::Link(Box::new(Link {
                reserved_id: None,
                subtype: latech_core::PdfLinkSubtype::Link,
                flags: None,
                rect,
                border,
                color,
                highlight,
                target,
                contents: None,
                struct_parent: None,
                structure: None,
                action_structure: None,
                action_next: Vec::new(),
                entries: None,
                additional_actions: Vec::new(),
                annotation,
            })),
            bytes,
        ))
    }

    fn link_action(&self, value: &Value) -> Result<(LinkTarget, usize), String> {
        if let Value::Dict(id) = value
            && self.dictionaries[*id].value.len() == 2
        {
            let fields = &self.dictionaries[*id].value;
            if fields.get("S").and_then(|v| name(v).ok()) == Some("GoTo")
                && let Some(dest) = fields.get("D")
            {
                let name = self.destination_name(dest)?;
                let len = name.len();
                return Ok((LinkTarget::GoTo(name), len));
            }
            if fields.get("Subtype").and_then(|v| name(v).ok()) == Some("URI")
                && let Some(uri) = fields.get("URI")
            {
                let uri = self.pdfmark_string(uri)?;
                let scheme = uri.split(|b| *b == b':').next().unwrap();
                if uri.len() > scheme.len() + 1
                    && [b"http".as_slice(), b"https", b"mailto"]
                        .iter()
                        .any(|s| scheme.eq_ignore_ascii_case(s))
                    && uri.iter().all(|b| b.is_ascii_graphic())
                {
                    let len = uri.len();
                    return Ok((
                        LinkTarget::Uri(latech_core::PdfUriTarget {
                            uri: uri.into(),
                            is_map: false,
                        }),
                        len,
                    ));
                }
                return Err("pdfmark URI must be an ASCII http, https, or mailto URI".into());
            }
        }
        Err("unsupported pdfmark /Action: expected a URI or named /GoTo action dictionary".into())
    }

    fn destination(
        &self,
        mut fields: Fields<'_>,
        current_page: Option<usize>,
    ) -> Result<(PdfMark, usize), String> {
        let dest = self.destination_name(fields.require("Dest")?)?;
        let page_index = fields
            .0
            .remove("Page")
            .map(page_number)
            .transpose()?
            .or(current_page)
            .ok_or("/DEST pdfmark outside a page requires /Page")?;
        let view = self.pdfmark_view(fields.require("View")?)?;
        fields.finish()?;
        let bytes = dest.len();
        Ok((
            PdfMark::Destination(dest, Destination { page_index, view }),
            bytes,
        ))
    }

    fn destination_name(&self, value: &Value) -> Result<Vec<u8>, String> {
        let bytes = match value {
            Value::Name(n, false) => n.as_bytes(),
            _ => self.pdfmark_string(value)?,
        };
        if bytes.is_empty() || bytes.len() > 127 {
            return Err("pdfmark /Dest name must contain 1..127 bytes".into());
        }
        Ok(bytes.to_vec())
    }

    fn outline(&self, mut fields: Fields<'_>) -> Result<(PdfMark, usize), String> {
        if fields
            .0
            .remove("Count")
            .is_some_and(|count| *count != Value::Int(0))
        {
            return Err("unsupported /OUT pdfmark subtree: expected /Count 0".into());
        }
        if let Some(action) = fields.0.remove("Action")
            && name(action)? != "GoTo"
        {
            return Err("unsupported /OUT pdfmark action: expected /GoTo".into());
        }
        let title = self.pdfmark_string(fields.require("Title")?)?.to_vec();
        let target = self.destination_name(fields.require("Dest")?)?;
        let structure_element = fields
            .0
            .remove("SE")
            .map(|value| {
                self.structure_object_name(value)
                    .map(OutlineStructureElement::Named)
                    .map_err(|error| format!("pdfmark /OUT /SE: {error}"))
            })
            .transpose()?;
        fields.finish()?;
        let structure_bytes = match &structure_element {
            Some(OutlineStructureElement::Named(name)) => name.len(),
            _ => 0,
        };
        let bytes = title.len() + target.len() + structure_bytes;
        Ok((
            PdfMark::Outline(Outline {
                title,
                target: LinkTarget::Named(target),
                structure: None,
                action_structure: None,
                action_next: Vec::new(),
                count: 0,
                flags: None,
                color: None,
                structure_element,
            }),
            bytes,
        ))
    }

    fn document_info(&self, fields: Fields<'_>) -> Result<(PdfMark, usize), String> {
        const KEYS: &[&str] = &[
            "Author",
            "CreationDate",
            "Creator",
            "Keywords",
            "ModDate",
            "Producer",
            "Subject",
            "Title",
        ];
        let mut info = BTreeMap::new();
        let mut bytes = 0;
        for (key, value) in fields.0 {
            let key = KEYS
                .iter()
                .copied()
                .find(|k| *k == key)
                .ok_or_else(|| format!("unsupported /DOCINFO pdfmark key /{key}"))?;
            let value = self.pdfmark_string(value)?.to_vec();
            bytes += value.len() + 96;
            info.insert(key, value);
        }
        Ok((PdfMark::Info(info), bytes))
    }

    fn document_view(&self, mut fields: Fields<'_>) -> Result<(PdfMark, usize), String> {
        let mode = fields.0.remove("PageMode").map(page_mode).transpose()?;
        let open_action = match (fields.0.remove("Page"), fields.0.remove("View")) {
            (Some(page), Some(view)) => Some(OpenAction::Page(Destination {
                page_index: page_number(page)?,
                view: self.pdfmark_view(view)?,
            })),
            (None, None) => None,
            _ => return Err("/DOCVIEW pdfmark requires /Page and /View together".into()),
        };
        fields.finish()?;
        Ok((PdfMark::DocumentView(DocumentView { mode, open_action }), 0))
    }

    fn pdfmark_view(&self, value: &Value) -> Result<View, String> {
        view_operands(self.pdfmark_array(value)?)
    }

    fn numeric_array<const N: usize>(&self, value: &Value) -> Result<[f64; N], String> {
        let operands = self.pdfmark_array(value)?;
        if operands.len() != N {
            return Err(format!("pdfmark array must contain exactly {N} numbers"));
        }
        let mut values = [0.; N];
        for (value, operand) in values.iter_mut().zip(operands) {
            *value = number(operand)?;
        }
        Ok(values)
    }

    fn pdfmark_array(&self, value: &Value) -> Result<&[Value], String> {
        match value {
            Value::Array(id, false) => Ok(&self.arrays[*id].value),
            _ => Err("pdfmark requires a literal array".into()),
        }
    }

    fn pdfmark_string(&self, value: &Value) -> Result<&[u8], String> {
        match value {
            Value::String(id, start, len) => Ok(&self.strings[*id].value[*start..*start + *len]),
            _ => Err("pdfmark requires a byte string".into()),
        }
    }
}

struct Fields<'a>(BTreeMap<&'a str, &'a Value>);

impl<'a> Fields<'a> {
    fn new(args: &'a [Value]) -> Result<Self, String> {
        let mut fields = BTreeMap::new();
        let (pairs, remainder) = args.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err("pdfmark requires key/value pairs".into());
        }
        for [key, value] in pairs {
            let key = name(key)?;
            if fields.insert(key, value).is_some() {
                return Err(format!("duplicate pdfmark key /{key}"));
            }
        }
        Ok(Self(fields))
    }

    fn require(&mut self, key: &str) -> Result<&'a Value, String> {
        self.0
            .remove(key)
            .ok_or_else(|| format!("pdfmark requires /{key}"))
    }

    fn finish(self) -> Result<(), String> {
        match self.0.first_key_value() {
            Some((key, _)) => Err(format!("unsupported pdfmark key /{key}")),
            None => Ok(()),
        }
    }
}

fn name(value: &Value) -> Result<&str, String> {
    match value {
        Value::Name(n, false) => Ok(n),
        _ => Err("pdfmark requires a literal name".into()),
    }
}

fn page_mode(value: &Value) -> Result<PageMode, String> {
    let mode = name(value).map_err(|_| "pdfmark /PageMode requires a literal name")?;
    PageMode::from_name(mode).ok_or_else(|| format!("unsupported pdfmark /PageMode /{mode}"))
}

fn view_operands(operands: &[Value]) -> Result<View, String> {
    // View coordinates are in default user space, independent of the active CTM.
    match operands {
        [kind] if name(kind)? == "Fit" => Ok(View::Fit),
        [kind, x, y, zoom] if name(kind)? == "XYZ" => {
            let mut coords = [None; 3];
            for (coord, value) in coords.iter_mut().zip([x, y, zoom]) {
                if *value != Value::Null {
                    *coord = Some(checked_pdf_number(number(value)?)?);
                }
            }
            if coords[2].is_some_and(|n| n < 0.) {
                return Err("pdfmark /XYZ zoom must be nonnegative".into());
            }
            Ok(View::Xyz(coords))
        }
        _ => Err("unsupported pdfmark /View: expected /Fit or /XYZ".into()),
    }
}

fn choice(value: &Value, options: &[&'static str]) -> Result<&'static str, String> {
    let n = name(value)?;
    options
        .iter()
        .copied()
        .find(|option| *option == n)
        .ok_or_else(|| format!("unsupported pdfmark value /{n}"))
}

fn page_number(value: &Value) -> Result<usize, String> {
    match value {
        Value::Int(n @ 1..=10_000) => Ok(*n as usize - 1),
        _ => Err("pdfmark /Page requires an integer in 1..10000".into()),
    }
}

pub(super) fn checked_pdf_number(value: f64) -> Result<f64, String> {
    if !value.is_finite() || value.abs() > f64::from(MAX_PAGE_POINTS) * 2. {
        return Err("pdfmark number exceeds PDF geometry bounds".into());
    }
    Ok(value)
}
