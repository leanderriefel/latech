use super::{McidKind, NamedAnnotation, PageContentCoverage, string};
use crate::{Pdf, pdf_name, source::allocate_id};
use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::Entry},
    io::Write,
    rc::Rc,
};

mod class_map;
mod id_tree;
mod roles;

pub(crate) use class_map::{ClassAttribute, ClassAttributes, ClassMap, ElementClasses};

pub(crate) use id_tree::{IdTreeContents, IdTreeNode, StructureId};
pub(crate) use roles::{RoleMap, StructureRole};

pub(crate) type ObjectName = Rc<str>;

pub(crate) enum NamedObjectKind {
    Dictionary,
    Stream,
}

pub(crate) enum StructureMark {
    Define(ObjectName, NamedObjectKind),
    Put(ObjectName, StructureObject),
    StreamData(ObjectName, Vec<u8>),
    MetadataAttributes(ObjectName),
    Catalog {
        root: Option<ObjectName>,
        mark_info: Option<ObjectName>,
        metadata: Option<ObjectName>,
    },
    Page {
        index: usize,
        parents: u32,
        tabs: bool,
    },
}

pub(crate) enum StructureObject {
    Root {
        kids: Vec<ObjectName>,
        parent_tree: ObjectName,
        id_tree: Option<ObjectName>,
        role_map: Option<ObjectName>,
        class_map: Option<ObjectName>,
    },
    Element {
        role: StructureRole,
        parent: ObjectName,
        kids: Vec<StructureKid>,
        identifier: Option<StructureId>,
        classes: Option<ElementClasses>,
    },
    IdTree(IdTreeNode),
    RoleMap(RoleMap),
    ClassMap(ClassMap),
    ObjectReference {
        annotation: ObjectName,
        page: usize,
    },
    ParentTree(BTreeMap<u32, ParentTreeEntry>),
    MarkInfo {
        marked: bool,
    },
}

pub(crate) enum StructureKid {
    Reference(ObjectName),
    Content { page: usize, mcid: u32 },
}

pub(crate) enum ParentTreeEntry {
    Page(Vec<Option<ObjectName>>),
    Annotation(ObjectName),
}

enum NamedObject {
    Dictionary(Option<StructureObject>),
    Stream {
        data: Vec<u8>,
        metadata_attributes: bool,
    },
    Annotation {
        id: u32,
        page: usize,
        struct_parent: u32,
    },
}

#[derive(Default)]
struct ParentOwners<'a> {
    content: HashMap<(usize, u32), &'a ObjectName>,
    annotations: HashMap<u32, &'a ObjectName>,
}

#[derive(Default)]
pub(super) struct StructureTree {
    indices: HashMap<ObjectName, usize>,
    bodies: Vec<NamedObject>,
    root: Option<ObjectName>,
    mark_info: Option<ObjectName>,
    metadata: Option<ObjectName>,
    page_parents: HashMap<usize, u32>,
    coverage: HashMap<usize, PageContentCoverage>,
}

impl StructureTree {
    pub(super) fn collect(&mut self, mark: StructureMark) -> Result<(), String> {
        match mark {
            StructureMark::Define(name, kind) => {
                let object = match kind {
                    NamedObjectKind::Dictionary => NamedObject::Dictionary(None),
                    NamedObjectKind::Stream => NamedObject::Stream {
                        data: Vec::new(),
                        metadata_attributes: false,
                    },
                };
                self.define(name, object)?;
            }
            StructureMark::Put(name, object) => {
                let NamedObject::Dictionary(body) = self.target(&name, "PUT")? else {
                    return Err(format!(
                        "dictionary /PUT for {name} requires a /dict object"
                    ));
                };
                if body.is_some() {
                    return Err(format!("duplicate /PUT for structure object {name}"));
                }
                *body = Some(object);
            }
            StructureMark::StreamData(name, bytes) => {
                let NamedObject::Stream { data, .. } = self.target(&name, "PUT")? else {
                    return Err(format!(
                        "byte-string /PUT for {name} requires a /stream object"
                    ));
                };
                if data.is_empty() {
                    *data = bytes;
                } else {
                    data.extend_from_slice(&bytes);
                }
            }
            StructureMark::MetadataAttributes(name) => {
                let NamedObject::Stream {
                    metadata_attributes,
                    ..
                } = self.target(&name, "PUT")?
                else {
                    return Err(format!(
                        "metadata attribute /PUT for {name} requires a /stream object"
                    ));
                };
                if *metadata_attributes {
                    return Err(format!("duplicate metadata attribute /PUT for {name}"));
                }
                *metadata_attributes = true;
            }
            StructureMark::Catalog {
                root,
                mark_info,
                metadata,
            } => {
                if let Some(name) = root
                    && self.root.replace(name).is_some()
                {
                    return Err("duplicate catalog /StructTreeRoot".into());
                }
                if let Some(name) = mark_info
                    && self.mark_info.replace(name).is_some()
                {
                    return Err("duplicate catalog /MarkInfo".into());
                }
                if let Some(name) = metadata
                    && self.metadata.replace(name).is_some()
                {
                    return Err("duplicate catalog /Metadata".into());
                }
            }
            StructureMark::Page { index, parents, .. } => {
                if self.page_parents.insert(index, parents).is_some() {
                    return Err(format!("duplicate /StructParents on page {}", index + 1));
                }
            }
        }
        Ok(())
    }

