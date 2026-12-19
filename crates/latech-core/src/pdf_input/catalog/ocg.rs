//! Bounded optional-content catalog profiles and shared validation rules.
use super::super::PdfResult;
use super::super::syntax::{Dictionary, SourceRef, Value};
use std::collections::BTreeSet;
use std::rc::Rc;

const MAX_OCG_REFERENCES: usize = 4096;
const MAX_OC_ORDER_DEPTH: usize = 8;
const MAX_OC_ORDER_ENTRIES: usize = 4096;
const MAX_OC_CONFIGURATIONS: usize = 64;
const MAX_OC_USAGE_APPLICATIONS: usize = 64;
const MAX_OC_VISIBILITY_DEPTH: usize = 16;
const MAX_OC_VISIBILITY_OPERANDS: usize = 4096;
const MAX_OC_USAGE_NAMES: usize = 64;
const OC_USAGE_CATEGORIES: &[&[u8]] = &[
    b"CreatorInfo",
    b"Language",
    b"Export",
    b"Zoom",
    b"Print",
    b"View",
    b"User",
    b"PageElement",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOcBaseState {
    On,
    Off,
}

impl PdfOcBaseState {
    pub fn name(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOcListMode {
    AllPages,
    VisiblePages,
}

impl PdfOcListMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::AllPages => "AllPages",
            Self::VisiblePages => "VisiblePages",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOcUsageEvent {
    View,
    Print,
    Export,
}

impl PdfOcUsageEvent {
    pub fn name(self) -> &'static str {
        match self {
            Self::View => "View",
            Self::Print => "Print",
            Self::Export => "Export",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOcVisibilityPolicy {
    AllOn,
    AnyOn,
    AnyOff,
    AllOff,
}

impl PdfOcVisibilityPolicy {
    pub fn name(self) -> &'static str {
        match self {
            Self::AllOn => "AllOn",
            Self::AnyOn => "AnyOn",
            Self::AnyOff => "AnyOff",
            Self::AllOff => "AllOff",
        }
    }

    fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"AllOn" => Some(Self::AllOn),
            b"AnyOn" => Some(Self::AnyOn),
            b"AnyOff" => Some(Self::AnyOff),
            b"AllOff" => Some(Self::AllOff),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum PdfOcIntent {
    Name(Rc<[u8]>),
    Array(Vec<Rc<[u8]>>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PdfOcVisibilityExpression {
    /// A generation-zero reference to an emitted optional content group.
    Group(u32),
    /// A direct optional content group dictionary validated inline.
    InlineGroup,
    Not(Box<PdfOcVisibilityExpression>),
    And(Vec<PdfOcVisibilityExpression>),
    Or(Vec<PdfOcVisibilityExpression>),
}

#[derive(Clone, Debug, Default)]
pub struct PdfOcMembership {
    /// Generation-zero references to emitted optional content groups.
    pub groups: Option<Vec<u32>>,
    pub policy: Option<PdfOcVisibilityPolicy>,
    pub visibility: Option<PdfOcVisibilityExpression>,
}

impl PdfOcMembership {
    pub fn group_references(&self) -> Vec<u32> {
        let mut references = self.groups.clone().unwrap_or_default();
        if let Some(expression) = &self.visibility {
            collect_visibility_references(expression, &mut references);
        }
        references
    }
}

fn collect_visibility_references(expression: &PdfOcVisibilityExpression, out: &mut Vec<u32>) {
    match expression {
        PdfOcVisibilityExpression::Group(source) => out.push(*source),
        PdfOcVisibilityExpression::InlineGroup => {}
        PdfOcVisibilityExpression::Not(inner) => collect_visibility_references(inner, out),
        PdfOcVisibilityExpression::And(entries) | PdfOcVisibilityExpression::Or(entries) => {
            for entry in entries {
                collect_visibility_references(entry, out);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum PdfOcPropertyList {
    Group,
    Membership(PdfOcMembership),
}

#[derive(Clone, Debug)]
pub enum PdfOcReferenceList {
    Direct(Vec<u32>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfOcOrderList {
    Direct(Vec<PdfOcOrderEntry>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfOcRadioGroups {
    Direct(Vec<Vec<u32>>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfOcUsageList {
    Direct(Vec<PdfOcUsageApplication>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfOcConfigurationSource {
    Direct(Box<PdfOcConfiguration>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfOcOrderEntry {
    Group(u32),
    Array(Vec<PdfOcOrderEntry>),
}

#[derive(Clone, Debug)]
pub struct PdfOcUsageApplication {
    pub event: PdfOcUsageEvent,
    pub groups: PdfOcReferenceList,
    pub categories: Option<Vec<Rc<[u8]>>>,
}

#[derive(Clone, Debug, Default)]
pub struct PdfOcConfiguration {
    pub name: Option<Rc<[u8]>>,
    pub intent: Option<PdfOcIntent>,
    pub base_state: Option<PdfOcBaseState>,
    pub on: Option<PdfOcReferenceList>,
    pub off: Option<PdfOcReferenceList>,
    pub order: Option<PdfOcOrderList>,
    pub rb_groups: Option<PdfOcRadioGroups>,
    pub locked: Option<PdfOcReferenceList>,
    pub list_mode: Option<PdfOcListMode>,
    pub usage: Option<PdfOcUsageList>,
}

#[derive(Clone, Debug)]
pub struct PdfOcProperties {
    pub groups: PdfOcReferenceList,
    pub default_config: PdfOcConfigurationSource,
    pub configs: Option<Vec<PdfOcConfigurationSource>>,
}

#[derive(Clone, Debug)]
pub enum PdfOcPropertiesSource {
    Direct(Box<PdfOcProperties>),
    Object(u32),
}

pub(super) fn parse_oc_properties(
    dictionary: &Dictionary<SourceRef>,
) -> PdfResult<PdfOcProperties> {
    let mut groups = None;
    let mut default_config = None;
    let mut configs = None;
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"OCGs", Value::Array(values)) => {
                groups = Some(PdfOcReferenceList::Direct(parse_ocg_refs(
                    values,
                    "PDF /OCProperties /OCGs",
                    false,
                    true,
                )?));
            }
            (b"OCGs", Value::Ref(_)) => {
                groups = Some(PdfOcReferenceList::Object(source_reference(
                    value,
                    "PDF /OCProperties /OCGs reference",
                )?));
            }
            (b"OCGs", _) => {
                return Err(
                    "PDF /OCProperties /OCGs requires an array or indirect reference".into(),
                );
            }
            (b"D", Value::Dict(configuration)) => {
                default_config = Some(PdfOcConfigurationSource::Direct(Box::new(
                    parse_configuration(configuration, "PDF /OCProperties /D")?,
                )));
            }
            (b"D", Value::Ref(_)) => {
                default_config = Some(PdfOcConfigurationSource::Object(source_reference(
                    value,
                    "PDF /OCProperties /D reference",
                )?));
            }
            (b"D", _) => {
                return Err(
                    "PDF /OCProperties /D requires a dictionary or indirect reference".into(),
                );
            }
            (b"Configs", Value::Array(values)) => {
                if values.is_empty() {
                    return Err(
                        "PDF /OCProperties /Configs requires at least one configuration dictionary"
                            .into(),
                    );
                }
                if values.len() > MAX_OC_CONFIGURATIONS {
                    return Err(format!(
                        "PDF /OCProperties /Configs exceeds {MAX_OC_CONFIGURATIONS} configurations"
                    ));
                }
                let mut parsed = Vec::with_capacity(values.len());
                for value in values.iter() {
                    match value {
                        Value::Dict(configuration) => parsed.push(
                            PdfOcConfigurationSource::Direct(Box::new(parse_configuration(
                                configuration,
                                "PDF /OCProperties /Configs entry",
                            )?)),
                        ),
                        Value::Ref(_) => parsed.push(PdfOcConfigurationSource::Object(
                            source_reference(value, "PDF /OCProperties /Configs entry reference")?,
                        )),
                        _ => {
                            return Err(
                                "PDF /OCProperties /Configs entries require dictionaries or indirect references"
                                    .into(),
                            );
                        }
                    }
                }
                configs = Some(parsed);
            }
            (b"Configs", _) => {
                return Err("PDF /OCProperties /Configs requires an array".into());
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF /OCProperties entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    let groups = groups.ok_or("PDF /OCProperties requires /OCGs")?;
    let default_config = default_config.ok_or("PDF /OCProperties requires /D")?;
    if let PdfOcReferenceList::Direct(groups) = &groups {
        let members = groups.iter().copied().collect::<BTreeSet<_>>();
        if let PdfOcConfigurationSource::Direct(configuration) = &default_config {
            check_configuration_membership(configuration, &members, "PDF /OCProperties /D")?;
        }
        if let Some(configs) = &configs {
            for (index, configuration) in configs.iter().enumerate() {
                if let PdfOcConfigurationSource::Direct(configuration) = configuration {
                    check_configuration_membership(
                        configuration,
                        &members,
                        &format!("PDF /OCProperties /Configs[{index}]"),
                    )?;
                }
            }
        }
    }
    Ok(PdfOcProperties {
        groups,
        default_config,
        configs,
    })
}

fn source_reference(value: &Value, field: &str) -> PdfResult<u32> {
    match value {
        Value::Ref(reference) if reference.generation == 0 => Ok(reference.number),
        Value::Ref(_) => Err(format!("{field} requires generation zero")),
        _ => Err(format!("{field} requires an indirect reference")),
    }
}

fn parse_ocg_refs(
    values: &[Value],
    field: &str,
    nonempty: bool,
    unique: bool,
) -> PdfResult<Vec<u32>> {
    if values.is_empty() && nonempty {
        return Err(format!("{field} requires at least one OCG reference"));
    }
    if values.len() > MAX_OCG_REFERENCES {
        return Err(format!(
            "{field} exceeds {MAX_OCG_REFERENCES} OCG references"
        ));
    }
    let mut refs = Vec::with_capacity(values.len());
    let mut seen = BTreeSet::new();
    for value in values.iter() {
        let id = source_reference(value, &format!("{field} entry"))?;
        if unique && !seen.insert(id) {
            return Err(format!("{field} repeats OCG reference {id} 0 R"));
        }
        refs.push(id);
    }
    Ok(refs)
}

fn parse_reference_list(
    value: &Value,
    field: &str,
    nonempty: bool,
    unique: bool,
) -> PdfResult<PdfOcReferenceList> {
    match value {
        Value::Array(values) => Ok(PdfOcReferenceList::Direct(parse_ocg_refs(
            values, field, nonempty, unique,
        )?)),
        Value::Ref(_) => Ok(PdfOcReferenceList::Object(source_reference(
            value,
            &format!("{field} reference"),
        )?)),
        _ => Err(format!("{field} requires an array or indirect reference")),
    }
}

fn parse_rb_groups(values: &[Value], field: &str) -> PdfResult<Vec<Vec<u32>>> {
    if values.len() > MAX_OCG_REFERENCES {
        return Err(format!("{field} exceeds {MAX_OCG_REFERENCES} groups"));
    }
    let mut parsed = Vec::with_capacity(values.len());
    for group in values.iter() {
        let Value::Array(values) = group else {
            return Err(format!("{field} entries require arrays"));
        };
        parsed.push(parse_ocg_refs(
            values,
            &format!("{field} group"),
            true,
            true,
        )?);
    }
    Ok(parsed)
}

fn parse_usage_applications(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfOcUsageApplication>> {
    if values.len() > MAX_OC_USAGE_APPLICATIONS {
        return Err(format!(
            "{field} exceeds {MAX_OC_USAGE_APPLICATIONS} usage applications"
        ));
    }
    let mut parsed = Vec::with_capacity(values.len());
    for value in values.iter() {
        let Value::Dict(application) = value else {
            return Err(format!("{field} entries require dictionaries"));
        };
        parsed.push(parse_usage_application(
            application,
            &format!("{field} entry"),
        )?);
    }
    Ok(parsed)
}

fn parse_order(values: &[Value], field: &str) -> PdfResult<Vec<PdfOcOrderEntry>> {
    let mut entries = 0;
    parse_order_entries(values, field, 0, &mut entries)
}

fn parse_order_entries(
    values: &[Value],
    field: &str,
    depth: usize,
    entries: &mut usize,
) -> PdfResult<Vec<PdfOcOrderEntry>> {
    if depth > MAX_OC_ORDER_DEPTH {
        return Err(format!(
            "{field} nesting exceeds {MAX_OC_ORDER_DEPTH} levels"
        ));
    }
    let mut parsed = Vec::with_capacity(values.len());
    for value in values.iter() {
        *entries += 1;
        if *entries > MAX_OC_ORDER_ENTRIES {
            return Err(format!(
                "{field} exceeds {MAX_OC_ORDER_ENTRIES} order entries"
            ));
        }
        match value {
            Value::Array(nested) => parsed.push(PdfOcOrderEntry::Array(parse_order_entries(
                nested,
                field,
                depth + 1,
                entries,
            )?)),
            _ => parsed.push(PdfOcOrderEntry::Group(source_reference(
                value,
                &format!("{field} entry"),
            )?)),
        }
    }
    Ok(parsed)
}

fn parse_intent(value: &Value, field: &str) -> PdfResult<PdfOcIntent> {
    match value {
        Value::Name(name) if !name.is_empty() => Ok(PdfOcIntent::Name(Rc::clone(name))),
        Value::Array(values) => {
            if values.is_empty() {
                return Err(format!("{field} /Intent requires at least one name"));
            }
            let mut names = Vec::with_capacity(values.len());
            for value in values.iter() {
                let Value::Name(name) = value else {
                    return Err(format!("{field} /Intent entries require names"));
                };
                if name.is_empty() {
                    return Err(format!("{field} /Intent entries require nonempty names"));
                }
                names.push(Rc::clone(name));
            }
            Ok(PdfOcIntent::Array(names))
        }
        _ => Err(format!("{field} /Intent requires a name or array of names")),
    }
}

pub(super) fn parse_configuration(
    dictionary: &Dictionary<SourceRef>,
    field: &str,
) -> PdfResult<PdfOcConfiguration> {
    let mut configuration = PdfOcConfiguration::default();
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Name", Value::String(name)) => configuration.name = Some(Rc::clone(name)),
            (b"Name", _) => return Err(format!("{field} /Name requires a string")),
            (b"Intent", _) => configuration.intent = Some(parse_intent(value, field)?),
            (b"BaseState", Value::Name(name)) => {
                configuration.base_state = Some(match name.as_ref() {
                    b"ON" => PdfOcBaseState::On,
                    b"OFF" => PdfOcBaseState::Off,
                    _ => {
                        return Err(format!(
                            "{field} /BaseState requires /ON or /OFF, not /{}",
                            String::from_utf8_lossy(name)
                        ));
                    }
                });
            }
            (b"BaseState", _) => {
                return Err(format!("{field} /BaseState requires /ON or /OFF"));
            }
            (b"ON", value) => {
                configuration.on = Some(parse_reference_list(
                    value,
                    &format!("{field} /ON"),
                    false,
                    false,
                )?);
            }
            (b"OFF", value) => {
                configuration.off = Some(parse_reference_list(
                    value,
                    &format!("{field} /OFF"),
                    false,
                    false,
                )?);
            }
            (b"Order", Value::Array(values)) => {
                configuration.order = Some(PdfOcOrderList::Direct(parse_order(
                    values,
                    &format!("{field} /Order"),
                )?));
            }
            (b"Order", Value::Ref(_)) => {
                configuration.order = Some(PdfOcOrderList::Object(source_reference(
                    value,
                    &format!("{field} /Order reference"),
                )?));
            }
            (b"Order", _) => {
                return Err(format!(
                    "{field} /Order requires an array or indirect reference"
                ));
            }
            (b"RBGroups", Value::Array(values)) => {
                configuration.rb_groups = Some(PdfOcRadioGroups::Direct(parse_rb_groups(
                    values,
                    &format!("{field} /RBGroups"),
                )?));
            }
            (b"RBGroups", Value::Ref(_)) => {
                configuration.rb_groups = Some(PdfOcRadioGroups::Object(source_reference(
                    value,
                    &format!("{field} /RBGroups reference"),
                )?));
            }
            (b"RBGroups", _) => {
                return Err(format!(
                    "{field} /RBGroups requires an array or indirect reference"
                ));
            }
            (b"Locked", value) => {
                configuration.locked = Some(parse_reference_list(
                    value,
                    &format!("{field} /Locked"),
                    false,
                    false,
                )?);
            }
            (b"ListMode", Value::Name(name)) => {
                configuration.list_mode = Some(match name.as_ref() {
                    b"AllPages" => PdfOcListMode::AllPages,
                    b"VisiblePages" => PdfOcListMode::VisiblePages,
                    _ => {
                        return Err(format!(
                            "{field} /ListMode requires /AllPages or /VisiblePages, not /{}",
                            String::from_utf8_lossy(name)
                        ));
                    }
                });
            }
            (b"ListMode", _) => {
                return Err(format!(
                    "{field} /ListMode requires /AllPages or /VisiblePages"
                ));
            }
            (b"AS", Value::Array(values)) => {
                configuration.usage = Some(PdfOcUsageList::Direct(parse_usage_applications(
                    values,
                    &format!("{field} /AS"),
                )?));
            }
            (b"AS", Value::Ref(_)) => {
                configuration.usage = Some(PdfOcUsageList::Object(source_reference(
                    value,
                    &format!("{field} /AS reference"),
                )?));
            }
            (b"AS", _) => {
                return Err(format!(
                    "{field} /AS requires an array or indirect reference"
                ));
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(configuration)
}

fn parse_usage_application(
    dictionary: &Dictionary<SourceRef>,
    field: &str,
) -> PdfResult<PdfOcUsageApplication> {
    let mut event = None;
    let mut groups = None;
    let mut categories = None;
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Event", Value::Name(name)) => {
                event = Some(match name.as_ref() {
                    b"View" => PdfOcUsageEvent::View,
                    b"Print" => PdfOcUsageEvent::Print,
                    b"Export" => PdfOcUsageEvent::Export,
                    _ => {
                        return Err(format!(
                            "{field} /Event requires /View, /Print or /Export, not /{}",
                            String::from_utf8_lossy(name)
                        ));
                    }
                });
            }
            (b"Event", _) => {
                return Err(format!("{field} /Event requires /View, /Print or /Export"));
            }
            (b"OCGs", value) => {
                groups = Some(parse_reference_list(
                    value,
                    &format!("{field} /OCGs"),
                    false,
                    true,
                )?);
            }
            (b"Category", Value::Array(values)) => {
                if values.is_empty() {
                    return Err(format!("{field} /Category requires at least one name"));
                }
                let mut names = Vec::with_capacity(values.len());
                for value in values.iter() {
                    let Value::Name(name) = value else {
                        return Err(format!("{field} /Category entries require names"));
                    };
                    if name.is_empty() {
                        return Err(format!("{field} /Category entries require nonempty names"));
                    }
                    if !OC_USAGE_CATEGORIES
                        .iter()
                        .any(|category| *category == name.as_ref())
                    {
                        return Err(format!(
                            "{field} /Category entry /{} is not a standard usage category",
                            String::from_utf8_lossy(name)
                        ));
                    }
                    names.push(Rc::clone(name));
                }
                categories = Some(names);
            }
            (b"Category", _) => {
                return Err(format!("{field} /Category requires an array of names"));
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    let event = event.ok_or_else(|| format!("{field} requires /Event"))?;
    let groups = groups.ok_or_else(|| format!("{field} requires /OCGs"))?;
    Ok(PdfOcUsageApplication {
        event,
        groups,
        categories,
    })
}

pub(super) fn validate_ocg_dictionary(dictionary: &Dictionary<SourceRef>) -> PdfResult<()> {
    if !dictionary.is_name(b"Type", b"OCG") {
        return Err("PDF OCG object requires /Type /OCG".into());
    }
    match dictionary.get(b"Name") {
        Some(Value::String(name)) if !name.is_empty() => {}
        Some(Value::String(_)) => {
            return Err("PDF OCG object requires a non-empty name string /Name".into());
        }
        _ => return Err("PDF OCG object requires a name string /Name".into()),
    }
    if let Some(usage) = dictionary.get(b"Usage") {
        validate_oc_usage(usage, "PDF OCG object")?;
    }
    Ok(())
}

fn validate_oc_usage(value: &Value, field: &str) -> PdfResult<()> {
    let Value::Dict(usage) = value else {
        return Err(format!("{field} /Usage requires a dictionary"));
    };
    for (key, value) in usage.entries() {
        let prefix = format!("{field} /Usage /{}", String::from_utf8_lossy(key));
        match key.as_ref() {
            b"View" => validate_oc_view_usage(value, &prefix)?,
            b"Print" => validate_oc_print_usage(value, &prefix)?,
            b"Export" => validate_oc_export_usage(value, &prefix)?,
            b"Zoom" => validate_oc_zoom_usage(value, &prefix)?,
            b"Language" => validate_oc_language_usage(value, &prefix)?,
            b"User" => validate_oc_user_usage(value, &prefix)?,
            b"PageElement" => validate_oc_page_element_usage(value, &prefix)?,
            b"CreatorInfo" => validate_oc_creator_info(value, &prefix)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} /Usage entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(())
}

fn oc_usage_dictionary<'a>(value: &'a Value, field: &str) -> PdfResult<&'a Dictionary<SourceRef>> {
    let Value::Dict(dictionary) = value else {
        return Err(format!("{field} requires a dictionary"));
    };
    Ok(dictionary)
}

fn validate_oc_usage_state(value: &Value, field: &str) -> PdfResult<()> {
    match value {
        Value::Name(name) if matches!(name.as_ref(), b"ON" | b"OFF") => Ok(()),
        _ => Err(format!("{field} requires /ON or /OFF")),
    }
}

fn validate_oc_view_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut state = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"ViewState" => {
                validate_oc_usage_state(value, &format!("{field} /ViewState"))?;
                state = true;
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !state {
        return Err(format!("{field} requires /ViewState"));
    }
    Ok(())
}

fn validate_oc_print_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"PrintState" => validate_oc_usage_state(value, &format!("{field} /PrintState"))?,
            b"Subtype" => match value {
                Value::Name(name) if !name.is_empty() => {}
                _ => return Err(format!("{field} /Subtype requires a nonempty name")),
            },
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(())
}

fn validate_oc_export_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut state = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"ExportState" => {
                validate_oc_usage_state(value, &format!("{field} /ExportState"))?;
                state = true;
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !state {
        return Err(format!("{field} requires /ExportState"));
    }
    Ok(())
}

fn oc_usage_number(value: &Value, field: &str) -> PdfResult<f64> {
    value
        .numeric()
        .filter(|number| number.is_finite() && *number >= 0.0)
        .ok_or_else(|| format!("{field} requires a finite nonnegative number"))
}

fn validate_oc_zoom_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut min = None;
    let mut max = None;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"min" => min = Some(oc_usage_number(value, &format!("{field} /min"))?),
            b"max" => max = Some(oc_usage_number(value, &format!("{field} /max"))?),
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if min.is_none() && max.is_none() {
        return Err(format!("{field} requires /min or /max"));
    }
    if let (Some(min), Some(max)) = (min, max)
        && min > max
    {
        return Err(format!("{field} requires /min less than or equal to /max"));
    }
    Ok(())
}

fn validate_oc_language_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut language = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"Lang" => match value {
                Value::String(name) if !name.is_empty() => language = true,
                _ => return Err(format!("{field} /Lang requires a nonempty string")),
            },
            b"Preferred" => validate_oc_usage_state(value, &format!("{field} /Preferred"))?,
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !language {
        return Err(format!("{field} requires /Lang"));
    }
    Ok(())
}

fn validate_oc_user_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut kind = false;
    let mut name = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"Type" => match value {
                Value::Name(name) if matches!(name.as_ref(), b"Ind" | b"Ttl" | b"Org") => {
                    kind = true;
                }
                _ => return Err(format!("{field} /Type requires /Ind, /Ttl or /Org")),
            },
            b"Name" => {
                match value {
                    Value::String(name) if !name.is_empty() => {}
                    Value::Array(values)
                        if !values.is_empty() && values.len() <= MAX_OC_USAGE_NAMES =>
                    {
                        for value in values.iter() {
                            match value {
                                Value::String(name) if !name.is_empty() => {}
                                _ => {
                                    return Err(format!(
                                        "{field} /Name entries require nonempty strings"
                                    ));
                                }
                            }
                        }
                    }
                    _ => {
                        return Err(format!(
                            "{field} /Name requires a nonempty string or array of strings"
                        ));
                    }
                }
                name = true;
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !kind {
        return Err(format!("{field} requires /Type"));
    }
    if !name {
        return Err(format!("{field} requires /Name"));
    }
    Ok(())
}

fn validate_oc_page_element_usage(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut subtype = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"Subtype" => match value {
                Value::Name(name) if matches!(name.as_ref(), b"HF" | b"FG" | b"BG" | b"L") => {
                    subtype = true;
                }
                _ => return Err(format!("{field} /Subtype requires /HF, /FG, /BG or /L")),
            },
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !subtype {
        return Err(format!("{field} requires /Subtype"));
    }
    Ok(())
}

fn reject_indirect_usage_references(value: &Value, field: &str) -> PdfResult<()> {
    match value {
        Value::Ref(_) => Err(format!("{field} cannot contain indirect references")),
        Value::Array(values) => {
            for value in values.iter() {
                reject_indirect_usage_references(value, field)?;
            }
            Ok(())
        }
        Value::Dict(dictionary) => {
            for (_, value) in dictionary.entries() {
                reject_indirect_usage_references(value, field)?;
            }
            Ok(())
        }
        Value::Null
        | Value::Bool(_)
        | Value::Integer(_)
        | Value::Real(_)
        | Value::Name(_)
        | Value::String(_) => Ok(()),
    }
}

fn validate_oc_creator_info(value: &Value, field: &str) -> PdfResult<()> {
    let dictionary = oc_usage_dictionary(value, field)?;
    let mut creator = false;
    let mut subtype = false;
    for (key, value) in dictionary.entries() {
        match key.as_ref() {
            b"Creator" => match value {
                Value::String(name) if !name.is_empty() => creator = true,
                _ => return Err(format!("{field} /Creator requires a nonempty string")),
            },
            b"Subtype" => match value {
                Value::Name(name) if !name.is_empty() => subtype = true,
                _ => return Err(format!("{field} /Subtype requires a nonempty name")),
            },
            _ => reject_indirect_usage_references(value, field)?,
        }
    }
    if !creator {
        return Err(format!("{field} requires /Creator"));
    }
    if !subtype {
        return Err(format!("{field} requires /Subtype"));
    }
    Ok(())
}

fn parse_ocmd_groups(value: &Value, allow_references: bool, field: &str) -> PdfResult<Vec<u32>> {
    match value {
        Value::Dict(dictionary) => {
            validate_ocg_dictionary(dictionary)?;
            Ok(Vec::new())
        }
        Value::Array(values) => {
            if values.len() > MAX_OCG_REFERENCES {
                return Err(format!(
                    "{field} /OCGs exceeds {MAX_OCG_REFERENCES} references"
                ));
            }
            let mut refs = Vec::new();
            for value in values.iter() {
                match value {
                    Value::Dict(dictionary) => validate_ocg_dictionary(dictionary)?,
                    Value::Ref(reference) => {
                        if !allow_references {
                            return Err(format!(
                                "{field} /OCGs cannot contain indirect references"
                            ));
                        }
                        if reference.generation != 0 {
                            return Err(format!("{field} /OCGs entry requires generation zero"));
                        }
                        refs.push(reference.number);
                    }
                    _ => {
                        return Err(format!(
                            "{field} /OCGs entries require OCG dictionaries or indirect references"
                        ));
                    }
                }
            }
            Ok(refs)
        }
        Value::Ref(reference) => {
            if !allow_references {
                return Err(format!("{field} /OCGs cannot contain indirect references"));
            }
            if reference.generation != 0 {
                return Err(format!("{field} /OCGs entry requires generation zero"));
            }
            Ok(vec![reference.number])
        }
        _ => Err(format!("{field} /OCGs requires an OCG dictionary or array")),
    }
}

fn parse_visibility_expression(
    values: &[Value],
    allow_references: bool,
    field: &str,
    depth: usize,
    operands: &mut usize,
) -> PdfResult<PdfOcVisibilityExpression> {
    if depth >= MAX_OC_VISIBILITY_DEPTH {
        return Err(format!(
            "{field} /VE nesting exceeds {MAX_OC_VISIBILITY_DEPTH} levels"
        ));
    }
    let Some((operator, operands_values)) = values.split_first() else {
        return Err(format!("{field} /VE requires an operator and operands"));
    };
    let Value::Name(operator) = operator else {
        return Err(format!("{field} /VE expression requires /And, /Or or /Not"));
    };
    match operator.as_ref() {
        b"Not" => {
            if operands_values.len() != 1 {
                return Err(format!("{field} /VE /Not requires exactly one operand"));
            }
            let inner = parse_visibility_operand(
                &operands_values[0],
                allow_references,
                field,
                depth + 1,
                operands,
            )?;
            Ok(PdfOcVisibilityExpression::Not(Box::new(inner)))
        }
        b"And" | b"Or" => {
            if operands_values.is_empty() {
                return Err(format!(
                    "{field} /VE /{} requires at least one operand",
                    String::from_utf8_lossy(operator)
                ));
            }
            let mut entries = Vec::with_capacity(operands_values.len());
            for value in operands_values.iter() {
                entries.push(parse_visibility_operand(
                    value,
                    allow_references,
                    field,
                    depth + 1,
                    operands,
                )?);
            }
            if operator.as_ref() == b"And" {
                Ok(PdfOcVisibilityExpression::And(entries))
            } else {
                Ok(PdfOcVisibilityExpression::Or(entries))
            }
        }
        _ => Err(format!(
            "{field} /VE operator requires /And, /Or or /Not, not /{}",
            String::from_utf8_lossy(operator)
        )),
    }
}

fn parse_visibility_operand(
    value: &Value,
    allow_references: bool,
    field: &str,
    depth: usize,
    operands: &mut usize,
) -> PdfResult<PdfOcVisibilityExpression> {
    *operands += 1;
    if *operands > MAX_OC_VISIBILITY_OPERANDS {
        return Err(format!(
            "{field} /VE exceeds {MAX_OC_VISIBILITY_OPERANDS} operands"
        ));
    }
    match value {
        Value::Array(values) => {
            parse_visibility_expression(values, allow_references, field, depth, operands)
        }
        Value::Dict(dictionary) => {
            validate_ocg_dictionary(dictionary)?;
            Ok(PdfOcVisibilityExpression::InlineGroup)
        }
        Value::Ref(reference) => {
            if !allow_references {
                return Err(format!("{field} /VE cannot contain indirect references"));
            }
            if reference.generation != 0 {
                return Err(format!("{field} /VE reference requires generation zero"));
            }
            Ok(PdfOcVisibilityExpression::Group(reference.number))
        }
        _ => Err(format!(
            "{field} /VE operands require OCG dictionaries, references or nested expressions"
        )),
    }
}

pub(super) fn parse_ocmd_dictionary(
    dictionary: &Dictionary<SourceRef>,
    allow_references: bool,
    field: &str,
) -> PdfResult<PdfOcMembership> {
    match dictionary.get(b"Type") {
        Some(Value::Name(name)) if name.as_ref() == b"OCMD" => {}
        _ => return Err(format!("{field} requires /Type /OCMD")),
    }
    let mut membership = PdfOcMembership::default();
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(_)) => {}
            (b"OCGs", value) => {
                membership.groups = Some(parse_ocmd_groups(value, allow_references, field)?);
            }
            (b"P", Value::Name(name)) => {
                let Some(policy) = PdfOcVisibilityPolicy::from_name(name) else {
                    return Err(format!(
                        "{field} /P requires /AllOn, /AnyOn, /AnyOff or /AllOff, not /{}",
                        String::from_utf8_lossy(name)
                    ));
                };
                membership.policy = Some(policy);
            }
            (b"P", _) => {
                return Err(format!(
                    "{field} /P requires /AllOn, /AnyOn, /AnyOff or /AllOff"
                ));
            }
            (b"VE", Value::Array(values)) => {
                let mut operands = 0;
                membership.visibility = Some(parse_visibility_expression(
                    values,
                    allow_references,
                    field,
                    0,
                    &mut operands,
                )?);
            }
            (b"VE", _) => return Err(format!("{field} /VE requires an array")),
            _ => {
                return Err(format!(
                    "unsupported or invalid {field} entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(membership)
}

pub(super) fn parse_oc_property_list(
    dictionary: &Dictionary<SourceRef>,
    allow_references: bool,
    field: &str,
) -> PdfResult<PdfOcPropertyList> {
    match dictionary.get(b"Type") {
        Some(Value::Name(name)) if name.as_ref() == b"OCG" => {
            validate_ocg_dictionary(dictionary)?;
            Ok(PdfOcPropertyList::Group)
        }
        Some(Value::Name(name)) if name.as_ref() == b"OCMD" => Ok(PdfOcPropertyList::Membership(
            parse_ocmd_dictionary(dictionary, allow_references, field)?,
        )),
        _ => Err(format!("{field} requires /Type /OCG or /Type /OCMD")),
    }
}

fn check_configuration_membership(
    configuration: &PdfOcConfiguration,
    members: &BTreeSet<u32>,
    field: &str,
) -> PdfResult<()> {
    if let Some(PdfOcReferenceList::Direct(values)) = &configuration.on {
        check_members(values, members, &format!("{field} /ON"))?;
    }
    if let Some(PdfOcReferenceList::Direct(values)) = &configuration.off {
        check_members(values, members, &format!("{field} /OFF"))?;
    }
    if let Some(PdfOcReferenceList::Direct(values)) = &configuration.locked {
        check_members(values, members, &format!("{field} /Locked"))?;
    }
    if let Some(PdfOcOrderList::Direct(entries)) = &configuration.order {
        check_order_members(entries, members, &format!("{field} /Order"))?;
    }
    if let Some(PdfOcRadioGroups::Direct(groups)) = &configuration.rb_groups {
        for group in groups {
            check_members(group, members, &format!("{field} /RBGroups group"))?;
        }
    }
    if let Some(PdfOcUsageList::Direct(applications)) = &configuration.usage {
        for application in applications {
            if let PdfOcReferenceList::Direct(groups) = &application.groups {
                check_members(groups, members, &format!("{field} /AS /OCGs"))?;
            }
        }
    }
    Ok(())
}

fn check_members(values: &[u32], members: &BTreeSet<u32>, field: &str) -> PdfResult<()> {
    for &source in values {
        if !members.contains(&source) {
            return Err(format!(
                "{field} references OCG {source} 0 R not listed in /OCGs"
            ));
        }
    }
    Ok(())
}

fn check_order_members(
    entries: &[PdfOcOrderEntry],
    members: &BTreeSet<u32>,
    field: &str,
) -> PdfResult<()> {
    for entry in entries {
        match entry {
            PdfOcOrderEntry::Group(source) => check_members(&[*source], members, field)?,
            PdfOcOrderEntry::Array(nested) => check_order_members(nested, members, field)?,
        }
    }
    Ok(())
}

pub(super) fn parse_ocg_array(values: &[Value], field: &str, unique: bool) -> PdfResult<Vec<u32>> {
    parse_ocg_refs(values, field, false, unique)
}

pub(super) fn parse_oc_order_array(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfOcOrderEntry>> {
    parse_order(values, field)
}

pub(super) fn parse_oc_rb_groups_array(values: &[Value], field: &str) -> PdfResult<Vec<Vec<u32>>> {
    parse_rb_groups(values, field)
}

pub(super) fn parse_oc_usage_array(
    values: &[Value],
    field: &str,
) -> PdfResult<Vec<PdfOcUsageApplication>> {
    parse_usage_applications(values, field)
}
