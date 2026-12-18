//! Genuine source paragraph mode and its bridge to optimal line breaking.
//! Native article parsing and token inspection retain their separate contracts.
use super::boxes::{
    BoxKind, BoxNode, Builder, Command, Direction, DirectionStack, KernKind, Packing, TexBox,
};
use super::diagnostics::IntegerRangeError;
use super::dimensions::{Glue, RegisterKind};
use super::list_diagnostics::paragraph::{ParagraphTrace, Pass};
use super::parameters::GlueParameter;
use super::*;

mod expansion;
mod penalties;
mod protrusion;
pub(super) use penalties::PenaltyKind;

const IGNORE_DEPTH: i64 = -65_536_000;
const EVERY_PAR: u16 = 45003;
const PAR_INDENT: u16 = 42000;
const MAX_PAR_SHAPE: usize = 32_767;
const MAX_RECONSTITUTION_WORK: usize = 16_000_000;

/// TeX's language whatsit payload and initial paragraph hyphenation state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Language {
    pub(crate) language: u8,
    pub(crate) left_min: u8,
    pub(crate) right_min: u8,
}

impl Language {
    fn new(language: i64, left: i64, right: i64) -> Self {
        Self {
            language: super::hyphenation::language(language),
            left_min: left.clamp(1, 63) as u8,
            right_min: right.clamp(1, 63) as u8,
        }
    }
}

/// Measurements of selected successful paragraph passes, separate from scanner
/// work. Failed preliminary passes are not included in these solver counters.
#[derive(Clone, Copy, Debug, Default)]
pub struct ParagraphStatistics {
    pub paragraphs: usize,
    pub lines: usize,
    pub evaluations: usize,
    pub peak_active: usize,
    pub passive_states: usize,
    pub artificial_lines: usize,
    pub maximum_badness: u16,
    pub maximum_shortfall_sp: u64,
    pub total_demerits: i64,
    pub last_line_demerits: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ShapeQuery {
    Length,
    Indent,
    Dimension,
}

/// A display ends the current language run but preserves the paragraph's
/// directional spans, even across consecutive displays with no intervening text.
#[derive(Clone)]
struct ActiveParagraph {
    language: Option<Language>,
    directions: DirectionStack,
}

#[derive(Default)]
pub(super) struct ParagraphScratch {
    pub(super) widths: Vec<line_break::Widths>,
    pub(super) breaks: Vec<line_break::Breakpoint>,
    pub(super) solver: line_break::SolverScratch,
}

impl Clone for ParagraphScratch {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Clone, Default)]
pub(super) struct State {
    scratch: ParagraphScratch,
    pub(super) enabled: bool,
    pub(super) token_name: Option<Key>,
    pub(super) shape: Rc<[(i64, i64)]>,
    pub(super) penalties: [Option<Rc<[i64]>>; PenaltyKind::ALL.len()],
    pub(super) suspended: Option<Builder>,
    active: Vec<ActiveParagraph>,
    statistics: ParagraphStatistics,
}
impl State {
    pub(super) fn shape_dimension(&self, query: ShapeQuery, index: i64) -> i64 {
        if index <= 0 || self.shape.is_empty() {
            return 0;
        }
        let offset = (index - 1) as usize;
        // \parshapedimen counts individual dimensions. Select the column
        // before repeating the final row for out-of-range indices.
        let (row, use_indent) = match query {
            ShapeQuery::Length => (offset, false),
            ShapeQuery::Indent => (offset, true),
            ShapeQuery::Dimension => (offset / 2, offset.is_multiple_of(2)),
        };
        let (indent, width) = self.shape[row.min(self.shape.len() - 1)];
        if use_indent { indent } else { width }
    }

    pub(super) fn languages(&self) -> impl Iterator<Item = &Language> {
        self.active
            .iter()
            .rev()
            .filter_map(|paragraph| paragraph.language.as_ref())
    }

    pub(super) fn clone_for_format(&self) -> Self {
        Self {
            enabled: false,
            token_name: self.token_name,
            shape: Rc::clone(&self.shape),
            penalties: self.penalties.clone(),
            suspended: None,
            active: Vec::new(),
            statistics: ParagraphStatistics::default(),
            scratch: ParagraphScratch::default(),
        }
    }

    pub(super) fn encode_format(
        &self,
        encoder: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        use super::format_io::SharedKind;
        if self.shape.len() > MAX_PAR_SHAPE {
            return Err("native format paragraph shape exceeds 32767 lines".into());
        }
        // The persistent state contains exactly one paragraph shape. Shape
        // identities have their own namespace and cannot refer to other data.
        if !encoder.shared(
            SharedKind::Shape,
            Rc::as_ptr(&self.shape) as *const () as usize,
        )? {
            return Err("native format paragraph shape was encoded more than once".into());
        }
        encoder.usize(self.shape.len())?;
        for &(indent, width) in self.shape.iter() {
            encoder.i64(indent)?;
            encoder.i64(width)?;
        }
        Ok(())
    }

    pub(super) fn decode_format(
        decoder: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        type Shape = Rc<[(i64, i64)]>;
        let (id, new) = decoder.shared_header()?;
        let mut shapes: Vec<Option<Shape>> = decoder.vector(1)?;
        if !new || id != shapes.len() {
            return decoder.fail("forward, cyclic, or invalid paragraph-shape identity");
        }
        shapes.push(None);
        let count = decoder.count(MAX_PAR_SHAPE, 16)?;
        let mut values = decoder.vector(count)?;
        for _ in 0..count {
            let indent = decoder.i64()?;
            let width = decoder.i64()?;
            values.push((indent, width));
        }
        decoder.claim(
            count
                .checked_mul(std::mem::size_of::<(i64, i64)>())
                .and_then(|bytes| bytes.checked_add(2 * std::mem::size_of::<usize>()))
                .ok_or("native format paragraph-shape allocation overflow")?,
        )?;
        let shape: Rc<[(i64, i64)]> = values.into();
        shapes[id] = Some(Rc::clone(&shape));
        Ok(Self {
            enabled: false,
            token_name: None,
            shape,
            penalties: Default::default(),
            suspended: None,
            active: Vec::new(),
            statistics: ParagraphStatistics::default(),
            scratch: ParagraphScratch::default(),
        })
    }
}

