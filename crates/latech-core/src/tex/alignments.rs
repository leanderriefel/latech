//! Live TeX alignment templates, rows, spans and unset-box resolution.
//!
//! Cell input remains on the ordinary scanner stack. An alignment delimiter
//! starts its closing template even when a nested box or operand scanner is
//! reading; final widths are resolved only after every row has executed.

use super::boxes::{BoxKind, BoxNode, Builder, Packing, PackingContext, TexBox};
use super::diagnostics::{AlignmentError, MathError};
use super::dimensions::{Glue, MAX_DIMENSION, RegisterKind};
use super::parameters::{GlueParameter, TAB_SKIP};
use super::{
    CatCode, ExpansionMode, GroupEntry, GroupKind, InputFrame, Key, MAX_EXPANSION_DEPTH, Meaning,
    Primitive, TexEngine, TexToken, TexTokenKind,
};
use crate::{CompileError, Origin, SourceMap};
use std::collections::BTreeMap;
use std::rc::Rc;

const MAX_COLUMNS: usize = 32_768;
const MAX_SPAN: usize = 256;
const MAX_WORK: usize = 2_000_000;
const EVERY_CR: u16 = 45_006;
const IGNORE_DEPTH: i64 = -65_536_000;
pub(super) const PREAMBLE_MARKER_NAME: &str = "<alignment preamble marker>";
pub(super) const END_TEMPLATE_NAME: &str = "<alignment template end>";
pub(super) const END_TEMPLATE: Primitive = Primitive::Alignment(Command::EndTemplate);
pub(super) const ENDV_NAME: &str = "endtemplate";
pub(super) const ENDV: Primitive = Primitive::Alignment(Command::EndV);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Halign,
    Valign,
    Span,
    Cr,
    Crcr,
    Omit,
    Noalign,
    EndTemplate,
    EndV,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Delimiter {
    Tab,
    Span,
    Row,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Preamble,
    Peek,
    Prefix,
    Cell,
    Suffix,
    Noalign,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Orientation {
    Halign,
    Valign,
}

impl Orientation {
    fn outer_kind(self) -> BoxKind {
        match self {
            Self::Halign => BoxKind::Vertical,
            Self::Valign => BoxKind::Horizontal,
        }
    }

    fn entry_kind(self) -> BoxKind {
        match self {
            Self::Halign => BoxKind::Horizontal,
            Self::Valign => BoxKind::Vertical,
        }
    }

    fn entry_max_depth(self) -> i64 {
        match self {
            Self::Halign => MAX_DIMENSION,
            // fin_col folds a vertical entry's depth into its height before
            // recording the constraint in the preamble's width field.
            Self::Valign => 0,
        }
    }

    fn extent(self, value: &TexBox) -> i64 {
        match self {
            Self::Halign => value.width,
            Self::Valign => value.height,
        }
    }

    fn set_extent(self, value: &mut TexBox, extent: i64) {
        match self {
            Self::Halign => value.width = extent,
            Self::Valign => value.height = extent,
        }
    }

    fn set_cross_dimensions(self, value: &mut TexBox, row: &TexBox) {
        match self {
            Self::Halign => {
                value.height = row.height;
                value.depth = row.depth;
            }
            Self::Valign => value.width = row.width,
        }
    }
}

#[derive(Clone)]
struct Column {
    prefix: Rc<[TexToken]>,
    suffix: Rc<[TexToken]>,
    parameter: Origin,
    after: Glue,
    after_origin: Origin,
    width: Option<i64>,
    /// Number of columns covered, including this column. Only values 2–256
    /// are stored; single-column constraints live in `width`.
    spans: BTreeMap<usize, i64>,
}

struct Cell {
    start: usize,
    columns: usize,
    value: Rc<TexBox>,
    nodes_unchanged: bool,
    origin: Origin,
}

struct Row {
    provisional: Rc<TexBox>,
    cells: Vec<Cell>,
}

struct Frame {
    id: u64,
    origin: Origin,
    boundary: usize,
    orientation: Orientation,
    packing: Packing,
    saved_state: i64,
    list_builder: usize,
    initial_skip: Glue,
    owner: TexTokenKind,
    preamble: Vec<TexToken>,
    columns: Vec<Column>,
    repeat_from: Option<usize>,
    original_columns: usize,
    phase: Phase,
    column: usize,
    span_start: usize,
    omitted: bool,
    delimiter: Option<Delimiter>,
    row_cells: Vec<Cell>,
    row_before: Vec<super::boxes::BoxNode>,
    row_after: Vec<super::boxes::BoxNode>,
    rows: Vec<Row>,
    display: Option<super::math_execution::SuspendedMath>,
}

struct Display {
    nodes: Vec<BoxNode>,
    previous_depth: i64,
    tail: Option<usize>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct FrozenControls {
    pub(super) preamble_marker: Option<u32>,
    pub(super) end_template: Option<u32>,
    pub(super) endv: Option<u32>,
}

#[derive(Default)]
pub(super) struct State {
    frames: Vec<Frame>,
    raw_state: i64,
    next_id: u64,
    pub(super) frozen: FrozenControls,
    work: usize,
    display: Option<Display>,
}

impl State {
    pub(super) fn clone_for_preamble(&self) -> Option<Self> {
        if !self.frames.is_empty() || self.display.is_some() {
            return None;
        }
        Some(Self {
            frames: Vec::new(),
            raw_state: self.raw_state,
            next_id: self.next_id,
            frozen: self.frozen,
            work: self.work,
            display: None,
        })
    }
}

fn alignment_work(
    work: &mut usize,
    source_map: &SourceMap,
    origin: Origin,
) -> Result<(), CompileError> {
    if *work >= MAX_WORK {
        return Err(source_map.error(origin, "TeX alignment work budget exceeded"));
    }
    *work += 1;
    Ok(())
}

/// WEB propagates each span's remaining width into the next column. A column
/// without any ordinary or completed span contribution is distinct from a
/// genuine zero-width column: its following tabskip must also become zero.
fn resolve_widths(
    columns: &mut [Column],
    work: &mut usize,
    source_map: &SourceMap,
    origin: Origin,
) -> Result<(), CompileError> {
    if columns.len() > MAX_COLUMNS {
        return Err(source_map.error(origin, "TeX alignment column limit exceeded"));
    }
    for index in 0..columns.len() {
        alignment_work(work, source_map, origin)?;
        if columns[index].width.is_none() {
            columns[index].width = Some(0);
            columns[index].after = Glue::default();
        }
        let width = columns[index].width.expect("resolved alignment column");
        if !(-MAX_DIMENSION..=MAX_DIMENSION).contains(&width) {
            return Err(source_map.error(origin, "TeX alignment column dimension overflow"));
        }
        let consumed = width + columns[index].after.width;
        let spans = std::mem::take(&mut columns[index].spans);
        for (count, width) in spans {
            alignment_work(work, source_map, origin)?;
            if !(2..=MAX_SPAN).contains(&count) || index + count > columns.len() {
                return Err(source_map.error(origin, "invalid TeX alignment span extent"));
            }
            // Stored dimensions are individually bounded. The residual may
            // temporarily exceed max_dimen before a later column is resolved.
            let residual = width.checked_sub(consumed).ok_or_else(|| {
                source_map.error(origin, "TeX alignment span arithmetic overflow")
            })?;
            let next = &mut columns[index + 1];
            if count == 2 {
                next.width = Some(next.width.map_or(residual, |old| old.max(residual)));
            } else {
                next.spans
                    .entry(count - 1)
                    .and_modify(|old| *old = (*old).max(residual))
                    .or_insert(residual);
            }
        }
    }
    Ok(())
}

fn brace_change(kind: TexTokenKind) -> i64 {
    match kind {
        TexTokenKind::Character(_, CatCode::BeginGroup) => 1,
        TexTokenKind::Character(_, CatCode::EndGroup) => -1,
        _ => 0,
    }
}

fn tabskip_node(spec: Glue, origin: Origin) -> BoxNode {
    BoxNode::parameter_glue(GlueParameter::Tab, spec, origin)
}

fn alignment_builder(kind: BoxKind, body_depth: usize, prevdepth: i64) -> Builder {
    Builder {
        mode_entry: Default::default(),
        kind,
        paragraph: false,
        adjusted_marks: false,
        nodes: Vec::new(),
        word: Default::default(),
        word_left_boundary: true,
        language: 0,
        prevdepth,
        prev_graf: 0,
        spacefactor: 1_000,
        body_depth,
        packing_max_depth: MAX_DIMENSION,
    }
}

impl TexEngine<'_> {
    pub(super) fn execute_alignment_command(
        &mut self,
        command: Command,
        target: TexToken,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        if matches!(command, Command::Valign | Command::EndV) && self.in_source_math() {
            if let Some(recovery) = self.runtime.active_error_recovery() {
                return self.insert_math_shift(target, recovery).map(|_| ());
            }
            return Err(self.source_map.error(target.origin, "Missing $ inserted"));
        }
        match command {
            Command::Halign => self.start_source_alignment(Orientation::Halign, target),
            Command::Valign => self.start_source_alignment(Orientation::Valign, target),
            Command::EndTemplate | Command::EndV => self.finish_alignment_column(target),
            Command::Cr | Command::Crcr | Command::Span => self.recover_alignment_delimiter(target),
            Command::Noalign | Command::Omit => {
                self.box_execution_boundary(origin)?;
                self.recover_alignment_error(AlignmentError::Misplaced(target.kind), origin)
            }
        }
    }

    pub(super) fn recover_alignment_delimiter(
        &mut self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        let origin = token.origin;
        self.box_execution_boundary(origin)?;
        // A delimiter at depth zero already started its closing template in
        // get_next. WEB retries a nearby delimiter after inserting one brace.
        if self.alignment_active()
            && matches!(self.alignments.raw_state, -2 | -1 | 1 | 2)
            && self.runtime.active_error_recovery().is_some()
        {
            let (brace, category) = if self.alignments.raw_state < 0 {
                ('{', CatCode::BeginGroup)
            } else {
                ('}', CatCode::EndGroup)
            };
            return self.insert_alignment_recovery(
                token,
                TexTokenKind::Character(brace, category),
                AlignmentError::MissingBrace(brace),
            );
        }
        let original = self.restore_token_alias(token);
        self.recover_alignment_error(AlignmentError::Misplaced(original.kind), origin)
    }

    fn insert_alignment_recovery(
        &mut self,
        token: TexToken,
        kind: TexTokenKind,
        error: AlignmentError,
    ) -> Result<(), CompileError> {
        let origin = token.origin;
        self.unread(token);
        let frozen = matches!(kind, TexTokenKind::Control(_));
        self.push_replay(vec![TexToken { kind, origin }], frozen, origin)?;
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        self.recover_alignment_error(error, origin)
    }

    fn start_source_alignment(
        &mut self,
        orientation: Orientation,
        target: TexToken,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        if orientation == Orientation::Halign
            && self.in_source_math()
            && !self.in_outer_display_math()
        {
            return self.report_illegal_mode_or_error(target);
        }
        if orientation == Orientation::Valign && self.in_source_math() {
            return Err(self
                .source_map
                .error(origin, "valign is not allowed in TeX math mode"));
        }
        let display = if self.in_source_math() {
            Some(self.suspend_alignment_display(origin)?)
        } else {
            None
        };
        if orientation == Orientation::Halign && self.in_source_paragraph() {
            self.execute_paragraph_command(super::boxes::Command::Par, origin, false)?;
        }
        let horizontal = self
            .boxes
            .active
            .last()
            .is_some_and(|builder| builder.kind == BoxKind::Horizontal);
        if horizontal != (orientation == Orientation::Valign) {
            return Err(self.source_map.error(
                origin,
                match orientation {
                    Orientation::Halign => "halign requires vertical mode or an outer display",
                    Orientation::Valign => "valign requires horizontal TeX mode",
                },
            ));
        }
        if self.boxes.active.len() + 3 > 32 {
            return Err(self
                .source_map
                .error(origin, "alignment/box nesting depth exceeded"));
        }
        self.flush_box_word(origin)?;
        let previous_depth = self
            .boxes
            .active
            .last()
            .map_or_else(|| self.source_prevdepth(), |builder| builder.prevdepth);
        let spacefactor = self
            .boxes
            .active
            .last()
            .map_or(1_000, |builder| builder.spacefactor);
        let list_builder = self.boxes.active.len();
        let boundary = self.group_depth();
        let id = self.alignments.next_id;
        self.alignments.next_id += 1;
        let saved_state = self.alignments.raw_state;
        self.alignments.raw_state = -1_000_000;
        self.alignments.frames.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate TeX alignment stack")
        })?;
        self.alignments.frames.push(Frame {
            id,
            origin,
            boundary,
            orientation,
            packing: Packing::Natural,
            saved_state,
            list_builder,
            initial_skip: self.measurement_value(RegisterKind::Skip, TAB_SKIP),
            owner: target.kind,
            preamble: Vec::new(),
            columns: Vec::new(),
            repeat_from: None,
            original_columns: 0,
            phase: Phase::Preamble,
            column: 0,
            span_start: 0,
            omitted: false,
            delimiter: None,
            row_cells: Vec::new(),
            row_before: Vec::new(),
            row_after: Vec::new(),
            rows: Vec::new(),
            display,
        });
        let mut builder = alignment_builder(orientation.outer_kind(), boundary + 1, previous_depth);
        builder.mode_entry = self.current_mode_entry();
        builder.spacefactor = spacefactor;
        self.boxes.active.push(builder);
        // init_align changes its semantic mode before scan_spec examines the
        // optional specification; scan_spec installs group 6 before the brace.
        let packing = if self.measurement_keyword("to", origin)? {
            Packing::To(self.read_dimension(origin)?)
        } else if self.measurement_keyword("spread", origin)? {
            Packing::Spread(self.read_dimension(origin)?)
        } else {
            Packing::Natural
        };
        self.begin_group(
            GroupEntry::Alignment {
                vertical: orientation == Orientation::Valign,
                packing,
            },
            origin,
        )?;
        self.scan_math_construction_brace(origin)?;
        self.alignments.raw_state = -1_000_000;
        self.alignments
            .frames
            .last_mut()
            .expect("alignment frame")
            .packing = packing;
        self.scan_restricted(super::outer::ScannerStatus::Aligning, origin, |engine| {
            engine.scan_alignment_preamble(origin)
        })?;
        self.begin_group(GroupEntry::AlignRow, origin)?;
        self.replay_token_hook(EVERY_CR, origin)?;
        self.peek_alignment(origin)
    }

    pub(super) fn interrupt_alignment_preamble(
        &mut self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        let frame = self.alignments.frames.last().expect("preamble frame");
        let name = self.converted_token(frame.owner, false, false);
        let origin = token.origin;
        let preview = self.runaway_preview(&frame.preamble, origin)?;
        let text = if preview.is_empty() {
            "Runaway preamble?".to_owned()
        } else {
            format!("Runaway preamble?\n{preview}")
        };
        self.queue_execution_diagnostic_trace(text, origin)?;
        // The inserted row ending must terminate even an unbalanced template.
        self.alignments.raw_state = -1_000_000;
        let cr = TexToken {
            kind: TexTokenKind::Control(self.intern("cr")),
            origin,
        };
        let close = TexToken {
            kind: TexTokenKind::Character('}', CatCode::EndGroup),
            origin,
        };
        self.report_forbidden_outer(token, &format!("preamble of {name}"), vec![cr, close])
    }

    fn preamble_token(&mut self, origin: Origin) -> Result<TexToken, CompileError> {
        loop {
            let mut token = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "unfinished TeX alignment preamble")
            })?;
            if self.is_recovery_control(token.kind, "cr") {
                return Ok(token);
            }
            while self.primitive_meaning(token.kind) == Some(Primitive::Alignment(Command::Span))
                && !self.raw_noexpand
            {
                token = self.next_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing token after span in alignment preamble")
                })?;
                if self.token_command_expandable(token.kind) && !self.raw_noexpand {
                    // Reuse the shared one-step expander. Its held first token
                    // is a private marker consumed here before returning the
                    // first unexpanded result token, just as get_preamble_token.
                    let marker = TexToken {
                        kind: TexTokenKind::Control(self.alignment_preamble_marker()),
                        origin: token.origin,
                    };
                    self.back_replay(vec![token], false, token.origin)?;
                    self.push_replay(vec![marker], false, origin)?;
                    self.expand_after(origin)?;
                    let held = self.next_raw()?.ok_or_else(|| {
                        self.source_map
                            .error(origin, "lost alignment preamble expansion marker")
                    })?;
                    if held.kind != marker.kind {
                        return Err(self
                            .source_map
                            .error(held.origin, "interwoven TeX alignment preamble expansion"));
                    }
                    token = self.next_raw()?.ok_or_else(|| {
                        self.source_map
                            .error(origin, "unfinished expanded alignment preamble")
                    })?;
                }
            }
            if matches!(
                self.primitive_meaning(token.kind),
                Some(END_TEMPLATE | ENDV)
            ) {
                return Err(self
                    .source_map
                    .error(token.origin, "interwoven TeX alignment preambles"));
            }
            if !self.raw_noexpand
                && self.measurement_meaning(token.kind) == Some((RegisterKind::Skip, TAB_SKIP))
            {
                // This scanner performs the assignment itself, rather than a
                // prefixed main-control command: no afterassignment callback.
                self.assign_alignment_tabskip(token.origin)?;
                continue;
            }
            return Ok(token);
        }
    }

    fn pending_template(&mut self) -> &mut Vec<TexToken> {
        &mut self
            .alignments
            .frames
            .last_mut()
            .expect("preamble frame")
            .preamble
    }

    fn scan_alignment_preamble(&mut self, origin: Origin) -> Result<(), CompileError> {
        loop {
            let parameter = loop {
                let token = self.preamble_token(origin)?;
                if self.alignment_category(token.kind, CatCode::Parameter) {
                    break token.origin;
                }
                if self.alignments.raw_state == -1_000_000
                    && self.alignment_delimiter(token.kind).is_some()
                {
                    let tab = self.alignment_category(token.kind, CatCode::AlignmentTab);
                    let frame = self.alignments.frames.last_mut().expect("alignment frame");
                    if tab && frame.preamble.is_empty() && frame.repeat_from.is_none() {
                        frame.repeat_from = Some(frame.columns.len());
                        continue;
                    }
                    // Back up the delimiter so the suffix ends immediately.
                    self.unread(token);
                    self.recover_alignment_error(AlignmentError::MissingParameter, token.origin)?;
                    break token.origin;
                }
                if token.kind != TexTokenKind::Space || !self.pending_template().is_empty() {
                    self.count_source_node(token.origin)?;
                    self.pending_template().push(token);
                }
            };
            let prefix = std::mem::take(self.pending_template());
            let delimiter = loop {
                let token = self.preamble_token(origin)?;
                if self.alignments.raw_state == -1_000_000
                    && let Some(delimiter) = self.alignment_delimiter(token.kind)
                {
                    break (delimiter, token.origin);
                }
                if self.alignment_category(token.kind, CatCode::Parameter) {
                    self.recover_alignment_error(AlignmentError::ExtraParameter, token.origin)?;
                    continue;
                }
                self.count_source_node(token.origin)?;
                self.pending_template().push(token);
            };
            let after = self.measurement_value(RegisterKind::Skip, TAB_SKIP);
            let frame = self.alignments.frames.last_mut().expect("alignment frame");
            if frame.columns.len() >= MAX_COLUMNS {
                return Err(self
                    .source_map
                    .error(origin, "TeX alignment column limit exceeded"));
            }
            frame.columns.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate alignment column")
            })?;
            frame.columns.push(Column {
                prefix: prefix.into(),
                suffix: std::mem::take(&mut frame.preamble).into(),
                parameter,
                after,
                after_origin: delimiter.1,
                width: None,
                spans: BTreeMap::new(),
            });
            if delimiter.0 == Delimiter::Row {
                frame.original_columns = frame.columns.len();
                frame.phase = Phase::Peek;
                return Ok(());
            }
        }
    }

    fn peek_alignment(&mut self, origin: Origin) -> Result<(), CompileError> {
        loop {
            self.alignments.raw_state = 1_000_000;
            self.alignments
                .frames
                .last_mut()
                .expect("alignment frame")
                .phase = Phase::Peek;
            // A protected macro belongs to the cell, even when it would expand to \omit.
            let token = self
                .next_nonspace_expanded_in(ExpansionMode::StopAtProtected)?
                .ok_or_else(|| self.source_map.error(origin, "unfinished TeX alignment"))?;
            match self.primitive_meaning(token.kind) {
                Some(Primitive::Alignment(Command::Noalign)) => {
                    self.scan_math_construction_brace(token.origin)?;
                    self.begin_group(GroupEntry::NoAlign, token.origin)?;
                    if self
                        .alignments
                        .frames
                        .last()
                        .expect("alignment frame")
                        .orientation
                        == Orientation::Halign
                    {
                        self.normal_source_paragraph(token.origin)?;
                    }
                    self.alignments
                        .frames
                        .last_mut()
                        .expect("alignment frame")
                        .phase = Phase::Noalign;
                    return Ok(());
                }
                Some(Primitive::Alignment(Command::Crcr)) => continue,
                _ if self.alignment_category(token.kind, CatCode::EndGroup) => {
                    return self.finish_source_alignment(token.origin);
                }
                _ => {
                    self.start_alignment_row(token.origin)?;
                    return self.start_alignment_column(token);
                }
            }
        }
    }

    fn start_alignment_row(&mut self, origin: Origin) -> Result<(), CompileError> {
        let depth = self.group_depth();
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        frame.column = 0;
        frame.span_start = 0;
        frame.row_cells.clear();
        frame.row_before.clear();
        frame.row_after.clear();
        let initial = frame.initial_skip;
        let kind = frame.orientation.entry_kind();
        let mut builder = alignment_builder(kind, depth, 0);
        builder.mode_entry = self.current_mode_entry();
        // init_row's auxiliary field is unused until the next span nest.
        builder.spacefactor = 0;
        self.boxes.active.push(builder);
        self.append_box_node_raw(tabskip_node(initial, origin), origin)?;
        self.start_alignment_span(0, origin)
    }

    fn start_alignment_span(&mut self, column: usize, origin: Origin) -> Result<(), CompileError> {
        if self.boxes.active.len() >= 32 {
            return Err(self
                .source_map
                .error(origin, "alignment/box nesting depth exceeded"));
        }
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        frame.span_start = column;
        let orientation = frame.orientation;
        let mut builder =
            alignment_builder(orientation.entry_kind(), self.group_depth(), IGNORE_DEPTH);
        builder.mode_entry = self.current_mode_entry();
        self.boxes.active.push(builder);
        if orientation == Orientation::Valign {
            self.normal_source_paragraph(origin)?;
        }
        Ok(())
    }

    fn start_alignment_column(&mut self, first: TexToken) -> Result<(), CompileError> {
        let omitted =
            self.primitive_meaning(first.kind) == Some(Primitive::Alignment(Command::Omit));
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        frame.omitted = omitted;
        self.groups.last_mut().expect("alignment group").entry = GroupEntry::AlignEntry;
        if omitted {
            frame.phase = Phase::Cell;
            self.alignments.raw_state = 0;
            return Ok(());
        }
        frame.phase = Phase::Prefix;
        let (id, tokens, definition) = (
            frame.id,
            Rc::clone(&frame.columns[frame.column].prefix),
            frame.columns[frame.column].parameter,
        );
        self.unread(first);
        self.push_alignment_template(id, tokens, true, definition, first.origin)
    }

    fn finish_alignment_column(&mut self, token: TexToken) -> Result<(), CompileError> {
        let origin = token.origin;
        let frame = self.alignments.frames.last().ok_or_else(|| {
            self.source_map
                .error(origin, "misplaced alignment template end")
        })?;
        // WEB do_endv permits exhausted token lists above the closing
        // template, but never a token list with more input to execute.
        while self.frame_is_finished() {
            self.frames.pop();
        }
        let valid_input = matches!(self.frames.last(), Some(InputFrame::AlignmentTemplate(template))
            if template.alignment == frame.id
                && !template.prefix
                && template.emitted_end
                && template.index == template.tokens.len());
        if !valid_input || frame.phase != Phase::Suffix || self.alignments.raw_state < 500_000 {
            return Err(self
                .source_map
                .error(origin, "interwoven or absorbed TeX alignment template"));
        }
        if self.in_source_math()
            || self.group_depth() != frame.boundary + 2
            || self
                .groups
                .last()
                .is_none_or(|group| group.kind != GroupKind::Alignment)
        {
            if self.recover_group_close(token, Some(GroupKind::Alignment))? {
                return Ok(());
            }
            return Err(self.source_map.error(
                origin,
                "unfinished group or math field in TeX alignment entry",
            ));
        }
        let orientation = frame.orientation;
        // do_endv executes end_graf before packaging a valign entry. The
        // paragraph is its own semantic nest inside the vertical span.
        if self.finish_implicit_paragraph(token)? {
            return Ok(());
        }
        let frame = self.alignments.frames.last().expect("alignment frame");
        let delimiter = frame.delimiter.expect("alignment suffix delimiter");
        let column = frame.column;
        let span_start = frame.span_start;
        let delimiter = self.resolve_alignment_delimiter(delimiter, column + 1, origin)?;
        self.frames.pop();
        if delimiter == Delimiter::Span && column - span_start + 2 > MAX_SPAN {
            return Err(self
                .source_map
                .error(origin, "TeX alignment span exceeds 256 columns"));
        }
        if delimiter != Delimiter::Span {
            self.flush_box_word(origin)?;
            // Unsaving precedes packing: assignments and aftergroup callbacks
            // belong to the entry, while the next entry already has group 6.
            self.end_group(GroupKind::Alignment, origin)?;
            self.begin_group(GroupEntry::AlignRow, origin)?;
            let builder = self.boxes.active.pop().ok_or_else(|| {
                self.source_map
                    .error(origin, "alignment entry lost its list")
            })?;
            if builder.kind != orientation.entry_kind() {
                return Err(self
                    .source_map
                    .error(origin, "alignment entry has an unfinished semantic list"));
            }
            let entry_len = builder.nodes.len();
            let value = Rc::new(self.pack_box(
                builder,
                Packing::Natural,
                orientation.entry_max_depth(),
                origin,
            )?);
            let packed_len = value.nodes.len();
            let migrated = if orientation == Orientation::Halign {
                self.collect_box_adjustments(value, origin)?
            } else {
                super::boxes::MigratedBox {
                    value,
                    before: Vec::new(),
                    after: Vec::new(),
                }
            };
            let count = column - span_start + 1;
            if count > MAX_SPAN {
                return Err(self
                    .source_map
                    .error(origin, "TeX alignment span exceeds 256 columns"));
            }
            let frame = self.alignments.frames.last_mut().expect("alignment frame");
            alignment_work(&mut self.alignments.work, &self.source_map, origin)?;
            frame
                .row_before
                .try_reserve(migrated.before.len())
                .map_err(|_| {
                    self.source_map
                        .error(origin, "unable to allocate alignment pre-adjustments")
                })?;
            frame
                .row_after
                .try_reserve(migrated.after.len())
                .map_err(|_| {
                    self.source_map
                        .error(origin, "unable to allocate alignment adjustments")
                })?;
            frame.row_cells.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate alignment cell")
            })?;
            let record = &mut frame.columns[span_start];
            let width = orientation.extent(&migrated.value);
            if count == 1 {
                record.width = Some(record.width.map_or(width, |old| old.max(width)));
            } else {
                record
                    .spans
                    .entry(count)
                    .and_modify(|old| *old = (*old).max(width))
                    .or_insert(width);
            }
            frame.row_before.extend(migrated.before);
            frame.row_after.extend(migrated.after);
            frame.row_cells.push(Cell {
                start: span_start,
                columns: count,
                value: Rc::clone(&migrated.value),
                nodes_unchanged: entry_len == packed_len
                    && packed_len == migrated.value.nodes.len(),
                origin,
            });
            let after = frame.columns[column].after;
            self.append_box_node_raw(
                BoxNode::Box {
                    value: migrated.value,
                    shift: 0,
                    origin,
                },
                origin,
            )?;
            self.append_box_node_raw(tabskip_node(after, origin), origin)?;
            if delimiter == Delimiter::Row {
                return self.finish_alignment_row(origin);
            }
            self.start_alignment_span(column + 1, origin)?;
        }
        self.alignments.raw_state = 1_000_000;
        self.alignments
            .frames
            .last_mut()
            .expect("alignment frame")
            .column = column + 1;
        let first = self
            .next_nonspace_expanded_in(ExpansionMode::StopAtProtected)?
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "unfinished TeX alignment row")
            })?;
        self.start_alignment_column(first)
    }

    fn resolve_alignment_delimiter(
        &mut self,
        delimiter: Delimiter,
        index: usize,
        origin: Origin,
    ) -> Result<Delimiter, CompileError> {
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        if delimiter == Delimiter::Row || index < frame.columns.len() {
            return Ok(delimiter);
        }
        let Some(repeat) = frame.repeat_from else {
            self.recover_alignment_error(AlignmentError::ExtraTab, origin)?;
            return Ok(Delimiter::Row);
        };
        if index >= MAX_COLUMNS || repeat >= frame.original_columns {
            return Err(self
                .source_map
                .error(origin, "TeX alignment column limit exceeded"));
        }
        alignment_work(&mut self.alignments.work, &self.source_map, origin)?;
        let source = repeat + (index - frame.original_columns) % (frame.original_columns - repeat);
        let mut column = frame.columns[source].clone();
        column.width = None;
        column.spans.clear();
        self.count_source_node(origin)?;
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        frame.columns.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to extend periodic alignment preamble")
        })?;
        frame.columns.push(column);
        Ok(delimiter)
    }

    fn finish_alignment_row(&mut self, origin: Origin) -> Result<(), CompileError> {
        let builder = self
            .boxes
            .active
            .pop()
            .ok_or_else(|| self.source_map.error(origin, "alignment row lost its list"))?;
        let mut value = self.pack_box(builder, Packing::Natural, MAX_DIMENSION, origin)?;
        value.unresolved_alignment = true;
        let value = Rc::new(value);
        let frame = self.alignments.frames.last_mut().expect("alignment frame");
        let cells = std::mem::take(&mut frame.row_cells);
        frame.rows.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate alignment row")
        })?;
        frame.rows.push(Row {
            provisional: Rc::clone(&value),
            cells,
        });
        let before = std::mem::take(&mut frame.row_before);
        let after = std::mem::take(&mut frame.row_after);
        for node in before {
            self.append_box_node_raw(node, origin)?;
        }
        self.emit_box(value, 0, origin)?;
        for node in after {
            self.append_box_node_raw(node, origin)?;
        }
        self.replay_token_hook(EVERY_CR, origin)?;
        self.peek_alignment(origin)
    }

    pub(super) fn consume_alignment_group_close(
        &mut self,
        token: TexToken,
    ) -> Result<bool, CompileError> {
        if !self.alignment_active()
            || !matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup))
        {
            return Ok(false);
        }
        let kind = self.groups.last().map(|group| group.kind);
        if kind == Some(GroupKind::Alignment) {
            if self.runtime.active_error_recovery().is_some() {
                let cr = TexTokenKind::Control(self.intern("cr"));
                self.insert_alignment_recovery(token, cr, AlignmentError::MissingCr)?;
                return Ok(true);
            }
            return Err(self.source_map.error(
                token.origin,
                "missing cr before the end of a TeX alignment row",
            ));
        }
        if kind != Some(GroupKind::NoAlign) {
            return Ok(false);
        }
        if self.finish_implicit_paragraph(token)? {
            return Ok(true);
        }
        self.end_group(GroupKind::NoAlign, token.origin)?;
        self.peek_alignment(token.origin)?;
        Ok(true)
    }

    fn alignment_dimension(&self, value: i64, origin: Origin) -> Result<i64, CompileError> {
        if (-MAX_DIMENSION..=MAX_DIMENSION).contains(&value) {
            Ok(value)
        } else {
            Err(self
                .source_map
                .error(origin, "TeX alignment dimension overflow"))
        }
    }

    fn finish_source_alignment(&mut self, origin: Origin) -> Result<(), CompileError> {
        let frame = self.alignments.frames.last().expect("alignment frame");
        if frame.phase != Phase::Peek
            || self.group_depth() != frame.boundary + 2
            || self.boxes.active.len() != frame.list_builder + 1
        {
            return Err(self
                .source_map
                .error(origin, "unfinished TeX alignment construction"));
        }
        self.end_group(GroupKind::Alignment, origin)?;
        self.end_group(GroupKind::Alignment, origin)?;
        let mut frame = self.alignments.frames.pop().expect("alignment frame");
        self.alignments.raw_state = frame.saved_state;
        let in_display = frame.display.is_some();
        let displacement = if in_display {
            self.measurement_value(RegisterKind::Dimen, 42011).width
        } else {
            0
        };
        resolve_widths(
            &mut frame.columns,
            &mut self.alignments.work,
            &self.source_map,
            origin,
        )?;
        let orientation = frame.orientation;
        let mut prototype =
            alignment_builder(orientation.entry_kind(), self.group_depth(), IGNORE_DEPTH);
        prototype.mode_entry = self.boxes.active[frame.list_builder].mode_entry;
        prototype.nodes.reserve_exact(1 + 2 * frame.columns.len());
        prototype
            .nodes
            .push(tabskip_node(frame.initial_skip, frame.origin));
        for column in &frame.columns {
            alignment_work(&mut self.alignments.work, &self.source_map, origin)?;
            let mut empty = TexBox::empty(orientation.entry_kind(), 0, origin);
            empty.unresolved_alignment = true;
            orientation.set_extent(&mut empty, column.width.expect("resolved alignment width"));
            prototype.nodes.push(BoxNode::Box {
                value: Rc::new(empty),
                shift: 0,
                origin: column.parameter,
            });
            prototype
                .nodes
                .push(tabskip_node(column.after, column.after_origin));
        }
        // WEB suppresses the overfull rule while measuring the preamble.
        let prototype = self.layout_box(
            prototype,
            frame.packing,
            MAX_DIMENSION,
            PackingContext::AlignmentPreamble,
            origin,
        )?;
        let mut replacements = BTreeMap::new();
        for row in frame.rows {
            let columns = row.cells.last().map_or(0, |cell| cell.start + cell.columns);
            let mut nodes = Vec::with_capacity(1 + 2 * columns);
            nodes.push(tabskip_node(frame.initial_skip, row.provisional.origin));
            for cell in row.cells {
                alignment_work(&mut self.alignments.work, &self.source_map, cell.origin)?;
                let first_width = frame.columns[cell.start]
                    .width
                    .expect("resolved alignment width");
                let mut target = first_width;
                let mut blanks = Vec::new();
                for index in cell.start..cell.start + cell.columns - 1 {
                    alignment_work(&mut self.alignments.work, &self.source_map, cell.origin)?;
                    let column = &frame.columns[index];
                    let mut total = 0;
                    let mut rounded = 0;
                    // WEB rounds each prototype gap independently here. Row
                    // painting will still round cumulative glue products.
                    target += prototype
                        .glue_set
                        .advance(column.after, &mut total, &mut rounded);
                    let next_width = frame.columns[index + 1]
                        .width
                        .expect("resolved alignment width");
                    target += next_width;
                    blanks.push(tabskip_node(column.after, column.after_origin));
                    let mut empty = TexBox::empty(orientation.entry_kind(), 0, cell.origin);
                    orientation.set_extent(&mut empty, next_width);
                    blanks.push(BoxNode::Box {
                        value: Rc::new(empty),
                        shift: 0,
                        origin: cell.origin,
                    });
                }
                let target = self.alignment_dimension(target, cell.origin)?;
                // A natural fit already has the right glue. Repack if direction
                // repair appended markers, adjustments moved out or tails can change.
                let mut value = if cell.nodes_unchanged
                    && target == orientation.extent(&cell.value)
                    && self.alignment_tails.is_empty()
                {
                    (*cell.value).clone()
                } else {
                    let mut builder = alignment_builder(
                        orientation.entry_kind(),
                        self.group_depth(),
                        IGNORE_DEPTH,
                    );
                    builder.nodes = cell.value.nodes.to_vec();
                    self.layout_box(
                        builder,
                        Packing::To(target),
                        orientation.entry_max_depth(),
                        PackingContext::UnsetCell,
                        cell.origin,
                    )?
                };
                orientation.set_extent(&mut value, first_width);
                orientation.set_cross_dimensions(&mut value, &row.provisional);
                nodes.push(BoxNode::Box {
                    value: Rc::new(value),
                    shift: 0,
                    origin: cell.origin,
                });
                nodes.extend(blanks);
                let after = &frame.columns[cell.start + cell.columns - 1];
                nodes.push(tabskip_node(after.after, after.after_origin));
            }
            let mut header = (*row.provisional).clone();
            header.unresolved_alignment = false;
            if in_display {
                header.mark_display();
            }
            orientation.set_extent(&mut header, orientation.extent(&prototype));
            header.glue_set = prototype.glue_set;
            header.nodes = nodes.into();
            replacements.insert(Rc::as_ptr(&row.provisional) as usize, Rc::new(header));
        }
        let mut tail = self.current_alignment_tail();
        let builder = self.boxes.active.pop().expect("alignment semantic list");
        let previous_depth = builder.prevdepth;
        let spacefactor = builder.spacefactor;
        let length = builder.nodes.len();
        let mut finished = Vec::with_capacity(length);
        for (index, node) in builder.nodes.into_iter().enumerate() {
            let node = match node {
                BoxNode::Box {
                    value,
                    shift,
                    origin,
                } if value.unresolved_alignment => {
                    let replacement = replacements
                        .remove(&(Rc::as_ptr(&value) as usize))
                        .ok_or_else(|| {
                            self.source_map
                                .error(origin, "lost unset TeX alignment row")
                        })?;
                    BoxNode::Box {
                        value: replacement,
                        shift: self.alignment_dimension(shift + displacement, origin)?,
                        origin,
                    }
                }
                BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } => {
                    let rule = BoxNode::Rule {
                        width: Some(width.unwrap_or(prototype.width)),
                        height: Some(height.unwrap_or(prototype.height)),
                        depth: Some(depth.unwrap_or(prototype.depth)),
                        origin,
                    };
                    if displacement == 0 {
                        rule
                    } else {
                        let mut builder = alignment_builder(
                            BoxKind::Horizontal,
                            self.group_depth(),
                            IGNORE_DEPTH,
                        );
                        builder.nodes.push(rule);
                        let mut value =
                            self.pack_box(builder, Packing::Natural, MAX_DIMENSION, origin)?;
                        if index + 1 == length {
                            // fin_align keeps q=tail pointing at the original
                            // rule inside this wrapper, not the wrapper node.
                            tail = Some(self.new_alignment_tail(&mut value, origin)?);
                        }
                        BoxNode::Box {
                            value: Rc::new(value),
                            shift: displacement,
                            origin,
                        }
                    }
                }
                other => other,
            };
            finished.push(node);
        }
        if let Some(display) = frame.display {
            self.restore_source_math(Some(display));
            self.alignments.display = Some(Display {
                nodes: finished,
                previous_depth,
                tail,
            });
            return Ok(());
        }
        for node in finished {
            self.append_box_node_raw(node, origin)?;
        }
        self.activate_alignment_tail(tail);
        if let Some(builder) = self.boxes.active.last_mut() {
            match orientation {
                Orientation::Halign => builder.prevdepth = previous_depth,
                Orientation::Valign => builder.spacefactor = spacefactor,
            }
        } else {
            self.set_source_prevdepth(previous_depth);
            self.request_page_build();
        }
        Ok(())
    }

    pub(super) fn alignment_display_waiting(&self) -> bool {
        self.alignments.display.is_some()
    }

    pub(super) fn prepare_alignment_token(
        &mut self,
        token: TexToken,
        frozen: bool,
    ) -> Result<bool, CompileError> {
        use super::boxes::{Command as BoxCommand, SemanticMode};

        if self.alignment_display_waiting() {
            return self.prepare_alignment_display_token(token, frozen);
        }
        if !self.alignment_active() {
            return Ok(false);
        }
        // A frozen \cr that did not start a template still needs align_error.
        if self.is_recovery_control(token.kind, "cr") {
            self.recover_alignment_delimiter(token)?;
            return Ok(true);
        }
        if self.alignments.raw_state < 0
            && !frozen
            && self.primitive_meaning(token.kind) == Some(Primitive::Box(BoxCommand::Par))
            && matches!(
                self.semantic_mode(),
                SemanticMode::RestrictedHorizontal | SemanticMode::Horizontal
            )
            && self.runtime.active_error_recovery().is_some()
        {
            if self
                .groups
                .last()
                .is_some_and(|g| g.kind == GroupKind::Alignment)
            {
                self.insert_alignment_recovery(
                    token,
                    TexTokenKind::Character('}', CatCode::EndGroup),
                    AlignmentError::MissingGroupClose,
                )?;
            } else {
                self.recover_group_close(token, None)?;
            }
            // WEB hmode+par_end calls end_graf even after off_save.
        }
        Ok(false)
    }

    fn prepare_alignment_display_token(
        &mut self,
        token: TexToken,
        frozen: bool,
    ) -> Result<bool, CompileError> {
        if matches!(token.kind, TexTokenKind::Space) {
            return Ok(true);
        }
        if !frozen
            && (self.starts_assignment(token.kind)
                || matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                ))
        {
            return Ok(false);
        }
        if matches!(token.kind, TexTokenKind::Character(_, CatCode::MathShift)) {
            self.require_second_display_shift(token.origin)?;
        } else {
            let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                self.source_map.error(
                    token.origin,
                    "display alignment must be followed by assignments and two math shifts",
                )
            })?;
            self.unread(token);
            self.report_math_error(MathError::MissingAlignmentEnd, recovery, token.origin)?;
        }
        let display = self
            .alignments
            .display
            .take()
            .expect("pending alignment display");
        self.finish_alignment_display_math(
            display.nodes,
            display.previous_depth,
            display.tail,
            token.origin,
        )?;
        Ok(true)
    }

    pub(super) fn register_alignment_primitives(&mut self) {
        for (name, command) in [
            ("halign", Command::Halign),
            ("valign", Command::Valign),
            ("span", Command::Span),
            ("cr", Command::Cr),
            ("crcr", Command::Crcr),
            ("omit", Command::Omit),
            ("noalign", Command::Noalign),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Alignment(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn alignment_active(&self) -> bool {
        !self.alignments.frames.is_empty()
    }

    pub(super) fn alignments_refer_to_trace(&self, trace: u32) -> bool {
        let refers = |origin: Origin| origin.expansion == Some(trace);
        self.alignments.frames.iter().any(|frame| {
            refers(frame.origin)
                || frame.columns.iter().any(|column| {
                    refers(column.parameter)
                        || refers(column.after_origin)
                        || column
                            .prefix
                            .iter()
                            .chain(column.suffix.iter())
                            .any(|token| refers(token.origin))
                })
        })
    }

    /// Only literal brace tokens affect WEB align_state. A control sequence
    /// let to a brace keeps its control-token identity and does not count.
    pub(super) fn alignment_back_token(&mut self, token: TexToken) -> TexToken {
        let token = self.restore_token_alias(token);
        if self.alignment_active() {
            self.alignments.raw_state -= brace_change(token.kind);
        }
        token
    }

    pub(super) fn alignment_increment_brace_depth(&mut self) {
        if self.alignment_active() {
            // TeX increments align_state even for a control sequence let to a brace.
            self.alignments.raw_state += 1;
        }
    }

    pub(super) fn alignment_begin_rescan(&mut self) -> i64 {
        let saved = self.alignments.raw_state;
        self.alignment_increment_brace_depth();
        saved
    }

    pub(super) fn alignment_restore_rescan(&mut self, saved: i64) {
        self.alignments.raw_state = saved;
    }

    /// A separate operation from replaying a saved list: these tokens have
    /// already gone through get_next, so back_input reverses their braces.
    pub(super) fn back_replay(
        &mut self,
        mut tokens: Vec<TexToken>,
        mut frozen: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        for token in tokens.iter_mut().rev() {
            let original = self.alignment_back_token(*token);
            if original.kind != token.kind {
                frozen = false;
            }
            *token = original;
        }
        self.push_replay(tokens, frozen, origin)
    }

    fn alignment_category(&self, kind: TexTokenKind, category: CatCode) -> bool {
        if self.is_recovery_control(kind, "cr") && self.scanning_preamble() {
            return false;
        }
        if matches!(kind, TexTokenKind::Character(_, cat) if cat == category) {
            return true;
        }
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(character) => Key::Active(character),
            _ => return false,
        };
        matches!(self.bindings.get(&key), Some(Meaning::Token(TexTokenKind::Character(_, cat))) if *cat == category)
    }

    fn alignment_delimiter(&self, kind: TexTokenKind) -> Option<Delimiter> {
        if self.is_recovery_control(kind, "cr") {
            return Some(Delimiter::Row);
        }
        if self.alignment_category(kind, CatCode::AlignmentTab) {
            return Some(Delimiter::Tab);
        }
        match self.primitive_meaning(kind) {
            Some(Primitive::Alignment(Command::Span)) => Some(Delimiter::Span),
            Some(Primitive::Alignment(Command::Cr | Command::Crcr)) => Some(Delimiter::Row),
            _ => None,
        }
    }

    /// Return true when get_next consumed a delimiter and started its suffix.
    /// The caller restarts its raw read, including inside other scanners.
    pub(super) fn alignment_raw_token(&mut self, token: TexToken) -> Result<bool, CompileError> {
        if !self.alignment_active() {
            return Ok(false);
        }
        self.alignments.raw_state += brace_change(token.kind);
        if self.alignments.raw_state != 0 || self.raw_noexpand {
            return Ok(false);
        }
        let Some(delimiter) = self.alignment_delimiter(token.kind) else {
            return Ok(false);
        };
        let frame = self.alignments.frames.last_mut().expect("active alignment");
        if frame.phase != Phase::Cell {
            return Err(self
                .source_map
                .error(token.origin, "interwoven TeX alignment templates"));
        }
        frame.delimiter = Some(delimiter);
        frame.phase = Phase::Suffix;
        let (id, tokens, definition) = if frame.omitted {
            (frame.id, Rc::from([]), frame.origin)
        } else {
            let column = &frame.columns[frame.column];
            (frame.id, Rc::clone(&column.suffix), column.parameter)
        };
        self.alignments.raw_state = 1_000_000;
        self.push_alignment_template(id, tokens, false, definition, token.origin)?;
        Ok(true)
    }

    pub(super) fn finish_alignment_prefix(
        &mut self,
        id: u64,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let frame = self.alignments.frames.last_mut().ok_or_else(|| {
            self.source_map
                .error(origin, "alignment prefix lost its construction")
        })?;
        if frame.id != id || frame.phase != Phase::Prefix || self.alignments.raw_state <= 500_000 {
            return Err(self
                .source_map
                .error(origin, "interwoven TeX alignment templates"));
        }
        self.alignments.raw_state = 0;
        frame.phase = Phase::Cell;
        Ok(())
    }

    fn alignment_preamble_marker(&mut self) -> u32 {
        if let Some(id) = self.alignments.frozen.preamble_marker {
            return id;
        }
        let id = u32::try_from(self.source_map.names.len()).expect("name limit exceeds u32");
        self.source_map.names.push(PREAMBLE_MARKER_NAME.into());
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(Primitive::Relax));
        self.alignments.frozen.preamble_marker = Some(id);
        id
    }

    fn alignment_end_template(&mut self) -> u32 {
        if let Some(id) = self.alignments.frozen.end_template {
            return id;
        }
        // A frozen WEB end-template control is outside TeX's name hash. Keep
        // this private ID out of name_ids too, so csname cannot construct it.
        let id = u32::try_from(self.source_map.names.len()).expect("name limit exceeds u32");
        self.source_map.names.push(END_TEMPLATE_NAME.into());
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(END_TEMPLATE));
        self.alignments.frozen.end_template = Some(id);
        id
    }

    // WEB gives both controls the same spelling. Only the raw template
    // terminator is outer. Its expansion can safely enter a macro argument.
    pub(super) fn expanded_alignment_end(
        &mut self,
        origin: Origin,
    ) -> Result<TexToken, CompileError> {
        let id = if let Some(id) = self.alignments.frozen.endv {
            id
        } else {
            let id = self.private_control_id(ENDV_NAME, origin)?;
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(ENDV));
            self.alignments.frozen.endv = Some(id);
            id
        };
        Ok(TexToken {
            kind: TexTokenKind::Control(id),
            origin,
        })
    }

    fn push_alignment_template(
        &mut self,
        alignment: u64,
        tokens: Rc<[TexToken]>,
        prefix: bool,
        definition: Origin,
        call: Origin,
    ) -> Result<(), CompileError> {
        if self.frames.len() + 1 + usize::from(self.lookahead.is_some()) > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(call, "alignment template input depth exceeded"));
        }
        self.back_up_lookahead();
        let label = match self
            .alignments
            .frames
            .last()
            .expect("alignment template frame")
            .orientation
        {
            Orientation::Halign => "halign template",
            Orientation::Valign => "valign template",
        };
        let name = self.intern(label);
        let trace = self.macro_expansion_trace(call, definition, name)?;
        let end = self.alignment_end_template();
        self.frames.push(InputFrame::AlignmentTemplate(Box::new(
            super::AlignmentTemplateFrame {
                alignment,
                tokens,
                index: 0,
                prefix,
                trace,
                end,
                emitted_end: false,
                origin: call,
            },
        )));
        Ok(())
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.raw_state == 0 && self.next_id == 0 && self.work == 0
    }
}
