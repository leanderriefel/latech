//! Document-level pdfTeX catalog entries. Incoming PDF syntax never passes
//! through to the writer without validation and re-encoding.
use super::links::{self, PdfAction, PdfActionStep, PdfActionStructureDestination};
use super::objects::PdfEntries;
use super::syntax::{Dictionary, SourceRef, Syntax, Value};
use super::{Budget, PdfResult, form};
use crate::{Origin, PdfVersion};
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::rc::Rc;

const MAX_ACRO_FORM_FIELDS: usize = 4096;
const MAX_ACRO_FORM_XFA_PACKETS: usize = 64;
const MAX_ACRO_FORM_XFA_NAME_BYTES: usize = 255;

mod ocg;
pub use ocg::{
    PdfOcBaseState, PdfOcConfiguration, PdfOcConfigurationSource, PdfOcIntent, PdfOcListMode,
    PdfOcMembership, PdfOcOrderEntry, PdfOcOrderList, PdfOcProperties, PdfOcPropertiesSource,
    PdfOcPropertyList, PdfOcRadioGroups, PdfOcReferenceList, PdfOcUsageApplication,
    PdfOcUsageEvent, PdfOcUsageList, PdfOcVisibilityExpression, PdfOcVisibilityPolicy,
};

pub(super) fn parse_oc_properties(
    dictionary: &Dictionary<SourceRef>,
) -> PdfResult<PdfOcProperties> {
    ocg::parse_oc_properties(dictionary)
}

pub(super) fn parse_oc_configuration_dictionary(
    dictionary: &Dictionary<SourceRef>,
) -> PdfResult<PdfOcConfiguration> {
    ocg::parse_configuration(dictionary, "PDF OC configuration object")
}

pub(super) fn parse_oc_reference_array(
    values: &[Value],
    field: &str,
    unique: bool,
) -> PdfResult<Vec<u32>> {
    ocg::parse_ocg_array(values, field, unique)
}

pub(super) fn parse_oc_order_array(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfOcOrderEntry>> {
    ocg::parse_oc_order_array(values, field)
}

pub(super) fn parse_oc_rb_groups_array(values: &[Value], field: &str) -> PdfResult<Vec<Vec<u32>>> {
    ocg::parse_oc_rb_groups_array(values, field)
}

pub(super) fn parse_oc_usage_array(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfOcUsageApplication>> {
    ocg::parse_oc_usage_array(values, field)
}

pub(super) fn parse_ocmd_dictionary(
    dictionary: &Dictionary<SourceRef>,
    allow_references: bool,
    field: &str,
) -> PdfResult<PdfOcMembership> {
    ocg::parse_ocmd_dictionary(dictionary, allow_references, field)
}

pub(super) fn parse_oc_property_list(
    dictionary: &Dictionary<SourceRef>,
    allow_references: bool,
    field: &str,
) -> PdfResult<PdfOcPropertyList> {
    ocg::parse_oc_property_list(dictionary, allow_references, field)
}

pub(super) fn validate_ocg_dictionary(dictionary: &Dictionary<SourceRef>) -> PdfResult<()> {
    ocg::validate_ocg_dictionary(dictionary)
}

#[derive(Clone, Copy)]
pub enum PageMode {
    UseNone,
    UseOutlines,
    UseThumbs,
    FullScreen,
    UseOc,
    UseAttachments,
}

impl PageMode {
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::UseNone,
            Self::UseOutlines,
            Self::UseThumbs,
            Self::FullScreen,
            Self::UseOc,
            Self::UseAttachments,
        ]
        .into_iter()
        .find(|mode| mode.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::UseNone => "UseNone",
            Self::UseOutlines => "UseOutlines",
            Self::UseThumbs => "UseThumbs",
            Self::FullScreen => "FullScreen",
            Self::UseOc => "UseOC",
            Self::UseAttachments => "UseAttachments",
        }
    }
}

#[derive(Clone, Default)]
pub struct PdfCatalog {
    pub page_mode: Option<PageMode>,
    pub language: Option<Rc<[u8]>>,
    pub metadata: Option<MetadataRef>,
    pub page_labels: Option<Vec<PageLabel>>,
    pub open_action: Option<OpenAction>,
    pub(crate) open_action_origin: Option<Origin>,
    pub optional_content: Option<PdfOcPropertiesSource>,
    pub acro_form: Option<PdfAcroFormSource>,
    direct: Vec<Dictionary<SourceRef>>,
    pub(super) linked: Vec<(CatalogKey, u32)>,
    minimum_version: Option<PdfVersion>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CatalogKey {
    AssociatedFiles,
    MarkInfo,
    StructTreeRoot,
}

impl CatalogKey {
    pub fn name(self) -> &'static str {
        match self {
            Self::AssociatedFiles => "AF",
            Self::MarkInfo => "MarkInfo",
            Self::StructTreeRoot => "StructTreeRoot",
        }
    }
}

