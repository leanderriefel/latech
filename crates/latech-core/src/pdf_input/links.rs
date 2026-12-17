//! Decode supported PDF attributes into typed links. Raw dictionary fragments
//! never reach the PDF writer.

use super::{Budget, PdfResult, Syntax, Value};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum PdfLinkTarget {
    GoTo(Rc<[u8]>),
    GoToNumber(u32),
    Uri(Rc<[u8]>),
    Viewer(PdfViewerAction),
}

/// A PDF /Named action asks the viewer to run a command. It does not
/// refer to a destination in the document's name tree.
#[derive(Clone, Copy, Debug)]
pub enum PdfViewerAction {
    GoToPage,
    GoBack,
    Find,
    GoForward,
}

impl PdfViewerAction {
    fn from_name(name: &[u8]) -> Option<Self> {
        [Self::GoToPage, Self::GoBack, Self::Find, Self::GoForward]
            .into_iter()
            .find(|action| action.name().as_bytes() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GoToPage => "GoToPage",
            Self::GoBack => "GoBack",
            Self::Find => "Find",
            Self::GoForward => "GoForward",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfLink {
    pub source_id: u32,
    pub target: PdfLinkTarget,
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub highlight: Option<&'static str>,
    pub flags: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct PdfOutline {
    pub title: Rc<[u8]>,
    pub target: Rc<[u8]>,
    /// Set when the bookmark targets a numeric rather than named destination.
    pub target_number: Option<u32>,
    /// Signed number of immediate children in the following entries.
    pub count: i32,
    pub flags: Option<u32>,
    pub color: Option<[f64; 3]>,
}

pub(crate) fn outline(
    attributes: &[u8],
    target: Rc<[u8]>,
    target_number: Option<u32>,
    count: i32,
    title: &[u8],
    budget: &mut Budget,
) -> PdfResult<PdfOutline> {
    let literal;
    let bytes = if title.starts_with(b"<") && title.ends_with(b">") {
        title
    } else {
        literal = [b"(".as_slice(), title, b")"].concat();
        &literal
    };
    let mut input = Syntax::new(bytes, 0);
    let title = match input.value(budget)? {
        Value::String(title) if input.offset == bytes.len() => title,
        _ => return Err("invalid PDF outline title".into()),
    };
    let mut outline = PdfOutline {
        title,
        target,
        target_number,
        count,
        flags: None,
        color: None,
    };
    let fields = Syntax::new(attributes, 0).attribute_entries(budget)?;
    for (key, value) in fields.entries() {
        match key.as_ref() {
            b"F" => outline.flags = Some(flags(value)?),
            b"C" => outline.color = Some(rgb(value)?),
            _ => return Err("unsupported PDF outline attribute".into()),
        }
    }
    Ok(outline)
}

fn rgb(value: &Value) -> PdfResult<[f64; 3]> {
    let values = triple(value)?;
    if values.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err("PDF color components must be in 0..1".into());
    }
    Ok(values)
}

fn triple(value: &Value) -> PdfResult<[f64; 3]> {
    if let Value::Array(values) = value
        && let [a, b, c] = values.as_ref()
        && let [Some(a), Some(b), Some(c)] = [a, b, c].map(Value::numeric)
        && [a, b, c].iter().all(|n| n.is_finite())
    {
        return Ok([a, b, c]);
    }
    Err("expected exactly three numbers in a PDF link array".into())
}

fn flags(value: &Value) -> PdfResult<u32> {
    value
        .integer()
        .and_then(|f| u32::try_from(f).ok())
        .ok_or_else(|| "invalid PDF link flags".into())
}

pub(crate) fn link(
    source_id: u32,
    bytes: &[u8],
    target: PdfLinkTarget,
    action_flags: Option<u32>,
    budget: &mut Budget,
) -> PdfResult<PdfLink> {
    let mut link = PdfLink {
        source_id,
        target,
        border: None,
        color: None,
        highlight: None,
        flags: action_flags,
    };
    let attributes = Syntax::new(bytes, 0).attribute_entries(budget)?;
    for (name, value) in attributes.entries() {
        match (name.as_ref(), value) {
            (b"Border", _) => {
                let values = triple(value)?;
                if values.iter().any(|&v| v < 0.) {
                    return Err("negative PDF link border".into());
                }
                link.border = Some(values);
            }
            (b"C", _) => link.color = Some(rgb(value)?),
            (b"H", Value::Name(mode)) => {
                link.highlight = Some(match mode.as_ref() {
                    b"N" => "N",
                    b"I" => "I",
                    b"O" => "O",
                    b"P" => "P",
                    _ => return Err("unsupported PDF link highlighting mode".into()),
                });
            }
            (b"F", _) if link.flags.is_none() => link.flags = Some(flags(value)?),
            _ => return Err("unsupported or repeated PDF link attribute".into()),
        }
    }
    Ok(link)
}

pub(crate) fn user_action(
    bytes: &[u8],
    budget: &mut Budget,
) -> PdfResult<(PdfLinkTarget, Option<u32>)> {
    let annotation = Syntax::new(bytes, 0).attribute_entries(budget)?;
    let flags = annotation.get(b"F").map(flags).transpose()?;
    if annotation.entries().len() != 2 + usize::from(flags.is_some())
        || !annotation.is_name(b"Subtype", b"Link")
    {
        return Err("expected /Subtype /Link and /A in PDF user action".into());
    }
    let action = annotation
        .get(b"A")
        .and_then(Value::dictionary)
        .ok_or("missing /A dictionary in PDF user action")?;
    if action.entries().len() != 2 + usize::from(action.is_name(b"Type", b"Action")) {
        return Err("unsupported PDF link action dictionary".into());
    }
    if action.is_name(b"S", b"Named") {
        let Some(Value::Name(name)) = action.get(b"N") else {
            return Err("expected /N name in named PDF link action".into());
        };
        let viewer =
            PdfViewerAction::from_name(name).ok_or("unsupported named PDF viewer action")?;
        return Ok((PdfLinkTarget::Viewer(viewer), flags));
    }
    if !action.is_name(b"S", b"URI") {
        return Err("unsupported PDF link action (expected /URI or /Named)".into());
    }
    let Some(Value::String(uri)) = action.get(b"URI") else {
        return Err("missing /URI string in PDF link action".into());
    };
    if uri.iter().all(u8::is_ascii_graphic)
        && [b"https://".as_slice(), b"http://", b"mailto:"]
            .iter()
            .any(|prefix| {
                uri.len() > prefix.len() && uri[..prefix.len()].eq_ignore_ascii_case(prefix)
            })
    {
        return Ok((PdfLinkTarget::Uri(Rc::clone(uri)), flags));
    }
    Err("PDF link URI must be an ASCII http, https, or mailto URI".into())
}
