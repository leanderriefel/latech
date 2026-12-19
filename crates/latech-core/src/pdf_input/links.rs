//! Decode supported PDF attributes into typed links. Raw dictionary fragments
//! never reach the PDF writer.

use super::annotations::{PdfAnnotationAdditionalAction, parse_additional_actions};
use super::catalog::source_structure_destination;
use super::objects::PdfEntries;
use super::syntax::{Dictionary, SourceRef};
use super::threads::{PdfThreadAction, PdfThreadDestination};
use super::{Budget, PdfResult, Syntax, Value};
use crate::Origin;
use crate::pdf_catalog::StartView;
use std::rc::Rc;

const MAX_ACTION_DEPTH: usize = 16;
const MAX_ACTION_NEXT_STEPS: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PdfUriTarget {
    pub uri: Rc<[u8]>,
    pub is_map: bool,
}

impl PdfUriTarget {
    pub(crate) fn payload_len(&self) -> usize {
        self.uri.len() + usize::from(self.is_map) * 8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfLaunchOperation {
    Open,
    Print,
}

impl PdfLaunchOperation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Print => "Print",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PdfLaunchWin {
    pub file: Option<Rc<[u8]>>,
    pub parameter: Option<Rc<[u8]>>,
    pub operation: Option<PdfLaunchOperation>,
}

#[derive(Clone, Debug)]
pub struct PdfLaunchTarget {
    pub file: PdfRemoteFile,
    pub new_window: Option<bool>,
    pub win: Option<PdfLaunchWin>,
}

impl PdfLaunchTarget {
    pub(crate) fn payload_len(&self) -> usize {
        let file = match &self.file {
            PdfRemoteFile::Direct(file) => file.len(),
            PdfRemoteFile::Object(source) => format!("{source} 0 R").len(),
        };
        file + usize::from(self.new_window.is_some()) * 8
            + self.win.as_ref().map_or(0, |win| {
                win.file.as_ref().map_or(0, |file| file.len())
                    + win
                        .parameter
                        .as_ref()
                        .map_or(0, |parameter| parameter.len())
                    + usize::from(win.operation.is_some()) * 8
                    + 12
            })
    }
}

#[derive(Clone, Debug)]
pub enum PdfJavaScriptSource {
    String(Rc<[u8]>),
    /// A generation-zero reference to an emitted string or stream object.
    Object(u32),
}

impl PdfJavaScriptSource {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::String(script) => script.len(),
            Self::Object(source) => format!("{source} 0 R").len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfJavaScriptAction {
    pub script: PdfJavaScriptSource,
}

impl PdfJavaScriptAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.script.payload_len() + 16
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOcgStateOperation {
    On,
    Off,
    Toggle,
}

impl PdfOcgStateOperation {
    pub fn name(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
            Self::Toggle => "Toggle",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfOcgStateChange {
    pub operation: PdfOcgStateOperation,
    /// Generation-zero references to emitted optional content group objects.
    pub groups: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct PdfSetOcgStateAction {
    pub changes: Vec<PdfOcgStateChange>,
    pub preserve_rb: Option<bool>,
}

impl PdfSetOcgStateAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.changes
            .iter()
            .map(|change| {
                change.operation.name().len()
                    + change
                        .groups
                        .iter()
                        .map(|source| format!("{source} 0 R").len())
                        .sum::<usize>()
                    + 2
            })
            .sum::<usize>()
            + usize::from(self.preserve_rb.is_some()) * 16
    }
}

#[derive(Clone, Debug)]
pub struct PdfResetFormAction {
    /// Generation-zero references to emitted form field objects.
    pub fields: Vec<u32>,
    /// 0 includes only /Fields entries, 1 excludes them.
    pub flags: Option<u32>,
}

impl PdfResetFormAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.fields
            .iter()
            .map(|source| format!("{source} 0 R").len())
            .sum::<usize>()
            + usize::from(self.flags.is_some()) * 8
            + 16
    }
}

#[derive(Clone, Debug)]
pub struct PdfSubmitFormAction {
    pub file: PdfSubmitFormFile,
    /// Generation-zero references to emitted form field objects.
    pub fields: Vec<u32>,
    pub flags: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum PdfSubmitFormFile {
    /// A direct URL file specification string emitted with `/FS /URL`.
    Direct(Rc<[u8]>),
    /// Generation-zero reference to an emitted URL file specification object.
    Object(u32),
}

impl PdfSubmitFormFile {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::Direct(file) => file.len() + 24,
            Self::Object(source) => format!("{source} 0 R").len() + 12,
        }
    }
}

impl PdfSubmitFormAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.file.payload_len()
            + self
                .fields
                .iter()
                .map(|source| format!("{source} 0 R").len())
                .sum::<usize>()
            + usize::from(self.flags.is_some()) * 8
            + 16
    }
}

#[derive(Clone, Debug)]
pub enum PdfActionStep {
    Inline(Box<PdfAction>),
    Object(u32),
}

