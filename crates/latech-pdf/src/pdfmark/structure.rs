use super::{
    ActionStep, LinkTarget, McidKind, NamedAnnotation, PageContentCoverage, ParsedAction, forms,
    numbers,
    oc::{
        InlineOcProperty, OcConfiguration, OcConfigurationSource, OcOrderEntry, OcOrderList,
        OcProperties, OcPropertiesSource, OcRadioGroup, OcRadioGroups, OcReferenceList, OcUsage,
        OcgDictionary, OcmDictionary, OcmGroup, OcmGroups, OcmVisibility,
    },
    string,
    text::PdfTextString,
};
use crate::{Pdf, PdfVersion, pdf_name, source::allocate_id};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, hash_map::Entry},
    io::Write,
    rc::Rc,
};

mod associated_files;
mod class_map;
mod id_tree;
mod namespaces;
mod number_tree;
mod postscript_forms;
mod roles;

use associated_files::StreamObject;
pub(crate) use associated_files::{
    AttachmentInput, AttachmentInputs, EmbeddedFileAttributes, FileSpec,
};
pub(crate) use class_map::{ClassAttribute, ClassAttributes, ClassMap, ElementClasses};

pub(crate) use id_tree::{IdTreeContents, IdTreeNode, StructureId};
pub(crate) use namespaces::{DirectOrNamed, MAX_NAMESPACE_ENTRIES, NamespaceDictionary};
use namespaces::{NamespaceRegistry, write_references};
pub(crate) use number_tree::{
    NumberTreeContents, NumberTreeNode, NumberTreeValue, PageLabel, PageLabelStyle,
};
pub(crate) use roles::{ElementRole, RoleMap, RoleTarget, StructureRole};
use roles::{RoleResolver, StandardNamespace};

pub(crate) type ObjectName = Rc<str>;

pub(crate) enum NamedObjectKind {
    Dictionary,
    Array,
    Stream,
}

pub(crate) enum StructureMark {
    Define(ObjectName, NamedObjectKind),
    Put(ObjectName, StructureObject),
    PutInterval {
        name: ObjectName,
        index: usize,
        references: Vec<ObjectName>,
    },
    Append(ObjectName, ObjectName),
    StreamData(ObjectName, Vec<u8>),
    EmbeddedFileAttributes(ObjectName, EmbeddedFileAttributes),
    EmbeddedFileData(ObjectName, AttachmentInput),
    Page {
        index: usize,
        parents: u32,
        tabs: bool,
    },
}

pub(crate) struct CatalogLinks {
    pub root: Option<ObjectName>,
    pub mark_info: Option<ObjectName>,
    pub metadata: Option<ObjectName>,
    pub associated_files: Option<ObjectName>,
    pub page_labels: Option<Box<DirectOrNamed<NumberTreeNode>>>,
}

pub(crate) enum StructureObject {
    Root {
        kids: Vec<ObjectName>,
        parent_tree: ObjectName,
        id_tree: Option<ObjectName>,
        role_map: Option<DirectOrNamed<RoleMap>>,
        class_map: Option<ObjectName>,
        namespaces: Option<DirectOrNamed<Vec<ObjectName>>>,
    },
    Element {
        role: ElementRole,
        parent: ObjectName,
        kids: Vec<StructureKid>,
        identifier: Option<StructureId>,
        classes: Option<ElementClasses>,
    },
    IdTree(IdTreeNode),
    RoleMap(RoleMap),
    Namespace(NamespaceDictionary),
    ClassMap(ClassMap),
    FileSpec(FileSpec),
    ObjectReference {
        annotation: ObjectName,
        page: usize,
    },
    NumberTree(NumberTreeNode),
    PageLabel(PageLabel),
    MarkInfo {
        marked: bool,
    },
    Ocg {
        name: Vec<u8>,
        usage: Option<OcUsage>,
    },
    UrlFileSpec {
        file: Vec<u8>,
    },
    FormField(FormField),
    Action(Box<ParsedAction>),
    OcProperties(Box<OcProperties>),
    OcConfiguration(Box<OcConfiguration>),
    Ocmd(Box<OcmDictionary>),
    AcroForm(Box<forms::PostScriptAcroForm>),
    Font(forms::PostScriptFont),
    FormStream(Box<forms::FormStreamAttributes>),
    Bead(BeadDictionary),
}

pub(crate) struct BeadDictionary {
    pub(crate) thread: Option<ObjectName>,
    pub(crate) previous: ObjectName,
    pub(crate) next: ObjectName,
    pub(crate) page: usize,
    pub(crate) rect: [f64; 4],
}

pub(crate) struct FormField {
    pub partial_name: Option<PdfTextString>,
    pub field_type: Option<&'static str>,
    pub field_flags: Option<u32>,
    pub value: Option<FormFieldValue>,
    pub default_value: Option<FormFieldValue>,
    pub default_appearance: Option<Vec<u8>>,
    pub quadding: Option<u8>,
    pub max_len: Option<u32>,
}

pub(crate) enum FormFieldValue {
    Text(PdfTextString),
    Name(String),
}

impl FormFieldValue {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Text(text) => text.write(out),
            Self::Name(name) => {
                out.push(b'/');
                out.extend_from_slice(crate::pdf_name_bytes(name.as_bytes()).as_bytes());
            }
        }
    }
}

pub(crate) enum StructureKid {
    Reference(ObjectName),
    Content { page: usize, mcid: u32 },
}

enum NamedObject {
    Dictionary(Option<StructureObject>),
    Array(Vec<Option<ObjectName>>),
    Stream(StreamObject),
    Annotation {
        id: u32,
        page: usize,
        struct_parent: Option<u32>,
        widget: bool,
    },
}

#[derive(Default)]
struct ParentOwners<'a> {
    content: HashMap<(usize, u32), &'a ObjectName>,
    annotations: HashMap<u32, &'a ObjectName>,
}

pub(super) struct StructureFinish {
    pub structure_target: Option<u32>,
    pub named_targets: BTreeMap<ObjectName, u32>,
}

pub(super) struct PreparedStructure {
    finish: StructureFinish,
    bodies: Vec<NamedObject>,
    indices: HashMap<ObjectName, usize>,
    ids: Vec<u32>,
}

