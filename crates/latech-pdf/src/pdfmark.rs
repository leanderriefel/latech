//! Native PDF data shared by the bounded pdfmark operator and the source writer.

use crate::Pdf;
use crate::source::allocate_id;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
};

mod catalog;
pub(crate) mod date;
pub(crate) mod forms;
pub(crate) mod oc;
mod outline;
pub(crate) mod structure;
pub(crate) mod text;
mod threads;
pub(super) use catalog::{
    DocumentLanguage, GoToAction, GoToDestination, OpenAction, PageMode, StructureDestination,
    StructureTarget,
};
use forms::{PostScriptAcroFormSource, PostScriptAppearance};
use latech_core::{
    PdfAction, PdfActionStep, PdfActionStructureDestination, PdfAnnotation, PdfAnnotationAction,
    PdfAnnotationAdditionalAction, PdfDestinationKey, PdfJavaScriptAction, PdfJavaScriptSource,
    PdfLaunchTarget, PdfLinkSubtype, PdfLinkTarget, PdfPageDestination, PdfRemoteFile,
    PdfResetFormAction, PdfSetOcgStateAction, PdfSubmitFormAction, PdfSubmitFormFile,
    PdfThreadAction, PdfThreadBead, PdfThreadDestination, PdfThreadKey, PdfUriTarget,
    pdf_catalog::StartView,
    pdf_objects::{DestinationObject, PdfEntries, RemoteDestinationObject},
};
use oc::{InlineOcProperty, OcPropertiesSource, OcProperty};
use structure::{CatalogLinks, ObjectName, StructureMark, StructureTree};
use threads::{ThreadSlot, ThreadTable};