impl PdfActionStep {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::Inline(action) => action.payload_len() + 2,
            Self::Object(source) => format!("{source} 0 R").len(),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PdfDestinationKey {
    Named(Rc<[u8]>),
    Numeric(u32),
}

#[derive(Clone, Debug)]
pub enum PdfActionStructureDestination {
    Inline { source: u32, view: StartView },
    Object(u32),
}

impl PdfActionStructureDestination {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::Inline { source, view } => format!("{source} 0 R").len() + view.encoded().len(),
            Self::Object(source) => format!("{source} 0 R").len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfAction {
    pub target: PdfLinkTarget,
    pub structure: Option<PdfActionStructureDestination>,
    pub next: Vec<PdfActionStep>,
}

impl PdfAction {
    pub(crate) fn payload_len(&self) -> usize {
        self.target.payload_len()
            + self
                .structure
                .as_ref()
                .map_or(0, |structure| structure.payload_len())
            + self
                .next
                .iter()
                .map(PdfActionStep::payload_len)
                .sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfLinkSubtype {
    Link,
    Widget,
}

impl PdfLinkSubtype {
    pub fn name(self) -> &'static str {
        match self {
            Self::Link => "Link",
            Self::Widget => "Widget",
        }
    }
}

#[derive(Clone, Debug)]
pub enum PdfLinkTarget {
    /// A widget annotation without an `/A` entry.
    NoAction,
    GoTo(Rc<[u8]>),
    GoToNumber(u32),
    GoToPage(PdfPageDestination),
    GoToSourcePage {
        source: u32,
        view: StartView,
    },
    GoToDestinationObject(u32),
    GoToRemote(PdfRemoteTarget),
    /// An indirect `/A <object> 0 R` reference validated by the PDF writer.
    ActionObject(u32),
    Uri(PdfUriTarget),
    Launch(PdfLaunchTarget),
    JavaScript(PdfJavaScriptAction),
    SetOcgState(PdfSetOcgStateAction),
    ResetForm(PdfResetFormAction),
    SubmitForm(PdfSubmitFormAction),
    Thread(PdfThreadAction),
    Viewer(PdfViewerAction),
}

impl PdfLinkTarget {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            Self::NoAction => 0,
            Self::GoTo(name) => name.len(),
            Self::GoToNumber(number) => format!("num{number}").len(),
            Self::GoToPage(destination) => {
                format!("page{}", destination.index).len() + destination.view.encoded().len()
            }
            Self::GoToSourcePage { source, view } => {
                format!("{source} 0 R").len() + view.encoded().len()
            }
            Self::GoToDestinationObject(source) => format!("{source} 0 R").len(),
            Self::GoToRemote(remote) => remote.payload_len(),
            Self::ActionObject(source) => format!("{source} 0 R").len(),
            Self::Uri(uri) => uri.payload_len(),
            Self::Launch(launch) => launch.payload_len(),
            Self::JavaScript(action) => action.payload_len(),
            Self::SetOcgState(action) => action.payload_len(),
            Self::ResetForm(action) => action.payload_len(),
            Self::SubmitForm(action) => action.payload_len(),
            Self::Thread(action) => action.payload_len(),
            Self::Viewer(action) => action.name().len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfPageDestination {
    /// Zero-based physical page index.
    pub index: u32,
    pub view: StartView,
}

#[derive(Clone, Debug)]
pub struct PdfRemoteTarget {
    pub file: PdfRemoteFile,
    pub destination: PdfRemoteDestination,
    pub new_window: Option<bool>,
    pub structure: Option<PdfRemoteStructureDestination>,
}

#[derive(Clone, Debug)]
pub enum PdfRemoteFile {
    Direct(Rc<[u8]>),
    Object(u32),
}

#[derive(Clone, Debug)]
pub enum PdfRemoteDestination {
    Named(Rc<[u8]>),
    Page { index: u32, view: StartView },
    Object(u32),
}

#[derive(Clone, Debug)]
pub struct PdfRemoteStructureDestination {
    pub id: Rc<[u8]>,
    pub view: StartView,
}

impl PdfRemoteTarget {
    pub(crate) fn payload_len(&self) -> usize {
        let file = match &self.file {
            PdfRemoteFile::Direct(file) => file.len(),
            PdfRemoteFile::Object(source) => format!("{source} 0 R").len(),
        };
        file + match &self.destination {
            PdfRemoteDestination::Named(name) => name.len(),
            PdfRemoteDestination::Page { view, .. } => view.encoded().len() + 8,
            PdfRemoteDestination::Object(source) => format!("{source} 0 R").len(),
        } + self.structure.as_ref().map_or(0, |structure| {
            structure.id.len() + structure.view.encoded().len() + 4
        }) + usize::from(self.new_window.is_some())
    }
}

/// A PDF /Named action asks the viewer to run a command. It does not
/// refer to a destination in the document's name tree.
#[derive(Clone, Copy, Debug)]
pub enum PdfViewerAction {
    GoToPage,
    GoBack,
    Find,
    GoForward,
}

impl PdfViewerAction {
    fn from_name(name: &[u8]) -> Option<Self> {
        [Self::GoToPage, Self::GoBack, Self::Find, Self::GoForward]
            .into_iter()
            .find(|action| action.name().as_bytes() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GoToPage => "GoToPage",
            Self::GoBack => "GoBack",
            Self::Find => "Find",
            Self::GoForward => "GoForward",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PdfLink {
    pub source_id: u32,
    pub subtype: PdfLinkSubtype,
    pub target: PdfLinkTarget,
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub highlight: Option<&'static str>,
    pub flags: Option<u32>,
    pub contents: Option<Rc<[u8]>>,
    pub struct_parent: Option<u32>,
    pub structure: Option<PdfDestinationKey>,
    pub action_structure: Option<PdfActionStructureDestination>,
    pub action_next: Vec<PdfActionStep>,
    pub entries: Option<PdfEntries>,
    pub additional_actions: Vec<PdfAnnotationAdditionalAction>,
}

#[derive(Clone, Debug)]
pub struct PdfOutline {
    pub title: Rc<[u8]>,
    pub target: PdfOutlineTarget,
    /// Source origin retained for fallback diagnostics.
    pub origin: Option<Origin>,
    /// Optional structure destination referenced in addition to the regular target.
    pub structure: Option<PdfDestinationKey>,
    pub action_structure: Option<PdfActionStructureDestination>,
    pub action_next: Vec<PdfActionStep>,
    /// Signed number of immediate children in the following entries.
    pub count: i32,
    pub flags: Option<u32>,
    pub color: Option<[f64; 3]>,
    pub structure_element: Option<PdfOutlineStructureElement>,
}

#[derive(Clone, Debug)]
pub enum PdfOutlineStructureElement {
    /// Generation-zero reference to an emitted /StructElem object.
    Reference(u32),
    /// Direct /StructElem dictionary whose references are relocated inline.
    Direct(PdfEntries),
}

#[derive(Clone, Debug)]
pub enum PdfOutlineTarget {
    Named(Rc<[u8]>),
    Numeric(u32),
    Page(PdfPageDestination),
    GoToSourcePage { source: u32, view: StartView },
    GoToDestinationObject(u32),
    Remote(PdfRemoteTarget),
    Uri(PdfUriTarget),
    Launch(PdfLaunchTarget),
    JavaScript(PdfJavaScriptAction),
    SetOcgState(PdfSetOcgStateAction),
    ResetForm(PdfResetFormAction),
    SubmitForm(PdfSubmitFormAction),
    Thread(PdfThreadAction),
    Viewer(PdfViewerAction),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn outline(
    attributes: &[u8],
    target: PdfOutlineTarget,
    structure: Option<PdfDestinationKey>,
    action_structure: Option<PdfActionStructureDestination>,
    action_next: Vec<PdfActionStep>,
    count: i32,
    title: &[u8],
    budget: &mut Budget,
) -> PdfResult<PdfOutline> {
    let literal;
    let bytes = if title.starts_with(b"<") && title.ends_with(b">") {
        title
    } else {
        literal = [b"(".as_slice(), title, b")"].concat();
        &literal
    };
    let mut input = Syntax::new(bytes, 0);
    let title = match input.value(budget)? {
        Value::String(title) if input.offset == bytes.len() => title,
        _ => return Err("invalid PDF outline title".into()),
    };
    let mut outline = PdfOutline {
        title,
        target,
        origin: None,
        structure,
        action_structure,
        action_next,
        count,
        flags: None,
        color: None,
        structure_element: None,
    };
    let fields = Syntax::new(attributes, 0).attribute_entries(budget)?;
    for (key, value) in fields.entries() {
        match key.as_ref() {
            b"F" => outline.flags = Some(flags(value)?),
            b"C" => outline.color = Some(rgb(value)?),
            b"SE" => {
                outline.structure_element = Some(match value {
                    Value::Ref(reference) => PdfOutlineStructureElement::Reference(
                        source_object_ref(*reference, "PDF outline /SE reference")?,
                    ),
                    Value::Dict(dictionary) => PdfOutlineStructureElement::Direct(
                        direct_outline_structure_element(dictionary.clone(), budget)?,
                    ),
                    _ => {
                        return Err(
                            "PDF outline /SE requires an indirect reference or direct dictionary"
                                .into(),
                        );
                    }
                });
            }
            _ => return Err("unsupported PDF outline attribute".into()),
        }
    }
    Ok(outline)
}

fn direct_outline_structure_element(
    dictionary: Dictionary<SourceRef>,
    budget: &mut Budget,
) -> PdfResult<PdfEntries> {
    if !matches!(
        dictionary.get(b"Type"),
        Some(Value::Name(kind)) if kind.as_ref() == b"StructElem"
    ) {
        return Err("PDF outline /SE dictionary requires /Type /StructElem".into());
    }
    if !matches!(
        dictionary.get(b"S"),
        Some(Value::Name(role)) if !role.is_empty()
    ) {
        return Err("PDF outline /SE dictionary requires a nonempty /S role name".into());
    }
    match dictionary.get(b"P") {
        Some(Value::Ref(reference)) if reference.generation == 0 && reference.number != 0 => {}
        Some(Value::Ref(_)) => {
            return Err("PDF outline /SE dictionary /P reference requires generation zero".into());
        }
        _ => return Err("PDF outline /SE dictionary requires a /P reference".into()),
    }
    PdfEntries::from_dictionary(dictionary, None, budget)
}

fn rgb(value: &Value) -> PdfResult<[f64; 3]> {
    let values = triple(value)?;
    if values.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err("PDF color components must be in 0..1".into());
    }
    Ok(values)
}

fn triple(value: &Value) -> PdfResult<[f64; 3]> {
    if let Value::Array(values) = value
        && let [a, b, c] = values.as_ref()
        && let [Some(a), Some(b), Some(c)] = [a, b, c].map(Value::numeric)
        && [a, b, c].iter().all(|n| n.is_finite())
    {
        return Ok([a, b, c]);
    }
    Err("expected exactly three numbers in a PDF link array".into())
}

fn flags(value: &Value) -> PdfResult<u32> {
    value
        .integer()
        .and_then(|f| u32::try_from(f).ok())
        .ok_or_else(|| "invalid PDF link flags".into())
}

pub(crate) struct LinkAttributes {
    pub subtype: Option<PdfLinkSubtype>,
    pub target: Option<PdfLinkTarget>,
    pub border: Option<[f64; 3]>,
    pub color: Option<[f64; 3]>,
    pub highlight: Option<&'static str>,
    pub flags: Option<u32>,
    pub contents: Option<Rc<[u8]>>,
    pub struct_parent: Option<u32>,
    pub action_structure: Option<PdfActionStructureDestination>,
    pub action_next: Vec<PdfActionStep>,
    pub entries: Option<PdfEntries>,
    pub additional_actions: Vec<PdfAnnotationAdditionalAction>,
}

impl LinkAttributes {
    /// Merge keys from a `\pdfstartlink user{}` dictionary into `attr{}` values.
    pub(crate) fn merge_user(&mut self, user: Self) -> Result<(), String> {
        fn merge<T>(
            slot: &mut Option<T>,
            incoming: Option<T>,
            name: &'static str,
        ) -> Result<(), String> {
            if incoming.is_some() && slot.is_some() {
                return Err(format!(
                    "PDF link attribute /{name} conflicts between attr and user"
                ));
            }
            if incoming.is_some() {
                *slot = incoming;
            }
            Ok(())
        }
        match (self.subtype, user.subtype) {
            (Some(attr), Some(user)) if attr != user => {
                return Err("PDF link attribute /Subtype conflicts between attr and user".into());
            }
            (None, Some(user)) => self.subtype = Some(user),
            _ => {}
        }
        merge(&mut self.border, user.border, "Border")?;
        merge(&mut self.color, user.color, "C")?;
        merge(&mut self.highlight, user.highlight, "H")?;
        merge(&mut self.flags, user.flags, "F")?;
        merge(&mut self.contents, user.contents, "Contents")?;
        merge(&mut self.struct_parent, user.struct_parent, "StructParent")?;
        if user.entries.is_some() {
            if self.entries.is_some() {
                return Err(
                    "PDF link attribute widget entries conflict between attr and user".into(),
                );
            }
            self.entries = user.entries;
        }
        if !user.additional_actions.is_empty() {
            if !self.additional_actions.is_empty() {
                return Err("PDF link attribute /AA conflicts between attr and user".into());
            }
            self.additional_actions = user.additional_actions;
        }
        if user.target.is_some() {
            if self.target.is_some() {
                return Err("PDF link attribute /A conflicts between attr and user".into());
            }
            self.target = user.target;
            self.action_structure = user.action_structure;
            self.action_next = user.action_next;
        }
        Ok(())
    }
}

pub(crate) fn link_attributes(bytes: &[u8], budget: &mut Budget) -> PdfResult<LinkAttributes> {
    let attributes = Syntax::new(bytes, 0).attribute_entries(budget)?;
    parse_link_attributes(attributes, "PDF link action reference", None, false, budget)
}

fn parse_link_attributes(
    attributes: Dictionary<SourceRef>,
    action_reference_label: &str,
    invalid_action_message: Option<&'static str>,
    allow_widget: bool,
    budget: &mut Budget,
) -> PdfResult<LinkAttributes> {
    let widget = allow_widget && attributes.is_name(b"Subtype", b"Widget");
    let mut link = LinkAttributes {
        subtype: None,
        target: None,
        border: None,
        color: None,
        highlight: None,
        flags: None,
        contents: None,
        struct_parent: None,
        action_structure: None,
        action_next: Vec::new(),
        entries: None,
        additional_actions: Vec::new(),
    };
    let mut widget_entries = Vec::new();
    for (name, value) in attributes.entries() {
        match (name.as_ref(), value) {
            (b"Subtype", Value::Name(subtype)) if **subtype == *b"Link" => {
                link.subtype = Some(PdfLinkSubtype::Link);
            }
            (b"Subtype", Value::Name(subtype)) if widget && **subtype == *b"Widget" => {
                link.subtype = Some(PdfLinkSubtype::Widget);
            }
            (b"Type", Value::Name(kind)) if **kind == *b"Annot" => {}
            (b"Type", _) => {
                return Err("PDF annotation /Type requires /Annot".into());
            }
            (b"Rect", _) => {
                return Err("PDF annotation /Rect is generated automatically".into());
            }
            (b"Border", _) => {
                let values = triple(value)?;
                if values.iter().any(|&v| v < 0.) {
                    return Err("negative PDF link border".into());
                }
                link.border = Some(values);
            }
            (b"C", _) => link.color = Some(rgb(value)?),
            (b"H", Value::Name(mode)) => {
                link.highlight = Some(match mode.as_ref() {
                    b"N" => "N",
                    b"I" => "I",
                    b"O" => "O",
                    b"P" => "P",
                    _ => return Err("unsupported PDF link highlighting mode".into()),
                });
            }
            (b"F", _) => link.flags = Some(flags(value)?),
            (b"Contents", Value::String(contents)) => {
                link.contents = Some(Rc::clone(contents));
            }
            (b"StructParent", value) => {
                link.struct_parent = Some(
                    value
                        .integer()
                        .and_then(|value| u32::try_from(value).ok())
                        .ok_or("PDF link /StructParent requires a nonnegative integer")?,
                );
            }
            (b"A", Value::Dict(action)) => {
                let action = action_target(action)?;
                link.target = Some(action.target);
                link.action_structure = action.structure;
                link.action_next = action.next;
            }
            (b"A", Value::Ref(reference)) => {
                link.target = Some(PdfLinkTarget::ActionObject(source_object_ref(
                    *reference,
                    action_reference_label,
                )?));
            }
            (b"A", _) => {
                return Err(invalid_action_message
                    .unwrap_or("unsupported or repeated PDF link attribute /A")
                    .into());
            }
            (b"AA", _) => {
                link.additional_actions = parse_additional_actions(value)?;
            }
            _ if widget => {
                widget_entries.push((name.clone(), value.clone()));
            }
            _ => {
                return Err(format!(
                    "unsupported or repeated PDF link attribute /{}",
                    String::from_utf8_lossy(name)
                ));
            }
        }
    }
    if !widget_entries.is_empty() {
        link.entries = Some(PdfEntries::from_dictionary(
            Dictionary::from_ordered(widget_entries),
            None,
            budget,
        )?);
    }
    Ok(link)
}

pub(crate) fn link(
    source_id: u32,
    attributes: LinkAttributes,
    target: PdfLinkTarget,
    structure: Option<PdfDestinationKey>,
) -> PdfLink {
    PdfLink {
        source_id,
        subtype: attributes.subtype.unwrap_or(PdfLinkSubtype::Link),
        target,
        border: attributes.border,
        color: attributes.color,
        highlight: attributes.highlight,
        flags: attributes.flags,
        contents: attributes.contents,
        struct_parent: attributes.struct_parent,
        structure,
        action_structure: attributes.action_structure,
        action_next: attributes.action_next,
        entries: attributes.entries,
        additional_actions: attributes.additional_actions,
    }
}

pub(crate) fn user_action(bytes: &[u8], budget: &mut Budget) -> PdfResult<Option<LinkAttributes>> {
    let annotation = Syntax::new(bytes, 0).attribute_entries(budget)?;
    if annotation.entries().is_empty() {
        return Ok(None);
    }
    let subtype = if annotation.is_name(b"Subtype", b"Link") {
        PdfLinkSubtype::Link
    } else if annotation.is_name(b"Subtype", b"Widget") {
        PdfLinkSubtype::Widget
    } else {
        return Err("expected /Subtype /Link and /A in PDF user action".into());
    };
    if subtype == PdfLinkSubtype::Link && annotation.get(b"A").is_none() {
        return Err("expected /Subtype /Link and /A in PDF user action".into());
    }
    let attributes = parse_link_attributes(
        annotation,
        "PDF user action reference",
        Some("missing /A dictionary in PDF user action"),
        true,
        budget,
    )?;
    if subtype == PdfLinkSubtype::Link && attributes.target.is_none() {
        return Err("expected /Subtype /Link and /A in PDF user action".into());
    }
    Ok(Some(attributes))
}

pub(super) fn source_object_ref(reference: SourceRef, label: &str) -> PdfResult<u32> {
    if reference.generation != 0 {
        return Err(format!("{label} requires generation zero"));
    }
    if reference.number == 0 {
        return Err(format!("{label} must be positive"));
    }
    Ok(reference.number)
}

pub(super) fn action_target(action: &Dictionary<SourceRef>) -> PdfResult<PdfAction> {
    action_target_at(action, 0)
}

fn action_target_at(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    if depth >= MAX_ACTION_DEPTH {
        return Err("PDF action chain depth exceeds 16 actions".into());
    }
    match action.get(b"Type") {
        None => {}
        Some(Value::Name(name)) if name.as_ref() == b"Action" => {}
        Some(_) => return Err("PDF link action /Type requires /Action".into()),
    }
    if action.is_name(b"S", b"GoToR") {
        return remote_action(action, depth);
    }
    if action.is_name(b"S", b"GoTo") {
        return goto_action(action, depth);
    }
    if action.is_name(b"S", b"Launch") {
        return launch_action(action, depth);
    }
    if action.is_name(b"S", b"Named") {
        return named_action(action, depth);
    }
    if action.is_name(b"S", b"URI") {
        return uri_action(action, depth);
    }
    if action.is_name(b"S", b"JavaScript") {
        return javascript_action(action, depth);
    }
    if action.is_name(b"S", b"SetOCGState") {
        return set_ocg_state_action(action, depth);
    }
    if action.is_name(b"S", b"ResetForm") {
        return reset_form_action(action, depth);
    }
    if action.is_name(b"S", b"SubmitForm") {
        return submit_form_action(action, depth);
    }
    if action.is_name(b"S", b"Thread") {
        return thread_action(action, depth);
    }
    Err(
        "unsupported PDF link action (expected /URI, /GoTo, /GoToR, /Launch, /Named, /JavaScript, /SetOCGState, /ResetForm, /SubmitForm or /Thread)"
            .into(),
    )
}

fn thread_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    const MAX_PDF_THREAD_IDENTIFIER: u32 = 268_435_455;
    let mut destination = None;
    let mut file = None;
    let mut bead = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"Thread" => has_s = true,
            (b"D", Value::String(name)) if !name.is_empty() => {
                destination = Some(PdfThreadDestination::Named(Rc::clone(name)));
            }
            (b"D", Value::String(_)) => {
                return Err("PDF Thread action /D requires a non-empty string".into());
            }
            (b"D", Value::Ref(reference)) => {
                destination = Some(PdfThreadDestination::Object(source_object_ref(
                    *reference,
                    "PDF Thread action /D reference",
                )?));
            }
            (b"D", Value::Integer(number)) => {
                let number = u32::try_from(*number)
                    .ok()
                    .filter(|number| *number > 0 && *number <= MAX_PDF_THREAD_IDENTIFIER)
                    .ok_or_else(|| {
                        "PDF Thread action /D numeric identifier must be in 1..=268435455"
                            .to_string()
                    })?;
                destination = Some(PdfThreadDestination::Numeric(number));
            }
            (b"D", _) => {
                return Err(
                    "PDF Thread action /D requires a non-empty string or indirect thread reference"
                        .into(),
                );
            }
            (b"F", Value::String(name)) if !name.is_empty() => {
                file = Some(PdfRemoteFile::Direct(Rc::clone(name)));
            }
            (b"F", Value::String(_)) => {
                return Err("PDF Thread action /F requires a non-empty file string".into());
            }
            (b"F", Value::Ref(reference)) => {
                file = Some(PdfRemoteFile::Object(source_object_ref(
                    *reference,
                    "PDF Thread action /F reference",
                )?));
            }
            (b"F", _) => {
                return Err(
                    "PDF Thread action /F requires a non-empty file string or FileSpec reference"
                        .into(),
                );
            }
            (b"B", Value::Ref(reference)) => {
                bead = Some(source_object_ref(
                    *reference,
                    "PDF Thread action /B reference",
                )?);
            }
            (b"B", _) => {
                return Err("PDF Thread action /B requires an indirect bead reference".into());
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF Thread action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF Thread action".into());
    }
    let destination = destination.ok_or("PDF Thread action requires /D")?;
    if matches!(destination, PdfThreadDestination::Numeric(_)) && file.is_none() {
        return Err(
            "PDF Thread action /D requires a non-empty string or indirect thread reference".into(),
        );
    }
    if matches!(destination, PdfThreadDestination::Object(_)) && file.is_some() {
        return Err("PDF Thread action /F cannot use an indirect local thread reference".into());
    }
    Ok(PdfAction {
        target: PdfLinkTarget::Thread(PdfThreadAction {
            destination,
            file,
            bead,
        }),
        structure: None,
        next,
    })
}

pub(super) fn parse_next_actions(value: &Value, depth: usize) -> PdfResult<Vec<PdfActionStep>> {
    match value {
        Value::Dict(action) => Ok(vec![PdfActionStep::Inline(Box::new(action_target_at(
            action,
            depth + 1,
        )?))]),
        Value::Ref(reference) => Ok(vec![PdfActionStep::Object(source_object_ref(
            *reference,
            "PDF action /Next reference",
        )?)]),
        Value::Array(values) => {
            if values.is_empty() || values.len() > MAX_ACTION_NEXT_STEPS {
                return Err(format!(
                    "PDF action /Next array must contain 1..={MAX_ACTION_NEXT_STEPS} actions"
                ));
            }
            let mut next = Vec::with_capacity(values.len());
            for value in values.iter() {
                match value {
                    Value::Dict(action) => next.push(PdfActionStep::Inline(Box::new(
                        action_target_at(action, depth + 1)?,
                    ))),
                    Value::Ref(reference) => next.push(PdfActionStep::Object(source_object_ref(
                        *reference,
                        "PDF action /Next reference",
                    )?)),
                    _ => {
                        return Err(
                            "PDF action /Next array entries require action dictionaries or indirect action references"
                                .into(),
                        );
                    }
                }
            }
            Ok(next)
        }
        _ => Err(
            "PDF action /Next requires an action dictionary, action array or indirect action reference"
                .into(),
        ),
    }
}

fn named_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut name = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"Named" => has_s = true,
            (b"N", Value::Name(value)) => name = Some(Rc::clone(value)),
            (b"N", _) => return Err("expected /N name in named PDF link action".into()),
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => return Err("unsupported PDF link action dictionary".into()),
        }
    }
    if !has_s {
        return Err("unsupported PDF link action dictionary".into());
    }
    let name = name.ok_or("expected /N name in named PDF link action")?;
    let viewer = PdfViewerAction::from_name(&name).ok_or("unsupported named PDF viewer action")?;
    Ok(PdfAction {
        target: PdfLinkTarget::Viewer(viewer),
        structure: None,
        next,
    })
}

fn uri_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut uri = None;
    let mut is_map = false;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"URI" => has_s = true,
            (b"URI", Value::String(value)) => uri = Some(Rc::clone(value)),
            (b"URI", _) => return Err("missing /URI string in PDF link action".into()),
            (b"IsMap", Value::Bool(flag)) => is_map = *flag,
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF URI action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported PDF link action dictionary".into());
    }
    let Some(uri) = uri else {
        return Err("missing /URI string in PDF link action".into());
    };
    if !(uri.iter().all(u8::is_ascii_graphic)
        && [b"https://".as_slice(), b"http://", b"mailto:"]
            .iter()
            .any(|prefix| {
                uri.len() > prefix.len() && uri[..prefix.len()].eq_ignore_ascii_case(prefix)
            }))
    {
        return Err("PDF link URI must be an ASCII http, https, or mailto URI".into());
    }
    Ok(PdfAction {
        target: PdfLinkTarget::Uri(PdfUriTarget { uri, is_map }),
        structure: None,
        next,
    })
}

pub(crate) fn action_dictionary(bytes: &[u8], budget: &mut Budget) -> PdfResult<PdfAction> {
    let mut syntax = Syntax::new(bytes, 0);
    let value = syntax.value(budget)?;
    if !syntax.at_end() {
        return Err("unexpected text after PDF action dictionary".into());
    }
    let Value::Dict(action) = value else {
        return Err("PDF user action requires a dictionary".into());
    };
    action_target(&action)
}

fn javascript_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut script = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"JavaScript" => has_s = true,
            (b"JS", Value::String(bytes)) => {
                script = Some(PdfJavaScriptSource::String(Rc::clone(bytes)));
            }
            (b"JS", Value::Ref(reference)) => {
                script = Some(PdfJavaScriptSource::Object(source_object_ref(
                    *reference,
                    "PDF JavaScript action /JS reference",
                )?));
            }
            (b"JS", _) => {
                return Err(
                    "PDF JavaScript action /JS requires a string or indirect reference".into(),
                );
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF JavaScript action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF JavaScript action".into());
    }
    let script = script.ok_or("PDF JavaScript action requires /JS")?;
    Ok(PdfAction {
        target: PdfLinkTarget::JavaScript(PdfJavaScriptAction { script }),
        structure: None,
        next,
    })
}

