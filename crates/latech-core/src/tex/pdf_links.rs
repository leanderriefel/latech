//! pdfTeX links are list nodes. Their rectangles depend on the packed line
//! and the margin in force at shipout, even when the box was built earlier.
use super::boxes::{BoxNode, SemanticMode};
use super::{Key, Meaning, Primitive, TexEngine};
use crate::pdf_input::annotations::{PdfAnnotation, PdfAnnotationAction};
use crate::pdf_input::links::{
    self, PdfAction, PdfActionStep, PdfDestinationKey, PdfLink, PdfLinkTarget, PdfOutline,
    PdfOutlineTarget, PdfPageDestination, PdfRemoteDestination, PdfRemoteFile, PdfRemoteTarget,
};
use crate::pdf_input::threads::{
    PdfThreadAction, PdfThreadBead, PdfThreadDestination, PdfThreadKey,
};
use crate::pdf_objects::{PdfEntries, PdfObject};
use crate::{CompileError, Origin};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

mod layout;

pub(super) use layout::{Affine, Page, State, ThreadAnchor};
pub(crate) type DestinationId = PdfDestinationKey;

impl PdfDestinationKey {
    fn payload_len(&self) -> usize {
        match self {
            Self::Named(name) => name.len(),
            Self::Numeric(number) => format!("num{number}").len(),
        }
    }

    pub(in crate::tex) fn warning_label(&self) -> String {
        match self {
            Self::Named(name) => format!("{:?}", String::from_utf8_lossy(name)),
            Self::Numeric(number) => format!("num{number}"),
        }
    }

    pub(in crate::tex) fn duplicate_warning(&self) -> String {
        match self {
            Self::Named(_) => "duplicate PDF destination ignored".into(),
            Self::Numeric(number) => format!("duplicate PDF destination num{number} ignored"),
        }
    }
}

const MAX_PDF_NUMERIC_DESTINATION: u32 = 268_435_455;
const MAX_PDF_DESTINATION_REFERENCE: u32 = i32::MAX as u32;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) enum Command {
    Start,
    End,
    Running(bool),
    Destination,
    Outline,
    Annot,
    Thread,
    StartThread,
    EndThread,
}

pub(super) const PDFTEX_RUNNING_LINKS: [(&str, Primitive); 2] = [
    Command::Running(false).binding(),
    Command::Running(true).binding(),
];

