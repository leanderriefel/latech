use super::{Fields, PdfMark, Value, Vm, name, page_mode, page_number};
use crate::pdfmark::structure::{
    CatalogLinks, DirectOrNamed, ElementRole, IdTreeContents, IdTreeNode, MAX_NAMESPACE_ENTRIES,
    NamedObjectKind, NamespaceDictionary, ObjectName, ParentTreeEntry, RoleMap, RoleTarget,
    StructureId, StructureKid, StructureMark, StructureObject, StructureRole,
};
use crate::pdfmark::text::PdfTextString;
use crate::pdfmark::{CatalogMark, DocumentLanguage, DocumentView};
use std::{cmp::Ordering, collections::BTreeMap, rc::Rc};

mod associated_files;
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
            "array" => NamedObjectKind::Array,
            _ => {
                return Err(
                    "unsupported /OBJ pdfmark type: expected /dict, /array, or /stream".into(),
                );
            }
        };
        fields.finish()?;
        Ok((PdfMark::Structure(StructureMark::Define(object, kind)), 0))
    }

    pub(super) fn structure_put_interval(
        &self,
        args: &[Value],
    ) -> Result<(PdfMark, usize), String> {
        let [target, offset, values] = args else {
            return Err(
                "/PUTINTERVAL pdfmark requires a named reference, an index, and an array".into(),
            );
        };
        let name = self.structure_object_name(target)?;
        let index = nonnegative(offset, "PUTINTERVAL index")? as usize;
        let values = self.pdfmark_array(values)?;
        let end = index
            .checked_add(values.len())
            .filter(|&end| end <= MAX_NAMESPACE_ENTRIES)
            .ok_or("pdfmark /PUTINTERVAL exceeds 65536 named array entries")?;
        // Reserve budget for the snapshot and any gaps the interval can allocate.
        let bytes = end * size_of::<Option<ObjectName>>() + values.len() * size_of::<ObjectName>();
        self.check_allocation(bytes)?;
        let references = self.structure_references(values)?;
        Ok((
            PdfMark::Structure(StructureMark::PutInterval {
                name,
                index,
                references,
            }),
            bytes,
        ))
    }

    pub(super) fn structure_put(
        &self,
        args: &[Value],
        current_page: Option<usize>,
    ) -> Result<Option<(PdfMark, usize)>, String> {
        let [target, value] = args else {
            return Err(
                "/PUT pdfmark requires a named reference and a dictionary, byte string or checked file".into(),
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
            Value::PdfmarkFile(filename) => {
                let target = user_object_name(target)?;
                let input = self
                    .pdf_marks
                    .as_ref()
                    .expect("native document transport")
                    .attachment_inputs
                    .get(filename)?;
                return Ok(Some((
                    PdfMark::Structure(StructureMark::EmbeddedFileData(target, input.clone())),
                    input.bytes.len(),
                )));
            }
            _ => {
                return Err(
                    "/PUT pdfmark requires a dictionary, byte string or checked file".into(),
                );
            }
        };
        let (mark, bytes) = match target.as_ref() {
            "Catalog" if fields.is_empty() => return Ok(None),
            "Catalog" => return self.catalog_put(fields).map(Some),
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

    fn catalog_put(&self, fields: &Dictionary) -> Result<(PdfMark, usize), String> {
        check_keys(
            fields,
            &[
                "StructTreeRoot",
                "MarkInfo",
                "Metadata",
                "AF",
                "Lang",
                "PageMode",
            ],
        )?;
        let reference = |key: &str| {
            fields
                .get(key)
                .map(|value| self.structure_object_name(value))
                .transpose()
        };
        let links = CatalogLinks {
            root: reference("StructTreeRoot")?,
            mark_info: reference("MarkInfo")?,
            metadata: reference("Metadata")?,
            associated_files: reference("AF")?,
        };
        let mode = fields.get("PageMode").map(page_mode).transpose()?;
        let mut bytes = 0;
        let language = if let Some(value) = fields.get("Lang") {
            let raw = self
                .pdfmark_string(value)
                .map_err(|_| "pdfmark catalog /Lang requires a PDF text string")?;
            bytes = raw.len() * 4;
            self.check_allocation(bytes)?;
            Some(DocumentLanguage::from_pdf_text(raw)?)
        } else {
            None
        };
        let view = DocumentView {
            mode,
            destination: None,
        };
        Ok((
            PdfMark::Catalog(CatalogMark {
                links,
                language,
                view,
            }),
            bytes,
        ))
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
        // A map key can have the same spelling as a dictionary field.
        if fields.values().all(|value| match value {
            Value::Name(_, false) => true,
            Value::Array(id, false) => {
                matches!(self.arrays[*id].value.first(), Some(Value::Name(_, false)))
            }
            _ => false,
        }) {
            let (map, bytes) = self.structure_role_map(fields)?;
            return Ok((
                StructureMark::Put(target, StructureObject::RoleMap(map)),
                bytes,
            ));
        }
        let kind = fields.get("Type").map(name).transpose()?;
        let (object, bytes) = match kind {
            Some("EmbeddedFile") => return self.embedded_file_attributes(target, fields),
            Some("Filespec") => self.file_spec(fields)?,
            Some("Namespace") => self.namespace_dictionary(fields)?,
            None if matches!(fields.get("NS"), Some(Value::String(..))) => {
                self.namespace_dictionary(fields)?
            }
            Some("StructTreeRoot") => {
                check_keys(
                    fields,
                    &[
                        "Type",
                        "K",
                        "ParentTree",
                        "IDTree",
                        "RoleMap",
                        "ClassMap",
                        "Namespaces",
                    ],
                )?;
                let parent_tree = self.structure_object_name(required(fields, "ParentTree")?)?;
                let id_tree = fields
                    .get("IDTree")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let (role_map, role_bytes) = self.role_map_source(fields.get("RoleMap"))?;
                let class_map = fields
                    .get("ClassMap")
                    .map(|value| self.structure_object_name(value))
                    .transpose()?;
                let (namespaces, namespace_bytes) = fields
                    .get("Namespaces")
                    .map(|value| self.namespace_array(value))
                    .transpose()?
                    .map_or((None, 0), |(array, bytes)| (Some(array), bytes));
                let kids =
                    self.structure_references(self.structure_children(required(fields, "K")?))?;
                let bytes =
                    kids.capacity() * size_of::<ObjectName>() + role_bytes + namespace_bytes;
                (
                    StructureObject::Root {
                        kids,
                        parent_tree,
                        id_tree,
                        role_map,
                        class_map,
                        namespaces,
                    },
                    bytes,
                )
            }
            Some("StructElem") => {
                check_keys(fields, &["Type", "S", "P", "K", "ID", "C", "NS"])?;
                let Value::Name(role, false) = required(fields, "S")? else {
                    return Err("pdfmark /StructElem /S requires a literal name".into());
                };
                let role = ElementRole {
                    name: StructureRole::new(role)?,
                    namespace: fields
                        .get("NS")
                        .map(|value| self.structure_object_name(value))
                        .transpose()?,
                };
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

    fn namespace_dictionary(
        &self,
        fields: &Dictionary,
    ) -> Result<(StructureObject, usize), String> {
        if fields.contains_key("Schema") {
            return Err("unsupported pdfmark /Namespace /Schema file specification".into());
        }
        check_keys(fields, &["Type", "NS", "RoleMapNS"])?;
        let raw_identifier = self
            .pdfmark_string(required(fields, "NS")?)
            .map_err(|_| "pdfmark namespace /NS requires a text string")?;
        let (role_map, map_bytes) = self.role_map_source(fields.get("RoleMapNS"))?;
        let bytes = raw_identifier.len() * 4 + map_bytes;
        self.check_allocation(bytes)?;
        let namespace = NamespaceDictionary {
            has_type: fields.contains_key("Type"),
            identifier: PdfTextString::new(raw_identifier, "pdfmark namespace /NS")?,
            role_map,
        };
        Ok((StructureObject::Namespace(namespace), bytes))
    }

    fn namespace_array(
        &self,
        value: &Value,
    ) -> Result<(DirectOrNamed<Vec<ObjectName>>, usize), String> {
        if let Value::Array(id, false) = value {
            let values = &self.arrays[*id].value;
            if values.len() > MAX_NAMESPACE_ENTRIES {
                return Err("pdfmark /Namespaces exceeds 65536 array entries".into());
            }
            let bytes = values.len() * size_of::<ObjectName>();
            self.check_allocation(bytes)?;
            Ok((
                DirectOrNamed::Direct(self.structure_references(values)?),
                bytes,
            ))
        } else {
            Ok((DirectOrNamed::Named(self.structure_object_name(value)?), 0))
        }
    }

    fn structure_references(&self, values: &[Value]) -> Result<Vec<ObjectName>, String> {
        values
            .iter()
            .map(|value| self.structure_object_name(value))
            .collect()
    }

    fn role_map_source(
        &self,
        value: Option<&Value>,
    ) -> Result<(Option<DirectOrNamed<RoleMap>>, usize), String> {
        match value {
            None => Ok((None, 0)),
            Some(Value::Dict(id)) => {
                let (map, bytes) = self.structure_role_map(&self.dictionaries[*id].value)?;
                Ok((Some(DirectOrNamed::Direct(map)), bytes))
            }
            Some(value) => Ok((
                Some(DirectOrNamed::Named(self.structure_object_name(value)?)),
                0,
            )),
        }
    }

    fn structure_role_map(&self, fields: &Dictionary) -> Result<(RoleMap, usize), String> {
        let bytes = fields.len() * 2 * size_of::<(StructureRole, RoleTarget)>();
        self.check_allocation(bytes)?;
        let mappings = fields
            .iter()
            .map(|(role, target)| {
                let target = match target {
                    Value::Name(target, false) => RoleTarget::Name(StructureRole::new(target)?),
                    Value::Array(id, false) => {
                        let [Value::Name(target, false), namespace] = self.arrays[*id].value.as_slice() else {
                            return Err("pdfmark /RoleMapNS tuple requires a literal name and a namespace reference".into());
                        };
                        RoleTarget::Qualified(StructureRole::new(target)?, self.structure_object_name(namespace)?)
                    }
                    _ => return Err("pdfmark role map values must be literal names or namespace tuples".into()),
                };
                Ok((StructureRole::new(role)?, target))
            })
            .collect::<Result<_, String>>()?;
        Ok((RoleMap::new(mappings), bytes))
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
