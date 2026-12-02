use super::{Fields, PdfMark, Value, Vm, name, page_number};
use crate::pdfmark::structure::{
    IdTreeContents, IdTreeNode, NamedObjectKind, ObjectName, ParentTreeEntry, RoleMap, StructureId,
    StructureKid, StructureMark, StructureObject, StructureRole,
};
use std::{cmp::Ordering, collections::BTreeMap, rc::Rc};

mod class_map;

type Dictionary = BTreeMap<Rc<str>, Value>;

// Reusing a PostScript array for several /Nums values must not expand it without bound.
const MAX_PARENT_TREE_SLOTS: usize = 65_536;

impl Vm {
    pub(super) fn structure_define(&self, args: &[Value]) -> Result<(PdfMark, usize), String> {
        let mut fields = Fields::new(args)?;
        let object = self.structure_object_name(fields.require("_objdef")?)?;
        let kind = match name(fields.require("type")?)? {
            "dict" => NamedObjectKind::Dictionary,
            "stream" => NamedObjectKind::Stream,
            _ => return Err("unsupported /OBJ pdfmark type: expected /dict or /stream".into()),
        };
        fields.finish()?;
        Ok((PdfMark::Structure(StructureMark::Define(object, kind)), 0))
    }

    pub(super) fn structure_put(
        &self,
        args: &[Value],
        current_page: Option<usize>,
    ) -> Result<Option<(PdfMark, usize)>, String> {
        let [target, value] = args else {
            return Err(
                "/PUT pdfmark requires a named reference and a dictionary or byte string".into(),
            );
        };
        let target = self.structure_reference(target)?;
        let fields = match value {
            Value::Dict(id) => &self.dictionaries[*id].value,
            Value::String(..) => {
                let target = user_object_name(target)?;
                let data = self.pdfmark_string(value)?;
                return Ok(Some((
                    PdfMark::Structure(StructureMark::StreamData(target, data.to_vec())),
                    data.len(),
                )));
            }
            _ => return Err("/PUT pdfmark requires a dictionary or byte string".into()),
        };
        let (mark, bytes) = match target.as_ref() {
            "Catalog" if fields.is_empty() => return Ok(None),
            "Catalog" => {
                check_keys(fields, &["StructTreeRoot", "MarkInfo", "Metadata"])?;
                let root = fields
                    .get("StructTreeRoot")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let mark_info = fields
                    .get("MarkInfo")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let metadata = fields
                    .get("Metadata")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                (
                    StructureMark::Catalog {
                        root,
                        mark_info,
                        metadata,
                    },
                    0,
                )
            }
            "ThisPage" => {
                let index = current_page.ok_or("{ThisPage} /PUT must run on an active page")?;
                check_keys(fields, &["StructParents", "Tabs"])?;
                let parents = nonnegative(required(fields, "StructParents")?, "StructParents")?;
                let tabs = match fields.get("Tabs") {
                    Some(value) if name(value)? == "S" => true,
                    Some(_) => return Err("unsupported /PUT pdfmark /Tabs: expected /S".into()),
                    None => false,
                };
                (
                    StructureMark::Page {
                        index,
                        parents,
                        tabs,
                    },
                    0,
                )
            }
            _ => self.named_dictionary_put(user_object_name(target)?, fields)?,
        };
        Ok(Some((PdfMark::Structure(mark), bytes)))
    }