fn set_ocg_state_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut changes = None;
    let mut preserve_rb = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"SetOCGState" => has_s = true,
            (b"State", Value::Array(values)) => changes = Some(ocg_state_changes(values)?),
            (b"State", _) => {
                return Err("PDF SetOCGState action /State requires an array".into());
            }
            (b"PreserveRB", Value::Bool(flag)) => preserve_rb = Some(*flag),
            (b"PreserveRB", _) => {
                return Err("PDF SetOCGState action /PreserveRB requires a boolean".into());
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF SetOCGState action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF SetOCGState action".into());
    }
    let changes = changes.ok_or("PDF SetOCGState action requires /State")?;
    Ok(PdfAction {
        target: PdfLinkTarget::SetOcgState(PdfSetOcgStateAction {
            changes,
            preserve_rb,
        }),
        structure: None,
        next,
    })
}

fn ocg_state_changes(values: &[Value]) -> PdfResult<Vec<PdfOcgStateChange>> {
    if values.is_empty() {
        return Err("PDF SetOCGState action /State requires at least one state sequence".into());
    }
    let mut changes = Vec::new();
    let mut index = 0;
    while index < values.len() {
        let Value::Name(name) = &values[index] else {
            return Err(
                "PDF SetOCGState action /State sequences require /ON, /OFF or /Toggle names".into(),
            );
        };
        let operation = match name.as_ref() {
            b"ON" => PdfOcgStateOperation::On,
            b"OFF" => PdfOcgStateOperation::Off,
            b"Toggle" => PdfOcgStateOperation::Toggle,
            _ => {
                return Err(format!(
                    "unsupported PDF SetOCGState action /State operation /{}",
                    String::from_utf8_lossy(name)
                ));
            }
        };
        index += 1;
        let mut groups = Vec::new();
        while let Some(Value::Ref(reference)) = values.get(index) {
            groups.push(source_object_ref(
                *reference,
                "PDF SetOCGState action /State OCG reference",
            )?);
            index += 1;
        }
        if groups.is_empty() {
            return Err(
                "PDF SetOCGState action /State sequence requires at least one OCG reference".into(),
            );
        }
        if let Some(next) = values.get(index)
            && !matches!(next, Value::Name(_))
        {
            return Err(
                "PDF SetOCGState action /State entries require /ON, /OFF or /Toggle names and indirect OCG references"
                    .into(),
            );
        }
        changes.push(PdfOcgStateChange { operation, groups });
    }
    Ok(changes)
}

