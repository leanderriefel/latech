use super::{ObjectName, StructureKid, StructureObject, StructureTree, string};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
};

pub(crate) type StructureId = Box<[u8]>;

pub(crate) struct IdTreeNode {
    pub limits: Option<[StructureId; 2]>,
    pub contents: IdTreeContents,
}

pub(crate) enum IdTreeContents {
    Names(Vec<(StructureId, ObjectName)>),
    Kids(Vec<ObjectName>),
}

impl IdTreeNode {
    pub(super) fn write(self, body: &mut Vec<u8>, id: impl Fn(&ObjectName) -> u32) {
        body.extend_from_slice(b"<<");
        if let Some([first, last]) = self.limits {
            body.extend_from_slice(b" /Limits [");
            string(body, &first);
            body.push(b' ');
            string(body, &last);
            body.push(b']');
        }
        match self.contents {
            IdTreeContents::Names(entries) => {
                body.extend_from_slice(b" /Names [");
                for (key, owner) in entries {
                    body.push(b' ');
                    string(body, &key);
                    put!(body, " {} 0 R", id(&owner));
                }
            }
            IdTreeContents::Kids(children) => {
                body.extend_from_slice(b" /Kids [");
                for child in children {
                    put!(body, " {} 0 R", id(&child));
                }
            }
        }
        body.extend_from_slice(b" ]");
    }
}

impl StructureTree {
    pub(super) fn validate_id_tree<'a>(
        &'a self,
        root: &'a ObjectName,
        seen: &mut HashSet<&'a ObjectName>,
        mut identifiers: HashMap<&'a [u8], &'a ObjectName>,
    ) -> Result<(), String> {
        let root_node = self.id_tree_node(root)?;
        if root_node.limits.is_some() {
            return Err("pdfmark /IDTree root cannot have /Limits".into());
        }
        seen.insert(root);
        let mut pending = vec![(root, root_node)];
        while let Some((name, node)) = pending.pop() {
            match &node.contents {
                IdTreeContents::Names(entries) => {
                    if let Some([first, last]) = &node.limits
                        && (entries.first().map(|(key, _)| key) != Some(first)
                            || entries.last().map(|(key, _)| key) != Some(last))
                    {
                        return Err(format!(
                            "pdfmark /IDTree /Limits for {name} disagree with /Names"
                        ));
                    }
                    for (key, owner) in entries {
                        let linked = identifiers.remove(key.as_ref());
                        if linked != Some(owner) {
                            if linked.is_none()
                                && let Ok(StructureObject::Element {
                                    identifier: Some(identifier),
                                    parent,
                                    ..
                                }) = self.object(owner)
                                && identifier == key
                            {
                                let in_parent = match self.object(parent) {
                                    Ok(StructureObject::Root { kids, .. }) => kids.contains(owner),
                                    Ok(StructureObject::Element { kids, .. }) => kids.iter().any(|kid| {
                                        matches!(kid, StructureKid::Reference(name) if name == owner)
                                    }),
                                    _ => false,
                                };
                                let reason = if in_parent {
                                    "is outside the structure tree's /K hierarchy"
                                } else {
                                    "has no matching /K entry in its declared parent"
                                };
                                return Err(format!(
                                    "pdfmark /IDTree /ID \"{}\" references detached /StructElem {owner} with /P {parent} which {reason}",
                                    key.escape_ascii()
                                ));
                            }
                            return Err(format!(
                                "pdfmark /IDTree /Names entry for {owner} must match its /ID on a linked /StructElem"
                            ));
                        }
                    }
                }
                IdTreeContents::Kids(children) => {
                    let mut first = None;
                    let mut last = None;
                    for child in children {
                        if !seen.insert(child) {
                            return Err(format!(
                                "cycle or repeated /IDTree /Kids reference to {child}"
                            ));
                        }
                        let child_node = self.id_tree_node(child)?;
                        let [lower, upper] = child_node.limits.as_ref().ok_or_else(|| {
                            format!("pdfmark /IDTree child {child} requires /Limits")
                        })?;
                        if last.is_some_and(|previous| previous >= lower) {
                            return Err(format!(
                                "pdfmark /IDTree /Kids ranges for {name} must be ascending and disjoint"
                            ));
                        }
                        first.get_or_insert(lower);
                        last = Some(upper);
                        pending.push((child, child_node));
                    }
                    if let Some([lower, upper]) = &node.limits
                        && (first != Some(lower) || last != Some(upper))
                    {
                        return Err(format!(
                            "pdfmark /IDTree /Limits for {name} disagree with /Kids"
                        ));
                    }
                }
            }
        }
        if let Some(name) = identifiers.values().min() {
            return Err(format!("structure element {name} has no /IDTree entry"));
        }
        Ok(())
    }

    fn id_tree_node(&self, name: &ObjectName) -> Result<&IdTreeNode, String> {
        match self.object(name)? {
            StructureObject::IdTree(node) => Ok(node),
            _ => Err(format!(
                "pdfmark /IDTree reference {name} must be a name tree node"
            )),
        }
    }
}