impl PreparedStructure {
    pub(super) fn finish(&self) -> &StructureFinish {
        &self.finish
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn write(
        self,
        pdf: &mut Pdf,
        pages: &[(u32, u32)],
        destinations: &BTreeMap<Vec<u8>, super::Destination>,
        numeric_objects: &BTreeMap<u32, u32>,
        threads: &super::ThreadTable,
        objects: &crate::source_objects::NumberedObjects<'_>,
        named_targets: &BTreeMap<ObjectName, u32>,
    ) -> Result<(), String> {
        let PreparedStructure {
            finish: _,
            bodies,
            indices,
            ids,
        } = self;
        let id = |name: &ObjectName| ids[indices[name]];
        let mut body = Vec::new();
        for (slot, object) in bodies.into_iter().enumerate() {
            body.clear();
            let object = match object {
                NamedObject::Dictionary(body) => body,
                NamedObject::Array(slots) => {
                    let references = slots
                        .iter()
                        .map(|slot| slot.as_ref().expect("all named array slots validated"));
                    write_references(&mut body, references, id);
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                NamedObject::Stream(stream) => {
                    stream.write(pdf, ids[slot], &id, &mut body);
                    continue;
                }
                NamedObject::Annotation { .. } => continue,
            };
            match object.expect("all structure objects validated") {
                StructureObject::Action(action) => {
                    let mut stack = BTreeSet::new();
                    super::write_mark_action_dict(
                        &mut body,
                        &action.target,
                        pages,
                        destinations,
                        numeric_objects,
                        None,
                        None,
                        action.named_action_structure.as_ref(),
                        &action.next,
                        threads,
                        objects,
                        named_targets,
                        &mut stack,
                        action.has_type,
                    )?;
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                StructureObject::Root {
                    kids,
                    parent_tree,
                    id_tree,
                    role_map,
                    class_map,
                    namespaces,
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
                        body.extend_from_slice(b" /RoleMap ");
                        map.write(&mut body, id);
                    }
                    if let Some(map) = class_map {
                        put!(body, " /ClassMap {} 0 R", id(&map));
                    }
                    if let Some(namespaces) = namespaces {
                        body.extend_from_slice(b" /Namespaces ");
                        match namespaces {
                            DirectOrNamed::Direct(names) => write_references(&mut body, &names, id),
                            DirectOrNamed::Named(name) => put!(body, "{} 0 R", id(&name)),
                        }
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
                        "<< /Type /StructElem /S /{} /P {} 0 R",
                        pdf_name(role.name.as_str()),
                        id(&parent)
                    );
                    if let Some(namespace) = &role.namespace {
                        put!(body, " /NS {} 0 R", id(namespace));
                    }
                    if !kids.is_empty() || pdf.version == PdfVersion::V1_7 {
                        body.extend_from_slice(b" /K [");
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
                    }
                    if let Some(identifier) = identifier {
                        body.extend_from_slice(b" /ID ");
                        string(&mut body, &identifier);
                    }
                    if let Some(classes) = classes {
                        classes.write(&mut body);
                    }
                }
                StructureObject::IdTree(node) => node.write(&mut body, id),
                StructureObject::RoleMap(map) => map.write(&mut body, id),
                StructureObject::Namespace(namespace) => namespace.write(&mut body, id),
                StructureObject::ClassMap(classes) => classes.write(&mut body),
                StructureObject::FileSpec(spec) => spec.write(&mut body, id),
                StructureObject::ObjectReference { annotation, page } => {
                    put!(
                        body,
                        "<< /Type /OBJR /Obj {} 0 R /Pg {} 0 R",
                        id(&annotation),
                        pages[page].0
                    );
                }
                StructureObject::NumberTree(node) => node.write(&mut body, id),
                StructureObject::PageLabel(label) => label.write(&mut body),
                StructureObject::MarkInfo { marked } => put!(body, "<< /Marked {marked}"),
                StructureObject::Ocg { name, usage } => {
                    body.extend_from_slice(b"<< /Type /OCG /Name ");
                    string(&mut body, &name);
                    if let Some(usage) = usage {
                        body.extend_from_slice(b" /Usage ");
                        usage.write(&mut body);
                    }
                }
                StructureObject::UrlFileSpec { file } => {
                    body.extend_from_slice(b"<< /FS /URL /F ");
                    string(&mut body, &file);
                }
                StructureObject::FormField(field) => {
                    body.extend_from_slice(b"<<");
                    if let Some(name) = &field.partial_name {
                        body.extend_from_slice(b" /T ");
                        name.write(&mut body);
                    }
                    if let Some(field_type) = field.field_type {
                        put!(body, " /FT /{field_type}");
                    }
                    if let Some(flags) = field.field_flags {
                        put!(body, " /Ff {flags}");
                    }
                    if let Some(value) = &field.value {
                        body.extend_from_slice(b" /V ");
                        value.write(&mut body);
                    }
                    if let Some(value) = &field.default_value {
                        body.extend_from_slice(b" /DV ");
                        value.write(&mut body);
                    }
                    if let Some(appearance) = &field.default_appearance {
                        body.extend_from_slice(b" /DA ");
                        string(&mut body, appearance);
                    }
                    if let Some(quadding) = field.quadding {
                        put!(body, " /Q {quadding}");
                    }
                    if let Some(max_len) = field.max_len {
                        put!(body, " /MaxLen {max_len}");
                    }
                }
                StructureObject::OcProperties(properties) => {
                    properties.write(&mut body, &id)?;
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                StructureObject::OcConfiguration(configuration) => {
                    configuration.write(&mut body, &id)?;
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                StructureObject::Ocmd(membership) => {
                    membership.write(&mut body, &id)?;
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                StructureObject::AcroForm(form) => {
                    forms::write_acro_form_body(&mut body, &form, &id);
                    body.push(b'\n');
                    pdf.object(ids[slot], &body);
                    continue;
                }
                StructureObject::Font(font) => {
                    forms::write_font(&mut body, &font);
                }
                StructureObject::FormStream(_) => {
                    unreachable!("form stream attributes are attached to stream objects")
                }
                StructureObject::Bead(bead) => {
                    body.extend_from_slice(b"<< /Type /Bead");
                    if let Some(thread) = &bead.thread {
                        put!(body, " /T {} 0 R", id(thread));
                    }
                    put!(
                        body,
                        " /V {} 0 R /N {} 0 R /P {} 0 R /R ",
                        id(&bead.previous),
                        id(&bead.next),
                        pages[bead.page].0
                    );
                    numbers(&mut body, bead.rect);
                }
            }
            body.extend_from_slice(b" >>\n");
            pdf.object(ids[slot], &body);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct StructureTree {
    indices: HashMap<ObjectName, usize>,
    bodies: Vec<NamedObject>,
    root: Option<ObjectName>,
    mark_info: Option<ObjectName>,
    metadata: Option<ObjectName>,
    associated_files: Option<ObjectName>,
    page_labels: Option<Box<DirectOrNamed<NumberTreeNode>>>,
    oc_properties: Option<OcPropertiesSource>,
    acro_form: Option<forms::PostScriptAcroFormSource>,
    page_parents: HashMap<usize, u32>,
    coverage: HashMap<usize, PageContentCoverage>,
}

impl StructureTree {
    pub(super) fn collect(&mut self, mark: StructureMark) -> Result<(), String> {
        match mark {
            StructureMark::Define(name, kind) => {
                let object = match kind {
                    NamedObjectKind::Dictionary => NamedObject::Dictionary(None),
                    NamedObjectKind::Array => NamedObject::Array(Vec::new()),
                    NamedObjectKind::Stream => {
                        NamedObject::Stream(StreamObject::Undeclared(Vec::new()))
                    }
                };
                self.define(name, object)?;
            }
            StructureMark::Put(name, object) => self.put_dictionary(&name, object)?,
            StructureMark::PutInterval {
                name,
                index,
                references,
            } => {
                let NamedObject::Array(slots) = self.target(&name, "PUTINTERVAL")? else {
                    return Err(format!("/PUTINTERVAL for {name} requires an /array object"));
                };
                if !references.is_empty() {
                    let end = index + references.len();
                    if end > slots.len() {
                        slots.reserve_exact(end - slots.len());
                        slots.resize(end, None);
                    }
                    for (slot, reference) in slots[index..end].iter_mut().zip(references) {
                        *slot = Some(reference);
                    }
                }
            }
            StructureMark::Append(name, reference) => {
                let NamedObject::Array(slots) = self.target(&name, "APPEND")? else {
                    return Err(format!("/APPEND for {name} requires an /array object"));
                };
                if slots.len() >= MAX_NAMESPACE_ENTRIES {
                    return Err("pdfmark /APPEND exceeds 65536 named array entries".into());
                }
                slots.push(Some(reference));
            }
            StructureMark::StreamData(name, bytes) => {
                let NamedObject::Stream(stream) = self.target(&name, "PUT")? else {
                    return Err(format!(
                        "byte-string /PUT for {name} requires a /stream object"
                    ));
                };
                stream.append(&name, bytes)?;
            }
            StructureMark::EmbeddedFileAttributes(name, attributes) => {
                let NamedObject::Stream(stream) = self.target(&name, "PUT")? else {
                    return Err(format!(
                        "embedded file attributes for {name} require a /stream object"
                    ));
                };
                stream.set_embedded_attributes(&name, attributes)?;
            }
            StructureMark::EmbeddedFileData(name, input) => {
                let NamedObject::Stream(stream) = self.target(&name, "PUT")? else {
                    return Err(format!("file /PUT for {name} requires a /stream object"));
                };
                stream.set_embedded_data(&name, input)?;
            }
            StructureMark::Page { index, parents, .. } => {
                if self.page_parents.insert(index, parents).is_some() {
                    return Err(format!("duplicate /StructParents on page {}", index + 1));
                }
            }
        }
        Ok(())
    }

    pub(super) fn link_catalog(&mut self, links: CatalogLinks) -> Result<(), String> {
        if let Some(name) = links.root
            && self.root.replace(name).is_some()
        {
            return Err("duplicate catalog /StructTreeRoot".into());
        }
        if let Some(name) = links.mark_info
            && self.mark_info.replace(name).is_some()
        {
            return Err("duplicate catalog /MarkInfo".into());
        }
        if let Some(name) = links.metadata
            && self.metadata.replace(name).is_some()
        {
            return Err("duplicate catalog /Metadata".into());
        }
        if let Some(name) = links.associated_files
            && self.associated_files.replace(name).is_some()
        {
            return Err("duplicate catalog /AF".into());
        }
        if let Some(labels) = links.page_labels
            && self.page_labels.replace(labels).is_some()
        {
            return Err("duplicate catalog /PageLabels".into());
        }
        Ok(())
    }

    fn put_dictionary(&mut self, name: &ObjectName, object: StructureObject) -> Result<(), String> {
        match (self.target(name, "PUT")?, object) {
            (NamedObject::Dictionary(body), object) => {
                if body.is_some() {
                    return Err(format!("duplicate /PUT for structure object {name}"));
                }
                *body = Some(object);
            }
            (NamedObject::Stream(stream), StructureObject::FormStream(attributes)) => {
                stream.set_form_attributes(name, *attributes)?;
            }
            (NamedObject::Stream(stream), StructureObject::RoleMap(fields)) => {
                let is_name = |key, expected| matches!(fields.0.get(key), Some(RoleTarget::Name(role)) if role.as_str() == expected);
                if !is_name("Type", "Metadata") {
                    return Err(
                        "unsupported /PUT pdfmark stream attributes: expected /Type /Metadata"
                            .into(),
                    );
                }
                if let Some(key) = fields
                    .0
                    .keys()
                    .find(|key| !matches!(key.as_str(), "Type" | "Subtype"))
                {
                    return Err(format!(
                        "unsupported /PUT pdfmark dictionary key /{}",
                        key.as_str()
                    ));
                }
                if !is_name("Subtype", "XML") {
                    return Err("unsupported /PUT pdfmark metadata /Subtype: expected /XML".into());
                }
                stream.set_metadata(name)?;
            }
            _ => {
                return Err(format!(
                    "dictionary /PUT for {name} requires a /dict object"
                ));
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
        widget: bool,
    ) -> Result<(), String> {
        self.define(
            annotation.name.clone(),
            NamedObject::Annotation {
                id,
                page,
                struct_parent: annotation.struct_parent,
                widget,
            },
        )
    }

    pub(super) fn has_catalog_key(&self, key: latech_core::pdf_catalog::CatalogKey) -> bool {
        use latech_core::pdf_catalog::CatalogKey;
        match key {
            CatalogKey::AssociatedFiles => self.associated_files.is_some(),
            CatalogKey::MarkInfo => self.mark_info.is_some(),
            CatalogKey::StructTreeRoot => self.root.is_some(),
        }
    }

    pub(super) fn link_oc_properties(
        &mut self,
        oc_properties: OcPropertiesSource,
    ) -> Result<(), String> {
        if self.oc_properties.replace(oc_properties).is_some() {
            return Err("duplicate catalog /OCProperties".into());
        }
        Ok(())
    }

    pub(super) fn has_oc_properties(&self) -> bool {
        self.oc_properties.is_some()
    }

    pub(super) fn link_acro_form(
        &mut self,
        acro_form: forms::PostScriptAcroFormSource,
    ) -> Result<(), String> {
        if self.acro_form.replace(acro_form).is_some() {
            return Err("duplicate catalog /AcroForm".into());
        }
        Ok(())
    }

    pub(super) fn has_acro_form(&self) -> bool {
        self.acro_form.is_some()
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
            _ => Err(format!(
                "pdfmark structure reference {name} must be a /dict object"
            )),
        }
    }

    pub(super) fn actions(&self) -> impl Iterator<Item = &ParsedAction> {
        self.bodies.iter().filter_map(|body| match body {
            NamedObject::Dictionary(Some(StructureObject::Action(action))) => Some(action.as_ref()),
            _ => None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn visit_action_object(
        &self,
        name: &ObjectName,
        depth: usize,
        stack: &mut Vec<ObjectName>,
        reachable: &mut BTreeSet<ObjectName>,
        named_ocgs: &mut BTreeSet<ObjectName>,
        named_url_files: &mut BTreeSet<ObjectName>,
        named_form_fields: &mut BTreeSet<ObjectName>,
        action_targets: &mut BTreeSet<ObjectName>,
        named_beads: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        if stack.contains(name) {
            return Err(format!(
                "pdfmark action object reference {name} forms a chain cycle"
            ));
        }
        if depth >= 16 {
            return Err("pdfmark action chain depth exceeds 16 actions".into());
        }
        if !reachable.insert(name.clone()) {
            return Ok(());
        }
        let Ok(StructureObject::Action(action)) = self.object(name) else {
            return Ok(());
        };
        stack.push(name.clone());
        let result = self.collect_action_object_refs(
            action,
            depth,
            stack,
            reachable,
            named_ocgs,
            named_url_files,
            named_form_fields,
            action_targets,
            named_beads,
        );
        stack.pop();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_action_object_refs(
        &self,
        action: &ParsedAction,
        depth: usize,
        stack: &mut Vec<ObjectName>,
        reachable: &mut BTreeSet<ObjectName>,
        named_ocgs: &mut BTreeSet<ObjectName>,
        named_url_files: &mut BTreeSet<ObjectName>,
        named_form_fields: &mut BTreeSet<ObjectName>,
        action_targets: &mut BTreeSet<ObjectName>,
        named_beads: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        match &action.target {
            LinkTarget::PostScriptSetOcgState(target) => {
                for (_, groups) in &target.changes {
                    named_ocgs.extend(groups.iter().cloned());
                }
            }
            LinkTarget::PostScriptResetForm(target) => {
                named_form_fields.extend(target.fields.iter().cloned());
            }
            LinkTarget::PostScriptSubmitForm(target) => {
                if let crate::pdfmark::PostScriptSubmitFormFile::Named(name) = &target.file {
                    named_url_files.insert(name.clone());
                }
                named_form_fields.extend(target.fields.iter().cloned());
            }
            LinkTarget::Article(target) => {
                if let Some(crate::pdfmark::ArticleBeadTarget::Indirect(name)) = &target.bead {
                    named_beads.insert(name.clone());
                }
            }
            _ => {}
        }
        if let Some(structure) = &action.named_action_structure {
            action_targets.insert(structure.target.clone());
        }
        for step in &action.next {
            match step {
                ActionStep::PostScript(action) => {
                    self.collect_action_object_refs(
                        action,
                        depth,
                        stack,
                        reachable,
                        named_ocgs,
                        named_url_files,
                        named_form_fields,
                        action_targets,
                        named_beads,
                    )?;
                }
                ActionStep::PostScriptObject(name) => {
                    self.visit_action_object(
                        name,
                        depth + 1,
                        stack,
                        reachable,
                        named_ocgs,
                        named_url_files,
                        named_form_fields,
                        action_targets,
                        named_beads,
                    )?;
                }
                ActionStep::Core(_) => {}
            }
        }
        Ok(())
    }

    fn parent_owners<'a>(
        &self,
        entries: &'a BTreeMap<u32, NumberTreeValue>,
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
                NumberTreeValue::PageOwners(slots) => slots,
                NumberTreeValue::Reference(owner) => {
                    parents.annotations.insert(key, owner);
                    continue;
                }
                NumberTreeValue::Label(_) => {
                    return Err(
                        "pdfmark /ParentTree /Nums entries require page or annotation owners"
                            .into(),
                    );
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

    #[allow(clippy::too_many_arguments)]
    fn validate<'a>(
        &'a self,
        root: &'a ObjectName,
        page_count: usize,
        mut seen: HashSet<&'a ObjectName>,
        structure_target: Option<&ObjectName>,
        outline_targets: &BTreeSet<ObjectName>,
        action_targets: &BTreeSet<ObjectName>,
        named_ocgs: &BTreeSet<ObjectName>,
        named_url_files: &BTreeSet<ObjectName>,
        named_form_fields: &BTreeSet<ObjectName>,
        named_actions: &BTreeSet<ObjectName>,
        named_beads: &BTreeSet<ObjectName>,
        extra_targets: &BTreeSet<ObjectName>,
    ) -> Result<PdfVersion, String> {
        let StructureObject::Root {
            kids,
            parent_tree,
            id_tree,
            role_map,
            class_map,
            namespaces,
        } = self.object(root)?
        else {
            return Err("catalog /StructTreeRoot must reference a structure tree root".into());
        };
        let StructureObject::NumberTree(NumberTreeNode {
            limits: None,
            contents: NumberTreeContents::Nums(entries),
        }) = self.object(parent_tree)?
        else {
            return Err("/ParentTree must reference a number tree with /Nums".into());
        };
        seen.extend([root, parent_tree]);
        let role_map = role_map
            .as_ref()
            .map(|map| map.bind(self, &mut seen, "/RoleMap"))
            .transpose()?;
        let roles = RoleResolver::link(
            role_map,
            NamespaceRegistry::link(self, namespaces.as_ref(), &mut seen)?,
        )?;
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
        let mut hierarchy = HashSet::new();
        let mut uses_pdf20_roles = false;
        let mut document_root = false;
        let mut pending: Vec<_> = kids.iter().map(|kid| (root, kid)).collect();
        while let Some((owner, name)) = pending.pop() {
            if !hierarchy.insert(name) {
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
                    let Some(struct_parent) = struct_parent else {
                        return Err(format!(
                            "annotation {annotation} has no /StructParent for its /OBJR"
                        ));
                    };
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
            let resolved = roles
                .resolve(role)
                .map_err(|detail| format!("structure element {name}: {detail}"))?;
            uses_pdf20_roles |= resolved.namespace == StandardNamespace::Pdf20;
            document_root |= owner == root && resolved.role.as_str() == "Document";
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
        if uses_pdf20_roles && (kids.len() != 1 || !document_root) {
            return Err(
                "PDF 2.0 structure roles require a single /Document element under /StructTreeRoot"
                    .into(),
            );
        }
        if let Some(target) = structure_target {
            self.validate_structure_target(target, &hierarchy, "pdfmark /OpenAction /SD target")?;
        }
        for target in outline_targets {
            self.validate_structure_target(target, &hierarchy, "pdfmark /OUT /SE target")?;
        }
        for target in action_targets {
            self.validate_structure_target(target, &hierarchy, "pdfmark action /SD target")?;
        }
        seen.extend(hierarchy);
        for target in named_ocgs
            .iter()
            .chain(named_url_files.iter())
            .chain(named_form_fields.iter())
            .chain(named_actions.iter())
            .chain(named_beads.iter())
            .chain(extra_targets.iter())
        {
            let (name, _) = self
                .indices
                .get_key_value(target)
                .ok_or_else(|| format!("undefined pdfmark action object {target}"))?;
            seen.insert(name);
        }
        if let Some(id_tree) = id_tree {
            self.validate_id_tree(id_tree, &mut seen, identifiers)?;
        }
        if seen.len() != self.indices.len() {
            return Err("pdfmark structure object is unreachable from the catalog".into());
        }
        Ok(if namespaces.is_some() || structure_target.is_some() {
            PdfVersion::V2_0
        } else {
            PdfVersion::V1_7
        })
    }

    fn validate_structure_target(
        &self,
        target: &ObjectName,
        hierarchy: &HashSet<&ObjectName>,
        label: &str,
    ) -> Result<(), String> {
        match self.object(target) {
            Ok(StructureObject::Element { .. }) if hierarchy.contains(target) => Ok(()),
            Ok(StructureObject::Element { .. }) => Err(format!(
                "{label} {target} must be linked through /StructTreeRoot /K"
            )),
            Ok(_) => Err(format!("{label} {target} must be a /StructElem")),
            Err(error) => Err(format!("{label} {target}: {error}")),
        }
    }

    fn validate_named_action_objects(
        &self,
        named_ocgs: &BTreeSet<ObjectName>,
        named_url_files: &BTreeSet<ObjectName>,
        named_form_fields: &BTreeSet<ObjectName>,
        named_actions: &BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        for name in named_ocgs {
            match self.object(name) {
                Ok(StructureObject::Ocg { .. }) => {}
                Ok(_) => {
                    return Err(format!(
                        "pdfmark /SetOCGState OCG reference {name} must be a /Type /OCG dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "pdfmark /SetOCGState OCG reference {name}: {error}"
                    ));
                }
            }
        }
        for name in named_url_files {
            match self.object(name) {
                Ok(StructureObject::UrlFileSpec { .. }) => {}
                Ok(_) => {
                    return Err(format!(
                        "pdfmark /SubmitForm URL file specification reference {name} must be a URL file specification dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "pdfmark /SubmitForm URL file specification reference {name}: {error}"
                    ));
                }
            }
        }
        for name in named_form_fields {
            match self.object(name) {
                Ok(StructureObject::FormField(_)) => {}
                Ok(_) => {
                    return Err(format!(
                        "pdfmark form field reference {name} must be a field dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!("pdfmark form field reference {name}: {error}"));
                }
            }
        }
        for name in named_actions {
            match self.object(name) {
                Ok(StructureObject::Action(_)) => {}
                Ok(_) => {
                    return Err(format!(
                        "pdfmark action object reference {name} must be an action dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!("pdfmark action object reference {name}: {error}"));
                }
            }
        }
        Ok(())
    }

    fn validate_ocg_reference(&self, name: &ObjectName, context: &str) -> Result<(), String> {
        match self.object(name) {
            Ok(StructureObject::Ocg { .. }) => Ok(()),
            Ok(_) => Err(format!("{context} {name} must be a /Type /OCG dictionary")),
            Err(error) => Err(format!("{context} {name}: {error}")),
        }
    }

    fn validate_oc_array(
        &self,
        name: &ObjectName,
        context: &str,
        unique: bool,
        nonempty: bool,
    ) -> Result<Vec<ObjectName>, String> {
        let NamedObject::Array(slots) = self
            .named_object(name)
            .map_err(|error| format!("{context} reference {name}: {error}"))?
        else {
            return Err(format!(
                "{context} reference {name} must be an array object"
            ));
        };
        if nonempty && slots.is_empty() {
            return Err(format!(
                "{context} array {name} requires at least one OCG reference"
            ));
        }
        let mut seen = BTreeSet::new();
        let mut values = Vec::with_capacity(slots.len());
        for slot in slots {
            let reference = slot
                .as_ref()
                .ok_or_else(|| format!("{context} array {name} has an empty slot"))?;
            self.validate_ocg_reference(reference, &format!("{context} OCG reference"))?;
            if unique && !seen.insert(reference.clone()) {
                return Err(format!(
                    "{context} array {name} repeats OCG reference {reference}"
                ));
            }
            values.push(reference.clone());
        }
        Ok(values)
    }

    fn validate_oc_reference_list(
        &self,
        list: &OcReferenceList,
        context: &str,
        unique: bool,
        nonempty: bool,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<Vec<ObjectName>, String> {
        match list {
            OcReferenceList::Direct(values) => {
                if nonempty && values.is_empty() {
                    return Err(format!("{context} requires at least one OCG reference"));
                }
                let mut seen = BTreeSet::new();
                for name in values {
                    self.validate_ocg_reference(name, &format!("{context} OCG reference"))?;
                    if unique && !seen.insert(name.clone()) {
                        return Err(format!("{context} repeats OCG reference {name}"));
                    }
                    targets.insert(name.clone());
                }
                Ok(values.clone())
            }
            OcReferenceList::Named(name) => {
                let values = self.validate_oc_array(name, context, unique, nonempty)?;
                targets.insert(name.clone());
                for value in &values {
                    targets.insert(value.clone());
                }
                Ok(values)
            }
        }
    }

    fn check_oc_members(
        values: &[ObjectName],
        members: &BTreeSet<ObjectName>,
        context: &str,
    ) -> Result<(), String> {
        for name in values {
            if !members.contains(name) {
                return Err(format!(
                    "{context} references OCG {name} not listed in /OCGs"
                ));
            }
        }
        Ok(())
    }

    fn validate_oc_order(
        &self,
        entries: &[OcOrderEntry],
        context: &str,
        members: &BTreeSet<ObjectName>,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        for entry in entries {
            match entry {
                OcOrderEntry::Group(name) => {
                    self.validate_ocg_reference(name, &format!("{context} OCG reference"))?;
                    if !members.contains(name) {
                        return Err(format!(
                            "{context} references OCG {name} not listed in /OCGs"
                        ));
                    }
                    targets.insert(name.clone());
                }
                OcOrderEntry::Array(nested) => {
                    self.validate_oc_order(nested, context, members, targets)?;
                }
            }
        }
        Ok(())
    }

    fn validate_oc_configuration(
        &self,
        configuration: &super::oc::OcConfiguration,
        context: &str,
        members: &BTreeSet<ObjectName>,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        for (key, list) in [
            ("/ON", configuration.on.as_ref()),
            ("/OFF", configuration.off.as_ref()),
            ("/Locked", configuration.locked.as_ref()),
        ] {
            if let Some(list) = list {
                let field = format!("{context} {key}");
                let values =
                    self.validate_oc_reference_list(list, &field, false, false, targets)?;
                Self::check_oc_members(&values, members, &field)?;
            }
        }
        if let Some(order) = &configuration.order {
            let context = format!("{context} /Order");
            match order {
                OcOrderList::Direct(entries) => {
                    self.validate_oc_order(entries, &context, members, targets)?;
                }
                OcOrderList::Named(name) => {
                    let values = self.validate_oc_array(name, &context, false, false)?;
                    targets.insert(name.clone());
                    for value in &values {
                        self.validate_ocg_reference(value, &format!("{context} OCG reference"))?;
                        targets.insert(value.clone());
                    }
                    Self::check_oc_members(&values, members, &context)?;
                }
            }
        }
        if let Some(groups) = &configuration.rb_groups {
            let context = format!("{context} /RBGroups");
            let OcRadioGroups::Direct(groups) = groups;
            for group in groups {
                match group {
                    OcRadioGroup::Direct(values) => {
                        let mut seen = BTreeSet::new();
                        for name in values {
                            self.validate_ocg_reference(name, &format!("{context} OCG reference"))?;
                            if !seen.insert(name.clone()) {
                                return Err(format!(
                                    "{context} group repeats OCG reference {name}"
                                ));
                            }
                            targets.insert(name.clone());
                        }
                        Self::check_oc_members(values, members, &context)?;
                    }
                    OcRadioGroup::Named(name) => {
                        let values = self.validate_oc_array(name, &context, true, true)?;
                        targets.insert(name.clone());
                        for value in &values {
                            targets.insert(value.clone());
                        }
                        Self::check_oc_members(&values, members, &context)?;
                    }
                }
            }
        }
        if let Some(usage) = &configuration.usage {
            let context = format!("{context} /AS");
            for application in usage {
                let field = format!("{context} /OCGs");
                let values = self.validate_oc_reference_list(
                    &application.groups,
                    &field,
                    true,
                    false,
                    targets,
                )?;
                Self::check_oc_members(&values, members, &field)?;
            }
        }
        Ok(())
    }

    fn validate_oc_configuration_source(
        &self,
        source: &OcConfigurationSource,
        context: &str,
        members: &BTreeSet<ObjectName>,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        match source {
            OcConfigurationSource::Direct(configuration) => {
                self.validate_oc_configuration(configuration, context, members, targets)
            }
            OcConfigurationSource::Named(name) => {
                match self.object(name) {
                    Ok(StructureObject::OcConfiguration(configuration)) => {
                        self.validate_oc_configuration(
                            configuration,
                            &format!("{context} reference {name}"),
                            members,
                            targets,
                        )?;
                    }
                    Ok(StructureObject::RoleMap(map)) if map.0.is_empty() => {}
                    Ok(_) => {
                        return Err(format!(
                            "{context} reference {name} must be a configuration dictionary"
                        ));
                    }
                    Err(error) => {
                        return Err(format!("{context} reference {name}: {error}"));
                    }
                }
                targets.insert(name.clone());
                Ok(())
            }
        }
    }

    fn validate_oc_properties(
        &self,
        properties: &OcProperties,
        context: &str,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        let members = self
            .validate_oc_reference_list(
                &properties.groups,
                &format!("{context} /OCGs"),
                true,
                false,
                targets,
            )?
            .into_iter()
            .collect::<BTreeSet<_>>();
        self.validate_oc_configuration_source(
            &properties.default_config,
            &format!("{context} /D"),
            &members,
            targets,
        )?;
        if let Some(configs) = &properties.configs {
            for (index, configuration) in configs.iter().enumerate() {
                self.validate_oc_configuration_source(
                    configuration,
                    &format!("{context} /Configs[{index}]"),
                    &members,
                    targets,
                )?;
            }
        }
        Ok(())
    }

    fn validate_ocm_visibility(
        &self,
        expression: &OcmVisibility,
        context: &str,
        targets: &mut BTreeSet<ObjectName>,
    ) -> Result<(), String> {
        match expression {
            OcmVisibility::Group(name) => {
                self.validate_ocg_reference(name, &format!("{context} OCG reference"))?;
                targets.insert(name.clone());
            }
            OcmVisibility::Dictionary(group) => {
                self.validate_inline_ocg(group, context)?;
            }
            OcmVisibility::Not(inner) => {
                self.validate_ocm_visibility(inner, context, targets)?;
            }
            OcmVisibility::And(entries) | OcmVisibility::Or(entries) => {
                for entry in entries {
                    self.validate_ocm_visibility(entry, context, targets)?;
                }
            }
        }
        Ok(())
    }

    fn validate_inline_ocg(&self, group: &OcgDictionary, context: &str) -> Result<(), String> {
        if group.name.is_empty() {
            return Err(format!("{context} OCG /Name requires a non-empty string"));
        }
        Ok(())
    }

    fn validate_ocm_dictionary(
        &self,
        membership: &OcmDictionary,
        context: &str,
        targets: &mut BTreeSet<ObjectName>,
        requires_v16: &mut bool,
    ) -> Result<(), String> {
        if let Some(groups) = &membership.groups {
            let context = format!("{context} /OCGs");
            match groups {
                OcmGroups::Direct(values) => {
                    for group in values {
                        match group {
                            OcmGroup::Reference(name) => {
                                self.validate_ocg_reference(
                                    name,
                                    &format!("{context} OCG reference"),
                                )?;
                                targets.insert(name.clone());
                            }
                            OcmGroup::Dictionary(group) => {
                                self.validate_inline_ocg(group, &context)?;
                            }
                        }
                    }
                }
                OcmGroups::Dictionary(group) => {
                    self.validate_inline_ocg(group, &context)?;
                }
                OcmGroups::Named(name) => match self.named_object(name) {
                    Ok(NamedObject::Dictionary(Some(StructureObject::Ocg { .. }))) => {
                        targets.insert(name.clone());
                    }
                    Ok(NamedObject::Array(_)) => {
                        let values = self.validate_oc_array(name, &context, false, false)?;
                        targets.insert(name.clone());
                        for value in values {
                            targets.insert(value);
                        }
                    }
                    Ok(_) => {
                        return Err(format!(
                            "{context} reference {name} must be an OCG dictionary or OCG array"
                        ));
                    }
                    Err(error) => {
                        return Err(format!("{context} reference {name}: {error}"));
                    }
                },
            }
        }
        if let Some(visibility) = &membership.visibility {
            *requires_v16 = true;
            self.validate_ocm_visibility(visibility, &format!("{context} /VE"), targets)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish(
        self,
        pdf: &mut Pdf,
        pages: &[(u32, u32)],
        next: &mut u32,
        catalog: &mut Vec<u8>,
        structure_target: Option<&ObjectName>,
        outline_targets: &BTreeSet<ObjectName>,
        action_targets: &BTreeSet<ObjectName>,
        named_ocgs: &BTreeSet<ObjectName>,
        named_content_properties: &BTreeSet<ObjectName>,
        inline_content_properties: &[&InlineOcProperty],
        named_url_files: &BTreeSet<ObjectName>,
        named_form_fields: &BTreeSet<ObjectName>,
        named_actions: &BTreeSet<ObjectName>,
        named_beads: &BTreeSet<ObjectName>,
        named_form_streams: &BTreeSet<ObjectName>,
    ) -> Result<PreparedStructure, String> {
        let mut named_ocgs = named_ocgs.clone();
        let mut named_url_files = named_url_files.clone();
        let mut named_form_fields = named_form_fields.clone();
        let mut named_beads = named_beads.clone();
        let mut action_targets = action_targets.clone();
        let roots: Vec<ObjectName> = named_actions.iter().cloned().collect();
        let mut reachable_actions = BTreeSet::new();
        let mut action_stack = Vec::new();
        for name in &roots {
            self.visit_action_object(
                name,
                0,
                &mut action_stack,
                &mut reachable_actions,
                &mut named_ocgs,
                &mut named_url_files,
                &mut named_form_fields,
                &mut action_targets,
                &mut named_beads,
            )?;
        }
        let named_actions = reachable_actions;
        let mut reachable_beads = BTreeSet::new();
        let mut bead_stack: Vec<ObjectName> = named_beads.into_iter().collect();
        while let Some(name) = bead_stack.pop() {
            if !reachable_beads.insert(name.clone()) {
                continue;
            }
            let (previous, next, thread) = match self.object(&name) {
                Ok(StructureObject::Bead(bead)) => {
                    if bead.page >= pages.len() {
                        return Err(format!(
                            "pdfmark /Bead {name} /P page {} has no shipped page",
                            bead.page + 1
                        ));
                    }
                    (
                        bead.previous.clone(),
                        bead.next.clone(),
                        bead.thread.clone(),
                    )
                }
                Ok(_) => {
                    return Err(format!(
                        "pdfmark /Thread action /B bead reference {name} must be a /Type /Bead dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "pdfmark /Thread action /B bead reference {name}: {error}"
                    ));
                }
            };
            for (field, target) in [("V", previous), ("N", next)] {
                match self.object(&target) {
                    Ok(StructureObject::Bead(_)) => bead_stack.push(target),
                    Ok(_) => {
                        return Err(format!(
                            "pdfmark /Bead {name} /{field} reference {target} must be a /Type /Bead dictionary"
                        ));
                    }
                    Err(error) => {
                        return Err(format!(
                            "pdfmark /Bead {name} /{field} reference {target}: {error}"
                        ));
                    }
                }
            }
            if let Some(thread) = thread
                && !self.indices.contains_key(&thread)
            {
                return Err(format!(
                    "pdfmark /Bead {name} /T reference {thread}: undefined pdfmark structure object {thread}"
                ));
            }
        }
        if let Some(name) = &self.metadata {
            let NamedObject::Stream(stream) = self.named_object(name)? else {
                return Err("catalog /Metadata must reference a /stream object".into());
            };
            let StreamObject::Metadata(data) = stream else {
                return Err(format!(
                    "catalog /Metadata stream {name} requires /Type /Metadata and /Subtype /XML"
                ));
            };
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
        let mut associated = self.associated_objects()?;
        self.validate_page_labels(pages.len(), &mut associated)?;
        self.validate_named_action_objects(
            &named_ocgs,
            &named_url_files,
            &named_form_fields,
            &named_actions,
        )?;
        let mut extra_targets = BTreeSet::new();
        let mut oc_requires_v16 = false;
        for property in inline_content_properties {
            match property {
                InlineOcProperty::Group(group) => {
                    self.validate_inline_ocg(group, "pdfmark /BDC /OC")?;
                }
                InlineOcProperty::Membership(membership) => {
                    self.validate_ocm_dictionary(
                        membership,
                        "pdfmark /BDC /OC OCMD",
                        &mut extra_targets,
                        &mut oc_requires_v16,
                    )?;
                }
            }
        }
        for name in named_content_properties {
            match self.object(name) {
                Ok(StructureObject::Ocg { .. }) => {
                    extra_targets.insert(name.clone());
                }
                Ok(StructureObject::Ocmd(membership)) => {
                    self.validate_ocm_dictionary(
                        membership,
                        &format!("pdfmark /OCMD {name}"),
                        &mut extra_targets,
                        &mut oc_requires_v16,
                    )?;
                    extra_targets.insert(name.clone());
                }
                Ok(_) => {
                    return Err(format!(
                        "pdfmark /OC marked-content property reference {name} must be a /Type /OCG or /Type /OCMD dictionary"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "pdfmark /OC marked-content property reference {name}: {error}"
                    ));
                }
            }
        }
        if oc_requires_v16 {
            pdf.require_version(PdfVersion::V1_6, "pdfmark /OCMD /VE")?;
        }
        if self.bodies.iter().any(|body| {
            matches!(
                body,
                NamedObject::Dictionary(Some(StructureObject::Ocg { usage: Some(_), .. }))
            )
        }) {
            pdf.require_version(PdfVersion::V1_5, "pdfmark /OCG /Usage")?;
        }
        if let Some(source) = &self.oc_properties {
            match source {
                OcPropertiesSource::Direct(properties) => {
                    self.validate_oc_properties(
                        properties,
                        "pdfmark /OCProperties",
                        &mut extra_targets,
                    )?;
                }
                OcPropertiesSource::Named(name) => {
                    match self.object(name) {
                        Ok(StructureObject::OcProperties(properties)) => {
                            self.validate_oc_properties(
                                properties,
                                &format!("pdfmark /OCProperties {name}"),
                                &mut extra_targets,
                            )?;
                        }
                        Ok(_) => {
                            return Err(format!(
                                "pdfmark /OCProperties reference {name} must be an OCProperties dictionary"
                            ));
                        }
                        Err(error) => {
                            return Err(format!("pdfmark /OCProperties reference {name}: {error}"));
                        }
                    }
                    extra_targets.insert(name.clone());
                }
            }
        }
        self.validate_postscript_forms(pages.len(), named_form_streams, &mut extra_targets)?;
        if let Some(root) = &self.root {
            pdf.require_version(
                self.validate(
                    root,
                    pages.len(),
                    associated,
                    structure_target,
                    outline_targets,
                    &action_targets,
                    &named_ocgs,
                    &named_url_files,
                    &named_form_fields,
                    &named_actions,
                    &reachable_beads,
                    &extra_targets,
                )?,
                "pdfmark structure",
            )?;
            if let Some(page) = (0..pages.len())
                .find(|page| self.coverage.get(page).is_some_and(|c| c.overlapping_paint))
            {
                return Err(format!(
                    "unsupported paint inside a nested /Artifact or MCID within a linked MCID on page {}",
                    page + 1
                ));
            }
        } else {
            if structure_target.is_some() {
                return Err("pdfmark /OpenAction /SD requires a catalog /StructTreeRoot".into());
            }
            if !outline_targets.is_empty() {
                return Err("pdfmark /OUT /SE requires a catalog /StructTreeRoot".into());
            }
            if !action_targets.is_empty() {
                return Err("pdfmark action /SD requires a catalog /StructTreeRoot".into());
            }
            if !self.page_parents.is_empty() {
                return Err("linked pdfmark structure requires a catalog /StructTreeRoot".into());
            }
            for (name, index) in &self.indices {
                if Some(name) != self.metadata.as_ref()
                    && Some(name) != self.mark_info.as_ref()
                    && !associated.contains(name)
                    && !named_ocgs.contains(name)
                    && !named_url_files.contains(name)
                    && !named_form_fields.contains(name)
                    && !named_actions.contains(name)
                    && !reachable_beads.contains(name)
                    && !extra_targets.contains(name)
                {
                    return Err(match self.bodies[*index] {
                        NamedObject::Stream(StreamObject::Embedded { .. })
                        | NamedObject::Dictionary(Some(StructureObject::FileSpec(_))) => {
                            format!("pdfmark attachment {name} is unreachable from catalog /AF")
                        }
                        NamedObject::Stream(StreamObject::Form { .. }) => {
                            format!(
                                "pdfmark form XObject stream {name} is unreachable from widget /AP appearances"
                            )
                        }
                        NamedObject::Stream(_) => {
                            format!("pdfmark stream {name} is unreachable from catalog /Metadata")
                        }
                        NamedObject::Dictionary(Some(StructureObject::FormField(_))) => {
                            format!("pdfmark form field {name} is unreachable from form actions")
                        }
                        NamedObject::Dictionary(Some(StructureObject::Action(_))) => {
                            format!("pdfmark action object {name} is unreachable from actions")
                        }
                        NamedObject::Dictionary(Some(StructureObject::OcProperties(_))) => format!(
                            "pdfmark OCProperties object {name} is unreachable from catalog /OCProperties"
                        ),
                        NamedObject::Dictionary(Some(StructureObject::OcConfiguration(_))) => {
                            format!(
                                "pdfmark OC configuration object {name} is unreachable from catalog /OCProperties /D or /Configs"
                            )
                        }
                        NamedObject::Dictionary(Some(StructureObject::Ocmd(_))) => {
                            format!(
                                "pdfmark OCMD object {name} is unreachable from /OC marked content"
                            )
                        }
                        NamedObject::Dictionary(Some(StructureObject::AcroForm(_))) => format!(
                            "pdfmark AcroForm object {name} is unreachable from catalog /AcroForm"
                        ),
                        NamedObject::Dictionary(Some(StructureObject::Font(_))) => {
                            format!("pdfmark font object {name} is unreachable from form resources")
                        }
                        NamedObject::Dictionary(Some(StructureObject::Bead(_))) => {
                            format!(
                                "pdfmark bead object {name} is unreachable from /Thread /B actions"
                            )
                        }
                        NamedObject::Dictionary(_) | NamedObject::Array(_) => {
                            "linked pdfmark structure requires a catalog /StructTreeRoot".into()
                        }
                        NamedObject::Annotation { widget: true, .. } => format!(
                            "pdfmark widget annotation {name} is unreachable from catalog /AcroForm"
                        ),
                        NamedObject::Annotation { widget: false, .. } => format!(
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
        let structure_target_id;
        let named_target_ids;
        {
            let id = |name: &ObjectName| ids[self.indices[name]];
            structure_target_id = structure_target.map(&id);
            let mut target_names = outline_targets.clone();
            target_names.extend(action_targets.iter().cloned());
            target_names.extend(named_ocgs.iter().cloned());
            target_names.extend(named_url_files.iter().cloned());
            target_names.extend(named_form_fields.iter().cloned());
            target_names.extend(named_actions.iter().cloned());
            target_names.extend(reachable_beads.iter().cloned());
            target_names.extend(extra_targets.iter().cloned());
            named_target_ids = target_names
                .iter()
                .map(|name| (name.clone(), id(name)))
                .collect();
            if let Some(root) = &self.root {
                put!(catalog, " /StructTreeRoot {} 0 R", id(root));
            }
            if let Some(name) = &self.mark_info {
                put!(catalog, " /MarkInfo {} 0 R", id(name));
            }
            if let Some(name) = &self.metadata {
                put!(catalog, " /Metadata {} 0 R", id(name));
            }
            if let Some(name) = &self.associated_files {
                pdf.require_version(PdfVersion::V2_0, "the associated files entry")?;
                put!(catalog, " /AF {} 0 R", id(name));
            }
            if let Some(labels) = self.page_labels.as_deref() {
                catalog.extend_from_slice(b" /PageLabels ");
                match labels {
                    DirectOrNamed::Direct(node) => {
                        node.write(catalog, id);
                        catalog.extend_from_slice(b" >>");
                    }
                    DirectOrNamed::Named(name) => put!(catalog, "{} 0 R", id(name)),
                }
            }
            if let Some(source) = &self.oc_properties {
                pdf.require_version(PdfVersion::V1_5, "pdfmark /OCProperties")?;
                catalog.extend_from_slice(b" /OCProperties ");
                match source {
                    OcPropertiesSource::Direct(properties) => {
                        properties.write(catalog, &id)?;
                    }
                    OcPropertiesSource::Named(name) => {
                        put!(catalog, "{} 0 R", id(name));
                    }
                }
            }
            if let Some(source) = &self.acro_form {
                catalog.extend_from_slice(b" /AcroForm ");
                match source {
                    forms::PostScriptAcroFormSource::Direct(form) => {
                        forms::write_acro_form_body(catalog, form, &id);
                    }
                    forms::PostScriptAcroFormSource::Named(name) => {
                        put!(catalog, "{} 0 R", id(name));
                    }
                }
            }
        }
        Ok(PreparedStructure {
            finish: StructureFinish {
                structure_target: structure_target_id,
                named_targets: named_target_ids,
            },
            bodies: self.bodies,
            indices: self.indices,
            ids,
        })
    }
}