impl TexEngine<'_> {
    fn source_language(&self, language: i64) -> Language {
        Language::new(language, self.count_value(41032), self.count_value(41033))
    }

    /// TeX WEB fix_language runs before character/boundary processing, only in
    /// unrestricted horizontal mode. Minima alone do not trigger a whatsit.
    pub(super) fn fix_source_language(&mut self, origin: Origin) -> Result<(), CompileError> {
        if !self.in_source_paragraph() {
            return Ok(());
        }
        let language = super::hyphenation::language(self.count_value(super::parameters::LANGUAGE));
        let builder = self.boxes.active.last().expect("source paragraph checked");
        if builder.language == language {
            return Ok(());
        }
        let value = self.source_language(i64::from(language));
        if !builder.word.is_empty() {
            self.flush_box_word(origin)?;
        }
        // Avoid resetting an empty word's pending noboundary state: WEB emits
        // this whatsit before it consumes cancel_boundary for the next glyph.
        self.append_box_node_raw(BoxNode::Language { value, origin }, origin)?;
        self.boxes
            .active
            .last_mut()
            .expect("source paragraph checked")
            .language = value.language;
        Ok(())
    }

    pub(super) fn set_source_language(&mut self, token: TexToken) -> Result<(), CompileError> {
        let origin = token.origin;
        if !matches!(
            self.semantic_mode(),
            super::boxes::SemanticMode::Horizontal
                | super::boxes::SemanticMode::RestrictedHorizontal
        ) {
            if let Some(recovery) = self.runtime.active_error_recovery() {
                return self.report_illegal_mode(token, recovery);
            }
            return Err(self
                .source_map
                .error(origin, "setlanguage requires horizontal TeX mode"));
        }
        // WEB appends the whatsit before scan_int; expandable tail queries in
        // that scanner must already see a whatsit, even for the same language.
        let index = self
            .boxes
            .active
            .last()
            .expect("horizontal builder checked")
            .nodes
            .len();
        let value = self.source_language(0);
        self.append_box_node_raw(BoxNode::Language { value, origin }, origin)?;
        let language = self.read_integer(origin)?;
        let value = self.source_language(language);
        let builder = self
            .boxes
            .active
            .last_mut()
            .expect("horizontal builder checked");
        let BoxNode::Language { value: saved, .. } = &mut builder.nodes[index] else {
            unreachable!("integer scanning preserves the language node")
        };
        *saved = value;
        builder.language = value.language;
        Ok(())
    }

    /// Resolve the current meaning of an emitted paragraph-end primitive,
    /// including aliases. Macro argument runaway checks deliberately compare
    /// the literal paragraph token instead and must not use this predicate.
    pub fn is_paragraph_end_primitive(&self, kind: TexTokenKind) -> bool {
        matches!(
            self.primitive_meaning(kind),
            Some(Primitive::Box(Command::Par))
        )
    }

    pub fn paragraph_statistics(&self) -> ParagraphStatistics {
        self.boxes.paragraphs.statistics
    }
    /// Enable ordinary source typesetting at the job's outer level.
    /// Explicit source boxes and alignment entries build their own lists.
    /// Select outer typesetting before reading tokens.
    pub fn enable_source_typesetting(&mut self) -> Result<(), CompileError> {
        if self.runtime.native_bootstrap || self.in_box_builder() || self.runtime.finished {
            return Err(self.source_map.error(
                self.source_map.main_origin(),
                "source typesetting must be enabled before source document execution",
            ));
        }
        self.boxes.paragraphs.enabled = true;
        Ok(())
    }

    pub(super) fn register_paragraph_primitives(&mut self) {
        for (name, command) in [
            ("par", Command::Par),
            ("indent", Command::Indent),
            ("noindent", Command::Noindent),
            ("parshape", Command::Parshape),
            ("parshapelength", Command::ParshapeQuery(ShapeQuery::Length)),
            ("parshapeindent", Command::ParshapeQuery(ShapeQuery::Indent)),
            (
                "parshapedimen",
                Command::ParshapeQuery(ShapeQuery::Dimension),
            ),
            ("prevgraf", Command::Prevgraf),
        ]
        .into_iter()
        .chain(PenaltyKind::ALL.map(|kind| (kind.name(), Command::Penalties(kind))))
        {
            let id = self.intern(name);
            let primitive = Primitive::Box(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn in_source_paragraph(&self) -> bool {
        self.boxes
            .active
            .last()
            .is_some_and(|builder| builder.paragraph)
    }

    pub(super) fn typesets_paragraphs_here(&self) -> bool {
        self.boxes.paragraphs.enabled
            || (!self.runtime.native_bootstrap
                && self.boxes.active.last().is_some_and(|builder| {
                    builder.paragraph || builder.kind != BoxKind::Horizontal
                }))
    }

    pub(super) fn execute_paragraph_primitive_here(&self, command: Command) -> bool {
        !matches!(command, Command::Par | Command::Indent | Command::Noindent)
            || self.typesets_paragraphs_here()
            || (command == Command::Par && self.in_box_builder())
    }

    pub(super) fn paragraph_prev_graf(&self) -> i64 {
        if self.in_output_expansion() {
            return 0;
        }
        self.boxes
            .active
            .iter()
            .rev()
            .find(|builder| builder.kind != BoxKind::Horizontal)
            .map_or(
                if self.page.output_active {
                    self.page.output_prev_graf
                } else {
                    self.page.prev_graf
                },
                |builder| builder.prev_graf,
            )
    }

    pub(super) fn set_paragraph_prev_graf(&mut self, value: i64) {
        if let Some(builder) = self
            .boxes
            .active
            .iter_mut()
            .rev()
            .find(|builder| builder.kind != BoxKind::Horizontal)
        {
            builder.prev_graf = value;
        } else if self.page.output_active {
            self.page.output_prev_graf = value;
        } else {
            self.page.prev_graf = value;
        }
    }

    fn set_paragraph_shape(
        &mut self,
        value: Rc<[(i64, i64)]>,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.assign_equivalent(
            SavedKey::Parshape,
            global,
            origin,
            value,
            |engine, value| {
                let previous = &engine.boxes.paragraphs.shape;
                (
                    SavedValue::Parshape(Rc::clone(previous)),
                    !(previous.is_empty() && value.is_empty()),
                )
            },
            |engine, value| engine.boxes.paragraphs.shape = value,
        )
    }

    pub(super) fn normal_source_paragraph(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.count_value(41019) != 0 {
            self.set_count_value(41019, 0, false, origin)?;
        }
        if self.measurement_value(RegisterKind::Dimen, 42012).width != 0 {
            self.set_dimension_value(42012, 0, false, origin)?;
        }
        if self.count_value(41036) != 1 {
            self.set_count_value(41036, 1, false, origin)?;
        }
        if !self.boxes.paragraphs.shape.is_empty() {
            self.set_paragraph_shape(Rc::from([]), false, origin)?;
        }
        if self.boxes.paragraphs.penalties[PenaltyKind::Interline as usize].is_some() {
            self.set_paragraph_penalties(PenaltyKind::Interline, None, false, origin)?;
        }
        Ok(())
    }

    pub(super) fn execute_paragraph_command(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        self.flush_box_word(origin)?;
        match command {
            Command::Penalties(kind) => self.assign_paragraph_penalties(kind, origin, global),
            Command::Parshape => {
                self.consume_optional_equals()?;
                let count = self.read_integer(origin)?;
                let count = if count <= 0 {
                    0
                } else {
                    usize::try_from(count).map_err(|_| {
                        self.source_map
                            .error(origin, "paragraph shape count is too large")
                    })?
                };
                if count > MAX_PAR_SHAPE {
                    return Err(self
                        .source_map
                        .error(origin, "paragraph shape exceeds 32767 lines"));
                }
                let mut shape = Vec::new();
                shape.try_reserve_exact(count).map_err(|_| {
                    self.source_map
                        .error(origin, "unable to allocate paragraph shape")
                })?;
                for _ in 0..count {
                    shape.push((self.read_dimension(origin)?, self.read_dimension(origin)?));
                }
                self.set_paragraph_shape(shape.into(), self.effective_global(global), origin)
            }
            Command::Prevgraf => {
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                if value < 0 {
                    return self
                        .recover_integer_range_error(IntegerRangeError::PrevGraf(value), origin);
                }
                self.set_paragraph_prev_graf(value);
                Ok(())
            }
            Command::Par => {
                if global {
                    return Err(self
                        .source_map
                        .error(origin, "global prefix cannot precede paragraph end"));
                }
                if self.in_source_paragraph() {
                    self.finish_source_paragraph(origin)?;
                } else if self
                    .boxes
                    .active
                    .last()
                    .is_none_or(|builder| builder.kind != BoxKind::Horizontal)
                {
                    self.normal_source_paragraph(origin)?;
                    self.request_page_build();
                }
                Ok(())
            }
            Command::Indent | Command::Noindent => {
                if global {
                    return Err(self
                        .source_map
                        .error(origin, "global prefix cannot precede paragraph start"));
                }
                if self
                    .boxes
                    .active
                    .last()
                    .is_some_and(|builder| builder.kind == BoxKind::Horizontal)
                {
                    if command == Command::Indent {
                        self.append_paragraph_indent(origin)?;
                    }
                } else {
                    self.start_source_paragraph(command == Command::Indent, origin)?;
                }
                Ok(())
            }
            _ => unreachable!("paragraph command"),
        }
    }

    pub(super) fn append_paragraph_indent(&mut self, origin: Origin) -> Result<(), CompileError> {
        let value = TexBox::empty(
            BoxKind::Horizontal,
            self.measurement_value(RegisterKind::Dimen, PAR_INDENT)
                .width,
            origin,
        );
        self.emit_box(Rc::new(value), 0, origin)
    }

    fn start_source_paragraph(&mut self, indent: bool, origin: Origin) -> Result<(), CompileError> {
        if self.boxes.active.len() >= 32 {
            return Err(self
                .source_map
                .error(origin, "paragraph/box nesting limit exceeded"));
        }
        self.set_paragraph_prev_graf(0);
        let insert_skip = self.boxes.active.last().map_or(
            !self.page.output_active || !self.page.output_nodes.is_empty(),
            |builder| !builder.nodes.is_empty(),
        );
        if insert_skip {
            self.append_box_node(
                BoxNode::parameter_glue(
                    GlueParameter::Paragraph,
                    self.measurement_value(RegisterKind::Skip, GlueParameter::Paragraph.index()),
                    origin,
                ),
                origin,
            )?;
        }
        self.request_page_build();
        let language = self.source_language(self.count_value(super::parameters::LANGUAGE));
        self.boxes.active.push(Builder {
            mode_entry: self.current_mode_entry(),
            kind: BoxKind::Horizontal,
            paragraph: true,
            adjusted_marks: false,
            nodes: Vec::new(),
            word: Vec::new(),
            word_left_boundary: true,
            language: language.language,
            prevdepth: IGNORE_DEPTH,
            prev_graf: 0,
            spacefactor: 1_000,
            body_depth: self.group_depth(),
            packing_max_depth: 0,
        });
        self.boxes.paragraphs.active.push(ActiveParagraph {
            language: Some(language),
            directions: DirectionStack::default(),
        });
        if indent {
            self.append_paragraph_indent(origin)?;
        }
        self.replay_token_hook(EVERY_PAR, origin)
    }

    pub(super) fn paragraph_token(&mut self, origin: Origin) -> TexToken {
        let kind = match self.boxes.paragraphs.token_name {
            Some(key) => key.token(),
            None => TexTokenKind::Control(self.intern("par")),
        };
        TexToken { kind, origin }
    }

    #[inline]
    pub(super) fn paragraph_token_kind(&self) -> Option<TexTokenKind> {
        match self.boxes.paragraphs.token_name {
            Some(key) => Some(key.token()),
            None => self.par_control_id.map(TexTokenKind::Control),
        }
    }

    #[inline]
    pub(super) fn is_paragraph_token(&self, kind: TexTokenKind) -> bool {
        self.paragraph_token_kind() == Some(kind)
    }

    fn insert_paragraph_token_before(&mut self, token: TexToken) -> Result<(), CompileError> {
        // The paragraph macro may take the backed-up command as an argument.
        self.back_input(token)?;
        let par = self.paragraph_token(token.origin);
        self.push_replay(vec![par], false, token.origin)
    }

    pub(super) fn head_for_vertical_mode(
        &mut self,
        token: TexToken,
        primitive: Primitive,
    ) -> Result<bool, CompileError> {
        let mode = self.semantic_mode();
        if mode == boxes::SemanticMode::Horizontal {
            self.insert_paragraph_token_before(token)?;
            return Ok(true);
        }
        if mode == boxes::SemanticMode::RestrictedHorizontal
            && let Some(recovery) = self.runtime.active_error_recovery()
        {
            if primitive == Primitive::Box(Command::Hrule) {
                self.report_restricted_hrule(recovery, token.origin)?;
                return Ok(true);
            }
            return self.recover_group_close(token, None);
        }
        Ok(false)
    }

    pub(super) fn prepare_source_paragraph_token(
        &mut self,
        token: TexToken,
        frozen: bool,
    ) -> Result<bool, CompileError> {
        if frozen {
            return Ok(false);
        }
        let typesets = self.typesets_paragraphs_here();
        if !typesets && !self.in_box_builder() {
            return Ok(false);
        }
        let primitive = self.primitive_meaning(token.kind);
        if let Some(command) = primitive
            && command.requires_vertical_mode()
            && self.head_for_vertical_mode(token, command)?
        {
            return Ok(true);
        }
        if !typesets {
            return Ok(false);
        }
        // A display's active math nest has no horizontal paragraph builder,
        // but is not vertical mode. In particular, void unhbox/unhcopy must
        // reach unpackage_box before any paragraph/everypar transition.
        let vertical = !self.in_source_math()
            && self
                .boxes
                .active
                .last()
                .is_none_or(|builder| builder.kind != BoxKind::Horizontal);
        if vertical
            && (self.character_code(token.kind).is_some()
                || self.math_character_meaning(token.kind).is_some()
                || matches!(
                    primitive,
                    Some(Primitive::Extra(super::primitives::Command::Char))
                        | Some(Primitive::Character(super::characters::Command::Accent))
                        | Some(Primitive::Box(
                            Command::Hskip
                                | Command::Hfil
                                | Command::Hfill
                                | Command::Hss
                                | Command::Hfilneg
                                | Command::Unhbox
                                | Command::Unhcopy
                                | Command::Vrule
                                | Command::Noboundary
                                | Command::Discretionary
                                | Command::DiscretionaryHyphen
                                | Command::Begin(_)
                                | Command::End(_)
                        ))
                ))
        {
            self.back_input(token)?;
            self.start_source_paragraph(true, token.origin)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn finish_implicit_paragraph(
        &mut self,
        token: TexToken,
    ) -> Result<bool, CompileError> {
        if !self.in_source_paragraph() {
            return Ok(false);
        }
        let threshold = match self.groups.last().map(|group| group.entry) {
            Some(GroupEntry::Box { .. } | GroupEntry::Vcenter(_)) => 1,
            _ => 2,
        };
        if self.count_value(parameters::PAR_TOKEN_CONTEXT) >= threshold {
            self.insert_paragraph_token_before(token)?;
            return Ok(true);
        }
        self.finish_source_paragraph(token.origin)?;
        Ok(false)
    }

    pub(super) fn finish_paragraph_before_group_close(
        &mut self,
        token: TexToken,
    ) -> Result<bool, CompileError> {
        if !self.in_source_paragraph()
            || !matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup))
        {
            return Ok(false);
        }
        let closes_vertical_box = self
            .boxes
            .active
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|builder| {
                builder.kind != BoxKind::Horizontal && builder.body_depth == self.group_depth()
            });
        let closes_output = self.boxes.active.len() == 1
            && self
                .groups
                .last()
                .is_some_and(|group| group.kind == GroupKind::Output);
        if closes_vertical_box || closes_output {
            return self.finish_implicit_paragraph(token);
        }
        Ok(false)
    }

    pub(super) fn consume_source_paragraph_token(
        &mut self,
        token: TexToken,
    ) -> Result<bool, CompileError> {
        if !self.typesets_paragraphs_here() {
            return Ok(false);
        }
        let vertical = self
            .boxes
            .active
            .last()
            .is_none_or(|builder| builder.kind != BoxKind::Horizontal);
        let character = matches!(
            token.kind,
            TexTokenKind::Character(_, CatCode::Letter | CatCode::Other)
        );
        let control_space = matches!(token.kind, TexTokenKind::Control(id) if self.name(id) == " ");
        if vertical
            && (character
                || control_space
                || matches!(
                    token.kind,
                    TexTokenKind::Character(_, CatCode::MathShift) | TexTokenKind::MathCharacter(_)
                ))
        {
            self.back_input(token)?;
            self.start_source_paragraph(true, token.origin)?;
            return Ok(true);
        }
        if vertical && token.kind == TexTokenKind::Space {
            return Ok(true);
        }
        if !self.in_source_paragraph() {
            return Ok(false);
        }
        match token.kind {
            TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => {
                self.append_text_character(character, token.origin)?;
                Ok(true)
            }
            TexTokenKind::Space => {
                let factor = self
                    .boxes
                    .active
                    .last()
                    .expect("paragraph checked")
                    .spacefactor;
                let space = self.box_space_node(factor, token.origin)?;
                self.append_box_node(space, token.origin)?;
                Ok(true)
            }
            _ if control_space => {
                let space = self.box_space_node(1_000, token.origin)?;
                self.append_box_node(space, token.origin)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn finish_source_paragraph(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.flush_box_word(origin)?;
        let builder = self.boxes.active.pop().expect("active paragraph checked");
        let mut paragraph = self
            .boxes
            .paragraphs
            .active
            .pop()
            .expect("active paragraph");
        if !builder.nodes.is_empty() {
            self.break_source_paragraph(builder, &mut paragraph, false, origin)?;
        }
        self.normal_source_paragraph(origin)?;
        self.reset_paragraph_errors();
        self.request_page_build();
        Ok(())
    }

    /// WEB init_math interrupts a paragraph without normal_paragraph. Keep the
    /// final packed line alive for the glue-order-sensitive predisplay scan.
    pub(super) fn interrupt_source_paragraph(
        &mut self,
        origin: Origin,
    ) -> Result<Option<(Rc<super::boxes::TexBox>, i64)>, CompileError> {
        self.flush_box_word(origin)?;
        let builder = self.boxes.active.pop().expect("display in paragraph");
        let mut paragraph = self
            .boxes
            .paragraphs
            .active
            .pop()
            .expect("display in paragraph");
        let line = if builder.nodes.is_empty() {
            None
        } else {
            self.break_source_paragraph(builder, &mut paragraph, true, origin)?
        };
        paragraph.language = None;
        self.boxes.paragraphs.active.push(paragraph);
        Ok(line)
    }

    pub(super) fn source_predisplay_direction(&self) -> i64 {
        match self
            .boxes
            .paragraphs
            .active
            .last()
            .and_then(|paragraph| paragraph.directions.top())
        {
            None => 0,
            Some(Direction::Right) => -1,
            Some(Direction::Left | Direction::Math) => 1,
        }
    }

    pub(super) fn source_display_geometry(&self) -> (i64, i64) {
        let line = self.paragraph_prev_graf() + 2;
        if !self.boxes.paragraphs.shape.is_empty() {
            let index = (line as usize).min(self.boxes.paragraphs.shape.len()) - 1;
            let (indent, width) = self.boxes.paragraphs.shape[index];
            return (width, indent);
        }
        let width = self.measurement_value(RegisterKind::Dimen, 42002).width;
        let hang = self.measurement_value(RegisterKind::Dimen, 42012).width;
        let after = self.count_value(41036);
        if hang != 0 && ((after >= 0 && line > after) || line - 1 < -after) {
            (width - hang.abs(), hang.max(0))
        } else {
            (width, 0)
        }
    }

    pub(super) fn resume_display_paragraph(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.boxes.active.len() >= 32 {
            return Err(self
                .source_map
                .error(origin, "paragraph/box nesting limit exceeded"));
        }
        let previous = self.paragraph_prev_graf().checked_add(3).ok_or_else(|| {
            self.source_map
                .error(origin, "paragraph line count overflow")
        })?;
        self.set_paragraph_prev_graf(previous);
        self.request_page_build();
        let language = self.source_language(self.count_value(super::parameters::LANGUAGE));
        self.boxes.active.push(Builder {
            mode_entry: self.current_mode_entry(),
            kind: BoxKind::Horizontal,
            paragraph: true,
            adjusted_marks: false,
            nodes: Vec::new(),
            word: Vec::new(),
            word_left_boundary: true,
            language: language.language,
            prevdepth: IGNORE_DEPTH,
            prev_graf: 0,
            spacefactor: 1_000,
            body_depth: self.group_depth(),
            packing_max_depth: 0,
        });
        self.boxes
            .paragraphs
            .active
            .last_mut()
            .expect("interrupted paragraph")
            .language = Some(language);
        // get_x_token occurs in the resumed horizontal nest, after unsave.
        if let Some((token, _)) = self.next_expanded_token()?
            && (token.kind != TexTokenKind::Space || self.raw_noexpand)
        {
            self.unread(token);
        }
        Ok(())
    }

    fn make_paragraph_shrink_finite(
        &mut self,
        spec: &mut Glue,
        glue_origin: Origin,
        pending_diagnostic: &mut Option<Origin>,
    ) -> Result<bool, CompileError> {
        if spec.shrink.order == 0 || spec.shrink.amount == 0 {
            return Ok(false);
        }
        if let Some(paragraph_end) = pending_diagnostic.take() {
            self.recover_paragraph_shrink(glue_origin, paragraph_end)?;
        }
        spec.shrink.order = 0;
        Ok(true)
    }

    fn paragraph_margin_skip(
        &mut self,
        index: u16,
        pending_diagnostic: &mut Option<Origin>,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        let mut spec = self.measurement_value(RegisterKind::Skip, index);
        if self.make_paragraph_shrink_finite(&mut spec, origin, pending_diagnostic)? {
            self.replace_skip_preserving_level(index, spec, origin)?;
        }
        Ok(spec)
    }

    fn paragraph_glue_metrics(spec: Glue) -> super::line_break::Widths {
        let mut value = super::line_break::Widths {
            width: spec.width,
            shrink: spec.shrink.amount,
            ..Default::default()
        };
        value.stretch[usize::from(spec.stretch.order)] = spec.stretch.amount;
        value
    }

    fn source_paragraph_candidates(
        &mut self,
        nodes: &mut [BoxNode],
        scratch: &mut ParagraphScratch,
        pending_diagnostic: &mut Option<Origin>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        use super::line_break::{Breakpoint, Widths};
        let ParagraphScratch { widths, breaks, .. } = scratch;
        widths.clear();
        breaks.clear();
        widths.try_reserve_exact(nodes.len()).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate paragraph metrics")
        })?;
        for node in nodes.iter_mut() {
            widths.push(match node {
                BoxNode::Glyph(glyph) => Widths {
                    width: glyph.width,
                    ..Default::default()
                },
                BoxNode::Box { value, .. } => Widths {
                    width: value.width,
                    ..Default::default()
                },
                BoxNode::Image { image, .. } => Widths {
                    width: image.width,
                    ..Default::default()
                },
                BoxNode::Rule { width, .. } => Widths {
                    width: width.unwrap_or(0),
                    ..Default::default()
                },
                BoxNode::Kern { width, .. } | BoxNode::MathBoundary { width, .. } => Widths {
                    width: *width,
                    ..Default::default()
                },
                BoxNode::Glue { spec, origin, .. } => {
                    self.make_paragraph_shrink_finite(spec, *origin, pending_diagnostic)?;
                    Self::paragraph_glue_metrics(*spec)
                }
                BoxNode::Discretionary {
                    replace, origin, ..
                } => Widths {
                    width: self.discretionary_dimensions(replace, *origin)?.0,
                    ..Default::default()
                },
                _ => Widths::ZERO,
            });
        }
        let discardable = |node: &BoxNode| {
            matches!(
                node,
                BoxNode::Glue { .. }
                    | BoxNode::Penalty { .. }
                    | BoxNode::Kern {
                        kind: KernKind::Explicit,
                        ..
                    }
                    | BoxNode::MathBoundary { .. }
            )
        };
        let mut start = 0;
        let mut after_discardables = |index: usize| {
            start = start.max(index + 1);
            while nodes.get(start).is_some_and(discardable) {
                start += 1;
            }
            start
        };
        let mut push = |breakpoint| -> Result<(), CompileError> {
            breaks.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate paragraph metrics")
            })?;
            breaks.push(breakpoint);
            Ok(())
        };
        let mut auto_breaking = true;
        for (index, node) in nodes.iter().enumerate() {
            if let BoxNode::MathBoundary { after, .. } = node
                && !node.is_text_direction()
            {
                auto_breaking = *after;
            }
            if let BoxNode::Discretionary {
                pre, post, origin, ..
            } = node
            {
                push(Breakpoint {
                    at: index,
                    next: if post.is_empty() {
                        after_discardables(index)
                    } else {
                        index + 1
                    },
                    pre: Widths {
                        width: self.discretionary_dimensions(pre, *origin)?.0,
                        ..Default::default()
                    },
                    post: Widths {
                        width: self.discretionary_dimensions(post, *origin)?.0,
                        ..Default::default()
                    },
                    penalty: self.count_value(if pre.is_empty() { 41004 } else { 41003 }),
                    hyphenated: true,
                    final_break: false,
                })?;
                continue;
            }
            let penalty = match node {
                BoxNode::Glue { .. }
                    if auto_breaking && index > 0 && !discardable(&nodes[index - 1]) =>
                {
                    Some(0)
                }
                BoxNode::Kern {
                    kind: KernKind::Explicit,
                    ..
                } if auto_breaking
                    && matches!(nodes.get(index + 1), Some(BoxNode::Glue { .. })) =>
                {
                    Some(0)
                }
                BoxNode::MathBoundary { .. }
                    if auto_breaking
                        && matches!(nodes.get(index + 1), Some(BoxNode::Glue { .. })) =>
                {
                    Some(0)
                }
                BoxNode::Penalty { value, .. } if *value < 10_000 => Some(*value),
                _ => None,
            };
            if let Some(penalty) = penalty {
                push(Breakpoint {
                    at: index,
                    next: after_discardables(index),
                    pre: Widths::ZERO,
                    post: Widths::ZERO,
                    penalty,
                    hyphenated: false,
                    final_break: false,
                })?;
            }
        }
        push(Breakpoint {
            at: nodes.len(),
            next: nodes.len(),
            pre: Widths::ZERO,
            post: Widths::ZERO,
            penalty: -10_000,
            hyphenated: true,
            final_break: true,
        })
    }

    fn break_source_paragraph(
        &mut self,
        builder: Builder,
        paragraph: &mut ActiveParagraph,
        display: bool,
        origin: Origin,
    ) -> Result<Option<(Rc<super::boxes::TexBox>, i64)>, CompileError> {
        use super::line_break::{LineBreakError, LineGeometry, LineShape, Parameters};
        let mut nodes = builder.nodes;
        let language = paragraph.language.expect("active paragraph language");
        let protected_end = BoxNode::Penalty {
            value: 10_000,
            origin,
        };
        if matches!(nodes.last(), Some(BoxNode::Glue { .. })) {
            *nodes.last_mut().expect("tail checked") = protected_end;
        } else {
            nodes.push(protected_end);
        }
        nodes.push(BoxNode::parameter_glue(
            GlueParameter::ParagraphFill,
            self.measurement_value(RegisterKind::Skip, GlueParameter::ParagraphFill.index()),
            origin,
        ));
        let mut pending_shrink_diagnostic = Some(origin);
        let left = self.paragraph_margin_skip(
            GlueParameter::Left.index(),
            &mut pending_shrink_diagnostic,
            origin,
        )?;
        let right = self.paragraph_margin_skip(
            GlueParameter::Right.index(),
            &mut pending_shrink_diagnostic,
            origin,
        )?;
        let background = Self::paragraph_glue_metrics(left)
            .checked_add(Self::paragraph_glue_metrics(right))
            .map_err(|error| self.source_map.error(origin, error.to_string()))?;
        let mut scratch = std::mem::take(&mut self.boxes.paragraphs.scratch);
        self.source_paragraph_candidates(
            &mut nodes,
            &mut scratch,
            &mut pending_shrink_diagnostic,
            origin,
        )?;
        let hsize = self.measurement_value(RegisterKind::Dimen, 42002).width;
        let hangindent = self.measurement_value(RegisterKind::Dimen, 42012).width;
        let shape = if !self.boxes.paragraphs.shape.is_empty() {
            LineShape::Explicit(
                self.boxes
                    .paragraphs
                    .shape
                    .iter()
                    .map(|&(indent, width)| LineGeometry { indent, width })
                    .collect(),
            )
        } else if hangindent != 0 {
            LineShape::Hanging {
                width: hsize,
                indent: hangindent,
                after: self.count_value(41036),
            }
        } else {
            LineShape::Constant { width: hsize }
        };
        let previous = self.paragraph_prev_graf();
        let initial_line = usize::try_from(previous)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "paragraph initial line overflow")
            })?;
        let pretolerance = self.count_value(41000);
        let mut parameters = Parameters {
            shape,
            background,
            threshold: pretolerance,
            final_pass: false,
            line_penalty: self.count_value(41002),
            double_hyphen_demerits: self.count_value(41014),
            final_hyphen_demerits: self.count_value(41015),
            adjacent_fitness_demerits: self.count_value(41016),
            last_line_fit: self.count_value(parameters::LAST_LINE_FIT),
            looseness: self.count_value(41019),
            initial_line,
            ..Default::default()
        };
        let mut trace = ParagraphTrace::new(self);
        let first = if pretolerance >= 0 {
            trace.solve(self, Pass::First, &nodes, &mut scratch, &parameters)
        } else {
            Err(LineBreakError::NoFeasibleSolution)
        };
        let result = match first {
            Ok(result)
                if parameters.looseness == 0 || result.actual_looseness == parameters.looseness =>
            {
                result
            }
            Ok(_) | Err(LineBreakError::NoFeasibleSolution) => {
                if self.runtime.initialization {
                    self.hyphenation.freeze_patterns();
                }
                if self.hyphenate_source_paragraph(&mut nodes, language, origin, &mut trace)? {
                    self.source_paragraph_candidates(
                        &mut nodes,
                        &mut scratch,
                        &mut pending_shrink_diagnostic,
                        origin,
                    )?;
                }
                parameters.threshold = self.count_value(41001);
                let emergency = self.measurement_value(RegisterKind::Dimen, 42015).width;
                parameters.final_pass = emergency <= 0;
                let second = trace.solve(self, Pass::Second, &nodes, &mut scratch, &parameters);
                match second {
                    Ok(result)
                        if emergency <= 0
                            || parameters.looseness == 0
                            || result.actual_looseness == parameters.looseness =>
                    {
                        result
                    }
                    Ok(_) | Err(LineBreakError::NoFeasibleSolution) if emergency > 0 => {
                        parameters.background.stretch[0] = parameters.background.stretch[0]
                            .checked_add(emergency)
                            .ok_or_else(|| {
                                self.source_map.error(origin, "emergency stretch overflow")
                            })?;
                        parameters.final_pass = true;
                        trace
                            .solve(self, Pass::Emergency, &nodes, &mut scratch, &parameters)
                            .map_err(|error| self.source_map.error(origin, error.to_string()))?
                    }
                    Err(error) => return Err(self.source_map.error(origin, error.to_string())),
                    Ok(result) => result,
                }
            }
            Err(error) => return Err(self.source_map.error(origin, error.to_string())),
        };
        trace.report(self, origin)?;
        if let Some(delta) = result.par_fill_adjustment {
            let Some(BoxNode::Glue { spec, .. }) = nodes.last_mut() else {
                return Err(self
                    .source_map
                    .error(origin, "missing final paragraph glue"));
            };
            spec.width = spec.width.checked_add(delta).ok_or_else(|| {
                self.source_map
                    .error(origin, "paragraph fill width overflow")
            })?;
            spec.stretch = Default::default();
        }
        let breaks = &scratch.breaks;
        let count = result.lines.len();
        let statistics = &mut self.boxes.paragraphs.statistics;
        statistics.paragraphs += 1;
        statistics.lines += count;
        statistics.evaluations += result.statistics.evaluations;
        statistics.peak_active = statistics.peak_active.max(result.statistics.peak_active);
        statistics.passive_states += result.statistics.passive_states;
        statistics.total_demerits += result.total_demerits;
        let directional = self.count_value(super::parameters::TEXXET_STATE) > 0;
        let protrude = self.count_value(parameters::PDF_PROTRUDE_CHARS) > 0;
        let mut margin_work = super::boxes::MAX_NODE_WORK;
        let stack = &mut paragraph.directions;
        let mut start = 0;
        let mut nodes = nodes.into_iter();
        let mut next_post: Option<Rc<[BoxNode]>> = None;
        let mut last_line = None;
        let mut empty_fragment: Option<Rc<[BoxNode]>> = None;
        for (index, line) in result.lines.iter().enumerate() {
            let statistics = &mut self.boxes.paragraphs.statistics;
            statistics.artificial_lines += usize::from(line.artificial);
            statistics.maximum_badness = statistics.maximum_badness.max(line.badness);
            statistics.maximum_shortfall_sp = statistics
                .maximum_shortfall_sp
                .max(line.shortfall.unsigned_abs());
            statistics.last_line_demerits = line.demerits;
            let breakpoint = breaks[line.breakpoint];
            let mut content = Vec::new();
            let post = next_post.take();
            let post = post.as_deref().unwrap_or_default();
            let body_len = breakpoint.at - start;
            let (break_node, pre) = match nodes.as_slice().get(body_len) {
                Some(BoxNode::Discretionary {
                    pre, post, origin, ..
                }) => {
                    let empty = empty_fragment.get_or_insert_default();
                    let marker = BoxNode::Discretionary {
                        pre: Rc::clone(empty),
                        post: Rc::clone(empty),
                        replace: Rc::clone(empty),
                        origin: *origin,
                    };
                    next_post = Some(Rc::clone(post));
                    (Some(marker), Some(Rc::clone(pre)))
                }
                Some(node @ BoxNode::Penalty { .. }) => (Some(node.clone()), None),
                Some(BoxNode::MathBoundary {
                    after,
                    direction,
                    origin,
                    ..
                }) => (
                    Some(BoxNode::MathBoundary {
                        width: 0,
                        after: *after,
                        direction: *direction,
                        origin: *origin,
                    }),
                    None,
                ),
                _ => (None, None),
            };
            let pre = pre.as_deref().unwrap_or_default();
            content
                .try_reserve(
                    body_len + 2 + pre.len() + post.len() + usize::from(break_node.is_some()),
                )
                .map_err(|_| {
                    self.source_map
                        .error(origin, "unable to allocate paragraph line")
                })?;
            if left != Glue::default() {
                content.push(BoxNode::parameter_glue(GlueParameter::Left, left, origin));
            }
            let left_edge = content.len();
            if directional {
                stack.append_markers(self, &mut content, false, origin)?;
                // The selected break belongs to the line about to be moved.
                stack.scan(&nodes.as_slice()[..(body_len + 1).min(nodes.len())]);
            }
            content.extend_from_slice(post);
            content.extend(nodes.by_ref().take(body_len));
            // The final right kern precedes parfill glue. At ordinary
            // breaks it precedes the retained penalty or boundary.
            let right_edge = content.len() - usize::from(breakpoint.final_break && body_len != 0);
            content.extend(break_node);
            content.extend(pre.iter().cloned());
            if protrude {
                self.insert_margin_kerns(
                    &mut content,
                    left_edge..right_edge,
                    pre.last(),
                    &mut margin_work,
                    origin,
                )?;
            }
            if directional {
                stack.append_markers(self, &mut content, true, origin)?;
            }
            if let Some(next) = result.lines.get(index + 1) {
                // A forced break can occur within the discardables. Leave it for the next line.
                start = breakpoint.next.min(breaks[next.breakpoint].at);
                let skipped = start - breakpoint.at;
                if directional {
                    stack.scan(&nodes.as_slice()[1..skipped]);
                }
                nodes.nth(skipped - 1);
            }
            content.push(BoxNode::parameter_glue(GlueParameter::Right, right, origin));
            let value = self.pack_box(
                Builder {
                    mode_entry: builder.mode_entry,
                    kind: BoxKind::Horizontal,
                    paragraph: true,
                    adjusted_marks: true,
                    nodes: content,
                    word: Vec::new(),
                    word_left_boundary: true,
                    language: 0,
                    prevdepth: IGNORE_DEPTH,
                    prev_graf: 0,
                    spacefactor: 1_000,
                    body_depth: 0,
                    packing_max_depth: 0,
                },
                Packing::To(line.geometry.width),
                0,
                origin,
            )?;
            let value = Rc::new(value);
            if index + 1 == count {
                last_line = Some((Rc::clone(&value), line.geometry.indent));
            }
            self.emit_box(value, line.geometry.indent, origin)?;
            if index + 1 < count {
                let widow = if display {
                    PenaltyKind::DisplayWidow
                } else {
                    PenaltyKind::Widow
                };
                let mut penalty = self.paragraph_penalty(PenaltyKind::Interline, line.line_number)
                    + self.paragraph_penalty(PenaltyKind::Club, index + 1)
                    + self.paragraph_penalty(widow, count - index - 1);
                if breakpoint.hyphenated {
                    penalty += self.count_value(41008);
                }
                if penalty != 0 {
                    self.append_box_node(
                        BoxNode::Penalty {
                            value: penalty,
                            origin,
                        },
                        origin,
                    )?;
                }
            }
        }
        self.set_paragraph_prev_graf(previous.checked_add(count as i64).ok_or_else(|| {
            self.source_map
                .error(origin, "paragraph line count overflow")
        })?);
        scratch.solver.lines = result.lines;
        line_break::clear_buffer(&mut scratch.solver.lines);
        line_break::clear_buffer(&mut scratch.breaks);
        line_break::clear_buffer(&mut scratch.widths);
        self.boxes.paragraphs.scratch = scratch;
        Ok(last_line)
    }

    fn hyphenate_source_paragraph(
        &mut self,
        nodes: &mut Vec<BoxNode>,
        language: Language,
        origin: Origin,
        trace: &mut ParagraphTrace,
    ) -> Result<bool, CompileError> {
        let (patterns, _, exceptions) = self.hyphenation_statistics();
        if patterns == 0 && exceptions == 0 {
            return Ok(false);
        }
        let mut replacements = Vec::new();
        let mut final_length = nodes.len();
        let mut previous_end = 0;
        let mut remaining_work = MAX_RECONSTITUTION_WORK;
        let mut letters = Vec::new();
        let mut scratch = super::reconstitution::ReconstructionScratch::default();
        for word in self.source_hyphenation_words(nodes, language, &mut letters)? {
            if word.breaks == 0 {
                continue;
            }
            if word.start < previous_end || word.start >= word.end || word.end > nodes.len() {
                return Err(self
                    .source_map
                    .error(word.origin, "invalid overlapping hyphenation source ranges"));
            }
            let reconstructed = self
                .source_reconstitute_word(
                    super::reconstitution::Request {
                        font: word.font,
                        letters: &letters[word.letters.clone()],
                        breaks: word.breaks,
                        initial: word.initial,
                        left_boundary: word.left_boundary,
                        right_boundary: word.right_boundary,
                        origin: word.origin,
                        work_limit: remaining_work,
                    },
                    &mut scratch,
                    |engine, font, ch, origin| {
                        let start = final_length - (nodes.len() - word.start);
                        trace.missing_hyphen(engine, start, font, ch, origin)
                    },
                )
                .map_err(|mut error| {
                    error.notes.push(crate::TraceNote {
                        span: word.first_origin.span,
                        message: "hyphenation candidate defined here".into(),
                    });
                    error
                })?;
            remaining_work = remaining_work
                .checked_sub(reconstructed.work)
                .ok_or_else(|| {
                    self.source_map
                        .error(word.origin, "paragraph reconstruction work overflow")
                })?;
            final_length = final_length
                .checked_sub(word.end - word.start)
                .and_then(|length| length.checked_add(reconstructed.nodes.len()))
                .filter(|length| *length <= super::line_break::Limits::default().max_nodes)
                .ok_or_else(|| {
                    self.source_map
                        .error(word.origin, "hyphenated paragraph node limit exceeded")
                })?;
            replacements.try_reserve(1).map_err(|_| {
                self.source_map.error(
                    word.origin,
                    "unable to allocate paragraph reconstruction ranges",
                )
            })?;
            replacements.push((word.start, word.end, reconstructed.nodes));
            previous_end = word.end;
        }
        if replacements.is_empty() {
            return Ok(false);
        }
        let mut rebuilt = Vec::new();
        rebuilt.try_reserve_exact(final_length).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate hyphenated paragraph")
        })?;
        // All fallible work finishes before moving the original list. Each
        // retained node is moved once; rebuilding many words does not splice
        // and shift the whole paragraph once per hyphenation attempt.
        let mut original = std::mem::take(nodes).into_iter();
        let mut cursor = 0;
        for (start, end, replacement) in replacements {
            rebuilt.extend(original.by_ref().take(start - cursor));
            for _ in start..end {
                original.next();
            }
            rebuilt.extend(replacement);
            cursor = end;
        }
        rebuilt.extend(original);
        *nodes = rebuilt;
        Ok(true)
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.active.is_empty() && self.suspended.is_none() && self.statistics.paragraphs == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_forced_breaks_discard_the_following_skip_only_once() {
        let mut engine = TexEngine::new_initialization(
            r"\hsize=10pt \vsize=100pt \parfillskip=0pt plus1fil
              \noindent\vrule width10pt height1pt\penalty-10000\penalty-10000
              \hskip12pt\vrule width5pt height1pt\par\end",
        );
        engine.enable_source_typesetting().unwrap();
        assert!(engine.next().unwrap().is_none());
        let stats = engine.paragraph_statistics();
        assert_eq!(stats.lines, 3);
        let items = engine.shipped_pages()[0].display_list().unwrap();
        let positions: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                ShippedItem::Rule { x_sp, .. } => Some(*x_sp),
                _ => None,
            })
            .collect();
        assert_eq!(positions, [0, 0]);
        assert_eq!(stats.maximum_badness, 10_000);
    }

    #[test]
    fn automatic_hyphenation_respects_both_minima() {
        let mut engine = TexEngine::new_initialization(
            r"\catcode123=1 \catcode125=2 \lccode97=97 \patterns{a1a} \hyphenchar\font=45
              \lefthyphenmin=3 \righthyphenmin=3 \pretolerance=-1
              \hsize=19pt \vsize=100pt \rightskip=0pt plus1fil
              \noindent\hskip0pt aaaaaa\par\end",
        );
        let font = crate::Font::parse(crate::BUNDLED_FONT).unwrap();
        engine.configure_resident_font(&font, 10 * 65_536).unwrap();
        engine.enable_source_typesetting().unwrap();
        assert!(engine.next().unwrap().is_none());
        let items = engine.shipped_pages()[0].display_list().unwrap();
        let glyphs: String = items
            .iter()
            .filter_map(|item| match item {
                ShippedItem::Glyph { character, .. } => Some(*character),
                _ => None,
            })
            .collect();
        assert_eq!(glyphs, "aaa-aaa");
        assert_eq!(engine.paragraph_statistics().lines, 2);
    }
}
