//! pdfTeX numbers belong to the source job. Only typed indirect references
//! address this namespace. Streams, strings and names are never searched.
use crate::pdfmark::{PdfMark, SourcePdfMarks, structure::StructureMark};
use crate::source::allocate_id;
use crate::source_images::PageImages;
use crate::{Pdf, pdf_name_bytes};
use latech_core::pdf_catalog::{CatalogKey, GoToSourceDestination, OpenAction, PdfCatalog};
use latech_core::pdf_objects::{LiteralResource, PdfEntries, PdfObject};
use latech_core::{
    CompileError, Origin, PdfAction, PdfActionStep, PdfActionStructureDestination,
    PdfAnnotationAction, PdfLinkSubtype, PdfLinkTarget, PdfObjectCompression, PdfRemoteDestination,
    PdfRemoteFile, PdfThreadDestination, ShippedForm, ShippedItem, ShippedPage, ShippedPdfMark,
    ShippedPdfObject, SourceImage, TexEngine,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct SourceObjects {
    bodies: Vec<ShippedPdfObject>,
    links: BTreeSet<u32>,
    annotations: BTreeSet<u32>,
    annotation_parents: BTreeMap<u32, Option<u32>>,
    page_refs: BTreeMap<u32, usize>,
    pub graphics: BTreeMap<u32, SourceImage>,
    pub font_attributes: BTreeMap<u16, PdfEntries>,
    pub included_chars: BTreeMap<u16, (i64, BTreeSet<char>)>,
    pdftex_compatibility: bool,
}

impl SourceObjects {
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
            && self.links.is_empty()
            && self.annotations.is_empty()
            && self.annotation_parents.is_empty()
            && self.page_refs.is_empty()
            && self.graphics.is_empty()
            && self.font_attributes.is_empty()
            && self.included_chars.is_empty()
    }

    pub fn first_object_origin(&self) -> Option<Origin> {
        self.bodies
            .first()
            .map(|object| object.origin)
            .or_else(|| self.font_attributes.values().find_map(PdfEntries::origin))
    }

    pub fn take(
        engine: &mut TexEngine<'_>,
        catalog: Option<&PdfCatalog>,
        pages_attr: Option<&PdfEntries>,
    ) -> Result<Self, CompileError> {
        let bodies = engine.take_pdf_objects();
        let font_attributes = engine.take_pdf_font_attributes();
        let included_chars = engine.take_pdf_included_chars();
        let map = engine.source_map();
        let page_refs = engine
            .shipped_pdf_page_references()
            .collect::<BTreeMap<_, _>>();
        let mut defined = page_refs.keys().copied().collect::<BTreeSet<_>>();
        for object in &bodies {
            if object.id == 0 || !defined.insert(object.id) {
                return Err(map.error(
                    object.origin,
                    format!("invalid or duplicate PDF object {}", object.id),
                ));
            }
        }
        let mut graphics = BTreeMap::new();
        let mut available = None;
        let mut shipped_links = None;
        let mut links = BTreeSet::new();
        let mut reference = |id, origin| -> Result<(), CompileError> {
            if defined.insert(id) {
                let image = available
                    .get_or_insert_with(|| {
                        engine.shipped_pdf_graphics().collect::<BTreeMap<_, _>>()
                    })
                    .remove(&id);
                if let Some(image) = image {
                    graphics.insert(id, image);
                } else {
                    let shipped = shipped_links.get_or_insert_with(|| {
                        engine
                            .shipped_pages()
                            .iter()
                            .flat_map(ShippedPage::pdf_marks)
                            .filter_map(|mark| match mark {
                                ShippedPdfMark::Link { link, .. } => Some(link.source_id),
                                ShippedPdfMark::Annotation { annotation, .. } => {
                                    Some(annotation.source_id)
                                }
                                _ => None,
                            })
                            .collect::<BTreeSet<_>>()
                    });
                    if !shipped.contains(&id) {
                        return Err(map.error(origin, unknown_reference(id)));
                    }
                    links.insert(id);
                }
            }
            Ok(())
        };
        for object in &bodies {
            for id in object.body.references() {
                reference(id, object.origin)?;
            }
        }
        let mut streams = None;
        for entries in font_attributes.values() {
            let origin = entries.origin().unwrap_or_else(|| map.main_origin());
            for key in entries.keys() {
                if matches!(
                    key,
                    b"Type"
                        | b"Subtype"
                        | b"BaseFont"
                        | b"FirstChar"
                        | b"LastChar"
                        | b"Widths"
                        | b"FontDescriptor"
                        | b"Encoding"
                ) {
                    return Err(map.error(origin, conflict(key)));
                }
            }
            for id in entries.references() {
                reference(id, origin)?;
            }
            if entries.contains(b"ToUnicode") {
                let streams = streams.get_or_insert_with(|| {
                    bodies
                        .iter()
                        .filter(|object| object.body.is_stream())
                        .map(|object| object.id)
                        .collect::<BTreeSet<_>>()
                });
                if !entries
                    .indirect_reference(b"ToUnicode")
                    .is_some_and(|id| streams.contains(&id))
                {
                    return Err(map.error(
                        origin,
                        r"\pdffontattr /ToUnicode must reference a PDF stream object",
                    ));
                }
            }
        }
        let mut collect = |entries: Dictionaries<'_>| -> Result<(), CompileError> {
            entries
                .check_attributes()
                .map_err(|error| map.error(entries.origin_for(entries.attributes), error))?;
            for dictionary in [entries.resources, entries.attributes]
                .into_iter()
                .flatten()
            {
                for id in dictionary.references() {
                    reference(id, entries.origin_for(Some(dictionary)))?;
                }
            }
            Ok(())
        };
        for page in engine.shipped_pages() {
            collect(Dictionaries::page(page))?;
        }
        for (_, graphic) in engine.shipped_pdf_graphics() {
            if let SourceImage::Form(form) = graphic {
                collect(Dictionaries::form(&form))?;
            }
        }
        if let Some(entries) = pages_attr {
            let origin = entries.origin().unwrap_or_else(|| map.main_origin());
            for key in entries.keys() {
                if matches!(key, b"Type" | b"Count" | b"Kids" | b"Parent") {
                    return Err(map.error(origin, conflict(key)));
                }
            }
            for id in entries.references() {
                reference(id, origin)?;
            }
        }
        let mut register_annotation_reference = |id: u32| {
            if defined.contains(&id) {
                return;
            }
            if let Some(image) = available
                .get_or_insert_with(|| engine.shipped_pdf_graphics().collect::<BTreeMap<_, _>>())
                .remove(&id)
            {
                graphics.insert(id, image);
                return;
            }
            let shipped = shipped_links.get_or_insert_with(|| {
                engine
                    .shipped_pages()
                    .iter()
                    .flat_map(ShippedPage::pdf_marks)
                    .filter_map(|mark| match mark {
                        ShippedPdfMark::Link { link, .. } => Some(link.source_id),
                        ShippedPdfMark::Annotation { annotation, .. } => Some(annotation.source_id),
                        _ => None,
                    })
                    .collect::<BTreeSet<_>>()
            });
            if shipped.contains(&id) {
                links.insert(id);
            }
        };
        let mut annotations = BTreeSet::new();
        let mut annotation_parents = BTreeMap::new();
        for page in engine.shipped_pages() {
            for mark in page.pdf_marks() {
                match mark {
                    ShippedPdfMark::Annotation { annotation, .. } => {
                        annotations.insert(annotation.source_id);
                        annotation_parents.insert(
                            annotation.source_id,
                            annotation.entries.indirect_reference(b"Parent"),
                        );
                        for id in annotation.entries.references() {
                            register_annotation_reference(id);
                        }
                        let mut action_refs = Vec::new();
                        for action in &annotation.actions {
                            annotation_action_references(action, &mut action_refs);
                        }
                        for entry in &annotation.additional_actions {
                            annotation_action_references(&entry.action, &mut action_refs);
                        }
                        for id in action_refs {
                            register_annotation_reference(id);
                        }
                    }
                    ShippedPdfMark::Link { link, .. } => {
                        if link.subtype == PdfLinkSubtype::Widget {
                            annotations.insert(link.source_id);
                            annotation_parents.insert(
                                link.source_id,
                                link.entries
                                    .as_ref()
                                    .and_then(|entries| entries.indirect_reference(b"Parent")),
                            );
                        }
                        if let Some(entries) = &link.entries {
                            for id in entries.references() {
                                register_annotation_reference(id);
                            }
                        }
                        let mut action_refs = Vec::new();
                        target_references(&link.target, &mut action_refs);
                        if let Some(structure) = &link.action_structure {
                            action_structure_references(structure, &mut action_refs);
                        }
                        for step in &link.action_next {
                            action_step_references(step, &mut action_refs);
                        }
                        for entry in &link.additional_actions {
                            annotation_action_references(&entry.action, &mut action_refs);
                        }
                        for id in action_refs {
                            register_annotation_reference(id);
                        }
                    }
                    ShippedPdfMark::Thread { bead, .. } => {
                        if let Some(entries) = &bead.attributes {
                            for id in entries.references() {
                                register_annotation_reference(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(catalog) = catalog {
            for id in catalog.annotation_references() {
                register_annotation_reference(id);
            }
            let mut references = Vec::new();
            match catalog.open_action.as_ref() {
                Some(OpenAction::PageSource { source, .. }) => references.push(*source),
                Some(OpenAction::GoToSource {
                    destination,
                    structure,
                    next,
                    ..
                }) => {
                    match destination {
                        GoToSourceDestination::PageSource { source, .. } => {
                            references.push(*source)
                        }
                        GoToSourceDestination::Object(source) => references.push(*source),
                        GoToSourceDestination::Named(_) | GoToSourceDestination::Numeric(_) => {}
                    }
                    if let Some(structure) = structure {
                        action_structure_references(structure, &mut references);
                    }
                    for step in next {
                        action_step_references(step, &mut references);
                    }
                }
                Some(OpenAction::Action { action, .. }) => {
                    action_references(action, &mut references);
                }
                Some(
                    OpenAction::Page { .. }
                    | OpenAction::Named(_)
                    | OpenAction::Numeric(_)
                    | OpenAction::ActionObject(_),
                )
                | None => {}
            }
            for id in references {
                register_annotation_reference(id);
            }
        }
        Ok(Self {
            bodies,
            links,
            annotations,
            annotation_parents,
            page_refs,
            graphics,
            font_attributes,
            included_chars,
            pdftex_compatibility: engine.pdftex_compatibility_enabled(),
        })
    }

    pub(super) fn pdftex_compatibility(&self) -> bool {
        self.pdftex_compatibility
    }

    pub fn allocate(
        &self,
        next: &mut u32,
        page_objects: &[(u32, u32)],
        graphic_id: impl Fn(&SourceImage) -> Result<u32, String>,
    ) -> Result<NumberedObjects<'_>, String> {
        let mut ids = BTreeMap::new();
        for (&source, &index) in &self.page_refs {
            let &(page_id, _) = page_objects
                .get(index)
                .ok_or("missing referenced PDF page")?;
            ids.insert(source, page_id);
        }
        let mut mask_groups = BTreeMap::new();
        let mut mask_members = BTreeSet::new();
        for (&source, image) in &self.graphics {
            ids.insert(source, graphic_id(image)?);
            if let SourceImage::Form(form) = image
                && let Some(attributes) = &form.pdf_attributes
                && attributes.contains(b"Group")
            {
                mask_groups.insert(source, attributes);
                collect_mask_members(form, &mut mask_members);
            }
        }
        for object in &self.bodies {
            ids.insert(object.id, allocate_id(next)?);
        }
        let mut reserved_links = BTreeMap::new();
        for &source in &self.links {
            let id = allocate_id(next)?;
            ids.insert(source, id);
            reserved_links.insert(source, id);
        }
        Ok(NumberedObjects {
            ids,
            reserved_links,
            bodies: &self.bodies,
            mask_groups,
            mask_members,
            by_id: self
                .bodies
                .iter()
                .map(|object| (object.id, &object.body))
                .collect(),
            page_sources: self.page_refs.clone(),
            annotations: &self.annotations,
            annotation_parents: &self.annotation_parents,
        })
    }
}

fn unknown_reference(id: u32) -> String {
    format!("PDF reference {id} 0 R has no emitted source object")
}

fn annotation_action_references(action: &PdfAnnotationAction, out: &mut Vec<u32>) {
    match action {
        PdfAnnotationAction::Direct(action) => action_references(action, out),
        PdfAnnotationAction::Object(source) => out.push(*source),
    }
}

fn target_references(target: &PdfLinkTarget, out: &mut Vec<u32>) {
    match target {
        PdfLinkTarget::NoAction
        | PdfLinkTarget::GoTo(_)
        | PdfLinkTarget::GoToNumber(_)
        | PdfLinkTarget::GoToPage(_) => {}
        PdfLinkTarget::GoToSourcePage { source, .. } => out.push(*source),
        PdfLinkTarget::GoToDestinationObject(source) => out.push(*source),
        PdfLinkTarget::GoToRemote(remote) => {
            if let PdfRemoteFile::Object(source) = &remote.file {
                out.push(*source);
            }
            if let PdfRemoteDestination::Object(source) = &remote.destination {
                out.push(*source);
            }
        }
        PdfLinkTarget::ActionObject(source) => out.push(*source),
        PdfLinkTarget::Uri(_) | PdfLinkTarget::Viewer(_) => {}
        PdfLinkTarget::Launch(launch) => {
            if let PdfRemoteFile::Object(source) = &launch.file {
                out.push(*source);
            }
        }
        PdfLinkTarget::JavaScript(action) => {
            if let latech_core::PdfJavaScriptSource::Object(source) = &action.script {
                out.push(*source);
            }
        }
        PdfLinkTarget::SetOcgState(action) => {
            for change in &action.changes {
                out.extend(change.groups.iter().copied());
            }
        }
        PdfLinkTarget::ResetForm(action) => out.extend(action.fields.iter().copied()),
        PdfLinkTarget::SubmitForm(action) => {
            if let latech_core::PdfSubmitFormFile::Object(source) = &action.file {
                out.push(*source);
            }
            out.extend(action.fields.iter().copied());
        }
        PdfLinkTarget::Thread(action) => {
            if let Some(PdfRemoteFile::Object(source)) = &action.file {
                out.push(*source);
            }
            if let PdfThreadDestination::Object(source) = &action.destination {
                out.push(*source);
            }
            if let Some(source) = action.bead {
                out.push(source);
            }
        }
    }
}

fn action_structure_references(structure: &PdfActionStructureDestination, out: &mut Vec<u32>) {
    match structure {
        PdfActionStructureDestination::Inline { source, .. } => out.push(*source),
        PdfActionStructureDestination::Object(source) => out.push(*source),
    }
}

fn action_step_references(step: &PdfActionStep, out: &mut Vec<u32>) {
    match step {
        PdfActionStep::Inline(action) => action_references(action, out),
        PdfActionStep::Object(source) => out.push(*source),
    }
}

fn action_references(action: &PdfAction, out: &mut Vec<u32>) {
    target_references(&action.target, out);
    if let Some(structure) = &action.structure {
        action_structure_references(structure, out);
    }
    for step in &action.next {
        action_step_references(step, out);
    }
}

// PGF shares resource dictionaries between a page and its mask. Follow only
// actual form placements, whose depth was bounded when the forms shipped.
fn collect_mask_members(form: &ShippedForm, members: &mut BTreeSet<*const ShippedForm>) {
    if !members.insert(std::ptr::from_ref(form)) {
        return;
    }
    for item in form.items() {
        if let ShippedItem::Image {
            image: SourceImage::Form(child),
            ..
        } = item
        {
            collect_mask_members(child, members);
        }
    }
}

pub(super) struct NumberedObjects<'a> {
    ids: BTreeMap<u32, u32>,
    pub reserved_links: BTreeMap<u32, u32>,
    bodies: &'a [ShippedPdfObject],
    mask_groups: BTreeMap<u32, &'a PdfEntries>,
    mask_members: BTreeSet<*const ShippedForm>,
    by_id: BTreeMap<u32, &'a PdfObject>,
    page_sources: BTreeMap<u32, usize>,
    annotations: &'a BTreeSet<u32>,
    annotation_parents: &'a BTreeMap<u32, Option<u32>>,
}

impl NumberedObjects<'_> {
    pub fn check_literal(
        &self,
        entries: &Dictionaries<'_>,
        resource: LiteralResource<'_>,
    ) -> Result<Option<latech_core::PdfVersion>, String> {
        let resources = entries.resources.ok_or("missing PDF literal resources")?;
        resources.check_literal_version(
            resource,
            |id| self.by_id.get(&id).copied(),
            |id| {
                // Allow at most one soft mask along any chain of form placements.
                if entries
                    .form
                    .is_some_and(|form| self.mask_members.contains(&std::ptr::from_ref(form)))
                {
                    return None;
                }
                self.mask_groups.get(&id).copied()
            },
        )
    }

    pub(super) fn catalog_links(
        &self,
        catalog: &PdfCatalog,
    ) -> Result<Vec<(CatalogKey, u32)>, String> {
        catalog
            .checked_links(|id| self.by_id.get(&id).copied())?
            .iter()
            .map(|&(key, source)| Ok((key, self.resolve(source)?)))
            .collect()
    }

    pub(super) fn resolve(&self, id: u32) -> Result<u32, String> {
        self.ids
            .get(&id)
            .copied()
            .ok_or_else(|| unknown_reference(id))
    }

    pub(super) fn is_annotation(&self, source: u32) -> bool {
        self.annotations.contains(&source)
    }

    pub(super) fn annotation_parent(&self, source: u32) -> Option<u32> {
        self.annotation_parents.get(&source).copied().flatten()
    }

    pub(super) fn page_index(&self, source: u32) -> Option<usize> {
        self.page_sources.get(&source).copied()
    }

    pub(super) fn source_object(
        &self,
        source: u32,
    ) -> Option<&latech_core::pdf_objects::PdfObject> {
        self.by_id.get(&source).copied()
    }

    pub(super) fn resolve_structure_element(&self, source: u32) -> Result<u32, String> {
        let Some(object) = self.by_id.get(&source) else {
            return Err(unknown_reference(source));
        };
        if !object.is_structure_element() {
            return Err(format!(
                "PDF reference {source} 0 R does not describe an emitted /StructElem"
            ));
        }
        self.resolve(source)
    }

    pub fn append(&self, out: &mut Vec<u8>, entries: Option<&PdfEntries>) -> Result<(), String> {
        if let Some(entries) = entries {
            out.extend_from_slice(&entries.encode(|id| self.resolve(id))?);
        }
        Ok(())
    }

    pub fn write(&self, pdf: &mut Pdf) -> Result<(), String> {
        for object in self.bodies {
            if let Some((version, feature)) = object.body.version_requirement() {
                pdf.require_version(version, feature)?;
            }
        }
        for object in self.bodies {
            let id = self.resolve(object.id)?;
            let mut body = object.body.encode(|reference| self.resolve(reference))?;
            body.push(b'\n');
            if object.body.is_stream() {
                // A stream object cannot itself be packed in an object stream.
                pdf.direct_object(id, &body);
            } else {
                pdf.write_object(id, &body, PdfObjectCompression::Native, object.compression);
            }
        }
        Ok(())
    }
}

pub(super) struct Dictionaries<'a> {
    origin: Origin,
    pub resources: Option<&'a PdfEntries>,
    pub attributes: Option<&'a PdfEntries>,
    form: Option<&'a ShippedForm>,
}

impl<'a> Dictionaries<'a> {
    pub fn origin_for(&self, dictionary: Option<&PdfEntries>) -> Origin {
        dictionary
            .and_then(PdfEntries::origin)
            .unwrap_or(self.origin)
    }

    pub fn page(page: &'a ShippedPage) -> Self {
        Self {
            origin: page.origin,
            resources: page.pdf_resources.as_ref(),
            attributes: page.pdf_attributes.as_ref(),
            form: None,
        }
    }

    pub fn form(form: &'a ShippedForm) -> Self {
        Self {
            origin: form.origin,
            resources: form.pdf_resources.as_ref(),
            attributes: form.pdf_attributes.as_ref(),
            form: Some(form),
        }
    }

    pub fn check_attributes(&self) -> Result<(), String> {
        if let Some(attributes) = self.attributes {
            for key in attributes.keys() {
                let generated = match key {
                    b"Type" | b"Resources" => true,
                    b"Parent" | b"MediaBox" | b"Contents" => self.form.is_none(),
                    b"Subtype" | b"FormType" | b"BBox" | b"Matrix" | b"Length" | b"Filter"
                    | b"DecodeParms" | b"F" | b"FFilter" | b"FDecodeParms" | b"DL" => {
                        self.form.is_some()
                    }
                    _ => false,
                };
                if generated {
                    return Err(conflict(key));
                }
            }
        }
        Ok(())
    }

    pub fn check_resources(&self, has_fonts: bool, images: &PageImages) -> Result<(), String> {
        if let Some(resources) = self.resources {
            if has_fonts && resources.contains(b"Font") {
                return Err(conflict(b"Font"));
            }
            if images.has_xobjects() && resources.contains(b"XObject") {
                return Err(conflict(b"XObject"));
            }
        }
        Ok(())
    }

    pub fn check_page_marks(
        &self,
        images: &PageImages,
        marks: &SourcePdfMarks,
    ) -> Result<(), String> {
        let Some(attributes) = self.attributes else {
            return Ok(());
        };
        if images.has_group() && attributes.contains(b"Group") {
            return Err(conflict(b"Group"));
        }
        for mark in &marks.marks {
            match mark {
                PdfMark::Link(_) | PdfMark::Annotation(_) if attributes.contains(b"Annots") => {
                    return Err(conflict(b"Annots"));
                }
                PdfMark::Structure(StructureMark::Page { tabs, .. }) => {
                    if attributes.contains(b"StructParents") {
                        return Err(conflict(b"StructParents"));
                    }
                    if *tabs && attributes.contains(b"Tabs") {
                        return Err(conflict(b"Tabs"));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn conflict(key: &[u8]) -> String {
    format!(
        "source PDF entry /{} conflicts with a generated dictionary entry",
        pdf_name_bytes(key)
    )
}