#[derive(Default)]
#[doc(hidden)]
pub struct SourcePdfMarks {
    pub(super) marks: Vec<PdfMark>,
    pub(super) coverage: PageContentCoverage,
    pub(super) document_uuid: Option<DeviceUuid>,
    pub(super) properties: BTreeMap<String, OcProperty>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceUuid(String);

impl DeviceUuid {
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if !(1..=39).contains(&bytes.len())
            || !bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err("unsupported setpagedevice UUID: expected 1..39 ASCII letters, digits, periods, underscores or hyphens".into());
        }
        Ok(Self(
            String::from_utf8(bytes.to_vec()).expect("validated ASCII UUID"),
        ))
    }

    fn write_xmp(
        &self,
        pdf: &mut Pdf,
        catalog: &mut Vec<u8>,
        next: &mut u32,
    ) -> Result<(), String> {
        let id = allocate_id(next)?;
        let packet = format!(
            concat!(
                "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
                "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
                "<rdf:Description rdf:about=\"\" xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\" ",
                "xmpMM:DocumentID=\"uuid:{}\"/>\n</rdf:RDF>\n</x:xmpmeta>\n"
            ),
            self.0
        );
        pdf.stream_with_entries(
            id,
            packet.as_bytes(),
            None,
            b" /Type /Metadata /Subtype /XML",
        );
        put!(catalog, " /Metadata {id} 0 R");
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum McidKind {
    Content,
    Artifact,
}

#[derive(Default)]
pub(super) struct PageContentCoverage {
    pub mcids: BTreeMap<u32, McidKind>,
    pub unowned_paint: bool,
    pub ambiguous_text: bool,
    pub overlapping_paint: bool,
}

impl PageContentCoverage {
    fn is_empty(&self) -> bool {
        self.mcids.is_empty()
            && !self.unowned_paint
            && !self.ambiguous_text
            && !self.overlapping_paint
    }
}

impl SourcePdfMarks {
    pub(super) fn is_empty(&self) -> bool {
        self.marks.is_empty()
            && self.coverage.is_empty()
            && self.document_uuid.is_none()
            && self.properties.is_empty()
    }
}

pub(super) enum PdfMark {
    Link(Box<Link>),
    Annotation(Annotation),
    PostScriptAnnotation(PostScriptAnnotation),
    ThreadBead {
        page_index: usize,
        rect: [f64; 4],
        bead: std::rc::Rc<PdfThreadBead>,
    },
    ArticleBead {
        page_index: usize,
        rect: [f64; 4],
        key: PdfThreadKey,
        metadata: Option<BTreeMap<String, ArticleInfoValue>>,
    },
    Destination(Vec<u8>, Destination),
    NumericDestination(u32, Destination),
    StructureDestination {
        key: PdfDestinationKey,
        target: StructureDestinationTarget,
        view: View,
    },
    Outline(Outline),
    Info(BTreeMap<&'static str, Vec<u8>>),
    DocumentView(DocumentView),
    Catalog(CatalogMark),
    Structure(StructureMark),
    PageProperties {
        id: u32,
        entries: BTreeMap<String, OcProperty>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StructureDestinationTarget {
    SourceObject(u32),
    Page(usize),
}

pub(super) struct Link {
    pub reserved_id: Option<u32>,
    pub rect: [f64; 4],
    pub subtype: PdfLinkSubtype,
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub highlight: Option<&'static str>,
    pub flags: Option<u32>,
    pub contents: Option<Vec<u8>>,
    pub struct_parent: Option<u32>,
    pub target: LinkTarget,
    pub structure: Option<PdfDestinationKey>,
    pub action_structure: Option<PdfActionStructureDestination>,
    pub named_action_structure: Option<NamedActionStructure>,
    pub action_has_type: bool,
    pub action_next: Vec<ActionStep>,
    pub entries: Option<PdfEntries>,
    pub additional_actions: Vec<PdfAnnotationAdditionalAction>,
    pub annotation: Option<NamedAnnotation>,
}

pub(super) enum ActionStep {
    Core(PdfActionStep),
    PostScript(Box<ParsedAction>),
    PostScriptObject(ObjectName),
}

pub(super) struct ParsedAction {
    pub target: LinkTarget,
    pub has_type: bool,
    pub named_action_structure: Option<NamedActionStructure>,
    pub next: Vec<ActionStep>,
}

#[derive(Clone, Debug)]
pub(super) struct NamedActionStructure {
    pub target: ObjectName,
    pub view: StartView,
}

pub(super) struct Annotation {
    pub reserved_id: Option<u32>,
    pub rect: [f64; 4],
    pub annotation: std::rc::Rc<PdfAnnotation>,
}

pub(super) struct NamedAnnotation {
    pub name: ObjectName,
    pub struct_parent: Option<u32>,
}

pub(super) struct PostScriptAnnotation {
    pub reserved_id: Option<u32>,
    pub rect: [f64; 4],
    pub subtype: ObjectName,
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub entries: Vec<(ObjectName, Vec<u8>)>,
    pub appearances: BTreeMap<ObjectName, PostScriptAppearance>,
    pub page_index: usize,
    pub page_reference: bool,
    pub action: Option<ParsedAction>,
    pub additional_actions: Vec<PostScriptAdditionalAction>,
    pub annotation: Option<NamedAnnotation>,
}

pub(super) struct PostScriptAdditionalAction {
    pub event: ObjectName,
    pub action: ParsedAction,
}

pub(super) enum LinkTarget {
    NoAction,
    Named(Vec<u8>),
    Uri(PdfUriTarget),
    GoTo(Vec<u8>),
    GoToNumber(u32),
    GoToPage(PdfPageDestination),
    GoToSourcePage { source: u32, view: StartView },
    GoToDestinationObject(u32),
    GoToRemote(RemoteTarget),
    Launch(PdfLaunchTarget),
    JavaScript(PdfJavaScriptAction),
    SetOcgState(PdfSetOcgStateAction),
    ResetForm(PdfResetFormAction),
    SubmitForm(PdfSubmitFormAction),
    PostScriptSetOcgState(PostScriptSetOcgState),
    PostScriptResetForm(PostScriptResetForm),
    PostScriptSubmitForm(PostScriptSubmitForm),
    Thread(PdfThreadAction),
    Article(ArticleAction),
    ActionObject(u32),
    PostScriptActionObject(ObjectName),
    Viewer(latech_core::PdfViewerAction),
}

#[derive(Clone, Debug)]
pub(super) enum ArticleDestination {
    Title(Vec<u8>),
    Index(u32),
}

#[derive(Clone, Debug)]
pub(super) enum ArticleInfoValue {
    Text(Vec<u8>),
    Name(&'static str),
}

#[derive(Clone, Debug)]
pub(super) enum ArticleBeadTarget {
    Index(u32),
    Indirect(ObjectName),
}

pub(super) struct ArticleAction {
    pub destination: ArticleDestination,
    pub file: Option<Vec<u8>>,
    pub bead: Option<ArticleBeadTarget>,
}

pub(super) struct PostScriptSetOcgState {
    pub changes: Vec<(latech_core::PdfOcgStateOperation, Vec<ObjectName>)>,
    pub preserve_rb: Option<bool>,
}

pub(super) struct PostScriptResetForm {
    pub fields: Vec<ObjectName>,
    pub flags: Option<u32>,
}

pub(super) enum PostScriptSubmitFormFile {
    Direct(Vec<u8>),
    Named(ObjectName),
}

pub(super) struct PostScriptSubmitForm {
    pub file: PostScriptSubmitFormFile,
    pub fields: Vec<ObjectName>,
    pub flags: Option<u32>,
}

impl LinkTarget {
    pub(super) fn from_core(target: &PdfLinkTarget) -> Self {
        match target {
            PdfLinkTarget::NoAction => Self::NoAction,
            PdfLinkTarget::GoTo(name) => Self::GoTo(name.to_vec()),
            PdfLinkTarget::GoToNumber(number) => Self::GoToNumber(*number),
            PdfLinkTarget::GoToPage(destination) => Self::GoToPage(destination.clone()),
            PdfLinkTarget::GoToSourcePage { source, view } => Self::GoToSourcePage {
                source: *source,
                view: view.clone(),
            },
            PdfLinkTarget::GoToDestinationObject(source) => Self::GoToDestinationObject(*source),
            PdfLinkTarget::GoToRemote(remote) => Self::GoToRemote(RemoteTarget::from_core(remote)),
            PdfLinkTarget::ActionObject(source) => Self::ActionObject(*source),
            PdfLinkTarget::Uri(uri) => Self::Uri(uri.clone()),
            PdfLinkTarget::Launch(launch) => Self::Launch(launch.clone()),
            PdfLinkTarget::JavaScript(action) => Self::JavaScript(action.clone()),
            PdfLinkTarget::SetOcgState(action) => Self::SetOcgState(action.clone()),
            PdfLinkTarget::ResetForm(action) => Self::ResetForm(action.clone()),
            PdfLinkTarget::SubmitForm(action) => Self::SubmitForm(action.clone()),
            PdfLinkTarget::Thread(action) => Self::Thread(action.clone()),
            PdfLinkTarget::Viewer(action) => Self::Viewer(*action),
        }
    }
}

pub(super) struct RemoteTarget {
    pub file: RemoteFile,
    pub destination: RemoteDestination,
    pub new_window: Option<bool>,
    pub structure: Option<RemoteStructureDestination>,
}

pub(super) enum RemoteFile {
    Direct(Vec<u8>),
    Object(u32),
}

impl RemoteTarget {
    pub(super) fn from_core(target: &latech_core::PdfRemoteTarget) -> Self {
        Self {
            file: match &target.file {
                PdfRemoteFile::Direct(file) => RemoteFile::Direct(file.to_vec()),
                PdfRemoteFile::Object(source) => RemoteFile::Object(*source),
            },
            destination: match &target.destination {
                latech_core::PdfRemoteDestination::Named(name) => {
                    RemoteDestination::Named(name.to_vec())
                }
                latech_core::PdfRemoteDestination::Page { index, view } => {
                    RemoteDestination::Page {
                        index: *index,
                        view: view.clone(),
                    }
                }
                latech_core::PdfRemoteDestination::Object(source) => {
                    RemoteDestination::Object(*source)
                }
            },
            new_window: target.new_window,
            structure: target
                .structure
                .as_ref()
                .map(|structure| RemoteStructureDestination {
                    id: structure.id.to_vec(),
                    view: structure.view.clone(),
                }),
        }
    }
}

pub(super) enum RemoteDestination {
    Named(Vec<u8>),
    Page { index: u32, view: StartView },
    Object(u32),
}

pub(super) struct RemoteStructureDestination {
    pub id: Vec<u8>,
    pub view: StartView,
}

impl LinkTarget {
    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        body: &mut Vec<u8>,
        pages: &[(u32, u32)],
        destinations: &BTreeMap<Vec<u8>, Destination>,
        numeric_objects: &BTreeMap<u32, u32>,
        structure_id: Option<u32>,
        action_structure: Option<&PdfActionStructureDestination>,
        named_action_structure: Option<&NamedActionStructure>,
        action_has_type: bool,
        action_next: &[ActionStep],
        threads: &ThreadTable,
        objects: &crate::source_objects::NumberedObjects<'_>,
        named_targets: &BTreeMap<ObjectName, u32>,
    ) -> Result<(), String> {
        match self {
            LinkTarget::NoAction => Err("PDF link annotation has no action target".into()),
            LinkTarget::Named(name) => {
                if structure_id.is_some()
                    || action_structure.is_some()
                    || named_action_structure.is_some()
                    || action_has_type
                    || !action_next.is_empty()
                {
                    return Err("PDF structure destination requires a /GoTo link target".to_owned());
                }
                body.extend_from_slice(b" /Dest ");
                string(body, name);
                Ok(())
            }
            LinkTarget::ActionObject(source) => {
                if structure_id.is_some()
                    || action_structure.is_some()
                    || named_action_structure.is_some()
                    || action_has_type
                    || !action_next.is_empty()
                {
                    return Err("PDF structure destination requires a /GoTo link target".to_owned());
                }
                validate_action_object(
                    *source,
                    pages,
                    destinations,
                    numeric_objects,
                    threads,
                    objects,
                )?;
                let id = objects.resolve(*source)?;
                put!(body, " /A {id} 0 R");
                Ok(())
            }
            LinkTarget::PostScriptActionObject(name) => {
                if structure_id.is_some()
                    || action_structure.is_some()
                    || named_action_structure.is_some()
                    || action_has_type
                    || !action_next.is_empty()
                {
                    return Err("PDF structure destination requires a /GoTo link target".to_owned());
                }
                let id = named_targets
                    .get(name)
                    .copied()
                    .ok_or_else(|| format!("undefined pdfmark action object reference {name}"))?;
                put!(body, " /A {id} 0 R");
                Ok(())
            }
            _ => {
                body.extend_from_slice(b" /A ");
                let mut stack = BTreeSet::new();
                write_mark_action_dict(
                    body,
                    self,
                    pages,
                    destinations,
                    numeric_objects,
                    structure_id,
                    action_structure,
                    named_action_structure,
                    action_next,
                    threads,
                    objects,
                    named_targets,
                    &mut stack,
                    action_has_type,
                )
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_action_fields(
    body: &mut Vec<u8>,
    target: &LinkTarget,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    structure_id: Option<u32>,
    action_structure: Option<&PdfActionStructureDestination>,
    named_action_structure: Option<&NamedActionStructure>,
    named_targets: &BTreeMap<ObjectName, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    has_type: bool,
) -> Result<(), String> {
    let require_no_structure = || {
        if structure_id.is_some() || action_structure.is_some() || named_action_structure.is_some()
        {
            Err("PDF structure destination requires a /GoTo link target".to_owned())
        } else {
            Ok(())
        }
    };
    body.extend_from_slice(b"<<");
    if has_type {
        body.extend_from_slice(b" /Type /Action");
    }
    match target {
        LinkTarget::NoAction => {
            return Err("PDF action requires a link target".into());
        }
        LinkTarget::Named(_) => {
            return Err("PDF named destination cannot be written as an action dictionary".into());
        }
        LinkTarget::ActionObject(_) | LinkTarget::PostScriptActionObject(_) => {
            return Err("PDF nested indirect action reference is unsupported".into());
        }
        LinkTarget::Uri(uri) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /URI /URI ");
            string(body, &uri.uri);
            if uri.is_map {
                body.extend_from_slice(b" /IsMap true");
            }
        }
        LinkTarget::Viewer(action) => {
            require_no_structure()?;
            put!(body, " /S /Named /N /{}", action.name());
        }
        LinkTarget::GoTo(name) => {
            if !destinations.contains_key(name) {
                return Err(format!(
                    "undefined /GoTo destination {:?}",
                    String::from_utf8_lossy(name)
                ));
            }
            body.extend_from_slice(b" /S /GoTo /D ");
            string(body, name);
            write_action_structure(
                body,
                structure_id,
                action_structure,
                named_action_structure,
                named_targets,
                objects,
            )?;
        }
        LinkTarget::GoToNumber(number) => {
            let id = numeric_objects
                .get(number)
                .ok_or_else(|| format!("undefined /GoTo numeric destination num{number}"))?;
            body.extend_from_slice(b" /S /GoTo /D ");
            put!(body, "{id} 0 R");
            write_action_structure(
                body,
                structure_id,
                action_structure,
                named_action_structure,
                named_targets,
                objects,
            )?;
        }
        LinkTarget::GoToPage(destination) => {
            body.extend_from_slice(b" /S /GoTo /D ");
            write_pdf_page_destination(body, destination.index as usize, &destination.view, pages)?;
            write_action_structure(
                body,
                structure_id,
                action_structure,
                named_action_structure,
                named_targets,
                objects,
            )?;
        }
        LinkTarget::GoToSourcePage { source, view } => {
            let index = objects.page_index(*source).ok_or_else(|| {
                format!("PDF GoTo action page reference {source} 0 R has no shipped page")
            })?;
            body.extend_from_slice(b" /S /GoTo /D ");
            write_pdf_page_destination(body, index, view, pages)?;
            write_action_structure(
                body,
                structure_id,
                action_structure,
                named_action_structure,
                named_targets,
                objects,
            )?;
        }
        LinkTarget::GoToDestinationObject(source) => {
            validate_destination_object(*source, destinations, objects, "")?;
            let id = objects.resolve(*source)?;
            body.extend_from_slice(b" /S /GoTo /D ");
            put!(body, "{id} 0 R");
            write_action_structure(
                body,
                structure_id,
                action_structure,
                named_action_structure,
                named_targets,
                objects,
            )?;
        }
        LinkTarget::GoToRemote(remote) => {
            require_no_structure()?;
            body.extend_from_slice(b" /F ");
            match &remote.file {
                RemoteFile::Direct(file) => string(body, file),
                RemoteFile::Object(source) => {
                    validate_file_spec(*source, objects)?;
                    let id = objects.resolve(*source)?;
                    put!(body, "{id} 0 R");
                }
            }
            if let Some(new_window) = remote.new_window {
                body.extend_from_slice(if new_window {
                    b" /NewWindow true".as_slice()
                } else {
                    b" /NewWindow false".as_slice()
                });
            }
            body.extend_from_slice(b" /S /GoToR /D ");
            match &remote.destination {
                RemoteDestination::Named(name) => string(body, name),
                RemoteDestination::Page { index, view } => {
                    body.push(b'[');
                    put!(body, "{index} ");
                    body.extend_from_slice(view.encoded());
                    body.push(b']');
                }
                RemoteDestination::Object(source) => {
                    validate_remote_destination_object(*source, objects, "")?;
                    let id = objects.resolve(*source)?;
                    put!(body, "{id} 0 R");
                }
            }
            if let Some(structure) = &remote.structure {
                body.extend_from_slice(b" /SD [");
                string(body, &structure.id);
                body.push(b' ');
                body.extend_from_slice(structure.view.encoded());
                body.push(b']');
            }
        }
        LinkTarget::Launch(launch) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /Launch /F ");
            match &launch.file {
                PdfRemoteFile::Direct(file) => string(body, file),
                PdfRemoteFile::Object(source) => {
                    validate_file_spec(*source, objects)?;
                    let id = objects.resolve(*source)?;
                    put!(body, "{id} 0 R");
                }
            }
            if let Some(new_window) = launch.new_window {
                body.extend_from_slice(if new_window {
                    b" /NewWindow true".as_slice()
                } else {
                    b" /NewWindow false".as_slice()
                });
            }
            if let Some(win) = &launch.win {
                body.extend_from_slice(b" /Win <<");
                if let Some(file) = &win.file {
                    body.extend_from_slice(b" /F ");
                    string(body, file);
                }
                if let Some(parameter) = &win.parameter {
                    body.extend_from_slice(b" /P ");
                    string(body, parameter);
                }
                if let Some(operation) = win.operation {
                    put!(body, " /O /{}", operation.name());
                }
                body.extend_from_slice(b" >>");
            }
        }
        LinkTarget::ResetForm(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /ResetForm");
            if !action.fields.is_empty() {
                body.extend_from_slice(b" /Fields [");
                for &source in &action.fields {
                    let id = objects.resolve(source)?;
                    put!(body, " {id} 0 R");
                }
                body.push(b']');
            }
            if let Some(flags) = action.flags {
                put!(body, " /Flags {flags}");
            }
        }
        LinkTarget::SubmitForm(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /SubmitForm /F ");
            match &action.file {
                PdfSubmitFormFile::Direct(file) => {
                    body.extend_from_slice(b"<< /FS /URL /F ");
                    string(body, file);
                    body.extend_from_slice(b" >>");
                }
                PdfSubmitFormFile::Object(source) => {
                    validate_submit_form_file(*source, objects, "")?;
                    let id = objects.resolve(*source)?;
                    put!(body, "{id} 0 R");
                }
            }
            if !action.fields.is_empty() {
                body.extend_from_slice(b" /Fields [");
                for &source in &action.fields {
                    let id = objects.resolve(source)?;
                    put!(body, " {id} 0 R");
                }
                body.push(b']');
            }
            if let Some(flags) = action.flags {
                put!(body, " /Flags {flags}");
            }
        }
        LinkTarget::Thread(action) => {
            require_no_structure()?;
            write_thread_action(body, action, threads, objects)?;
        }
        LinkTarget::Article(action) => {
            require_no_structure()?;
            write_article_action(body, action, threads, named_targets)?;
        }
        LinkTarget::JavaScript(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /JavaScript /JS ");
            match &action.script {
                PdfJavaScriptSource::String(script) => string(body, script),
                PdfJavaScriptSource::Object(source) => {
                    validate_javascript_object(*source, objects, "")?;
                    let id = objects.resolve(*source)?;
                    put!(body, "{id} 0 R");
                }
            }
        }
        LinkTarget::SetOcgState(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /SetOCGState /State [");
            for change in &action.changes {
                put!(body, " /{}", change.operation.name());
                for &source in &change.groups {
                    validate_ocg_object(source, objects, "")?;
                    let id = objects.resolve(source)?;
                    put!(body, " {id} 0 R");
                }
            }
            body.push(b']');
            if let Some(preserve) = action.preserve_rb {
                body.extend_from_slice(if preserve {
                    b" /PreserveRB true".as_slice()
                } else {
                    b" /PreserveRB false".as_slice()
                });
            }
        }
        LinkTarget::PostScriptSetOcgState(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /SetOCGState /State [");
            for (operation, groups) in &action.changes {
                put!(body, " /{}", operation.name());
                for name in groups {
                    let id = named_targets.get(name).copied().ok_or_else(|| {
                        format!("undefined pdfmark /SetOCGState OCG reference {name}")
                    })?;
                    put!(body, " {id} 0 R");
                }
            }
            body.push(b']');
            if let Some(preserve) = action.preserve_rb {
                body.extend_from_slice(if preserve {
                    b" /PreserveRB true".as_slice()
                } else {
                    b" /PreserveRB false".as_slice()
                });
            }
        }
        LinkTarget::PostScriptResetForm(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /ResetForm");
            write_postscript_form_fields(body, &action.fields, named_targets)?;
            if let Some(flags) = action.flags {
                put!(body, " /Flags {flags}");
            }
        }
        LinkTarget::PostScriptSubmitForm(action) => {
            require_no_structure()?;
            body.extend_from_slice(b" /S /SubmitForm /F ");
            match &action.file {
                PostScriptSubmitFormFile::Direct(file) => {
                    body.extend_from_slice(b"<< /FS /URL /F ");
                    string(body, file);
                    body.extend_from_slice(b" >>");
                }
                PostScriptSubmitFormFile::Named(name) => {
                    let id = named_targets.get(name).copied().ok_or_else(|| {
                        format!(
                            "undefined pdfmark /SubmitForm URL file specification reference {name}"
                        )
                    })?;
                    put!(body, "{id} 0 R");
                }
            }
            write_postscript_form_fields(body, &action.fields, named_targets)?;
            if let Some(flags) = action.flags {
                put!(body, " /Flags {flags}");
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_action_dict(
    body: &mut Vec<u8>,
    target: &LinkTarget,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    structure_id: Option<u32>,
    action_structure: Option<&PdfActionStructureDestination>,
    action_next: &[PdfActionStep],
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
    has_type: bool,
) -> Result<(), String> {
    write_action_fields(
        body,
        target,
        pages,
        destinations,
        numeric_objects,
        structure_id,
        action_structure,
        None,
        named_targets,
        threads,
        objects,
        has_type,
    )?;
    write_action_next(
        body,
        action_next,
        pages,
        destinations,
        numeric_objects,
        threads,
        objects,
        named_targets,
        stack,
    )?;
    body.extend_from_slice(b" >>");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_mark_action_dict(
    body: &mut Vec<u8>,
    target: &LinkTarget,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    structure_id: Option<u32>,
    action_structure: Option<&PdfActionStructureDestination>,
    named_action_structure: Option<&NamedActionStructure>,
    action_next: &[ActionStep],
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
    has_type: bool,
) -> Result<(), String> {
    write_action_fields(
        body,
        target,
        pages,
        destinations,
        numeric_objects,
        structure_id,
        action_structure,
        named_action_structure,
        named_targets,
        threads,
        objects,
        has_type,
    )?;
    write_mark_action_next(
        body,
        action_next,
        pages,
        destinations,
        numeric_objects,
        threads,
        objects,
        named_targets,
        stack,
    )?;
    body.extend_from_slice(b" >>");
    Ok(())
}

fn write_postscript_form_fields(
    body: &mut Vec<u8>,
    fields: &[ObjectName],
    named_targets: &BTreeMap<ObjectName, u32>,
) -> Result<(), String> {
    if fields.is_empty() {
        return Ok(());
    }
    body.extend_from_slice(b" /Fields [");
    for name in fields {
        let id = named_targets
            .get(name)
            .copied()
            .ok_or_else(|| format!("undefined pdfmark form field reference {name}"))?;
        put!(body, " {id} 0 R");
    }
    body.push(b']');
    Ok(())
}

fn write_thread_action(
    out: &mut Vec<u8>,
    action: &PdfThreadAction,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    if let Some(file) = &action.file {
        out.extend_from_slice(b" /F ");
        match file {
            PdfRemoteFile::Direct(file) => string(out, file),
            PdfRemoteFile::Object(source) => {
                validate_file_spec(*source, objects)?;
                let id = objects.resolve(*source)?;
                put!(out, "{id} 0 R");
            }
        }
    }
    out.extend_from_slice(b" /S /Thread /D ");
    match &action.destination {
        PdfThreadDestination::Named(name) => {
            if action.file.is_none() && threads.id_for(&PdfThreadKey::Named(name.clone())).is_none()
            {
                return Err(format!(
                    "undefined PDF article thread name {:?}",
                    String::from_utf8_lossy(name)
                ));
            }
            string(out, name);
        }
        PdfThreadDestination::Numeric(number) => {
            if action.file.is_some() {
                put!(out, "{number}");
            } else {
                let id = threads
                    .id_for(&PdfThreadKey::Numeric(*number))
                    .ok_or_else(|| format!("undefined PDF article thread num{number}"))?;
                put!(out, "{id} 0 R");
            }
        }
        PdfThreadDestination::Object(source) => {
            if action.file.is_some() {
                return Err(
                    "PDF Thread action file cannot use an indirect local thread reference".into(),
                );
            }
            validate_thread_object(*source, objects, "")?;
            let id = objects.resolve(*source)?;
            put!(out, "{id} 0 R");
        }
    }
    if let Some(bead) = action.bead {
        validate_bead_object(bead, objects, "")?;
        let id = objects.resolve(bead)?;
        put!(out, " /B {id} 0 R");
    }
    Ok(())
}

fn write_article_action(
    out: &mut Vec<u8>,
    action: &ArticleAction,
    threads: &ThreadTable,
    named_targets: &BTreeMap<ObjectName, u32>,
) -> Result<(), String> {
    if let Some(file) = &action.file {
        out.extend_from_slice(b" /F ");
        string(out, file);
    }
    out.extend_from_slice(b" /S /Thread /D ");
    let mut local_beads = None;
    match &action.destination {
        ArticleDestination::Title(title) => {
            if action.file.is_none() {
                let count = threads.article_bead_count_by_title(title).ok_or_else(|| {
                    format!(
                        "undefined pdfmark article thread name {:?}",
                        String::from_utf8_lossy(title)
                    )
                })?;
                local_beads = Some(count);
            }
            string(out, title);
        }
        ArticleDestination::Index(index) => {
            if action.file.is_some() {
                put!(out, "{index}");
            } else {
                let id = threads
                    .article_id_at(*index)
                    .ok_or_else(|| format!("undefined pdfmark article index {index}"))?;
                let count = threads
                    .article_bead_count_at(*index)
                    .ok_or_else(|| format!("undefined pdfmark article index {index}"))?;
                local_beads = Some(count);
                put!(out, "{id} 0 R");
            }
        }
    }
    if let Some(bead) = &action.bead {
        match bead {
            ArticleBeadTarget::Index(index) => {
                if let Some(count) = local_beads
                    && (*index as usize) >= count
                {
                    return Err(format!(
                        "pdfmark /Thread action /B bead index {index} exceeds local article thread bead count {count}"
                    ));
                }
                put!(out, " /B {index}");
            }
            ArticleBeadTarget::Indirect(name) => {
                if action.file.is_some() {
                    return Err(
                        "pdfmark /Thread action /B bead object reference cannot combine with /F"
                            .into(),
                    );
                }
                let id = named_targets.get(name).copied().ok_or_else(|| {
                    format!("undefined pdfmark /Thread action /B bead object reference {name}")
                })?;
                put!(out, " /B {id} 0 R");
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_action_next(
    body: &mut Vec<u8>,
    next: &[PdfActionStep],
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    if next.is_empty() {
        return Ok(());
    }
    body.extend_from_slice(b" /Next ");
    if next.len() == 1 {
        return write_action_step(
            body,
            &next[0],
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
            stack,
        );
    }
    body.push(b'[');
    for (index, step) in next.iter().enumerate() {
        if index != 0 {
            body.push(b' ');
        }
        write_action_step(
            body,
            step,
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
            stack,
        )?;
    }
    body.push(b']');
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_action_step(
    body: &mut Vec<u8>,
    step: &PdfActionStep,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    match step {
        PdfActionStep::Inline(action) => {
            let target = LinkTarget::from_core(&action.target);
            if matches!(target, LinkTarget::ActionObject(_)) {
                return Err("PDF nested indirect action reference is unsupported".into());
            }
            write_action_dict(
                body,
                &target,
                pages,
                destinations,
                numeric_objects,
                None,
                action.structure.as_ref(),
                &action.next,
                threads,
                objects,
                named_targets,
                stack,
                false,
            )
        }
        PdfActionStep::Object(source) => {
            validate_action_object_with(
                *source,
                pages,
                destinations,
                numeric_objects,
                threads,
                objects,
                stack,
            )?;
            let id = objects.resolve(*source)?;
            put!(body, "{id} 0 R");
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_mark_action_next(
    body: &mut Vec<u8>,
    next: &[ActionStep],
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    if next.is_empty() {
        return Ok(());
    }
    body.extend_from_slice(b" /Next ");
    if next.len() == 1 {
        return write_mark_action_step(
            body,
            &next[0],
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
            stack,
        );
    }
    body.push(b'[');
    for (index, step) in next.iter().enumerate() {
        if index != 0 {
            body.push(b' ');
        }
        write_mark_action_step(
            body,
            step,
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
            stack,
        )?;
    }
    body.push(b']');
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_mark_action_step(
    body: &mut Vec<u8>,
    step: &ActionStep,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    match step {
        ActionStep::Core(step) => write_action_step(
            body,
            step,
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
            stack,
        ),
        ActionStep::PostScript(action) => write_mark_action_dict(
            body,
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
            stack,
            action.has_type,
        ),
        ActionStep::PostScriptObject(name) => {
            let id = named_targets
                .get(name)
                .copied()
                .ok_or_else(|| format!("undefined pdfmark action object reference {name}"))?;
            put!(body, "{id} 0 R");
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_postscript_annotation_action(
    body: &mut Vec<u8>,
    action: &ParsedAction,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
) -> Result<(), String> {
    if let LinkTarget::PostScriptActionObject(name) = &action.target {
        if action.has_type || action.named_action_structure.is_some() || !action.next.is_empty() {
            return Err("pdfmark action object reference cannot carry inline action fields".into());
        }
        let id = named_targets
            .get(name)
            .copied()
            .ok_or_else(|| format!("undefined pdfmark action object reference {name}"))?;
        put!(body, "{id} 0 R");
        return Ok(());
    }
    let mut stack = BTreeSet::new();
    write_mark_action_dict(
        body,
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
    )
}

#[allow(clippy::too_many_arguments)]
fn write_annotation_action(
    out: &mut Vec<u8>,
    action: &PdfAnnotationAction,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
) -> Result<(), String> {
    match action {
        PdfAnnotationAction::Direct(action) => {
            let target = LinkTarget::from_core(&action.target);
            if matches!(target, LinkTarget::ActionObject(_)) {
                return Err("PDF nested indirect action reference is unsupported".into());
            }
            let mut stack = BTreeSet::new();
            write_action_dict(
                out,
                &target,
                pages,
                destinations,
                numeric_objects,
                None,
                action.structure.as_ref(),
                &action.next,
                threads,
                objects,
                named_targets,
                &mut stack,
                false,
            )
        }
        PdfAnnotationAction::Object(source) => {
            validate_action_object(
                *source,
                pages,
                destinations,
                numeric_objects,
                threads,
                objects,
            )?;
            let id = objects.resolve(*source)?;
            put!(out, "{id} 0 R");
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_additional_actions(
    out: &mut Vec<u8>,
    actions: &[PdfAnnotationAdditionalAction],
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    named_targets: &BTreeMap<ObjectName, u32>,
) -> Result<(), String> {
    if actions.is_empty() {
        return Ok(());
    }
    out.extend_from_slice(b" /AA <<");
    for item in actions {
        out.extend_from_slice(b" /");
        out.extend_from_slice(crate::pdf_name_bytes(&item.event).as_bytes());
        out.push(b' ');
        write_annotation_action(
            out,
            &item.action,
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            named_targets,
        )?;
    }
    out.extend_from_slice(b" >>");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn scan_link_target_threads(
    target: &LinkTarget,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    match target {
        LinkTarget::Thread(action) => threads.ensure_action(action, first_page_rect, next),
        LinkTarget::ActionObject(source) => scan_source_action_threads(
            *source,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth,
        ),
        LinkTarget::PostScriptActionObject(_) => Ok(()),
        _ => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_action_step_threads(
    step: &PdfActionStep,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    match step {
        PdfActionStep::Inline(action) => scan_parsed_action_threads(
            action,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth,
        ),
        PdfActionStep::Object(source) => scan_source_action_threads(
            *source,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_mark_action_step_threads(
    step: &ActionStep,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    match step {
        ActionStep::Core(step) => {
            scan_action_step_threads(step, threads, objects, next, first_page_rect, stack, depth)
        }
        ActionStep::PostScript(action) => {
            scan_link_target_threads(
                &action.target,
                threads,
                objects,
                next,
                first_page_rect,
                stack,
                depth,
            )?;
            for step in &action.next {
                scan_mark_action_step_threads(
                    step,
                    threads,
                    objects,
                    next,
                    first_page_rect,
                    stack,
                    depth,
                )?;
            }
            Ok(())
        }
        ActionStep::PostScriptObject(_) => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_parsed_mark_action_threads(
    action: &ParsedAction,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    scan_link_target_threads(
        &action.target,
        threads,
        objects,
        next,
        first_page_rect,
        stack,
        0,
    )?;
    for step in &action.next {
        scan_mark_action_step_threads(step, threads, objects, next, first_page_rect, stack, 0)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn scan_parsed_action_threads(
    action: &PdfAction,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    let target = LinkTarget::from_core(&action.target);
    scan_link_target_threads(
        &target,
        threads,
        objects,
        next,
        first_page_rect,
        stack,
        depth,
    )?;
    for step in &action.next {
        scan_action_step_threads(step, threads, objects, next, first_page_rect, stack, depth)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn scan_annotation_action_threads(
    action: &PdfAnnotationAction,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    match action {
        PdfAnnotationAction::Direct(action) => scan_parsed_action_threads(
            action,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth,
        ),
        PdfAnnotationAction::Object(source) => scan_source_action_threads(
            *source,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth,
        ),
    }
}

fn scan_source_action_threads(
    source: u32,
    threads: &mut ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    next: &mut u32,
    first_page_rect: Option<[f64; 4]>,
    stack: &mut BTreeSet<u32>,
    depth: usize,
) -> Result<(), String> {
    if depth >= 16 || !stack.insert(source) {
        return Ok(());
    }
    if let Some(object) = objects.source_object(source)
        && let Ok(action) = object.action()
    {
        scan_parsed_action_threads(
            &action,
            threads,
            objects,
            next,
            first_page_rect,
            stack,
            depth + 1,
        )?;
    }
    stack.remove(&source);
    Ok(())
}

fn source_pdf_object<'a>(
    source: u32,
    objects: &'a crate::source_objects::NumberedObjects<'_>,
) -> Result<&'a latech_core::pdf_objects::PdfObject, String> {
    objects
        .source_object(source)
        .ok_or_else(|| format!("PDF reference {source} 0 R has no emitted source PDF object"))
}

pub(super) fn validate_destination_object(
    source: u32,
    destinations: &BTreeMap<Vec<u8>, Destination>,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<DestinationObject, String> {
    let destination = source_pdf_object(source, objects)
        .and_then(|object| object.destination())
        .map_err(|error| format!("{prefix}PDF destination reference {source} 0 R: {error}"))?;
    match &destination {
        DestinationObject::Named(name) => {
            if !destinations.contains_key(name.as_ref()) {
                return Err(format!(
                    "{prefix}PDF destination reference {source} 0 R: undefined /GoTo destination {:?}",
                    String::from_utf8_lossy(name)
                ));
            }
        }
        DestinationObject::Page {
            source: page_source,
            ..
        } => {
            if objects.page_index(*page_source).is_none() {
                return Err(format!(
                    "{prefix}PDF destination reference {source} 0 R: PDF GoTo action page reference {page_source} 0 R has no shipped page"
                ));
            }
        }
    }
    Ok(destination)
}

pub(super) fn validate_remote_destination_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<RemoteDestinationObject, String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.remote_destination())
        .map_err(|error| format!("{prefix}PDF remote destination reference {source} 0 R: {error}"))
}

fn validate_file_spec(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.filespec_name().map(|_| ()))
        .map_err(|error| format!("PDF FileSpec reference {source} 0 R: {error}"))
}

fn validate_thread_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.thread())
        .map_err(|error| format!("{prefix}PDF thread object reference {source} 0 R: {error}"))
}

fn validate_bead_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.bead())
        .map_err(|error| format!("{prefix}PDF bead object reference {source} 0 R: {error}"))
}

fn validate_submit_form_file(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.submit_form_url().map(|_| ()))
        .map_err(|error| {
            format!("{prefix}PDF SubmitForm URL file specification reference {source} 0 R: {error}")
        })
}

fn validate_javascript_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.javascript())
        .map_err(|error| format!("{prefix}PDF JavaScript object reference {source} 0 R: {error}"))
}

fn validate_ocg_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
    prefix: &str,
) -> Result<(), String> {
    source_pdf_object(source, objects)
        .and_then(|object| object.ocg())
        .map_err(|error| format!("{prefix}PDF OCG object reference {source} 0 R: {error}"))
}

fn write_action_structure(
    body: &mut Vec<u8>,
    keyed: Option<u32>,
    direct: Option<&PdfActionStructureDestination>,
    named: Option<&NamedActionStructure>,
    named_targets: &BTreeMap<ObjectName, u32>,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    if usize::from(keyed.is_some()) + usize::from(direct.is_some()) + usize::from(named.is_some())
        > 1
    {
        return Err("PDF action combines conflicting structure destinations".into());
    }
    if let Some(id) = keyed {
        put!(body, " /SD {id} 0 R");
        return Ok(());
    }
    if let Some(named) = named {
        let id = named_targets.get(&named.target).copied().ok_or_else(|| {
            format!(
                "undefined pdfmark action /SD structure element {}",
                named.target
            )
        })?;
        body.extend_from_slice(b" /SD [");
        put!(body, "{id} 0 R ");
        body.extend_from_slice(named.view.encoded());
        body.push(b']');
        return Ok(());
    }
    let Some(direct) = direct else {
        return Ok(());
    };
    match direct {
        PdfActionStructureDestination::Inline { source, view } => {
            let id = objects
                .resolve_structure_element(*source)
                .map_err(|error| {
                    format!("PDF structure destination reference {source} 0 R: {error}")
                })?;
            body.extend_from_slice(b" /SD [");
            put!(body, "{id} 0 R ");
            body.extend_from_slice(view.encoded());
            body.push(b']');
        }
        PdfActionStructureDestination::Object(source) => {
            validate_structure_destination_object(*source, objects)?;
            let id = objects.resolve(*source)?;
            put!(body, " /SD {id} 0 R");
        }
    }
    Ok(())
}

fn validate_structure_destination_object(
    source: u32,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    let destination = source_pdf_object(source, objects)
        .and_then(|object| object.structure_destination())
        .map_err(|error| format!("PDF structure destination reference {source} 0 R: {error}"))?;
    objects
        .resolve_structure_element(destination.source)
        .map(|_| ())
        .map_err(|error| format!("PDF structure destination reference {source} 0 R: {error}"))
}

fn validate_action_object(
    source: u32,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    let mut stack = BTreeSet::new();
    validate_action_object_with(
        source,
        pages,
        destinations,
        numeric_objects,
        threads,
        objects,
        &mut stack,
    )
}

fn validate_action_object_with(
    source: u32,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    const MAX_ACTION_DEPTH: usize = 16;
    if stack.len() >= MAX_ACTION_DEPTH {
        return Err("PDF action chain depth exceeds 16 actions".into());
    }
    if !stack.insert(source) {
        return Err(format!(
            "PDF action reference {source} 0 R: action chain contains a cycle"
        ));
    }
    let result = (|| {
        let action = source_pdf_object(source, objects)
            .and_then(|object| object.action())
            .map_err(|error| format!("PDF action reference {source} 0 R: {error}"))?;
        validate_parsed_action(
            &action,
            Some(source),
            pages,
            destinations,
            numeric_objects,
            threads,
            objects,
            stack,
        )
    })();
    stack.remove(&source);
    result
}

#[allow(clippy::too_many_arguments)]
fn validate_parsed_action(
    action: &PdfAction,
    action_source: Option<u32>,
    pages: &[(u32, u32)],
    destinations: &BTreeMap<Vec<u8>, Destination>,
    numeric_objects: &BTreeMap<u32, u32>,
    threads: &ThreadTable,
    objects: &crate::source_objects::NumberedObjects<'_>,
    stack: &mut BTreeSet<u32>,
) -> Result<(), String> {
    let prefix = action_source
        .map(|source| format!("PDF action reference {source} 0 R: "))
        .unwrap_or_default();
    match &action.target {
        PdfLinkTarget::NoAction => {
            return Err(format!("{prefix}PDF action requires an action target"));
        }
        PdfLinkTarget::GoTo(name) => {
            if !destinations.contains_key(name.as_ref()) {
                return Err(format!(
                    "{prefix}undefined /GoTo destination {:?}",
                    String::from_utf8_lossy(name)
                ));
            }
        }
        PdfLinkTarget::GoToNumber(number) => {
            if !numeric_objects.contains_key(number) {
                return Err(format!(
                    "{prefix}undefined /GoTo numeric destination num{number}"
                ));
            }
        }
        PdfLinkTarget::GoToPage(destination) => {
            if pages.get(destination.index as usize).is_none() {
                return Err(format!(
                    "{prefix}PDF GoTo action page destination {} has no shipped page",
                    destination.index + 1
                ));
            }
        }
        PdfLinkTarget::GoToSourcePage {
            source: page_source,
            ..
        } => {
            if objects.page_index(*page_source).is_none() {
                return Err(format!(
                    "{prefix}PDF GoTo action page reference {page_source} 0 R has no shipped page"
                ));
            }
        }
        PdfLinkTarget::GoToDestinationObject(source) => {
            validate_destination_object(*source, destinations, objects, &prefix)?;
        }
        PdfLinkTarget::GoToRemote(remote) => {
            if let PdfRemoteFile::Object(file) = &remote.file {
                validate_file_spec(*file, objects)?;
            }
            if let latech_core::PdfRemoteDestination::Object(source) = &remote.destination {
                validate_remote_destination_object(*source, objects, &prefix)?;
            }
        }
        PdfLinkTarget::Launch(launch) => {
            if let PdfRemoteFile::Object(file) = &launch.file {
                validate_file_spec(*file, objects)?;
            }
        }
        PdfLinkTarget::JavaScript(action) => {
            if let PdfJavaScriptSource::Object(source) = &action.script {
                validate_javascript_object(*source, objects, &prefix)?;
            }
        }
        PdfLinkTarget::SetOcgState(action) => {
            for change in &action.changes {
                for &source in &change.groups {
                    validate_ocg_object(source, objects, &prefix)?;
                }
            }
        }
        PdfLinkTarget::ResetForm(action) => {
            for &source in &action.fields {
                objects.resolve(source)?;
            }
        }
        PdfLinkTarget::SubmitForm(action) => {
            if let PdfSubmitFormFile::Object(source) = &action.file {
                validate_submit_form_file(*source, objects, &prefix)?;
            }
            for &source in &action.fields {
                objects.resolve(source)?;
            }
        }
        PdfLinkTarget::Thread(action) => {
            if let Some(PdfRemoteFile::Object(source)) = &action.file {
                validate_file_spec(*source, objects)?;
            }
            match &action.destination {
                PdfThreadDestination::Named(name) => {
                    if action.file.is_none()
                        && threads.id_for(&PdfThreadKey::Named(name.clone())).is_none()
                    {
                        return Err(format!(
                            "{prefix}undefined PDF article thread name{:?}",
                            String::from_utf8_lossy(name)
                        ));
                    }
                }
                PdfThreadDestination::Numeric(number) => {
                    if action.file.is_none()
                        && threads.id_for(&PdfThreadKey::Numeric(*number)).is_none()
                    {
                        return Err(format!("{prefix}undefined PDF article thread num{number}"));
                    }
                }
                PdfThreadDestination::Object(source) => {
                    if action.file.is_some() {
                        return Err(format!(
                            "{prefix}PDF Thread action file cannot use an indirect local thread reference"
                        ));
                    }
                    validate_thread_object(*source, objects, &prefix)?;
                }
            }
            if let Some(bead) = action.bead {
                validate_bead_object(bead, objects, &prefix)?;
            }
        }
        PdfLinkTarget::ActionObject(_) => {
            return Err(format!(
                "{prefix}nested indirect action reference is unsupported"
            ));
        }
        PdfLinkTarget::Uri(_) | PdfLinkTarget::Viewer(_) => {}
    }
    if let Some(structure) = &action.structure {
        validate_action_structure_reference(action_source, structure, objects)?;
    }
    for step in &action.next {
        match step {
            PdfActionStep::Inline(action) => validate_parsed_action(
                action,
                action_source,
                pages,
                destinations,
                numeric_objects,
                threads,
                objects,
                stack,
            )?,
            PdfActionStep::Object(source) => validate_action_object_with(
                *source,
                pages,
                destinations,
                numeric_objects,
                threads,
                objects,
                stack,
            )?,
        }
    }
    Ok(())
}

fn validate_action_structure_reference(
    action_source: Option<u32>,
    structure: &PdfActionStructureDestination,
    objects: &crate::source_objects::NumberedObjects<'_>,
) -> Result<(), String> {
    let prefix = action_source
        .map(|source| format!("PDF action reference {source} 0 R: "))
        .unwrap_or_default();
    match structure {
        PdfActionStructureDestination::Inline { source, .. } => objects
            .resolve_structure_element(*source)
            .map(|_| ())
            .map_err(|error| format!("{prefix}/SD {source} 0 R: {error}")),
        PdfActionStructureDestination::Object(source) => {
            validate_structure_destination_object(*source, objects)
                .map_err(|error| format!("{prefix}/SD {source} 0 R: {error}"))
        }
    }
}

pub(super) struct Destination {
    pub page_index: usize,
    pub view: View,
}

pub(super) enum View {
    Start(latech_core::pdf_catalog::StartView),
    Fit,
    FitB,
    FitH(f64),
    FitV(f64),
    FitBH(f64),
    FitBV(f64),
    FitR([f64; 4]),
    Xyz([Option<f64>; 3]),
}

pub(super) struct Outline {
    pub title: Vec<u8>,
    pub target: LinkTarget,
    pub structure: Option<PdfDestinationKey>,
    pub action_structure: Option<PdfActionStructureDestination>,
    pub named_action_structure: Option<NamedActionStructure>,
    pub action_has_type: bool,
    pub action_next: Vec<ActionStep>,
    pub count: i32,
    pub validate_count: bool,
    pub flags: Option<u32>,
    pub color: Option<[f64; 3]>,
    pub structure_element: Option<OutlineStructureElement>,
}

pub(super) enum OutlineStructureElement {
    Reference(u32),
    Direct(PdfEntries),
    Named(ObjectName),
}

#[derive(Default)]
pub(super) struct DocumentView {
    pub mode: Option<PageMode>,
    pub open_action: Option<OpenAction>,
}

impl DocumentView {
    fn apply(&mut self, update: Self) {
        self.mode = update.mode.or(self.mode);
        if let Some(action) = update.open_action {
            self.open_action = Some(action);
        }
    }
}

pub(super) struct CatalogMark {
    pub links: CatalogLinks,
    pub language: Option<DocumentLanguage>,
    pub view: DocumentView,
    pub oc_properties: Option<OcPropertiesSource>,
    pub acro_form: Option<PostScriptAcroFormSource>,
}

enum AnnotationEntry {
    Link(Box<Link>),
    PostScript(Box<PostScriptAnnotation>),
    Generic(Annotation),
}

struct ArticleBeadMark {
    page_index: usize,
    rect: [f64; 4],
    key: PdfThreadKey,
    metadata: Option<BTreeMap<String, ArticleInfoValue>>,
}

fn collect_action_step_targets(step: &ActionStep, targets: &mut BTreeSet<ObjectName>) {
    if let ActionStep::PostScript(action) = step {
        if let Some(structure) = &action.named_action_structure {
            targets.insert(structure.target.clone());
        }
        for step in &action.next {
            collect_action_step_targets(step, targets);
        }
    }
}

fn collect_action_targets(steps: &[ActionStep], targets: &mut BTreeSet<ObjectName>) {
    for step in steps {
        collect_action_step_targets(step, targets);
    }
}

fn collect_postscript_named_targets(
    target: &LinkTarget,
    ocgs: &mut BTreeSet<ObjectName>,
    url_files: &mut BTreeSet<ObjectName>,
    form_fields: &mut BTreeSet<ObjectName>,
    named_actions: &mut BTreeSet<ObjectName>,
    named_beads: &mut BTreeSet<ObjectName>,
) {
    match target {
        LinkTarget::PostScriptSetOcgState(action) => {
            for (_, groups) in &action.changes {
                ocgs.extend(groups.iter().cloned());
            }
        }
        LinkTarget::PostScriptResetForm(action) => {
            form_fields.extend(action.fields.iter().cloned());
        }
        LinkTarget::PostScriptSubmitForm(action) => {
            if let PostScriptSubmitFormFile::Named(name) = &action.file {
                url_files.insert(name.clone());
            }
            form_fields.extend(action.fields.iter().cloned());
        }
        LinkTarget::Article(action) => {
            if let Some(ArticleBeadTarget::Indirect(name)) = &action.bead {
                named_beads.insert(name.clone());
            }
        }
        LinkTarget::PostScriptActionObject(name) => {
            named_actions.insert(name.clone());
        }
        _ => {}
    }
}

fn collect_action_step_named_targets(
    step: &ActionStep,
    ocgs: &mut BTreeSet<ObjectName>,
    url_files: &mut BTreeSet<ObjectName>,
    form_fields: &mut BTreeSet<ObjectName>,
    named_actions: &mut BTreeSet<ObjectName>,
    named_beads: &mut BTreeSet<ObjectName>,
) {
    match step {
        ActionStep::PostScript(action) => {
            collect_postscript_named_targets(
                &action.target,
                ocgs,
                url_files,
                form_fields,
                named_actions,
                named_beads,
            );
            for step in &action.next {
                collect_action_step_named_targets(
                    step,
                    ocgs,
                    url_files,
                    form_fields,
                    named_actions,
                    named_beads,
                );
            }
        }
        ActionStep::PostScriptObject(name) => {
            named_actions.insert(name.clone());
        }
        ActionStep::Core(_) => {}
    }
}

fn collect_action_named_targets(
    steps: &[ActionStep],
    ocgs: &mut BTreeSet<ObjectName>,
    url_files: &mut BTreeSet<ObjectName>,
    form_fields: &mut BTreeSet<ObjectName>,
    named_actions: &mut BTreeSet<ObjectName>,
    named_beads: &mut BTreeSet<ObjectName>,
) {
    for step in steps {
        collect_action_step_named_targets(
            step,
            ocgs,
            url_files,
            form_fields,
            named_actions,
            named_beads,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_parsed_mark_action_targets(
    action: &ParsedAction,
    targets: &mut BTreeSet<ObjectName>,
    ocgs: &mut BTreeSet<ObjectName>,
    url_files: &mut BTreeSet<ObjectName>,
    form_fields: &mut BTreeSet<ObjectName>,
    named_actions: &mut BTreeSet<ObjectName>,
    named_beads: &mut BTreeSet<ObjectName>,
) {
    if let Some(structure) = &action.named_action_structure {
        targets.insert(structure.target.clone());
    }
    collect_postscript_named_targets(
        &action.target,
        ocgs,
        url_files,
        form_fields,
        named_actions,
        named_beads,
    );
    for step in &action.next {
        collect_action_step_targets(step, targets);
        collect_action_step_named_targets(
            step,
            ocgs,
            url_files,
            form_fields,
            named_actions,
            named_beads,
        );
    }
}

#[derive(Default)]
pub(super) struct MarkWriter {
    annotations: Vec<(u32, AnnotationEntry)>,
    threads: ThreadTable,
    article_beads: Vec<ArticleBeadMark>,
    page_properties: Vec<(u32, BTreeMap<String, OcProperty>)>,
    destinations: BTreeMap<Vec<u8>, Destination>,
    numeric_destinations: BTreeMap<u32, Destination>,
    structure_destinations: BTreeMap<PdfDestinationKey, (StructureDestinationTarget, View)>,
    outlines: Vec<Outline>,
    info: BTreeMap<&'static str, Vec<u8>>,
    view: DocumentView,
    language: Option<DocumentLanguage>,
    optional_content: Option<Vec<u8>>,
    acro_form: Option<Vec<u8>>,
    structure: StructureTree,
    document_uuid: Option<DeviceUuid>,
}

impl MarkWriter {
    pub(super) fn collect(
        &mut self,
        marks: SourcePdfMarks,
        next: &mut u32,
        mut page: Option<(usize, &mut Vec<u8>)>,
    ) -> Result<(), String> {
        let first = self.annotations.len();
        let mut generic_ids = Vec::new();
        let mut link_ids = Vec::new();
        let mut thread_ids = Vec::new();
        if let Some(uuid) = marks.document_uuid {
            self.document_uuid = Some(uuid);
        }
        if !marks.coverage.is_empty() {
            let (index, _) = page.as_ref().ok_or("PDF paint outside a native page")?;
            self.structure.record_coverage(*index, marks.coverage);
        }
        for mark in marks.marks {
            match mark {
                PdfMark::Structure(mark) => {
                    if let StructureMark::Page {
                        index,
                        parents,
                        tabs,
                    } = &mark
                    {
                        let (_, body) = page
                            .as_mut()
                            .filter(|(p, _)| p == index)
                            .ok_or("pdfmark {ThisPage} requires its active native page")?;
                        put!(body, " /StructParents {parents}");
                        if *tabs {
                            body.extend_from_slice(b" /Tabs /S");
                        }
                    }
                    self.structure.collect(mark)?;
                }
                PdfMark::Link(link) => {
                    let id = match link.reserved_id {
                        Some(id) => id,
                        None => allocate_id(next)?,
                    };
                    if let Some(annotation) = &link.annotation {
                        let (page, _) = page
                            .as_ref()
                            .ok_or("PDF link emitted outside a native page")?;
                        self.structure
                            .record_annotation(annotation, id, *page, false)?;
                    }
                    self.annotations.push((id, AnnotationEntry::Link(link)));
                    link_ids.push(id);
                }
                PdfMark::Annotation(annotation) => {
                    let id = match annotation.reserved_id {
                        Some(id) => id,
                        None => allocate_id(next)?,
                    };
                    self.annotations
                        .push((id, AnnotationEntry::Generic(annotation)));
                    generic_ids.push(id);
                }
                PdfMark::PostScriptAnnotation(annotation) => {
                    let id = match annotation.reserved_id {
                        Some(id) => id,
                        None => allocate_id(next)?,
                    };
                    if let Some(named) = &annotation.annotation {
                        let (page_index, _) = page
                            .as_ref()
                            .ok_or("PDF annotation emitted outside a native page")?;
                        let widget = annotation.subtype.as_ref() == "Widget";
                        self.structure
                            .record_annotation(named, id, *page_index, widget)?;
                    }
                    self.annotations
                        .push((id, AnnotationEntry::PostScript(Box::new(annotation))));
                    generic_ids.push(id);
                }
                PdfMark::ThreadBead {
                    page_index,
                    rect,
                    bead,
                } => {
                    let active = page
                        .as_ref()
                        .map(|(index, _)| *index)
                        .ok_or("PDF thread bead emitted outside a native page")?;
                    if active != page_index {
                        return Err("PDF thread bead page does not match its active page".into());
                    }
                    let id = self.threads.add_bead(
                        bead.key.clone(),
                        bead.attributes.clone(),
                        page_index,
                        rect,
                        next,
                    )?;
                    thread_ids.push(id);
                }
                PdfMark::ArticleBead {
                    page_index,
                    rect,
                    key,
                    metadata,
                } => {
                    self.article_beads.push(ArticleBeadMark {
                        page_index,
                        rect,
                        key,
                        metadata,
                    });
                }
                PdfMark::Destination(name, destination) => {
                    if self.destinations.len() + self.numeric_destinations.len() >= 4095 {
                        return Err("PDF /Dests exceeds the 4095-name limit".into());
                    }
                    if self.destinations.insert(name, destination).is_some() {
                        return Err("duplicate pdfmark /DEST name".into());
                    }
                }
                PdfMark::NumericDestination(number, destination) => {
                    if self.destinations.len() + self.numeric_destinations.len() >= 4095 {
                        return Err("PDF /Dests exceeds the 4095-name limit".into());
                    }
                    if self
                        .numeric_destinations
                        .insert(number, destination)
                        .is_some()
                    {
                        return Err("duplicate pdfmark /DEST number".into());
                    }
                }
                PdfMark::StructureDestination { key, target, view } => {
                    if self.structure_destinations.len() >= 4095 {
                        return Err("PDF structure destinations exceed the 4095-name limit".into());
                    }
                    if self
                        .structure_destinations
                        .insert(key, (target, view))
                        .is_some()
                    {
                        return Err("duplicate PDF structure destination".into());
                    }
                }
                PdfMark::Outline(outline) => self.outlines.push(outline),
                PdfMark::Info(info) => self.info.extend(info),
                PdfMark::DocumentView(view) => self.view.apply(view),
                PdfMark::Catalog(CatalogMark {
                    links,
                    language,
                    view,
                    oc_properties,
                    acro_form,
                }) => {
                    self.structure.link_catalog(links)?;
                    if let Some(language) = language {
                        self.language = Some(language);
                    }
                    if let Some(oc_properties) = oc_properties {
                        self.structure.link_oc_properties(oc_properties)?;
                    }
                    if let Some(acro_form) = acro_form {
                        self.structure.link_acro_form(acro_form)?;
                    }
                    self.view.apply(view);
                }
                PdfMark::PageProperties { id, entries } => {
                    self.page_properties.push((id, entries));
                }
            }
        }

        let count = self.annotations.len() - first;
        if count > 0 || !thread_ids.is_empty() {
            let (_, body) = page.ok_or("PDF link emitted outside a native page")?;
            if count > 0 {
                if count > 8191 {
                    return Err("PDF /Annots exceeds the 8191-link page limit".into());
                }
                body.extend_from_slice(b" /Annots [");
                // pdfTeX emits generic annotations before links regardless of
                // source order, preserving creation order within each group.
                for &id in generic_ids.iter().chain(&link_ids) {
                    put!(body, " {id} 0 R");
                }
                body.extend_from_slice(b" ]");
            }
            if !thread_ids.is_empty() {
                body.extend_from_slice(b" /B [");
                for id in thread_ids {
                    put!(body, " {id} 0 R");
                }
                body.extend_from_slice(b" ]");
            }
        }
        Ok(())
    }

    fn register_thread_references(
        &self,
        threads: &mut ThreadTable,
        objects: &crate::source_objects::NumberedObjects<'_>,
        next: &mut u32,
        first_page_rect: Option<[f64; 4]>,
    ) -> Result<(), String> {
        let mut order: Vec<usize> = (0..self.annotations.len()).collect();
        order.sort_unstable_by_key(|&index| self.annotations[index].0);
        for index in order {
            match &self.annotations[index].1 {
                AnnotationEntry::Link(link) => {
                    let mut stack = BTreeSet::new();
                    scan_link_target_threads(
                        &link.target,
                        threads,
                        objects,
                        next,
                        first_page_rect,
                        &mut stack,
                        0,
                    )?;
                    for step in &link.action_next {
                        scan_mark_action_step_threads(
                            step,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                            0,
                        )?;
                    }
                    for item in &link.additional_actions {
                        scan_annotation_action_threads(
                            &item.action,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                            0,
                        )?;
                    }
                }
                AnnotationEntry::PostScript(annotation) => {
                    let mut stack = BTreeSet::new();
                    if let Some(action) = &annotation.action {
                        scan_parsed_mark_action_threads(
                            action,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                        )?;
                    }
                    for item in &annotation.additional_actions {
                        scan_parsed_mark_action_threads(
                            &item.action,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                        )?;
                    }
                }
                AnnotationEntry::Generic(annotation) => {
                    let mut stack = BTreeSet::new();
                    for action in &annotation.annotation.actions {
                        scan_annotation_action_threads(
                            action,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                            0,
                        )?;
                    }
                    for item in &annotation.annotation.additional_actions {
                        scan_annotation_action_threads(
                            &item.action,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                            0,
                        )?;
                    }
                }
            }
        }
        for outline in &self.outlines {
            let mut stack = BTreeSet::new();
            scan_link_target_threads(
                &outline.target,
                threads,
                objects,
                next,
                first_page_rect,
                &mut stack,
                0,
            )?;
            for step in &outline.action_next {
                scan_mark_action_step_threads(
                    step,
                    threads,
                    objects,
                    next,
                    first_page_rect,
                    &mut stack,
                    0,
                )?;
            }
        }
        if let Some(action) = &self.view.open_action {
            let mut stack = BTreeSet::new();
            match action {
                OpenAction::Action { action, .. } => scan_parsed_action_threads(
                    action,
                    threads,
                    objects,
                    next,
                    first_page_rect,
                    &mut stack,
                    0,
                )?,
                OpenAction::ActionObject(source) => scan_source_action_threads(
                    *source,
                    threads,
                    objects,
                    next,
                    first_page_rect,
                    &mut stack,
                    0,
                )?,
                OpenAction::GoTo(action) | OpenAction::GoToObject(action) => {
                    for step in &action.next {
                        scan_action_step_threads(
                            step,
                            threads,
                            objects,
                            next,
                            first_page_rect,
                            &mut stack,
                            0,
                        )?;
                    }
                }
                OpenAction::Page(_) | OpenAction::PostScriptActionObject(_) => {}
            }
        }
        for action in self.structure.actions() {
            let mut stack = BTreeSet::new();
            scan_link_target_threads(
                &action.target,
                threads,
                objects,
                next,
                first_page_rect,
                &mut stack,
                0,
            )?;
            for step in &action.next {
                scan_mark_action_step_threads(
                    step,
                    threads,
                    objects,
                    next,
                    first_page_rect,
                    &mut stack,
                    0,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        mut pdf: Pdf,
        pages: &[(u32, u32)],
        next: &mut u32,
        settings: &crate::PdfSettings,
        first_page_rect: Option<[f64; 4]>,
        objects: &crate::source_objects::NumberedObjects<'_>,
    ) -> Result<Vec<u8>, String> {
        let mut catalog = Vec::new();
        let mut explicit_metadata = self.structure.has_explicit_metadata();
        if let Some(native) = &settings.catalog {
            pdf.require_version(native.minimum_version(), r"\pdfcatalog")?;
            self.apply_catalog(native, objects)?;
            native.encode_direct_entries(&mut catalog)?;
            for (key, id) in objects.catalog_links(native)? {
                if self.structure.has_catalog_key(key) {
                    return Err(format!("duplicate catalog /{}", key.name()));
                }
                put!(catalog, " /{} {id} 0 R", key.name());
            }
            if let Some(reference) = native.metadata {
                if explicit_metadata {
                    return Err("duplicate catalog /Metadata".into());
                }
                let id = objects.resolve(reference.object)?;
                put!(catalog, " /Metadata {id} 0 R");
                explicit_metadata = true;
            }
            if let Some(properties) = self.optional_content.take() {
                if self.structure.has_oc_properties() {
                    return Err("duplicate catalog /OCProperties".into());
                }
                catalog.extend_from_slice(b" /OCProperties ");
                catalog.extend_from_slice(&properties);
            }
            if let Some(acro_form) = self.acro_form.take() {
                catalog.extend_from_slice(b" /AcroForm ");
                catalog.extend_from_slice(&acro_form);
            }
        }
        let mut article_pages: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for article in std::mem::take(&mut self.article_beads) {
            if pages.get(article.page_index).is_none() {
                return Err(format!(
                    "pdfmark /ARTICLE page {} has no shipped page",
                    article.page_index + 1
                ));
            }
            let id = self.threads.add_article_bead(
                article.key,
                article.metadata,
                article.page_index,
                article.rect,
                next,
            )?;
            article_pages
                .entry(article.page_index)
                .or_default()
                .push(id);
        }
        let mut threads = std::mem::take(&mut self.threads);
        self.register_thread_references(&mut threads, objects, next, first_page_rect)?;
        let threads_array_id = if threads.is_empty() {
            None
        } else {
            Some(allocate_id(next)?)
        };
        let mut structure_destination_ids = BTreeMap::new();
        let mut structure_destination_bodies = Vec::new();
        for (key, (target, view)) in std::mem::take(&mut self.structure_destinations) {
            let target_id = match target {
                StructureDestinationTarget::SourceObject(source) => objects
                    .resolve_structure_element(source)
                    .map_err(|detail| {
                        format!(
                            "PDF structure destination {}: {detail}",
                            destination_label(&key)
                        )
                    })?,
                StructureDestinationTarget::Page(index) => {
                    pages.get(index).map(|&(id, _)| id).ok_or_else(|| {
                        format!(
                            "PDF structure destination {} names a missing page",
                            destination_label(&key)
                        )
                    })?
                }
            };
            let id = allocate_id(next)?;
            structure_destination_ids.insert(key, id);
            structure_destination_bodies.push((id, target_id, view));
        }
        let mut numeric_objects = BTreeMap::new();
        for &number in self.numeric_destinations.keys() {
            numeric_objects.insert(number, allocate_id(next)?);
        }
        let named_outline_structure_elements: BTreeSet<ObjectName> = self
            .outlines
            .iter()
            .filter_map(|entry| match &entry.structure_element {
                Some(OutlineStructureElement::Named(name)) => Some(name.clone()),
                _ => None,
            })
            .collect();
        let mut named_action_targets = BTreeSet::new();
        let mut named_ocgs = BTreeSet::new();
        let mut named_url_files = BTreeSet::new();
        let mut named_form_fields = BTreeSet::new();
        let mut named_actions = BTreeSet::new();
        let mut named_beads = BTreeSet::new();
        let mut named_form_streams = BTreeSet::new();
        for (_, entry) in &self.annotations {
            match entry {
                AnnotationEntry::Link(link) => {
                    if let Some(structure) = &link.named_action_structure {
                        named_action_targets.insert(structure.target.clone());
                    }
                    collect_action_targets(&link.action_next, &mut named_action_targets);
                    collect_postscript_named_targets(
                        &link.target,
                        &mut named_ocgs,
                        &mut named_url_files,
                        &mut named_form_fields,
                        &mut named_actions,
                        &mut named_beads,
                    );
                    collect_action_named_targets(
                        &link.action_next,
                        &mut named_ocgs,
                        &mut named_url_files,
                        &mut named_form_fields,
                        &mut named_actions,
                        &mut named_beads,
                    );
                }
                AnnotationEntry::PostScript(annotation) => {
                    for appearance in annotation.appearances.values() {
                        appearance.collect_streams(&mut named_form_streams);
                    }
                    if let Some(action) = &annotation.action {
                        collect_parsed_mark_action_targets(
                            action,
                            &mut named_action_targets,
                            &mut named_ocgs,
                            &mut named_url_files,
                            &mut named_form_fields,
                            &mut named_actions,
                            &mut named_beads,
                        );
                    }
                    for item in &annotation.additional_actions {
                        collect_parsed_mark_action_targets(
                            &item.action,
                            &mut named_action_targets,
                            &mut named_ocgs,
                            &mut named_url_files,
                            &mut named_form_fields,
                            &mut named_actions,
                            &mut named_beads,
                        );
                    }
                }
                AnnotationEntry::Generic(_) => {}
            }
        }
        for outline in &self.outlines {
            if let Some(structure) = &outline.named_action_structure {
                named_action_targets.insert(structure.target.clone());
            }
            collect_action_targets(&outline.action_next, &mut named_action_targets);
            collect_postscript_named_targets(
                &outline.target,
                &mut named_ocgs,
                &mut named_url_files,
                &mut named_form_fields,
                &mut named_actions,
                &mut named_beads,
            );
            collect_action_named_targets(
                &outline.action_next,
                &mut named_ocgs,
                &mut named_url_files,
                &mut named_form_fields,
                &mut named_actions,
                &mut named_beads,
            );
        }
        if let Some(OpenAction::PostScriptActionObject(name)) = &self.view.open_action {
            named_actions.insert(name.clone());
        }
        let open_action_structure = self
            .view
            .open_action
            .as_ref()
            .and_then(OpenAction::structure_target)
            .cloned();
        let mut named_content_properties: BTreeSet<ObjectName> = BTreeSet::new();
        let mut inline_content_properties: Vec<&InlineOcProperty> = Vec::new();
        for (_, entries) in &self.page_properties {
            for property in entries.values() {
                match property {
                    OcProperty::Named(name) => {
                        named_content_properties.insert(name.clone());
                    }
                    OcProperty::Inline(property) => {
                        inline_content_properties.push(property.as_ref());
                    }
                }
            }
        }
        if !named_content_properties.is_empty() || !inline_content_properties.is_empty() {
            pdf.require_version(latech_core::PdfVersion::V1_5, "pdfmark /OC marked content")?;
        }
        let prepared_structure = self.structure.finish(
            &mut pdf,
            pages,
            next,
            &mut catalog,
            open_action_structure.as_ref(),
            &named_outline_structure_elements,
            &named_action_targets,
            &named_ocgs,
            &named_content_properties,
            &inline_content_properties,
            &named_url_files,
            &named_form_fields,
            &named_actions,
            &named_beads,
            &named_form_streams,
        )?;
        let structure_id = prepared_structure.finish().structure_target;
        let named_targets = prepared_structure.finish().named_targets.clone();
        let mut body = Vec::new();
        // Page /Annots arrays keep display order. Object bodies must be sequential.
        self.annotations.sort_unstable_by_key(|(id, _)| *id);
        let annotations = std::mem::take(&mut self.annotations);
        enum FinishSlot {
            Annotation(usize),
            Thread(ThreadSlot),
            PageProperties(usize),
        }
        let mut slots: Vec<(u32, FinishSlot)> = Vec::new();
        for (index, (id, _)) in annotations.iter().enumerate() {
            slots.push((*id, FinishSlot::Annotation(index)));
        }
        for (id, slot) in threads.slots() {
            slots.push((id, FinishSlot::Thread(slot)));
        }
        for (index, (id, _)) in self.page_properties.iter().enumerate() {
            slots.push((*id, FinishSlot::PageProperties(index)));
        }
        slots.sort_unstable_by_key(|(id, _)| *id);
        for (slot_id, slot) in slots {
            let index = match slot {
                FinishSlot::Thread(thread_slot) => {
                    threads.write_slot(thread_slot, &mut pdf, pages, objects)?;
                    continue;
                }
                FinishSlot::PageProperties(index) => {
                    let (_, entries) = &self.page_properties[index];
                    body.clear();
                    body.extend_from_slice(b"<<");
                    for (resource, property) in entries {
                        match property {
                            OcProperty::Named(name) => {
                                let target = named_targets.get(name).copied().ok_or_else(|| {
                                    format!(
                                        "undefined pdfmark /OC marked-content property reference {name}"
                                    )
                                })?;
                                put!(body, " /{resource} {target} 0 R");
                            }
                            OcProperty::Inline(property) => {
                                body.extend_from_slice(b" /");
                                body.extend_from_slice(
                                    crate::pdf_name_bytes(resource.as_bytes()).as_bytes(),
                                );
                                body.push(b' ');
                                property.write(&mut body, &|name| named_targets[name])?;
                            }
                        }
                    }
                    body.extend_from_slice(b" >>\n");
                    pdf.object(slot_id, &body);
                    continue;
                }
                FinishSlot::Annotation(index) => index,
            };
            let (_, entry) = &annotations[index];
            body.clear();
            match entry {
                AnnotationEntry::Link(link) => {
                    body.extend_from_slice(b"<< /Type /Annot /Subtype /");
                    body.extend_from_slice(link.subtype.name().as_bytes());
                    body.extend_from_slice(b" /Rect ");
                    numbers(&mut body, link.rect);
                    if let Some(border) = link.border {
                        body.extend_from_slice(b" /Border ");
                        numbers(&mut body, border);
                    }
                    if let Some(color) = link.color {
                        body.extend_from_slice(b" /C ");
                        numbers(&mut body, color);
                    }
                    if let Some(highlight) = link.highlight {
                        put!(body, " /H /{highlight}");
                    }
                    if let Some(flags) = link.flags {
                        put!(body, " /F {flags}");
                    }
                    if let Some(contents) = &link.contents {
                        body.extend_from_slice(b" /Contents ");
                        string(&mut body, contents);
                    }
                    if let Some(entries) = &link.entries {
                        let entries = entries.encode(|source| objects.resolve(source))?;
                        body.extend_from_slice(&entries);
                    }
                    let struct_parent = match (link.annotation.as_ref(), link.struct_parent) {
                        (Some(annotation), None) => annotation.struct_parent,
                        (None, Some(parent)) => Some(parent),
                        (None, None) => None,
                        (Some(_), Some(_)) => {
                            return Err("duplicate PDF annotation /StructParent".into());
                        }
                    };
                    if let Some(parent) = struct_parent {
                        put!(body, " /StructParent {parent}");
                    }
                    if matches!(link.target, LinkTarget::NoAction) {
                        if link.structure.is_some()
                            || link.action_structure.is_some()
                            || link.named_action_structure.is_some()
                            || link.action_has_type
                            || !link.action_next.is_empty()
                        {
                            return Err(
                                "PDF annotation action attributes require an /A action".into()
                            );
                        }
                    } else {
                        let structure_id = link
                            .structure
                            .as_ref()
                            .map(|key| {
                                structure_destination_ids.get(key).copied().ok_or_else(|| {
                                    format!(
                                        "undefined PDF structure destination {}",
                                        destination_label(key)
                                    )
                                })
                            })
                            .transpose()?;
                        link.target.write(
                            &mut body,
                            pages,
                            &self.destinations,
                            &numeric_objects,
                            structure_id,
                            link.action_structure.as_ref(),
                            link.named_action_structure.as_ref(),
                            link.action_has_type,
                            &link.action_next,
                            &threads,
                            objects,
                            &named_targets,
                        )?;
                    }
                    write_additional_actions(
                        &mut body,
                        &link.additional_actions,
                        pages,
                        &self.destinations,
                        &numeric_objects,
                        &threads,
                        objects,
                        &named_targets,
                    )?;
                }
                AnnotationEntry::PostScript(annotation) => {
                    body.extend_from_slice(b"<< /Type /Annot /Subtype /");
                    body.extend_from_slice(
                        crate::pdf_name_bytes(annotation.subtype.as_bytes()).as_bytes(),
                    );
                    body.extend_from_slice(b" /Rect ");
                    numbers(&mut body, annotation.rect);
                    if let Some(border) = annotation.border {
                        body.extend_from_slice(b" /Border ");
                        numbers(&mut body, border);
                    }
                    if let Some(color) = annotation.color {
                        body.extend_from_slice(b" /C ");
                        numbers(&mut body, color);
                    }
                    for (key, value) in &annotation.entries {
                        body.extend_from_slice(b" /");
                        body.extend_from_slice(crate::pdf_name_bytes(key.as_bytes()).as_bytes());
                        body.push(b' ');
                        body.extend_from_slice(value);
                    }
                    if annotation.page_reference {
                        let &(page_id, _) = pages.get(annotation.page_index).ok_or_else(|| {
                            format!(
                                "PDF annotation /P references missing page {}",
                                annotation.page_index + 1
                            )
                        })?;
                        put!(body, " /P {page_id} 0 R");
                    }
                    if !annotation.appearances.is_empty() {
                        body.extend_from_slice(b" /AP <<");
                        for (entry, appearance) in &annotation.appearances {
                            body.extend_from_slice(b" /");
                            body.extend_from_slice(
                                crate::pdf_name_bytes(entry.as_bytes()).as_bytes(),
                            );
                            body.push(b' ');
                            crate::pdfmark::forms::write_appearance(
                                &mut body,
                                appearance,
                                |name| named_targets.get(name).copied(),
                            )?;
                        }
                        body.extend_from_slice(b" >>");
                    }
                    if let Some(named) = &annotation.annotation
                        && let Some(parent) = named.struct_parent
                    {
                        put!(body, " /StructParent {parent}");
                    }
                    if let Some(action) = &annotation.action {
                        body.extend_from_slice(b" /A ");
                        write_postscript_annotation_action(
                            &mut body,
                            action,
                            pages,
                            &self.destinations,
                            &numeric_objects,
                            &threads,
                            objects,
                            &named_targets,
                        )?;
                    }
                    if !annotation.additional_actions.is_empty() {
                        body.extend_from_slice(b" /AA <<");
                        for item in &annotation.additional_actions {
                            body.extend_from_slice(b" /");
                            body.extend_from_slice(
                                crate::pdf_name_bytes(item.event.as_bytes()).as_bytes(),
                            );
                            body.push(b' ');
                            write_postscript_annotation_action(
                                &mut body,
                                &item.action,
                                pages,
                                &self.destinations,
                                &numeric_objects,
                                &threads,
                                objects,
                                &named_targets,
                            )?;
                        }
                        body.extend_from_slice(b" >>");
                    }
                }
                AnnotationEntry::Generic(annotation) => {
                    body.extend_from_slice(b"<< /Type /Annot");
                    let entries = annotation
                        .annotation
                        .entries
                        .encode(|source| objects.resolve(source))?;
                    body.extend_from_slice(&entries);
                    for action in &annotation.annotation.actions {
                        body.extend_from_slice(b" /A ");
                        write_annotation_action(
                            &mut body,
                            action,
                            pages,
                            &self.destinations,
                            &numeric_objects,
                            &threads,
                            objects,
                            &named_targets,
                        )?;
                    }
                    for group in &annotation.annotation.additional_action_groups {
                        write_additional_actions(
                            &mut body,
                            group,
                            pages,
                            &self.destinations,
                            &numeric_objects,
                            &threads,
                            objects,
                            &named_targets,
                        )?;
                    }
                    body.extend_from_slice(b" /Rect ");
                    numbers(&mut body, annotation.rect);
                }
            }
            body.extend_from_slice(b" >>\n");
            pdf.object(slot_id, &body);
        }
        if let Some(id) = threads_array_id {
            threads.write_array(id, &mut pdf);
        }
        for (id, target_id, view) in structure_destination_bodies {
            body.clear();
            view.write_on(&mut body, target_id);
            body.push(b'\n');
            pdf.object(id, &body);
        }
        for (&number, &id) in &numeric_objects {
            let destination = self
                .numeric_destinations
                .get(&number)
                .expect("allocated numeric destination");
            body.clear();
            destination.write(&mut body, pages)?;
            body.push(b'\n');
            pdf.object(id, &body);
        }

        prepared_structure.write(
            &mut pdf,
            pages,
            &self.destinations,
            &numeric_objects,
            &threads,
            objects,
            &named_targets,
        )?;
        if !explicit_metadata && let Some(uuid) = self.document_uuid {
            uuid.write_xmp(&mut pdf, &mut catalog, next)?;
        }
        if !self.destinations.is_empty() {
            let id = allocate_id(next)?;
            body.clear();
            body.extend_from_slice(b"<< /Names [");
            for (name, destination) in &self.destinations {
                body.push(b' ');
                string(&mut body, name);
                body.push(b' ');
                destination.write(&mut body, pages)?;
            }
            body.extend_from_slice(b" ] >>\n");
            pdf.object(id, &body);
            put!(catalog, " /Names << /Dests {id} 0 R >>");
        }

        if !self.outlines.is_empty() {
            let root = outline::write(
                &mut pdf,
                next,
                &self.outlines,
                pages,
                &self.destinations,
                &numeric_objects,
                &structure_destination_ids,
                &named_targets,
                &threads,
                objects,
            )?;
            put!(catalog, " /Outlines {root} 0 R");
        }
        if let Some(id) = threads_array_id {
            put!(catalog, " /Threads {id} 0 R");
        }
        if let Some(mode) = self.view.mode {
            put!(catalog, " /PageMode /{}", mode.name());
        }
        if let Some(language) = self.language {
            catalog.extend_from_slice(b" /Lang ");
            string(&mut catalog, language.as_bytes());
        }
        if let Some(action) = self.view.open_action.take() {
            catalog.extend_from_slice(b" /OpenAction ");
            action.write(
                &mut catalog,
                pages,
                &self.destinations,
                &numeric_objects,
                structure_id,
                &threads,
                objects,
                &named_targets,
                next,
                &mut pdf,
            )?;
        }

        let info_id = if self.info.is_empty() && settings.info.is_none() {
            None
        } else {
            let id = allocate_id(next)?;
            body.clear();
            body.extend_from_slice(b"<<");
            if let Some(native) = &settings.info {
                write_info(
                    &mut body,
                    native,
                    &self.info,
                    pdf.version,
                    settings.suppress_ptex_info,
                )?;
            }
            for (key, value) in self.info {
                put!(body, " /{key} ");
                string(&mut body, &value);
            }
            body.extend_from_slice(b" >>\n");
            pdf.object_at_level(id, &body, latech_core::PdfObjectCompression::DocumentInfo);
            Some(id)
        };
        for (page_index, bead_ids) in article_pages {
            let page_id = pages[page_index].0;
            let mut entries = b" /B [".to_vec();
            for id in bead_ids {
                put!(entries, " {id} 0 R");
            }
            entries.extend_from_slice(b" ]");
            pdf.extend_object(page_id, &entries)?;
        }
        pdf.extend_catalog(&catalog);
        pdf.finish_with_info(info_id)
    }
}

fn destination_label(key: &PdfDestinationKey) -> String {
    match key {
        PdfDestinationKey::Named(name) => {
            format!("name{:?}", String::from_utf8_lossy(name))
        }
        PdfDestinationKey::Numeric(number) => format!("num{number}"),
    }
}

fn write_pdf_page_destination(
    out: &mut Vec<u8>,
    page_index: usize,
    view: &StartView,
    pages: &[(u32, u32)],
) -> Result<(), String> {
    match pages.get(page_index) {
        Some(&(id, _)) => {
            View::Start(view.clone()).write_on(out, id);
            Ok(())
        }
        None => {
            let &(id, _) = pages.first().ok_or_else(|| {
                format!(
                    "PDF page destination references missing page {} with no shipped pages",
                    page_index + 1
                )
            })?;
            View::Fit.write_on(out, id);
            Ok(())
        }
    }
}

fn write_info(
    out: &mut Vec<u8>,
    native: &latech_core::PdfInfo,
    marks: &BTreeMap<&str, Vec<u8>>,
    version: latech_core::PdfVersion,
    suppress_ptex_info: i64,
) -> Result<(), String> {
    let defaults = || {
        native
            .defaults(version)
            .filter(|(key, _)| !marks.contains_key(key))
            .filter(|(key, _)| {
                suppressed_ptex_info_bit(key).is_none_or(|bit| suppress_ptex_info & bit == 0)
            })
    };
    if marks.len() + native.strings().len() + defaults().count() + 1 > 4095 {
        return Err("PDF information dictionary exceeds 4095 entries".into());
    }
    for (key, bytes) in native.strings() {
        let name = crate::pdf_name_bytes(key);
        if marks.contains_key(name.as_str()) {
            return Err(format!("duplicate PDF document information /{name}"));
        }
        let field = format!(r"\pdfinfo /{name}");
        put!(out, " /{name} ");
        if matches!(key, b"CreationDate" | b"ModDate") {
            let date = date::PdfDate::new(bytes, &field)?;
            string(out, date.as_bytes());
        } else {
            text::PdfTextString::new(bytes, &field)?.write(out);
        }
    }
    for (key, value) in defaults() {
        put!(out, " /{key} ");
        string(out, value.as_bytes());
    }
    put!(out, " /Trapped /{}", native.trapped());
    Ok(())
}

fn suppressed_ptex_info_bit(key: &str) -> Option<i64> {
    match key {
        "PTEX.Fullbanner" | "PTEX_Fullbanner" => Some(1),
        _ => None,
    }
}

impl Destination {
    fn write(&self, out: &mut Vec<u8>, pages: &[(u32, u32)]) -> Result<(), String> {
        let &(page_id, _) = pages
            .get(self.page_index)
            .ok_or_else(|| format!("pdfmark references missing page {}", self.page_index + 1))?;
        self.view.write_on(out, page_id);
        Ok(())
    }
}

impl View {
    fn write_on(&self, out: &mut Vec<u8>, target: u32) {
        put!(out, "[{target} 0 R");
        match self {
            View::Start(view) => {
                out.push(b' ');
                out.extend_from_slice(view.encoded());
            }
            View::Fit => out.extend_from_slice(b" /Fit"),
            View::FitB => out.extend_from_slice(b" /FitB"),
            View::FitH(y) => put!(out, " /FitH {y}"),
            View::FitV(x) => put!(out, " /FitV {x}"),
            View::FitBH(y) => put!(out, " /FitBH {y}"),
            View::FitBV(x) => put!(out, " /FitBV {x}"),
            View::FitR([left, bottom, right, top]) => {
                put!(out, " /FitR {left} {bottom} {right} {top}");
            }
            View::Xyz(components) => {
                out.extend_from_slice(b" /XYZ");
                for v in components {
                    if let Some(v) = v {
                        put!(out, " {v:.10}");
                    } else {
                        out.extend_from_slice(b" null");
                    }
                }
            }
        }
        out.push(b']');
    }
}

fn numbers<const N: usize>(out: &mut Vec<u8>, values: [f64; N]) {
    out.push(b'[');
    for value in values {
        put!(out, " {value:.10}");
    }
    out.extend_from_slice(b" ]");
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for &byte in bytes {
        out.extend_from_slice(&[HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
    }
    out.push(b'>');
}