    fn named_dictionary_put(
        &self,
        target: ObjectName,
        fields: &Dictionary,
    ) -> Result<(StructureMark, usize), String> {
        if let Some((classes, bytes)) = self.structure_class_map(fields)? {
            return Ok((
                StructureMark::Put(target, StructureObject::ClassMap(classes)),
                bytes,
            ));
        }
        let kind = fields.get("Type").map(name).transpose()?;
        let name_values = fields
            .values()
            .all(|value| matches!(value, Value::Name(_, false)));
        let (object, bytes) = match kind {
            Some("Metadata")
                if !name_values
                    || fields
                        .keys()
                        .all(|key| matches!(key.as_ref(), "Type" | "Subtype")) =>
            {
                check_keys(fields, &["Type", "Subtype"])?;
                if name(required(fields, "Subtype")?)? != "XML" {
                    return Err("unsupported /PUT pdfmark metadata /Subtype: expected /XML".into());
                }
                return Ok((StructureMark::MetadataAttributes(target), 0));
            }
            _ if name_values => self.structure_role_map(fields)?,
            Some("StructTreeRoot") => {
                check_keys(
                    fields,
                    &["Type", "K", "ParentTree", "IDTree", "RoleMap", "ClassMap"],
                )?;
                let parent_tree = self.structure_object_name(required(fields, "ParentTree")?)?;
                let id_tree = fields
                    .get("IDTree")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let role_map = fields
                    .get("RoleMap")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let class_map = fields
                    .get("ClassMap")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let kids = self
                    .structure_children(required(fields, "K")?)
                    .iter()
                    .map(|value| self.structure_object_name(value))
                    .collect::<Result<Vec<_>, _>>()?;
                let bytes = kids.capacity() * size_of::<ObjectName>();
                (
                    StructureObject::Root {
                        kids,
                        parent_tree,
                        id_tree,
                        role_map,
                        class_map,
                    },
                    bytes,
                )
            }
            Some("StructElem") => {
                check_keys(fields, &["Type", "S", "P", "K", "ID", "C"])?;
                let Value::Name(role, false) = required(fields, "S")? else {
                    return Err("pdfmark /StructElem /S requires a literal name".into());
                };
                let role = StructureRole::new(role)?;
                let parent = self.structure_object_name(required(fields, "P")?)?;
                let identifier = fields
                    .get("ID")
                    .map(|value| self.pdfmark_string(value).map(StructureId::from))
                    .transpose()?;
                let mut kids = Vec::new();
                if let Some(value) = fields.get("K") {
                    kids = self
                        .structure_children(value)
                        .iter()
                        .map(|value| self.structure_kid(value))
                        .collect::<Result<_, _>>()?;
                }
                let classes = fields
                    .get("C")
                    .map(|value| self.structure_classes(value))
                    .transpose()?;
                let bytes = kids.capacity() * size_of::<StructureKid>()
                    + identifier.as_ref().map_or(0, |id| id.len())
                    + classes
                        .as_ref()
                        .map_or(0, |classes| classes.allocated_bytes());
                (
                    StructureObject::Element {
                        role,
                        parent,
                        kids,
                        identifier,
                        classes,
                    },
                    bytes,
                )
            }
            Some("OBJR") => {
                check_keys(fields, &["Type", "Obj", "Pg"])?;
                let annotation = self.structure_object_name(required(fields, "Obj")?)?;
                let page = self.structure_page_reference(required(fields, "Pg")?, "OBJR")?;
                (StructureObject::ObjectReference { annotation, page }, 0)
            }
            Some(kind) => return Err(format!("unsupported /PUT pdfmark dictionary /Type /{kind}")),
            None if fields.contains_key("Nums") => {
                check_keys(fields, &["Nums"])?;
                self.structure_parent_tree(required(fields, "Nums")?)?
            }
            None if fields.contains_key("Names") || fields.contains_key("Kids") => {
                self.structure_id_tree(fields)?
            }
            None if fields.contains_key("Marked") => {
                check_keys(fields, &["Marked"])?;
                let Value::Bool(marked) = required(fields, "Marked")? else {
                    return Err("/PUT pdfmark /MarkInfo /Marked requires a boolean".into());
                };
                (StructureObject::MarkInfo { marked: *marked }, 0)
            }
            None => return Err("unsupported /PUT pdfmark named dictionary".into()),
        };
        Ok((StructureMark::Put(target, object), bytes))
    }

