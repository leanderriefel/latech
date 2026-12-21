use super::{Value, Vm, name};
use crate::pdfmark::oc::{
    InlineOcProperty, OcBaseState, OcConfiguration, OcConfigurationSource, OcIntent, OcListMode,
    OcOrderEntry, OcOrderList, OcPolicy, OcProperties, OcPropertiesSource, OcRadioGroup,
    OcRadioGroups, OcReferenceList, OcUsage, OcUsageApplication, OcUsageCreatorInfo, OcUsageEvent,
    OcUsageLanguage, OcUsageNames, OcUsagePageElement, OcUsagePrint, OcUsageState, OcUsageUser,
    OcUsageUserKind, OcUsageValue, OcUsageZoom, OcgDictionary, OcmDictionary, OcmGroup, OcmGroups,
    OcmVisibility,
};
use crate::pdfmark::structure::ObjectName;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

type Dictionary = BTreeMap<Rc<str>, Value>;

const MAX_OCG_REFERENCES: usize = 4096;
const MAX_OC_ORDER_DEPTH: usize = 8;
const MAX_OC_ORDER_ENTRIES: usize = 4096;
const MAX_OC_CONFIGURATIONS: usize = 64;
const MAX_OC_USAGE_APPLICATIONS: usize = 64;
const MAX_OC_USAGE_NAMES: usize = 64;
const MAX_OC_USAGE_VALUE_DEPTH: usize = 16;
const MAX_OC_USAGE_VALUES: usize = 4096;
const MAX_OC_VISIBILITY_DEPTH: usize = 16;
const MAX_OC_VISIBILITY_OPERANDS: usize = 4096;
const OC_USAGE_CATEGORIES: &[&str] = &[
    "CreatorInfo",
    "Language",
    "Export",
    "Zoom",
    "Print",
    "View",
    "User",
    "PageElement",
];

impl Vm {
    pub(super) fn parse_ocg_usage(
        &self,
        value: &Value,
        context: &str,
    ) -> Result<(OcUsage, usize), String> {
        let field = format!("{context} /Usage");
        let fields = self.oc_usage_dictionary(value, &field)?;
        let mut usage = OcUsage::default();
        let mut bytes = std::mem::size_of::<OcUsage>();
        for (key, value) in fields {
            let field = format!("{context} /Usage /{key}");
            let category_bytes = match key.as_ref() {
                "View" => {
                    let (state, category_bytes) = self.parse_oc_usage_view(value, &field)?;
                    usage.view = Some(state);
                    category_bytes
                }
                "Print" => {
                    let (print, category_bytes) = self.parse_oc_usage_print(value, &field)?;
                    usage.print = Some(print);
                    category_bytes
                }
                "Export" => {
                    let (state, category_bytes) = self.parse_oc_usage_export(value, &field)?;
                    usage.export = Some(state);
                    category_bytes
                }
                "Zoom" => {
                    let (zoom, category_bytes) = self.parse_oc_usage_zoom(value, &field)?;
                    usage.zoom = Some(zoom);
                    category_bytes
                }
                "Language" => {
                    let (language, category_bytes) = self.parse_oc_usage_language(value, &field)?;
                    usage.language = Some(language);
                    category_bytes
                }
                "User" => {
                    let (user, category_bytes) = self.parse_oc_usage_user(value, &field)?;
                    usage.user = Some(user);
                    category_bytes
                }
                "PageElement" => {
                    let (page_element, category_bytes) =
                        self.parse_oc_usage_page_element(value, &field)?;
                    usage.page_element = Some(page_element);
                    category_bytes
                }
                "CreatorInfo" => {
                    let (creator_info, category_bytes) =
                        self.parse_oc_usage_creator_info(value, &field)?;
                    usage.creator_info = Some(creator_info);
                    category_bytes
                }
                _ => {
                    return Err(format!(
                        "unsupported or invalid {context} /Usage entry /{key}"
                    ));
                }
            };
            bytes = bytes.saturating_add(category_bytes);
            self.check_allocation(bytes)?;
        }
        Ok((usage, bytes))
    }