fn reset_form_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut fields = Vec::new();
    let mut flags = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"ResetForm" => has_s = true,
            (b"Fields", Value::Array(values)) => {
                fields = form_action_fields(values, "ResetForm")?;
            }
            (b"Fields", _) => {
                return Err("PDF ResetForm action /Fields requires an array".into());
            }
            (b"Flags", Value::Integer(flag @ (0 | 1))) => flags = Some(*flag as u32),
            (b"Flags", _) => {
                return Err("PDF ResetForm action /Flags requires 0 or 1".into());
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF ResetForm action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF ResetForm action".into());
    }
    Ok(PdfAction {
        target: PdfLinkTarget::ResetForm(PdfResetFormAction { fields, flags }),
        structure: None,
        next,
    })
}

fn form_action_fields(values: &[Value], action: &str) -> PdfResult<Vec<u32>> {
    const MAX_FORM_FIELDS: usize = 1024;
    if values.is_empty() || values.len() > MAX_FORM_FIELDS {
        return Err(format!(
            "PDF {action} action /Fields requires an array of 1..=1024 field references"
        ));
    }
    let mut fields = Vec::with_capacity(values.len());
    for value in values {
        let Value::Ref(reference) = value else {
            return Err(format!(
                "PDF {action} action /Fields entries require indirect field references"
            ));
        };
        fields.push(source_object_ref(
            *reference,
            &format!("PDF {action} action /Fields reference"),
        )?);
    }
    Ok(fields)
}

