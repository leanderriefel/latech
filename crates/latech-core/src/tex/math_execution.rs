//! Source math-mode execution. Native article Unicode math remains independent.
use super::boxes::{BoxKind, BoxNode, KernKind, TexBox};
use super::diagnostics::{ErrorRecovery, MathError};
use super::dimensions::{Glue, RegisterKind};
use super::fonts::MathFontSize;
use super::math_list::{
    MathClass, MathDelimiter, MathFenceSide, MathField, MathLimits, MathNode, MathStyle,
};
use super::page::Command as PageCommand;
use super::{
    CatCode, GroupEntry, GroupKind, Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind,
};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_DEPTH: usize = 24;
const MAX_NODES: usize = 131_072;
const FAM: u16 = 41040;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Class(MathClass),
    Fence(MathFenceSide),
    Limits(MathLimits),
    Style(MathStyle),
    Fraction { kind: FractionKind, delimited: bool },
    Mkern,
    Mskip,
    Nonscript,
    Eqno(bool),
    Choice,
    Vcenter,
    Overline,
    Underline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FractionKind {
    Above,
    Over,
    Atop,
}

#[derive(Clone, Copy)]
enum Slot {
    Nucleus,
    Superscript,
    Subscript,
}
#[derive(Clone, Copy)]
struct Target {
    index: usize,
    slot: Slot,
}

impl Target {
    fn nucleus(index: usize) -> Self {
        Self {
            index,
            slot: Slot::Nucleus,
        }
    }
}

enum MathInput {
    Character(u16),
    Active(char),
    Other,
}

struct Frame {
    mode_entry: super::list_diagnostics::ModeEntry,
    // Completed fence segments, ending at the most recent left/middle noad.
    // The active list stays separate so an infix fraction's denominator has
    // a genuinely empty tail, even when earlier fence segments are retained.
    prefix: Vec<MathNode>,
    nodes: Vec<MathNode>,
    fraction: Option<IncompleteFraction>,
    target: Option<Target>,
    choice: Option<(usize, u8)>,
    group_level: usize,
    origin: Origin,
}
struct FinishedMath {
    origin: Origin,
    list: Option<Vec<MathNode>>,
}

pub(super) struct IncompleteFraction {
    pub(super) numerator: Vec<MathNode>,
    pub(super) thickness: Option<i64>,
    pub(super) left: MathDelimiter,
    pub(super) right: MathDelimiter,
    origin: Origin,
}
#[derive(Default)]
pub(super) struct State {
    frames: Vec<Frame>,
    nodes: usize,
    display: bool,
    pub(super) display_line: Option<(Rc<TexBox>, i64)>,
    equation: Option<(Frame, bool)>,
    suspended: Vec<SavedMath>,
}

pub(super) struct Activity<'a> {
    pub(super) mode_entry: super::list_diagnostics::ModeEntry,
    pub(super) display: bool,
    pub(super) prefix: &'a [MathNode],
    pub(super) nodes: &'a [MathNode],
    pub(super) fraction: Option<&'a IncompleteFraction>,
}

impl Frame {
    fn activity(&self, display: bool) -> Activity<'_> {
        Activity {
            mode_entry: self.mode_entry,
            display,
            prefix: &self.prefix,
            nodes: &self.nodes,
            fraction: self.fraction.as_ref(),
        }
    }
}

fn math_activities<'a>(
    frames: &'a [Frame],
    display: bool,
    equation: Option<&'a (Frame, bool)>,
) -> impl Iterator<Item = Activity<'a>> {
    frames
        .iter()
        .enumerate()
        .rev()
        .map(move |(index, frame)| frame.activity(display && equation.is_none() && index == 0))
        .chain(equation.map(|(frame, _)| frame.activity(true)))
}

impl State {
    pub(super) fn clone_for_preamble(&self) -> Option<Self> {
        if !self.frames.is_empty() || self.equation.is_some() || !self.suspended.is_empty() {
            return None;
        }
        Some(Self {
            nodes: self.nodes,
            display: self.display,
            display_line: self.display_line.clone(),
            ..Self::default()
        })
    }

    pub(super) fn activities(&self) -> impl Iterator<Item = Activity<'_>> {
        math_activities(&self.frames, self.display, self.equation.as_ref())
    }

    pub(super) fn suspended_activities(
        &self,
        box_depth: usize,
        in_output: bool,
    ) -> impl Iterator<Item = Activity<'_>> {
        self.suspended
            .iter()
            .rev()
            .filter(move |saved| saved.box_depth == box_depth && saved.in_output == in_output)
            .flat_map(|saved| {
                math_activities(&saved.frames, saved.display, saved.equation.as_ref())
            })
    }
}

#[derive(Clone)]
pub(super) struct SuspendedMath(usize);

/// A suspended math nest retains its lists and node budget while its child
/// executes. The enclosing builder depth places it in the semantic nest even
/// when an output routine adds a vertical level without a box builder.
struct SavedMath {
    box_depth: usize,
    in_output: bool,
    frames: Vec<Frame>,
    nodes: usize,
    display: bool,
    display_line: Option<(Rc<TexBox>, i64)>,
    equation: Option<(Frame, bool)>,
}