    pub(super) fn record_coverage(&mut self, index: usize, coverage: PageContentCoverage) {
        self.coverage.insert(index, coverage);
    }

    pub(super) fn record_annotation(
        &mut self,
        annotation: &NamedAnnotation,
        id: u32,
        page: usize,
    ) -> Result<(), String> {
        self.define(
            annotation.name.clone(),
            NamedObject::Annotation {
                id,
                page,
                struct_parent: annotation.struct_parent,
            },
        )
    }

    pub(super) fn has_explicit_metadata(&self) -> bool {
        self.metadata.is_some()
    }

    fn define(&mut self, name: ObjectName, object: NamedObject) -> Result<(), String> {
        match self.indices.entry(name) {
            Entry::Vacant(slot) => {
                slot.insert(self.bodies.len());
                self.bodies.push(object);
                Ok(())
            }
            Entry::Occupied(slot) => Err(format!("duplicate /_objdef for {}", slot.key())),
        }
    }

    fn target(&mut self, name: &ObjectName, operator: &str) -> Result<&mut NamedObject, String> {
        let index = self
            .indices
            .get(name)
            .ok_or_else(|| format!("/{operator} for {name} precedes its /_objdef"))?;
        Ok(&mut self.bodies[*index])
    }

    fn named_object(&self, name: &ObjectName) -> Result<&NamedObject, String> {
        let index = self
            .indices
            .get(name)
            .ok_or_else(|| format!("undefined pdfmark structure object {name}"))?;
        Ok(&self.bodies[*index])
    }

    fn object(&self, name: &ObjectName) -> Result<&StructureObject, String> {
        match self.named_object(name)? {
            NamedObject::Dictionary(body) => body
                .as_ref()
                .ok_or_else(|| format!("pdfmark structure object {name} has no /PUT body")),
            NamedObject::Stream { .. } | NamedObject::Annotation { .. } => Err(format!(
                "pdfmark structure reference {name} must be a /dict object"
            )),
        }
    }