fn submit_form_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut file = None;
    let mut fields = Vec::new();
    let mut flags = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"SubmitForm" => has_s = true,
            (b"F", Value::Dict(spec)) => {
                file = Some(PdfSubmitFormFile::Direct(parse_submit_form_file_spec(
                    spec,
                )?));
            }
            (b"F", Value::Ref(reference)) => {
                file = Some(PdfSubmitFormFile::Object(source_object_ref(
                    *reference,
                    "PDF SubmitForm action /F reference",
                )?));
            }
            (b"F", _) => {
                return Err(
                    "PDF SubmitForm action /F requires a URL file specification dictionary or indirect reference"
                        .into(),
                );
            }
            (b"Fields", Value::Array(values)) => {
                fields = form_action_fields(values, "SubmitForm")?;
            }
            (b"Fields", _) => {
                return Err("PDF SubmitForm action /Fields requires an array".into());
            }
            (b"Flags", Value::Integer(flag)) if (0..=i64::from(u32::MAX)).contains(flag) => {
                flags = Some(*flag as u32);
            }
            (b"Flags", _) => {
                return Err(
                    "PDF SubmitForm action /Flags requires a nonnegative 32-bit integer".into(),
                );
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF SubmitForm action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF SubmitForm action".into());
    }
    let file = file.ok_or(
        "PDF SubmitForm action requires a URL file specification dictionary or indirect reference /F",
    )?;
    Ok(PdfAction {
        target: PdfLinkTarget::SubmitForm(PdfSubmitFormAction {
            file,
            fields,
            flags,
        }),
        structure: None,
        next,
    })
}