impl Command {
    const fn binding(self) -> (&'static str, Primitive) {
        (self.name(), Primitive::PdfLink(self))
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Start => "pdfstartlink",
            Self::End => "pdfendlink",
            Self::Running(false) => "pdfrunninglinkoff",
            Self::Running(true) => "pdfrunninglinkon",
            Self::Destination => "pdfdest",
            Self::Outline => "pdfoutline",
            Self::Annot => "pdfannot",
            Self::Thread => "pdfthread",
            Self::StartThread => "pdfstartthread",
            Self::EndThread => "pdfendthread",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PdfDestinationView {
    Xyz {
        zoom: Option<i64>,
    },
    Fit,
    FitB,
    FitH,
    FitV,
    FitBH,
    FitBV,
    FitR {
        /// Scaled points extending right from the destination point.
        width: i64,
        /// Scaled points extending up from the destination point.
        height: i64,
        /// Scaled points extending down from the destination point.
        depth: i64,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DestinationSpec {
    View(PdfDestinationView),
    FitR {
        width: Option<i64>,
        height: Option<i64>,
        depth: Option<i64>,
    },
}

impl DestinationSpec {
    pub(crate) fn resolve(self, defaults: [i64; 3]) -> PdfDestinationView {
        match self {
            Self::View(view) => view,
            Self::FitR {
                width,
                height,
                depth,
            } => PdfDestinationView::FitR {
                width: width.unwrap_or(defaults[0]),
                height: height.unwrap_or(defaults[1]),
                depth: depth.unwrap_or(defaults[2]),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DestinationKind {
    Page,
    Structure,
}

#[derive(Clone, Debug)]
pub(crate) struct StructureDestinationSpec {
    pub target: DestinationId,
    pub object: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfStructureDestinationTarget {
    Object(u32),
    FirstPage,
}

/// Nonpainting PDF annotations and named anchors in the same scaled-point
/// coordinate space as the shipped display list, before page offsets.
#[derive(Clone, Debug)]
pub enum ShippedPdfMark {
    Link {
        /// Left, top, right and bottom, including the link margin.
        rect_sp: [i64; 4],
        link: Rc<PdfLink>,
        origin: Origin,
    },
    Annotation {
        /// Left, top, right and bottom in display coordinates.
        rect_sp: [i64; 4],
        annotation: Rc<PdfAnnotation>,
        origin: Origin,
    },
    Destination {
        name: Rc<[u8]>,
        point_sp: [i64; 2],
        view: PdfDestinationView,
        origin: Origin,
    },
    NumericDestination {
        number: u32,
        point_sp: [i64; 2],
        view: PdfDestinationView,
        origin: Origin,
    },
    StructureDestination {
        key: PdfDestinationKey,
        target: PdfStructureDestinationTarget,
        point_sp: [i64; 2],
        view: PdfDestinationView,
        origin: Origin,
    },
    Thread {
        /// Left, top, right and bottom, including the thread margin.
        rect_sp: [i64; 4],
        bead: Rc<PdfThreadBead>,
        origin: Origin,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ThreadSpec {
    pub dimensions: [Option<i64>; 3],
    pub bead: Rc<PdfThreadBead>,
}

#[derive(Clone, Debug)]
pub(crate) struct LinkSpec {
    dimensions: [Option<i64>; 3],
    link: Rc<PdfLink>,
}

#[derive(Clone, Debug)]
pub(crate) struct AnnotationSpec {
    pub dimensions: [Option<i64>; 3],
    pub annotation: Rc<PdfAnnotation>,
}

struct ScannedGoto {
    target: PdfLinkTarget,
    structure: Option<DestinationId>,
}

#[derive(Clone, Debug)]
pub(crate) enum Operation {
    Pending(Command),
    Start(LinkSpec),
    End,
    Running(bool),
    Destination {
        kind: DestinationKind,
        target: DestinationId,
        structure: Option<u32>,
        view: DestinationSpec,
    },
    Annotation(AnnotationSpec),
    Thread(ThreadSpec),
    StartThread(ThreadSpec),
    EndThread,
}

impl Operation {
    pub(super) fn command(&self) -> Command {
        match self {
            Self::Pending(command) => *command,
            Self::Start(_) => Command::Start,
            Self::End => Command::End,
            Self::Running(enabled) => Command::Running(*enabled),
            Self::Destination { .. } => Command::Destination,
            Self::Annotation(_) => Command::Annot,
            Self::Thread(_) => Command::Thread,
            Self::StartThread(_) => Command::StartThread,
            Self::EndThread => Command::EndThread,
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn register_pdf_link_primitives(&mut self) {
        for command in [
            Command::Start,
            Command::End,
            Command::Destination,
            Command::Outline,
            Command::Annot,
            Command::Thread,
            Command::StartThread,
            Command::EndThread,
        ] {
            let (name, primitive) = command.binding();
            let id = self.intern(name);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn execute_pdf_link(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.check_pdf_output(command.name(), origin)?;
        if command == Command::Outline {
            return self.execute_pdf_outline(origin);
        }
        if matches!(command, Command::Start | Command::End)
            && matches!(
                self.semantic_mode(),
                SemanticMode::Vertical | SemanticMode::InternalVertical
            )
        {
            return Err(self.source_map.error(
                origin,
                format!("\\{} cannot be used in vertical mode", command.name()),
            ));
        }
        // Expansion of the operands (including \lastnodetype) sees the whatsit.
        let node = BoxNode::PdfLink {
            operation: match command {
                Command::End => Operation::End,
                Command::EndThread => Operation::EndThread,
                Command::Running(enabled) => Operation::Running(enabled),
                _ => Operation::Pending(command),
            },
            origin,
        };
        self.retain_special_trace(origin, origin)?;
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)?;
        } else {
            self.append_box_node(node, origin)?;
        }
        let operation = match command {
            Command::Outline => unreachable!("outlines do not produce list nodes"),
            Command::End | Command::EndThread | Command::Running(_) => return Ok(()),
            Command::Start => self.scan_pdf_startlink(origin)?,
            Command::Thread | Command::StartThread => {
                let dimensions = self.scan_pdf_rule_dimensions(origin)?;
                let attributes = self.scan_pdf_thread_attributes(origin)?;
                let key = self.scan_pdf_thread_key(origin)?;
                let spec = ThreadSpec {
                    dimensions,
                    bead: Rc::new(PdfThreadBead { key, attributes }),
                };
                if command == Command::Thread {
                    Operation::Thread(spec)
                } else {
                    Operation::StartThread(spec)
                }
            }
            Command::Destination => {
                let structure = if self.measurement_keyword("struct", origin)? {
                    Some(self.scan_pdf_structure_object(origin)?)
                } else {
                    None
                };
                let target =
                    self.scan_pdf_destination_target(origin, MAX_PDF_NUMERIC_DESTINATION)?;
                let view = self.scan_pdf_destination_view(origin)?;
                Operation::Destination {
                    kind: if structure.is_some() {
                        DestinationKind::Structure
                    } else {
                        DestinationKind::Page
                    },
                    target,
                    structure,
                    view,
                }
            }
            Command::Annot => {
                let dimensions = self.scan_pdf_rule_dimensions(origin)?;
                let bytes = self.pdf_link_bytes(origin)?;
                let source_id = self.images.register_annotation();
                let annotation = PdfAnnotation::parse(
                    &bytes,
                    source_id,
                    &mut self.pdf_input_budget,
                    Some(origin),
                )
                .map_err(|message| self.source_map.error(origin, message))?;
                Operation::Annotation(AnnotationSpec {
                    dimensions,
                    annotation: Rc::new(annotation),
                })
            }
        };
        let tail = if self.in_source_math() {
            self.source_math_box_tail_mut()
        } else {
            self.current_list_tail_mut()
        };
        match tail {
            Some(BoxNode::PdfLink {
                operation: saved,
                origin: node_origin,
            }) if *node_origin == origin
                && matches!(&*saved,Operation::Pending(c) if *c == command) =>
            {
                *saved = operation;
                Ok(())
            }
            _ => Err(self
                .source_map
                .error(origin, "PDF link operand changed its construction list")),
        }
    }

    pub fn take_pdf_outlines(&mut self) -> Vec<crate::PdfOutline> {
        std::mem::take(&mut self.page.pdf_links.outlines)
    }

    fn execute_pdf_outline(&mut self, origin: Origin) -> Result<(), CompileError> {
        let attributes = if self.measurement_keyword("attr", origin)? {
            self.pdf_link_bytes(origin)?
        } else {
            Vec::new()
        };
        let (target, structure, action_structure, action_next) =
            if self.measurement_keyword("goto", origin)? {
                let goto = self.scan_pdf_goto_action(origin, "\\pdfoutline")?;
                (
                    outline_target(goto.target),
                    goto.structure,
                    None,
                    Vec::new(),
                )
            } else if self.measurement_keyword("user", origin)? {
                let bytes = self.pdf_link_bytes(origin)?;
                let action = links::action_dictionary(&bytes, &mut self.pdf_input_budget)
                    .map_err(|message| self.source_map.error(origin, message))?;
                (
                    outline_target(action.target),
                    None,
                    action.structure,
                    action.next,
                )
            } else if self.measurement_keyword("thread", origin)? {
                let action = self.scan_pdf_thread_action(origin)?;
                (PdfOutlineTarget::Thread(action), None, None, Vec::new())
            } else {
                return Err(self.source_map.error(
                    origin,
                    "unsupported \\pdfoutline action (expected goto, user or thread)",
                ));
            };
        let count = if self.measurement_keyword("count", origin)? {
            i32::try_from(self.read_integer(origin)?).map_err(|_| {
                self.source_map
                    .error(origin, "PDF outline count out of range")
            })?
        } else {
            0
        };
        let title = self.pdf_link_bytes(origin)?;
        let mut outline = links::outline(
            &attributes,
            target,
            structure,
            action_structure,
            action_next,
            count,
            &title,
            &mut self.pdf_input_budget,
        )
        .map_err(|message| self.source_map.error(origin, message))?;
        outline.origin = Some(origin);
        self.start_pdf_output(origin)?;
        self.page
            .pdf_links
            .outline(outline, origin)
            .map_err(|message| self.source_map.error(origin, message))
    }

    fn scan_pdf_destination_view(
        &mut self,
        origin: Origin,
    ) -> Result<DestinationSpec, CompileError> {
        if self.measurement_keyword("xyz", origin)? {
            let zoom = if self.measurement_keyword("zoom", origin)? {
                let zoom = self.read_integer(origin)?;
                if !(0..=268_435_455).contains(&zoom) {
                    return Err(self
                        .source_map
                        .error(origin, "PDF destination zoom out of range"));
                }
                Some(zoom)
            } else {
                None
            };
            return Ok(DestinationSpec::View(PdfDestinationView::Xyz { zoom }));
        }
        if self.measurement_keyword("fitr", origin)? {
            let [width, height, depth] = self.scan_pdf_rule_dimensions(origin)?;
            return Ok(DestinationSpec::FitR {
                width,
                height,
                depth,
            });
        }
        for (keyword, view) in [
            ("fitbh", PdfDestinationView::FitBH),
            ("fitbv", PdfDestinationView::FitBV),
            ("fitb", PdfDestinationView::FitB),
            ("fith", PdfDestinationView::FitH),
            ("fitv", PdfDestinationView::FitV),
            ("fit", PdfDestinationView::Fit),
        ] {
            if self.measurement_keyword(keyword, origin)? {
                return Ok(DestinationSpec::View(view));
            }
        }
        Err(self
            .source_map
            .error(origin, "missing or unsupported \\pdfdest view"))
    }

    fn scan_pdf_rule_dimensions(
        &mut self,
        origin: Origin,
    ) -> Result<[Option<i64>; 3], CompileError> {
        let mut dimensions = [None; 3];
        loop {
            let axis = if self.measurement_keyword("width", origin)? {
                0
            } else if self.measurement_keyword("height", origin)? {
                1
            } else if self.measurement_keyword("depth", origin)? {
                2
            } else {
                break;
            };
            dimensions[axis] = Some(self.read_dimension(origin)?);
        }
        Ok(dimensions)
    }

    fn scan_pdf_destination_target(
        &mut self,
        origin: Origin,
        numeric_limit: u32,
    ) -> Result<DestinationId, CompileError> {
        if self.measurement_keyword("name", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            let name = crate::pdf_input::destination_name(&bytes, &mut self.pdf_input_budget)
                .map_err(|message| self.source_map.error(origin, message))?;
            Ok(DestinationId::Named(name))
        } else if self.measurement_keyword("num", origin)? {
            let number = self.scan_pdf_destination_number(origin, numeric_limit)?;
            Ok(DestinationId::Numeric(number))
        } else {
            Err(self
                .source_map
                .error(origin, "expected a named or numeric PDF destination"))
        }
    }

    pub(in crate::tex) fn scan_pdf_destination_number(
        &mut self,
        origin: Origin,
        limit: u32,
    ) -> Result<u32, CompileError> {
        let value = self.read_integer(origin)?;
        if value <= 0 {
            return Err(self
                .source_map
                .error(origin, "PDF destination num identifier must be positive"));
        }
        if value > i64::from(limit) {
            return Err(self.source_map.error(
                origin,
                format!("PDF destination num number too big (maximum {limit})"),
            ));
        }
        Ok(value as u32)
    }

    fn scan_pdf_goto_action(
        &mut self,
        origin: Origin,
        primitive: &str,
    ) -> Result<ScannedGoto, CompileError> {
        enum Destination {
            Local(PdfLinkTarget),
            Remote(PdfRemoteDestination),
        }
        let file = if self.measurement_keyword("file", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            Some(
                links::remote_file_string(&bytes, &mut self.pdf_input_budget)
                    .map_err(|message| self.source_map.error(origin, message))?,
            )
        } else {
            None
        };
        let mut local_structure = None;
        let mut remote_structure = None;
        if self.measurement_keyword("struct", origin)? {
            if file.is_some() {
                let bytes = self.pdf_link_bytes(origin)?;
                remote_structure = Some(
                    links::remote_structure_destination(&bytes, &mut self.pdf_input_budget)
                        .map_err(|message| self.source_map.error(origin, message))?,
                );
            } else {
                local_structure =
                    Some(self.scan_pdf_destination_target(origin, MAX_PDF_DESTINATION_REFERENCE)?);
            }
        }
        let destination = if self.measurement_keyword("page", origin)? {
            let remote = file.is_some();
            let page = self.read_integer(origin)?;
            let index = u32::try_from(page)
                .ok()
                .filter(|&page| page > 0)
                .map(|page| page - 1)
                .ok_or_else(|| {
                    self.source_map.error(
                        origin,
                        if remote {
                            "PDF remote page destination must be positive"
                        } else {
                            "PDF page destination must be positive"
                        },
                    )
                })?;
            let view_text = self.pdf_link_bytes(origin)?;
            let view = crate::pdf_catalog::StartView::parse(&view_text, &mut self.pdf_input_budget)
                .map_err(|detail| {
                    self.source_map.error(
                        origin,
                        if remote {
                            format!("PDF remote page destination: {detail}")
                        } else {
                            format!("PDF page destination: {detail}")
                        },
                    )
                })?;
            if remote {
                Destination::Remote(PdfRemoteDestination::Page { index, view })
            } else {
                Destination::Local(PdfLinkTarget::GoToPage(PdfPageDestination { index, view }))
            }
        } else if self.measurement_keyword("name", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            let name = crate::pdf_input::destination_name(&bytes, &mut self.pdf_input_budget)
                .map_err(|message| self.source_map.error(origin, message))?;
            if file.is_some() {
                Destination::Remote(PdfRemoteDestination::Named(name))
            } else {
                Destination::Local(PdfLinkTarget::GoTo(name))
            }
        } else if self.measurement_keyword("num", origin)? {
            if file.is_some() {
                return Err(self.source_map.error(
                    origin,
                    format!("{primitive} goto file cannot use a numeric destination"),
                ));
            }
            let number = self.scan_pdf_destination_number(origin, MAX_PDF_DESTINATION_REFERENCE)?;
            Destination::Local(PdfLinkTarget::GoToNumber(number))
        } else {
            return Err(self
                .source_map
                .error(origin, "expected a named, numeric or page PDF destination"));
        };
        let new_window = if self.measurement_keyword("newwindow", origin)? {
            Some(true)
        } else if self.measurement_keyword("nonewwindow", origin)? {
            Some(false)
        } else {
            None
        };
        if new_window.is_some() && file.is_none() {
            return Err(self.source_map.error(
                origin,
                format!("{primitive} newwindow options require a file action"),
            ));
        }
        let Some(file) = file else {
            let Destination::Local(target) = destination else {
                unreachable!("remote destinations require a file action")
            };
            return Ok(ScannedGoto {
                target,
                structure: local_structure,
            });
        };
        let Destination::Remote(destination) = destination else {
            unreachable!("local destinations have no file action")
        };
        Ok(ScannedGoto {
            target: PdfLinkTarget::GoToRemote(PdfRemoteTarget {
                file: PdfRemoteFile::Direct(file),
                destination,
                new_window,
                structure: remote_structure,
            }),
            structure: None,
        })
    }

    fn scan_pdf_startlink(&mut self, origin: Origin) -> Result<Operation, CompileError> {
        let dimensions = self.scan_pdf_rule_dimensions(origin)?;
        let attributes = if self.measurement_keyword("attr", origin)? {
            self.pdf_link_bytes(origin)?
        } else {
            Vec::new()
        };
        let mut attributes = links::link_attributes(&attributes, &mut self.pdf_input_budget)
            .map_err(|message| self.source_map.error(origin, message))?;
        let (target, structure) = if self.measurement_keyword("goto", origin)? {
            if attributes.target.is_some() {
                return Err(self.source_map.error(
                    origin,
                    "\\pdfstartlink cannot combine /A attributes with goto",
                ));
            }
            let goto = self.scan_pdf_goto_action(origin, "\\pdfstartlink")?;
            (goto.target, goto.structure)
        } else if self.measurement_keyword("thread", origin)? {
            if attributes.target.is_some() {
                return Err(self.source_map.error(
                    origin,
                    "\\pdfstartlink cannot combine /A attributes with thread",
                ));
            }
            let action = self.scan_pdf_thread_action(origin)?;
            (PdfLinkTarget::Thread(action), None)
        } else if self.measurement_keyword("user", origin)? {
            let action = self.pdf_link_bytes(origin)?;
            let user = links::user_action(&action, &mut self.pdf_input_budget)
                .map_err(|message| self.source_map.error(origin, message))?;
            if let Some(user) = user {
                attributes
                    .merge_user(user)
                    .map_err(|message| self.source_map.error(origin, message))?;
            }
            let target = attributes.target.take();
            match (attributes.subtype, target) {
                (_, Some(target)) => (target, None),
                (Some(links::PdfLinkSubtype::Widget), None) => (PdfLinkTarget::NoAction, None),
                (_, None) => {
                    return Err(self
                        .source_map
                        .error(origin, "\\pdfstartlink user action requires /A"));
                }
            }
        } else {
            return Err(self.source_map.error(
                origin,
                "unsupported \\pdfstartlink action (expected goto name, goto num, goto page, thread or user)",
            ));
        };
        let link = links::link(self.images.register_link(), attributes, target, structure);
        Ok(Operation::Start(LinkSpec {
            dimensions,
            link: Rc::new(link),
        }))
    }

    fn scan_pdf_thread_attributes(
        &mut self,
        origin: Origin,
    ) -> Result<Option<PdfEntries>, CompileError> {
        if !self.measurement_keyword("attr", origin)? {
            return Ok(None);
        }
        let bytes = self.pdf_link_bytes(origin)?;
        let entries =
            PdfEntries::parse_with_budget(&bytes, &mut self.pdf_input_budget, Some(origin))
                .map_err(|message| {
                    self.source_map
                        .error(origin, format!("\\pdfthread attr: {message}"))
                })?;
        if entries.contains(b"F") {
            return Err(self
                .source_map
                .error(origin, "\\pdfthread attr cannot contain /F"));
        }
        Ok(Some(entries))
    }

    fn scan_pdf_thread_key(&mut self, origin: Origin) -> Result<PdfThreadKey, CompileError> {
        if self.measurement_keyword("name", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            let name = crate::pdf_input::destination_name(&bytes, &mut self.pdf_input_budget)
                .map_err(|message| self.source_map.error(origin, message))?;
            Ok(PdfThreadKey::Named(name))
        } else if self.measurement_keyword("num", origin)? {
            let value = self.read_integer(origin)?;
            let limit = MAX_PDF_NUMERIC_DESTINATION;
            if value <= 0 {
                return Err(self
                    .source_map
                    .error(origin, "PDF thread num identifier must be positive"));
            }
            if value > i64::from(limit) {
                return Err(self.source_map.error(
                    origin,
                    format!("PDF thread num number too big (maximum {limit})"),
                ));
            }
            Ok(PdfThreadKey::Numeric(value as u32))
        } else {
            Err(self
                .source_map
                .error(origin, "expected a named or numeric PDF thread identifier"))
        }
    }

    fn scan_pdf_thread_action(&mut self, origin: Origin) -> Result<PdfThreadAction, CompileError> {
        let file = if self.measurement_keyword("file", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            Some(PdfRemoteFile::Direct(
                links::remote_file_string(&bytes, &mut self.pdf_input_budget)
                    .map_err(|message| self.source_map.error(origin, message))?,
            ))
        } else {
            None
        };
        let destination = if self.measurement_keyword("name", origin)? {
            let bytes = self.pdf_link_bytes(origin)?;
            let name = crate::pdf_input::destination_name(&bytes, &mut self.pdf_input_budget)
                .map_err(|message| self.source_map.error(origin, message))?;
            PdfThreadDestination::Named(name)
        } else if self.measurement_keyword("num", origin)? {
            let value = self.read_integer(origin)?;
            let limit = MAX_PDF_NUMERIC_DESTINATION;
            if value <= 0 {
                return Err(self
                    .source_map
                    .error(origin, "PDF thread num identifier must be positive"));
            }
            if value > i64::from(limit) {
                return Err(self.source_map.error(
                    origin,
                    format!("PDF thread num number too big (maximum {limit})"),
                ));
            }
            PdfThreadDestination::Numeric(value as u32)
        } else {
            return Err(self
                .source_map
                .error(origin, "expected a named or numeric PDF thread identifier"));
        };
        Ok(PdfThreadAction {
            destination,
            file,
            bead: None,
        })
    }

    fn scan_pdf_structure_object(&mut self, origin: Origin) -> Result<u32, CompileError> {
        let number = self.read_integer(origin)?;
        u32::try_from(number)
            .ok()
            .filter(|&number| number != 0 && number <= MAX_PDF_DESTINATION_REFERENCE)
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "\\pdfdest struct requires a positive PDF object number",
                )
            })
    }

    fn pdf_link_bytes(&mut self, origin: Origin) -> Result<Vec<u8>, CompileError> {
        const LIMIT: usize = 65536;
        let tokens = self.scan_braced_whatsit_tokens(origin, "PDF link", LIMIT)?;
        let bytes = self.whatsit_bytes(&tokens, origin)?;
        if bytes.len() > LIMIT {
            return Err(self
                .source_map
                .error(origin, "PDF link operand exceeds 64 KiB"));
        }
        Ok(bytes)
    }

    pub(super) fn warn_missing_threads(&mut self) -> Result<(), CompileError> {
        let native = self
            .shipped_pages()
            .iter()
            .flat_map(|page| page.pdf_marks())
            .filter_map(|mark| match mark {
                ShippedPdfMark::Thread { bead, .. } => Some(bead.key.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let default_origin = self.source_map.main_origin();
        let missing = {
            let source_objects = self
                .images
                .shipped_objects
                .iter()
                .map(|object| (object.id, &object.body))
                .collect::<BTreeMap<_, _>>();
            let mut scan = ThreadFallbackScan {
                native,
                source_objects: &source_objects,
                missing: Vec::new(),
                missing_indices: BTreeMap::new(),
            };
            enum MarkRef<'a> {
                Link(&'a PdfLink),
                Annotation(&'a PdfAnnotation),
            }
            let mut marks = Vec::new();
            for page in self.shipped_pages() {
                for mark in page.pdf_marks() {
                    match mark {
                        ShippedPdfMark::Link { link, origin, .. } => {
                            marks.push((link.source_id, *origin, MarkRef::Link(link.as_ref())));
                        }
                        ShippedPdfMark::Annotation {
                            annotation, origin, ..
                        } => {
                            marks.push((
                                annotation.source_id,
                                *origin,
                                MarkRef::Annotation(annotation.as_ref()),
                            ));
                        }
                        ShippedPdfMark::Destination { .. }
                        | ShippedPdfMark::NumericDestination { .. }
                        | ShippedPdfMark::StructureDestination { .. }
                        | ShippedPdfMark::Thread { .. } => {}
                    }
                }
            }
            marks.sort_unstable_by_key(|(id, _, _)| *id);
            for (_, origin, mark) in marks {
                match mark {
                    MarkRef::Link(link) => {
                        let mut stack = BTreeSet::new();
                        scan.link_target(&link.target, origin, &mut stack, 0);
                        for step in &link.action_next {
                            scan.action_step(step, origin, &mut stack, 1);
                        }
                        for item in &link.additional_actions {
                            scan.annotation_action(&item.action, origin, &mut stack, 1);
                        }
                    }
                    MarkRef::Annotation(annotation) => {
                        let mut stack = BTreeSet::new();
                        for action in &annotation.actions {
                            scan.annotation_action(action, origin, &mut stack, 0);
                        }
                        for item in &annotation.additional_actions {
                            scan.annotation_action(&item.action, origin, &mut stack, 0);
                        }
                    }
                }
            }
            for outline in &self.page.pdf_links.outlines {
                scan.outline(outline, outline.origin.unwrap_or(default_origin));
            }
            if let Some(catalog) = &self.pdf_catalog {
                let origin = catalog.open_action_origin.unwrap_or(default_origin);
                scan.catalog(catalog.open_action.as_ref(), origin);
            }
            scan.missing
        };
        // pdfTeX warns while emitting the newest-first /Threads array.
        for (key, origin) in missing.into_iter().rev() {
            let label = match &key {
                PdfThreadKey::Named(name) => {
                    format!("name{{{}}}", String::from_utf8_lossy(name))
                }
                PdfThreadKey::Numeric(number) => format!("num{number}"),
            };
            self.queue_execution_warning(
                origin,
                format!(
                    "PDF thread destination {label} has been referenced but does not exist, replaced by a fixed one"
                ),
            )?;
        }
        Ok(())
    }
}

struct ThreadFallbackScan<'a> {
    native: BTreeSet<PdfThreadKey>,
    source_objects: &'a BTreeMap<u32, &'a PdfObject>,
    missing: Vec<(PdfThreadKey, Origin)>,
    missing_indices: BTreeMap<PdfThreadKey, usize>,
}

impl ThreadFallbackScan<'_> {
    fn record_action(&mut self, action: &PdfThreadAction, origin: Origin) {
        if action.file.is_some() {
            return;
        }
        let key = match &action.destination {
            PdfThreadDestination::Named(name) => PdfThreadKey::Named(name.clone()),
            PdfThreadDestination::Numeric(number) => PdfThreadKey::Numeric(*number),
            PdfThreadDestination::Object(_) => return,
        };
        if self.native.contains(&key) || self.missing_indices.contains_key(&key) {
            return;
        }
        let index = self.missing.len();
        self.missing_indices.insert(key.clone(), index);
        self.missing.push((key, origin));
    }

    fn link_target(
        &mut self,
        target: &PdfLinkTarget,
        origin: Origin,
        stack: &mut BTreeSet<u32>,
        depth: usize,
    ) {
        if depth > 16 {
            return;
        }
        match target {
            PdfLinkTarget::Thread(action) => self.record_action(action, origin),
            PdfLinkTarget::ActionObject(source) => {
                self.source_action(*source, origin, stack, depth + 1);
            }
            _ => {}
        }
    }

    fn parsed_action(
        &mut self,
        action: &PdfAction,
        origin: Origin,
        stack: &mut BTreeSet<u32>,
        depth: usize,
    ) {
        if depth > 16 {
            return;
        }
        self.link_target(&action.target, origin, stack, depth);
        for step in &action.next {
            self.action_step(step, origin, stack, depth + 1);
        }
    }

    fn action_step(
        &mut self,
        step: &PdfActionStep,
        origin: Origin,
        stack: &mut BTreeSet<u32>,
        depth: usize,
    ) {
        if depth > 16 {
            return;
        }
        match step {
            PdfActionStep::Inline(action) => self.parsed_action(action, origin, stack, depth),
            PdfActionStep::Object(source) => {
                self.source_action(*source, origin, stack, depth + 1);
            }
        }
    }

    fn source_action(
        &mut self,
        source: u32,
        origin: Origin,
        stack: &mut BTreeSet<u32>,
        depth: usize,
    ) {
        if depth > 16 || !stack.insert(source) {
            return;
        }
        if let Some(object) = self.source_objects.get(&source)
            && let Ok(action) = object.action()
        {
            self.parsed_action(&action, origin, stack, depth);
        }
        stack.remove(&source);
    }

    fn annotation_action(
        &mut self,
        action: &PdfAnnotationAction,
        origin: Origin,
        stack: &mut BTreeSet<u32>,
        depth: usize,
    ) {
        match action {
            PdfAnnotationAction::Direct(action) => {
                self.parsed_action(action, origin, stack, depth);
            }
            PdfAnnotationAction::Object(source) => {
                self.source_action(*source, origin, stack, depth + 1);
            }
        }
    }

    fn outline(&mut self, outline: &PdfOutline, origin: Origin) {
        if let PdfOutlineTarget::Thread(action) = &outline.target {
            self.record_action(action, origin);
        }
        let mut stack = BTreeSet::new();
        for step in &outline.action_next {
            self.action_step(step, origin, &mut stack, 1);
        }
    }

    fn catalog(&mut self, action: Option<&crate::pdf_catalog::OpenAction>, origin: Origin) {
        use crate::pdf_catalog::OpenAction;
        let Some(action) = action else {
            return;
        };
        let mut stack = BTreeSet::new();
        match action {
            OpenAction::Action { action, .. } => {
                self.parsed_action(action, origin, &mut stack, 0);
            }
            OpenAction::ActionObject(source) => {
                self.source_action(*source, origin, &mut stack, 0);
            }
            OpenAction::GoToSource { next, .. } => {
                for step in next {
                    self.action_step(step, origin, &mut stack, 0);
                }
            }
            OpenAction::Page { .. }
            | OpenAction::Named(_)
            | OpenAction::Numeric(_)
            | OpenAction::PageSource { .. } => {}
        }
    }
}

fn outline_target(target: PdfLinkTarget) -> PdfOutlineTarget {
    match target {
        PdfLinkTarget::GoTo(name) => PdfOutlineTarget::Named(name),
        PdfLinkTarget::GoToNumber(number) => PdfOutlineTarget::Numeric(number),
        PdfLinkTarget::GoToPage(destination) => PdfOutlineTarget::Page(destination),
        PdfLinkTarget::GoToSourcePage { source, view } => {
            PdfOutlineTarget::GoToSourcePage { source, view }
        }
        PdfLinkTarget::GoToDestinationObject(source) => {
            PdfOutlineTarget::GoToDestinationObject(source)
        }
        PdfLinkTarget::GoToRemote(remote) => PdfOutlineTarget::Remote(remote),
        PdfLinkTarget::Uri(uri) => PdfOutlineTarget::Uri(uri),
        PdfLinkTarget::Launch(launch) => PdfOutlineTarget::Launch(launch),
        PdfLinkTarget::JavaScript(action) => PdfOutlineTarget::JavaScript(action),
        PdfLinkTarget::SetOcgState(action) => PdfOutlineTarget::SetOcgState(action),
        PdfLinkTarget::ResetForm(action) => PdfOutlineTarget::ResetForm(action),
        PdfLinkTarget::SubmitForm(action) => PdfOutlineTarget::SubmitForm(action),
        PdfLinkTarget::Thread(action) => PdfOutlineTarget::Thread(action),
        PdfLinkTarget::Viewer(viewer) => PdfOutlineTarget::Viewer(viewer),
        PdfLinkTarget::ActionObject(_) => {
            unreachable!("direct action dictionaries never decode as indirect action objects")
        }
        PdfLinkTarget::NoAction => unreachable!("outlines require an action target"),
    }
}
