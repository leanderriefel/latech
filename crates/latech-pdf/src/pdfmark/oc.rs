use super::{string, structure::ObjectName};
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
pub(crate) struct OcProperties {
    pub(crate) groups: OcReferenceList,
    pub(crate) default_config: OcConfiguration,
    pub(crate) configs: Option<Vec<OcConfiguration>>,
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
pub(crate) enum OcmGroups {
    Named(ObjectName),
    Direct(Vec<ObjectName>),
}

#[derive(Clone, Debug)]
pub(crate) enum OcmVisibility {
    Group(ObjectName),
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
                OcmGroups::Direct(values) => {
                    out.push(b'[');
                    for value in values {
                        put!(out, " {} 0 R", id(value));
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
pub(crate) enum OcPropertiesSource {
    Direct(Box<OcProperties>),
    Named(ObjectName),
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