pub(super) fn parse_submit_form_file_spec(
    dictionary: &Dictionary<SourceRef>,
) -> PdfResult<Rc<[u8]>> {
    let mut is_url = false;
    let mut file = None;
    for (key, value) in dictionary.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(kind)) if kind.as_ref() == b"Filespec" => {}
            (b"Type", _) => {
                return Err(
                    "PDF SubmitForm /F URL file specification /Type requires /Filespec".into(),
                );
            }
            (b"FS", Value::Name(kind)) if kind.as_ref() == b"URL" => is_url = true,
            (b"FS", _) => {
                return Err("PDF SubmitForm /F file specification requires /FS /URL".into());
            }
            (b"F", Value::String(name)) if !name.is_empty() => {
                file = Some(Rc::clone(name));
            }
            (b"F", Value::String(_)) => {
                return Err(
                    "PDF SubmitForm /F URL file specification requires a non-empty string /F"
                        .into(),
                );
            }
            (b"F", _) => {
                return Err("PDF SubmitForm /F URL file specification /F requires a string".into());
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF SubmitForm /F URL file specification entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !is_url {
        return Err("PDF SubmitForm /F file specification requires /FS /URL".into());
    }
    let file =
        file.ok_or("PDF SubmitForm /F URL file specification requires a non-empty string /F")?;
    Ok(file)
}