impl TexEngine<'_> {
    pub(super) fn in_source_math(&self) -> bool {
        !self.math.frames.is_empty()
    }

    pub(super) fn in_outer_display_math(&self) -> bool {
        self.math.display && self.math.equation.is_none() && self.math.frames.len() == 1
    }

    pub(super) fn recover_display_alignment_group(
        &mut self,
        token: TexToken,
    ) -> Result<bool, CompileError> {
        if !self.in_outer_display_math()
            || self
                .groups
                .last()
                .is_none_or(|group| group.kind != GroupKind::Explicit)
        {
            return Ok(false);
        }
        self.recover_group_close(token, Some(GroupKind::MathShift))
    }

    pub(super) fn suspend_alignment_display(
        &mut self,
        origin: Origin,
    ) -> Result<SuspendedMath, CompileError> {
        let invalid = || {
            self.source_map.error(
                origin,
                "halign requires an otherwise empty outer display math list",
            )
        };
        if !self.in_outer_display_math() {
            return Err(invalid());
        }
        let frame = &self.math.frames[0];
        if frame.group_level != self.group_depth() {
            return Err(invalid());
        }
        if !frame.prefix.is_empty() || !frame.nodes.is_empty() || frame.fraction.is_some() {
            let recovery = self.runtime.active_error_recovery().ok_or_else(invalid)?;
            self.report_math_error(MathError::ImproperDisplayAlignment, recovery, origin)?;
            let frame = &mut self.math.frames[0];
            frame.prefix.clear();
            frame.nodes.clear();
            frame.fraction = None;
        }
        Ok(self.suspend_source_math().expect("outer display math"))
    }

    pub(super) fn finish_alignment_display_math(
        &mut self,
        nodes: Vec<BoxNode>,
        previous_depth: i64,
        tail: Option<usize>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.math
            .frames
            .pop()
            .expect("alignment display math frame");
        self.math.display = false;
        self.math.display_line = None;
        self.append_display_alignment(nodes, previous_depth, tail, origin)?;
        self.end_group(GroupKind::MathShift, origin)?;
        self.resume_display_paragraph(origin)
    }

    pub(super) fn suspend_source_math(&mut self) -> Option<SuspendedMath> {
        self.in_source_math().then(|| {
            let index = self.math.suspended.len();
            self.math.suspended.push(SavedMath {
                box_depth: self.boxes.active.len(),
                in_output: self.page.output_active,
                frames: std::mem::take(&mut self.math.frames),
                nodes: std::mem::take(&mut self.math.nodes),
                display: std::mem::take(&mut self.math.display),
                display_line: self.math.display_line.take(),
                equation: self.math.equation.take(),
            });
            SuspendedMath(index)
        })
    }

    pub(super) fn restore_source_math(&mut self, suspended: Option<SuspendedMath>) {
        if let Some(SuspendedMath(index)) = suspended {
            // A failed child reader can leave additional nests to unwind.
            let saved = self
                .math
                .suspended
                .drain(index..)
                .next()
                .expect("suspended math nest");
            self.math.frames = saved.frames;
            self.math.nodes = saved.nodes;
            self.math.display = saved.display;
            self.math.display_line = saved.display_line;
            self.math.equation = saved.equation;
        }
    }

    pub(super) fn append_source_math_box(
        &mut self,
        value: Rc<TexBox>,
        shift: i64,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.push_math_node(
            MathNode::Noad {
                class: MathClass::Ord,
                limits: MathLimits::Normal,
                nucleus: MathField::Box { value, shift },
                superscript: MathField::Empty,
                subscript: MathField::Empty,
                origin,
            },
            origin,
        )
    }

    pub(super) fn register_math_primitives(&mut self) {
        for (name, command) in [
            ("mathchoice", Command::Choice),
            ("vcenter", Command::Vcenter),
            ("overline", Command::Overline),
            ("underline", Command::Underline),
            ("eqno", Command::Eqno(false)),
            ("leqno", Command::Eqno(true)),
            ("left", Command::Fence(MathFenceSide::Left)),
            ("middle", Command::Fence(MathFenceSide::Middle)),
            ("right", Command::Fence(MathFenceSide::Right)),
            ("mathord", Command::Class(MathClass::Ord)),
            ("mathop", Command::Class(MathClass::Op)),
            ("mathbin", Command::Class(MathClass::Bin)),
            ("mathrel", Command::Class(MathClass::Rel)),
            ("mathopen", Command::Class(MathClass::Open)),
            ("mathclose", Command::Class(MathClass::Close)),
            ("mathpunct", Command::Class(MathClass::Punct)),
            ("mathinner", Command::Class(MathClass::Inner)),
            ("displaylimits", Command::Limits(MathLimits::Normal)),
            ("limits", Command::Limits(MathLimits::Limits)),
            ("nolimits", Command::Limits(MathLimits::NoLimits)),
            ("displaystyle", Command::Style(MathStyle::DISPLAY)),
            ("textstyle", Command::Style(MathStyle::TEXT)),
            ("scriptstyle", Command::Style(MathStyle::SCRIPT)),
            (
                "scriptscriptstyle",
                Command::Style(MathStyle::SCRIPT_SCRIPT),
            ),
            ("mkern", Command::Mkern),
            ("mskip", Command::Mskip),
            ("nonscript", Command::Nonscript),
            (
                "above",
                Command::Fraction {
                    kind: FractionKind::Above,
                    delimited: false,
                },
            ),
            (
                "over",
                Command::Fraction {
                    kind: FractionKind::Over,
                    delimited: false,
                },
            ),
            (
                "atop",
                Command::Fraction {
                    kind: FractionKind::Atop,
                    delimited: false,
                },
            ),
            (
                "abovewithdelims",
                Command::Fraction {
                    kind: FractionKind::Above,
                    delimited: true,
                },
            ),
            (
                "overwithdelims",
                Command::Fraction {
                    kind: FractionKind::Over,
                    delimited: true,
                },
            ),
            (
                "atopwithdelims",
                Command::Fraction {
                    kind: FractionKind::Atop,
                    delimited: true,
                },
            ),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Math(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    /// This hook runs before ordinary horizontal-list execution. Assignment
    /// primitives still use the existing executor and its actual group saves.
    pub(super) fn prepare_source_math_token(
        &mut self,
        token: TexToken,
        frozen: bool,
    ) -> Result<bool, CompileError> {
        use super::boxes::Command as BoxCommand;
        use super::characters::Command as CharacterCommand;

        if !self.in_source_math() {
            if let Some(recovery) = self.runtime.active_error_recovery() {
                let primitive = (!frozen)
                    .then(|| self.primitive_meaning(token.kind))
                    .flatten();
                if matches!(primitive, Some(Primitive::Math(Command::Eqno(_)))) {
                    self.box_execution_boundary(token.origin)?;
                    self.report_illegal_mode(token, recovery)?;
                    return Ok(true);
                }
                // Outside source typesetting, tokens belong to the caller
                // (e.g. expansion or article math), not to a TeX paragraph.
                if (self.typesets_paragraphs_here() || self.in_box_builder())
                    && (matches!(
                        token.kind,
                        TexTokenKind::Character(_, CatCode::Superscript | CatCode::Subscript)
                    ) || matches!(
                        primitive,
                        Some(
                            Primitive::Math(_)
                                | Primitive::Character(
                                    CharacterCommand::Mathchar
                                        | CharacterCommand::Mathaccent
                                        | CharacterCommand::Delimiter
                                        | CharacterCommand::Radical
                                )
                        )
                    ) || self.math_character_meaning(token.kind).is_some())
                {
                    return self.insert_math_shift(token, recovery);
                }
            }
            if matches!(token.kind, TexTokenKind::Character(_, CatCode::MathShift))
                && self
                    .boxes
                    .active
                    .last()
                    .is_some_and(|builder| builder.kind == BoxKind::Horizontal)
            {
                self.start_source_math(token.origin)?;
                return Ok(true);
            }
            return Ok(false);
        }
        match token.kind {
            TexTokenKind::Space => return Ok(true),
            TexTokenKind::Character(_, CatCode::BeginGroup) => {
                let index = self.blank_math_noad(MathClass::Ord, token.origin)?;
                self.start_math_field_group(Target::nucleus(index), token.origin)?;
                return Ok(true);
            }
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                self.finish_math_field_group(token.origin)?;
                return Ok(true);
            }
            TexTokenKind::Character(_, CatCode::MathShift) => {
                if !self.recover_group_close(token, Some(GroupKind::MathShift))? {
                    self.finish_source_math(token.origin)?;
                }
                return Ok(true);
            }
            TexTokenKind::Character(_, CatCode::Superscript) => {
                self.start_math_script(Slot::Superscript, token.origin)?;
                return Ok(true);
            }
            TexTokenKind::Character(_, CatCode::Subscript) => {
                self.start_math_script(Slot::Subscript, token.origin)?;
                return Ok(true);
            }
            _ => {}
        }
        match self.math_input(token)? {
            MathInput::Character(code) => {
                let class = match (code >> 12).min(7) {
                    0 | 7 => MathClass::Ord,
                    1 => MathClass::Op,
                    2 => MathClass::Bin,
                    3 => MathClass::Rel,
                    4 => MathClass::Open,
                    5 => MathClass::Close,
                    6 => MathClass::Punct,
                    _ => unreachable!(),
                };
                let index = self.blank_math_noad(class, token.origin)?;
                self.set_math_character(Target::nucleus(index), code, token.origin);
                return Ok(true);
            }
            MathInput::Active(character) => {
                self.activate_math_character(character, token.origin)?;
                return Ok(true);
            }
            MathInput::Other => {}
        }
        if frozen
            && matches!(
                token.kind,
                TexTokenKind::Control(_) | TexTokenKind::Active(_)
            )
        {
            return Err(self.source_map.error(
                token.origin,
                "unexecuted frozen control sequence in source math",
            ));
        }
        let primitive = self.primitive_meaning(token.kind);
        if matches!(
            primitive,
            Some(Primitive::Box(
                BoxCommand::Par | BoxCommand::Begin(_) | BoxCommand::End(_)
            ))
        ) || primitive.is_some_and(Primitive::requires_vertical_mode)
        {
            let recovery = self
                .runtime
                .active_error_recovery()
                .ok_or_else(|| self.source_map.error(token.origin, "Missing $ inserted"))?;
            return self.insert_math_shift(token, recovery);
        }
        match primitive {
            Some(Primitive::Endgroup) => self.recover_group_close(token, Some(GroupKind::Explicit)),
            Some(Primitive::ExplicitSpace) => {
                // WEB mmode+ex_space uses current-font/spaceskip normal
                // interword glue, without mu scaling or spacefactor changes.
                let space = self.box_space_node(1_000, token.origin)?;
                self.append_source_math_passthrough(space, token.origin)?;
                Ok(true)
            }
            Some(Primitive::Insertion(command)) => {
                self.execute_insertion(command, token.origin)?;
                Ok(true)
            }
            Some(Primitive::Character(
                command @ (super::characters::Command::Accent
                | super::characters::Command::Mathaccent),
            )) => {
                if command == super::characters::Command::Accent {
                    let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                        self.source_map.error(
                            token.origin,
                            "Please use \\mathaccent for accents in math mode",
                        )
                    })?;
                    self.report_math_error(MathError::TextAccent, recovery, token.origin)?;
                }
                self.start_math_accent(token.origin)?;
                Ok(true)
            }
            Some(Primitive::Character(super::characters::Command::Radical)) => {
                self.start_math_radical(token.origin)?;
                Ok(true)
            }
            Some(Primitive::Math(command)) => {
                if matches!(
                    command,
                    Command::Fence(MathFenceSide::Right | MathFenceSide::Middle)
                ) && self.recover_group_close(token, Some(GroupKind::MathLeft))?
                {
                    return Ok(true);
                }
                self.execute_math_command(command, token.origin)?;
                Ok(true)
            }
            Some(Primitive::Box(BoxCommand::Indent)) => {
                self.append_paragraph_indent(token.origin)?;
                Ok(true)
            }
            Some(Primitive::Box(BoxCommand::Noindent)) => Ok(true),
            Some(Primitive::Box(BoxCommand::Moveleft | BoxCommand::Moveright)) => {
                let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                    self.source_map.error(
                        token.origin,
                        "horizontal box shifts are unavailable in math mode",
                    )
                })?;
                self.report_illegal_mode(token, recovery)?;
                Ok(true)
            }
            Some(Primitive::Box(BoxCommand::Setlanguage)) => {
                let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                    self.source_map
                        .error(token.origin, "setlanguage is unavailable in math mode")
                })?;
                self.report_illegal_mode(token, recovery)?;
                Ok(true)
            }
            Some(Primitive::Box(BoxCommand::Noboundary)) => Ok(true),
            Some(Primitive::Box(super::boxes::Command::ItalicCorrection)) => {
                self.append_source_math_passthrough(
                    BoxNode::Kern {
                        width: 0,
                        kind: KernKind::Normal,
                        origin: token.origin,
                    },
                    token.origin,
                )?;
                Ok(true)
            }
            Some(Primitive::Box(command @ super::boxes::Command::Vrule)) => {
                let rule = self.scan_rule(command, token.origin)?;
                self.append_source_math_passthrough(rule, token.origin)?;
                Ok(true)
            }
            Some(Primitive::Box(super::boxes::Command::Kern)) => {
                let width = self.read_dimension(token.origin)?;
                self.push_math_node(
                    MathNode::Kern {
                        width,
                        mu: false,
                        origin: token.origin,
                    },
                    token.origin,
                )?;
                Ok(true)
            }
            Some(Primitive::Box(
                command @ (super::boxes::Command::Hskip
                | super::boxes::Command::Hfil
                | super::boxes::Command::Hfill
                | super::boxes::Command::Hss
                | super::boxes::Command::Hfilneg),
            )) => {
                let spec = match command.fixed_glue() {
                    Some(spec) => spec,
                    None => self.read_measurement(RegisterKind::Skip, token.origin)?,
                };
                self.push_math_node(
                    MathNode::Glue {
                        spec,
                        mu: false,
                        origin: token.origin,
                    },
                    token.origin,
                )?;
                Ok(true)
            }
            Some(Primitive::Box(command)) if command.assignment() => Ok(false),
            Some(Primitive::Box(
                super::boxes::Command::Hbox
                | super::boxes::Command::Vbox
                | super::boxes::Command::Vtop
                | super::boxes::Command::Vsplit
                | super::boxes::Command::Box
                | super::boxes::Command::Copy
                | super::boxes::Command::Lastbox
                | super::boxes::Command::Raise
                | super::boxes::Command::Lower
                | super::boxes::Command::Discretionary
                | super::boxes::Command::DiscretionaryHyphen
                | super::boxes::Command::Penalty
                | super::boxes::Command::Unhbox
                | super::boxes::Command::Unhcopy
                | super::boxes::Command::Leaders
                | super::boxes::Command::Cleaders
                | super::boxes::Command::Xleaders,
            )) => Ok(false),
            Some(Primitive::Box(_)) => Err(self.source_map.error(
                token.origin,
                "this box operation in a TeX math list is not yet implemented",
            )),
            Some(Primitive::Page(command)) if command.assignment() => Ok(false),
            Some(Primitive::Page(PageCommand::Special)) => {
                self.execute_special(token.origin)?;
                Ok(true)
            }
            Some(Primitive::Page(PageCommand::Shipout)) => {
                self.box_execution_boundary(token.origin)?;
                self.execute_page(PageCommand::Shipout, token.origin)?;
                Ok(true)
            }
            Some(Primitive::Page(
                command @ (PageCommand::Unskip | PageCommand::Unkern | PageCommand::Unpenalty),
            )) => {
                let nodes = &mut self.math.frames.last_mut().expect("math frame").nodes;
                let remove = match nodes.last() {
                    Some(MathNode::Glue { .. }) => command == PageCommand::Unskip,
                    Some(MathNode::Kern { .. }) => command == PageCommand::Unkern,
                    Some(MathNode::Passthrough(node, _)) => command.removes(node),
                    _ => false,
                };
                if remove {
                    nodes.pop();
                }
                Ok(true)
            }
            Some(Primitive::Page(_)) => Err(self.source_map.error(
                token.origin,
                "this page/list operation in a TeX math list is not yet implemented",
            )),
            Some(Primitive::Runtime(command)) if command.last_item_query() => {
                let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                    self.source_map.error(
                        token.origin,
                        "read-only runtime quantity is unavailable in math mode",
                    )
                })?;
                self.report_illegal_mode(token, recovery)?;
                Ok(true)
            }
            Some(Primitive::Runtime(command)) if command.executable_in_math() => Ok(false),
            Some(Primitive::Latex(_) | Primitive::Runtime(_)) => Err(self.source_map.error(
                token.origin,
                "this document operation is unavailable inside an unfinished TeX math list",
            )),
            Some(Primitive::Stream(
                super::streams::Command::Openout
                | super::streams::Command::Closeout
                | super::streams::Command::Write,
            )) => Ok(false),
            // Character and register assignments, definitions, and callbacks
            // execute normally. Unknown nonexpandable controls fail explicitly.
            None if matches!(
                token.kind,
                TexTokenKind::Control(_) | TexTokenKind::Active(_)
            ) && self.font_meaning(token.kind).is_none()
                && self.count_meaning(token.kind).is_none()
                && self.tok_meaning(token.kind).is_none()
                && self.measurement_meaning(token.kind).is_none() =>
            {
                Err(self.source_map.error(
                    token.origin,
                    "undefined or unsupported control sequence in TeX math",
                ))
            }
            _ => Ok(false),
        }
    }

    fn start_source_math(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.flush_box_word(origin)?;
        // WEB deliberately uses get_token: expanding here would evaluate
        // ifmmode and macros before the math nest and everymath exist.
        let next = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "unclosed source math formula")
        })?;
        let outer = self
            .boxes
            .active
            .last()
            .is_some_and(|builder| builder.paragraph);
        let next_meaning = match next.kind {
            TexTokenKind::Control(id) => self.bindings.get(&Key::Control(id)),
            TexTokenKind::Active(c) => self.bindings.get(&Key::Active(c)),
            _ => None,
        };
        if outer
            && (matches!(next.kind, TexTokenKind::Character(_, CatCode::MathShift))
                || matches!(
                    next_meaning,
                    Some(Meaning::Token(TexTokenKind::Character(
                        _,
                        CatCode::MathShift
                    )))
                ))
        {
            let previous = self.interrupt_source_paragraph(origin)?;
            self.begin_math_shift(GroupEntry::DisplayMath, origin)?;
            self.math.display = true;
            self.initialize_display_dimensions(previous, origin)?;
            self.replay_token_hook(45005, origin)?;
            self.request_page_build();
            return Ok(());
        }
        self.begin_math_shift(GroupEntry::InlineMath, origin)?;
        self.unread(next);
        self.replay_token_hook(45004, origin)
    }

    fn begin_math_shift(&mut self, entry: GroupEntry, origin: Origin) -> Result<(), CompileError> {
        self.begin_group(entry, origin)?;
        self.set_count_value(FAM, -1, false, origin)?;
        if self.math.equation.is_none() {
            self.math.nodes = 0;
        }
        self.math.frames.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate math nest")
        })?;
        self.math.frames.push(Frame {
            mode_entry: self.current_mode_entry(),
            prefix: Vec::new(),
            nodes: Vec::new(),
            fraction: None,
            target: None,
            choice: None,
            group_level: self.group_depth(),
            origin,
        });
        Ok(())
    }

    fn finish_source_math(&mut self, origin: Origin) -> Result<(), CompileError> {
        let frame = self.math.frames.last().expect("math frame");
        if self.math.frames.len() != 1 || self.group_depth() != frame.group_level {
            return Err(self.source_map.error(
                origin,
                "unfinished field or group before closing math shift",
            ));
        }
        let formula = self.finish_math_frame(origin)?;
        if self.math.display {
            return self.finish_display_math(formula, origin);
        }
        let surround = self.measurement_value(RegisterKind::Dimen, 42001).width;
        let penalties = self
            .boxes
            .active
            .last()
            .is_some_and(|builder| builder.paragraph);
        let math_origin = formula.origin;
        let nodes = self.source_math_list(
            formula.list.unwrap_or_default(),
            MathStyle::TEXT,
            penalties,
            origin,
        )?;
        self.append_box_node_raw(
            BoxNode::MathBoundary {
                width: surround,
                after: false,
                direction: None,
                origin: math_origin,
            },
            math_origin,
        )?;
        for node in nodes {
            self.append_box_node_raw(node, origin)?;
        }
        self.append_box_node_raw(
            BoxNode::MathBoundary {
                width: surround,
                after: true,
                direction: None,
                origin,
            },
            origin,
        )?;
        self.boxes
            .active
            .last_mut()
            .expect("enclosing horizontal list")
            .spacefactor = 1000;
        // The outer math-group assignments remain live through conversion and
        // creation of both mathsurround nodes (unlike brace subformulas).
        self.end_group(GroupKind::MathShift, origin)?;
        Ok(())
    }

    fn finish_math_frame(&mut self, origin: Origin) -> Result<FinishedMath, CompileError> {
        let has_fonts = self.math_fonts_available(origin)?;
        let frame = self.math.frames.pop().expect("math frame");
        let origin = frame.origin;
        let list = if has_fonts {
            Some(self.complete_math_frame(frame)?)
        } else {
            None
        };
        Ok(FinishedMath { origin, list })
    }

    fn math_fonts_available(&mut self, origin: Origin) -> Result<bool, CompileError> {
        for (family, required, error) in [
            (2, 22, MathError::SymbolFonts),
            (3, 13, MathError::ExtensionFonts),
        ] {
            for size in [
                MathFontSize::Text,
                MathFontSize::Script,
                MathFontSize::ScriptScript,
            ] {
                let font = self.source_math_family_font(family, size);
                if self.source_font_parameter_count(font) < required {
                    let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            format!("math family {family} in {size:?} size requires at least {required} font dimensions"),
                        )
                    })?;
                    self.report_math_error(error, recovery, origin)?;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn start_equation_number(&mut self, left: bool, origin: Origin) -> Result<(), CompileError> {
        if !self.in_outer_display_math()
            || self
                .groups
                .last()
                .is_none_or(|group| group.kind != GroupKind::MathShift)
        {
            return Err(self.source_map.error(
                origin,
                "equation number requires the outer display math list",
            ));
        }
        let frame = self.math.frames.pop().expect("display frame");
        self.math.equation = Some((frame, left));
        self.begin_math_shift(GroupEntry::Equation { left }, origin)?;
        self.replay_token_hook(45004, origin)
    }

    fn finish_display_math(
        &mut self,
        mut formula: FinishedMath,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let number = if let Some((outer, left)) = self.math.equation.take() {
            // fin_mlist restores the positive outer math nest before get_x_token,
            // but the equation-number group's assignments remain in force.
            self.math.frames.push(outer);
            self.require_second_display_shift(origin)?;
            let nodes = self.source_math_list(
                formula.list.unwrap_or_default(),
                MathStyle::TEXT,
                false,
                origin,
            )?;
            let mut value =
                self.pack_horizontal_nodes(nodes, super::boxes::Packing::Natural, origin)?;
            Rc::make_mut(&mut value).mark_display();
            self.end_group(GroupKind::MathShift, origin)?;
            formula = self.finish_math_frame(origin)?;
            Some((value, left))
        } else {
            self.require_second_display_shift(origin)?;
            None
        };
        self.math.display = false;
        let nodes = formula
            .list
            .map(|list| self.source_math_list(list, MathStyle::DISPLAY, false, origin))
            .transpose()?;
        self.append_display_formula(nodes, number, formula.origin)?;
        self.end_group(GroupKind::MathShift, origin)?;
        self.resume_display_paragraph(origin)
    }

    pub(super) fn require_second_display_shift(
        &mut self,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let (token, _) = self.next_expanded_token()?.ok_or_else(|| {
            self.source_map
                .error(origin, "display math must end with two math shifts")
        })?;
        if !self.raw_noexpand
            && matches!(token.kind, TexTokenKind::Character(_, CatCode::MathShift))
        {
            return Ok(());
        }
        if let Some(recovery) = self.runtime.active_error_recovery() {
            self.unread(token);
            self.diagnostic_frame = None;
            return self.report_math_error(MathError::MissingDisplayShift, recovery, token.origin);
        }
        Err(self
            .source_map
            .error(token.origin, "display math must end with two math shifts"))
    }

    fn blank_math_noad(&mut self, class: MathClass, origin: Origin) -> Result<usize, CompileError> {
        let index = self.math.frames.last().expect("math frame").nodes.len();
        self.push_math_node(
            MathNode::Noad {
                class,
                limits: MathLimits::Normal,
                nucleus: MathField::Empty,
                superscript: MathField::Empty,
                subscript: MathField::Empty,
                origin,
            },
            origin,
        )?;
        Ok(index)
    }
    pub(super) fn append_source_math_passthrough(
        &mut self,
        node: BoxNode,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.push_math_node(MathNode::Passthrough(node, origin), origin)
    }

    fn push_math_node(&mut self, node: MathNode, origin: Origin) -> Result<(), CompileError> {
        if self.math.nodes >= MAX_NODES {
            return Err(self
                .source_map
                .error(origin, "source math-list node limit exceeded"));
        }
        let nodes = &mut self.math.frames.last_mut().expect("math frame").nodes;
        nodes.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate source math list")
        })?;
        nodes.push(node);
        self.math.nodes += 1;
        Ok(())
    }
    fn math_field_mut(&mut self, target: Target) -> &mut MathField {
        match &mut self.math.frames.last_mut().expect("math frame").nodes[target.index] {
            MathNode::Noad {
                nucleus,
                superscript,
                subscript,
                ..
            }
            | MathNode::Radical {
                nucleus,
                superscript,
                subscript,
                ..
            }
            | MathNode::Accent {
                nucleus,
                superscript,
                subscript,
                ..
            }
            | MathNode::Overline {
                nucleus,
                superscript,
                subscript,
                ..
            }
            | MathNode::Underline {
                nucleus,
                superscript,
                subscript,
                ..
            } => match target.slot {
                Slot::Nucleus => nucleus,
                Slot::Superscript => superscript,
                Slot::Subscript => subscript,
            },
            MathNode::Vcenter {
                superscript,
                subscript,
                ..
            } => match target.slot {
                Slot::Superscript => superscript,
                Slot::Subscript => subscript,
                Slot::Nucleus => unreachable!("vcenter nucleus is its completed vertical box"),
            },
            _ => unreachable!("math field target"),
        }
    }
    fn math_input(&mut self, token: TexToken) -> Result<MathInput, CompileError> {
        if let Some(code) = self.math_character_meaning(token.kind) {
            return Ok(MathInput::Character(code));
        }
        let character = match token.kind {
            TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => c,
            _ => match self.primitive_meaning(token.kind) {
                Some(Primitive::Extra(super::primitives::Command::Char)) => {
                    let value = self.read_integer(token.origin)?;
                    self.extra_character(value, token.origin)?
                }
                Some(Primitive::Character(super::characters::Command::Mathchar)) => {
                    return self
                        .read_math_character(token.origin)
                        .map(MathInput::Character);
                }
                Some(Primitive::Character(super::characters::Command::Delimiter)) => {
                    let code = self.read_math_delimiter_code(token.origin)?;
                    return Ok(MathInput::Character((code >> 12) as u16));
                }
                _ => match self.character_code(token.kind) {
                    Some(code) => char::from_u32(code).expect("validated character code"),
                    None => return Ok(MathInput::Other),
                },
            },
        };
        match self.character_mathcode(character) {
            Some(0x8000) => Ok(MathInput::Active(character)),
            Some(code) => Ok(MathInput::Character(code)),
            None => Err(self.source_map.error(
                token.origin,
                "source math characters require classic byte math codes",
            )),
        }
    }

    fn activate_math_character(
        &mut self,
        character: char,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.push_replay(
            vec![TexToken {
                kind: TexTokenKind::Active(character),
                origin,
            }],
            false,
            origin,
        )
    }

    fn set_math_character(&mut self, target: Target, code: u16, origin: Origin) {
        let variable = code >= 0x7000;
        let fam = self.count_value(FAM);
        let family = if variable && (0..16).contains(&fam) {
            fam as u8
        } else {
            ((code >> 8) & 15) as u8
        };
        *self.math_field_mut(target) = MathField::Character {
            family,
            character: code as u8,
            origin,
        };
    }

    fn scan_math_field(&mut self, target: Target, origin: Origin) -> Result<(), CompileError> {
        loop {
            let token = self
                .next_nonspace_nonrelax()?
                .ok_or_else(|| self.source_map.error(origin, "missing math field"))?;
            match self.math_input(token)? {
                MathInput::Character(code) => {
                    self.set_math_character(target, code, token.origin);
                    return Ok(());
                }
                MathInput::Active(character) => {
                    self.activate_math_character(character, token.origin)?
                }
                MathInput::Other => {
                    self.require_left_brace(
                        token,
                        "math field requires a character or braced subformula",
                    )?;
                    return self.start_math_field_group(target, token.origin);
                }
            }
        }
    }

    fn start_math_script(&mut self, slot: Slot, origin: Origin) -> Result<(), CompileError> {
        let index = match self.math.frames.last().expect("math frame").nodes.last() {
            Some(
                MathNode::Noad { .. }
                | MathNode::Radical { .. }
                | MathNode::Accent { .. }
                | MathNode::Overline { .. }
                | MathNode::Underline { .. }
                | MathNode::Vcenter { .. },
            ) => self.math.frames.last().expect("math frame").nodes.len() - 1,
            _ => self.blank_math_noad(MathClass::Ord, origin)?,
        };
        let mut target = Target { index, slot };
        if !matches!(self.math_field_mut(target), MathField::Empty) {
            let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                self.source_map
                    .error(origin, "double math superscript or subscript")
            })?;
            target.index = self.blank_math_noad(MathClass::Ord, origin)?;
            let error = match slot {
                Slot::Superscript => MathError::DoubleSuperscript,
                Slot::Subscript => MathError::DoubleSubscript,
                Slot::Nucleus => unreachable!("script slot"),
            };
            self.report_math_error(error, recovery, origin)?;
        }
        self.scan_math_field(target, origin)
    }

    pub(super) fn scan_math_construction_brace(
        &mut self,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let token = self.next_nonspace_nonrelax()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing math construction opening brace")
        })?;
        self.require_left_brace(token, "math construction body requires an opening brace")
    }

    fn start_math_choice(&mut self, origin: Origin) -> Result<(), CompileError> {
        let index = self.math.frames.last().expect("math frame").nodes.len();
        self.push_math_node(
            MathNode::Choice {
                branches: std::array::from_fn(|_| Vec::new()),
                origin,
            },
            origin,
        )?;
        self.start_math_choice_branch(index, 0, origin)
    }

    fn start_math_choice_branch(
        &mut self,
        index: usize,
        branch: u8,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.math.frames.len() >= MAX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "source math group depth limit exceeded"));
        }
        self.math.frames.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate math choice group")
        })?;
        // WEB push_math precedes scan_left_brace: expandable opening tokens
        // observe group 13 and its independent internal math nest.
        self.begin_group(GroupEntry::MathChoice(branch), origin)?;
        self.math.frames.push(Frame {
            mode_entry: self.current_mode_entry(),
            prefix: Vec::new(),
            nodes: Vec::new(),
            fraction: None,
            target: None,
            choice: Some((index, branch)),
            group_level: self.group_depth(),
            origin,
        });
        self.scan_math_construction_brace(origin)
    }

    fn finish_math_choice_branch(&mut self, origin: Origin) -> Result<(), CompileError> {
        let (index, branch) = self
            .math
            .frames
            .last()
            .expect("math frame")
            .choice
            .expect("math choice target");
        self.end_group(GroupKind::MathChoice, origin)?;
        let frame = self.math.frames.pop().expect("completed math choice frame");
        let list = self.complete_math_frame(frame)?;
        let MathNode::Choice {
            branches,
            origin: choice_origin,
        } = &mut self
            .math
            .frames
            .last_mut()
            .expect("enclosing math frame")
            .nodes[index]
        else {
            unreachable!("math choice parent node");
        };
        branches[usize::from(branch)] = list;
        let choice_origin = *choice_origin;
        if branch < 3 {
            self.start_math_choice_branch(index, branch + 1, choice_origin)?;
        }
        Ok(())
    }

    fn start_math_field_group(
        &mut self,
        target: Target,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.math.frames.len() >= MAX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "source math group depth limit exceeded"));
        }
        self.math.frames.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate math group")
        })?;
        self.begin_group(GroupEntry::MathGroup, origin)?;
        self.math.frames.push(Frame {
            mode_entry: self.current_mode_entry(),
            prefix: Vec::new(),
            nodes: Vec::new(),
            fraction: None,
            target: Some(target),
            choice: None,
            group_level: self.group_depth(),
            origin,
        });
        Ok(())
    }

    /// Re-enter the normal math shift path so everypar, everymath and
    /// aftergroup can run (and even redefine the backed-up control).
    pub(super) fn insert_math_shift(
        &mut self,
        token: TexToken,
        recovery: ErrorRecovery,
    ) -> Result<bool, CompileError> {
        self.insert_math_recovery(
            token,
            TexTokenKind::Character('$', CatCode::MathShift),
            MathError::MissingMathShift,
            recovery,
        )?;
        Ok(true)
    }

    fn insert_math_recovery(
        &mut self,
        token: TexToken,
        insert: TexTokenKind,
        error: MathError,
        recovery: ErrorRecovery,
    ) -> Result<(), CompileError> {
        let origin = token.origin;
        let backed = self.alignment_back_token(token);
        self.push_backed_token(backed)?;
        let mut inserted = vec![TexToken {
            kind: insert,
            origin,
        }];
        if matches!(error, MathError::MissingRight) {
            inserted.push(TexToken {
                kind: TexTokenKind::Character('.', CatCode::Other),
                origin,
            });
        }
        self.push_replay(inserted, false, origin)?;
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        self.report_math_error(error, recovery, origin)
    }

    /// TeX's off_save backs up the *original* token. Unsave and aftergroup
    /// can change its meaning before it is read again.
    pub(super) fn recover_group_close(
        &mut self,
        token: TexToken,
        expected: Option<GroupKind>,
    ) -> Result<bool, CompileError> {
        let Some(group) = self.groups.last().map(|g| g.kind) else {
            return Ok(false);
        };
        if Some(group) == expected {
            return Ok(false);
        }
        let Some(recovery) = self.runtime.active_error_recovery() else {
            return Ok(false);
        };
        let origin = token.origin;
        let (error, insert) = match group {
            GroupKind::Brace | GroupKind::MathGroup | GroupKind::MathChoice => (
                MathError::MissingRightBrace,
                TexTokenKind::Character('}', CatCode::EndGroup),
            ),
            GroupKind::MathLeft => (
                MathError::MissingRight,
                TexTokenKind::Control(self.intern("right")),
            ),
            GroupKind::Explicit => (
                MathError::MissingEndGroup,
                TexTokenKind::Control(self.intern("endgroup")),
            ),
            GroupKind::MathShift if expected == Some(GroupKind::Explicit) => (
                MathError::MissingGroupShift,
                TexTokenKind::Character('$', CatCode::MathShift),
            ),
            // An unmatched right delimiter at the outer shift must still
            // scan its operand, then report an extra delimiter.
            _ => return Ok(false),
        };
        self.insert_math_recovery(token, insert, error, recovery)?;
        // These control sequences are frozen in TeX. Execute the primitive
        // even if its public name was redefined. The dot still uses delcode.
        if let TexTokenKind::Control(id) = insert {
            self.next_raw()?;
            if self.command_trace >= super::TraceLevel::Execution {
                self.report_command(format!("{}{}", self.escape_prefix(), self.name(id)), origin)?;
            }
        }
        match group {
            GroupKind::MathLeft => {
                self.execute_math_fence(MathFenceSide::Right, origin)?;
            }
            GroupKind::Explicit => {
                self.execute_primitive(
                    Primitive::Endgroup,
                    TexToken {
                        kind: insert,
                        origin,
                    },
                    false,
                )?;
            }
            _ => {}
        }
        Ok(true)
    }

    fn finish_math_field_group(&mut self, origin: Origin) -> Result<(), CompileError> {
        let frame = self.math.frames.last().expect("math frame");
        let mismatch = || {
            self.source_map
                .error(origin, "mismatched or unfinished math group")
        };
        if self.group_depth() != frame.group_level {
            return Err(mismatch());
        }
        let fence = self
            .groups
            .last()
            .is_some_and(|g| g.kind == GroupKind::MathLeft);
        if fence || self.math.frames.len() == 1 {
            let recovery = self.runtime.active_error_recovery().ok_or_else(mismatch)?;
            self.report_math_error(MathError::ExtraRightBrace { fence }, recovery, origin)?;
            self.alignment_increment_brace_depth();
            return Ok(());
        }
        if frame.choice.is_some() {
            return self.finish_math_choice_branch(origin);
        }
        self.end_group(GroupKind::MathGroup, origin)?;
        let frame = self.math.frames.pop().expect("math frame");
        let target = frame.target.expect("math group target");
        let mut nodes = self.complete_math_frame(frame)?;
        // TeX also replaces a scriptless Ord wrapper whose nucleus is a lone
        // accent. The accent remains the tail so later scripts attach to it
        // and participate in make_math_accent's character-script transfer.
        if nodes.len() == 1
            && matches!(nodes[0], MathNode::Accent { .. })
            && matches!(target.slot, Slot::Nucleus)
        {
            let parent = self.math.frames.last_mut().expect("parent math frame");
            if target.index + 1 == parent.nodes.len()
                && matches!(
                    parent.nodes[target.index],
                    MathNode::Noad {
                        class: MathClass::Ord,
                        ..
                    }
                )
            {
                parent.nodes[target.index] = nodes.pop().expect("single accent");
                return Ok(());
            }
        }
        let field = if nodes.len() == 1
            && matches!(
                &nodes[0],
                MathNode::Noad {
                    class: MathClass::Ord,
                    superscript: MathField::Empty,
                    subscript: MathField::Empty,
                    ..
                }
            ) {
            let MathNode::Noad { nucleus, .. } = nodes.pop().expect("single noad") else {
                unreachable!()
            };
            nucleus
        } else {
            MathField::List(nodes)
        };
        *self.math_field_mut(target) = field;
        Ok(())
    }
    fn complete_math_frame(&self, mut frame: Frame) -> Result<Vec<MathNode>, CompileError> {
        if let Some(fraction) = frame.fraction {
            frame.prefix.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(fraction.origin, "unable to complete source math fraction")
            })?;
            frame.prefix.push(MathNode::Fraction {
                numerator: fraction.numerator,
                denominator: frame.nodes,
                thickness: fraction.thickness,
                left: fraction.left,
                right: fraction.right,
                origin: fraction.origin,
            });
        } else if frame.prefix.is_empty() {
            return Ok(frame.nodes);
        } else {
            frame.prefix.try_reserve(frame.nodes.len()).map_err(|_| {
                self.source_map
                    .error(frame.origin, "unable to complete source math fence")
            })?;
            frame.prefix.append(&mut frame.nodes);
        }
        Ok(frame.prefix)
    }

    fn start_math_fence_frame(
        &mut self,
        side: MathFenceSide,
        prefix: Vec<MathNode>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.math.frames.len() >= MAX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "source math group depth limit exceeded"));
        }
        self.math.frames.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate math fence group")
        })?;
        self.begin_group(
            GroupEntry::MathLeft {
                middle: side == MathFenceSide::Middle,
            },
            origin,
        )?;
        self.math.frames.push(Frame {
            mode_entry: self.current_mode_entry(),
            prefix,
            nodes: Vec::new(),
            fraction: None,
            target: None,
            choice: None,
            group_level: self.group_depth(),
            origin,
        });
        Ok(())
    }

    fn execute_math_fence(
        &mut self,
        side: MathFenceSide,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if side != MathFenceSide::Left
            && self
                .groups
                .last()
                .is_none_or(|group| group.kind != GroupKind::MathLeft)
        {
            if self
                .groups
                .last()
                .is_some_and(|group| group.kind == GroupKind::MathShift)
            {
                // WEB scans even an unmatched outer right delimiter. e-TeX
                // applies the same operand timing to an unmatched middle.
                self.read_source_math_delimiter(origin)?;
                let (name, error) = if side == MathFenceSide::Middle {
                    ("middle", MathError::ExtraMiddle)
                } else {
                    ("right", MathError::ExtraRight)
                };
                if let Some(recovery) = self.runtime.active_error_recovery() {
                    return self.report_math_error(error, recovery, origin);
                }
                return Err(self
                    .source_map
                    .error(origin, format!("extra math {name} without matching left")));
            }
            return Err(self
                .source_map
                .error(origin, "mismatched TeX group before math fence"));
        }
        // Expansion inside the delimiter must observe the old list and group,
        // before push_math, fin_mlist or unsave changes either context.
        let delimiter = self.read_source_math_delimiter(origin)?;
        if self.math.nodes >= MAX_NODES {
            return Err(self
                .source_map
                .error(origin, "source math-list node limit exceeded"));
        }
        let mut nodes = if side == MathFenceSide::Left {
            Vec::new()
        } else {
            let frame = self.math.frames.pop().expect("math fence frame");
            self.complete_math_frame(frame)?
        };
        nodes.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate source math fence")
        })?;
        nodes.push(MathNode::Fence {
            side,
            delimiter,
            origin,
        });
        self.math.nodes += 1;
        if side != MathFenceSide::Left {
            self.end_group(GroupKind::MathLeft, origin)?;
        }
        if side == MathFenceSide::Right {
            self.push_math_node(
                MathNode::Noad {
                    class: MathClass::Inner,
                    limits: MathLimits::Normal,
                    nucleus: MathField::List(nodes),
                    superscript: MathField::Empty,
                    subscript: MathField::Empty,
                    origin,
                },
                origin,
            )
        } else {
            // unsave queues aftergroup tokens; they execute only after this new
            // middle scope is installed, with the completed prefix retained.
            self.start_math_fence_frame(side, nodes, origin)
        }
    }

    fn start_math_fraction(
        &mut self,
        kind: FractionKind,
        delimited: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let ambiguous = self
            .math
            .frames
            .last()
            .expect("math frame")
            .fraction
            .is_some();
        if !ambiguous {
            if self.math.nodes >= MAX_NODES {
                return Err(self
                    .source_map
                    .error(origin, "source math-list node limit exceeded"));
            }
            let frame = self.math.frames.last_mut().expect("math frame");
            // WEB moves the numerator before scanning delimiters/thickness.
            // Expansion-time list queries must therefore see the empty
            // denominator list, not the preceding numerator's tail.
            frame.fraction = Some(IncompleteFraction {
                numerator: std::mem::take(&mut frame.nodes),
                thickness: None,
                left: MathDelimiter::NULL,
                right: MathDelimiter::NULL,
                origin,
            });
            self.math.nodes += 1;
        }
        let (left, right) = if delimited {
            (
                self.read_source_math_delimiter(origin)?,
                self.read_source_math_delimiter(origin)?,
            )
        } else {
            (MathDelimiter::NULL, MathDelimiter::NULL)
        };
        let thickness = match kind {
            FractionKind::Above => Some(self.read_dimension(origin)?),
            FractionKind::Over => None,
            FractionKind::Atop => Some(0),
        };
        // A second fraction still scans its operands before the ambiguity
        // error. It does not clear or replace the current denominator list.
        if ambiguous {
            if let Some(recovery) = self.runtime.active_error_recovery() {
                return self.report_math_error(MathError::AmbiguousFraction, recovery, origin);
            }
            return Err(self.source_map.error(
                origin,
                "ambiguous math fraction; use another pair of braces",
            ));
        }
        let fraction = self
            .math
            .frames
            .last_mut()
            .expect("math frame")
            .fraction
            .as_mut()
            .expect("incomplete fraction");
        fraction.left = left;
        fraction.right = right;
        fraction.thickness = thickness;
        Ok(())
    }

    fn read_source_math_delimiter(
        &mut self,
        origin: Origin,
    ) -> Result<MathDelimiter, CompileError> {
        loop {
            let (token, frozen) = self
                .next_expanded_token()?
                .ok_or_else(|| self.source_map.error(origin, "missing math delimiter"))?;
            // get_x_token exposes a noexpanded control as temporary relax257.
            // The delimiter scanner skips that command without executing its
            // retained primitive or macro identity.
            if matches!(token.kind, TexTokenKind::Space) || self.raw_noexpand {
                continue;
            }
            let key = match token.kind {
                TexTokenKind::Control(id) => Some(Key::Control(id)),
                TexTokenKind::Active(character) => Some(Key::Active(character)),
                _ => None,
            };
            if !frozen
                && key.is_some_and(|key| {
                    matches!(self.bindings.get(&key), None | Some(Meaning::Undefined))
                })
            {
                return Err(self.source_map.error(
                    token.origin,
                    format!(
                        "undefined control sequence in math delimiter: {}",
                        self.converted_token(token.kind, false, false)
                    ),
                ));
            }
            let primitive = self.primitive_meaning(token.kind);
            if matches!(primitive, Some(Primitive::Relax | Primitive::NoexpandRelax)) {
                continue;
            }
            let value = match token.kind {
                TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => {
                    self.character_delcode(character).ok_or_else(|| {
                        self.source_map.error(
                            token.origin,
                            "math delimiter requires a classic byte character",
                        )
                    })?
                }
                _ if primitive
                    == Some(Primitive::Character(super::characters::Command::Delimiter)) =>
                {
                    i64::from(self.read_math_delimiter_code(token.origin)?)
                }
                _ => -1,
            };
            if value < 0 {
                if let Some(recovery) = self.runtime.active_error_recovery() {
                    self.unread(token);
                    self.report_math_error(MathError::MissingDelimiter, recovery, token.origin)?;
                    return Ok(MathDelimiter::NULL.with_origin(token.origin));
                }
                let message = match token.kind {
                    TexTokenKind::Character(_, CatCode::Letter | CatCode::Other) => {
                        "missing math delimiter; the character's delcode is negative"
                    }
                    _ => {
                        "missing math delimiter; expected a character with nonnegative delcode or delimiter primitive"
                    }
                };
                return Err(self.source_map.error(token.origin, message));
            }
            return Ok(MathDelimiter::from_code(value as u32).with_origin(token.origin));
        }
    }

    fn read_math_delimiter_code(&mut self, origin: Origin) -> Result<u32, CompileError> {
        let value = self.read_integer(origin)?;
        if !(0..=0x7ff_ffff).contains(&value) {
            return Err(self
                .source_map
                .error(origin, "encoded math delimiter must be in 0..134217727"));
        }
        Ok(value as u32)
    }

    fn start_math_radical(&mut self, origin: Origin) -> Result<(), CompileError> {
        let index = self.math.frames.last().expect("math frame").nodes.len();
        // TeX appends the radical before scanning its numeric delimiter. List
        // queries expanded by scan_int must observe this new noad as the tail.
        self.push_math_node(
            MathNode::Radical {
                delimiter: MathDelimiter::NULL,
                nucleus: MathField::Empty,
                superscript: MathField::Empty,
                subscript: MathField::Empty,
                origin,
            },
            origin,
        )?;
        let code = self.read_math_delimiter_code(origin)?;
        let MathNode::Radical { delimiter, .. } =
            &mut self.math.frames.last_mut().expect("math frame").nodes[index]
        else {
            unreachable!("radical tail")
        };
        *delimiter = MathDelimiter::from_code(code).with_origin(origin);
        self.scan_math_field(Target::nucleus(index), origin)
    }

    fn start_math_accent(&mut self, origin: Origin) -> Result<(), CompileError> {
        let index = self.math.frames.last().expect("math frame").nodes.len();
        // math_ac appends its noad before scan_fifteen_bit_int. Expandable
        // queries in the numeric operand must already see the accent tail.
        self.push_math_node(
            MathNode::Accent {
                family: 0,
                character: 0,
                nucleus: MathField::Empty,
                superscript: MathField::Empty,
                subscript: MathField::Empty,
                origin,
            },
            origin,
        )?;
        let value = self.read_integer(origin)?;
        if !(0..=0x7fff).contains(&value) {
            return Err(self
                .source_map
                .error(origin, "encoded math accent must be in 0..32767"));
        }
        let fam = self.count_value(FAM);
        let family = if value >= 0x7000 && (0..16).contains(&fam) {
            fam as u8
        } else {
            ((value >> 8) & 15) as u8
        };
        let MathNode::Accent {
            family: accent_family,
            character,
            ..
        } = &mut self.math.frames.last_mut().expect("math frame").nodes[index]
        else {
            unreachable!("accent tail")
        };
        *accent_family = family;
        *character = value as u8;
        self.scan_math_field(Target::nucleus(index), origin)
    }

    fn execute_math_command(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::Choice => self.start_math_choice(origin)?,
            Command::Overline => {
                let index = self.math.frames.last().expect("math frame").nodes.len();
                // Like the other math_comp primitives, append the noad before
                // scan_math expands the character or scoped braced nucleus.
                self.push_math_node(
                    MathNode::Overline {
                        nucleus: MathField::Empty,
                        superscript: MathField::Empty,
                        subscript: MathField::Empty,
                        origin,
                    },
                    origin,
                )?;
                self.scan_math_field(Target::nucleus(index), origin)?;
            }
            Command::Underline => {
                let index = self.math.frames.last().expect("math frame").nodes.len();
                // WEB math_comp appends under_noad before scan_math expands
                // the character or scoped braced nucleus.
                self.push_math_node(
                    MathNode::Underline {
                        nucleus: MathField::Empty,
                        superscript: MathField::Empty,
                        subscript: MathField::Empty,
                        origin,
                    },
                    origin,
                )?;
                self.scan_math_field(Target::nucleus(index), origin)?;
            }
            Command::Vcenter => {
                let value = self.build_math_vcenter(origin)?;
                self.push_math_node(
                    MathNode::Vcenter {
                        value,
                        superscript: MathField::Empty,
                        subscript: MathField::Empty,
                        origin,
                    },
                    origin,
                )?;
            }
            Command::Eqno(left) => self.start_equation_number(left, origin)?,
            Command::Fence(side) => self.execute_math_fence(side, origin)?,
            Command::Class(class) => {
                let index = self.blank_math_noad(class, origin)?;
                self.scan_math_field(Target::nucleus(index), origin)?;
            }
            Command::Limits(setting) => {
                let Some(MathNode::Noad {
                    class: MathClass::Op,
                    limits,
                    ..
                }) = self
                    .math
                    .frames
                    .last_mut()
                    .expect("math frame")
                    .nodes
                    .last_mut()
                else {
                    if let Some(recovery) = self.runtime.active_error_recovery() {
                        return self.report_math_error(
                            MathError::MisplacedLimits,
                            recovery,
                            origin,
                        );
                    }
                    return Err(self.source_map.error(
                        origin,
                        "math limit controls must immediately follow an operator noad",
                    ));
                };
                *limits = setting;
            }
            Command::Style(style) => self.push_math_node(MathNode::Style(style), origin)?,
            Command::Nonscript => {
                self.append_source_math_passthrough(
                    BoxNode::conditional_math_glue(origin),
                    origin,
                )?;
            }
            Command::Fraction { kind, delimited } => {
                self.start_math_fraction(kind, delimited, origin)?;
            }
            Command::Mkern => {
                let width = self.read_mu_dimension(origin)?;
                self.push_math_node(
                    MathNode::Kern {
                        width,
                        mu: true,
                        origin,
                    },
                    origin,
                )?;
            }
            Command::Mskip => {
                let spec = self.read_measurement(RegisterKind::Muskip, origin)?;
                self.push_math_node(
                    MathNode::Glue {
                        spec,
                        mu: true,
                        origin,
                    },
                    origin,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn source_math_tail(&self) -> Option<&MathNode> {
        if self.in_output_expansion() {
            return None;
        }
        let frame = self.math.frames.last()?;
        frame.nodes.last().or_else(|| {
            if frame.fraction.is_none() {
                frame.prefix.last()
            } else {
                None
            }
        })
    }
    pub(super) fn source_math_box_tail_mut(&mut self) -> Option<&mut BoxNode> {
        let frame = self.math.frames.last_mut()?;
        if let Some(MathNode::Passthrough(node, _)) = frame.nodes.last_mut() {
            Some(node)
        } else {
            None
        }
    }
    pub(super) fn source_math_tail_glue(&self) -> (RegisterKind, Glue) {
        match self.source_math_tail() {
            Some(MathNode::Glue { spec, mu, .. }) => (
                if *mu {
                    RegisterKind::Muskip
                } else {
                    RegisterKind::Skip
                },
                *spec,
            ),
            Some(MathNode::Passthrough(BoxNode::Glue { spec, .. }, _)) => {
                (RegisterKind::Skip, *spec)
            }
            _ => (RegisterKind::Skip, Glue::default()),
        }
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        !self.display && self.display_line.is_none() && self.nodes == 0
    }
}
