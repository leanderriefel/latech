//! Decode `\pdfannot` dictionaries into bounded annotation records.

use super::links::{PdfAction, action_target, source_object_ref};
use super::objects::PdfEntries;
use super::syntax::{Syntax, Value};
use super::{Budget, PdfResult};
use crate::Origin;
use std::rc::Rc;

const MAX_ADDITIONAL_ACTIONS: usize = 32;
const ADDITIONAL_ACTION_EVENTS: &[&[u8]] = &[
    b"D", b"E", b"U", b"X", b"PO", b"PC", b"PV", b"PI", b"K", b"F", b"V", b"C", b"Fo", b"Bl",
];

#[derive(Clone, Debug)]
pub enum PdfAnnotationAction {
    Direct(PdfAction),
    /// A generation-zero reference to an emitted action object.
    Object(u32),
}

impl PdfAnnotationAction {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::Direct(action) => action.payload_len(),
            Self::Object(source) => format!("{source} 0 R").len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfAnnotationAdditionalAction {
    pub event: Rc<[u8]>,
    pub action: PdfAnnotationAction,
}

#[derive(Clone, Debug)]
pub struct PdfAnnotation {
    pub source_id: u32,
    pub subtype: Rc<[u8]>,
    /// Top-level entries in source order without typed `/A` and `/AA` entries.
    pub entries: PdfEntries,
    /// Last source `/A` action, preserved for callers that expect one action.
    pub action: Option<PdfAnnotationAction>,
    /// Every source `/A` action in source order.
    pub actions: Vec<PdfAnnotationAction>,
    /// Every additional action in source order, flattened for validation.
    pub additional_actions: Vec<PdfAnnotationAdditionalAction>,
    /// Repeated `/AA` dictionaries kept separate for output.
    pub additional_action_groups: Vec<Vec<PdfAnnotationAdditionalAction>>,
}

impl PdfAnnotation {
    pub(crate) fn parse(
        bytes: &[u8],
        source_id: u32,
        budget: &mut Budget,
        origin: Option<Origin>,
    ) -> PdfResult<Self> {
        let ordered = Syntax::new(bytes, 0).attribute_entries_ordered(budget)?;
        let mut subtype = None;
        let mut actions = Vec::new();
        let mut additional_actions = Vec::new();
        let mut additional_action_groups = Vec::new();
        let mut entries = Vec::with_capacity(ordered.len());
        for (key, value) in ordered {
            match key.as_ref() {
                b"Type" => match &value {
                    Value::Name(kind) if kind.as_ref() == b"Annot" => {}
                    _ => return Err("PDF annotation /Type requires /Annot".into()),
                },
                b"Subtype" => match &value {
                    Value::Name(name) if !name.is_empty() => {
                        subtype = Some(Rc::clone(name));
                    }
                    Value::Name(_) => {
                        return Err("PDF annotation requires a non-empty /Subtype name".into());
                    }
                    _ => {
                        return Err("PDF annotation /Subtype requires a name".into());
                    }
                },
                b"Rect" => match &value {
                    Value::Array(values) if valid_rect(values) => {}
                    _ => {
                        return Err("PDF annotation /Rect requires an array of four numbers".into());
                    }
                },
                b"A" => {
                    actions.push(parse_action_binding(&value, "PDF annotation /A")?);
                    continue;
                }
                b"AA" => {
                    let group = parse_additional_actions(&value)?;
                    additional_actions.extend(group.iter().cloned());
                    additional_action_groups.push(group);
                    continue;
                }
                _ => {}
            }
            entries.push((key, value));
        }
        let subtype =
            subtype.ok_or_else(|| "PDF annotation dictionary requires /Subtype".to_string())?;
        let entries = PdfEntries::from_ordered_entries(entries, origin, budget)?;
        let action = actions.last().cloned();
        Ok(Self {
            source_id,
            subtype,
            entries,
            action,
            actions,
            additional_actions,
            additional_action_groups,
        })
    }

    pub(crate) fn payload_len(&self) -> usize {
        self.entries.encoded_size_bound()
            + self
                .actions
                .iter()
                .map(PdfAnnotationAction::payload_len)
                .sum::<usize>()
            + self
                .additional_action_groups
                .iter()
                .flatten()
                .map(|entry| entry.event.len() + entry.action.payload_len() + 2)
                .sum::<usize>()
    }
}

fn valid_rect(values: &[Value]) -> bool {
    values.len() == 4
        && values
            .iter()
            .all(|value| value.numeric().is_some_and(f64::is_finite))
}

fn parse_action_binding(value: &Value, context: &str) -> PdfResult<PdfAnnotationAction> {
    match value {
        Value::Dict(action) => Ok(PdfAnnotationAction::Direct(action_target(action)?)),
        Value::Ref(reference) => Ok(PdfAnnotationAction::Object(source_object_ref(
            *reference,
            &format!("{context} reference"),
        )?)),
        _ => Err(format!(
            "{context} requires an action dictionary or indirect reference"
        )),
    }
}

pub(super) fn parse_additional_actions(
    value: &Value,
) -> PdfResult<Vec<PdfAnnotationAdditionalAction>> {
    let Some(dictionary) = value.dictionary() else {
        return Err("PDF annotation /AA requires a dictionary".into());
    };
    if dictionary.entries().is_empty() || dictionary.entries().len() > MAX_ADDITIONAL_ACTIONS {
        return Err(format!(
            "PDF annotation /AA requires 1..={MAX_ADDITIONAL_ACTIONS} additional actions"
        ));
    }
    let mut actions = Vec::with_capacity(dictionary.entries().len());
    for (event, value) in dictionary.entries() {
        if event.is_empty()
            || !ADDITIONAL_ACTION_EVENTS
                .iter()
                .any(|allowed| *allowed == event.as_ref())
        {
            return Err(format!(
                "unsupported PDF annotation /AA event /{}",
                String::from_utf8_lossy(event)
            ));
        }
        let action = parse_action_binding(value, "PDF annotation /AA action")?;
        actions.push(PdfAnnotationAdditionalAction {
            event: Rc::clone(event),
            action,
        });
    }
    Ok(actions)
}