fn goto_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut destination = None;
    let mut structure = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"GoTo" => has_s = true,
            (b"D", Value::String(name)) if !name.is_empty() => {
                destination = Some(PdfLinkTarget::GoTo(Rc::clone(name)));
            }
            (b"D", Value::Array(values)) => {
                let Some((page, operands)) = values.split_first() else {
                    return Err("PDF GoTo action /D requires a page reference and view".into());
                };
                let Value::Ref(reference) = page else {
                    return Err("PDF GoTo action /D requires a page reference".into());
                };
                let source = source_object_ref(*reference, "PDF GoTo action /D page reference")?;
                let view = StartView::from_values(operands, "PDF GoTo action /D")?;
                destination = Some(PdfLinkTarget::GoToSourcePage { source, view });
            }
            (b"D", Value::Ref(reference)) => {
                destination = Some(PdfLinkTarget::GoToDestinationObject(source_object_ref(
                    *reference,
                    "PDF GoTo action /D destination reference",
                )?));
            }
            (b"SD", Value::Array(values)) => {
                let destination = source_structure_destination(values, "PDF GoTo action /SD")?;
                structure = Some(PdfActionStructureDestination::Inline {
                    source: destination.source,
                    view: destination.view,
                });
            }
            (b"SD", Value::Ref(reference)) => {
                structure = Some(PdfActionStructureDestination::Object(source_object_ref(
                    *reference,
                    "PDF GoTo action /SD reference",
                )?));
            }
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF GoTo action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF GoTo action".into());
    }
    let target =
        destination.ok_or_else(|| "PDF GoTo action requires a destination /D".to_string())?;
    Ok(PdfAction {
        target,
        structure,
        next,
    })
}

fn launch_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut file = None;
    let mut new_window = None;
    let mut win = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"Launch" => has_s = true,
            (b"F", Value::String(name)) if !name.is_empty() => {
                file = Some(PdfRemoteFile::Direct(Rc::clone(name)));
            }
            (b"F", Value::Ref(reference)) => {
                file = Some(PdfRemoteFile::Object(source_object_ref(
                    *reference,
                    "PDF Launch action /F reference",
                )?));
            }
            (b"F", _) => {
                return Err(
                    "PDF Launch action requires a non-empty file string or FileSpec reference /F"
                        .into(),
                );
            }
            (b"NewWindow", Value::Bool(flag)) => new_window = Some(*flag),
            (b"Win", Value::Dict(values)) => win = Some(launch_win(values)?),
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF Launch action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF Launch action".into());
    }
    let file =
        file.ok_or("PDF Launch action requires a non-empty file string or FileSpec reference /F")?;
    Ok(PdfAction {
        target: PdfLinkTarget::Launch(PdfLaunchTarget {
            file,
            new_window,
            win,
        }),
        structure: None,
        next,
    })
}