    fn structure_role_map(&self, fields: &Dictionary) -> Result<(StructureObject, usize), String> {
        let bytes = fields.len() * 96;
        self.check_allocation(bytes)?;
        let mappings = fields
            .iter()
            .map(|(role, target)| {
                let Value::Name(target, false) = target else {
                    return Err("pdfmark /RoleMap values must be literal names".into());
                };
                Ok((StructureRole::new(role)?, StructureRole::new(target)?))
            })
            .collect::<Result<_, String>>()?;
        Ok((StructureObject::RoleMap(RoleMap::new(mappings)?), bytes))
    }

    fn structure_id_tree(&self, fields: &Dictionary) -> Result<(StructureObject, usize), String> {
        check_keys(fields, &["Names", "Kids", "Limits"])?;
        let limits = fields
            .get("Limits")
            .map(|value| {
                let [first, last] = self.pdfmark_array(value)? else {
                    return Err("pdfmark /IDTree /Limits requires two byte strings".to_owned());
                };
                let first = self.pdfmark_string(first)?;
                let last = self.pdfmark_string(last)?;
                if first > last {
                    return Err("pdfmark /IDTree /Limits is in descending order".into());
                }
                Ok([first, last])
            })
            .transpose()?;
        let limit_bytes = limits.map_or(0, |[first, last]| first.len() + last.len());

        let (contents, bytes) = match (fields.get("Names"), fields.get("Kids")) {
            (Some(value), None) => self.structure_id_tree_names(value, limit_bytes)?,
            (None, Some(value)) => {
                let children = self.pdfmark_array(value)?;
                if children.is_empty() {
                    return Err("pdfmark /IDTree /Kids requires at least one child".into());
                }
                let bytes = limit_bytes + children.len() * size_of::<ObjectName>();
                self.check_allocation(bytes)?;
                let children = children
                    .iter()
                    .map(|child| self.structure_object_name(child))
                    .collect::<Result<Vec<_>, _>>()?;
                (IdTreeContents::Kids(children), bytes)
            }
            _ => return Err("pdfmark /IDTree node requires exactly one of /Names or /Kids".into()),
        };
        let node = IdTreeNode {
            limits: limits.map(|limits| limits.map(StructureId::from)),
            contents,
        };
        Ok((StructureObject::IdTree(node), bytes))
    }

