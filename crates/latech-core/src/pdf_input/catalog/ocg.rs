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

#[derive(Clone, Debug)]
pub enum PdfOcOrderEntry {
    Group(u32),
    Array(Vec<PdfOcOrderEntry>),
}

#[derive(Clone, Debug)]
pub struct PdfOcUsageApplication {
    pub event: PdfOcUsageEvent,
    pub groups: Vec<u32>,
    pub categories: Option<Vec<Rc<[u8]>>>,
}

#[derive(Clone, Debug, Default)]
pub struct PdfOcConfiguration {
    pub name: Option<Rc<[u8]>>,
    pub base_state: Option<PdfOcBaseState>,
    pub on: Option<Vec<u32>>,
    pub off: Option<Vec<u32>>,
    pub order: Option<Vec<PdfOcOrderEntry>>,
    pub rb_groups: Option<Vec<Vec<u32>>>,
    pub locked: Option<Vec<u32>>,
    pub list_mode: Option<PdfOcListMode>,
    pub usage: Option<Vec<PdfOcUsageApplication>>,
}

#[derive(Clone, Debug)]
pub struct PdfOcProperties {
    pub groups: Vec<u32>,
    pub default_config: PdfOcConfiguration,
    pub configs: Option<Vec<PdfOcConfiguration>>,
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
                groups = Some(parse_ocg_refs(
                    values,
                    "PDF /OCProperties /OCGs",
                    false,
                    true,
                )?);
            }
            (b"OCGs", _) => return Err("PDF /OCProperties /OCGs requires an array".into()),
            (b"D", Value::Dict(configuration)) => {
                default_config = Some(parse_configuration(configuration, "PDF /OCProperties /D")?);
            }
            (b"D", _) => return Err("PDF /OCProperties /D requires a dictionary".into()),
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
                    let Value::Dict(configuration) = value else {
                        return Err(
                            "PDF /OCProperties /Configs entries require dictionaries".into()
                        );
                    };
                    parsed.push(parse_configuration(
                        configuration,
                        "PDF /OCProperties /Configs entry",
                    )?);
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
    let members = groups.iter().copied().collect::<BTreeSet<_>>();
    check_configuration_membership(&default_config, &members, "PDF /OCProperties /D")?;
    if let Some(configs) = &configs {
        for (index, configuration) in configs.iter().enumerate() {
            check_configuration_membership(
                configuration,
                &members,
                &format!("PDF /OCProperties /Configs[{index}]"),
            )?;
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

fn parse_configuration(
    dictionary: &Dictionary<SourceRef>,
    field: &str,
) -> PdfResult<PdfOcConfiguration> {
    let mut configuration = PdfOcConfiguration::default();
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Name", Value::String(name)) => configuration.name = Some(Rc::clone(name)),
            (b"Name", _) => return Err(format!("{field} /Name requires a string")),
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
            (b"ON", Value::Array(values)) => {
                configuration.on = Some(parse_ocg_refs(
                    values,
                    &format!("{field} /ON"),
                    false,
                    false,
                )?);
            }
            (b"ON", _) => return Err(format!("{field} /ON requires an array")),
            (b"OFF", Value::Array(values)) => {
                configuration.off = Some(parse_ocg_refs(
                    values,
                    &format!("{field} /OFF"),
                    false,
                    false,
                )?);
            }
            (b"OFF", _) => return Err(format!("{field} /OFF requires an array")),
            (b"Order", Value::Array(values)) => {
                configuration.order = Some(parse_order(values, &format!("{field} /Order"))?);
            }
            (b"Order", _) => return Err(format!("{field} /Order requires an array")),
            (b"RBGroups", Value::Array(groups)) => {
                if groups.len() > MAX_OCG_REFERENCES {
                    return Err(format!(
                        "{field} /RBGroups exceeds {MAX_OCG_REFERENCES} groups"
                    ));
                }
                let mut parsed = Vec::with_capacity(groups.len());
                for group in groups.iter() {
                    let Value::Array(values) = group else {
                        return Err(format!("{field} /RBGroups entries require arrays"));
                    };
                    parsed.push(parse_ocg_refs(
                        values,
                        &format!("{field} /RBGroups group"),
                        true,
                        true,
                    )?);
                }
                configuration.rb_groups = Some(parsed);
            }
            (b"RBGroups", _) => return Err(format!("{field} /RBGroups requires an array")),
            (b"Locked", Value::Array(values)) => {
                configuration.locked = Some(parse_ocg_refs(
                    values,
                    &format!("{field} /Locked"),
                    false,
                    false,
                )?);
            }
            (b"Locked", _) => return Err(format!("{field} /Locked requires an array")),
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
                if values.len() > MAX_OC_USAGE_APPLICATIONS {
                    return Err(format!(
                        "{field} /AS exceeds {MAX_OC_USAGE_APPLICATIONS} usage applications"
                    ));
                }
                let mut parsed = Vec::with_capacity(values.len());
                for value in values.iter() {
                    let Value::Dict(application) = value else {
                        return Err(format!("{field} /AS entries require dictionaries"));
                    };
                    parsed.push(parse_usage_application(
                        application,
                        &format!("{field} /AS entry"),
                    )?);
                }
                configuration.usage = Some(parsed);
            }
            (b"AS", _) => return Err(format!("{field} /AS requires an array")),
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
            (b"OCGs", Value::Array(values)) => {
                groups = Some(parse_ocg_refs(
                    values,
                    &format!("{field} /OCGs"),
                    false,
                    true,
                )?);
            }
            (b"OCGs", _) => return Err(format!("{field} /OCGs requires an array")),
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

fn check_configuration_membership(
    configuration: &PdfOcConfiguration,
    members: &BTreeSet<u32>,
    field: &str,
) -> PdfResult<()> {
    if let Some(values) = &configuration.on {
        check_members(values, members, &format!("{field} /ON"))?;
    }
    if let Some(values) = &configuration.off {
        check_members(values, members, &format!("{field} /OFF"))?;
    }
    if let Some(values) = &configuration.locked {
        check_members(values, members, &format!("{field} /Locked"))?;
    }
    if let Some(order) = &configuration.order {
        check_order_members(order, members, &format!("{field} /Order"))?;
    }
    if let Some(groups) = &configuration.rb_groups {
        for group in groups {
            check_members(group, members, &format!("{field} /RBGroups group"))?;
        }
    }
    if let Some(applications) = &configuration.usage {
        for application in applications {
            check_members(&application.groups, members, &format!("{field} /AS /OCGs"))?;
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