    fn oc_usage_dictionary<'a>(
        &'a self,
        value: &Value,
        field: &str,
    ) -> Result<&'a Dictionary, String> {
        match value {
            Value::Dict(id) => Ok(&self.dictionaries[*id].value),
            _ => Err(format!("{field} requires a dictionary")),
        }
    }

    fn parse_oc_usage_view(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageState, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut state = None;
        let mut bytes = std::mem::size_of::<OcUsageState>();
        for (key, value) in fields {
            match key.as_ref() {
                "ViewState" => {
                    state = Some(oc_usage_state(value, &format!("{field} /ViewState"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<OcUsageState>());
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        let state = state.ok_or_else(|| format!("{field} requires /ViewState"))?;
        self.check_allocation(bytes)?;
        Ok((state, bytes))
    }

    fn parse_oc_usage_print(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsagePrint, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut print = OcUsagePrint::default();
        let mut bytes = std::mem::size_of::<OcUsagePrint>();
        for (key, value) in fields {
            match key.as_ref() {
                "PrintState" => {
                    print.state = Some(oc_usage_state(value, &format!("{field} /PrintState"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<OcUsageState>());
                }
                "Subtype" => {
                    let subtype = oc_usage_name(value, &format!("{field} /Subtype"))?;
                    self.check_allocation(bytes.saturating_add(subtype.len()))?;
                    bytes = bytes.saturating_add(subtype.len());
                    print.subtype = Some(subtype);
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        self.check_allocation(bytes)?;
        Ok((print, bytes))
    }

    fn parse_oc_usage_export(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageState, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut state = None;
        let mut bytes = std::mem::size_of::<OcUsageState>();
        for (key, value) in fields {
            match key.as_ref() {
                "ExportState" => {
                    state = Some(oc_usage_state(value, &format!("{field} /ExportState"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<OcUsageState>());
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        let state = state.ok_or_else(|| format!("{field} requires /ExportState"))?;
        self.check_allocation(bytes)?;
        Ok((state, bytes))
    }

    fn parse_oc_usage_zoom(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageZoom, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut zoom = OcUsageZoom::default();
        let mut bytes = std::mem::size_of::<OcUsageZoom>();
        for (key, value) in fields {
            match key.as_ref() {
                "min" => {
                    zoom.min = Some(oc_usage_number(value, &format!("{field} /min"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<f64>());
                }
                "max" => {
                    zoom.max = Some(oc_usage_number(value, &format!("{field} /max"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<f64>());
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        if zoom.min.is_none() && zoom.max.is_none() {
            return Err(format!("{field} requires /min or /max"));
        }
        if let (Some(min), Some(max)) = (zoom.min, zoom.max)
            && min > max
        {
            return Err(format!("{field} requires /min less than or equal to /max"));
        }
        self.check_allocation(bytes)?;
        Ok((zoom, bytes))
    }

    fn parse_oc_usage_language(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageLanguage, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut language = None;
        let mut preferred = None;
        let mut bytes = std::mem::size_of::<OcUsageLanguage>();
        for (key, value) in fields {
            match key.as_ref() {
                "Lang" => {
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| format!("{field} /Lang requires a nonempty string"))?;
                    if raw.is_empty() {
                        return Err(format!("{field} /Lang requires a nonempty string"));
                    }
                    self.check_allocation(bytes.saturating_add(raw.len()))?;
                    bytes = bytes.saturating_add(raw.len());
                    language = Some(raw.to_vec());
                }
                "Preferred" => {
                    preferred = Some(oc_usage_state(value, &format!("{field} /Preferred"))?);
                    bytes = bytes.saturating_add(std::mem::size_of::<OcUsageState>());
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        let language = language.ok_or_else(|| format!("{field} requires /Lang"))?;
        self.check_allocation(bytes)?;
        Ok((
            OcUsageLanguage {
                language,
                preferred,
            },
            bytes,
        ))
    }

    fn parse_oc_usage_user(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageUser, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut kind = None;
        let mut names = None;
        let mut bytes = std::mem::size_of::<OcUsageUser>();
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {
                    kind = Some(match value {
                        Value::Name(name, false) => match name.as_ref() {
                            "Ind" => OcUsageUserKind::Individual,
                            "Ttl" => OcUsageUserKind::Title,
                            "Org" => OcUsageUserKind::Organization,
                            _ => {
                                return Err(format!("{field} /Type requires /Ind, /Ttl or /Org"));
                            }
                        },
                        _ => return Err(format!("{field} /Type requires /Ind, /Ttl or /Org")),
                    });
                }
                "Name" => {
                    names = Some(match value {
                        Value::String(..) => {
                            let raw = self.pdfmark_string(value)?;
                            if raw.is_empty() {
                                return Err(format!(
                                    "{field} /Name requires a nonempty string or array of strings"
                                ));
                            }
                            self.check_allocation(bytes.saturating_add(raw.len()))?;
                            bytes = bytes.saturating_add(raw.len());
                            OcUsageNames::Single(raw.to_vec())
                        }
                        Value::Array(id, false) => {
                            let values = &self.arrays[*id].value;
                            if values.is_empty() || values.len() > MAX_OC_USAGE_NAMES {
                                return Err(format!(
                                    "{field} /Name requires a nonempty string or array of strings"
                                ));
                            }
                            let list_bytes = values.len() * std::mem::size_of::<Vec<u8>>();
                            self.check_allocation(bytes.saturating_add(list_bytes))?;
                            bytes = bytes.saturating_add(list_bytes);
                            let mut list = Vec::with_capacity(values.len());
                            for item in values {
                                let Value::String(..) = item else {
                                    return Err(format!(
                                        "{field} /Name entries require nonempty strings"
                                    ));
                                };
                                let raw = self.pdfmark_string(item)?;
                                if raw.is_empty() {
                                    return Err(format!(
                                        "{field} /Name entries require nonempty strings"
                                    ));
                                }
                                self.check_allocation(bytes.saturating_add(raw.len()))?;
                                bytes = bytes.saturating_add(raw.len());
                                list.push(raw.to_vec());
                            }
                            OcUsageNames::Array(list)
                        }
                        _ => {
                            return Err(format!(
                                "{field} /Name requires a nonempty string or array of strings"
                            ));
                        }
                    });
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        let kind = kind.ok_or_else(|| format!("{field} requires /Type"))?;
        let names = names.ok_or_else(|| format!("{field} requires /Name"))?;
        self.check_allocation(bytes)?;
        Ok((OcUsageUser { kind, names }, bytes))
    }

    fn parse_oc_usage_page_element(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsagePageElement, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut subtype = None;
        let mut bytes = std::mem::size_of::<OcUsagePageElement>();
        for (key, value) in fields {
            match key.as_ref() {
                "Subtype" => {
                    subtype = Some(match value {
                        Value::Name(name, false) => match name.as_ref() {
                            "HF" => OcUsagePageElement::Hf,
                            "FG" => OcUsagePageElement::Fg,
                            "BG" => OcUsagePageElement::Bg,
                            "L" => OcUsagePageElement::L,
                            _ => {
                                return Err(format!(
                                    "{field} /Subtype requires /HF, /FG, /BG or /L"
                                ));
                            }
                        },
                        _ => {
                            return Err(format!("{field} /Subtype requires /HF, /FG, /BG or /L"));
                        }
                    });
                    bytes = bytes.saturating_add(std::mem::size_of::<OcUsagePageElement>());
                }
                _ => return Err(format!("unsupported or invalid {field} entry /{key}")),
            }
        }
        let subtype = subtype.ok_or_else(|| format!("{field} requires /Subtype"))?;
        self.check_allocation(bytes)?;
        Ok((subtype, bytes))
    }

    fn parse_oc_usage_creator_info(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcUsageCreatorInfo, usize), String> {
        let fields = self.oc_usage_dictionary(value, field)?;
        let mut creator = None;
        let mut subtype = None;
        let mut extra = BTreeMap::new();
        let mut bytes = std::mem::size_of::<OcUsageCreatorInfo>();
        let mut values = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Creator" => {
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| format!("{field} /Creator requires a nonempty string"))?;
                    if raw.is_empty() {
                        return Err(format!("{field} /Creator requires a nonempty string"));
                    }
                    self.check_allocation(bytes.saturating_add(raw.len()))?;
                    bytes = bytes.saturating_add(raw.len());
                    creator = Some(raw.to_vec());
                }
                "Subtype" => {
                    let parsed = oc_usage_name(value, &format!("{field} /Subtype"))?;
                    self.check_allocation(bytes.saturating_add(parsed.len()))?;
                    bytes = bytes.saturating_add(parsed.len());
                    subtype = Some(parsed);
                }
                _ => {
                    let (parsed, value_bytes) =
                        self.parse_oc_usage_value(value, field, 0, &mut values)?;
                    let entry_bytes = value_bytes.saturating_add(key.len());
                    self.check_allocation(bytes.saturating_add(entry_bytes))?;
                    bytes = bytes.saturating_add(entry_bytes);
                    extra.insert(Rc::clone(key), parsed);
                }
            }
        }
        let creator = creator.ok_or_else(|| format!("{field} requires /Creator"))?;
        let subtype = subtype.ok_or_else(|| format!("{field} requires /Subtype"))?;
        self.check_allocation(bytes)?;
        Ok((
            OcUsageCreatorInfo {
                creator,
                subtype,
                extra,
            },
            bytes,
        ))
    }

    fn parse_oc_usage_value(
        &self,
        value: &Value,
        field: &str,
        depth: usize,
        values: &mut usize,
    ) -> Result<(OcUsageValue, usize), String> {
        if depth > MAX_OC_USAGE_VALUE_DEPTH {
            return Err(format!(
                "{field} value nesting exceeds {MAX_OC_USAGE_VALUE_DEPTH} levels"
            ));
        }
        *values += 1;
        if *values > MAX_OC_USAGE_VALUES {
            return Err(format!(
                "{field} values exceed {MAX_OC_USAGE_VALUES} entries"
            ));
        }
        let bytes = std::mem::size_of::<OcUsageValue>();
        match value {
            Value::Null => Ok((OcUsageValue::Null, bytes)),
            Value::Bool(flag) => Ok((OcUsageValue::Bool(*flag), bytes)),
            Value::Int(number) => Ok((OcUsageValue::Int(*number), bytes)),
            Value::Real(number) => {
                if !number.is_finite() {
                    return Err(format!("{field} value requires a finite number"));
                }
                Ok((OcUsageValue::Real(*number), bytes))
            }
            Value::Name(name, false) => {
                self.check_allocation(bytes.saturating_add(name.len()))?;
                Ok((
                    OcUsageValue::Name(Rc::clone(name)),
                    bytes.saturating_add(name.len()),
                ))
            }
            Value::String(..) => {
                let raw = self.pdfmark_string(value)?;
                self.check_allocation(bytes.saturating_add(raw.len()))?;
                Ok((
                    OcUsageValue::String(raw.to_vec()),
                    bytes.saturating_add(raw.len()),
                ))
            }
            Value::Array(id, false) => {
                let values_slice = &self.arrays[*id].value;
                let mut total =
                    bytes.saturating_add(values_slice.len() * std::mem::size_of::<OcUsageValue>());
                self.check_allocation(total)?;
                let mut parsed = Vec::with_capacity(values_slice.len());
                for value in values_slice {
                    let (item, item_bytes) =
                        self.parse_oc_usage_value(value, field, depth + 1, values)?;
                    total = total.saturating_add(item_bytes);
                    self.check_allocation(total)?;
                    parsed.push(item);
                }
                Ok((OcUsageValue::Array(parsed), total))
            }
            Value::Dict(id) => {
                let fields = &self.dictionaries[*id].value;
                let mut total =
                    bytes.saturating_add(fields.len() * std::mem::size_of::<OcUsageValue>());
                self.check_allocation(total)?;
                let mut parsed = BTreeMap::new();
                for (key, value) in fields {
                    let (item, item_bytes) =
                        self.parse_oc_usage_value(value, field, depth + 1, values)?;
                    total = total.saturating_add(item_bytes).saturating_add(key.len());
                    self.check_allocation(total)?;
                    parsed.insert(Rc::clone(key), item);
                }
                Ok((OcUsageValue::Dict(parsed), total))
            }
            Value::Array(_, true) => Err(format!("{field} cannot contain indirect references")),
            _ => Err(format!("unsupported {field} value")),
        }
    }

    pub(super) fn parse_oc_properties_source(
        &self,
        value: &Value,
    ) -> Result<(OcPropertiesSource, usize), String> {
        match value {
            Value::Dict(id) => {
                let (properties, bytes) = self.parse_oc_properties_dictionary(
                    &self.dictionaries[*id].value,
                    "pdfmark /OCProperties",
                )?;
                Ok((OcPropertiesSource::Direct(Box::new(properties)), bytes))
            }
            Value::Array(_, true) => {
                let name = self.structure_object_name(value)?;
                let bytes = name.len() + 16;
                Ok((OcPropertiesSource::Named(name), bytes))
            }
            _ => Err("pdfmark /OCProperties requires a dictionary or {name} reference".into()),
        }
    }

    pub(super) fn parse_oc_properties_dictionary(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(OcProperties, usize), String> {
        let mut groups = None;
        let mut default_config = None;
        let mut configs = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "OCGs" => {
                    if groups.is_some() {
                        return Err(format!("duplicate {context} /OCGs"));
                    }
                    let (list, list_bytes) = self.parse_oc_reference_list(
                        value,
                        &format!("{context} /OCGs"),
                        true,
                        false,
                    )?;
                    bytes = bytes.saturating_add(list_bytes);
                    groups = Some(list);
                }
                "D" => {
                    if default_config.is_some() {
                        return Err(format!("duplicate {context} /D"));
                    }
                    let (configuration, config_bytes) =
                        self.parse_oc_configuration_source(value, &format!("{context} /D"))?;
                    bytes = bytes.saturating_add(config_bytes);
                    default_config = Some(configuration);
                }
                "Configs" => {
                    if configs.is_some() {
                        return Err(format!("duplicate {context} /Configs"));
                    }
                    let (values, array_bytes) =
                        self.parse_oc_configs(value, &format!("{context} /Configs"))?;
                    bytes = bytes.saturating_add(array_bytes);
                    configs = Some(values);
                }
                _ => {
                    return Err(format!("unsupported or invalid {context} entry /{key}"));
                }
            }
        }
        let groups = groups.ok_or_else(|| format!("{context} requires /OCGs"))?;
        let default_config = default_config.ok_or_else(|| format!("{context} requires /D"))?;
        self.check_allocation(bytes)?;
        Ok((
            OcProperties {
                groups,
                default_config,
                configs,
            },
            bytes,
        ))
    }

    fn parse_oc_configs(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(Vec<OcConfigurationSource>, usize), String> {
        let values = self
            .literal_array(value)
            .ok_or_else(|| format!("{field} requires an array of configuration dictionaries"))?;
        if values.is_empty() {
            return Err(format!(
                "{field} requires at least one configuration dictionary"
            ));
        }
        if values.len() > MAX_OC_CONFIGURATIONS {
            return Err(format!(
                "{field} exceeds {MAX_OC_CONFIGURATIONS} configurations"
            ));
        }
        let mut bytes = values.len() * std::mem::size_of::<OcConfigurationSource>();
        self.check_allocation(bytes)?;
        let mut configs = Vec::with_capacity(values.len());
        for value in values {
            let (configuration, configuration_bytes) =
                self.parse_oc_configuration_source(value, &format!("{field} entry"))?;
            bytes = bytes.saturating_add(configuration_bytes);
            configs.push(configuration);
        }
        self.check_allocation(bytes)?;
        Ok((configs, bytes))
    }

    fn parse_oc_configuration_source(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcConfigurationSource, usize), String> {
        match value {
            Value::Dict(id) => {
                let (configuration, bytes) =
                    self.parse_oc_configuration(&self.dictionaries[*id].value, field)?;
                Ok((
                    OcConfigurationSource::Direct(Box::new(configuration)),
                    bytes,
                ))
            }
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    format!("{field} requires a configuration dictionary or {{name}} reference")
                })?;
                let bytes = name.len() + 16;
                Ok((OcConfigurationSource::Named(name), bytes))
            }
            _ => Err(format!(
                "{field} requires a configuration dictionary or {{name}} reference"
            )),
        }
    }

    pub(super) fn is_oc_configuration_dictionary(&self, fields: &Dictionary) -> bool {
        if fields.contains_key("Type") {
            return false;
        }
        fields.contains_key("Intent")
            || fields.contains_key("BaseState")
            || fields.contains_key("ON")
            || fields.contains_key("OFF")
            || fields.contains_key("Order")
            || fields.contains_key("RBGroups")
            || fields.contains_key("Locked")
            || fields.contains_key("ListMode")
            || fields.contains_key("AS")
            || matches!(fields.get("Name"), Some(Value::String(..)))
    }

    pub(super) fn parse_oc_configuration(
        &self,
        fields: &Dictionary,
        field: &str,
    ) -> Result<(OcConfiguration, usize), String> {
        let mut configuration = OcConfiguration::default();
        let mut bytes = std::mem::size_of::<OcConfiguration>();
        for (key, value) in fields {
            match key.as_ref() {
                "Name" => {
                    if configuration.name.is_some() {
                        return Err(format!("duplicate {field} /Name"));
                    }
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| format!("{field} /Name requires a string"))?;
                    bytes = bytes.saturating_add(raw.len());
                    self.check_allocation(bytes)?;
                    configuration.name = Some(raw.to_vec());
                }
                "Intent" => {
                    if configuration.intent.is_some() {
                        return Err(format!("duplicate {field} /Intent"));
                    }
                    let (intent, intent_bytes) =
                        self.parse_oc_intent(value, &format!("{field} /Intent"))?;
                    bytes = bytes.saturating_add(intent_bytes);
                    configuration.intent = Some(intent);
                }
                "BaseState" => {
                    if configuration.base_state.is_some() {
                        return Err(format!("duplicate {field} /BaseState"));
                    }
                    configuration.base_state = Some(match name(value) {
                        Ok("ON") => OcBaseState::On,
                        Ok("OFF") => OcBaseState::Off,
                        Ok(other) => {
                            return Err(format!(
                                "{field} /BaseState requires /ON or /OFF, not /{other}"
                            ));
                        }
                        Err(_) => {
                            return Err(format!("{field} /BaseState requires /ON or /OFF"));
                        }
                    });
                }
                "ON" | "OFF" | "Locked" => {
                    let (list, list_bytes) = self.parse_oc_reference_list(
                        value,
                        &format!("{field} /{key}"),
                        false,
                        false,
                    )?;
                    bytes = bytes.saturating_add(list_bytes);
                    match key.as_ref() {
                        "ON" => {
                            if configuration.on.is_some() {
                                return Err(format!("duplicate {field} /ON"));
                            }
                            configuration.on = Some(list);
                        }
                        "OFF" => {
                            if configuration.off.is_some() {
                                return Err(format!("duplicate {field} /OFF"));
                            }
                            configuration.off = Some(list);
                        }
                        _ => {
                            if configuration.locked.is_some() {
                                return Err(format!("duplicate {field} /Locked"));
                            }
                            configuration.locked = Some(list);
                        }
                    }
                }
                "Order" => {
                    if configuration.order.is_some() {
                        return Err(format!("duplicate {field} /Order"));
                    }
                    let (order, order_bytes) =
                        self.parse_oc_order_list(value, &format!("{field} /Order"))?;
                    bytes = bytes.saturating_add(order_bytes);
                    configuration.order = Some(order);
                }
                "RBGroups" => {
                    if configuration.rb_groups.is_some() {
                        return Err(format!("duplicate {field} /RBGroups"));
                    }
                    let (groups, group_bytes) =
                        self.parse_oc_radio_groups(value, &format!("{field} /RBGroups"))?;
                    bytes = bytes.saturating_add(group_bytes);
                    configuration.rb_groups = Some(groups);
                }
                "ListMode" => {
                    if configuration.list_mode.is_some() {
                        return Err(format!("duplicate {field} /ListMode"));
                    }
                    configuration.list_mode = Some(match name(value) {
                        Ok("AllPages") => OcListMode::AllPages,
                        Ok("VisiblePages") => OcListMode::VisiblePages,
                        Ok(other) => {
                            return Err(format!(
                                "{field} /ListMode requires /AllPages or /VisiblePages, not /{other}"
                            ));
                        }
                        Err(_) => {
                            return Err(format!(
                                "{field} /ListMode requires /AllPages or /VisiblePages"
                            ));
                        }
                    });
                }
                "AS" => {
                    if configuration.usage.is_some() {
                        return Err(format!("duplicate {field} /AS"));
                    }
                    let (usage, usage_bytes) =
                        self.parse_oc_usage(value, &format!("{field} /AS"))?;
                    bytes = bytes.saturating_add(usage_bytes);
                    configuration.usage = Some(usage);
                }
                _ => {
                    return Err(format!("unsupported or invalid {field} entry /{key}"));
                }
            }
        }
        self.check_allocation(bytes)?;
        Ok((configuration, bytes))
    }

    fn parse_oc_intent(&self, value: &Value, field: &str) -> Result<(OcIntent, usize), String> {
        match value {
            Value::Name(name, false) => {
                if name.is_empty() {
                    return Err(format!("{field} requires a nonempty name"));
                }
                let bytes = name.len() + 16;
                Ok((OcIntent::Name(Rc::clone(name)), bytes))
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                if values.is_empty() {
                    return Err(format!("{field} requires at least one name"));
                }
                let mut bytes = values.len() * 16;
                self.check_allocation(bytes)?;
                let mut names = Vec::with_capacity(values.len());
                for value in values {
                    let Value::Name(name, false) = value else {
                        return Err(format!("{field} entries require names"));
                    };
                    if name.is_empty() {
                        return Err(format!("{field} entries require nonempty names"));
                    }
                    bytes = bytes.saturating_add(name.len());
                    names.push(Rc::clone(name));
                }
                self.check_allocation(bytes)?;
                Ok((OcIntent::Array(names), bytes))
            }
            _ => Err(format!("{field} requires a name or array of names")),
        }
    }

    fn parse_oc_reference_list(
        &self,
        value: &Value,
        field: &str,
        unique: bool,
        nonempty: bool,
    ) -> Result<(OcReferenceList, usize), String> {
        match value {
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    format!("{field} requires an array or {{name}} array reference")
                })?;
                let bytes = name.len() + 16;
                Ok((OcReferenceList::Named(name), bytes))
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                if values.is_empty() && nonempty {
                    return Err(format!("{field} requires at least one OCG reference"));
                }
                if values.len() > MAX_OCG_REFERENCES {
                    return Err(format!(
                        "{field} exceeds {MAX_OCG_REFERENCES} OCG references"
                    ));
                }
                let bytes = values.len() * std::mem::size_of::<ObjectName>();
                self.check_allocation(bytes)?;
                let mut seen = BTreeSet::new();
                let mut references = Vec::with_capacity(values.len());
                for value in values {
                    let name = self
                        .structure_object_name(value)
                        .map_err(|_| format!("{field} entries require {{name}} OCG references"))?;
                    if unique && !seen.insert(name.clone()) {
                        return Err(format!("{field} repeats OCG reference {name}"));
                    }
                    references.push(name);
                }
                Ok((OcReferenceList::Direct(references), bytes))
            }
            _ => Err(format!(
                "{field} requires an array or {{name}} array reference"
            )),
        }
    }

    fn parse_oc_order_list(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcOrderList, usize), String> {
        match value {
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    format!("{field} requires an array or {{name}} array reference")
                })?;
                let bytes = name.len() + 16;
                Ok((OcOrderList::Named(name), bytes))
            }
            Value::Array(id, false) => {
                let values = &self.arrays[*id].value;
                let mut entries = 0usize;
                let (order, bytes) = self.parse_oc_order_entries(values, field, 0, &mut entries)?;
                Ok((OcOrderList::Direct(order), bytes))
            }
            _ => Err(format!(
                "{field} requires an array or {{name}} array reference"
            )),
        }
    }

    fn parse_oc_order_entries(
        &self,
        values: &[Value],
        field: &str,
        depth: usize,
        entries: &mut usize,
    ) -> Result<(Vec<OcOrderEntry>, usize), String> {
        if depth > MAX_OC_ORDER_DEPTH {
            return Err(format!(
                "{field} nesting exceeds {MAX_OC_ORDER_DEPTH} levels"
            ));
        }
        let mut bytes = values.len() * std::mem::size_of::<OcOrderEntry>();
        self.check_allocation(bytes)?;
        let mut parsed = Vec::with_capacity(values.len());
        for value in values {
            *entries += 1;
            if *entries > MAX_OC_ORDER_ENTRIES {
                return Err(format!(
                    "{field} exceeds {MAX_OC_ORDER_ENTRIES} order entries"
                ));
            }
            match value {
                Value::Array(id, false) => {
                    let (nested, nested_bytes) = self.parse_oc_order_entries(
                        &self.arrays[*id].value,
                        field,
                        depth + 1,
                        entries,
                    )?;
                    bytes = bytes.saturating_add(nested_bytes);
                    parsed.push(OcOrderEntry::Array(nested));
                }
                _ => {
                    let name = self.structure_object_name(value).map_err(|_| {
                        format!("{field} entries require {{name}} OCG references or nested arrays")
                    })?;
                    parsed.push(OcOrderEntry::Group(name));
                }
            }
        }
        Ok((parsed, bytes))
    }

    fn parse_oc_radio_groups(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(OcRadioGroups, usize), String> {
        let values = self
            .literal_array(value)
            .ok_or_else(|| format!("{field} requires an array of arrays"))?;
        if values.len() > MAX_OCG_REFERENCES {
            return Err(format!("{field} exceeds {MAX_OCG_REFERENCES} groups"));
        }
        let mut bytes = values.len() * std::mem::size_of::<OcRadioGroup>();
        self.check_allocation(bytes)?;
        let mut groups = Vec::with_capacity(values.len());
        for value in values {
            let (group, group_bytes) = match value {
                Value::Array(_, true) => {
                    let name = self.structure_object_name(value).map_err(|_| {
                        format!("{field} entries require arrays or {{name}} array references")
                    })?;
                    let bytes = name.len() + 16;
                    (OcRadioGroup::Named(name), bytes)
                }
                Value::Array(id, false) => {
                    let values = &self.arrays[*id].value;
                    if values.is_empty() {
                        return Err(format!("{field} group requires at least one OCG reference"));
                    }
                    if values.len() > MAX_OCG_REFERENCES {
                        return Err(format!(
                            "{field} group exceeds {MAX_OCG_REFERENCES} OCG references"
                        ));
                    }
                    let group_bytes = values.len() * std::mem::size_of::<ObjectName>();
                    self.check_allocation(group_bytes)?;
                    let mut seen = BTreeSet::new();
                    let mut references = Vec::with_capacity(values.len());
                    for value in values {
                        let name = self.structure_object_name(value).map_err(|_| {
                            format!("{field} group entries require {{name}} OCG references")
                        })?;
                        if !seen.insert(name.clone()) {
                            return Err(format!("{field} group repeats OCG reference {name}"));
                        }
                        references.push(name);
                    }
                    (OcRadioGroup::Direct(references), group_bytes)
                }
                _ => {
                    return Err(format!(
                        "{field} entries require arrays or {{name}} array references"
                    ));
                }
            };
            bytes = bytes.saturating_add(group_bytes);
            groups.push(group);
        }
        self.check_allocation(bytes)?;
        Ok((OcRadioGroups::Direct(groups), bytes))
    }

    fn parse_oc_usage(
        &self,
        value: &Value,
        field: &str,
    ) -> Result<(Vec<OcUsageApplication>, usize), String> {
        let values = self
            .literal_array(value)
            .ok_or_else(|| format!("{field} requires an array"))?;
        if values.len() > MAX_OC_USAGE_APPLICATIONS {
            return Err(format!(
                "{field} exceeds {MAX_OC_USAGE_APPLICATIONS} usage applications"
            ));
        }
        let mut bytes = values.len() * std::mem::size_of::<OcUsageApplication>();
        self.check_allocation(bytes)?;
        let mut parsed = Vec::with_capacity(values.len());
        for value in values {
            let Value::Dict(id) = value else {
                return Err(format!("{field} entries require dictionaries"));
            };
            let (application, application_bytes) =
                self.parse_oc_usage_application(&self.dictionaries[*id].value, field)?;
            bytes = bytes.saturating_add(application_bytes);
            parsed.push(application);
        }
        self.check_allocation(bytes)?;
        Ok((parsed, bytes))
    }

    fn parse_oc_usage_application(
        &self,
        fields: &Dictionary,
        field: &str,
    ) -> Result<(OcUsageApplication, usize), String> {
        let context = format!("{field} entry");
        let mut event = None;
        let mut groups = None;
        let mut categories = None;
        let mut bytes = std::mem::size_of::<OcUsageApplication>();
        for (key, value) in fields {
            match key.as_ref() {
                "Event" => {
                    if event.is_some() {
                        return Err(format!("duplicate {context} /Event"));
                    }
                    event = Some(match name(value) {
                        Ok("View") => OcUsageEvent::View,
                        Ok("Print") => OcUsageEvent::Print,
                        Ok("Export") => OcUsageEvent::Export,
                        Ok(other) => {
                            return Err(format!(
                                "{context} /Event requires /View, /Print or /Export, not /{other}"
                            ));
                        }
                        Err(_) => {
                            return Err(format!(
                                "{context} /Event requires /View, /Print or /Export"
                            ));
                        }
                    });
                }
                "OCGs" => {
                    if groups.is_some() {
                        return Err(format!("duplicate {context} /OCGs"));
                    }
                    let (list, list_bytes) = self.parse_oc_reference_list(
                        value,
                        &format!("{context} /OCGs"),
                        true,
                        false,
                    )?;
                    bytes = bytes.saturating_add(list_bytes);
                    groups = Some(list);
                }
                "Category" => {
                    if categories.is_some() {
                        return Err(format!("duplicate {context} /Category"));
                    }
                    let values = self
                        .literal_array(value)
                        .ok_or_else(|| format!("{context} /Category requires an array of names"))?;
                    if values.is_empty() {
                        return Err(format!("{context} /Category requires at least one name"));
                    }
                    let mut names = Vec::with_capacity(values.len());
                    for value in values {
                        let Value::Name(name, false) = value else {
                            return Err(format!("{context} /Category entries require names"));
                        };
                        if name.is_empty() {
                            return Err(format!(
                                "{context} /Category entries require nonempty names"
                            ));
                        }
                        if !OC_USAGE_CATEGORIES.contains(&name.as_ref()) {
                            return Err(format!(
                                "{context} /Category entry /{name} is not a standard usage category"
                            ));
                        }
                        names.push(Rc::clone(name));
                    }
                    categories = Some(names);
                }
                _ => {
                    return Err(format!("unsupported or invalid {context} entry /{key}"));
                }
            }
        }
        let event = event.ok_or_else(|| format!("{context} requires /Event"))?;
        let groups = groups.ok_or_else(|| format!("{context} requires /OCGs"))?;
        self.check_allocation(bytes)?;
        Ok((
            OcUsageApplication {
                event,
                groups,
                categories,
            },
            bytes,
        ))
    }

    pub(super) fn parse_ocg_dictionary(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(OcgDictionary, usize), String> {
        let legacy = context == "pdfmark /OCG";
        let mut name = None;
        let mut usage = None;
        let mut bytes = 0usize;
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {
                    if !matches!(value, Value::Name(kind, false) if kind.as_ref() == "OCG") {
                        return Err(format!("{context} /Type requires /OCG"));
                    }
                }
                "Name" => {
                    let raw = self
                        .pdfmark_string(value)
                        .map_err(|_| format!("{context} /Name requires a byte string"))?;
                    if raw.is_empty() {
                        return Err(format!("{context} /Name requires a non-empty string"));
                    }
                    self.check_allocation(bytes.saturating_add(raw.len()))?;
                    bytes = bytes.saturating_add(raw.len());
                    name = Some(raw.to_vec());
                }
                "Usage" => {
                    let (parsed, usage_bytes) = self.parse_ocg_usage(value, context)?;
                    self.check_allocation(bytes.saturating_add(usage_bytes))?;
                    bytes = bytes.saturating_add(usage_bytes);
                    usage = Some(parsed);
                }
                _ => {
                    return Err(if legacy {
                        format!("unsupported /PUT pdfmark dictionary key /{key}")
                    } else {
                        format!("unsupported {context} entry /{key}")
                    });
                }
            }
        }
        let name = name.ok_or_else(|| {
            if legacy {
                "/PUT pdfmark dictionary requires /Name".to_string()
            } else {
                format!("{context} requires /Name")
            }
        })?;
        self.check_allocation(bytes)?;
        Ok((OcgDictionary { name, usage }, bytes))
    }

    pub(super) fn parse_inline_oc_property(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(InlineOcProperty, usize), String> {
        match fields.get("Type") {
            Some(Value::Name(kind, false)) if kind.as_ref() == "OCG" => {
                let (group, bytes) =
                    self.parse_ocg_dictionary(fields, &format!("{context} OCG"))?;
                Ok((InlineOcProperty::Group(group), bytes))
            }
            Some(Value::Name(kind, false)) if kind.as_ref() == "OCMD" => {
                let (membership, bytes) =
                    self.parse_ocmd_dictionary(fields, &format!("{context} OCMD"))?;
                Ok((InlineOcProperty::Membership(membership), bytes))
            }
            _ => Err(format!(
                "{context} dictionary requires /Type /OCG or /Type /OCMD"
            )),
        }
    }

    fn parse_ocm_inline_group(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(OcgDictionary, usize), String> {
        if !matches!(
            fields.get("Type"),
            Some(Value::Name(kind, false)) if kind.as_ref() == "OCG"
        ) {
            return Err(format!("{context} requires /Type /OCG"));
        }
        self.parse_ocg_dictionary(fields, context)
    }

    pub(super) fn parse_ocmd_dictionary(
        &self,
        fields: &Dictionary,
        context: &str,
    ) -> Result<(OcmDictionary, usize), String> {
        if !matches!(fields.get("Type"), Some(Value::Name(name, false)) if name.as_ref() == "OCMD")
        {
            return Err(format!("{context} requires /Type /OCMD"));
        }
        let mut membership = OcmDictionary::default();
        let mut bytes = std::mem::size_of::<OcmDictionary>();
        for (key, value) in fields {
            match key.as_ref() {
                "Type" => {}
                "OCGs" => {
                    if membership.groups.is_some() {
                        return Err(format!("duplicate {context} /OCGs"));
                    }
                    let (groups, group_bytes) = match value {
                        Value::Array(_, true) => {
                            let name = self
                                .structure_object_name(value)
                                .map_err(|_| {
                                    format!(
                                        "{context} /OCGs requires a {{name}} reference or array of {{name}} OCG references or direct /Type /OCG dictionaries"
                                    )
                                })?;
                            let bytes = name.len() + 16;
                            (OcmGroups::Named(name), bytes)
                        }
                        Value::Dict(id) => {
                            let (group, group_bytes) = self.parse_ocm_inline_group(
                                &self.dictionaries[*id].value,
                                &format!("{context} /OCGs"),
                            )?;
                            let bytes =
                                group_bytes.saturating_add(std::mem::size_of::<OcgDictionary>());
                            self.check_allocation(bytes)?;
                            (OcmGroups::Dictionary(Box::new(group)), bytes)
                        }
                        Value::Array(id, false) => {
                            let values = &self.arrays[*id].value;
                            if values.len() > MAX_OCG_REFERENCES {
                                return Err(format!(
                                    "{context} /OCGs exceeds {MAX_OCG_REFERENCES} references"
                                ));
                            }
                            let mut bytes = values.len() * std::mem::size_of::<OcmGroup>();
                            self.check_allocation(bytes)?;
                            let mut references = Vec::with_capacity(values.len());
                            for value in values {
                                match value {
                                    Value::Array(_, true) => {
                                        let name = self.structure_object_name(value).map_err(|_| {
                                            format!(
                                                "{context} /OCGs entries require {{name}} OCG references or direct /Type /OCG dictionaries"
                                            )
                                        })?;
                                        references.push(OcmGroup::Reference(name));
                                    }
                                    Value::Dict(id) => {
                                        let (group, group_bytes) = self.parse_ocm_inline_group(
                                            &self.dictionaries[*id].value,
                                            &format!("{context} /OCGs"),
                                        )?;
                                        self.check_allocation(bytes.saturating_add(group_bytes))?;
                                        bytes = bytes.saturating_add(group_bytes);
                                        references.push(OcmGroup::Dictionary(Box::new(group)));
                                    }
                                    _ => {
                                        return Err(format!(
                                            "{context} /OCGs entries require {{name}} OCG references or direct /Type /OCG dictionaries"
                                        ));
                                    }
                                }
                            }
                            (OcmGroups::Direct(references), bytes)
                        }
                        _ => {
                            return Err(format!(
                                "{context} /OCGs requires a {{name}} reference or array of {{name}} OCG references or direct /Type /OCG dictionaries"
                            ));
                        }
                    };
                    bytes = bytes.saturating_add(group_bytes);
                    membership.groups = Some(groups);
                }
                "P" => {
                    if membership.policy.is_some() {
                        return Err(format!("duplicate {context} /P"));
                    }
                    membership.policy = Some(match name(value) {
                        Ok("AllOn") => OcPolicy::AllOn,
                        Ok("AnyOn") => OcPolicy::AnyOn,
                        Ok("AnyOff") => OcPolicy::AnyOff,
                        Ok("AllOff") => OcPolicy::AllOff,
                        Ok(other) => {
                            return Err(format!(
                                "{context} /P requires /AllOn, /AnyOn, /AnyOff or /AllOff, not /{other}"
                            ));
                        }
                        Err(_) => {
                            return Err(format!(
                                "{context} /P requires /AllOn, /AnyOn, /AnyOff or /AllOff"
                            ));
                        }
                    });
                }
                "VE" => {
                    if membership.visibility.is_some() {
                        return Err(format!("duplicate {context} /VE"));
                    }
                    let values = self
                        .literal_array(value)
                        .ok_or_else(|| format!("{context} /VE requires an array"))?;
                    let mut operands = 0usize;
                    let (visibility, visibility_bytes) = self.parse_ocm_visibility(
                        values,
                        &format!("{context} /VE"),
                        0,
                        &mut operands,
                    )?;
                    bytes = bytes.saturating_add(visibility_bytes);
                    membership.visibility = Some(visibility);
                }
                _ => {
                    return Err(format!("unsupported or invalid {context} entry /{key}"));
                }
            }
        }
        self.check_allocation(bytes)?;
        Ok((membership, bytes))
    }

    fn parse_ocm_visibility(
        &self,
        values: &[Value],
        field: &str,
        depth: usize,
        operands: &mut usize,
    ) -> Result<(OcmVisibility, usize), String> {
        if depth >= MAX_OC_VISIBILITY_DEPTH {
            return Err(format!(
                "{field} nesting exceeds {MAX_OC_VISIBILITY_DEPTH} levels"
            ));
        }
        let Some((operator, operands_values)) = values.split_first() else {
            return Err(format!("{field} requires an operator and operands"));
        };
        let Value::Name(operator, false) = operator else {
            return Err(format!("{field} expression requires /And, /Or or /Not"));
        };
        let bytes = std::mem::size_of::<OcmVisibility>();
        self.check_allocation(bytes)?;
        match operator.as_ref() {
            "Not" => {
                if operands_values.len() != 1 {
                    return Err(format!("{field} /Not requires exactly one operand"));
                }
                let (inner, inner_bytes) = self.parse_ocm_visibility_operand(
                    &operands_values[0],
                    field,
                    depth + 1,
                    operands,
                )?;
                Ok((OcmVisibility::Not(Box::new(inner)), bytes + inner_bytes))
            }
            "And" | "Or" => {
                if operands_values.is_empty() {
                    return Err(format!("{field} /{operator} requires at least one operand"));
                }
                let mut entries = Vec::with_capacity(operands_values.len());
                let mut total = bytes;
                for value in operands_values {
                    let (entry, entry_bytes) =
                        self.parse_ocm_visibility_operand(value, field, depth + 1, operands)?;
                    total = total.saturating_add(entry_bytes);
                    entries.push(entry);
                }
                if operator.as_ref() == "And" {
                    Ok((OcmVisibility::And(entries), total))
                } else {
                    Ok((OcmVisibility::Or(entries), total))
                }
            }
            other => Err(format!(
                "{field} operator requires /And, /Or or /Not, not /{other}"
            )),
        }
    }

    fn parse_ocm_visibility_operand(
        &self,
        value: &Value,
        field: &str,
        depth: usize,
        operands: &mut usize,
    ) -> Result<(OcmVisibility, usize), String> {
        *operands += 1;
        if *operands > MAX_OC_VISIBILITY_OPERANDS {
            return Err(format!(
                "{field} exceeds {MAX_OC_VISIBILITY_OPERANDS} operands"
            ));
        }
        match value {
            Value::Array(id, false) => {
                self.parse_ocm_visibility(&self.arrays[*id].value, field, depth, operands)
            }
            Value::Array(_, true) => {
                let name = self.structure_object_name(value).map_err(|_| {
                    format!(
                        "{field} operands require {{name}} OCG references or nested expressions or direct /Type /OCG dictionaries"
                    )
                })?;
                let bytes = name.len() + 16;
                Ok((OcmVisibility::Group(name), bytes))
            }
            Value::Dict(id) => {
                let (group, bytes) = self.parse_ocm_inline_group(
                    &self.dictionaries[*id].value,
                    &format!("{field} OCG"),
                )?;
                Ok((
                    OcmVisibility::Dictionary(Box::new(group)),
                    bytes.saturating_add(std::mem::size_of::<OcgDictionary>()),
                ))
            }
            _ => Err(format!(
                "{field} operands require {{name}} OCG references or nested expressions or direct /Type /OCG dictionaries"
            )),
        }
    }

    fn literal_array(&self, value: &Value) -> Option<&[Value]> {
        match value {
            Value::Array(id, false) => Some(&self.arrays[*id].value),
            _ => None,
        }
    }
}

fn oc_usage_state(value: &Value, field: &str) -> Result<OcUsageState, String> {
    match value {
        Value::Name(name, false) if name.as_ref() == "ON" => Ok(OcUsageState::On),
        Value::Name(name, false) if name.as_ref() == "OFF" => Ok(OcUsageState::Off),
        _ => Err(format!("{field} requires /ON or /OFF")),
    }
}

fn oc_usage_name(value: &Value, field: &str) -> Result<Rc<str>, String> {
    match value {
        Value::Name(name, false) if !name.is_empty() => Ok(Rc::clone(name)),
        _ => Err(format!("{field} requires a nonempty name")),
    }
}

fn oc_usage_number(value: &Value, field: &str) -> Result<f64, String> {
    let number = match value {
        Value::Int(number) => f64::from(*number),
        Value::Real(number) => *number,
        _ => return Err(format!("{field} requires a finite nonnegative number")),
    };
    if !number.is_finite() || number < 0.0 {
        return Err(format!("{field} requires a finite nonnegative number"));
    }
    Ok(number)
}