    fn structure_id_tree_names(
        &self,
        value: &Value,
        limit_bytes: usize,
    ) -> Result<(IdTreeContents, usize), String> {
        let (pairs, remainder) = self.pdfmark_array(value)?.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err(
                "pdfmark /IDTree /Names requires byte string and element reference pairs".into(),
            );
        }
        let mut bytes = limit_bytes + pairs.len() * size_of::<(StructureId, ObjectName)>();
        self.check_allocation(bytes)?;
        let mut entries = Vec::with_capacity(pairs.len());
        let mut previous_key = None;
        for [key, owner] in pairs {
            let key = self.pdfmark_string(key)?;
            if previous_key.is_some_and(|previous| previous >= key) {
                return Err(
                    "pdfmark /IDTree /Names keys must be in strictly ascending byte order".into(),
                );
            }
            previous_key = Some(key);
            bytes += key.len();
            self.check_allocation(bytes)?;
            entries.push((key.into(), self.structure_object_name(owner)?));
        }
        Ok((IdTreeContents::Names(entries), bytes))
    }

    fn structure_children<'a>(&'a self, value: &'a Value) -> &'a [Value] {
        match value {
            Value::Array(id, false) => &self.arrays[*id].value,
            _ => std::slice::from_ref(value),
        }
    }

    fn structure_kid(&self, value: &Value) -> Result<StructureKid, String> {
        let Value::Dict(id) = value else {
            return Ok(StructureKid::Reference(self.structure_object_name(value)?));
        };
        let fields = &self.dictionaries[*id].value;
        check_keys(fields, &["Type", "Pg", "MCID"])?;
        if name(required(fields, "Type")?)? != "MCR" {
            return Err("unsupported /PUT pdfmark /K dictionary: expected /MCR".into());
        }
        let page = self.structure_page_reference(required(fields, "Pg")?, "MCR")?;
        let mcid = nonnegative(required(fields, "MCID")?, "MCID")?;
        Ok(StructureKid::Content { page, mcid })
    }

    fn structure_page_reference(&self, value: &Value, kind: &str) -> Result<usize, String> {
        let page = self.structure_reference(value)?;
        page_digits(page)
            .filter(|digits| !digits.starts_with('0'))
            .and_then(|digits| digits.parse::<i32>().ok())
            .and_then(|number| page_number(&Value::Int(number)).ok())
            .ok_or_else(|| format!("pdfmark /{kind} /Pg requires canonical {{PageN}} in 1..10000"))
    }

    fn structure_parent_tree(&self, value: &Value) -> Result<(StructureObject, usize), String> {
        let (pairs, remainder) = self.pdfmark_array(value)?.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err("pdfmark /Nums requires key and parent entry pairs".into());
        }
        let mut rows = BTreeMap::new();
        let mut previous_key = None;
        let mut slots = 0;
        let mut bytes = 0;
        for [key, value] in pairs {
            let key = nonnegative(key, "Nums key")?;
            match previous_key.map(|previous| key.cmp(&previous)) {
                Some(Ordering::Equal) => {
                    return Err(format!("duplicate pdfmark /Nums key {key}"));
                }
                Some(Ordering::Less) => {
                    return Err("pdfmark /Nums keys must be in ascending order".into());
                }
                _ => {}
            }
            previous_key = Some(key);
            let entry = if let Value::Array(id, false) = value {
                let values = &self.arrays[*id].value;
                slots += values.len();
                if slots > MAX_PARENT_TREE_SLOTS {
                    return Err("pdfmark /Nums exceeds 65536 parent array entries".into());
                }
                let parents = values
                    .iter()
                    .map(|value| match value {
                        Value::Null => Ok(None),
                        _ => self.structure_object_name(value).map(Some),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                bytes += parents.capacity() * size_of::<Option<ObjectName>>();
                ParentTreeEntry::Page(parents)
            } else {
                ParentTreeEntry::Annotation(self.structure_object_name(value)?)
            };
            bytes += 96;
            rows.insert(key, entry);
        }
        Ok((StructureObject::ParentTree(rows), bytes))
    }

    fn structure_reference(&self, value: &Value) -> Result<&ObjectName, String> {
        if let Value::Array(id, true) = value
            && let [Value::Name(name, true)] = self.arrays[*id].value.as_slice()
            && !name.is_empty()
            && !name.as_bytes().contains(&0)
        {
            return Ok(name);
        }
        Err("pdfmark requires a {name} object reference".into())
    }

    pub(super) fn structure_object_name(&self, value: &Value) -> Result<ObjectName, String> {
        user_object_name(self.structure_reference(value)?)
    }
}

fn user_object_name(name: &ObjectName) -> Result<ObjectName, String> {
    if matches!(
        name.as_ref(),
        "Catalog" | "DocInfo" | "ThisPage" | "PrevPage" | "NextPage"
    ) || page_digits(name).is_some()
    {
        return Err(format!("reserved pdfmark object name {{{name}}}"));
    }
    Ok(name.clone())
}

fn page_digits(name: &str) -> Option<&str> {
    name.strip_prefix("Page")
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(super) fn nonnegative(value: &Value, key: &str) -> Result<u32, String> {
    if let Value::Int(number) = value
        && let Ok(number) = u32::try_from(*number)
    {
        return Ok(number);
    }
    Err(format!("pdfmark /{key} requires a nonnegative integer"))
}

fn required<'a>(fields: &'a Dictionary, key: &str) -> Result<&'a Value, String> {
    fields
        .get(key)
        .ok_or_else(|| format!("/PUT pdfmark dictionary requires /{key}"))
}

fn check_keys(fields: &Dictionary, allowed: &[&str]) -> Result<(), String> {
    if let Some(key) = fields.keys().find(|key| !allowed.contains(&key.as_ref())) {
        return Err(format!("unsupported /PUT pdfmark dictionary key /{key}"));
    }
    Ok(())
}
