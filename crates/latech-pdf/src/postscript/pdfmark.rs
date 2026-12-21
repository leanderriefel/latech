use super::{Draw, Value, Vm, number};
use crate::{
    MAX_PAGE_POINTS,
    pdfmark::{
        ActionStep, ArticleAction, ArticleBeadTarget, ArticleDestination, ArticleInfoValue,
        Destination, DocumentView, Link, LinkTarget, NamedActionStructure, NamedAnnotation,
        OpenAction, Outline, OutlineStructureElement, PageMode, ParsedAction, PdfMark,
        PostScriptAdditionalAction, PostScriptAnnotation, PostScriptResetForm,
        PostScriptSetOcgState, PostScriptSubmitForm, PostScriptSubmitFormFile, RemoteDestination,
        RemoteFile, RemoteStructureDestination, RemoteTarget, SourcePdfMarks, View, date::PdfDate,
        oc::OcProperty, structure::AttachmentInputs, text::PdfTextString,
    },
};
use latech_core::{
    PdfJavaScriptAction, PdfJavaScriptSource, PdfLaunchOperation, PdfLaunchTarget, PdfLaunchWin,
    PdfOcgStateOperation, PdfRemoteFile, PdfThreadKey, PdfUriTarget, PdfViewerAction,
};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

mod forms;
mod oc;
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
            "ARTICLE" => Some(self.article(Fields::new(args)?, output.page_index)?),
            "DEST" => Some(self.destination(Fields::new(args)?, output.page_index)?),
            "OUT" => Some(self.outline(Fields::new(args)?)?),
            "DOCINFO" => Some(self.document_info(Fields::new(args)?)?),
            "DOCVIEW" => Some(self.document_view(Fields::new(args)?)?),
            "OBJ" => Some(self.structure_define(args)?),
            "PUT" => self.structure_put(args, output.page_index)?,
            "PUTINTERVAL" => Some(self.structure_put_interval(args)?),
            "APPEND" => Some(self.structure_append(args)?),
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
        let (tag, mcid, property) = match (kind, args) {
            ("EMC", []) => return Ok(Draw::EndMarkedContent),
            ("BMC", [tag]) => (tag, None, None),
            ("BDC", [tag, Value::Dict(id)]) => {
                if matches!(tag, Value::Name(name, false) if name.as_ref() == "OC") {
                    let properties = &self.dictionaries[*id].value;
                    let (property, bytes) =
                        self.parse_inline_oc_property(properties, "pdfmark /BDC /OC")?;
                    self.check_allocation(bytes)?;
                    (tag, None, Some(OcProperty::Inline(Box::new(property))))
                } else {
                    let properties = &self.dictionaries[*id].value;
                    let Some(Value::Int(mcid)) = properties.get("MCID") else {
                        return Err("/BDC pdfmark requires an integer /MCID".into());
                    };
                    if properties.len() != 1 {
                        return Err("unsupported /BDC pdfmark properties alongside /MCID".into());
                    }
                    let mcid = u32::try_from(*mcid)
                        .map_err(|_| "/BDC pdfmark requires a nonnegative /MCID")?;
                    (tag, Some(mcid), None)
                }
            }
            ("BDC", [tag, Value::Array(_, true)]) => {
                if name(tag)? != "OC" {
                    return Err(
                        "unsupported /BDC pdfmark named property: expected the /OC tag".into(),
                    );
                }
                let property = self.structure_object_name(&args[1]).map_err(|_| {
                    "/BDC pdfmark /OC property requires a {name} object reference".to_string()
                })?;
                (tag, None, Some(OcProperty::Named(property)))
            }
            ("BDC", _) => {
                return Err(
                    "/BDC pdfmark requires a tag and an /MCID dictionary or /OC {name} reference"
                        .into(),
                );
            }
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
            property,
        })
    }

    fn annotation(
        &self,
        mut fields: Fields<'_>,
        page_index: Option<usize>,
    ) -> Result<(PdfMark, usize), String> {
        let page_index = page_index.ok_or("/ANN pdfmark must run on an active page")?;
        let subtype = name(fields.require("Subtype")?)?;
        if subtype == "Link" {
            return self.link_annotation(fields);
        }
        if subtype.is_empty() || subtype.len() > 127 || subtype.as_bytes().contains(&0) {
            return Err(
                "/ANN pdfmark /Subtype requires a nonempty name of at most 127 bytes without NUL"
                    .into(),
            );
        }
        let subtype: Rc<str> = Rc::from(subtype);
        self.generic_annotation(fields, subtype, page_index)
    }

    fn link_annotation(&self, mut fields: Fields<'_>) -> Result<(PdfMark, usize), String> {
        let annotation = self.annotation_identity(&mut fields, "Link")?;
        let rect = self.annotation_rect(&mut fields)?;
        let border = self.annotation_border(&mut fields, annotation.is_some())?;
        let color = self.annotation_color(&mut fields)?;
        let highlight = fields
            .0
            .remove("H")
            .map(|value| choice(value, &["N", "I", "O", "P"]))
            .transpose()?;
        let action = fields.0.remove("Action");
        let dest = fields.0.remove("Dest");
        let file = fields.0.remove("File");
        let (target, action_has_type, action_next, named_action_structure, bytes) =
            match (dest, action) {
                (Some(value), None) => {
                    if file.is_some() {
                        return Err("/ANN pdfmark /File requires /Action /Article".into());
                    }
                    let name = self.destination_name(value)?;
                    let len = name.len();
                    (LinkTarget::Named(name), false, Vec::new(), None, len)
                }
                (dest, Some(value)) => {
                    if matches!(&value, Value::Name(name, false) if name.as_ref() == "Article") {
                        let dest = dest.ok_or("/ANN pdfmark /Action /Article requires /Dest")?;
                        let (action, bytes) = self.article_action_from_dest(
                            dest,
                            file,
                            "/ANN pdfmark /Action /Article",
                        )?;
                        (LinkTarget::Article(action), false, Vec::new(), None, bytes)
                    } else {
                        if dest.is_some() || file.is_some() {
                            return Err(
                                "/ANN pdfmark requires exactly one of /Dest and /Action".into()
                            );
                        }
                        let (action, bytes) = self.action_dictionary(value)?;
                        (
                            action.target,
                            action.has_type,
                            action.next,
                            action.named_action_structure,
                            bytes,
                        )
                    }
                }
                (None, None) => {
                    return Err("/ANN pdfmark requires exactly one of /Dest and /Action".into());
                }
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
                named_action_structure,
                action_has_type,
                action_next,
                entries: None,
                additional_actions: Vec::new(),
                annotation,
            })),
            bytes,
        ))
    }

    fn generic_annotation(
        &self,
        mut fields: Fields<'_>,
        subtype: Rc<str>,
        page_index: usize,
    ) -> Result<(PdfMark, usize), String> {
        let widget = subtype.as_ref() == "Widget";
        let annotation = self.annotation_identity(&mut fields, subtype.as_ref())?;
        let rect = self.annotation_rect(&mut fields)?;
        let border = self.annotation_border(&mut fields, annotation.is_some())?;
        let color = self.annotation_color(&mut fields)?;
        let (appearances, appearance_bytes) = if widget {
            match fields.0.remove("AP") {
                Some(value) => self.parse_widget_appearances(value, "pdfmark /ANN /Widget /AP")?,
                None => (BTreeMap::new(), 0),
            }
        } else {
            (BTreeMap::new(), 0)
        };
        let page_reference = if widget {
            if let Some(value) = fields.0.remove("P") {
                self.parse_widget_page_reference(value, page_index, "pdfmark /ANN /Widget /P")?;
                true
            } else {
                false
            }
        } else {
            false
        };
        let action_value = match (fields.0.remove("Action"), fields.0.remove("A")) {
            (Some(_), Some(_)) => {
                return Err("pdfmark /ANN cannot combine /Action and /A".into());
            }
            (Some(value), None) | (None, Some(value)) => Some(value),
            (None, None) => None,
        };
        let dest = fields.0.remove("Dest");
        let file = fields.0.remove("File");
        let (action, mut bytes) = match (action_value, dest, file) {
            (Some(value), dest, file) if matches!(&value, Value::Name(name, false) if name.as_ref() == "Article") =>
            {
                let dest = dest.ok_or("/ANN pdfmark /Action /Article requires /Dest")?;
                let (action, bytes) =
                    self.article_action_from_dest(dest, file, "/ANN pdfmark /Action /Article")?;
                (
                    Some(ParsedAction {
                        target: LinkTarget::Article(action),
                        has_type: false,
                        named_action_structure: None,
                        next: Vec::new(),
                    }),
                    bytes,
                )
            }
            (Some(value), None, None) => {
                let (action, bytes) = self.action_dictionary(value)?;
                (Some(action), bytes)
            }
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                return Err(
                    "pdfmark /ANN action dictionary cannot be combined with /Dest or /File".into(),
                );
            }
            (None, _, Some(_)) => {
                return Err("/ANN pdfmark /File requires /Action /Article".into());
            }
            (None, Some(_), None) => {
                return Err(
                    "pdfmark /ANN non-Link annotation /Dest requires /Action /Article".into(),
                );
            }
            (None, None, None) => (None, 0),
        };
        let (additional_actions, additional_bytes) = match fields.0.remove("AA") {
            Some(value) => self.annotation_additional_actions(value)?,
            None => (Vec::new(), 0),
        };
        bytes = bytes
            .saturating_add(additional_bytes)
            .saturating_add(appearance_bytes);
        let mut entries = Vec::new();
        let mut keys = BTreeSet::new();
        let mut entry_bytes = 0usize;
        let mut appearance_state: Option<Rc<str>> = None;
        let remaining = std::mem::take(&mut fields.0);
        for (key, value) in remaining {
            if key == "Type" {
                return Err("unsupported pdfmark /ANN annotation key /Type".into());
            }
            if key.is_empty() || key.len() > 127 || key.as_bytes().contains(&0) {
                return Err(
                    "pdfmark /ANN annotation key requires 1..=127 bytes without NUL".into(),
                );
            }
            let pdf_key = match key {
                "Title" => "T",
                "ModDate" => "M",
                _ => key,
            };
            if !keys.insert(pdf_key) {
                return Err(format!("duplicate pdfmark /ANN annotation key /{pdf_key}"));
            }
            if widget {
                self.validate_widget_entry(key, value)?;
                if key == "AS" {
                    appearance_state = Some(Rc::from(name(value)?));
                }
            }
            let encoded = self.encode_annotation_value(value, 0, &mut entry_bytes)?;
            bytes = bytes
                .checked_add(encoded.len() + pdf_key.len() + 8)
                .ok_or("pdfmark /ANN annotation allocation overflow")?;
            self.check_allocation(bytes)?;
            entries.push((Rc::from(pdf_key), encoded));
        }
        if let Some(state) = &appearance_state
            && let Some(crate::pdfmark::forms::PostScriptAppearance::States(states)) =
                appearances.get("N")
            && !states.contains_key(state)
        {
            return Err(format!(
                "pdfmark /ANN /Widget /AS state /{state} is missing from /AP /N"
            ));
        }
        let bytes = bytes.saturating_add(subtype.len() + 128);
        self.check_allocation(bytes)?;
        Ok((
            PdfMark::PostScriptAnnotation(PostScriptAnnotation {
                reserved_id: None,
                rect,
                subtype,
                border,
                color,
                entries,
                appearances,
                page_index,
                page_reference,
                action,
                additional_actions,
                annotation,
            }),
            bytes,
        ))
    }

    fn annotation_identity(
        &self,
        fields: &mut Fields<'_>,
        subtype: &str,
    ) -> Result<Option<NamedAnnotation>, String> {
        match (fields.0.remove("_objdef"), fields.0.remove("StructParent")) {
            (Some(object), Some(parent)) => Ok(Some(NamedAnnotation {
                name: self.structure_object_name(object)?,
                struct_parent: Some(structure::nonnegative(parent, "StructParent")?),
            })),
            (Some(object), None) if subtype == "Widget" => Ok(Some(NamedAnnotation {
                name: self.structure_object_name(object)?,
                struct_parent: None,
            })),
            (None, None) => Ok(None),
            _ => Err("/ANN pdfmark requires /_objdef and /StructParent together".into()),
        }
    }

    fn annotation_rect(&self, fields: &mut Fields<'_>) -> Result<[f64; 4], String> {
        let rect = self.numeric_array::<4>(fields.require("Rect")?)?;
        let rect = self.pdfmark_rect(rect)?;
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Err("/ANN pdfmark requires a nonempty /Rect".into());
        }
        Ok(rect)
    }

    fn annotation_border(
        &self,
        fields: &mut Fields<'_>,
        named: bool,
    ) -> Result<Option<[f64; 3]>, String> {
        fields
            .0
            .remove("Border")
            .map(|value| {
                let border = self.numeric_array::<3>(value)?;
                if border.into_iter().any(|n| n < 0.) {
                    return Err("pdfmark /Border must have nonnegative components".into());
                }
                if !named {
                    return self.pdfmark_border(border);
                }
                for component in border {
                    checked_pdf_number(component)?;
                }
                Ok(border)
            })
            .transpose()
    }

    fn annotation_color(&self, fields: &mut Fields<'_>) -> Result<Option<[f64; 3]>, String> {
        let color = match (fields.0.remove("C"), fields.0.remove("Color")) {
            (Some(_), Some(_)) => {
                return Err("pdfmark /ANN cannot combine /C and /Color".into());
            }
            (Some(value), None) | (None, Some(value)) => Some(value),
            (None, None) => None,
        };
        color
            .map(|value| {
                let rgb = self.numeric_array::<3>(value)?;
                if rgb.into_iter().any(|n| !(0. ..=1.).contains(&n)) {
                    return Err("pdfmark /Color components must be in 0..1".into());
                }
                Ok(rgb)
            })
            .transpose()
    }

    fn annotation_additional_actions(
        &self,
        value: &Value,
    ) -> Result<(Vec<PostScriptAdditionalAction>, usize), String> {
        const MAX_ADDITIONAL_ACTIONS: usize = 32;
        const EVENTS: &[&str] = &[
            "D", "E", "U", "X", "PO", "PC", "PV", "PI", "K", "F", "V", "C", "Fo", "Bl",
        ];
        let Value::Dict(id) = value else {
            return Err("pdfmark /ANN /AA requires a dictionary".into());
        };
        let dictionary = &self.dictionaries[*id].value;
        if dictionary.is_empty() || dictionary.len() > MAX_ADDITIONAL_ACTIONS {
            return Err("pdfmark /ANN /AA requires 1..=32 additional actions".into());
        }
        let mut actions = Vec::with_capacity(dictionary.len());
        let mut bytes = 0usize;
        for (event, value) in dictionary {
            if !EVENTS.contains(&event.as_ref()) {
                return Err(format!("unsupported pdfmark /ANN /AA event /{event}"));
            }
            let (action, action_bytes) = self.action_dictionary(value)?;
            bytes = bytes
                .checked_add(action_bytes + event.len() + 16)
                .ok_or("pdfmark /ANN /AA allocation overflow")?;
            self.check_allocation(bytes)?;
            actions.push(PostScriptAdditionalAction {
                event: Rc::clone(event),
                action,
            });
        }
        Ok((actions, bytes))
    }

    fn encode_annotation_value(
        &self,
        value: &Value,
        depth: usize,
        bytes: &mut usize,
    ) -> Result<Vec<u8>, String> {
        const MAX_DEPTH: usize = 16;
        const MAX_VALUE_BYTES: usize = 64 * 1024;
        if depth >= MAX_DEPTH {
            return Err("pdfmark /ANN annotation value nesting exceeds 16 levels".into());
        }
        let base = *bytes;
        let mut out = Vec::new();
        match value {
            Value::Null => out.extend_from_slice(b"null"),
            Value::Bool(true) => out.extend_from_slice(b"true"),
            Value::Bool(false) => out.extend_from_slice(b"false"),
            Value::Int(number) => out.extend_from_slice(number.to_string().as_bytes()),
            Value::Real(number) => {
                if !number.is_finite() || number.abs() > f64::from(MAX_PAGE_POINTS) * 2. {
                    return Err("pdfmark /ANN annotation number exceeds PDF bounds".into());
                }
                out.extend_from_slice(number.to_string().as_bytes());
            }
            Value::Name(name, false) => {
                if name.is_empty() {
                    return Err("pdfmark /ANN annotation name must not be empty".into());
                }
                out.push(b'/');
                out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
            }
            Value::String(id, start, len) => {
                push_pdf_hex_string(&mut out, &self.strings[*id].value[*start..*start + *len]);
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                out.push(b'[');
                for value in values {
                    out.push(b' ');
                    let child = self.encode_annotation_value(value, depth + 1, bytes)?;
                    out.extend_from_slice(&child);
                }
                out.extend_from_slice(b" ]");
            }
            Value::Dict(id) => {
                let entries = &self.dictionaries[*id].value;
                out.extend_from_slice(b"<<");
                for (key, value) in entries {
                    if key.is_empty() || key.len() > 127 || key.as_bytes().contains(&0) {
                        return Err(
                            "pdfmark /ANN annotation dictionary key requires 1..=127 bytes without NUL"
                                .into(),
                        );
                    }
                    out.push(b' ');
                    out.push(b'/');
                    out.extend_from_slice(crate::pdf_name_bytes(key.as_bytes()).as_bytes());
                    out.push(b' ');
                    let child = self.encode_annotation_value(value, depth + 1, bytes)?;
                    out.extend_from_slice(&child);
                }
                out.extend_from_slice(b" >>");
            }
            Value::Array(_, true) => {
                return Err(
                    "pdfmark /ANN annotation direct values cannot contain {name} object references"
                        .into(),
                );
            }
            Value::Name(_, true)
            | Value::Operator(_)
            | Value::PdfmarkFile(_)
            | Value::PageDevice(_)
            | Value::Save(_)
            | Value::Mark => {
                return Err("unsupported pdfmark /ANN annotation value".into());
            }
        }
        *bytes = base
            .checked_add(out.len())
            .filter(|&total| total <= MAX_VALUE_BYTES)
            .ok_or("pdfmark /ANN annotation entries exceed 64 KiB")?;
        Ok(out)
    }

    fn action_dictionary(&self, value: &Value) -> Result<(ParsedAction, usize), String> {
        match value {
            Value::Dict(id) => self.parse_action_fields(&self.dictionaries[*id].value, 0),
            Value::Array(_, true) => {
                let name = self.structure_object_name(value)?;
                let bytes = name.len() + 16;
                Ok((
                    ParsedAction {
                        target: LinkTarget::PostScriptActionObject(name),
                        has_type: false,
                        named_action_structure: None,
                        next: Vec::new(),
                    },
                    bytes,
                ))
            }
            _ => Err(
                "unsupported pdfmark /Action: expected a dictionary or /Article or {name} reference"
                    .into(),
            ),
        }
    }

    fn parse_action_fields(
        &self,
        fields: &BTreeMap<Rc<str>, Value>,
        depth: usize,
    ) -> Result<(ParsedAction, usize), String> {
        const MAX_ACTION_DEPTH: usize = 16;
        if depth >= MAX_ACTION_DEPTH {
            return Err("pdfmark /Next action chain depth exceeds 16 actions".into());
        }
        let subtype = match (fields.get("S"), fields.get("Subtype")) {
            (Some(value), None) | (None, Some(value)) => name(value)?,
            (Some(_), Some(_)) => {
                return Err(
                    "pdfmark /Action dictionary must not contain both /Subtype and /S".into(),
                );
            }
            (None, None) => {
                return Err("pdfmark /Action dictionary requires /S or /Subtype".into());
            }
        };
        let has_type = match fields.get("Type") {
            None => false,
            Some(value) => {
                if name(value)? != "Action" {
                    return Err(format!("pdfmark /{subtype} action /Type requires /Action"));
                }
                true
            }
        };
        let (target, bytes, named_action_structure) = match subtype {
            "Thread" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "D", "F", "B", "Next"],
                )?;
                let dest = fields
                    .get("D")
                    .ok_or("pdfmark /Thread action requires /D")?;
                let (mut action, bytes) =
                    self.article_action_from_dest(dest, fields.get("F"), "pdfmark /Thread action")?;
                if let Some(value) = fields.get("B") {
                    action.bead = Some(self.article_bead_target(value)?);
                }
                let bead_bytes = match &action.bead {
                    None => 0,
                    Some(ArticleBeadTarget::Index(_)) => 12,
                    Some(ArticleBeadTarget::Indirect(name)) => name.len() + 24,
                };
                (LinkTarget::Article(action), bytes + bead_bytes, None)
            }
            "GoTo" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "D", "SD", "Next"],
                )?;
                let dest = fields.get("D").ok_or("pdfmark /GoTo action requires /D")?;
                let name = self.destination_name(dest)?;
                let structure = fields
                    .get("SD")
                    .map(|value| {
                        self.action_structure_destination(value, "pdfmark /GoTo action /SD")
                    })
                    .transpose()?;
                let structure_bytes = structure.as_ref().map_or(0, |structure| {
                    structure.target.len() + structure.view.encoded().len() + 32
                });
                let bytes = name.len() + structure_bytes;
                (LinkTarget::GoTo(name), bytes, structure)
            }
            "URI" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "URI", "IsMap", "Next"],
                )?;
                let uri = fields
                    .get("URI")
                    .ok_or("pdfmark /URI action requires /URI")?;
                let bytes = self.pdfmark_string(uri)?;
                let scheme = bytes.split(|byte| *byte == b':').next().unwrap();
                if !(bytes.len() > scheme.len() + 1
                    && [b"http".as_slice(), b"https", b"mailto"]
                        .iter()
                        .any(|known| scheme.eq_ignore_ascii_case(known))
                    && bytes.iter().all(|byte| byte.is_ascii_graphic()))
                {
                    return Err("pdfmark URI must be an ASCII http, https, or mailto URI".into());
                }
                let is_map = match fields.get("IsMap") {
                    None => false,
                    Some(Value::Bool(flag)) => *flag,
                    Some(_) => return Err("pdfmark /URI action /IsMap requires a boolean".into()),
                };
                let len = bytes.len();
                (
                    LinkTarget::Uri(PdfUriTarget {
                        uri: Rc::from(bytes),
                        is_map,
                    }),
                    len + 32,
                    None,
                )
            }
            "Named" => {
                check_action_keys(fields, subtype, &["S", "Subtype", "Type", "N", "Next"])?;
                let value = fields.get("N").ok_or("pdfmark /Named action requires /N")?;
                let action = match name(value)? {
                    "GoToPage" => PdfViewerAction::GoToPage,
                    "GoBack" => PdfViewerAction::GoBack,
                    "Find" => PdfViewerAction::Find,
                    "GoForward" => PdfViewerAction::GoForward,
                    other => {
                        return Err(format!("unsupported pdfmark /Named action /{other}"));
                    }
                };
                (LinkTarget::Viewer(action), 32, None)
            }
            "GoToR" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "F", "D", "SD", "NewWindow", "Next"],
                )?;
                let file = self.action_file(fields.get("F"), "/GoToR action")?;
                let dest = fields.get("D").ok_or("pdfmark /GoToR action requires /D")?;
                let (destination, dest_bytes) = self.remote_destination(dest)?;
                let structure = fields
                    .get("SD")
                    .map(|value| {
                        self.remote_structure_destination(value, "pdfmark /GoToR action /SD")
                    })
                    .transpose()?;
                let structure_bytes = structure.as_ref().map_or(0, |structure| {
                    structure.id.len() + structure.view.encoded().len() + 32
                });
                let new_window = optional_bool(fields, "NewWindow", "/GoToR action")?;
                let bytes = file.len() + dest_bytes + structure_bytes + 64;
                (
                    LinkTarget::GoToRemote(RemoteTarget {
                        file: RemoteFile::Direct(file),
                        destination,
                        new_window,
                        structure,
                    }),
                    bytes,
                    None,
                )
            }
            "Launch" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "F", "NewWindow", "Win", "Next"],
                )?;
                let file = self.action_file(fields.get("F"), "/Launch action")?;
                let new_window = optional_bool(fields, "NewWindow", "/Launch action")?;
                let win = match fields.get("Win") {
                    None => None,
                    Some(Value::Dict(id)) => Some(self.launch_win(&self.dictionaries[*id].value)?),
                    Some(_) => {
                        return Err("pdfmark /Launch action /Win requires a dictionary".into());
                    }
                };
                let bytes = file.len() + 64;
                (
                    LinkTarget::Launch(PdfLaunchTarget {
                        file: PdfRemoteFile::Direct(Rc::from(file)),
                        new_window,
                        win,
                    }),
                    bytes,
                    None,
                )
            }
            "JavaScript" => {
                check_action_keys(fields, subtype, &["S", "Subtype", "Type", "JS", "Next"])?;
                let script = fields
                    .get("JS")
                    .ok_or("pdfmark /JavaScript action requires /JS")?;
                let bytes = self.pdfmark_string(script)?;
                let len = bytes.len();
                (
                    LinkTarget::JavaScript(PdfJavaScriptAction {
                        script: PdfJavaScriptSource::String(Rc::from(bytes)),
                    }),
                    len + 32,
                    None,
                )
            }
            "SetOCGState" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "State", "PreserveRB", "Next"],
                )?;
                let state = fields
                    .get("State")
                    .ok_or("pdfmark /SetOCGState action requires /State")?;
                let values = self
                    .pdfmark_array(state)
                    .map_err(|_| "pdfmark /SetOCGState action /State requires an array")?;
                let changes = self.ocg_state_changes(values)?;
                let preserve_rb = optional_bool(fields, "PreserveRB", "/SetOCGState action")?;
                let bytes = values.len() * 16 + usize::from(preserve_rb.is_some()) * 8;
                (
                    LinkTarget::PostScriptSetOcgState(PostScriptSetOcgState {
                        changes,
                        preserve_rb,
                    }),
                    bytes,
                    None,
                )
            }
            "ResetForm" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "Fields", "Flags", "Next"],
                )?;
                let (form_fields, fields_bytes) = self.postscript_form_fields(fields, subtype)?;
                let flags = match fields.get("Flags") {
                    None => None,
                    Some(Value::Int(0)) => Some(0),
                    Some(Value::Int(1)) => Some(1),
                    Some(_) => {
                        return Err("pdfmark /ResetForm action /Flags requires 0 or 1".into());
                    }
                };
                (
                    LinkTarget::PostScriptResetForm(PostScriptResetForm {
                        fields: form_fields,
                        flags,
                    }),
                    fields_bytes + 16,
                    None,
                )
            }
            "SubmitForm" => {
                check_action_keys(
                    fields,
                    subtype,
                    &["S", "Subtype", "Type", "F", "Fields", "Flags", "Next"],
                )?;
                let (form_fields, fields_bytes) = self.postscript_form_fields(fields, subtype)?;
                let file = fields
                    .get("F")
                    .ok_or("pdfmark /SubmitForm action requires /F")?;
                let file = match file {
                    Value::Dict(id) => {
                        self.postscript_submit_form_file(&self.dictionaries[*id].value)?
                    }
                    _ => PostScriptSubmitFormFile::Named(self.structure_object_name(file).map_err(
                        |_| {
                            "pdfmark /SubmitForm action /F requires a URL file specification dictionary or {name} reference"
                                .to_string()
                        },
                    )?),
                };
                let flags = match fields.get("Flags") {
                    None => None,
                    Some(Value::Int(flags)) => Some(u32::try_from(*flags).map_err(|_| {
                        "pdfmark /SubmitForm action /Flags requires a nonnegative 32-bit integer"
                            .to_string()
                    })?),
                    Some(_) => {
                        return Err(
                            "pdfmark /SubmitForm action /Flags requires a nonnegative 32-bit integer"
                                .into(),
                        );
                    }
                };
                let file_bytes = match &file {
                    PostScriptSubmitFormFile::Direct(file) => file.len() + 32,
                    PostScriptSubmitFormFile::Named(name) => name.len() + 16,
                };
                let bytes = file_bytes + fields_bytes + usize::from(flags.is_some()) * 8;
                (
                    LinkTarget::PostScriptSubmitForm(PostScriptSubmitForm {
                        file,
                        fields: form_fields,
                        flags,
                    }),
                    bytes,
                    None,
                )
            }
            other => {
                return Err(format!("unsupported pdfmark /Action subtype /{other}"));
            }
        };
        let (next, next_bytes) = match fields.get("Next") {
            Some(value) => self.parse_action_next(value, depth)?,
            None => (Vec::new(), 0),
        };
        Ok((
            ParsedAction {
                target,
                has_type,
                named_action_structure,
                next,
            },
            bytes.saturating_add(next_bytes),
        ))
    }

    fn ocg_state_changes(
        &self,
        values: &[Value],
    ) -> Result<
        Vec<(
            PdfOcgStateOperation,
            Vec<crate::pdfmark::structure::ObjectName>,
        )>,
        String,
    > {
        if values.is_empty() {
            return Err(
                "pdfmark /SetOCGState action /State requires at least one state sequence".into(),
            );
        }
        let mut changes = Vec::new();
        let mut index = 0;
        while index < values.len() {
            let Value::Name(name, false) = &values[index] else {
                return Err(
                    "pdfmark /SetOCGState action /State sequences require /ON, /OFF or /Toggle names"
                        .into(),
                );
            };
            let operation = match name.as_ref() {
                "ON" => PdfOcgStateOperation::On,
                "OFF" => PdfOcgStateOperation::Off,
                "Toggle" => PdfOcgStateOperation::Toggle,
                other => {
                    return Err(format!(
                        "unsupported pdfmark /SetOCGState action /State operation /{other}"
                    ));
                }
            };
            index += 1;
            let mut groups = Vec::new();
            while let Some(value) = values.get(index) {
                if matches!(value, Value::Name(_, false)) {
                    break;
                }
                groups.push(self.structure_object_name(value)?);
                index += 1;
            }
            if groups.is_empty() {
                return Err(
                    "pdfmark /SetOCGState action /State sequence requires at least one OCG reference"
                        .into(),
                );
            }
            changes.push((operation, groups));
        }
        Ok(changes)
    }

    fn postscript_form_fields(
        &self,
        fields: &BTreeMap<Rc<str>, Value>,
        subtype: &str,
    ) -> Result<(Vec<crate::pdfmark::structure::ObjectName>, usize), String> {
        const MAX_FORM_FIELDS: usize = 1024;
        let Some(value) = fields.get("Fields") else {
            return Ok((Vec::new(), 0));
        };
        let values = self.pdfmark_array(value).map_err(|_| {
            format!("pdfmark /{subtype} action /Fields requires an array of field references")
        })?;
        if values.is_empty() || values.len() > MAX_FORM_FIELDS {
            return Err(format!(
                "pdfmark /{subtype} action /Fields requires 1..={MAX_FORM_FIELDS} field references"
            ));
        }
        let bytes = values.len() * std::mem::size_of::<crate::pdfmark::structure::ObjectName>();
        self.check_allocation(bytes)?;
        let mut references = Vec::with_capacity(values.len());
        for value in values {
            let name = self.structure_object_name(value).map_err(|_| {
                format!(
                    "pdfmark /{subtype} action /Fields entries require {{name}} field references"
                )
            })?;
            references.push(name);
        }
        Ok((references, bytes + 16))
    }

    fn postscript_submit_form_file(
        &self,
        fields: &BTreeMap<Rc<str>, Value>,
    ) -> Result<PostScriptSubmitFormFile, String> {
        for key in fields.keys() {
            if !matches!(key.as_ref(), "Type" | "FS" | "F") {
                return Err(format!(
                    "unsupported pdfmark /SubmitForm /F URL file specification key /{key}"
                ));
            }
        }
        if let Some(kind) = fields.get("Type") {
            let kind = name(kind).map_err(
                |_| "pdfmark /SubmitForm /F URL file specification /Type requires /Filespec",
            )?;
            if kind != "Filespec" {
                return Err(
                    "pdfmark /SubmitForm /F URL file specification /Type requires /Filespec".into(),
                );
            }
        }
        let fs = fields
            .get("FS")
            .ok_or("pdfmark /SubmitForm /F file specification requires /FS /URL")?;
        if name(fs).map_err(|_| "pdfmark /SubmitForm /F file specification requires /FS /URL")?
            != "URL"
        {
            return Err("pdfmark /SubmitForm /F file specification requires /FS /URL".into());
        }
        let value = fields.get("F").ok_or(
            "pdfmark /SubmitForm /F URL file specification requires a non-empty string /F",
        )?;
        let file = self
            .pdfmark_string(value)
            .map_err(|_| "pdfmark /SubmitForm /F URL file specification requires a string /F")?;
        if file.is_empty() {
            return Err(
                "pdfmark /SubmitForm /F URL file specification requires a non-empty string /F"
                    .into(),
            );
        }
        Ok(PostScriptSubmitFormFile::Direct(file.to_vec()))
    }

    fn action_file(&self, value: Option<&Value>, context: &str) -> Result<Vec<u8>, String> {
        let value = value.ok_or_else(|| format!("pdfmark {context} requires /F"))?;
        let bytes = self.pdfmark_string(value)?;
        if bytes.is_empty() {
            return Err(format!(
                "pdfmark {context} /F requires a nonempty file string"
            ));
        }
        Ok(bytes.to_vec())
    }

    fn remote_destination(&self, value: &Value) -> Result<(RemoteDestination, usize), String> {
        match value {
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                let Some((page, operands)) = values.split_first() else {
                    return Err("pdfmark /GoToR action /D requires a page index and view".into());
                };
                let Value::Int(page) = page else {
                    return Err(
                        "pdfmark /GoToR action /D page index requires a nonnegative integer".into(),
                    );
                };
                let index = u32::try_from(*page).map_err(|_| {
                    "pdfmark /GoToR action /D page index requires a nonnegative integer".to_string()
                })?;
                let view = self.start_view(operands)?;
                Ok((
                    RemoteDestination::Page { index, view },
                    32 + values.len() * 8,
                ))
            }
            Value::String(..) | Value::Name(_, false) => {
                let name = self.destination_name(value)?;
                let bytes = name.len();
                Ok((RemoteDestination::Named(name), bytes))
            }
            _ => Err(
                "pdfmark /GoToR action /D requires a destination name or page destination array"
                    .into(),
            ),
        }
    }

    fn remote_structure_destination(
        &self,
        value: &Value,
        context: &str,
    ) -> Result<RemoteStructureDestination, String> {
        let values = self
            .pdfmark_array(value)
            .map_err(|_| format!("{context} requires an [identifier view] array"))?;
        let Some((identifier, operands)) = values.split_first() else {
            return Err(format!("{context} requires an identifier string and view"));
        };
        let id = match identifier {
            Value::String(..) => self.pdfmark_string(identifier)?.to_vec(),
            _ => return Err(format!("{context} requires a string identifier")),
        };
        if id.is_empty() {
            return Err(format!("{context} identifier must not be empty"));
        }
        let view = self.start_view_for(operands, context)?;
        Ok(RemoteStructureDestination { id, view })
    }

    fn action_structure_destination(
        &self,
        value: &Value,
        context: &str,
    ) -> Result<NamedActionStructure, String> {
        let values = self
            .pdfmark_array(value)
            .map_err(|_| format!("{context} requires a [{{StructElem}} view] array"))?;
        let Some((target, operands)) = values.split_first() else {
            return Err(format!("{context} requires a structure element and view"));
        };
        let target = self
            .structure_object_name(target)
            .map_err(|_| format!("{context} requires a {{name}} structure element reference"))?;
        let view = self.start_view_for(operands, context)?;
        Ok(NamedActionStructure { target, view })
    }

    fn start_view(&self, values: &[Value]) -> Result<latech_core::pdf_catalog::StartView, String> {
        self.start_view_for(values, "pdfmark page destination")
    }

    fn start_view_for(
        &self,
        values: &[Value],
        context: &str,
    ) -> Result<latech_core::pdf_catalog::StartView, String> {
        let Some((kind, operands)) = values.split_first() else {
            return Err(format!("{context} requires a view"));
        };
        let Value::Name(kind, false) = kind else {
            return Err(format!("{context} requires a literal view name"));
        };
        if !matches!(
            kind.as_ref(),
            "Fit" | "FitB" | "FitH" | "FitV" | "FitBH" | "FitBV" | "XYZ" | "FitR"
        ) {
            return Err(format!("unsupported {context} view /{kind}"));
        }
        let mut coords = Vec::with_capacity(operands.len());
        for operand in operands {
            coords.push(match operand {
                Value::Null => None,
                Value::Int(number) => Some(*number as f64),
                Value::Real(number) => Some(*number),
                _ => {
                    return Err(format!("{context} view operands must be numbers or null"));
                }
            });
        }
        latech_core::pdf_catalog::StartView::from_pdf_view(kind, &coords)
            .map_err(|detail| format!("{context}: {detail}"))
    }

    fn launch_win(&self, fields: &BTreeMap<Rc<str>, Value>) -> Result<PdfLaunchWin, String> {
        for key in fields.keys() {
            if !matches!(key.as_ref(), "F" | "P" | "O") {
                return Err(format!(
                    "unsupported pdfmark /Launch action /Win key /{key}"
                ));
            }
        }
        let file = match fields.get("F") {
            None => None,
            Some(value) => {
                let bytes = self.pdfmark_string(value)?;
                if bytes.is_empty() {
                    return Err(
                        "pdfmark /Launch action /Win /F requires a nonempty file string".into(),
                    );
                }
                Some(Rc::from(bytes))
            }
        };
        let parameter = fields
            .get("P")
            .map(|value| self.pdfmark_string(value).map(Rc::from))
            .transpose()?;
        let operation = match fields.get("O") {
            None => None,
            Some(value) => Some(match name(value)? {
                "Open" => PdfLaunchOperation::Open,
                "Print" => PdfLaunchOperation::Print,
                other => {
                    return Err(format!(
                        "unsupported pdfmark /Launch action /Win /O /{other}"
                    ));
                }
            }),
        };
        if file.is_none() && parameter.is_none() && operation.is_none() {
            return Err("pdfmark /Launch action /Win dictionary must not be empty".into());
        }
        Ok(PdfLaunchWin {
            file,
            parameter,
            operation,
        })
    }

    fn parse_action_next(
        &self,
        value: &Value,
        depth: usize,
    ) -> Result<(Vec<ActionStep>, usize), String> {
        match value {
            Value::Array(_, true) => {
                let name = self.structure_object_name(value)?;
                let bytes = name.len() + 16;
                Ok((vec![ActionStep::PostScriptObject(name)], bytes))
            }
            Value::Dict(id) => {
                let (action, bytes) =
                    self.parse_action_fields(&self.dictionaries[*id].value, depth + 1)?;
                Ok((vec![ActionStep::PostScript(Box::new(action))], bytes + 16))
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                if values.is_empty() || values.len() > 64 {
                    return Err(
                        "pdfmark /Next array requires 1..=64 action dictionaries or {name} action references"
                            .into(),
                    );
                }
                let mut next = Vec::with_capacity(values.len());
                let mut bytes = 0usize;
                for value in values {
                    match value {
                        Value::Dict(id) => {
                            let (action, child_bytes) = self
                                .parse_action_fields(&self.dictionaries[*id].value, depth + 1)?;
                            next.push(ActionStep::PostScript(Box::new(action)));
                            bytes = bytes.saturating_add(child_bytes + 16);
                        }
                        Value::Array(_, true) => {
                            let name = self.structure_object_name(value)?;
                            bytes = bytes.saturating_add(name.len() + 16);
                            next.push(ActionStep::PostScriptObject(name));
                        }
                        _ => {
                            return Err(
                                "pdfmark /Next array entries must be action dictionaries or {name} action references"
                                    .into(),
                            );
                        }
                    }
                }
                Ok((next, bytes))
            }
            _ => Err(
                "pdfmark /Next requires an action dictionary or an array of action dictionaries or {name} action references"
                    .into(),
            ),
        }
    }

    fn article(
        &self,
        mut fields: Fields<'_>,
        current_page: Option<usize>,
    ) -> Result<(PdfMark, usize), String> {
        let title = self.article_title(fields.require("Title")?, "pdfmark /ARTICLE /Title")?;
        let rect = self.numeric_array(fields.require("Rect")?)?;
        let rect = self.pdfmark_rect(rect)?;
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Err("/ARTICLE pdfmark requires a nonempty /Rect".into());
        }
        let page_index = fields
            .0
            .remove("Page")
            .map(page_number)
            .transpose()?
            .or(current_page)
            .ok_or("/ARTICLE pdfmark without /Page must run on an active page")?;
        let mut metadata = BTreeMap::new();
        let mut metadata_bytes = 0usize;
        for key in ["Author", "Subject", "Keywords", "Creator", "Producer"] {
            if let Some(value) = fields.0.remove(key) {
                let bytes = self.article_text(value, &format!("pdfmark /ARTICLE /{key}"))?;
                metadata_bytes += bytes.len() + key.len() + 16;
                metadata.insert(key.to_owned(), ArticleInfoValue::Text(bytes));
            }
        }
        for key in ["CreationDate", "ModDate"] {
            if let Some(value) = fields.0.remove(key) {
                let bytes = self.pdfmark_string(value)?;
                PdfDate::new(bytes, &format!("pdfmark /ARTICLE /{key}"))?;
                metadata_bytes += bytes.len() + key.len() + 16;
                metadata.insert(key.to_owned(), ArticleInfoValue::Text(bytes.to_vec()));
            }
        }
        if let Some(value) = fields.0.remove("Trapped") {
            let trapped = match name(value)? {
                "True" => "True",
                "False" => "False",
                "Unknown" => "Unknown",
                _ => {
                    return Err(
                        "pdfmark /ARTICLE /Trapped requires /True, /False or /Unknown".into(),
                    );
                }
            };
            metadata_bytes += 24;
            metadata.insert("Trapped".to_owned(), ArticleInfoValue::Name(trapped));
        }
        let remaining = std::mem::take(&mut fields.0);
        for (key, value) in remaining {
            if key.is_empty()
                || key.len() > 64
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            {
                return Err(format!("unsupported pdfmark /ARTICLE key /{key}"));
            }
            if matches!(value, Value::Dict(_)) {
                return Err(format!(
                    "pdfmark /ARTICLE metadata /{key} does not support dictionary values"
                ));
            }
            let bytes = self.article_text(value, &format!("pdfmark /ARTICLE metadata /{key}"))?;
            metadata_bytes += bytes.len() + key.len() + 16;
            metadata.insert(key.to_string(), ArticleInfoValue::Text(bytes));
        }
        fields.finish()?;
        let bytes = title.len() + metadata_bytes + 128;
        let key = PdfThreadKey::Named(Rc::from(title));
        Ok((
            PdfMark::ArticleBead {
                page_index,
                rect,
                key,
                metadata: (!metadata.is_empty()).then_some(metadata),
            },
            bytes,
        ))
    }

    fn article_title(&self, value: &Value, field: &str) -> Result<Vec<u8>, String> {
        let bytes = self.pdfmark_string(value)?;
        if bytes.is_empty() {
            return Err(format!("{field} requires a nonempty text string"));
        }
        if bytes.len() > 255 {
            return Err(format!("{field} exceeds 255 bytes"));
        }
        PdfTextString::new(bytes, field)?;
        Ok(bytes.to_vec())
    }

    fn article_text(&self, value: &Value, field: &str) -> Result<Vec<u8>, String> {
        let bytes = self.pdfmark_string(value)?;
        PdfTextString::new(bytes, field)?;
        Ok(bytes.to_vec())
    }

    fn article_bead_target(&self, value: &Value) -> Result<ArticleBeadTarget, String> {
        if let Value::Int(number) = value
            && let Ok(index) = u32::try_from(*number)
        {
            return Ok(ArticleBeadTarget::Index(index));
        }
        if matches!(value, Value::Array(_, true)) {
            let name = self.structure_object_name(value).map_err(|_| {
                "pdfmark /Thread action /B bead reference requires a {name} object reference"
                    .to_string()
            })?;
            return Ok(ArticleBeadTarget::Indirect(name));
        }
        Err("pdfmark /Thread action /B requires a nonnegative integer bead index".into())
    }

    fn article_action_from_dest(
        &self,
        dest: &Value,
        file: Option<&Value>,
        context: &str,
    ) -> Result<(ArticleAction, usize), String> {
        let destination = match dest {
            Value::String(..) => {
                let title = self.article_title(dest, &format!("{context} /Dest"))?;
                ArticleDestination::Title(title)
            }
            Value::Int(number) => {
                let index = u32::try_from(*number)
                    .map_err(|_| format!("{context} /Dest integer must be nonnegative"))?;
                ArticleDestination::Index(index)
            }
            _ => {
                return Err(format!(
                    "{context} /Dest requires a thread title string or nonnegative article index"
                ));
            }
        };
        let file = file
            .map(|value| {
                let bytes = self.pdfmark_string(value)?;
                if bytes.is_empty() {
                    return Err(format!("{context} /File requires a nonempty file string"));
                }
                Ok::<_, String>(bytes.to_vec())
            })
            .transpose()?;
        let destination_bytes = match &destination {
            ArticleDestination::Title(title) => title.len(),
            ArticleDestination::Index(_) => 16,
        };
        let bytes = destination_bytes + file.as_ref().map_or(0, Vec::len) + 64;
        Ok((
            ArticleAction {
                destination,
                file,
                bead: None,
            },
            bytes,
        ))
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
        let count = match fields.0.remove("Count") {
            None => 0,
            Some(Value::Int(count)) => *count,
            Some(_) => return Err("pdfmark /OUT /Count requires a 32-bit integer".into()),
        };
        let color = match (fields.0.remove("C"), fields.0.remove("Color")) {
            (Some(_), Some(_)) => {
                return Err("pdfmark /OUT cannot combine /C and /Color".into());
            }
            (Some(value), None) | (None, Some(value)) => {
                let rgb = self.numeric_array(value)?;
                if rgb.into_iter().any(|n| !(0.0..=1.0).contains(&n)) {
                    return Err("pdfmark /Color components must be in 0..1".into());
                }
                Some(rgb)
            }
            (None, None) => None,
        };
        let flags: Option<u32> = fields
            .0
            .remove("F")
            .map(|value| match value {
                Value::Int(flags) => u32::try_from(*flags).map_err(|_| {
                    "pdfmark /OUT /F requires a nonnegative 32-bit integer".to_string()
                }),
                _ => Err("pdfmark /OUT /F requires a nonnegative 32-bit integer".to_string()),
            })
            .transpose()?;
        let action = fields.0.remove("Action");
        let dest = fields.0.remove("Dest");
        let file = fields.0.remove("File");
        let title = self.pdfmark_string(fields.require("Title")?)?.to_vec();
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
        let (target, action_has_type, action_next, named_action_structure, target_bytes) = match (
            action, dest,
        ) {
            (None, Some(value)) => {
                if file.is_some() {
                    return Err("/OUT pdfmark /File requires /Action /Article".into());
                }
                let target = self.destination_name(value)?;
                let len = target.len();
                (LinkTarget::Named(target), false, Vec::new(), None, len)
            }
            (Some(action), dest) => {
                if matches!(&action, Value::Name(name, false) if name.as_ref() == "Article") {
                    let dest = dest.ok_or("/OUT pdfmark /Action /Article requires /Dest")?;
                    let (action, bytes) =
                        self.article_action_from_dest(dest, file, "/OUT pdfmark /Action /Article")?;
                    (LinkTarget::Article(action), false, Vec::new(), None, bytes)
                } else if matches!(&action, Value::Name(name, false) if name.as_ref() == "GoTo") {
                    if file.is_some() {
                        return Err("/OUT pdfmark /File requires /Action /Article".into());
                    }
                    let dest = dest.ok_or("pdfmark requires /Dest")?;
                    let target = self.destination_name(dest)?;
                    let len = target.len();
                    (LinkTarget::Named(target), false, Vec::new(), None, len)
                } else if matches!(&action, Value::Dict(_) | Value::Array(_, true)) {
                    if dest.is_some() || file.is_some() {
                        return Err(
                            "/OUT pdfmark action dictionary cannot be combined with /Dest or /File"
                                .into(),
                        );
                    }
                    let (action, bytes) = self.action_dictionary(action)?;
                    (
                        action.target,
                        action.has_type,
                        action.next,
                        action.named_action_structure,
                        bytes,
                    )
                } else {
                    return Err(
                            "unsupported /OUT pdfmark action: expected /GoTo, /Article or an action dictionary or {name} reference"
                                .into(),
                        );
                }
            }
            (None, None) => return Err("pdfmark requires /Dest".into()),
        };
        let structure_bytes = match &structure_element {
            Some(OutlineStructureElement::Named(name)) => name.len(),
            _ => 0,
        };
        let attribute_bytes = usize::from(color.is_some()) * 40 + usize::from(flags.is_some()) * 16;
        let bytes = title.len() + target_bytes + structure_bytes + attribute_bytes;
        Ok((
            PdfMark::Outline(Outline {
                title,
                target,
                structure: None,
                action_structure: None,
                named_action_structure,
                action_has_type,
                action_next,
                count,
                validate_count: true,
                flags,
                color,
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

fn check_action_keys(
    fields: &BTreeMap<Rc<str>, Value>,
    subtype: &str,
    allowed: &[&str],
) -> Result<(), String> {
    for key in fields.keys() {
        if !allowed.contains(&key.as_ref()) {
            return Err(format!("unsupported pdfmark /{subtype} action key /{key}"));
        }
    }
    Ok(())
}

fn optional_bool(
    fields: &BTreeMap<Rc<str>, Value>,
    key: &str,
    context: &str,
) -> Result<Option<bool>, String> {
    match fields.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("pdfmark {context} /{key} requires a boolean")),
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

fn push_pdf_hex_string(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for &byte in bytes {
        out.extend_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    out.push(b'>');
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
