//! Source-profile TeX page execution, separate from native article layout.
use super::boxes::{BoxKind, BoxNode, GlueKind, TexBox};
use super::diagnostics::BoxError;
use super::dimensions::{Glue, MAX_DIMENSION, Magnification, RegisterKind};
use super::math_list::MathNode;
use super::parameters::{
    DEFAULT_PK_DPI, GlueParameter, H_OFFSET, PDF_DECIMAL_DIGITS, PDF_H_ORIGIN, PDF_PAGE_HEIGHT,
    PDF_PAGE_WIDTH, PDF_PK_RESOLUTION, PDF_SUPPRESS_WARNING_DUP_DEST, PDF_V_ORIGIN, V_OFFSET,
};
use super::pdf_graphics::{PdfGraphicsOperand, PdfGraphicsOperation};
use super::shipout::{ListCoordinates, ShippedForms};
use super::specials::ShippedSpecial;
use super::*;
use crate::pdf_objects::PdfEntries;

mod direction;

const IGNORE_DEPTH: i64 = -65_536_000;
const OUTPUT_PENALTY: u16 = 41038;
const MAX_DEAD_CYCLES: u16 = 41039;
const MAX_SHIPOUTS: usize = 10_000;
const MAX_SHIPOUT_NODE_WORK: usize = 2_000_000;
const MAX_PDF_GRAPHICS_SAVES: usize = 64;

#[derive(Default)]
pub(super) struct ShipoutEffects {
    pub(super) specials: Vec<ShippedSpecial>,
    pub(super) interword_spaces: PdfInterwordSpaces,
    interword_enabled: bool,
    links: pdf_links::Page,
    pdf_saves: Vec<GraphicsSave>,
    marked_content: Vec<Origin>,
    mcids: std::collections::BTreeSet<u32>,
    link_transform: Option<pdf_links::Affine>,
    pub(super) colors: Vec<PdfColor>,
    pub(super) deferred_literals: Vec<PdfLiteral>,
    forms: Vec<usize>,
    is_form: bool,
}

struct GraphicsSave {
    link_transform: Option<pdf_links::Affine>,
    origin: Origin,
    point: [i64; 2],
    literal: bool,
}

struct ActiveThreadSpan {
    spec: pdf_links::ThreadSpec,
    origin: Origin,
    start_x: i64,
    start_pen: i64,
    max_right: i64,
    transform: Option<pdf_links::Affine>,
}

