use super::{string, structure::ObjectName};
use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub(crate) enum OcReferenceList {
    Direct(Vec<ObjectName>),
    Named(ObjectName),
}

#[derive(Clone, Debug)]
pub(crate) enum OcOrderEntry {
    Group(ObjectName),
    Array(Vec<OcOrderEntry>),
}

#[derive(Clone, Debug)]
pub(crate) enum OcOrderList {
    Direct(Vec<OcOrderEntry>),
    Named(ObjectName),
}

#[derive(Clone, Debug)]
pub(crate) enum OcRadioGroup {
    Direct(Vec<ObjectName>),
    Named(ObjectName),
}

#[derive(Clone, Debug)]
pub(crate) enum OcRadioGroups {
    Direct(Vec<OcRadioGroup>),
}

#[derive(Clone, Debug)]
pub(crate) enum OcIntent {
    Name(Rc<str>),
    Array(Vec<Rc<str>>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcBaseState {
    On,
    Off,
}

impl OcBaseState {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcListMode {
    AllPages,
    VisiblePages,
}

impl OcListMode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AllPages => "AllPages",
            Self::VisiblePages => "VisiblePages",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcUsageEvent {
    View,
    Print,
    Export,
}

impl OcUsageEvent {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::View => "View",
            Self::Print => "Print",
            Self::Export => "Export",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OcUsageApplication {
    pub(crate) event: OcUsageEvent,
    pub(crate) groups: OcReferenceList,
    pub(crate) categories: Option<Vec<Rc<str>>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcUsageState {
    On,
    Off,
}

impl OcUsageState {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcUsageUserKind {
    Individual,
    Title,
    Organization,
}

impl OcUsageUserKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Individual => "Ind",
            Self::Title => "Ttl",
            Self::Organization => "Org",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcUsagePageElement {
    Hf,
    Fg,
    Bg,
    L,
}

impl OcUsagePageElement {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Hf => "HF",
            Self::Fg => "FG",
            Self::Bg => "BG",
            Self::L => "L",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OcUsagePrint {
    pub(crate) state: Option<OcUsageState>,
    pub(crate) subtype: Option<Rc<str>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OcUsageZoom {
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct OcUsageLanguage {
    pub(crate) language: Vec<u8>,
    pub(crate) preferred: Option<OcUsageState>,
}

#[derive(Clone, Debug)]
pub(crate) enum OcUsageNames {
    Single(Vec<u8>),
    Array(Vec<Vec<u8>>),
}

#[derive(Clone, Debug)]
pub(crate) struct OcUsageUser {
    pub(crate) kind: OcUsageUserKind,
    pub(crate) names: OcUsageNames,
}

#[derive(Clone, Debug)]
pub(crate) enum OcUsageValue {
    Null,
    Bool(bool),
    Int(i32),
    Real(f64),
    Name(Rc<str>),
    String(Vec<u8>),
    Array(Vec<OcUsageValue>),
    Dict(BTreeMap<Rc<str>, OcUsageValue>),
}

#[derive(Clone, Debug)]
pub(crate) struct OcUsageCreatorInfo {
    pub(crate) creator: Vec<u8>,
    pub(crate) subtype: Rc<str>,
    pub(crate) extra: BTreeMap<Rc<str>, OcUsageValue>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OcUsage {
    pub(crate) view: Option<OcUsageState>,
    pub(crate) print: Option<OcUsagePrint>,
    pub(crate) export: Option<OcUsageState>,
    pub(crate) zoom: Option<OcUsageZoom>,
    pub(crate) language: Option<OcUsageLanguage>,
    pub(crate) user: Option<OcUsageUser>,
    pub(crate) page_element: Option<OcUsagePageElement>,
    pub(crate) creator_info: Option<OcUsageCreatorInfo>,
}

impl OcUsage {
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"<<");
        if let Some(state) = self.view {
            out.extend_from_slice(b" /View << /ViewState /");
            out.extend_from_slice(state.name().as_bytes());
            out.extend_from_slice(b" >>");
        }
        if let Some(print) = &self.print {
            out.extend_from_slice(b" /Print <<");
            if let Some(state) = print.state {
                out.extend_from_slice(b" /PrintState /");
                out.extend_from_slice(state.name().as_bytes());
            }
            if let Some(subtype) = &print.subtype {
                out.extend_from_slice(b" /Subtype ");
                write_oc_usage_name(out, subtype);
            }
            out.extend_from_slice(b" >>");
        }
        if let Some(state) = self.export {
            out.extend_from_slice(b" /Export << /ExportState /");
            out.extend_from_slice(state.name().as_bytes());
            out.extend_from_slice(b" >>");
        }
        if let Some(zoom) = &self.zoom {
            out.extend_from_slice(b" /Zoom <<");
            if let Some(min) = zoom.min {
                put!(out, " /min {min}");
            }
            if let Some(max) = zoom.max {
                put!(out, " /max {max}");
            }
            out.extend_from_slice(b" >>");
        }
        if let Some(language) = &self.language {
            out.extend_from_slice(b" /Language << /Lang ");
            string(out, &language.language);
            if let Some(preferred) = language.preferred {
                out.extend_from_slice(b" /Preferred /");
                out.extend_from_slice(preferred.name().as_bytes());
            }
            out.extend_from_slice(b" >>");
        }
        if let Some(user) = &self.user {
            out.extend_from_slice(b" /User << /Type /");
            out.extend_from_slice(user.kind.name().as_bytes());
            match &user.names {
                OcUsageNames::Single(name) => {
                    out.extend_from_slice(b" /Name ");
                    string(out, name);
                }
                OcUsageNames::Array(names) => {
                    out.extend_from_slice(b" /Name [");
                    for name in names {
                        out.push(b' ');
                        string(out, name);
                    }
                    out.extend_from_slice(b" ]");
                }
            }
            out.extend_from_slice(b" >>");
        }
        if let Some(page_element) = self.page_element {
            out.extend_from_slice(b" /PageElement << /Subtype /");
            out.extend_from_slice(page_element.name().as_bytes());
            out.extend_from_slice(b" >>");
        }
        if let Some(creator_info) = &self.creator_info {
            out.extend_from_slice(b" /CreatorInfo << /Creator ");
            string(out, &creator_info.creator);
            out.extend_from_slice(b" /Subtype ");
            write_oc_usage_name(out, &creator_info.subtype);
            for (key, value) in &creator_info.extra {
                out.push(b' ');
                write_oc_usage_name(out, key);
                out.push(b' ');
                write_oc_usage_value(out, value);
            }
            out.extend_from_slice(b" >>");
        }
        out.extend_from_slice(b" >>");
    }
}

fn write_oc_usage_name(out: &mut Vec<u8>, name: &str) {
    out.push(b'/');
    if !name.is_empty() {
        out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
    }
}

fn write_oc_usage_value(out: &mut Vec<u8>, value: &OcUsageValue) {
    match value {
        OcUsageValue::Null => out.extend_from_slice(b"null"),
        OcUsageValue::Bool(true) => out.extend_from_slice(b"true"),
        OcUsageValue::Bool(false) => out.extend_from_slice(b"false"),
        OcUsageValue::Int(value) => put!(out, "{value}"),
        OcUsageValue::Real(value) => put!(out, "{value}"),
        OcUsageValue::Name(name) => write_oc_usage_name(out, name),
        OcUsageValue::String(bytes) => string(out, bytes),
        OcUsageValue::Array(values) => {
            out.push(b'[');
            for value in values {
                out.push(b' ');
                write_oc_usage_value(out, value);
            }
            out.extend_from_slice(b" ]");
        }
        OcUsageValue::Dict(entries) => {
            out.extend_from_slice(b"<<");
            for (key, value) in entries {
                out.push(b' ');
                write_oc_usage_name(out, key);
                out.push(b' ');
                write_oc_usage_value(out, value);
            }
            out.extend_from_slice(b" >>");
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OcConfiguration {
    pub(crate) name: Option<Vec<u8>>,
    pub(crate) intent: Option<OcIntent>,
    pub(crate) base_state: Option<OcBaseState>,
    pub(crate) on: Option<OcReferenceList>,
    pub(crate) off: Option<OcReferenceList>,
    pub(crate) order: Option<OcOrderList>,
    pub(crate) rb_groups: Option<OcRadioGroups>,
    pub(crate) locked: Option<OcReferenceList>,
    pub(crate) list_mode: Option<OcListMode>,
    pub(crate) usage: Option<Vec<OcUsageApplication>>,
}

#[derive(Clone, Debug)]
pub(crate) enum OcConfigurationSource {
    Direct(Box<OcConfiguration>),
    Named(ObjectName),
}

#[derive(Clone, Debug)]
pub(crate) struct OcProperties {
    pub(crate) groups: OcReferenceList,
    pub(crate) default_config: OcConfigurationSource,
    pub(crate) configs: Option<Vec<OcConfigurationSource>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OcPolicy {
    AllOn,
    AnyOn,
    AnyOff,
    AllOff,
}

impl OcPolicy {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AllOn => "AllOn",
            Self::AnyOn => "AnyOn",
            Self::AnyOff => "AnyOff",
            Self::AllOff => "AllOff",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OcgDictionary {
    pub(crate) name: Vec<u8>,
    pub(crate) usage: Option<OcUsage>,
}

impl OcgDictionary {
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"<< /Type /OCG /Name ");
        string(out, &self.name);
        if let Some(usage) = &self.usage {
            out.extend_from_slice(b" /Usage ");
            usage.write(out);
        }
        out.extend_from_slice(b" >>");
    }
}

#[derive(Clone, Debug)]
pub(crate) enum OcmGroup {
    Reference(ObjectName),
    Dictionary(Box<OcgDictionary>),
}

#[derive(Clone, Debug)]
pub(crate) enum OcmGroups {
    Named(ObjectName),
    Dictionary(Box<OcgDictionary>),
    Direct(Vec<OcmGroup>),
}

#[derive(Clone, Debug)]
pub(crate) enum OcmVisibility {
    Group(ObjectName),
    Dictionary(Box<OcgDictionary>),
    Not(Box<OcmVisibility>),
    And(Vec<OcmVisibility>),
    Or(Vec<OcmVisibility>),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OcmDictionary {
    pub(crate) groups: Option<OcmGroups>,
    pub(crate) policy: Option<OcPolicy>,
    pub(crate) visibility: Option<OcmVisibility>,
}

impl OcmDictionary {
    pub(crate) fn write(
        &self,
        out: &mut Vec<u8>,
        id: &dyn Fn(&ObjectName) -> u32,
    ) -> Result<(), String> {
        out.extend_from_slice(b"<< /Type /OCMD");
        if let Some(groups) = &self.groups {
            out.extend_from_slice(b" /OCGs ");
            match groups {
                OcmGroups::Named(name) => put!(out, "{} 0 R", id(name)),
                OcmGroups::Dictionary(group) => group.write(out),
                OcmGroups::Direct(values) => {
                    out.push(b'[');
                    for value in values {
                        out.push(b' ');
                        match value {
                            OcmGroup::Reference(name) => put!(out, "{} 0 R", id(name)),
                            OcmGroup::Dictionary(group) => group.write(out),
                        }
                    }
                    out.extend_from_slice(b" ]");
                }
            }
        }
        if let Some(policy) = self.policy {
            out.extend_from_slice(b" /P /");
            out.extend_from_slice(policy.name().as_bytes());
        }
        if let Some(visibility) = &self.visibility {
            out.extend_from_slice(b" /VE ");
            write_ocm_visibility(out, visibility, id)?;
        }
        out.extend_from_slice(b" >>");
        Ok(())
    }
}

fn write_ocm_visibility(
    out: &mut Vec<u8>,
    expression: &OcmVisibility,
    id: &dyn Fn(&ObjectName) -> u32,
) -> Result<(), String> {
    match expression {
        OcmVisibility::Group(name) => put!(out, "{} 0 R", id(name)),
        OcmVisibility::Dictionary(group) => group.write(out),
        OcmVisibility::Not(inner) => {
            out.extend_from_slice(b"[/Not ");
            write_ocm_visibility(out, inner, id)?;
            out.push(b']');
        }
        OcmVisibility::And(entries) => {
            out.extend_from_slice(b"[/And");
            for entry in entries {
                out.push(b' ');
                write_ocm_visibility(out, entry, id)?;
            }
            out.push(b']');
        }
        OcmVisibility::Or(entries) => {
            out.extend_from_slice(b"[/Or");
            for entry in entries {
                out.push(b' ');
                write_ocm_visibility(out, entry, id)?;
            }
            out.push(b']');
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(crate) enum InlineOcProperty {
    Group(OcgDictionary),
    Membership(OcmDictionary),
}

impl InlineOcProperty {
    pub(crate) fn write(
        &self,
        out: &mut Vec<u8>,
        id: &dyn Fn(&ObjectName) -> u32,
    ) -> Result<(), String> {
        match self {
            Self::Group(group) => {
                group.write(out);
                Ok(())
            }
            Self::Membership(membership) => membership.write(out, id),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum OcProperty {
    Named(ObjectName),
    Inline(Box<InlineOcProperty>),
}

impl OcProperty {
    pub(crate) fn allocated_bytes(&self) -> usize {
        match self {
            Self::Named(name) => name.len(),
            Self::Inline(property) => {
                std::mem::size_of::<InlineOcProperty>() + inline_property_bytes(property)
            }
        }
    }
}

fn inline_property_bytes(property: &InlineOcProperty) -> usize {
    match property {
        InlineOcProperty::Group(group) => group.name.len(),
        InlineOcProperty::Membership(membership) => {
            let groups = match &membership.groups {
                Some(OcmGroups::Named(name)) => name.len(),
                Some(OcmGroups::Dictionary(group)) => group.name.len() + 64,
                Some(OcmGroups::Direct(values)) => values
                    .iter()
                    .map(|value| match value {
                        OcmGroup::Reference(name) => name.len() + 16,
                        OcmGroup::Dictionary(group) => group.name.len() + 64,
                    })
                    .sum(),
                None => 0,
            };
            groups + std::mem::size_of::<OcmVisibility>() * 4
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum OcPropertiesSource {
    Direct(Box<OcProperties>),
    Named(ObjectName),
}

impl OcConfigurationSource {
    pub(crate) fn write(
        &self,
        out: &mut Vec<u8>,
        id: &dyn Fn(&ObjectName) -> u32,
    ) -> Result<(), String> {
        match self {
            Self::Direct(configuration) => configuration.write(out, id),
            Self::Named(name) => {
                put!(out, "{} 0 R", id(name));
                Ok(())
            }
        }
    }
}

impl OcProperties {
    pub(crate) fn write(
        &self,
        out: &mut Vec<u8>,
        id: &dyn Fn(&ObjectName) -> u32,
    ) -> Result<(), String> {
        out.extend_from_slice(b"<< /OCGs ");
        write_reference_list(out, &self.groups, id)?;
        out.extend_from_slice(b" /D ");
        self.default_config.write(out, id)?;
        if let Some(configs) = &self.configs {
            out.extend_from_slice(b" /Configs [");
            for configuration in configs {
                out.push(b' ');
                configuration.write(out, id)?;
            }
            out.extend_from_slice(b" ]");
        }
        out.extend_from_slice(b" >>");
        Ok(())
    }
}

impl OcConfiguration {
    pub(crate) fn write(
        &self,
        out: &mut Vec<u8>,
        id: &dyn Fn(&ObjectName) -> u32,
    ) -> Result<(), String> {
        out.extend_from_slice(b"<<");
        if let Some(name) = &self.name {
            out.extend_from_slice(b" /Name ");
            string(out, name);
        }
        if let Some(intent) = &self.intent {
            match intent {
                OcIntent::Name(name) => {
                    out.extend_from_slice(b" /Intent /");
                    out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
                }
                OcIntent::Array(names) => {
                    out.extend_from_slice(b" /Intent [");
                    for name in names {
                        out.extend_from_slice(b" /");
                        out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
                    }
                    out.extend_from_slice(b" ]");
                }
            }
        }
        if let Some(base_state) = self.base_state {
            out.extend_from_slice(b" /BaseState /");
            out.extend_from_slice(base_state.name().as_bytes());
        }
        if let Some(values) = &self.on {
            out.extend_from_slice(b" /ON ");
            write_reference_list(out, values, id)?;
        }
        if let Some(values) = &self.off {
            out.extend_from_slice(b" /OFF ");
            write_reference_list(out, values, id)?;
        }
        if let Some(order) = &self.order {
            out.extend_from_slice(b" /Order ");
            write_order_list(out, order, id)?;
        }
        if let Some(groups) = &self.rb_groups {
            out.extend_from_slice(b" /RBGroups ");
            write_radio_groups(out, groups, id)?;
        }
        if let Some(values) = &self.locked {
            out.extend_from_slice(b" /Locked ");
            write_reference_list(out, values, id)?;
        }
        if let Some(list_mode) = self.list_mode {
            out.extend_from_slice(b" /ListMode /");
            out.extend_from_slice(list_mode.name().as_bytes());
        }
        if let Some(usage) = &self.usage {
            out.extend_from_slice(b" /AS [");
            for application in usage {
                out.extend_from_slice(b" << /Event /");
                out.extend_from_slice(application.event.name().as_bytes());
                out.extend_from_slice(b" /OCGs ");
                write_reference_list(out, &application.groups, id)?;
                if let Some(categories) = &application.categories {
                    out.extend_from_slice(b" /Category [");
                    for category in categories {
                        out.extend_from_slice(b" /");
                        out.extend_from_slice(
                            crate::pdf_name_bytes(category.as_bytes()).as_bytes(),
                        );
                    }
                    out.extend_from_slice(b" ]");
                }
                out.extend_from_slice(b" >>");
            }
            out.extend_from_slice(b" ]");
        }
        out.extend_from_slice(b" >>");
        Ok(())
    }
}

fn write_reference_list(
    out: &mut Vec<u8>,
    list: &OcReferenceList,
    id: &dyn Fn(&ObjectName) -> u32,
) -> Result<(), String> {
    match list {
        OcReferenceList::Direct(values) => {
            out.extend_from_slice(b"[");
            for value in values {
                put!(out, " {} 0 R", id(value));
            }
            out.extend_from_slice(b" ]");
        }
        OcReferenceList::Named(name) => {
            put!(out, "{} 0 R", id(name));
        }
    }
    Ok(())
}

fn write_order_list(
    out: &mut Vec<u8>,
    list: &OcOrderList,
    id: &dyn Fn(&ObjectName) -> u32,
) -> Result<(), String> {
    match list {
        OcOrderList::Direct(entries) => {
            out.extend_from_slice(b"[");
            write_order(out, entries, id)?;
            out.extend_from_slice(b" ]");
        }
        OcOrderList::Named(name) => {
            put!(out, "{} 0 R", id(name));
        }
    }
    Ok(())
}

fn write_order(
    out: &mut Vec<u8>,
    entries: &[OcOrderEntry],
    id: &dyn Fn(&ObjectName) -> u32,
) -> Result<(), String> {
    for entry in entries {
        match entry {
            OcOrderEntry::Group(name) => put!(out, " {} 0 R", id(name)),
            OcOrderEntry::Array(nested) => {
                out.extend_from_slice(b" [");
                write_order(out, nested, id)?;
                out.extend_from_slice(b" ]");
            }
        }
    }
    Ok(())
}

fn write_radio_groups(
    out: &mut Vec<u8>,
    groups: &OcRadioGroups,
    id: &dyn Fn(&ObjectName) -> u32,
) -> Result<(), String> {
    let OcRadioGroups::Direct(groups) = groups;
    out.extend_from_slice(b"[");
    for group in groups {
        out.extend_from_slice(b" ");
        match group {
            OcRadioGroup::Direct(values) => {
                out.extend_from_slice(b"[");
                for value in values {
                    put!(out, " {} 0 R", id(value));
                }
                out.extend_from_slice(b" ]");
            }
            OcRadioGroup::Named(name) => {
                put!(out, "{} 0 R", id(name));
            }
        }
    }
    out.extend_from_slice(b" ]");
    Ok(())
}