fn launch_win(win: &Dictionary<SourceRef>) -> PdfResult<PdfLaunchWin> {
    let mut file = None;
    let mut parameter = None;
    let mut operation = None;
    for (key, value) in win.entries() {
        match (key.as_ref(), value) {
            (b"F", Value::String(name)) if !name.is_empty() => file = Some(Rc::clone(name)),
            (b"P", Value::String(value)) => parameter = Some(Rc::clone(value)),
            (b"O", Value::Name(name)) => {
                operation = Some(match name.as_ref() {
                    b"Open" => PdfLaunchOperation::Open,
                    b"Print" => PdfLaunchOperation::Print,
                    _ => {
                        return Err(format!(
                            "unsupported or invalid PDF Launch /Win entry /O /{}",
                            String::from_utf8_lossy(name)
                        ));
                    }
                });
            }
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF Launch /Win dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if file.is_none() && parameter.is_none() && operation.is_none() {
        return Err("PDF Launch action /Win dictionary must not be empty".into());
    }
    Ok(PdfLaunchWin {
        file,
        parameter,
        operation,
    })
}

pub(crate) fn remote_file_string(bytes: &[u8], budget: &mut Budget) -> PdfResult<Rc<[u8]>> {
    let direct = (bytes.len() >= 2 && bytes.first() == Some(&b'(') && bytes.last() == Some(&b')'))
        || (bytes.len() >= 2
            && bytes.first() == Some(&b'<')
            && bytes.last() == Some(&b'>')
            && (bytes.len() - 2).is_multiple_of(2)
            && bytes[1..bytes.len() - 1].iter().all(u8::is_ascii_hexdigit));
    let encoded;
    let input = if direct {
        bytes
    } else {
        encoded = [b"(".as_slice(), bytes, b")"].concat();
        &encoded
    };
    let mut syntax = Syntax::new(input, 0);
    let file = match syntax.value(budget)? {
        Value::String(file) if syntax.at_end() => file,
        _ => return Err("invalid PDF remote file name".into()),
    };
    if file.is_empty() {
        return Err("PDF remote file name must not be empty".into());
    }
    Ok(file)
}

pub(crate) fn remote_structure_destination(
    bytes: &[u8],
    budget: &mut Budget,
) -> PdfResult<PdfRemoteStructureDestination> {
    let mut syntax = Syntax::new(bytes, 0);
    let value = syntax.value(budget)?;
    if !syntax.at_end() {
        return Err("unexpected text after PDF remote structure destination".into());
    }
    let Value::Array(values) = value else {
        return Err(
            "PDF remote structure destination requires an array [<identifier string> <view>]"
                .into(),
        );
    };
    remote_structure_from_values(&values)
}

fn remote_structure_from_values(values: &[Value]) -> PdfResult<PdfRemoteStructureDestination> {
    let Some((identifier, operands)) = values.split_first() else {
        return Err(
            "PDF remote structure destination requires an identifier string and view".into(),
        );
    };
    let Value::String(id) = identifier else {
        return Err(
            "PDF remote structure destination requires a string structure identifier".into(),
        );
    };
    if id.is_empty() {
        return Err("PDF remote structure destination identifier must not be empty".into());
    }
    let view = StartView::from_values(operands, "PDF remote structure destination")?;
    Ok(PdfRemoteStructureDestination {
        id: Rc::clone(id),
        view,
    })
}

fn remote_action(action: &Dictionary<SourceRef>, depth: usize) -> PdfResult<PdfAction> {
    let mut file = None;
    let mut destination = None;
    let mut new_window = None;
    let mut structure = None;
    let mut next = Vec::new();
    let mut has_s = false;
    for (key, value) in action.entries() {
        match (key.as_ref(), value) {
            (b"Type", Value::Name(name)) if name.as_ref() == b"Action" => {}
            (b"S", Value::Name(name)) if name.as_ref() == b"GoToR" => has_s = true,
            (b"F", Value::String(name)) if !name.is_empty() => {
                file = Some(PdfRemoteFile::Direct(Rc::clone(name)));
            }
            (b"F", Value::Ref(reference)) => {
                file = Some(PdfRemoteFile::Object(source_object_ref(
                    *reference,
                    "PDF GoToR action /F reference",
                )?));
            }
            (b"D", Value::String(name)) if !name.is_empty() => {
                destination = Some(PdfRemoteDestination::Named(Rc::clone(name)));
            }
            (b"D", Value::Array(values)) => {
                let Some((page, operands)) = values.split_first() else {
                    return Err(
                        "PDF GoToR action /D requires a page index and destination view".into(),
                    );
                };
                let Value::Integer(index) = page else {
                    return Err("PDF GoToR action /D requires an integer page index".into());
                };
                let index = u32::try_from(*index)
                    .map_err(|_| "PDF GoToR action /D page index must be nonnegative")?;
                let view = StartView::from_values(operands, "PDF GoToR action /D")?;
                destination = Some(PdfRemoteDestination::Page { index, view });
            }
            (b"D", Value::Ref(reference)) => {
                destination = Some(PdfRemoteDestination::Object(source_object_ref(
                    *reference,
                    "PDF GoToR action /D destination reference",
                )?));
            }
            (b"SD", Value::Array(values)) => {
                structure = Some(remote_structure_from_values(values)?);
            }
            (b"NewWindow", Value::Bool(flag)) => new_window = Some(*flag),
            (b"Next", value) => next = parse_next_actions(value, depth)?,
            _ => {
                return Err(format!(
                    "unsupported or invalid PDF GoToR action dictionary entry /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    if !has_s {
        return Err("unsupported or invalid PDF GoToR action".into());
    }
    let file = file.ok_or("PDF GoToR action requires a non-empty file string /F")?;
    let destination = destination.ok_or("PDF GoToR action requires a destination /D")?;
    Ok(PdfAction {
        target: PdfLinkTarget::GoToRemote(PdfRemoteTarget {
            file,
            destination,
            new_window,
            structure,
        }),
        structure: None,
        next,
    })
}