impl ShipoutEffects {
    fn new(interword_enabled: bool) -> Self {
        Self {
            interword_enabled,
            interword_spaces: PdfInterwordSpaces {
                initially_enabled: interword_enabled,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn save_graphics(
        &mut self,
        origin: Origin,
        point: [i64; 2],
        literal: bool,
    ) -> Result<(), &'static str> {
        if self.pdf_saves.len() >= MAX_PDF_GRAPHICS_SAVES {
            return Err("PDF graphics save depth exceeds 64");
        }
        self.pdf_saves
            .try_reserve(1)
            .map_err(|_| "could not allocate PDF graphics saves")?;
        self.pdf_saves.push(GraphicsSave {
            link_transform: self.link_transform,
            origin,
            point,
            literal,
        });
        Ok(())
    }

    fn pdf_graphics(
        &mut self,
        operation: PdfGraphicsOperation,
        origin: Origin,
        [x, y]: [i64; 2],
    ) -> Result<Option<[i64; 2]>, String> {
        match operation {
            PdfGraphicsOperation::Literal(literal) => {
                literal.visit(|op| {
                    match op {
                        PdfLiteralOp::BeginMarkedContent(id) => {
                            if self.marked_content.len() >= 256 {
                                return Err("PDF marked content nesting exceeds 256 levels".into());
                            }
                            if let Some(id) = id
                                && !self.mcids.insert(id)
                            {
                                return Err("duplicate /MCID in PDF content stream".into());
                            }
                            self.marked_content.push(origin);
                        }
                        PdfLiteralOp::BeginMarkedContentProperty(_)
                        | PdfLiteralOp::BeginMarkedContentOcDictionary(_) => {
                            if self.marked_content.len() >= 256 {
                                return Err("PDF marked content nesting exceeds 256 levels".into());
                            }
                            self.marked_content.push(origin);
                        }
                        PdfLiteralOp::EndMarkedContent => {
                            self.marked_content
                                .pop()
                                .ok_or("unmatched EMC in \\pdfliteral")?;
                        }
                        PdfLiteralOp::Save => self.save_graphics(origin, [x, y], true)?,
                        PdfLiteralOp::Restore => {
                            self.pdf_saves
                                .pop()
                                .filter(|save| save.literal)
                                .ok_or("unmatched Q in \\pdfliteral")?;
                        }
                        _ => {}
                    }
                    Ok(())
                })?;
            }
            PdfGraphicsOperation::InterwordSpace(enabled) => self.interword_enabled = enabled,
            PdfGraphicsOperation::FakeSpace => {}
            PdfGraphicsOperation::Save => self.save_graphics(origin, [x, y], false)?,
            PdfGraphicsOperation::Restore => {
                let saved = self
                    .pdf_saves
                    .pop()
                    .filter(|save| !save.literal)
                    .ok_or("unmatched \\pdfrestore on the shipped page")?;
                self.link_transform = saved.link_transform;
                let [saved_x, saved_y] = saved.point;
                let [dx, dy] = [
                    x.checked_sub(saved_x)
                        .ok_or("PDF graphics position overflow")?,
                    y.checked_sub(saved_y)
                        .ok_or("PDF graphics position overflow")?,
                ];
                return Ok(([dx, dy] != [0, 0]).then_some([dx, dy]));
            }
            PdfGraphicsOperation::SetMatrix(matrix) => {
                if !self.is_form {
                    let local = pdf_links::Affine::from_pdf_matrix(matrix.coefficients(), [x, y]);
                    self.link_transform = Some(match self.link_transform {
                        Some(previous) => previous.then_local(local),
                        None => local,
                    });
                }
            }
            PdfGraphicsOperation::Color(paint) => {
                self.colors
                    .try_reserve(1)
                    .map_err(|_| "could not allocate shipped PDF color list".to_string())?;
                self.colors.push(paint);
            }
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
enum PdfPrecision {
    Host,
    Digits(u8),
}

/// A shipped source-profile page, retaining its immutable semantic box tree.
/// Painting of arbitrary TFM faces is a separate backend integration step.
#[derive(Clone)]
pub struct ShippedPage {
    /// TeX's ten page identifiers at shipout, before expanding deferred writes.
    pub counts: [i64; 10],
    pub width_sp: i64,
    pub height_sp: i64,
    pub depth_sp: i64,
    /// TeX's driver offsets captured at this shipout, before later assignments.
    pub hoffset_sp: i64,
    pub voffset_sp: i64,
    /// pdfTeX paper parameters at shipout. Zero derives that axis from the
    /// shipped box and driver offsets. Absence selects legacy paper sizing.
    pub pdf_page_dimensions_sp: Option<[i64; 2]>,
    /// Assigned pdfTeX origins. The renderer supplies the fallback for an absent axis.
    pub pdf_origins_sp: [Option<i64>; 2],
    /// The compression register can change between shipouts.
    pub pdf_stream_compression: PdfStreamCompression,
    pub pdf_attributes: Option<PdfEntries>,
    pub pdf_resources: Option<PdfEntries>,
    pub interword_spaces: PdfInterwordSpaces,
    pdf_precision: PdfPrecision,
    pub origin: Origin,
    magnification: Magnification,
    pub(crate) value: Rc<TexBox>,
    specials: Vec<ShippedSpecial>,
    pub(super) initial_color: PdfColor,
    pub(super) colors: Vec<PdfColor>,
    pub(super) deferred_literals: Vec<PdfLiteral>,
    pub(super) forms: ShippedForms,
    pdf_marks: Vec<ShippedPdfMark>,
}
impl ShippedPage {
    pub fn pdf_marks(&self) -> &[ShippedPdfMark] {
        &self.pdf_marks
    }
    /// Coordinate precision fixed at the first shipout. An unset register
    /// preserves the host's full-precision writer.
    pub fn pdf_decimal_digits(&self) -> Option<u8> {
        match self.pdf_precision {
            PdfPrecision::Host => None,
            PdfPrecision::Digits(digits) => Some(digits),
        }
    }

    /// Output scale frozen by TeX. The box and display list retain logical scaled points.
    pub fn magnification(&self) -> Magnification {
        self.magnification
    }

    pub fn node_count(&self) -> usize {
        self.value.nodes.len()
    }
    pub fn specials(&self) -> &[ShippedSpecial] {
        &self.specials
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Shipout,
    Special,
    Deadcycles,
    Insertpenalties,
    Dimension(u8),
    Lastpenalty,
    Lastkern,
    Lastskip,
    Lastnodetype,
    Unskip,
    Unkern,
    Unpenalty,
}
impl Command {
    pub(super) fn assignment(self) -> bool {
        matches!(
            self,
            Self::Deadcycles | Self::Insertpenalties | Self::Dimension(_)
        )
    }
    pub(super) fn removes(self, node: &BoxNode) -> bool {
        matches!(
            (self, node),
            (Self::Unskip, BoxNode::Glue { .. })
                | (Self::Unkern, BoxNode::Kern { .. })
                | (Self::Unpenalty, BoxNode::Penalty { .. })
        )
    }
    pub(super) fn integer(self) -> bool {
        matches!(
            self,
            Self::Deadcycles | Self::Insertpenalties | Self::Lastpenalty | Self::Lastnodetype
        )
    }
}

#[derive(Clone)]
pub(super) struct State {
    pub(super) builder: super::page_break::State,
    pub(super) output_active: bool,
    pub(super) output_mode_entry: super::list_diagnostics::ModeEntry,
    suspended_math: Option<super::math_execution::SuspendedMath>,
    pub(super) output_nodes: Vec<BoxNode>,
    pub(super) held_insertions: Vec<BoxNode>,
    build_requested: bool,
    pub(super) prevdepth: i64,
    pub(super) prev_graf: i64,
    pub(super) output_prev_graf: i64,
    output_prevdepth: i64,
    pub(super) dead_cycles: i64,
    shipped: Vec<ShippedPage>,
    page_refs: std::collections::BTreeMap<usize, (u32, Origin)>,
    pub(super) pdf_links: pdf_links::State,
    pdf_precision: Option<PdfPrecision>,
    interword_enabled: bool,
    pdf_pk_resolution: u16,
    dvi_magnification: Option<Magnification>,
    shipout_work: usize,
    direction_work: usize,
    pub(super) special_traces: std::collections::HashSet<u32>,
    pub(super) special_bytes: usize,
    pub(super) colors: super::pdf_graphics::color::Stacks,
}
impl Default for State {
    fn default() -> Self {
        Self {
            builder: super::page_break::State::default(),
            output_active: false,
            output_mode_entry: Default::default(),
            suspended_math: None,
            output_nodes: Vec::new(),
            held_insertions: Vec::new(),
            build_requested: false,
            prevdepth: IGNORE_DEPTH,
            prev_graf: 0,
            output_prev_graf: 0,
            output_prevdepth: IGNORE_DEPTH,
            dead_cycles: 0,
            shipped: Vec::new(),
            page_refs: Default::default(),
            pdf_links: Default::default(),
            pdf_precision: None,
            interword_enabled: false,
            pdf_pk_resolution: DEFAULT_PK_DPI as u16,
            dvi_magnification: None,
            shipout_work: 0,
            direction_work: 0,
            special_traces: std::collections::HashSet::new(),
            special_bytes: 0,
            colors: Default::default(),
        }
    }
}
impl State {
    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        if self.output_active || !self.output_nodes.is_empty() || !self.held_insertions.is_empty() {
            Some("cannot capture a format during an output routine")
        } else if !self.pdf_links.outlines.is_empty() {
            Some("cannot capture a format with PDF outlines")
        } else if !self.shipped.is_empty() {
            Some("consume shipped initialization pages before capturing a format")
        } else {
            self.builder.format_boundary_error()
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn expand_pdf_page_ref(&mut self, origin: Origin) -> Result<(), CompileError> {
        let page = self.scan_integer(origin, MissingNumber::Recover)?;
        let index = usize::try_from(page)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .ok_or_else(|| {
                self.source_map
                    .error(origin, r"\pdfpageref: invalid page number")
            })?;
        let id = if let Some(&(id, _)) = self.page.page_refs.get(&index) {
            id
        } else {
            if self.page.page_refs.len() >= MAX_SHIPOUTS {
                return Err(self
                    .source_map
                    .error(origin, "PDF page reference limit exceeded"));
            }
            self.retain_special_trace(origin, origin)?;
            let id = self.images.next_id();
            self.page.page_refs.insert(index, (id, origin));
            id
        };
        self.push_decimal(i64::from(id), origin)
    }

    /// Source object numbers paired with zero-based physical page indices.
    pub fn shipped_pdf_page_references(&self) -> impl Iterator<Item = (u32, usize)> {
        self.page
            .page_refs
            .range(..self.page.shipped.len())
            .map(|(&page, &(id, _))| (id, page))
    }

    pub(super) fn finish_pdf_links(&mut self) -> Result<(), CompileError> {
        if !matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
            for (page, (_, origin)) in self.page.page_refs.split_off(&self.page.shipped.len()) {
                self.queue_execution_warning(
                    origin,
                    format!("Page {} has been referenced but does not exist!", page + 1),
                )?;
            }
        }
        if let Some(start) = self.page.pdf_links.unfinished() {
            return Err(self
                .source_map
                .error(start, "unclosed \\pdfstartlink at end of job"));
        }
        let shipped_pages = self.page.shipped.len();
        for (page, origin) in self.page.pdf_links.take_missing_pages(shipped_pages) {
            self.queue_execution_warning(
                origin,
                format!(
                    "Page {} has been referenced but does not exist!",
                    u64::from(page) + 1
                ),
            )?;
        }
        for (target, origin) in self.page.pdf_links.take_unresolved() {
            self.queue_execution_warning(
                origin,
                format!(
                    "PDF destination {} has been referenced but does not exist, replaced by a fixed one",
                    target.warning_label()
                ),
            )?;
            let first = self.page.shipped.first_mut().ok_or_else(|| {
                self.source_map
                    .error(origin, "missing first page for unresolved PDF destination")
            })?;
            let mark = match target {
                pdf_links::DestinationId::Named(name) => ShippedPdfMark::Destination {
                    name,
                    point_sp: [0, 0],
                    view: PdfDestinationView::Fit,
                    origin,
                },
                pdf_links::DestinationId::Numeric(number) => ShippedPdfMark::NumericDestination {
                    number,
                    point_sp: [0, 0],
                    view: PdfDestinationView::Fit,
                    origin,
                },
            };
            first.pdf_marks.push(mark);
        }
        for (target, origin) in self.page.pdf_links.take_unresolved_structures() {
            self.queue_execution_warning(
                origin,
                format!(
                    "PDF structure destination {} has been referenced but does not exist, replaced by a fixed one",
                    target.warning_label()
                ),
            )?;
            let first = self.page.shipped.first_mut().ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "missing first page for unresolved PDF structure destination",
                )
            })?;
            first.pdf_marks.push(ShippedPdfMark::StructureDestination {
                key: target,
                target: super::pdf_links::PdfStructureDestinationTarget::FirstPage,
                point_sp: [0, 0],
                view: PdfDestinationView::Fit,
                origin,
            });
        }
        Ok(())
    }

    pub fn shipped_pages(&self) -> &[ShippedPage] {
        &self.page.shipped
    }
    pub fn take_shipped_pages(&mut self) -> Vec<ShippedPage> {
        std::mem::take(&mut self.page.shipped)
    }

    pub(super) fn register_page_primitives(&mut self) {
        for (name, command) in [
            ("shipout", Command::Shipout),
            ("special", Command::Special),
            ("deadcycles", Command::Deadcycles),
            ("insertpenalties", Command::Insertpenalties),
            ("pagegoal", Command::Dimension(0)),
            ("pagetotal", Command::Dimension(1)),
            ("pagestretch", Command::Dimension(2)),
            ("pagefilstretch", Command::Dimension(3)),
            ("pagefillstretch", Command::Dimension(4)),
            ("pagefilllstretch", Command::Dimension(5)),
            ("pageshrink", Command::Dimension(6)),
            ("pagedepth", Command::Dimension(7)),
            ("lastpenalty", Command::Lastpenalty),
            ("lastkern", Command::Lastkern),
            ("lastskip", Command::Lastskip),
            ("lastnodetype", Command::Lastnodetype),
            ("unskip", Command::Unskip),
            ("unkern", Command::Unkern),
            ("unpenalty", Command::Unpenalty),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Page(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }
    pub(super) fn page_integer(&self, command: Command) -> i64 {
        if self.in_source_math() {
            match command {
                Command::Lastnodetype => {
                    return match self.source_math_tail() {
                        Some(MathNode::Kern { .. }) => 12,
                        Some(MathNode::Glue { .. }) => 11,
                        Some(MathNode::Passthrough(node, _)) => super::page_break::node_type(node),
                        Some(_) => 15,
                        None => -1,
                    };
                }
                Command::Lastpenalty => {
                    return match self.source_math_tail() {
                        Some(MathNode::Passthrough(BoxNode::Penalty { value, .. }, _)) => *value,
                        _ => 0,
                    };
                }
                _ => {}
            }
        }
        match command {
            Command::Deadcycles => self.page.dead_cycles,
            Command::Insertpenalties => self.page.builder.insert_penalties(),
            Command::Lastnodetype if self.in_output_expansion() => -1,
            // Expandable queries can run while the ligature scanner is still
            // collecting a word. TeX exposes a character tail at that point;
            // final ligature nodes become visible after the word boundary.
            Command::Lastnodetype if self.has_pending_box_word() => 0,
            Command::Lastnodetype => match self.current_list_tail() {
                Some(node) => super::page_break::node_type(&node),
                None if self.in_box_builder() || self.page.output_active => -1,
                None => self.page.builder.last_node_type(),
            },
            Command::Lastpenalty if self.in_output_expansion() || self.has_pending_box_word() => 0,
            Command::Lastpenalty => match self.current_list_tail() {
                Some(BoxNode::Penalty { value, .. }) => value,
                Some(_) => 0,
                None if self.in_box_builder() || self.page.output_active => 0,
                None => self.page.builder.last_penalty(),
            },
            _ => unreachable!("integer page command"),
        }
    }
    pub(super) fn page_measurement(&self, token: TexToken) -> Option<(RegisterKind, Glue)> {
        if self.in_source_math() {
            match self.primitive_meaning(token.kind)? {
                Primitive::Page(Command::Lastskip) => return Some(self.source_math_tail_glue()),
                Primitive::Page(Command::Lastkern) => {
                    return Some((
                        RegisterKind::Dimen,
                        Glue::scalar(match self.source_math_tail() {
                            Some(
                                MathNode::Kern { width, .. }
                                | MathNode::Passthrough(BoxNode::Kern { width, .. }, _),
                            ) => *width,
                            _ => 0,
                        }),
                    ));
                }
                _ => {}
            }
        }
        match self.primitive_meaning(token.kind)? {
            Primitive::Page(Command::Dimension(index)) => Some((
                RegisterKind::Dimen,
                Glue::scalar(
                    self.page
                        .builder
                        .dimension(index as usize, self.page.output_active),
                ),
            )),
            Primitive::Page(Command::Lastkern)
                if self.in_output_expansion() || self.has_pending_box_word() =>
            {
                Some((RegisterKind::Dimen, Glue::default()))
            }
            Primitive::Page(Command::Lastskip)
                if self.in_output_expansion() || self.has_pending_box_word() =>
            {
                Some((RegisterKind::Skip, Glue::default()))
            }
            Primitive::Page(Command::Lastkern) => Some((
                RegisterKind::Dimen,
                Glue::scalar(match self.current_list_tail() {
                    Some(BoxNode::Kern { width, .. }) => width,
                    Some(_) => 0,
                    None if self.in_box_builder() || self.page.output_active => 0,
                    None => self.page.builder.last_kern(),
                }),
            )),
            Primitive::Page(Command::Lastskip) => Some((
                RegisterKind::Skip,
                match self.current_list_tail() {
                    Some(BoxNode::Glue { spec, .. }) => spec,
                    Some(_) => Glue::default(),
                    None if self.in_box_builder() || self.page.output_active => Glue::default(),
                    None => self.page.builder.last_skip().unwrap_or_default(),
                },
            )),
            _ => None,
        }
    }
    pub(super) fn current_output_tail(&self) -> Option<&BoxNode> {
        self.page.output_nodes.last()
    }
    pub(super) fn output_lastbox(&mut self) -> Option<Rc<TexBox>> {
        if !matches!(self.page.output_nodes.last(), Some(BoxNode::Box { .. })) {
            return None;
        }
        match self.page.output_nodes.pop().expect("last box checked") {
            BoxNode::Box { value, .. } => Some(value),
            _ => unreachable!(),
        }
    }
    pub(super) fn source_prevdepth(&self) -> i64 {
        if self.page.output_active {
            self.page.output_prevdepth
        } else {
            self.page.prevdepth
        }
    }
    pub(super) fn set_source_prevdepth(&mut self, value: i64) {
        if self.page.output_active {
            self.page.output_prevdepth = value;
        } else {
            self.page.prevdepth = value;
        }
    }

    pub(super) fn execute_page(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::Special => self.execute_special(origin),
            Command::Deadcycles | Command::Insertpenalties => {
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                if command == Command::Deadcycles {
                    self.page.dead_cycles = value;
                } else {
                    self.page.builder.set_insert_penalties(value);
                }
                Ok(())
            }
            Command::Dimension(index) => {
                self.consume_optional_equals()?;
                let value = self.read_dimension(origin)?;
                self.page
                    .builder
                    .set_dimension(index as usize, value)
                    .map_err(|message| self.source_map.error(origin, message))
            }
            Command::Shipout => {
                let next = self
                    .next_nonspace_expanded()?
                    .ok_or_else(|| self.source_map.error(origin, "missing box after shipout"))?;
                if let Some((value, shift)) =
                    self.read_box_specification(next, boxes::BoxContext::Shipout)?
                {
                    if shift != 0 {
                        return Err(self
                            .source_map
                            .error(origin, "shipout requires an unshifted box"));
                    }
                    self.ship_source_box(value, origin)?;
                }
                Ok(())
            }
            Command::Unskip | Command::Unkern | Command::Unpenalty => {
                self.delete_last_node(command, origin)
            }
            _ => Err(self
                .source_map
                .error(origin, "last-node query requires an internal-value context")),
        }
    }

    pub(super) fn enqueue_source_node(
        &mut self,
        node: BoxNode,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.count_source_node(origin)?;
        if self.page.output_active {
            if self.page.output_nodes.len() >= 131_072 {
                return Err(self
                    .source_map
                    .error(origin, "output routine list node limit exceeded"));
            }
            self.page.output_nodes.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate output routine list")
            })?;
            self.page.output_nodes.push(node);
            Ok(())
        } else {
            self.page
                .builder
                .enqueue(node)
                .map_err(|error| self.source_map.error(error.origin, error.message))
        }
    }
    pub(super) fn run_page_builder(&mut self) -> Result<(), CompileError> {
        // init_math calls build_page after installing the positive math nest
        // and everydisplay input. The output routine gets its own nest while
        // those pending tokens and the display's save level remain intact.
        if !self.page.output_active
            && self.page.build_requested
            && self.boxes.active.is_empty()
            && self.in_outer_display_math()
        {
            if self.page.suspended_math.is_some() {
                return Err(self.source_map.error(
                    self.source_map.main_origin(),
                    "cannot suspend two outer displays for output",
                ));
            }
            self.page.suspended_math = self.suspend_source_math();
        }
        // new_graf pumps the enclosing outer vertical contribution list before
        // everypar runs. Its just-created horizontal nest must survive while
        // an output routine executes in a separate internal vertical nest.
        if !self.page.output_active
            && self.page.build_requested
            && self.boxes.active.len() == 1
            && self.in_source_paragraph()
        {
            if self.boxes.paragraphs.suspended.is_some() {
                return Err(self.source_map.error(
                    self.source_map.main_origin(),
                    "cannot suspend two outer paragraphs for output",
                ));
            }
            self.boxes.paragraphs.suspended = self.boxes.active.pop();
        }
        let result = self.run_source_page_builder();
        if !self.page.output_active
            && let Some(builder) = self.boxes.paragraphs.suspended.take()
        {
            self.boxes.active.push(builder);
        }
        if !self.page.output_active {
            let suspended = self.page.suspended_math.take();
            self.restore_source_math(suspended);
        }
        result
    }
    fn run_source_page_builder(&mut self) -> Result<(), CompileError> {
        if !self.page.build_requested
            || self.runtime.native_bootstrap
            || self.in_box_builder()
            || self.page.output_active
        {
            return Ok(());
        }
        self.page.build_requested = false;
        loop {
            let origin = self.source_map.main_origin();
            let settings = super::page_break::Settings {
                goal: self.measurement_value(RegisterKind::Dimen, 42003).width,
                max_depth: self.measurement_value(RegisterKind::Dimen, 42004).width,
                top_skip: self.measurement_value(RegisterKind::Skip, GlueParameter::Top.index()),
                save_discards: self.count_value(super::parameters::SAVING_VDISCARDS) > 0,
                origin,
            };
            // The planner freezes class box/skip information only when first
            // encountered, and reads live count/dimen on later insertions.
            let mut builder = std::mem::take(&mut self.page.builder);
            let planned = builder.pump(settings, self);
            self.page.builder = builder;
            let Some(page) = planned.map_err(|error| match error {
                super::page_break::PumpError::Break(error) => {
                    self.source_map.error(error.origin, error.message)
                }
                super::page_break::PumpError::Execution(error) => error,
            })?
            else {
                return Ok(());
            };
            let origin = page.origin;
            self.set_count_value(OUTPUT_PENALTY, page.output_penalty, true, origin)?;
            self.ensure_void_output_box(BoxError::OccupiedOutput, origin)?;
            let (nodes, held) = self.extract_page_insertions(page.page, page.insertions, origin)?;
            self.page.builder.set_insert_penalties(held.len() as i64);
            self.page.held_insertions = held;
            self.update_page_marks(&nodes)?;
            let value = self.pack_page_nodes(nodes, page.goal, page.max_depth, origin)?;
            self.store_page_output_box(Some(value));
            let hook = self.tok_value(super::parameters::OUTPUT_ROUTINE);
            if !hook.is_empty() {
                if self.page.dead_cycles < self.count_value(MAX_DEAD_CYCLES) {
                    self.page.dead_cycles += 1;
                    return self.start_output_routine(hook, origin);
                }
                self.recover_output_loop(self.page.dead_cycles, origin)?;
            }
            let held = std::mem::take(&mut self.page.held_insertions);
            self.page
                .builder
                .prepend_remainder(held)
                .map_err(|error| self.source_map.error(error.origin, error.message))?;
            let value = self.page_output_box().expect("page box stored");
            self.page.builder.discards.clear();
            let shipped = self.ship_source_box(value, origin);
            self.store_page_output_box(None);
            shipped?;
        }
    }
    fn ensure_void_output_box(
        &mut self,
        error: BoxError,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if let Some(value) = self.page_output_box() {
            self.recover_box_error(error, &value, origin)?;
            self.store_page_output_box(None);
        }
        Ok(())
    }

    fn start_output_routine(
        &mut self,
        hook: Rc<[TexToken]>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.frames.len() + 3 > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "output routine input depth exceeded"));
        }
        if let Some(token) = self.lookahead.take() {
            self.frames.push(InputFrame::BackedUp {
                token,
                frozen: self.lookahead_frozen,
            });
        }
        self.frames.push(InputFrame::OutputEnd { origin });
        self.page.output_active = true;
        self.page.output_mode_entry = self.current_mode_entry();
        self.page.output_prevdepth = IGNORE_DEPTH;
        self.page.output_prev_graf = 0;
        let source = diagnostics::TokenListSource::Parameter(parameters::OUTPUT_ROUTINE);
        self.trace_token_list(source, &hook, origin)?;
        self.begin_group(GroupEntry::Output, origin)?;
        // normal_paragraph uses local internal assignments, independent of globaldefs.
        self.normal_source_paragraph(origin)?;
        let name = self.intern("output");
        let trace = self.record_expansion_trace(origin, hook[0].origin, name)?;
        let mut tokens = Vec::new();
        tokens.try_reserve_exact(hook.len()).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate output routine tokens")
        })?;
        tokens.extend(hook.iter().copied().map(|mut token| {
            token.origin.expansion = Some(trace);
            token
        }));
        self.push_token_list(source, tokens.into(), origin)?;
        let opening = self.next_nonspace_expanded()?.ok_or_else(|| {
            self.source_map
                .error(origin, "output routine is missing its opening group")
        })?;
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self
                .source_map
                .error(opening.origin, "output routine must begin with a group"));
        }
        Ok(())
    }
    pub(super) fn check_output_group_end(&mut self, origin: Origin) -> Result<(), CompileError> {
        if matches!(self.frames.last(), Some(InputFrame::OutputEnd { .. })) {
            self.frames.pop();
        } else {
            let error = || {
                self.source_map.error(
                    origin,
                    "unbalanced output routine: tokens remain after its closing group",
                )
            };
            let recovery = self.runtime.active_error_recovery().ok_or_else(error)?;
            let boundary = self
                .frames
                .iter()
                .rposition(|frame| matches!(frame, InputFrame::OutputEnd { .. }))
                .ok_or_else(error)?;
            // A brace backed up by a number scan ends its own input list.
            // TeX resumes the pending output text in the enclosing mode.
            let backed = matches!(
                self.diagnostic_backup,
                Some(super::SingleTokenContext::Reread(_))
            ) || matches!(
                self.diagnostic_frame,
                Some(InputFrame::BackedUp { .. } | InputFrame::BackedList { .. })
            );
            if !backed {
                self.report_unbalanced_output(recovery, origin)?;
                // Discard the rest of the current list without expansion.
                // Keep file and scanner boundaries intact on malformed input.
                loop {
                    if !matches!(
                        self.frames.last(),
                        Some(
                            InputFrame::TokenList { .. }
                                | InputFrame::Body { .. }
                                | InputFrame::BodyMany { .. }
                                | InputFrame::Argument { .. }
                                | InputFrame::Replay { .. }
                                | InputFrame::BackedList { .. }
                        )
                    ) || self.next_raw()?.is_none()
                    {
                        return Err(self
                            .source_map
                            .error(origin, "unbalanced output routine input"));
                    }
                    if self.diagnostic_frame.is_some() {
                        break;
                    }
                }
            }
            self.frames.remove(boundary);
        }
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        Ok(())
    }
    pub(super) fn finish_output_routine(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.page.output_active = false;
        self.page.builder.set_insert_penalties(0);
        self.ensure_void_output_box(BoxError::UnusedOutput, origin)?;
        self.page.builder.discards.clear();
        let nodes = std::mem::take(&mut self.page.output_nodes);
        self.page
            .builder
            .prepend_remainder(nodes)
            .map_err(|error| self.source_map.error(error.origin, error.message))?;
        // WEB resumes with held insertions, then the output routine's material,
        // followed by the old contribution list already waiting in the builder.
        let held = std::mem::take(&mut self.page.held_insertions);
        self.page
            .builder
            .prepend_remainder(held)
            .map_err(|error| self.source_map.error(error.origin, error.message))?;
        self.page.build_requested = true;
        self.run_page_builder()
    }

    pub(super) fn end_source_pages(&mut self, origin: Origin) -> Result<bool, CompileError> {
        if self.runtime.native_bootstrap {
            return Ok(true);
        }
        self.run_page_builder()?;
        if self.page.builder.is_empty() && self.page.dead_cycles == 0 {
            self.finish_dvi_magnification(origin)?;
            return Ok(true);
        }
        let token = self.runtime.stop_token.ok_or_else(|| {
            self.source_map
                .error(origin, "missing original stop token for page completion")
        })?;
        self.push_backed_token(token)?;
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        let empty = TexBox::empty(
            BoxKind::Horizontal,
            self.measurement_value(RegisterKind::Dimen, 42002).width,
            origin,
        );
        self.enqueue_source_node(
            BoxNode::Box {
                value: Rc::new(empty),
                shift: 0,
                origin,
            },
            origin,
        )?;
        self.enqueue_source_node(
            BoxNode::glue(
                Glue {
                    width: 0,
                    stretch: super::dimensions::Flex {
                        amount: 65_536,
                        order: 2,
                    },
                    shrink: Default::default(),
                },
                origin,
            ),
            origin,
        )?;
        self.enqueue_source_node(
            BoxNode::Penalty {
                value: -1_073_741_824,
                origin,
            },
            origin,
        )?;
        self.page.build_requested = true;
        Ok(false)
    }
    pub(super) fn request_page_build(&mut self) {
        if !self.runtime.native_bootstrap && !self.in_box_builder() && !self.page.output_active {
            self.page.build_requested = true;
        }
    }
    pub(super) fn source_pages_pending(&self) -> bool {
        !self.runtime.native_bootstrap && (!self.page.builder.is_empty() || self.page.output_active)
    }
    pub(super) fn finish_dvi_magnification(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.page.dvi_magnification.is_some() {
            self.prepare_magnification(origin)?;
        }
        Ok(())
    }

    fn shipout_magnification(&mut self, origin: Origin) -> Result<Magnification, CompileError> {
        // Only the DVI preamble and postamble consume the job magnification.
        if let Some(magnification) = self.page.dvi_magnification {
            return Ok(magnification);
        }
        let magnification = self.prepare_magnification(origin)?;
        if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
            self.page.dvi_magnification = Some(magnification);
        }
        Ok(magnification)
    }

    /// Effective bitmap resolution fixed by the first PDF page or immediate form.
    pub fn fixed_pdf_pk_resolution(&self) -> u16 {
        self.page.pdf_pk_resolution
    }

    // The first page or immediate form fixes the precision. An earlier image
    // registration may already have fixed the version without shipping either.
    fn shipout_precision(&mut self, pdf_mode: bool) -> PdfPrecision {
        *self.page.pdf_precision.get_or_insert_with(|| {
            // pdfTeX writes the fallback directly at the current assignment level.
            let mut dpi = self.counts.get(&PDF_PK_RESOLUTION).copied().unwrap_or(0);
            if pdf_mode && dpi == 0 {
                dpi = DEFAULT_PK_DPI;
                self.counts.insert(PDF_PK_RESOLUTION, dpi);
            }
            self.page.pdf_pk_resolution = dpi.clamp(72, 8000) as u16;
            match self.counts.get(&PDF_DECIMAL_DIGITS) {
                Some(&value) => PdfPrecision::Digits(value.clamp(0, 4) as u8),
                None => PdfPrecision::Host,
            }
        })
    }

    fn shipout_pdf_entries(
        &mut self,
        tokens: &[TexToken],
        operand: &str,
    ) -> Result<Option<PdfEntries>, CompileError> {
        let Some(first) = tokens.first() else {
            return Ok(None);
        };
        let bytes = self.whatsit_bytes(tokens, first.origin)?;
        PdfEntries::parse_with_budget(&bytes, &mut self.pdf_input_budget, Some(first.origin))
            .map(Some)
            .map_err(|detail| {
                self.source_map
                    .error(first.origin, format!("{operand}: {detail}"))
            })
    }

    fn pdf_page_entries(
        &mut self,
        index: u16,
        operand: &str,
    ) -> Result<Option<PdfEntries>, CompileError> {
        // pdfTeX prints the stored token list without expanding it.
        let Some(tokens) = self.toks.get(&index).cloned() else {
            return Ok(None);
        };
        self.shipout_pdf_entries(&tokens, operand)
    }

    fn ship_source_box(&mut self, value: Rc<TexBox>, origin: Origin) -> Result<(), CompileError> {
        let value = self.snapshot_alignment_box(value, origin)?;
        if self.page.shipped.len() >= MAX_SHIPOUTS {
            return Err(self.source_map.error(origin, "shipout page limit exceeded"));
        }
        let counts = std::array::from_fn(|index| self.count_value(index as u16));
        let progress = self.begin_shipout_trace(&value, &counts, origin)?;
        let hoffset_sp = self.measurement_value(RegisterKind::Dimen, H_OFFSET).width;
        let voffset_sp = self.measurement_value(RegisterKind::Dimen, V_OFFSET).width;
        let vertical_extent =
            i128::from(value.height) + i128::from(value.depth) + i128::from(voffset_sp);
        let horizontal_extent = i128::from(value.width) + i128::from(hoffset_sp);
        if value.height > MAX_DIMENSION
            || value.depth > MAX_DIMENSION
            || vertical_extent > i128::from(MAX_DIMENSION)
            || horizontal_extent > i128::from(MAX_DIMENSION)
        {
            self.recover_box_error(BoxError::HugePage, &value, origin)?;
            self.finish_shipout_trace(progress, origin)?;
            self.page.dead_cycles = 0;
            return Ok(());
        }
        self.fix_shipout_mode(origin)?;
        let pdf_stream_compression = self.pdf_stream_compression();
        let pdf_mode = matches!(self.fixed_output_mode(), Some((TexOutputMode::Pdf, _)));
        let pdf_precision = self.shipout_precision(pdf_mode);
        pdf_stream_compression
            .validate()
            .map_err(|error| self.source_map.error(origin, error))?;
        let magnification = self.shipout_magnification(origin)?;
        let width = self.measurements.assigned_dimension(PDF_PAGE_WIDTH);
        let height = self.measurements.assigned_dimension(PDF_PAGE_HEIGHT);
        let pdf_page_dimensions_sp = (pdf_mode || width.is_some() || height.is_some())
            .then(|| [width.unwrap_or_default(), height.unwrap_or_default()]);
        let pdf_origins_sp =
            [PDF_H_ORIGIN, PDF_V_ORIGIN].map(|index| self.measurements.assigned_dimension(index));
        let value = if self.boxes.has_direction_nodes {
            direction::visual_page(value, &mut self.page.direction_work)
                .map_err(|(origin, message)| self.source_map.error(origin, message))?
        } else {
            value
        };
        let (initial_color, pdf_attributes, pdf_resources) =
            if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
                (PdfColor::default(), None, None)
            } else {
                let color = self
                    .page
                    .colors
                    .page_start()
                    .map_err(|msg| self.source_map.error(origin, msg))?;
                (
                    color,
                    self.pdf_page_entries(parameters::PDF_PAGE_ATTR, r"\pdfpageattr")?,
                    self.pdf_page_entries(parameters::PDF_PAGE_RESOURCES, r"\pdfpageresources")?,
                )
            };
        let margin = self
            .measurement_value(RegisterKind::Dimen, parameters::PDF_LINK_MARGIN)
            .width;
        let dest_margin = self
            .measurement_value(RegisterKind::Dimen, parameters::PDF_DEST_MARGIN)
            .width;
        let thread_margin = self
            .measurement_value(RegisterKind::Dimen, parameters::PDF_THREAD_MARGIN)
            .width;
        self.page.pdf_links.begin_page();
        let mut effects = ShipoutEffects {
            links: pdf_links::Page::new(margin, dest_margin, thread_margin),
            ..ShipoutEffects::new(self.page.interword_enabled)
        };
        self.execute_shipout_nodes(&value, [0, value.height], 0, &mut effects, false)?;
        if let Some(&origin) = effects.marked_content.last() {
            return Err(self
                .source_map
                .error(origin, "unclosed marked content in \\pdfliteral"));
        }
        if let Some(saved) = effects.pdf_saves.last() {
            return Err(self.source_map.error(
                saved.origin,
                if saved.literal {
                    "unmatched q in \\pdfliteral at the end of the shipped page"
                } else {
                    "unmatched \\pdfsave at the end of the shipped page"
                },
            ));
        }
        self.page.interword_enabled = effects.interword_enabled;
        // Pages outlive the engine. Retain only the forms this page references.
        let mut forms = ShippedForms::new();
        for index in effects.forms {
            if forms.contains_key(&index) {
                continue;
            }
            self.ship_pdf_form(index, 0)?;
            let form = self
                .images
                .shipped_forms
                .get(&index)
                .ok_or_else(|| self.source_map.error(origin, "PDF form has not shipped"))?;
            forms.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not retain shipped PDF form")
            })?;
            forms.insert(index, Rc::clone(form));
        }
        self.page.shipped.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate shipped page")
        })?;
        self.page.shipped.push(ShippedPage {
            counts,
            hoffset_sp,
            voffset_sp,
            pdf_page_dimensions_sp,
            pdf_origins_sp,
            pdf_stream_compression,
            pdf_attributes,
            pdf_resources,
            pdf_precision,
            magnification,
            width_sp: value.width,
            height_sp: value.height,
            depth_sp: value.depth,
            origin,
            value,
            specials: effects.specials,
            interword_spaces: effects.interword_spaces,
            initial_color,
            colors: effects.colors,
            deferred_literals: effects.deferred_literals,
            forms,
            pdf_marks: effects.links.marks,
        });
        self.finish_shipout_trace(progress, origin)?;
        self.page.dead_cycles = 0;
        Ok(())
    }
    // pdfTeX processes a form's deferred writes after the enclosing page's
    // list, once per form even when its reference is copied or repeated.
    pub(super) fn ship_pdf_form(&mut self, index: usize, depth: usize) -> Result<(), CompileError> {
        let Some(mut form) = self.images.take_form(index) else {
            return Ok(());
        };
        if depth >= shipout::MAX_FORM_DEPTH {
            return Err(self
                .source_map
                .error(form.origin, "PDF form nesting limit exceeded"));
        }
        if self.boxes.has_direction_nodes {
            form.value = direction::visual_page(form.value, &mut self.page.direction_work)
                .map_err(|(origin, message)| self.source_map.error(origin, message))?;
        }
        let value = &form.value;
        let pdf_attributes = self.shipout_pdf_entries(&form.attributes, r"\pdfxform attr")?;
        let pdf_resources = self.shipout_pdf_entries(&form.resources, r"\pdfxform resources")?;
        self.shipout_precision(true);
        let compression = self.pdf_stream_compression();
        compression
            .validate()
            .map_err(|error| self.source_map.error(value.origin, error))?;
        let mut effects = ShipoutEffects {
            is_form: true,
            ..ShipoutEffects::new(self.page.interword_enabled)
        };
        self.page
            .colors
            .begin_form()
            .map_err(|error| self.source_map.error(value.origin, error))?;
        self.execute_shipout_nodes(value, [0, value.height], 0, &mut effects, false)?;
        if let Some(&origin) = effects.marked_content.last() {
            return Err(self
                .source_map
                .error(origin, "unclosed marked content in \\pdfliteral"));
        }
        if let Some(saved) = effects.pdf_saves.last() {
            return Err(self.source_map.error(
                saved.origin,
                if saved.literal {
                    "unmatched q in \\pdfliteral at the end of a PDF form"
                } else {
                    "unmatched \\pdfsave at the end of a PDF form"
                },
            ));
        }
        self.page.interword_enabled = effects.interword_enabled;
        for &form in &effects.forms {
            self.ship_pdf_form(form, depth + 1)?;
        }
        let form = ShippedForm::from_box(
            &form,
            effects,
            &self.images.shipped_forms,
            compression,
            pdf_attributes,
            pdf_resources,
        )
        .map_err(|error| self.source_map.error(error.origin, error.message))?;
        self.images.shipped_forms.try_reserve(1).map_err(|_| {
            self.source_map
                .error(form.origin, "could not retain shipped PDF form")
        })?;
        self.images.shipped_forms.insert(index, Rc::new(form));
        Ok(())
    }

    fn execute_shipout_nodes(
        &mut self,
        value: &TexBox,
        point: [i64; 2],
        depth: usize,
        effects: &mut ShipoutEffects,
        doing_leaders: bool,
    ) -> Result<(), CompileError> {
        if depth > 64 {
            return Err(self
                .source_map
                .error(value.origin, "shipout box nesting limit exceeded"));
        }
        let horizontal = value.kind == super::boxes::BoxKind::Horizontal;
        let coordinates = ListCoordinates::new(value, point)
            .map_err(|error| self.source_map.error(error.origin, error.message))?;
        if horizontal && !effects.is_form {
            let transform = effects.link_transform;
            self.page
                .pdf_links
                .begin_line(&mut effects.links, depth, value, point, transform)
                .map_err(|message| self.source_map.error(value.origin, message))?;
        }
        let (mut pen, mut total, mut rounded) = (coordinates.start(), 0_i64, 0_i64);
        let mut thread_span: Option<ActiveThreadSpan> = None;
        for node in super::boxes::NoBreakNodes::new(&value.nodes, horizontal) {
            let node = node.map_err(|(origin, message)| self.source_map.error(origin, message))?;
            self.page.shipout_work += 1;
            if self.page.shipout_work > MAX_SHIPOUT_NODE_WORK {
                return Err(self
                    .source_map
                    .error(value.origin, "shipout node work limit exceeded"));
            }
            if !horizontal && let Some(span) = &mut thread_span {
                match node {
                    BoxNode::Box {
                        value,
                        shift,
                        origin,
                        ..
                    } => {
                        let [x, _] = coordinates.at(pen);
                        let right = x
                            .checked_add(*shift)
                            .and_then(|left| left.checked_add(value.width))
                            .ok_or_else(|| {
                                self.source_map
                                    .error(*origin, "PDF thread rectangle overflow")
                            })?;
                        span.max_right = span.max_right.max(right);
                    }
                    BoxNode::Rule { width, origin, .. } => {
                        let [x, _] = coordinates.at(pen);
                        let right =
                            x.checked_add(width.unwrap_or(value.width)).ok_or_else(|| {
                                self.source_map
                                    .error(*origin, "PDF thread rectangle overflow")
                            })?;
                        span.max_right = span.max_right.max(right);
                    }
                    _ => {}
                }
            }
            let advance = match node {
                BoxNode::DeferredOutput(operation) => {
                    if !doing_leaders {
                        self.execute_deferred_output(operation)?;
                    }
                    0
                }
                BoxNode::Special(value) => {
                    let special = self.serialize_special(value)?;
                    effects.specials.try_reserve(1).map_err(|_| {
                        self.source_map
                            .error(value.origin, "could not allocate shipped special list")
                    })?;
                    effects.specials.push(special);
                    0
                }
                BoxNode::PdfObject { id, origin } => {
                    self.ship_pdf_object(*id, *origin)?;
                    0
                }
                BoxNode::PdfLink {
                    operation: pdf_links::Operation::Running(enabled),
                    ..
                } => {
                    self.page.pdf_links.set_running(*enabled);
                    0
                }
                BoxNode::PdfLink { origin, .. } if effects.is_form => {
                    return Err(self.source_map.error(
                        *origin,
                        "PDF links, annotations and destinations are not allowed in a PDF form",
                    ));
                }
                BoxNode::PdfLink {
                    operation: pdf_links::Operation::StartThread(spec),
                    origin,
                } => {
                    if horizontal {
                        return Err(self
                            .source_map
                            .error(*origin, "\\pdfstartthread ended up in hlist"));
                    }
                    if thread_span.is_some() {
                        return Err(self
                            .source_map
                            .error(*origin, "PDF startthread spans cannot be nested"));
                    }
                    let [start_x, _] = coordinates.at(pen);
                    thread_span = Some(ActiveThreadSpan {
                        spec: spec.clone(),
                        origin: *origin,
                        start_x,
                        start_pen: pen,
                        max_right: start_x,
                        transform: effects.link_transform,
                    });
                    0
                }
                BoxNode::PdfLink {
                    operation: pdf_links::Operation::EndThread,
                    origin,
                } => {
                    if horizontal {
                        return Err(self
                            .source_map
                            .error(*origin, "\\pdfendthread ended up in hlist"));
                    }
                    if let Some(span) = thread_span.take() {
                        self.emit_pdf_thread_span(effects, &span, pen)?;
                    }
                    0
                }
                BoxNode::PdfLink { operation, origin } => {
                    use pdf_links::Operation;
                    let result = match operation {
                        Operation::Start(spec) if horizontal => {
                            let transform = effects.link_transform;
                            self.page.pdf_links.start(
                                &mut effects.links,
                                (value, point, depth),
                                pen,
                                spec,
                                *origin,
                                transform,
                            )
                        }
                        Operation::End if horizontal => {
                            let transform = effects.link_transform;
                            self.page
                                .pdf_links
                                .end(&mut effects.links, depth, pen, transform)
                        }
                        Operation::Annotation(_) if doing_leaders => Ok(()),
                        Operation::Annotation(spec) => {
                            let [x, y] = coordinates.at(pen);
                            let overflow = || {
                                self.source_map
                                    .error(*origin, "PDF annotation rectangle overflow")
                            };
                            let rect = if horizontal {
                                let used =
                                    pen.checked_sub(coordinates.start()).ok_or_else(overflow)?;
                                let remaining =
                                    value.width.checked_sub(used).ok_or_else(overflow)?;
                                let width = spec.dimensions[0].unwrap_or(remaining);
                                let height = spec.dimensions[1].unwrap_or(value.height);
                                let depth = spec.dimensions[2].unwrap_or(value.depth);
                                let right = x.checked_add(width).ok_or_else(overflow)?;
                                let top = y.checked_sub(height).ok_or_else(overflow)?;
                                let bottom = y.checked_add(depth).ok_or_else(overflow)?;
                                [x, top, right, bottom]
                            } else {
                                let box_top = coordinates.start();
                                let box_bottom = box_top
                                    .checked_add(value.height)
                                    .and_then(|top| top.checked_add(value.depth))
                                    .ok_or_else(overflow)?;
                                let width = spec.dimensions[0].unwrap_or(value.width);
                                let right = x.checked_add(width).ok_or_else(overflow)?;
                                let top = spec.dimensions[1].map_or(Ok(box_top), |height| {
                                    y.checked_sub(height).ok_or_else(overflow)
                                })?;
                                let bottom = spec.dimensions[2]
                                    .map_or(Ok(box_bottom), |depth| {
                                        y.checked_add(depth).ok_or_else(overflow)
                                    })?;
                                [x, top, right, bottom]
                            };
                            let transform = effects.link_transform;
                            self.page.pdf_links.annotation(
                                &mut effects.links,
                                spec,
                                rect,
                                *origin,
                                transform,
                            )
                        }
                        Operation::Thread(spec) => {
                            let [x, y] = coordinates.at(pen);
                            let overflow = || {
                                self.source_map
                                    .error(*origin, "PDF thread rectangle overflow")
                            };
                            let rect = if horizontal {
                                let used =
                                    pen.checked_sub(coordinates.start()).ok_or_else(overflow)?;
                                let remaining =
                                    value.width.checked_sub(used).ok_or_else(overflow)?;
                                let width = spec.dimensions[0].unwrap_or(remaining);
                                let height = spec.dimensions[1].unwrap_or(value.height);
                                let depth = spec.dimensions[2].unwrap_or(value.depth);
                                let right = x.checked_add(width).ok_or_else(overflow)?;
                                let top = y.checked_sub(height).ok_or_else(overflow)?;
                                let bottom = y.checked_add(depth).ok_or_else(overflow)?;
                                [x, top, right, bottom]
                            } else {
                                let box_top = coordinates.start();
                                let box_bottom = box_top
                                    .checked_add(value.height)
                                    .and_then(|top| top.checked_add(value.depth))
                                    .ok_or_else(overflow)?;
                                let width = spec.dimensions[0].unwrap_or(value.width);
                                let right = x.checked_add(width).ok_or_else(overflow)?;
                                let top = spec.dimensions[1].map_or(Ok(box_top), |height| {
                                    y.checked_sub(height).ok_or_else(overflow)
                                })?;
                                let bottom = spec.dimensions[2]
                                    .map_or(Ok(box_bottom), |depth| {
                                        y.checked_add(depth).ok_or_else(overflow)
                                    })?;
                                [x, top, right, bottom]
                            };
                            let transform = effects.link_transform;
                            self.page.pdf_links.thread(
                                &mut effects.links,
                                spec,
                                rect,
                                *origin,
                                transform,
                            )
                        }
                        Operation::StartThread(_) | Operation::EndThread => {
                            Err("unexpected PDF thread marker in horizontal list")
                        }
                        Operation::Destination { .. } if doing_leaders => Ok(()),
                        Operation::Destination {
                            kind,
                            target,
                            structure,
                            view,
                        } => {
                            let defaults = if horizontal {
                                let remaining = pen
                                    .checked_sub(coordinates.start())
                                    .and_then(|used| value.width.checked_sub(used))
                                    .ok_or_else(|| {
                                        self.source_map.error(
                                            *origin,
                                            "PDF destination running width overflow",
                                        )
                                    })?;
                                [remaining, value.height, value.depth]
                            } else {
                                let above =
                                    pen.checked_sub(coordinates.start()).ok_or_else(|| {
                                        self.source_map.error(
                                            *origin,
                                            "PDF destination running height overflow",
                                        )
                                    })?;
                                let below = value
                                    .height
                                    .checked_add(value.depth)
                                    .and_then(|extent| extent.checked_sub(above))
                                    .ok_or_else(|| {
                                        self.source_map.error(
                                            *origin,
                                            "PDF destination running depth overflow",
                                        )
                                    })?;
                                [value.width, above, below]
                            };
                            let view = view.resolve(defaults);
                            let transform = effects.link_transform;
                            let point = coordinates.at(pen);
                            let inserted = match kind {
                                pdf_links::DestinationKind::Page => {
                                    self.page.pdf_links.destination(
                                        &mut effects.links,
                                        target.clone(),
                                        point,
                                        view,
                                        *origin,
                                        transform,
                                    )
                                }
                                pdf_links::DestinationKind::Structure => {
                                    let spec = pdf_links::StructureDestinationSpec {
                                        target: target.clone(),
                                        object: structure.expect("structure destination object"),
                                    };
                                    self.page.pdf_links.structure_destination(
                                        &mut effects.links,
                                        &spec,
                                        point,
                                        view,
                                        *origin,
                                        transform,
                                    )
                                }
                            }
                            .map_err(|message| self.source_map.error(*origin, message))?;
                            if !inserted && self.count_value(PDF_SUPPRESS_WARNING_DUP_DEST) <= 0 {
                                self.queue_execution_warning(*origin, target.duplicate_warning())?;
                            }
                            Ok(())
                        }
                        _ => Err("PDF link reached a vertical list at shipout"),
                    };
                    result.map_err(|message| self.source_map.error(*origin, message))?;
                    0
                }
                BoxNode::PdfGraphics { operation, origin } => {
                    let operation = match operation {
                        PdfGraphicsOperand::Scanning => {
                            return Err(self
                                .source_map
                                .error(*origin, "unfinished PDF graphics operand at shipout"));
                        }
                        PdfGraphicsOperand::Direct(result) => result
                            .clone()
                            .map_err(|err| self.source_map.error(*origin, err.message()))?,
                        PdfGraphicsOperand::ShipoutLiteral { mode, tokens } => {
                            let literal = self.expand_shipout_literal(*mode, tokens, *origin)?;
                            effects.deferred_literals.try_reserve(1).map_err(|_| {
                                self.source_map
                                    .error(*origin, "could not allocate shipped PDF literals")
                            })?;
                            effects.deferred_literals.push(literal.clone());
                            PdfGraphicsOperation::Literal(literal)
                        }
                        PdfGraphicsOperand::Color(node) => {
                            if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
                                return Err(self
                                    .source_map
                                    .error(*origin, "PDF color node ended up in DVI mode"));
                            }
                            PdfGraphicsOperation::Color(self.ship_color_stack(
                                node,
                                *origin,
                                effects.is_form,
                            )?)
                        }
                    };
                    if matches!(
                        operation,
                        PdfGraphicsOperation::InterwordSpace(_) | PdfGraphicsOperation::FakeSpace
                    ) && matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _)))
                    {
                        return Err(self
                            .source_map
                            .error(*origin, "PDF space command reached DVI shipout"));
                    }
                    if let PdfGraphicsOperation::Literal(literal) = &operation {
                        if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
                            return Err(self
                                .source_map
                                .error(*origin, "PDF literal reached DVI shipout"));
                        }
                        let len = literal.text().len();
                        if len
                            > specials::MAX_JOB_SPECIAL_BYTES
                                .saturating_sub(self.page.special_bytes)
                        {
                            return Err(self.source_map.error(
                                *origin,
                                "shipped special and PDF literal byte budget exceeded (16 MiB)",
                            ));
                        }
                        self.page.special_bytes += len;
                    }
                    if let Some([dx, dy]) = effects
                        .pdf_graphics(operation, *origin, coordinates.at(pen))
                        .map_err(|error| self.source_map.error(*origin, error))?
                    {
                        // pdfTeX prints both signed displacements as unsigned SP.
                        self.queue_execution_warning(
                            *origin,
                            format!(
                                "Misplaced \\pdfrestore by ({}sp, {}sp)",
                                dx as u32, dy as u32
                            ),
                        )?;
                    }
                    0
                }
                BoxNode::Box {
                    value,
                    shift,
                    origin,
                } => {
                    let point = coordinates
                        .child(pen, value, *shift, *origin)
                        .map_err(|error| self.source_map.error(error.origin, error.message))?;
                    // Empty child boxes advance the pen without entering a new list.
                    if !value.nodes.is_empty() {
                        self.execute_shipout_nodes(
                            value,
                            point,
                            depth + 1,
                            effects,
                            doing_leaders,
                        )?;
                    }
                    if horizontal {
                        value.width
                    } else {
                        value.height.checked_add(value.depth).ok_or_else(|| {
                            self.source_map
                                .error(value.origin, "shipout box extent overflow")
                        })?
                    }
                }
                BoxNode::Glue { spec, kind, origin } => {
                    let advance = value.glue_set.advance(*spec, &mut total, &mut rounded);
                    if let GlueKind::Leaders(leaders) = kind
                        && let super::leaders::LeaderBody::Box(child) = &leaders.body
                    {
                        let extent = if horizontal {
                            child.width
                        } else {
                            child.height.checked_add(child.depth).ok_or_else(|| {
                                self.source_map
                                    .error(*origin, "shipout leader extent overflow")
                            })?
                        };
                        let copies = super::leaders::positions(
                            leaders.kind,
                            pen,
                            coordinates.start(),
                            advance,
                            extent,
                        )
                        .map_err(|message| self.source_map.error(*origin, message))?;
                        for at in copies {
                            self.page.shipout_work += 1;
                            if self.page.shipout_work > MAX_SHIPOUT_NODE_WORK {
                                return Err(self
                                    .source_map
                                    .error(*origin, "shipout leader repetition limit exceeded"));
                            }
                            let point =
                                coordinates.child(at, child, 0, *origin).map_err(|error| {
                                    self.source_map.error(error.origin, error.message)
                                })?;
                            self.execute_shipout_nodes(child, point, depth + 1, effects, true)?;
                        }
                    }
                    advance
                }
                BoxNode::Glyph(glyph) => {
                    if effects.interword_enabled
                        && let std::collections::btree_map::Entry::Vacant(slot) =
                            effects.interword_spaces.minimum_sp.entry(glyph.font)
                    {
                        let space = self.source_font_parameter(glyph.font, 2).unwrap_or(0);
                        let shrink = self.source_font_parameter(glyph.font, 4).unwrap_or(0);
                        if let Some(minimum) = PdfInterwordSpaces::minimum(space, shrink) {
                            slot.insert(minimum);
                        }
                    }
                    glyph.width
                }
                BoxNode::Image { image, origin } => {
                    if image.is_form()
                        && matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _)))
                    {
                        return Err(self
                            .source_map
                            .error(*origin, "PDF form reference reached DVI shipout"));
                    }
                    if let Some(index) = image.form_index()
                        && effects.forms.last() != Some(&index)
                    {
                        effects.forms.try_reserve(1).map_err(|_| {
                            self.source_map
                                .error(*origin, "could not retain PDF form reference")
                        })?;
                        effects.forms.push(index);
                    }
                    if horizontal {
                        image.width
                    } else {
                        image.extent()
                    }
                }
                BoxNode::Kern { width, .. } | BoxNode::MathBoundary { width, .. } => *width,
                BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } => {
                    if horizontal {
                        width.unwrap_or(value.width)
                    } else {
                        height
                            .unwrap_or(value.height)
                            .checked_add(depth.unwrap_or(value.depth))
                            .ok_or_else(|| {
                                self.source_map
                                    .error(*origin, "shipout rule extent overflow")
                            })?
                    }
                }
                _ => 0,
            };
            pen = pen.checked_add(advance).ok_or_else(|| {
                self.source_map
                    .error(value.origin, "shipout list coordinate overflow")
            })?;
        }
        if !horizontal && let Some(span) = thread_span {
            self.emit_pdf_thread_span(effects, &span, pen)?;
        }
        Ok(())
    }

    fn emit_pdf_thread_span(
        &mut self,
        effects: &mut ShipoutEffects,
        span: &ActiveThreadSpan,
        end_pen: i64,
    ) -> Result<(), CompileError> {
        let left = span.start_x;
        let right = match span.spec.dimensions[0] {
            Some(width) => left.checked_add(width).ok_or_else(|| {
                self.source_map
                    .error(span.origin, "PDF thread rectangle overflow")
            })?,
            None => span.max_right.max(left),
        };
        let top = match span.spec.dimensions[1] {
            Some(height) => span.start_pen.checked_sub(height).ok_or_else(|| {
                self.source_map
                    .error(span.origin, "PDF thread rectangle overflow")
            })?,
            None => span.start_pen,
        };
        let bottom = match span.spec.dimensions[2] {
            Some(depth) => span.start_pen.checked_add(depth).ok_or_else(|| {
                self.source_map
                    .error(span.origin, "PDF thread rectangle overflow")
            })?,
            None => end_pen,
        };
        self.page
            .pdf_links
            .thread(
                &mut effects.links,
                &span.spec,
                [left, top, right, bottom],
                span.origin,
                span.transform,
            )
            .map_err(|message| self.source_map.error(span.origin, message))
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        !self.output_active
            && self.output_nodes.is_empty()
            && self.held_insertions.is_empty()
            && self.shipped.is_empty()
            && self.builder.checkpoint_ready()
            && self.suspended_math.is_none()
            && !self.build_requested
            && self.prev_graf == 0
            && self.output_prev_graf == 0
            && self.output_prevdepth == IGNORE_DEPTH
            && self.page_refs.is_empty()
            && self.pdf_links.checkpoint_ready()
            && !self.interword_enabled
            && self.pdf_precision.is_none()
            && self.pdf_pk_resolution == DEFAULT_PK_DPI as u16
            && self.dvi_magnification.is_none()
            && self.shipout_work == 0
            && self.direction_work == 0
            && self.special_bytes == 0
            && self.colors.checkpoint_ready()
    }
}