    fn parent_owners<'a>(
        &self,
        entries: &'a BTreeMap<u32, ParentTreeEntry>,
        page_count: usize,
    ) -> Result<ParentOwners<'a>, String> {
        let mut pages_by_key = HashMap::new();
        for (&page, &key) in &self.page_parents {
            if page >= page_count {
                return Err("pdfmark /StructParents references a missing page".into());
            }
            if pages_by_key.insert(key, page).is_some() {
                return Err(format!("two pages share /StructParents {key}"));
            }
        }
        for (page, coverage) in &self.coverage {
            if !self.page_parents.contains_key(page)
                && coverage
                    .mcids
                    .values()
                    .any(|kind| matches!(kind, McidKind::Content))
            {
                return Err(format!(
                    "page {} has /MCIDs but no /StructParents",
                    page + 1
                ));
            }
        }

        let mut parents = ParentOwners::default();
        for (&key, entry) in entries {
            let slots = match entry {
                ParentTreeEntry::Page(slots) => slots,
                ParentTreeEntry::Annotation(owner) => {
                    parents.annotations.insert(key, owner);
                    continue;
                }
            };
            let page = pages_by_key
                .remove(&key)
                .ok_or_else(|| format!("no page has /StructParents {key}"))?;
            let mut marked = self
                .coverage
                .get(&page)
                .into_iter()
                .flat_map(|c| &c.mcids)
                .peekable();
            for (slot, owner) in slots.iter().enumerate() {
                let entry = marked.next_if(|(mcid, _)| **mcid as usize == slot);
                match (owner, entry) {
                    (Some(owner), Some((&mcid, McidKind::Content))) => {
                        parents.content.insert((page, mcid), owner);
                    }
                    (Some(_), Some((mcid, McidKind::Artifact))) => {
                        return Err(format!(
                            "/ParentTree assigns an /Artifact to a structure element on page {} at /MCID {mcid}",
                            page + 1
                        ));
                    }
                    (None, Some((_, McidKind::Content))) | (Some(_), None) => {
                        return Err(format!(
                            "/ParentTree disagrees with page {} at /MCID {slot}",
                            page + 1
                        ));
                    }
                    (None, _) => {}
                }
            }
            if let Some((mcid, _)) = marked.find(|(_, kind)| matches!(kind, McidKind::Content)) {
                return Err(format!("/ParentTree misses page {} /MCID {mcid}", page + 1));
            }
        }
        if !pages_by_key.is_empty() {
            return Err("a page /StructParents key is missing from /ParentTree".into());
        }
        Ok(parents)
    }

    fn validate(&self, root: &ObjectName, page_count: usize) -> Result<(), String> {
        let StructureObject::Root {
            kids,
            parent_tree,
            id_tree,
            role_map,
            class_map,
        } = self.object(root)?
        else {
            return Err("catalog /StructTreeRoot must reference a structure tree root".into());
        };
        let StructureObject::ParentTree(entries) = self.object(parent_tree)? else {
            return Err("/ParentTree must reference a number tree with /Nums".into());
        };
        let mut seen = HashSet::from([root, parent_tree]);
        let role_map = if let Some(name) = role_map {
            let StructureObject::RoleMap(map) = self.object(name)? else {
                return Err("/RoleMap must reference a dictionary of structure role names".into());
            };
            seen.insert(name);
            Some(map)
        } else {
            None
        };
        let classes_by_name = if let Some(name) = class_map {
            let StructureObject::ClassMap(classes) = self.object(name)? else {
                return Err("/ClassMap must reference an attribute class dictionary".into());
            };
            seen.insert(name);
            Some(classes)
        } else {
            None
        };
        if let Some(name) = &self.mark_info {
            seen.insert(name);
        }
        if let Some(name) = &self.metadata {
            seen.insert(name);
        }
        let mut parents = self.parent_owners(entries, page_count)?;
        if parents.content.is_empty() && parents.annotations.is_empty() {
            return Err("pdfmark structure tree has no marked content or annotations".into());
        }
        let mut identifiers = HashMap::new();
        let mut pending: Vec<_> = kids.iter().map(|kid| (root, kid)).collect();
        while let Some((owner, name)) = pending.pop() {
            if !seen.insert(name) {
                return Err(format!("cycle or repeated /K reference to {name}"));
            }
            let (role, parent, kids, identifier, classes) = match self.object(name)? {
                StructureObject::Element {
                    role,
                    parent,
                    kids,
                    identifier,
                    classes,
                } => (role, parent, kids, identifier, classes),
                StructureObject::ObjectReference { annotation, page } if owner != root => {
                    let NamedObject::Annotation {
                        page: actual_page,
                        struct_parent,
                        ..
                    } = self.named_object(annotation)?
                    else {
                        return Err(format!(
                            "/OBJR {name} /Obj {annotation} must reference a named annotation"
                        ));
                    };
                    if page != actual_page {
                        return Err(format!(
                            "/OBJR {name} names page {} but annotation {annotation} belongs to page {}",
                            page + 1,
                            actual_page + 1
                        ));
                    }
                    if !seen.insert(annotation) {
                        return Err(format!("repeated /OBJR for annotation {annotation}"));
                    }
                    if parents.annotations.remove(struct_parent) != Some(owner) {
                        return Err(format!(
                            "annotation {annotation} /StructParent {struct_parent} must map to its owner {owner} in /ParentTree"
                        ));
                    }
                    continue;
                }
                _ => {
                    return Err(format!(
                        "structure /K reference {name} must be a /StructElem or an /OBJR child of one"
                    ));
                }
            };
            if parent != owner {
                return Err(format!(
                    "structure element {name} has /P {parent}, expected {owner}"
                ));
            }
            if !role.is_standard() && !role_map.is_some_and(|map| map.contains(role)) {
                return Err(format!(
                    "unsupported pdfmark /StructElem role /{} without a standard /RoleMap target",
                    role.as_str(),
                ));
            }
            if let Some(identifier) = identifier {
                if id_tree.is_none() {
                    return Err(format!(
                        "structure element {name} has /ID without an /IDTree"
                    ));
                }
                if let Some(other) = identifiers.insert(identifier.as_ref(), name) {
                    return Err(format!(
                        "structure elements {name} and {other} share an /ID"
                    ));
                }
            }
            if let Some(classes) = classes {
                let map = classes_by_name.ok_or_else(|| {
                    format!("structure element {name} has /C without a /ClassMap")
                })?;
                classes.validate(map, name)?;
            }
            for kid in kids {
                match kid {
                    StructureKid::Reference(child) => pending.push((name, child)),
                    StructureKid::Content { page, mcid } => {
                        if parents.content.remove(&(*page, *mcid)) != Some(name) {
                            return Err(format!(
                                "element {name} has an unmatched or repeated /MCR for page {} /MCID {mcid}",
                                page + 1
                            ));
                        }
                    }
                }
            }
        }
        if !parents.content.is_empty() {
            return Err("/ParentTree contains marked content without a matching /MCR".into());
        }
        if !parents.annotations.is_empty() {
            return Err("/ParentTree contains an annotation entry without a matching /OBJR".into());
        }
        if let Some(id_tree) = id_tree {
            self.validate_id_tree(id_tree, &mut seen, identifiers)?;
        }
        if seen.len() != self.indices.len() {
            return Err("pdfmark structure object is unreachable from the catalog".into());
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        pdf: &mut Pdf,
        pages: &[(u32, u32)],
        next: &mut u32,
        catalog: &mut Vec<u8>,
    ) -> Result<(), String> {
        if let Some(name) = &self.metadata {
            let NamedObject::Stream {
                data,
                metadata_attributes,
            } = self.named_object(name)?
            else {
                return Err("catalog /Metadata must reference a /stream object".into());
            };
            if !metadata_attributes {
                return Err(format!(
                    "catalog /Metadata stream {name} requires /Type /Metadata and /Subtype /XML"
                ));
            }
            if data.is_empty() {
                return Err(format!("catalog /Metadata stream {name} has no data"));
            }
        }
        let marked = match &self.mark_info {
            Some(name) => match self.object(name)? {
                StructureObject::MarkInfo { marked } => *marked,
                _ => return Err("catalog /MarkInfo must reference a /Marked dictionary".into()),
            },
            None => false,
        };
        if let Some(root) = &self.root {
            self.validate(root, pages.len())?;
            if let Some(page) = (0..pages.len())
                .find(|page| self.coverage.get(page).is_some_and(|c| c.overlapping_paint))
            {
                return Err(format!(
                    "unsupported paint inside a nested /Artifact or MCID within a linked MCID on page {}",
                    page + 1
                ));
            }
        } else {
            if !self.page_parents.is_empty() {
                return Err("linked pdfmark structure requires a catalog /StructTreeRoot".into());
            }
            for (name, index) in &self.indices {
                if Some(name) != self.metadata.as_ref() && Some(name) != self.mark_info.as_ref() {
                    return Err(match self.bodies[*index] {
                        NamedObject::Stream { .. } => {
                            format!("pdfmark stream {name} is unreachable from catalog /Metadata")
                        }
                        NamedObject::Dictionary(_) => {
                            "linked pdfmark structure requires a catalog /StructTreeRoot".into()
                        }
                        NamedObject::Annotation { .. } => format!(
                            "linked pdfmark annotation {name} requires a catalog /StructTreeRoot"
                        ),
                    });
                }
            }
        }
        if marked {
            for page in 0..pages.len() {
                let Some(coverage) = self.coverage.get(&page) else {
                    continue;
                };
                let reason = if coverage.unowned_paint {
                    "paint outside structured content or an /Artifact"
                } else if coverage.ambiguous_text {
                    "glyphs with unproven word breaks"
                } else {
                    continue;
                };
                return Err(format!(
                    "/Marked true cannot describe page {}: {reason}",
                    page + 1
                ));
            }
            return Err("unsupported /Marked true: native pdfmark cannot verify Tagged PDF conformance for this structure tree".into());
        }
        let ids = self
            .bodies
            .iter()
            .map(|object| match object {
                NamedObject::Annotation { id, .. } => Ok(*id),
                _ => allocate_id(next),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let id = |name: &ObjectName| ids[self.indices[name]];
        if let Some(root) = &self.root {
            put!(catalog, " /StructTreeRoot {} 0 R", id(root));
        }
        if let Some(name) = &self.mark_info {
            put!(catalog, " /MarkInfo {} 0 R", id(name));
        }
        if let Some(name) = &self.metadata {
            put!(catalog, " /Metadata {} 0 R", id(name));
        }

        let mut body = Vec::new();
        for (slot, object) in self.bodies.into_iter().enumerate() {
            body.clear();
            let object = match object {
                NamedObject::Dictionary(body) => body,
                NamedObject::Stream { data, .. } => {
                    pdf.stream_with_entries(
                        ids[slot],
                        &data,
                        None,
                        b" /Type /Metadata /Subtype /XML",
                    );
                    continue;
                }
                NamedObject::Annotation { .. } => continue,
            };
            match object.expect("all structure objects validated") {
                StructureObject::Root {
                    kids,
                    parent_tree,
                    id_tree,
                    role_map,
                    class_map,
                } => {
                    put!(
                        body,
                        "<< /Type /StructTreeRoot /ParentTree {} 0 R /K [",
                        id(&parent_tree)
                    );
                    for child in kids {
                        put!(body, " {} 0 R", id(&child));
                    }
                    body.extend_from_slice(b" ]");
                    if let Some(root) = id_tree {
                        put!(body, " /IDTree {} 0 R", id(&root));
                    }
                    if let Some(map) = role_map {
                        put!(body, " /RoleMap {} 0 R", id(&map));
                    }
                    if let Some(map) = class_map {
                        put!(body, " /ClassMap {} 0 R", id(&map));
                    }
                }
                StructureObject::Element {
                    role,
                    parent,
                    kids,
                    identifier,
                    classes,
                } => {
                    put!(
                        body,
                        "<< /Type /StructElem /S /{} /P {} 0 R /K [",
                        pdf_name(role.as_str()),
                        id(&parent)
                    );
                    for kid in kids {
                        match kid {
                            StructureKid::Reference(child) => put!(body, " {} 0 R", id(&child)),
                            StructureKid::Content { page, mcid } => {
                                put!(
                                    body,
                                    " << /Type /MCR /Pg {} 0 R /MCID {mcid} >>",
                                    pages[page].0
                                );
                            }
                        }
                    }
                    body.extend_from_slice(b" ]");
                    if let Some(identifier) = identifier {
                        body.extend_from_slice(b" /ID ");
                        string(&mut body, &identifier);
                    }
                    if let Some(classes) = classes {
                        classes.write(&mut body);
                    }
                }
                StructureObject::IdTree(node) => node.write(&mut body, id),
                StructureObject::RoleMap(map) => map.write(&mut body),
                StructureObject::ClassMap(classes) => classes.write(&mut body),
                StructureObject::ObjectReference { annotation, page } => {
                    put!(
                        body,
                        "<< /Type /OBJR /Obj {} 0 R /Pg {} 0 R",
                        id(&annotation),
                        pages[page].0
                    );
                }
                StructureObject::ParentTree(entries) => {
                    body.extend_from_slice(b"<< /Nums [");
                    for (key, entry) in entries {
                        put!(body, " {key}");
                        match entry {
                            ParentTreeEntry::Page(slots) => {
                                body.extend_from_slice(b" [");
                                for owner in slots {
                                    match owner {
                                        Some(owner) => put!(body, " {} 0 R", id(&owner)),
                                        None => body.extend_from_slice(b" null"),
                                    }
                                }
                                body.extend_from_slice(b" ]");
                            }
                            ParentTreeEntry::Annotation(owner) => put!(body, " {} 0 R", id(&owner)),
                        }
                    }
                    body.extend_from_slice(b" ]");
                }
                StructureObject::MarkInfo { marked } => put!(body, "<< /Marked {marked}"),
            }
            body.extend_from_slice(b" >>\n");
            pdf.object(ids[slot], &body);
        }
        Ok(())
    }
}