#[derive(Clone, Copy)]
pub struct MetadataRef {
    pub object: u32,
    pub(crate) origin: Origin,
}

#[derive(Clone)]
pub struct PageLabel {
    pub index: u32,
    pub has_type: bool,
    pub style: Option<Box<str>>,
    pub prefix: Option<Rc<[u8]>>,
    pub start: Option<NonZeroU32>,
}

#[derive(Clone, Debug)]
pub struct PdfAcroForm {
    pub fields: PdfAcroFormFields,
    pub calculation_order: Option<PdfAcroFormFields>,
    pub default_resources: Option<PdfEntries>,
    pub default_appearance: Option<Rc<[u8]>>,
    pub need_appearances: Option<bool>,
    pub sig_flags: Option<u32>,
    pub quadding: Option<u32>,
    pub xfa: Option<PdfAcroFormXfa>,
}

#[derive(Clone, Debug)]
pub enum PdfAcroFormFields {
    /// Generation-zero references to emitted field/widget objects.
    Direct(Vec<u32>),
    /// Generation-zero reference to an emitted source array object.
    Object(u32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PdfAcroFormXfaPacket {
    pub name: Rc<[u8]>,
    pub stream: u32,
}

#[derive(Clone, Debug)]
pub enum PdfAcroFormXfa {
    /// Direct array of name/stream pairs.
    Packets(Vec<PdfAcroFormXfaPacket>),
    /// Generation-zero reference to an emitted XFA stream or packet array.
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfAcroFormSource {
    Direct(Box<PdfAcroForm>),
    Object(u32),
}

#[derive(Clone)]
pub enum OpenAction {
    Page {
        index: usize,
        view: StartView,
    },
    Named(Rc<[u8]>),
    Numeric(u32),
    PageSource {
        source: u32,
        view: StartView,
    },
    GoToSource {
        has_type: bool,
        destination: GoToSourceDestination,
        structure: Option<PdfActionStructureDestination>,
        next: Vec<PdfActionStep>,
    },
    Action {
        has_type: bool,
        action: PdfAction,
    },
    ActionObject(u32),
}

#[derive(Clone)]
pub enum GoToSourceDestination {
    PageSource { source: u32, view: StartView },
    Named(Rc<[u8]>),
    Numeric(u32),
    Object(u32),
}

#[derive(Clone)]
pub struct SourceStructureDestination {
    pub source: u32,
    pub view: StartView,
}

#[derive(Clone, Debug)]
pub struct StartView(Rc<[u8]>);

impl StartView {
    pub fn encoded(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn parse(text: &[u8], budget: &mut Budget) -> PdfResult<Self> {
        let mut syntax = Syntax::new(text, 0);
        let kind = syntax.value(budget)?;
        let Value::Name(name) = &kind else {
            return Err("expected a PDF view name".into());
        };
        let count = view_operand_count(name).ok_or_else(|| {
            format!(
                "unsupported PDF opening view /{}",
                String::from_utf8_lossy(name)
            )
        })?;
        let mut operands = Vec::with_capacity(count);
        // Hyperref's pdfstartview writes bare names such as /FitH.
        while !syntax.at_end() {
            if operands.len() == count {
                return Err(syntax.error("unexpected text after PDF opening view"));
            }
            operands.push(syntax.value(budget)?);
        }
        if !operands.is_empty() && operands.len() != count {
            return Err(syntax.error("PDF opening view has the wrong number of operands"));
        }
        Self::from_parts(&kind, &operands)
    }

    /// Build a validated opening view from a literal view name and its
    /// optional numeric operands (`None` encodes a PDF null).
    pub fn from_pdf_view(kind: &str, operands: &[Option<f64>]) -> Result<Self, String> {
        let count = view_operand_count(kind.as_bytes())
            .ok_or_else(|| format!("unsupported PDF opening view /{kind}"))?;
        if operands.len() != count {
            return Err("PDF opening view has the wrong number of operands".into());
        }
        let mut values = Vec::with_capacity(count + 1);
        values.push(Value::Name(Rc::from(kind.as_bytes())));
        for (index, operand) in operands.iter().enumerate() {
            let value = match operand {
                None => Value::Null,
                Some(number) => {
                    let zoom = kind == "XYZ" && index == 2;
                    if !number.is_finite()
                        || number.abs() > f64::from(f32::MAX)
                        || (zoom && *number < 0.0)
                    {
                        return Err("invalid PDF opening view coordinate or zoom".into());
                    }
                    if number.fract() == 0.0
                        && *number >= i64::MIN as f64
                        && *number <= i64::MAX as f64
                    {
                        Value::Integer(*number as i64)
                    } else {
                        let mut bytes = number.to_string().into_bytes();
                        if bytes.iter().any(|byte| matches!(byte, b'e' | b'E')) {
                            bytes = format!("{number:.12}")
                                .trim_end_matches('0')
                                .trim_end_matches('.')
                                .as_bytes()
                                .to_vec();
                        }
                        Value::Real(Rc::from(bytes))
                    }
                }
            };
            values.push(value);
        }
        Self::from_values(&values, "PDF view").map_err(|error| error.to_string())
    }

    pub(super) fn from_values(values: &[Value], field: &str) -> PdfResult<Self> {
        let Some((kind, operands)) = values.split_first() else {
            return Err(format!("{field} requires a PDF view"));
        };
        let Value::Name(name) = kind else {
            return Err(format!("{field} requires a PDF view name"));
        };
        let count = view_operand_count(name).ok_or_else(|| {
            format!(
                "unsupported PDF opening view /{}",
                String::from_utf8_lossy(name)
            )
        })?;
        if !operands.is_empty() && operands.len() != count {
            return Err(format!("{field} has the wrong number of view operands"));
        }
        Self::from_parts(kind, operands)
    }

    fn from_parts(kind: &Value, operands: &[Value]) -> PdfResult<Self> {
        let Value::Name(name) = kind else {
            return Err("expected a PDF view name".into());
        };
        let mut view = Vec::new();
        form::encode_value(kind, no_reference, &mut view)?;
        for (index, operand) in operands.iter().enumerate() {
            let valid = match operand {
                Value::Null => name.as_ref() != b"FitR",
                _ => operand.numeric().is_some_and(|number| {
                    let zoom = name.as_ref() == b"XYZ" && index == 2;
                    number.abs() <= f64::from(f32::MAX) && (!zoom || number >= 0.0)
                }),
            };
            if !valid {
                return Err("invalid PDF opening view coordinate or zoom".into());
            }
            view.push(b' ');
            form::encode_value(operand, no_reference, &mut view)?;
        }
        Ok(Self(view.into()))
    }
}

fn view_operand_count(name: &[u8]) -> Option<usize> {
    match name {
        b"Fit" | b"FitB" => Some(0),
        b"FitH" | b"FitV" | b"FitBH" | b"FitBV" => Some(1),
        b"XYZ" => Some(3),
        b"FitR" => Some(4),
        _ => None,
    }
}

fn source_reference(value: &Value, field: &str) -> PdfResult<u32> {
    match value {
        Value::Ref(reference) if reference.generation == 0 => Ok(reference.number),
        Value::Ref(_) => Err(format!("{field} requires generation zero")),
        _ => Err(format!("{field} requires an indirect reference")),
    }
}

fn source_object_ref(reference: SourceRef, field: &str) -> PdfResult<u32> {
    if reference.generation != 0 {
        return Err(format!("{field} requires generation zero"));
    }
    if reference.number == 0 {
        return Err(format!("{field} must be positive"));
    }
    Ok(reference.number)
}

fn source_page_destination(values: &[Value], field: &str) -> PdfResult<(u32, StartView)> {
    let Some((page, operands)) = values.split_first() else {
        return Err(format!("{field} requires a page reference and view"));
    };
    let source = source_reference(page, field)?;
    let view = StartView::from_values(operands, field)?;
    Ok((source, view))
}

pub(super) fn source_structure_destination(
    values: &[Value],
    field: &str,
) -> PdfResult<SourceStructureDestination> {
    let Some((element, operands)) = values.split_first() else {
        return Err(format!("{field} requires a structure element and view"));
    };
    let source = source_reference(element, field)?;
    let view = StartView::from_values(operands, field)?;
    Ok(SourceStructureDestination { source, view })
}

fn direct_open_action(value: &Value) -> PdfResult<(OpenAction, bool)> {
    match value {
        Value::Array(values) => {
            let (source, view) = source_page_destination(values, "PDF catalog /OpenAction")?;
            Ok((OpenAction::PageSource { source, view }, false))
        }
        Value::Ref(reference) => Ok((
            OpenAction::ActionObject(source_object_ref(
                *reference,
                "PDF catalog /OpenAction action reference",
            )?),
            false,
        )),
        Value::Dict(action) if !action.is_name(b"S", b"GoTo") => {
            let has_type = action.is_name(b"Type", b"Action");
            let action = links::action_target(action)
                .map_err(|error| format!("PDF catalog /OpenAction: {error}"))?;
            Ok((OpenAction::Action { has_type, action }, false))
        }
        Value::Dict(action) => {
            let mut has_type = false;
            let mut destination = None;
            let mut structure = None;
            let mut next = Vec::new();
            for (key, value) in action.entries() {
                match (key.as_ref(), value) {
                    (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {
                        has_type = true;
                    }
                    (b"S", Value::Name(name)) if name.as_ref() == b"GoTo" => {}
                    (b"D", Value::Array(values)) => {
                        let (source, view) =
                            source_page_destination(values, "PDF catalog /OpenAction /D")?;
                        destination = Some(GoToSourceDestination::PageSource { source, view });
                    }
                    (b"D", Value::String(name)) if !name.is_empty() => {
                        destination = Some(GoToSourceDestination::Named(Rc::clone(name)));
                    }
                    (b"D", Value::Ref(reference)) => {
                        destination = Some(GoToSourceDestination::Object(source_object_ref(
                            *reference,
                            "PDF catalog /OpenAction /D destination reference",
                        )?));
                    }
                    (b"SD", Value::Array(values)) => {
                        let destination = source_structure_destination(
                            values,
                            "PDF catalog /OpenAction /SD",
                        )?;
                        structure = Some(PdfActionStructureDestination::Inline {
                            source: destination.source,
                            view: destination.view,
                        });
                    }
                    (b"SD", Value::Ref(reference)) => {
                        structure = Some(PdfActionStructureDestination::Object(source_object_ref(
                            *reference,
                            "PDF catalog /OpenAction /SD reference",
                        )?));
                    }
                    (b"Next", value) => next = links::parse_next_actions(value, 0)?,
                    _ => {
                        return Err(
                            "unsupported or invalid PDF catalog /OpenAction dictionary".into()
                        );
                    }
                }
            }
            if !action.is_name(b"S", b"GoTo") {
                return Err("PDF catalog /OpenAction requires /S /GoTo".into());
            }
            let destination = destination.ok_or(
                "PDF catalog /OpenAction requires a page destination array, named /D or destination object reference",
            )?;
            Ok((
                OpenAction::GoToSource {
                    has_type,
                    destination,
                    structure: structure.clone(),
                    next,
                },
                structure.is_some(),
            ))
        }
        _ => Err(
            "PDF catalog /OpenAction requires a page destination array, /GoTo dictionary or action object reference".into(),
        ),
    }
}

fn no_reference(_: &SourceRef) -> PdfResult<u32> {
    Err("indirect object references are unsupported in PDF catalog attributes".into())
}

pub(super) fn parse_acro_form(
    dictionary: &Dictionary<SourceRef>,
    budget: &mut Budget,
) -> PdfResult<PdfAcroForm> {
    let mut fields = None;
    let mut calculation_order = None;
    let mut default_resources = None;
    let mut default_appearance = None;
    let mut need_appearances = None;
    let mut sig_flags = None;
    let mut quadding = None;
    let mut xfa = None;
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Fields", Value::Array(values)) => {
                fields = Some(PdfAcroFormFields::Direct(parse_acro_form_references(
                    values, "/Fields",
                )?));
            }
            (b"Fields", Value::Ref(reference)) => {
                fields = Some(PdfAcroFormFields::Object(source_object_ref(
                    *reference,
                    "PDF AcroForm /Fields reference",
                )?));
            }
            (b"Fields", _) => {
                return Err("PDF AcroForm /Fields requires an array or indirect reference".into());
            }
            (b"CO", Value::Array(values)) => {
                calculation_order = Some(PdfAcroFormFields::Direct(parse_acro_form_references(
                    values, "/CO",
                )?));
            }
            (b"CO", Value::Ref(reference)) => {
                calculation_order = Some(PdfAcroFormFields::Object(source_object_ref(
                    *reference,
                    "PDF AcroForm /CO reference",
                )?));
            }
            (b"CO", _) => {
                return Err("PDF AcroForm /CO requires an array or indirect reference".into());
            }
            (b"DR", Value::Dict(resources)) => {
                validate_acro_form_resources(resources)?;
                default_resources = Some(PdfEntries::from_dictionary(
                    resources.clone(),
                    None,
                    budget,
                )?);
            }
            (b"DR", _) => return Err("PDF AcroForm /DR requires a dictionary".into()),
            (b"DA", Value::String(contents)) => {
                default_appearance = Some(Rc::clone(contents));
            }
            (b"DA", _) => return Err("PDF AcroForm /DA requires a string".into()),
            (b"NeedAppearances", Value::Bool(value)) => need_appearances = Some(*value),
            (b"NeedAppearances", _) => {
                return Err("PDF AcroForm /NeedAppearances requires a boolean".into());
            }
            (b"SigFlags", Value::Integer(flags)) if (0..=3).contains(flags) => {
                sig_flags = Some(*flags as u32);
            }
            (b"SigFlags", _) => {
                return Err("PDF AcroForm /SigFlags requires an integer 0..=3".into());
            }
            (b"Q", Value::Integer(value)) if (0..=2).contains(value) => {
                quadding = Some(*value as u32);
            }
            (b"Q", _) => return Err("PDF AcroForm /Q requires 0, 1 or 2".into()),
            (b"XFA", value) => {
                xfa = Some(parse_acro_form_xfa(value, "PDF AcroForm /XFA")?);
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF AcroForm entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    let fields = fields.ok_or("PDF AcroForm requires /Fields")?;
    Ok(PdfAcroForm {
        fields,
        calculation_order,
        default_resources,
        default_appearance,
        need_appearances,
        sig_flags,
        quadding,
        xfa,
    })
}

pub(super) fn parse_acro_form_xfa(value: &Value, field: &str) -> PdfResult<PdfAcroFormXfa> {
    match value {
        Value::Array(values) => Ok(PdfAcroFormXfa::Packets(parse_acro_form_xfa_packets(
            values, field,
        )?)),
        Value::Ref(reference) => Ok(PdfAcroFormXfa::Object(source_object_ref(
            *reference,
            &format!("{field} reference"),
        )?)),
        _ => Err(format!(
            "{field} requires a stream reference or an array of name/stream pairs"
        )),
    }
}

pub(super) fn parse_acro_form_xfa_packets(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfAcroFormXfaPacket>> {
    let (pairs, tail) = values.as_chunks::<2>();
    if pairs.is_empty() || pairs.len() > MAX_ACRO_FORM_XFA_PACKETS || !tail.is_empty() {
        return Err(format!(
            "{field} requires 1..={MAX_ACRO_FORM_XFA_PACKETS} name/stream pairs"
        ));
    }
    let mut packets = Vec::with_capacity(pairs.len());
    let mut names = BTreeSet::new();
    for [name, stream] in pairs {
        let Value::String(name) = name else {
            return Err(format!("{field} packet names require strings"));
        };
        if name.is_empty() || name.len() > MAX_ACRO_FORM_XFA_NAME_BYTES || name.contains(&0) {
            return Err(format!(
                "{field} packet names must contain 1..={MAX_ACRO_FORM_XFA_NAME_BYTES} bytes without NUL"
            ));
        }
        if !names.insert(Rc::clone(name)) {
            return Err(format!(
                "{field} repeats packet name {:?}",
                String::from_utf8_lossy(name)
            ));
        }
        let Value::Ref(reference) = stream else {
            return Err(format!(
                "{field} packet streams require indirect references"
            ));
        };
        let stream = source_object_ref(*reference, &format!("{field} packet reference"))?;
        packets.push(PdfAcroFormXfaPacket {
            name: Rc::clone(name),
            stream,
        });
    }
    Ok(packets)
}

const ACRO_FORM_RESOURCE_CATEGORIES: &[&[u8]] = &[
    b"ExtGState",
    b"ColorSpace",
    b"Pattern",
    b"Shading",
    b"XObject",
    b"Font",
    b"Properties",
];

fn validate_acro_form_resources(dictionary: &Dictionary<SourceRef>) -> PdfResult<()> {
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"ProcSet", Value::Array(values)) => {
                if values.is_empty()
                    || values.len() > 64
                    || !values
                        .iter()
                        .all(|value| matches!(value, Value::Name(name) if !name.is_empty()))
                {
                    return Err("PDF AcroForm /DR /ProcSet requires 1..=64 non-empty names".into());
                }
            }
            (key, Value::Dict(resources)) if ACRO_FORM_RESOURCE_CATEGORIES.contains(&key) => {
                validate_acro_form_resource_category(key, resources)?;
            }
            (key, Value::Ref(reference)) if ACRO_FORM_RESOURCE_CATEGORIES.contains(&key) => {
                source_object_ref(
                    *reference,
                    &format!(
                        "PDF AcroForm /DR /{} reference",
                        String::from_utf8_lossy(key)
                    ),
                )?;
            }
            (key, _) if ACRO_FORM_RESOURCE_CATEGORIES.contains(&key) => {
                return Err(format!(
                    "PDF AcroForm /DR /{} requires a dictionary or indirect reference",
                    String::from_utf8_lossy(key)
                ));
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF AcroForm /DR entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_acro_form_resource_category(
    category: &[u8],
    resources: &Dictionary<SourceRef>,
) -> PdfResult<()> {
    for (name, value) in resources.entries() {
        if name.is_empty() {
            return Err(format!(
                "PDF AcroForm /DR /{} requires non-empty resource names",
                String::from_utf8_lossy(category)
            ));
        }
        match value {
            Value::Name(name) if !name.is_empty() => {}
            Value::Dict(_) | Value::Array(_) | Value::Ref(_) => {}
            _ => {
                return Err(format!(
                    "PDF AcroForm /DR /{} entry /{} requires a name, dictionary, array or indirect reference",
                    String::from_utf8_lossy(category),
                    String::from_utf8_lossy(name)
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn parse_acro_form_references(values: &[Value], field: &str) -> PdfResult<Vec<u32>> {
    if values.is_empty() || values.len() > MAX_ACRO_FORM_FIELDS {
        return Err(format!(
            "PDF AcroForm {field} requires 1..={MAX_ACRO_FORM_FIELDS} field references"
        ));
    }
    let mut fields = Vec::with_capacity(values.len());
    let mut seen = BTreeSet::new();
    for value in values {
        let Value::Ref(reference) = value else {
            return Err(format!(
                "PDF AcroForm {field} entries require indirect field references"
            ));
        };
        let source = source_object_ref(*reference, &format!("PDF AcroForm {field} entry"))?;
        if !seen.insert(source) {
            return Err(format!(
                "PDF AcroForm {field} repeats field reference {source} 0 R"
            ));
        }
        fields.push(source);
    }
    Ok(fields)
}

impl PdfCatalog {
    pub fn minimum_version(&self) -> PdfVersion {
        self.minimum_version.unwrap_or(PdfVersion::V1_4)
    }

    /// Direct `/AcroForm /Fields` and `/CO` annotation references that must reserve IDs.
    pub fn annotation_references(&self) -> impl Iterator<Item = u32> + '_ {
        let form = match &self.acro_form {
            Some(PdfAcroFormSource::Direct(form)) => Some(form.as_ref()),
            Some(PdfAcroFormSource::Object(_)) | None => None,
        };
        let fields = form
            .map(|form| match &form.fields {
                PdfAcroFormFields::Direct(fields) => fields.as_slice(),
                PdfAcroFormFields::Object(_) => &[],
            })
            .unwrap_or(&[]);
        let calculation_order = form
            .and_then(|form| form.calculation_order.as_ref())
            .map(|order| match order {
                PdfAcroFormFields::Direct(order) => order.as_slice(),
                PdfAcroFormFields::Object(_) => &[],
            })
            .unwrap_or(&[]);
        fields.iter().chain(calculation_order).copied()
    }

    /// The remaining keys cannot overlap backend-managed catalog objects.
    pub fn encode_direct_entries(&self, out: &mut Vec<u8>) -> Result<(), String> {
        for dictionary in &self.direct {
            form::encode_entries(dictionary, no_reference, out)?;
        }
        Ok(())
    }

    pub(crate) fn append(
        &mut self,
        text: &[u8],
        origin: Origin,
        budget: &mut Budget,
    ) -> PdfResult<()> {
        let entries = Syntax::new(text, 0).attribute_entries(budget)?;
        let mut direct = Vec::new();
        for (key, value) in entries.entries() {
            let name = String::from_utf8_lossy(key);
            let duplicate = || format!("duplicate PDF catalog /{name}");
            let invalid = || format!("unsupported or invalid PDF catalog /{name}");
            match (key.as_ref(), value) {
                (b"PageMode", Value::Name(mode)) => {
                    let mode =
                        PageMode::from_name(&String::from_utf8_lossy(mode)).ok_or_else(invalid)?;
                    if self.page_mode.replace(mode).is_some() {
                        return Err(duplicate());
                    }
                    match mode {
                        PageMode::UseOc => self.require(PdfVersion::V1_5),
                        PageMode::UseAttachments => self.require(PdfVersion::V1_6),
                        _ => {}
                    }
                    continue;
                }
                (b"Lang", Value::String(language)) => {
                    if self.language.replace(Rc::clone(language)).is_some() {
                        return Err(duplicate());
                    }
                    continue;
                }
                (b"Metadata", Value::Ref(reference)) => {
                    if reference.generation != 0 {
                        return Err("PDF catalog /Metadata requires generation zero".into());
                    }
                    if self.metadata.is_some() {
                        return Err(duplicate());
                    }
                    self.metadata = Some(MetadataRef {
                        object: reference.number,
                        origin,
                    });
                    continue;
                }
                (b"AF" | b"MarkInfo" | b"StructTreeRoot", Value::Ref(reference)) => {
                    let field = match key.as_ref() {
                        b"AF" => CatalogKey::AssociatedFiles,
                        b"MarkInfo" => CatalogKey::MarkInfo,
                        _ => CatalogKey::StructTreeRoot,
                    };
                    if reference.generation != 0 {
                        return Err(format!("PDF catalog /{name} requires generation zero"));
                    }
                    if self.linked.iter().any(|&(existing, _)| existing == field) {
                        return Err(duplicate());
                    }
                    if field == CatalogKey::AssociatedFiles {
                        self.require(PdfVersion::V2_0);
                    }
                    self.linked.push((field, reference.number));
                    continue;
                }
                (b"PageLabels", Value::Dict(labels)) => {
                    if self.page_labels.is_some() {
                        return Err(duplicate());
                    }
                    self.page_labels = Some(page_labels(labels)?);
                    continue;
                }
                (b"PageLayout", Value::Name(layout)) => match layout.as_ref() {
                    b"SinglePage" | b"OneColumn" | b"TwoColumnLeft" | b"TwoColumnRight" => {}
                    b"TwoPageLeft" | b"TwoPageRight" => self.require(PdfVersion::V1_5),
                    _ => return Err(invalid()),
                },
                (b"URI", Value::Dict(uri)) => {
                    let [(base, Value::String(text))] = uri.entries() else {
                        return Err(invalid());
                    };
                    if **base != *b"Base"
                        || !text.is_ascii()
                        || text.iter().any(u8::is_ascii_control)
                    {
                        return Err(invalid());
                    }
                }
                (b"ViewerPreferences", Value::Dict(preferences)) => {
                    for (field, setting) in preferences.entries() {
                        self.require(viewer_preference(field, setting)?);
                    }
                }
                (b"OpenAction", value) => {
                    if self.open_action.is_some() {
                        return Err(duplicate());
                    }
                    let (action, requires_pdf_20) = direct_open_action(value)?;
                    if requires_pdf_20 {
                        self.require(PdfVersion::V2_0);
                    }
                    self.open_action = Some(action);
                    self.open_action_origin = Some(origin);
                    continue;
                }
                (b"OCProperties", Value::Dict(properties)) => {
                    if self.optional_content.is_some() {
                        return Err(duplicate());
                    }
                    let properties = Box::new(parse_oc_properties(properties)?);
                    self.optional_content = Some(PdfOcPropertiesSource::Direct(properties));
                    self.require(PdfVersion::V1_5);
                    continue;
                }
                (b"OCProperties", Value::Ref(reference)) => {
                    if self.optional_content.is_some() {
                        return Err(duplicate());
                    }
                    let source =
                        source_object_ref(*reference, "PDF catalog /OCProperties reference")?;
                    self.optional_content = Some(PdfOcPropertiesSource::Object(source));
                    self.require(PdfVersion::V1_5);
                    continue;
                }
                (b"OCProperties", _) => {
                    return Err(
                        "PDF catalog /OCProperties requires a dictionary or indirect reference"
                            .into(),
                    );
                }
                (b"AcroForm", Value::Dict(form)) => {
                    if self.acro_form.is_some() {
                        return Err(duplicate());
                    }
                    let form = parse_acro_form(form, budget)?;
                    if form.xfa.is_some() {
                        self.require(PdfVersion::V1_5);
                    }
                    self.acro_form = Some(PdfAcroFormSource::Direct(Box::new(form)));
                    continue;
                }
                (b"AcroForm", Value::Ref(reference)) => {
                    if self.acro_form.is_some() {
                        return Err(duplicate());
                    }
                    let source = source_object_ref(*reference, "PDF catalog /AcroForm reference")?;
                    self.acro_form = Some(PdfAcroFormSource::Object(source));
                    continue;
                }
                (b"AcroForm", _) => {
                    return Err(
                        "PDF catalog /AcroForm requires a dictionary or indirect reference".into(),
                    );
                }
                _ => return Err(invalid()),
            }
            if self.direct.iter().any(|d| d.get(key).is_some()) {
                return Err(duplicate());
            }
            direct.push((Rc::clone(key), value.clone()));
        }
        if !direct.is_empty() {
            self.direct.push(Dictionary::from_ordered(direct));
        }
        Ok(())
    }

    fn require(&mut self, version: PdfVersion) {
        self.minimum_version = Some(self.minimum_version().max(version));
    }
}

fn viewer_preference(key: &[u8], value: &Value) -> PdfResult<PdfVersion> {
    let choice = match value {
        Value::Name(name) => name.as_ref(),
        _ => b"".as_slice(),
    };
    let version = match (key, value) {
        (
            b"HideToolbar" | b"HideMenubar" | b"HideWindowUI" | b"FitWindow" | b"CenterWindow"
            | b"DisplayDocTitle",
            Value::Bool(_),
        ) => PdfVersion::V1_4,
        (b"NonFullScreenPageMode", _)
            if matches!(choice, b"UseNone" | b"UseOutlines" | b"UseThumbs") =>
        {
            PdfVersion::V1_4
        }
        (b"NonFullScreenPageMode", _) if choice == b"UseOC" => PdfVersion::V1_5,
        (b"Direction", _) if matches!(choice, b"L2R" | b"R2L") => PdfVersion::V1_4,
        (b"ViewArea" | b"ViewClip" | b"PrintArea" | b"PrintClip", _)
            if matches!(
                choice,
                b"MediaBox" | b"CropBox" | b"BleedBox" | b"TrimBox" | b"ArtBox"
            ) =>
        {
            PdfVersion::V1_4
        }
        (b"PrintScaling", _) if matches!(choice, b"None" | b"AppDefault") => PdfVersion::V1_6,
        (b"Duplex", _)
            if matches!(
                choice,
                b"Simplex" | b"DuplexFlipShortEdge" | b"DuplexFlipLongEdge"
            ) =>
        {
            PdfVersion::V1_7
        }
        (b"PickTrayByPDFSize", Value::Bool(_)) | (b"NumCopies", Value::Integer(1..=5)) => {
            PdfVersion::V1_7
        }
        (b"PrintPageRange", Value::Array(values)) if valid_print_ranges(values) => PdfVersion::V1_7,
        _ => {
            return Err(format!(
                "unsupported or invalid PDF viewer preference /{}",
                String::from_utf8_lossy(key)
            ));
        }
    };
    Ok(version)
}

fn valid_print_ranges(values: &[Value]) -> bool {
    let (pairs, tail) = values.as_chunks::<2>();
    !pairs.is_empty()
        && tail.is_empty()
        && pairs.iter().all(|pair| {
            matches!(pair, [Value::Integer(start), Value::Integer(end)]
            if *start > 0 && start <= end && *end <= i64::from(i32::MAX))
        })
}

fn page_labels(labels: &Dictionary<SourceRef>) -> PdfResult<Vec<PageLabel>> {
    let [(key, Value::Array(values))] = labels.entries() else {
        return Err("PDF /PageLabels requires a direct /Nums array".into());
    };
    let (pairs, tail) = values.as_chunks::<2>();
    if **key != *b"Nums" || pairs.is_empty() || !tail.is_empty() {
        return Err("PDF /PageLabels requires index and dictionary pairs in /Nums".into());
    }
    let mut result = Vec::with_capacity(pairs.len());
    let mut previous = None;
    for pair in pairs {
        let [Value::Integer(index), Value::Dict(fields)] = pair else {
            return Err("invalid PDF page label pair".into());
        };
        let index = u32::try_from(*index).map_err(|_| "invalid PDF page label index")?;
        if previous.is_some_and(|last| index <= last) || (previous.is_none() && index != 0) {
            return Err("PDF page label indices must start at zero and increase".into());
        }
        previous = Some(index);
        let mut label = PageLabel {
            index,
            has_type: false,
            style: None,
            prefix: None,
            start: None,
        };
        for (key, value) in fields.entries() {
            match (key.as_ref(), value) {
                (b"Type", Value::Name(name)) if **name == *b"PageLabel" => label.has_type = true,
                (b"S", Value::Name(style)) => {
                    label.style = Some(String::from_utf8_lossy(style).into())
                }
                (b"P", Value::String(prefix)) => label.prefix = Some(Rc::clone(prefix)),
                (b"St", Value::Integer(n)) if *n > 0 && *n <= i64::from(i32::MAX) => {
                    label.start = NonZeroU32::new(*n as u32)
                }
                _ => return Err("unsupported or invalid PDF page label field".into()),
            }
        }
        result.push(label);
    }
    Ok(result)
}
