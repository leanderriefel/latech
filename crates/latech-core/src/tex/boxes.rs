//! Native TeX restricted lists and box registers.
//!
//! Measurements remain integral scaled points. Immutable child lists are shared
//! by `\copy`; each copy retains an independent, mutable box header. Register
//! saves and destructive extraction follow TeX's assignment levels.

use super::characters::CodeTable;
use super::diagnostics::{IntegerRangeError, MathError, VsplitError};
use super::dimensions::{Flex, Glue, MAX_DIMENSION, RegisterKind};
use super::list_diagnostics::{PackingLocation, PackingProblem};
use super::parameters::{GlueParameter, H_BADNESS, H_FUZZ, V_BADNESS, V_FUZZ};
use super::{
    CatCode, GroupEntry, Key, Meaning, Primitive, SavedKey, SavedValue, TexEngine, TexToken,
    TexTokenKind,
};
use crate::{CompileError, Origin};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(super) enum DiscretionaryPart {
    Pre,
    Post,
    Replace,
}

#[derive(Clone, Copy)]
pub(super) enum BoxContext {
    Append,
    Set { index: u16, global: bool },
    Shipout,
    Leaders(super::leaders::LeaderKind),
    Shift { horizontal: bool, amount: i64 },
}

pub(super) enum BoxSpec {
    Value(Rc<TexBox>, i64),
    Void,
    Missing,
}

const UNITY: i64 = 65_536;
const MAX_REGISTER: u16 = 32_767;
// Recursive restricted-list execution must also remain safe on Windows' default
// 1 MiB main-thread stack, including unoptimized binaries and nested scanners.
const MAX_BOX_DEPTH: usize = 32;
// Repacking existing registers can produce deeper trees without nesting scanners.
// Keep native format graphs at 32 because their decoder recurses through each node.
pub(super) const MAX_PACKED_BOX_DEPTH: usize = 40;
pub(super) const MAX_LIST_NODES: usize = 131_072;
pub(super) const MAX_NODE_WORK: usize = 2_000_000;
const IGNORE_DEPTH: i64 = -1_000 * UNITY;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BoxKind {
    Horizontal,
    Vertical,
    Top,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SemanticMode {
    None,
    Vertical,
    InternalVertical,
    Horizontal,
    RestrictedHorizontal,
    DisplayMath,
    Math,
}

impl SemanticMode {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::None => "no",
            Self::Vertical => "vertical",
            Self::InternalVertical => "internal vertical",
            Self::Horizontal => "horizontal",
            Self::RestrictedHorizontal => "restricted horizontal",
            Self::DisplayMath => "display math",
            Self::Math => "math",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum GlyphComponents {
    None,
    Ligature(Rc<[FontGlyph]>),
    MathSource(Rc<[FontGlyph]>),
}

#[derive(Clone, Debug)]
pub(crate) struct FontGlyph {
    pub(crate) font: u16,
    /// Horizontal font expansion in per mille, already reflected in width and italic.
    pub(crate) expansion: i16,
    pub(crate) character: char,
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) depth: i64,
    pub(crate) italic: i64,
    pub(crate) size: i64,
    pub(crate) origin: Origin,
    pub(crate) components: GlyphComponents,
    /// Original TFM ligature boundary involvement, retained for hyphenation.
    pub(crate) left_boundary_hit: bool,
    pub(crate) right_boundary_hit: bool,
}

impl FontGlyph {
    pub(crate) fn ligature_components(&self) -> Option<&[FontGlyph]> {
        match &self.components {
            GlyphComponents::Ligature(components) => Some(components),
            GlyphComponents::None | GlyphComponents::MathSource(_) => None,
        }
    }

    pub(crate) fn source_components(&self) -> Option<&[FontGlyph]> {
        match &self.components {
            GlyphComponents::Ligature(components) | GlyphComponents::MathSource(components) => {
                Some(components)
            }
            GlyphComponents::None => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum GlueKind {
    Normal,
    Parameter(GlueParameter),
    ConditionalMath,
    Leaders(Box<super::leaders::Leaders>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KernKind {
    Normal,
    Explicit,
    Accent,
    LeftMargin,
    RightMargin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Left,
    Right,
    Math,
}

impl Direction {
    pub(super) fn marker(self, after: bool) -> &'static str {
        match (self, after) {
            (Self::Left, false) => "beginL",
            (Self::Left, true) => "endL",
            (Self::Right, false) => "beginR",
            (Self::Right, true) => "endR",
            (Self::Math, false) => "beginM",
            (Self::Math, true) => "endM",
        }
    }
}

/// Each open span expects its own end marker. A mismatched end leaves
/// the stack intact for both line continuation and hbox repair.
#[derive(Clone, Default)]
pub(super) struct DirectionStack(Vec<Direction>);

impl DirectionStack {
    pub(super) fn top(&self) -> Option<Direction> {
        self.0.last().copied()
    }

    pub(super) fn scan(&mut self, nodes: &[BoxNode]) {
        for node in nodes {
            if let BoxNode::MathBoundary {
                direction, after, ..
            } = *node
            {
                self.accept(direction, after);
            }
        }
    }

    fn accept(&mut self, direction: Option<Direction>, after: bool) -> bool {
        let direction = direction.unwrap_or(Direction::Math);
        if !after {
            self.0.push(direction);
        } else if self.top() == Some(direction) {
            self.0.pop();
        } else {
            return false;
        }
        true
    }

    pub(super) fn append_markers(
        &self,
        engine: &mut TexEngine<'_>,
        nodes: &mut Vec<BoxNode>,
        after: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.0.is_empty() {
            return Ok(());
        }
        if self.0.len() > MAX_LIST_NODES.saturating_sub(nodes.len()) {
            return Err(engine
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        engine.charge_repacked_nodes(self.0.len(), origin)?;
        nodes.try_reserve(self.0.len()).map_err(|_| {
            engine
                .source_map
                .error(origin, "unable to allocate direction markers")
        })?;
        engine.boxes.has_direction_nodes = true;
        let markers = self.0.iter().map(|&direction| BoxNode::MathBoundary {
            direction: Some(direction),
            after,
            origin,
            width: 0,
        });
        if after {
            nodes.extend(markers.rev());
        } else {
            nodes.extend(markers);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) enum BoxNode {
    Glyph(FontGlyph),
    Image {
        image: Rc<super::images::RegisteredImage>,
        origin: Origin,
    },
    /// `None` is a running dimension, distinct from an explicit zero.
    Rule {
        width: Option<i64>,
        height: Option<i64>,
        depth: Option<i64>,
        origin: Origin,
    },
    Glue {
        spec: Glue,
        kind: GlueKind,
        origin: Origin,
    },
    Kern {
        width: i64,
        kind: KernKind,
        origin: Origin,
    },
    /// TeX math node. Only ordinary inline boundaries carry mathsurround.
    MathBoundary {
        width: i64,
        after: bool,
        direction: Option<Direction>,
        origin: Origin,
    },
    /// TeX's discretionary alternatives. `replace` is the material retained
    /// when no break is taken; it is never silently omitted by packing/paint.
    Discretionary {
        pre: Rc<[BoxNode]>,
        post: Rc<[BoxNode]>,
        replace: Rc<[BoxNode]>,
        origin: Origin,
    },
    Penalty {
        value: i64,
        origin: Origin,
    },
    Mark {
        class: u16,
        tokens: Rc<[TexToken]>,
        origin: Origin,
    },
    /// Unpacked vertical adjustment material. It migrates only when its
    /// immediate horizontal list is packaged with adjustment collection.
    Adjustment {
        value: Rc<TexBox>,
        pre: bool,
        origin: Origin,
    },
    /// A real insertion node. Its natural list remains nonpainting until the
    /// page builder extracts the selected portion into this insertion class.
    Insertion {
        class: u8,
        value: Rc<TexBox>,
        split_top_skip: Glue,
        split_max_depth: i64,
        float_cost: i64,
        origin: Origin,
    },
    DeferredOutput(super::streams::DeferredOutput),
    Special(super::specials::Special),
    PdfObject {
        id: u32,
        origin: Origin,
    },
    PdfLink {
        operation: super::pdf_links::Operation,
        origin: Origin,
    },
    PdfGraphics {
        operation: super::pdf_graphics::PdfGraphicsOperand,
        origin: Origin,
    },
    PdfSavePos {
        origin: Origin,
    },
    Language {
        value: super::paragraph::Language,
        origin: Origin,
    },
    Box {
        value: Rc<TexBox>,
        /// Positive is downwards in a horizontal list, rightwards in a
        /// vertical list; the child's own dimensions remain unchanged.
        shift: i64,
        origin: Origin,
    },
}

impl BoxNode {
    pub(super) fn is_text_direction(&self) -> bool {
        matches!(
            self,
            Self::MathBoundary {
                direction: Some(Direction::Left | Direction::Right),
                ..
            }
        )
    }

    fn physical_tail(&self) -> &Self {
        // A discretionary's replacements are visible to queries but protected
        // from removal, since TeX stores them immediately after the marker.
        match self {
            Self::Discretionary { replace, .. } => replace.last().unwrap_or(self),
            _ => self,
        }
    }

    pub(super) fn glue(spec: Glue, origin: Origin) -> Self {
        Self::Glue {
            spec,
            kind: GlueKind::Normal,
            origin,
        }
    }

    pub(super) fn parameter_glue(parameter: GlueParameter, spec: Glue, origin: Origin) -> Self {
        Self::Glue {
            spec,
            kind: GlueKind::Parameter(parameter),
            origin,
        }
    }

    pub(super) fn conditional_math_glue(origin: Origin) -> Self {
        Self::Glue {
            spec: Glue::default(),
            kind: GlueKind::ConditionalMath,
            origin,
        }
    }
}

/// Walk a packed list's actual no-break material without allocating flattened
/// copies. Discretionary sublists admit only glyphs, boxes, rules and kerns.
/// A direct discretionary in vertical mode is an invalid TeX node list.
pub(crate) struct NoBreakNodes<'a> {
    main: std::slice::Iter<'a, BoxNode>,
    replacement: Option<std::slice::Iter<'a, BoxNode>>,
    replacement_origin: Option<Origin>,
    horizontal: bool,
    work: usize,
    failed: bool,
}

impl<'a> NoBreakNodes<'a> {
    pub(crate) fn new(nodes: &'a [BoxNode], horizontal: bool) -> Self {
        Self {
            main: nodes.iter(),
            replacement: None,
            replacement_origin: None,
            horizontal,
            work: 0,
            failed: false,
        }
    }
}

impl<'a> Iterator for NoBreakNodes<'a> {
    type Item = Result<&'a BoxNode, (Origin, &'static str)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        loop {
            let (node, replacement) = if let Some(nodes) = &mut self.replacement {
                if let Some(node) = nodes.next() {
                    (node, true)
                } else {
                    self.replacement = None;
                    self.replacement_origin = None;
                    continue;
                }
            } else {
                (self.main.next()?, false)
            };
            self.work += 1;
            if replacement
                && !matches!(
                    node,
                    BoxNode::Glyph(_)
                        | BoxNode::Box { .. }
                        | BoxNode::Rule { .. }
                        | BoxNode::Kern { .. }
                )
            {
                self.failed = true;
                return Some(Err((
                    self.replacement_origin
                        .expect("replacement origin retained"),
                    "improper node in discretionary replacement text",
                )));
            }
            if let BoxNode::Discretionary {
                replace, origin, ..
            } = node
            {
                if !self.horizontal {
                    self.failed = true;
                    return Some(Err((*origin, "discretionary node in a vertical TeX list")));
                }
                if self.work > MAX_NODE_WORK || replace.len() > MAX_LIST_NODES {
                    self.failed = true;
                    return Some(Err((*origin, "discretionary list work limit exceeded")));
                }
                self.replacement = Some(replace.iter());
                self.replacement_origin = Some(*origin);
            } else {
                return Some(Ok(node));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum GlueSign {
    #[default]
    Normal,
    Stretch,
    Shrink,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GlueSet {
    pub(crate) sign: GlueSign,
    pub(crate) order: u8,
    pub(crate) numerator: i64,
    pub(crate) denominator: i64,
}

impl GlueSet {
    /// Resolve selected flex with cumulative rounding, as TeX's output routine
    /// does. The caller starts `total` and `rounded` at zero for each list.
    pub(crate) fn advance(self, glue: Glue, total: &mut i64, rounded: &mut i64) -> i64 {
        let flex = match self.sign {
            GlueSign::Normal => return glue.width,
            GlueSign::Stretch => glue.stretch,
            GlueSign::Shrink => glue.shrink,
        };
        if flex.order != self.order || self.denominator == 0 {
            return glue.width;
        }
        *total += if self.sign == GlueSign::Shrink {
            -flex.amount
        } else {
            flex.amount
        };
        // TeX stores a real glue ratio and rounds its cumulative product, not
        // an exact rational product. Both the floating-point division and its
        // order relative to multiplication matter at half-scaled-point ties.
        // Web2C's zround adds a signed half and truncates toward zero; the
        // actual addition also matters at an IEEE rounding boundary.
        let ratio = self.numerator as f64 / self.denominator as f64;
        let product = (ratio * *total as f64).clamp(-1_000_000_000.0, 1_000_000_000.0);
        let next = if product >= 0.0 {
            (product + 0.5) as i64
        } else {
            (product - 0.5) as i64
        };
        let adjustment = next - *rounded;
        *rounded = next;
        glue.width + adjustment
    }
}

/// Natural dimensions and glue totals before a box is set to its target.
struct BoxMeasurements {
    width: i64,
    height: i64,
    depth: i64,
    stretch: [i64; 4],
    shrink: [i64; 4],
    nesting: usize,
    migrated_nodes: usize,
    has_boundary: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct TexBox {
    pub(super) nesting: usize,
    adjusted_marks: bool,
    display: bool,
    pub(crate) unresolved_alignment: bool,
    pub(super) alignment_tail: Option<usize>,
    pub(crate) kind: BoxKind,
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) depth: i64,
    pub(crate) nodes: Rc<[BoxNode]>,
    pub(crate) glue_set: GlueSet,
    pub(crate) origin: Origin,
}

impl TexBox {
    pub(super) fn empty(kind: BoxKind, width: i64, origin: Origin) -> Self {
        Self::with_nodes(kind, width, Rc::from([]), origin)
    }

    fn with_nodes(kind: BoxKind, width: i64, nodes: Rc<[BoxNode]>, origin: Origin) -> Self {
        Self {
            nesting: 1,
            adjusted_marks: false,
            display: false,
            unresolved_alignment: false,
            alignment_tail: None,
            kind,
            width,
            height: 0,
            depth: 0,
            nodes,
            glue_set: GlueSet::default(),
            origin,
        }
    }

    /// TeX has already moved adjustments off this list when hpack prints it.
    /// Missing direction markers are appended only after any badness report.
    pub(super) fn diagnostic_nodes(
        &self,
        pending_ends: usize,
    ) -> impl Iterator<Item = &BoxNode> + Clone {
        self.nodes[..self.nodes.len() - pending_ends]
            .iter()
            .filter(|node| {
                !self.adjusted_marks
                    || !matches!(
                        node,
                        BoxNode::Mark { .. }
                            | BoxNode::Adjustment { .. }
                            | BoxNode::Insertion { .. }
                    )
            })
    }

    pub(super) fn mark_display(&mut self) {
        debug_assert!(self.kind == BoxKind::Horizontal && !self.unresolved_alignment);
        self.display = true;
    }

    pub(super) fn is_display(&self) -> bool {
        self.display
    }
}

pub(super) struct MigratedBox {
    pub(super) value: Rc<TexBox>,
    pub(super) before: Vec<BoxNode>,
    pub(super) after: Vec<BoxNode>,
}

#[derive(Clone)]
pub(super) struct Builder {
    pub(super) mode_entry: super::list_diagnostics::ModeEntry,
    pub(super) kind: BoxKind,
    pub(super) paragraph: bool,
    pub(super) adjusted_marks: bool,
    pub(super) nodes: Vec<BoxNode>,
    pub(super) word: super::text_runs::TextWord,
    pub(super) word_left_boundary: bool,
    pub(super) language: u8,
    pub(super) prevdepth: i64,
    pub(super) prev_graf: i64,
    pub(super) spacefactor: i64,
    pub(super) body_depth: usize,
    pub(super) packing_max_depth: i64,
}

// Retain up to 64 KiB per word buffer. Exceptional words can still use the full node budget.
pub(super) fn clear_word_buffer<T>(buffer: &mut Vec<T>) {
    if buffer.capacity() * std::mem::size_of::<T>() > 64 * 1024 {
        *buffer = Vec::new();
    } else {
        buffer.clear();
    }
}

#[derive(Clone)]
pub(super) struct State {
    pub(super) shaping: super::fonts::WordScratch,
    pub(super) registers: HashMap<u16, Rc<TexBox>>,
    next: u16,
    pub(super) last_badness: i64,
    pub(super) active: Vec<Builder>,
    pub(super) paragraphs: super::paragraph::State,
    split_discards: Vec<BoxNode>,
    /// Once emitted, a marker can outlive the group enabling TeX--XeT.
    pub(super) has_direction_nodes: bool,
    output: VecDeque<Rc<TexBox>>,
    pub(super) node_work: usize,
    scanner_depth: usize,
    pub(super) closed_insertion: Option<super::insertions::GroupSettings>,
    sfcodes: super::text_runs::SpaceFactors,
    /// Shared by discretionaries without material.
    pub(super) empty_nodes: Rc<[BoxNode]>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            registers: HashMap::new(),
            next: 10,
            last_badness: 0,
            active: Vec::new(),
            shaping: Default::default(),
            paragraphs: super::paragraph::State::default(),
            split_discards: Vec::new(),
            has_direction_nodes: false,
            output: VecDeque::new(),
            node_work: 0,
            scanner_depth: 0,
            closed_insertion: None,
            sfcodes: Default::default(),
            empty_nodes: Rc::from([]),
        }
    }
}

impl State {
    /// The caller checks the top-level format boundary before taking this
    /// snapshot. Register headers and immutable child lists survive; builders,
    /// assignment saves and frontend output queues belong to the old job.
    pub(super) fn clone_for_format(&self) -> Self {
        Self {
            registers: self.registers.clone(),
            next: self.next,
            last_badness: 0,
            active: Vec::new(),
            shaping: Default::default(),
            paragraphs: self.paragraphs.clone_for_format(),
            split_discards: Vec::new(),
            has_direction_nodes: self.has_direction_nodes,
            output: VecDeque::new(),
            node_work: 0,
            scanner_depth: 0,
            closed_insertion: None,
            sfcodes: self.sfcodes.clone(),
            empty_nodes: Rc::from([]),
        }
    }

    /// The active builder and the space factors its text folds.
    pub(super) fn text_builder(&mut self) -> (&mut Builder, &super::text_runs::SpaceFactors) {
        let builder = self.active.last_mut().expect("active glyph builder");
        (builder, &self.sfcodes)
    }

    /// Charge `count` nodes to the active list, unless one of them would
    /// exceed a budget and needs a diagnostic.
    pub(super) fn reserve_nodes(&mut self, count: usize) -> bool {
        let builder = self.active.last_mut().expect("active glyph builder");
        let allowed = builder.nodes.len() + count <= MAX_LIST_NODES
            && self.node_work + count <= MAX_NODE_WORK;
        if allowed {
            self.node_work += count;
        }
        allowed
    }

    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        if !self.active.is_empty() || self.scanner_depth != 0 {
            Some("cannot capture a format during restricted box construction")
        } else if !self.output.is_empty() {
            Some("cannot capture a format with unconsumed native box output")
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Setbox,
    Newbox,
    Hbox,
    Vbox,
    Vtop,
    Vsplit,
    Box,
    Copy,
    Wd,
    Ht,
    Dp,
    Badness,
    Ifvoid,
    Ifhbox,
    Ifvbox,
    Ifhmode,
    Ifvmode,
    Ifmmode,
    Ifinner,
    Vrule,
    Hrule,
    Kern,
    Penalty,
    Hskip,
    Vskip,
    Raise,
    Lower,
    Moveleft,
    Moveright,
    Unhbox,
    Unhcopy,
    Unvbox,
    Unvcopy,
    Pagediscards,
    Splitdiscards,
    Lastbox,
    Prevdepth,
    Spacefactor,
    Sfcode,
    ItalicCorrection,
    Noboundary,
    Setlanguage,
    Everyhbox,
    Everyvbox,
    Hfil,
    Hfill,
    Hss,
    Hfilneg,
    Vfil,
    Vfill,
    Vss,
    Vfilneg,
    Leaders,
    Cleaders,
    Xleaders,
    Par,
    Indent,
    Noindent,
    Parshape,
    Penalties(super::paragraph::PenaltyKind),
    ParshapeQuery(super::paragraph::ShapeQuery),
    Prevgraf,
    Discretionary,
    DiscretionaryHyphen,
    Begin(Direction),
    End(Direction),
}

impl Command {
    pub(super) fn assignment(self) -> bool {
        matches!(
            self,
            Self::Setbox
                | Self::Wd
                | Self::Ht
                | Self::Dp
                | Self::Prevdepth
                | Self::Spacefactor
                | Self::Sfcode
                | Self::Everyhbox
                | Self::Everyvbox
                | Self::Parshape
                | Self::Penalties(_)
                | Self::Prevgraf
        )
    }

    pub(super) fn executable(self) -> bool {
        !self.conditional()
    }

    pub(super) fn box_specification(self) -> bool {
        matches!(
            self,
            Self::Hbox
                | Self::Vbox
                | Self::Vtop
                | Self::Vsplit
                | Self::Box
                | Self::Copy
                | Self::Lastbox
        )
    }

    pub(super) fn conditional(self) -> bool {
        matches!(
            self,
            Self::Ifvoid
                | Self::Ifhbox
                | Self::Ifvbox
                | Self::Ifhmode
                | Self::Ifvmode
                | Self::Ifmmode
                | Self::Ifinner
        )
    }

    pub(super) fn internal_integer(self) -> bool {
        matches!(
            self,
            Self::Spacefactor
                | Self::Sfcode
                | Self::Parshape
                | Self::Penalties(_)
                | Self::Prevgraf
                | Self::Badness
        )
    }

    pub(super) fn token_parameter(self) -> Option<u16> {
        match self {
            Self::Everyhbox => Some(40030),
            Self::Everyvbox => Some(40031),
            _ => None,
        }
    }

    /// WEB append_glue shares these ordinary-point specifications between
    /// horizontal/vertical lists and horizontal skips in math mode.
    pub(super) fn fixed_glue(self) -> Option<Glue> {
        let (order, amount, shrink) = match self {
            Self::Hfil | Self::Vfil => (1, UNITY, false),
            Self::Hfill | Self::Vfill => (2, UNITY, false),
            Self::Hss | Self::Vss => (1, UNITY, true),
            Self::Hfilneg | Self::Vfilneg => (1, -UNITY, false),
            _ => return None,
        };
        Some(Glue {
            width: 0,
            stretch: Flex { amount, order },
            shrink: if shrink {
                Flex {
                    amount: UNITY,
                    order: 1,
                }
            } else {
                Flex::default()
            },
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Packing {
    Natural,
    To(i64),
    Spread(i64),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum PackingContext {
    Box,
    Page,
    AlignmentPreamble,
    UnsetCell,
}

// e-TeX's find_effective_tail skips a single synthetic endM. An ordinary
// mathoff or an explicit endL/endR remains a visible math node.
fn effective_list(nodes: &[BoxNode]) -> &[BoxNode] {
    match nodes {
        [
            list @ ..,
            BoxNode::MathBoundary {
                direction: Some(Direction::Math),
                after: true,
                ..
            },
        ] => list,
        _ => nodes,
    }
}

fn take_effective_tail(
    nodes: &mut Vec<BoxNode>,
    matches: impl FnOnce(&BoxNode) -> bool,
) -> Option<BoxNode> {
    let list = effective_list(nodes);
    let (tail, prefix) = list.split_last()?;
    if !matches(tail) {
        return None;
    }
    if list.len() == nodes.len() {
        return nodes.pop();
    }
    let paired = matches!(
        prefix.last(),
        Some(BoxNode::MathBoundary {
            direction: Some(Direction::Math),
            after: false,
            ..
        })
    );
    let node = nodes.remove(prefix.len());
    if paired {
        nodes.truncate(nodes.len() - 2);
    }
    Some(node)
}

impl TexEngine<'_> {
    pub(super) fn append_special_node(
        &mut self,
        special: super::specials::Special,
    ) -> Result<(), CompileError> {
        let origin = special.origin;
        let node = BoxNode::Special(special);
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)
        } else {
            self.append_box_node(node, origin)
        }
    }
    pub(super) fn seal_special_node(
        &mut self,
        special: super::specials::Special,
    ) -> Result<(), CompileError> {
        let linked = !self.in_source_math() && self.current_alignment_tail().is_some();
        let tail = if self.in_source_math() {
            self.source_math_box_tail_mut()
        } else {
            self.current_list_tail_mut()
        };
        match tail {
            Some(BoxNode::Special(saved)) if saved.origin == special.origin => {
                *saved = special;
                Ok(())
            }
            _ => Err(self.source_map.error(
                special.origin,
                if linked {
                    "special operand changed its linked alignment list"
                } else {
                    "special operand changed its construction list"
                },
            )),
        }
    }
    pub(super) fn current_list_tail_mut(&mut self) -> Option<&mut BoxNode> {
        if let Some(id) = self.current_alignment_tail() {
            self.alignment_tail_nodes_mut(id).last_mut()
        } else if let Some(builder) = self.boxes.active.last_mut() {
            builder.nodes.last_mut()
        } else if self.page.output_active {
            self.page.output_nodes.last_mut()
        } else {
            self.page.builder.pending_tail_mut()
        }
    }

    pub(super) fn append_deferred_output(
        &mut self,
        operation: super::streams::DeferredOutput,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let node = BoxNode::DeferredOutput(operation);
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)
        } else {
            self.append_box_node(node, origin)
        }
    }
    pub(super) fn count_source_node(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.boxes.node_work >= MAX_NODE_WORK {
            return Err(self
                .source_map
                .error(origin, "TeX list node work budget exceeded"));
        }
        self.boxes.node_work += 1;
        Ok(())
    }
    fn current_box_nodes(&self) -> Option<&[BoxNode]> {
        if let Some(id) = self.current_alignment_tail() {
            Some(self.alignment_tail_nodes(id))
        } else {
            self.boxes
                .active
                .last()
                .map(|builder| builder.nodes.as_slice())
        }
    }
    pub(super) fn current_list_tail(&self) -> Option<BoxNode> {
        let tail = if let Some(nodes) = self.current_box_nodes() {
            effective_list(nodes).last()
        } else if self.page.output_active {
            self.current_output_tail()
        } else {
            self.page.builder.pending_tail()
        }?;
        Some(tail.physical_tail().clone())
    }
    pub(super) fn has_pending_box_word(&self) -> bool {
        self.boxes
            .active
            .last()
            .is_some_and(|builder| !builder.word.characters.is_empty())
    }
    pub(super) fn delete_last_node(
        &mut self,
        command: super::page::Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let nodes = if let Some(id) = self.current_alignment_tail() {
            self.alignment_tail_nodes_mut(id)
        } else if let Some(builder) = self.boxes.active.last_mut() {
            &mut builder.nodes
        } else if self.page.output_active {
            &mut self.page.output_nodes
        } else {
            if self.runtime.native_bootstrap {
                return Err(self
                    .source_map
                    .error(origin, "last-node removal requires a supported TeX list"));
            }
            if self.page.builder.pending_tail().is_none() {
                if command == super::page::Command::Unskip
                    && self.page.builder.last_skip().is_none()
                {
                    return Ok(());
                }
                return self.recover_page_removal(Primitive::Page(command), origin);
            }
            if self
                .page
                .builder
                .pending_tail()
                .is_some_and(|node| command.removes(node))
            {
                self.page.builder.pop_pending_tail();
            }
            return Ok(());
        };
        take_effective_tail(nodes, |node| command.removes(node));
        Ok(())
    }
    pub(super) fn pack_page_nodes(
        &mut self,
        nodes: Vec<BoxNode>,
        target: i64,
        max_depth: i64,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        self.pack_nodes(
            BoxKind::Vertical,
            nodes,
            Packing::To(target),
            max_depth,
            PackingContext::Page,
            origin,
        )
    }
    pub(super) fn page_output_box(&self) -> Option<Rc<TexBox>> {
        self.boxes.registers.get(&255).cloned()
    }
    pub(super) fn store_page_output_box(&mut self, value: Option<Rc<TexBox>>) {
        self.replace_box_preserving_level(255, value);
    }

    pub(super) fn charge_repacked_nodes(
        &mut self,
        work: usize,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if work > MAX_NODE_WORK.saturating_sub(self.boxes.node_work) {
            return Err(self
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        self.boxes.node_work += work;
        Ok(())
    }

    /// Internal box replacement preserves eq_level, like WEB vsplit and box_error.
    pub(super) fn replace_box_preserving_level(&mut self, index: u16, value: Option<Rc<TexBox>>) {
        self.store_box(index, value);
    }

    /// Shared prune_page_top: insertion and mark/whatsit nodes survive before
    /// the first box; discardable material is removed without changing marks.
    pub(super) fn prune_vertical_top(
        &self,
        source: &[BoxNode],
        mut top_skip: Glue,
        origin: Origin,
    ) -> Result<Vec<BoxNode>, CompileError> {
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(source.len() + 1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate pruned vertical list")
        })?;
        for (index, node) in source.iter().enumerate() {
            match node {
                BoxNode::Glue { .. } | BoxNode::Kern { .. } | BoxNode::Penalty { .. } => {}
                BoxNode::Mark { .. }
                | BoxNode::Insertion { .. }
                | BoxNode::DeferredOutput(_)
                | BoxNode::Special(_)
                | BoxNode::PdfGraphics { .. }
                | BoxNode::PdfSavePos { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::Language { .. }
                | BoxNode::Image { .. } => nodes.push(node.clone()),
                BoxNode::Box { .. } | BoxNode::Rule { .. } => {
                    let height = match node {
                        BoxNode::Box { value, .. } => value.height,
                        BoxNode::Rule { height, .. } => height.unwrap_or(0),
                        _ => unreachable!("vertical top box"),
                    };
                    top_skip.width = if top_skip.width > height {
                        self.box_sum(top_skip.width, -height, origin)?
                    } else {
                        0
                    };
                    nodes.push(BoxNode::parameter_glue(
                        GlueParameter::SplitTop,
                        top_skip,
                        origin,
                    ));
                    nodes.extend(source[index..].iter().cloned());
                    break;
                }
                _ => {
                    return Err(self
                        .source_map
                        .error(origin, "improper node while pruning a vertical TeX list"));
                }
            }
        }
        if nodes.len() > MAX_LIST_NODES {
            return Err(self
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        Ok(nodes)
    }
    pub(super) fn register_initialization_mode_primitives(&mut self) {
        for (name, command) in [
            ("ifhmode", Command::Ifhmode),
            ("ifvmode", Command::Ifvmode),
            ("ifmmode", Command::Ifmmode),
            ("ifinner", Command::Ifinner),
            ("pagediscards", Command::Pagediscards),
            ("splitdiscards", Command::Splitdiscards),
            ("beginL", Command::Begin(Direction::Left)),
            ("endL", Command::End(Direction::Left)),
            ("beginR", Command::Begin(Direction::Right)),
            ("endR", Command::End(Direction::Right)),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Box(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn box_before_group_close(&mut self) {
        let maxdepth = self.measurement_value(RegisterKind::Dimen, 40013).width;
        let depth = self.group_depth();
        if let Some(builder) = self.boxes.active.last_mut()
            && builder.body_depth == depth
        {
            builder.packing_max_depth = maxdepth;
        }
    }

    pub(super) fn in_box_builder(&self) -> bool {
        !self.boxes.active.is_empty()
    }

    pub(super) fn box_execution_boundary(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.flush_box_word(origin)
    }

    pub(super) fn append_text_character(
        &mut self,
        character: char,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.require_builder_axis(true, origin)?;
        self.fix_source_language(origin)?;
        self.append_box_character(character, origin)
    }

    fn append_box_character(
        &mut self,
        character: char,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let factor = self.sfcode(character);
        let builder = self.boxes.active.last_mut().expect("active glyph builder");
        builder.spacefactor = next_space_factor(builder.spacefactor, factor);
        let Some(font) = self.box_character_font(character, origin)? else {
            return self.flush_box_word_boundary(origin, false);
        };
        let word = &self.boxes.active.last().expect("active glyph builder").word;
        if !word.characters.is_empty() && word.font != font {
            self.flush_box_word(origin)?;
        }
        let builder = self.boxes.active.last_mut().expect("active glyph builder");
        let word = &mut builder.word;
        if word.characters.len() >= MAX_LIST_NODES {
            return Err(self
                .source_map
                .error(origin, "box word glyph budget exceeded"));
        }
        word.characters.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate box word glyphs")
        })?;
        word.font = font;
        word.characters
            .push(super::text_runs::TextChar { character, origin });
        Ok(())
    }

    pub(super) fn flush_box_word(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.flush_box_word_boundary(origin, true)
    }
    fn flush_box_word_boundary(
        &mut self,
        origin: Origin,
        right_boundary: bool,
    ) -> Result<(), CompileError> {
        let Some(builder) = self.boxes.active.last_mut() else {
            return Ok(());
        };
        let left_boundary = builder.word_left_boundary;
        builder.word_left_boundary = true;
        if builder.word.characters.is_empty() {
            return Ok(());
        }
        let word = std::mem::take(&mut builder.word);
        self.finish_box_word(word, origin, left_boundary, right_boundary)
    }

    // Most flushes have no word. Keep the shaping frame off that path.
    #[inline(never)]
    fn finish_box_word(
        &mut self,
        mut word: super::text_runs::TextWord,
        origin: Origin,
        left_boundary: bool,
        right_boundary: bool,
    ) -> Result<(), CompileError> {
        self.append_shaped_word(&word, origin, left_boundary, right_boundary)?;
        clear_word_buffer(&mut word.characters);
        self.boxes
            .active
            .last_mut()
            .expect("active glyph builder")
            .word = word;
        Ok(())
    }

    pub(super) fn register_discretionary_primitives(&mut self) {
        for (name, command) in [
            ("discretionary", Command::Discretionary),
            ("-", Command::DiscretionaryHyphen),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Box(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn register_box_primitives(&mut self) {
        for (name, command) in [
            ("setbox", Command::Setbox),
            ("newbox", Command::Newbox),
            ("hbox", Command::Hbox),
            ("vbox", Command::Vbox),
            ("vtop", Command::Vtop),
            ("vsplit", Command::Vsplit),
            ("box", Command::Box),
            ("copy", Command::Copy),
            ("wd", Command::Wd),
            ("ht", Command::Ht),
            ("dp", Command::Dp),
            ("badness", Command::Badness),
            ("ifvoid", Command::Ifvoid),
            ("ifhbox", Command::Ifhbox),
            ("ifvbox", Command::Ifvbox),
            ("vrule", Command::Vrule),
            ("hrule", Command::Hrule),
            ("kern", Command::Kern),
            ("penalty", Command::Penalty),
            ("hskip", Command::Hskip),
            ("vskip", Command::Vskip),
            ("raise", Command::Raise),
            ("lower", Command::Lower),
            ("moveleft", Command::Moveleft),
            ("moveright", Command::Moveright),
            ("unhbox", Command::Unhbox),
            ("unhcopy", Command::Unhcopy),
            ("unvbox", Command::Unvbox),
            ("unvcopy", Command::Unvcopy),
            ("lastbox", Command::Lastbox),
            ("prevdepth", Command::Prevdepth),
            ("spacefactor", Command::Spacefactor),
            ("sfcode", Command::Sfcode),
            ("/", Command::ItalicCorrection),
            ("noboundary", Command::Noboundary),
            ("setlanguage", Command::Setlanguage),
            ("everyhbox", Command::Everyhbox),
            ("everyvbox", Command::Everyvbox),
            ("hfil", Command::Hfil),
            ("hfill", Command::Hfill),
            ("hss", Command::Hss),
            ("hfilneg", Command::Hfilneg),
            ("vfil", Command::Vfil),
            ("vfill", Command::Vfill),
            ("vss", Command::Vss),
            ("vfilneg", Command::Vfilneg),
            ("leaders", Command::Leaders),
            ("cleaders", Command::Cleaders),
            ("xleaders", Command::Xleaders),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Box(command)),
            );
            let private = self.intern(&format!("latech@{name}"));
            self.bindings.insert(
                Key::Control(private),
                Meaning::Primitive(Primitive::Box(command)),
            );
        }
    }

    pub(crate) fn take_box_output(&mut self) -> Option<Rc<TexBox>> {
        self.boxes.output.pop_front()
    }

    pub(super) fn sfcode(&self, character: char) -> i64 {
        self.boxes
            .sfcodes
            .get(character)
            .unwrap_or_else(|| default_sfcode(character, self.runtime.native_bootstrap))
    }

    pub(super) fn restore_sfcode(&mut self, character: char, value: i64) {
        if value == default_sfcode(character, self.runtime.native_bootstrap) {
            self.boxes.sfcodes.remove(character);
        } else {
            self.boxes.sfcodes.insert(character, value);
        }
    }

    pub(super) fn box_internal_integer(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        match command {
            Command::Badness => Ok(self.boxes.last_badness),
            Command::Prevgraf => Ok(self.paragraph_prev_graf()),
            Command::Parshape => Ok(self.boxes.paragraphs.shape.len() as i64),
            Command::Spacefactor => {
                if self.in_output_expansion() {
                    return Err(self.source_map.error(
                        origin,
                        "spacefactor is unavailable while TeX output expansion has mode zero",
                    ));
                }
                self.require_builder_axis(true, origin)?;
                Ok(self
                    .boxes
                    .active
                    .last()
                    .expect("horizontal builder checked")
                    .spacefactor)
            }
            _ => Err(self
                .source_map
                .error(origin, "expected internal box integer")),
        }
    }

    pub(super) fn store_box(&mut self, index: u16, value: Option<Rc<TexBox>>) {
        match value {
            Some(value) => {
                self.boxes.registers.insert(index, value);
            }
            None => {
                self.boxes.registers.remove(&index);
            }
        }
    }

    fn assign_box(
        &mut self,
        index: u16,
        value: Option<Rc<TexBox>>,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.assign_equivalent(
            SavedKey::Box(index),
            global,
            origin,
            value,
            |engine, value| {
                let previous = engine.boxes.registers.get(&index);
                let unchanged = match (previous, value) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                (SavedValue::Box(index, previous.cloned()), !unchanged)
            },
            |engine, value| engine.store_box(index, value),
        )
    }

    pub(super) fn extract_box(&mut self, index: u16, copy: bool) -> Option<Rc<TexBox>> {
        if copy {
            return self
                .boxes
                .registers
                .get(&index)
                .map(|value| Rc::new((**value).clone()));
        }
        self.boxes.registers.remove(&index)
    }

    pub(super) fn freeze_alignment_registers(&self, state: &mut State) -> Result<(), CompileError> {
        for value in state.registers.values_mut() {
            *value = self.snapshot_alignment_box(Rc::clone(value), value.origin)?;
        }
        Ok(())
    }

    pub(super) fn stored_alignment_tail_is_live(&self, id: usize) -> bool {
        let contains = |value: &Rc<TexBox>| {
            self.alignment_node_contains_tail(
                &BoxNode::Box {
                    value: Rc::clone(value),
                    shift: 0,
                    origin: value.origin,
                },
                id,
            )
        };
        self.boxes.registers.values().any(contains) || self.saves.saved_boxes().any(contains)
    }

    pub(super) fn read_box_index(&mut self, origin: Origin) -> Result<u16, CompileError> {
        self.scan_box_index(origin)
    }

    fn scan_box_index(&mut self, origin: Origin) -> Result<u16, CompileError> {
        self.scan_register_index(origin, super::indexed::BOX_INDEX)
    }

    pub(super) fn semantic_mode(&self) -> SemanticMode {
        if self.in_output_expansion() {
            return SemanticMode::None;
        }
        if self.in_source_math() {
            return if self.in_outer_display_math() {
                SemanticMode::DisplayMath
            } else {
                SemanticMode::Math
            };
        }
        match self.boxes.active.last() {
            Some(builder) if builder.paragraph => SemanticMode::Horizontal,
            Some(builder) if builder.kind == BoxKind::Horizontal => {
                SemanticMode::RestrictedHorizontal
            }
            Some(_) => SemanticMode::InternalVertical,
            None if self.page.output_active => SemanticMode::InternalVertical,
            None => SemanticMode::Vertical,
        }
    }

    pub(super) fn box_condition(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        if matches!(
            command,
            Command::Ifhmode | Command::Ifvmode | Command::Ifmmode | Command::Ifinner
        ) {
            let mode = self.semantic_mode();
            return Ok(match command {
                Command::Ifhmode => matches!(
                    mode,
                    SemanticMode::Horizontal | SemanticMode::RestrictedHorizontal
                ),
                Command::Ifvmode => matches!(
                    mode,
                    SemanticMode::Vertical | SemanticMode::InternalVertical
                ),
                Command::Ifmmode => matches!(mode, SemanticMode::DisplayMath | SemanticMode::Math),
                Command::Ifinner => matches!(
                    mode,
                    SemanticMode::InternalVertical
                        | SemanticMode::RestrictedHorizontal
                        | SemanticMode::Math
                ),
                _ => unreachable!("mode conditional"),
            });
        }
        let index = self.read_box_index(origin)?;
        let value = self.boxes.registers.get(&index);
        Ok(match command {
            Command::Ifvoid => value.is_none(),
            Command::Ifhbox => value.is_some_and(|value| value.kind == BoxKind::Horizontal),
            Command::Ifvbox => value.is_some_and(|value| value.kind != BoxKind::Horizontal),
            _ => return Err(self.source_map.error(origin, "expected box conditional")),
        })
    }

    pub(super) fn auxiliary_dimension(
        &mut self,
        token: TexToken,
    ) -> Result<Option<i64>, CompileError> {
        let Some(Primitive::Box(command)) = self.primitive_meaning(token.kind) else {
            return Ok(None);
        };
        if matches!(command, Command::Spacefactor | Command::Prevdepth)
            && self.recover_improper_auxiliary(token)?
        {
            return Ok(Some(0));
        }
        if command == Command::Prevdepth {
            if self.in_source_math() {
                return Err(self
                    .source_map
                    .error(token.origin, "prevdepth is unavailable in math mode"));
            }
            if self.in_output_expansion() {
                return Err(self.source_map.error(
                    token.origin,
                    "prevdepth is unavailable while TeX output expansion has mode zero",
                ));
            }
            if self.boxes.active.is_empty() && !self.runtime.native_bootstrap {
                return Ok(Some(self.source_prevdepth()));
            }
            return Ok(Some(self.vertical_builder(token.origin)?.prevdepth));
        }
        Ok(None)
    }

    pub(super) fn execute_box(
        &mut self,
        command: Command,
        target: TexToken,
        global: bool,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        if matches!(
            command,
            Command::Par
                | Command::Indent
                | Command::Noindent
                | Command::Parshape
                | Command::Penalties(_)
                | Command::Prevgraf
        ) {
            return self.execute_paragraph_command(command, origin, global);
        }
        if command == Command::Noboundary {
            self.require_builder_axis(true, origin)?;
            if global {
                return Err(self
                    .source_map
                    .error(origin, "global prefix must precede a box assignment"));
            }
            self.flush_box_word_boundary(origin, false)?;
            self.boxes
                .active
                .last_mut()
                .expect("horizontal builder")
                .word_left_boundary = false;
            return Ok(());
        }
        self.flush_box_word(origin)?;
        if global && !command.assignment() {
            return Err(self
                .source_map
                .error(origin, "global prefix must precede a box assignment"));
        }
        if matches!(command, Command::Prevdepth | Command::Spacefactor)
            && self.improper_auxiliary_name(target).is_some()
        {
            return self.report_illegal_mode_or_error(target);
        }
        if matches!(
            command,
            Command::Raise | Command::Lower | Command::Moveleft | Command::Moveright
        ) && !self.box_adjustment_allowed(command)
        {
            return self.report_illegal_mode_or_error(target);
        }
        match command {
            Command::ParshapeQuery(_) => Err(self.source_map.error(
                origin,
                "paragraph shape query requires an internal-value context",
            )),
            Command::Badness => Err(self
                .source_map
                .error(origin, "badness requires an internal-value context")),
            Command::Leaders | Command::Cleaders | Command::Xleaders => {
                self.execute_leaders(command, origin)
            }
            Command::Setlanguage => self.set_source_language(target),
            Command::Noboundary => unreachable!("boundary handled before word flush"),
            Command::Everyhbox | Command::Everyvbox => self.assign_toks(
                command.token_parameter().expect("everybox register"),
                global,
                target,
            ),
            Command::Newbox => {
                let token = self.next_nonspace_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing box allocation target")
                })?;
                let target = self.target_key(token, "box allocation")?;
                let index = self.boxes.next;
                if index > self.max_register_index() {
                    return Err(self
                        .source_map
                        .error(origin, "box register allocation exhausted"));
                }
                self.boxes.next += 1;
                self.assign_meaning(
                    target,
                    Meaning::CharacterCode(u32::from(index)),
                    true,
                    origin,
                )?;
                self.assign_box(index, None, true, origin)
            }
            Command::Setbox => {
                let index = self.scan_box_index(origin)?;
                self.consume_optional_equals()?;
                if self.alignment_display_waiting() || self.callbacks.accent_assignment {
                    let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            if self.callbacks.accent_assignment {
                                "setbox is not allowed between an accent and its base character"
                            } else {
                                "setbox is not allowed after an alignment inside a display"
                            },
                        )
                    })?;
                    self.report_math_error(MathError::ImproperSetbox, recovery, origin)?;
                    return self.complete_assignment();
                }
                let token = self
                    .next_nonspace_nonrelax()?
                    .ok_or_else(|| self.source_map.error(origin, "missing box after setbox"))?;
                // prefixed_command completes a constructed box at its opening,
                // before everybox/body execution. Copy/extraction completes here.
                let previous_context = self.callbacks.box_assignment;
                self.callbacks.box_assignment = true;
                let value = self.read_box_specification(
                    token,
                    BoxContext::Set {
                        index,
                        global: self.effective_global(global),
                    },
                );
                let unopened = self.callbacks.box_assignment;
                self.callbacks.box_assignment = previous_context;
                match value? {
                    BoxSpec::Value(value, shift) => {
                        debug_assert_eq!(shift, 0, "box specification cannot be shifted");
                        self.assign_box(index, Some(value), global, origin)?;
                    }
                    BoxSpec::Void => self.assign_box(index, None, global, origin)?,
                    BoxSpec::Missing => {}
                }
                if unopened {
                    self.complete_assignment()?;
                }
                Ok(())
            }
            Command::Wd | Command::Ht | Command::Dp => self.assign_box_dimension(command, origin),
            Command::Prevdepth => {
                self.consume_optional_equals()?;
                let value = self.read_dimension(origin)?;
                if self.boxes.active.is_empty() && !self.runtime.native_bootstrap {
                    self.set_source_prevdepth(value);
                    return Ok(());
                }
                self.vertical_builder(origin)?.prevdepth = value;
                Ok(())
            }
            Command::Spacefactor => {
                self.require_builder_axis(true, origin)?;
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                if !(1..=32_767).contains(&value) {
                    return self.recover_integer_range_error(
                        IntegerRangeError::SpaceFactor(value),
                        origin,
                    );
                }
                self.boxes
                    .active
                    .last_mut()
                    .expect("horizontal builder checked")
                    .spacefactor = value;
                Ok(())
            }
            Command::Sfcode => {
                let index = self.read_integer(origin)?;
                let character =
                    self.character_table_index(CodeTable::SpaceFactor, index, origin)?;
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                let value = self.checked_code_value(CodeTable::SpaceFactor, value, origin)?;
                let global = self.effective_global(global);
                self.assign_equivalent(
                    SavedKey::Sfcode(character),
                    global,
                    origin,
                    value,
                    |engine, &value| {
                        let previous = engine.sfcode(character);
                        (SavedValue::Sfcode(character, previous), previous != value)
                    },
                    |engine, value| engine.restore_sfcode(character, value),
                )
            }
            Command::Hbox
            | Command::Vbox
            | Command::Vtop
            | Command::Vsplit
            | Command::Box
            | Command::Copy
            | Command::Lastbox
            | Command::Raise
            | Command::Lower
            | Command::Moveleft
            | Command::Moveright => {
                if let Some((value, shift)) =
                    self.read_box_command(command, origin, BoxContext::Append)?
                {
                    self.emit_box(value, shift, origin)?;
                }
                Ok(())
            }
            Command::Unhbox
            | Command::Unhcopy
            | Command::Unvbox
            | Command::Unvcopy
            | Command::Pagediscards
            | Command::Splitdiscards => self.unpackage_box(command, origin),
            Command::Begin(direction) | Command::End(direction) => {
                self.require_builder_axis(true, origin)?;
                let after = matches!(command, Command::End(_));
                if self.count_value(super::parameters::TEXXET_STATE) <= 0 {
                    return self.report_disabled_direction(direction.marker(after), origin);
                }
                self.boxes.has_direction_nodes = true;
                self.append_box_node_raw(
                    BoxNode::MathBoundary {
                        width: 0,
                        after,
                        direction: Some(direction),
                        origin,
                    },
                    origin,
                )
            }
            Command::Discretionary | Command::DiscretionaryHyphen => {
                self.execute_discretionary(command, origin)
            }
            Command::Kern => {
                let width = self.read_dimension(origin)?;
                self.append_box_node(
                    BoxNode::Kern {
                        width,
                        kind: KernKind::Explicit,
                        origin,
                    },
                    origin,
                )
            }
            Command::Penalty => {
                if self.boxes.active.is_empty() && self.runtime.native_bootstrap {
                    return Err(self.source_map.error(
                        origin,
                        "penalty requires an active restricted TeX list; page building is not implemented",
                    ));
                }
                let value = self.scan_integer(origin)?;
                let penalty = BoxNode::Penalty { value, origin };
                if self.in_source_math() {
                    return self.append_source_math_passthrough(penalty, origin);
                }
                self.append_box_node(penalty, origin)?;
                self.request_page_build();
                Ok(())
            }
            Command::ItalicCorrection => {
                self.require_builder_axis(true, origin)?;
                let amount = match self
                    .current_box_nodes()
                    .and_then(|nodes| nodes.last())
                    .map(BoxNode::physical_tail)
                {
                    Some(BoxNode::Glyph(glyph)) => Some(glyph.italic),
                    _ => None,
                };
                // WEB creates an explicit node even when a glyph's italic
                // correction is zero. It still affects lastnodetype, unkern,
                // paragraph break legality and leading-node pruning.
                if let Some(amount) = amount {
                    self.append_box_node(
                        BoxNode::Kern {
                            width: amount,
                            kind: KernKind::Explicit,
                            origin,
                        },
                        origin,
                    )?;
                }
                Ok(())
            }
            Command::Hskip | Command::Vskip => {
                self.require_builder_axis(command == Command::Hskip, origin)?;
                let spec = self.read_measurement(RegisterKind::Skip, origin)?;
                self.append_box_node(BoxNode::glue(spec, origin), origin)
            }
            Command::Vrule | Command::Hrule => self.append_rule(command, origin),
            Command::Hfil
            | Command::Hfill
            | Command::Hss
            | Command::Hfilneg
            | Command::Vfil
            | Command::Vfill
            | Command::Vss
            | Command::Vfilneg => {
                let horizontal = matches!(
                    command,
                    Command::Hfil | Command::Hfill | Command::Hss | Command::Hfilneg
                );
                self.require_builder_axis(horizontal, origin)?;
                let spec = command.fixed_glue().expect("fixed skip command");
                self.append_box_node(BoxNode::glue(spec, origin), origin)
            }
            _ => Err(self
                .source_map
                .error(origin, "box conditional used as an executable command")),
        }
    }

    fn assign_box_dimension(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let index = self.read_box_index(origin)?;
        self.consume_optional_equals()?;
        let dimension = self.read_dimension(origin)?;
        let Some(old) = self.boxes.registers.get(&index).cloned() else {
            return Ok(());
        };
        let mut value = (*old).clone();
        match command {
            Command::Wd => value.width = dimension,
            Command::Ht => value.height = dimension,
            _ => value.depth = dimension,
        }
        let value = Rc::new(value);
        // Intimate assignments do not save a new register value. Saved headers
        // referring to this same box see the mutation; unrelated outer boxes do
        // not. Copy headers are distinct even when their child lists are shared.
        for previous in self.saves.saved_boxes_mut() {
            if Rc::ptr_eq(previous, &old) {
                *previous = Rc::clone(&value);
            }
        }
        self.boxes.registers.insert(index, value);
        Ok(())
    }

    pub(super) fn read_box_specification(
        &mut self,
        token: TexToken,
        context: BoxContext,
    ) -> Result<BoxSpec, CompileError> {
        let command = match self.primitive_meaning(token.kind) {
            Some(Primitive::Box(command)) if command.box_specification() => command,
            _ => {
                self.recover_box_specification(token)?;
                return Ok(BoxSpec::Missing);
            }
        };
        match self.read_box_command(command, token.origin, context)? {
            Some((value, shift)) => Ok(BoxSpec::Value(value, shift)),
            None => Ok(BoxSpec::Void),
        }
    }

    fn read_box_command(
        &mut self,
        command: Command,
        origin: Origin,
        context: BoxContext,
    ) -> Result<Option<(Rc<TexBox>, i64)>, CompileError> {
        if self.boxes.scanner_depth >= MAX_BOX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "box specification nesting depth exceeded"));
        }
        self.boxes.scanner_depth += 1;
        let result = self.read_box_command_inner(command, origin, context);
        self.boxes.scanner_depth -= 1;
        result
    }

    fn read_box_command_inner(
        &mut self,
        command: Command,
        origin: Origin,
        context: BoxContext,
    ) -> Result<Option<(Rc<TexBox>, i64)>, CompileError> {
        match command {
            Command::Hbox | Command::Vbox | Command::Vtop => {
                let kind = match command {
                    Command::Hbox => BoxKind::Horizontal,
                    Command::Vbox => BoxKind::Vertical,
                    _ => BoxKind::Top,
                };
                Ok(Some((self.build_box(kind, origin, context)?, 0)))
            }
            Command::Box | Command::Copy => {
                let index = self.read_box_index(origin)?;
                let value = self.extract_box(index, command == Command::Copy);
                value
                    .map(|value| {
                        let value = if command == Command::Copy {
                            self.snapshot_alignment_box(value, origin)?
                        } else {
                            value
                        };
                        Ok((value, 0))
                    })
                    .transpose()
            }
            Command::Vsplit => self
                .split_box(origin)
                .map(|value| value.map(|value| (value, 0))),
            Command::Lastbox => {
                if self.in_source_math() {
                    if let Some(recovery) = self.runtime.active_error_recovery() {
                        self.report_math_error(MathError::LastBox, recovery, origin)?;
                    } else {
                        return Err(self.source_map.error(
                            origin,
                            format!(
                                "You can't use `{}lastbox' in {} mode",
                                self.escape_prefix(),
                                self.semantic_mode().name(),
                            ),
                        ));
                    }
                    return Ok(None);
                }
                let nodes = if let Some(id) = self.current_alignment_tail() {
                    self.alignment_tail_nodes_mut(id)
                } else if let Some(builder) = self.boxes.active.last_mut() {
                    &mut builder.nodes
                } else {
                    if self.page.output_active {
                        return Ok(self.output_lastbox().map(|value| (value, 0)));
                    }
                    match self.page.builder.pending_tail() {
                        None => self.recover_page_removal(Primitive::Box(command), origin)?,
                        Some(BoxNode::Box { value, .. }) if !value.unresolved_alignment => {
                            let value = Rc::clone(value);
                            self.page.builder.pop_pending_tail();
                            return Ok(Some((value, 0)));
                        }
                        Some(_) => {}
                    }
                    return Ok(None);
                };
                let node = take_effective_tail(
                    nodes,
                    |node| matches!(node, BoxNode::Box { value, .. } if !value.unresolved_alignment),
                );
                Ok(match node {
                    Some(BoxNode::Box { value, .. }) => Some((value, 0)),
                    _ => None,
                })
            }
            Command::Raise | Command::Lower | Command::Moveleft | Command::Moveright => {
                let horizontal = matches!(command, Command::Raise | Command::Lower);
                if !(horizontal && self.in_source_math()) {
                    self.require_builder_axis(horizontal, origin)?;
                }
                let amount = self.read_dimension(origin)?;
                let next = self
                    .next_nonspace_nonrelax()?
                    .ok_or_else(|| self.source_map.error(origin, "missing shifted box"))?;
                let shift = if matches!(command, Command::Raise | Command::Moveleft) {
                    -amount
                } else {
                    amount
                };
                match self.read_box_specification(
                    next,
                    BoxContext::Shift {
                        horizontal,
                        amount: shift,
                    },
                )? {
                    BoxSpec::Value(value, previous) => {
                        let shift = self.box_sum(previous, shift, origin)?;
                        Ok(Some((value, shift)))
                    }
                    BoxSpec::Void | BoxSpec::Missing => Ok(None),
                }
            }
            _ => Err(self
                .source_map
                .error(origin, "expected a box specification")),
        }
    }

    fn split_box(&mut self, origin: Origin) -> Result<Option<Rc<TexBox>>, CompileError> {
        let index = self.read_box_index(origin)?;
        if !self.measurement_keyword("to", origin)? {
            self.recover_vsplit_error(VsplitError::MissingTo, origin)?;
        }
        let target = self.read_dimension(origin)?;
        self.reset_split_marks();
        self.boxes.split_discards.clear();
        let Some(source) = self.boxes.registers.get(&index).cloned() else {
            return Ok(None);
        };
        if source.kind == BoxKind::Horizontal {
            self.recover_vsplit_error(VsplitError::HorizontalBox, origin)?;
            return Ok(None);
        }
        let max_depth = self
            .measurement_value(RegisterKind::Dimen, super::parameters::SPLIT_MAX_DEPTH)
            .width;
        let selection = self.vertical_break(&source.nodes, target, max_depth, origin)?;
        let split = selection.at;
        // Repacking creates new list headers without changing the original
        // immutable nodes. Bound repeated copying/splitting as well as input.
        let work = source.nodes.len() + 1;
        if work > MAX_NODE_WORK.saturating_sub(self.boxes.node_work) {
            return Err(self
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        self.boxes.node_work += work;
        let mut prefix = Vec::new();
        prefix.try_reserve_exact(split).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate split box list")
        })?;
        prefix.extend(source.nodes[..split].iter().cloned());
        selection.make_shrink_finite(0, &mut prefix);
        for node in &prefix {
            if let BoxNode::Mark {
                class,
                tokens,
                origin,
            } = node
            {
                self.record_split_mark(*class, Rc::clone(tokens), *origin)?;
            }
        }
        let mut first = split;
        let mut leading_marks = 0;
        let save_discards = self.count_value(super::parameters::SAVING_VDISCARDS) > 0;
        while let Some(node) = source.nodes.get(first) {
            match node {
                BoxNode::Mark { .. }
                | BoxNode::Insertion { .. }
                | BoxNode::DeferredOutput(_)
                | BoxNode::Special(_)
                | BoxNode::PdfGraphics { .. }
                | BoxNode::PdfSavePos { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::Language { .. }
                | BoxNode::Image { .. } => leading_marks += 1,
                BoxNode::Glue { .. } | BoxNode::Kern { .. } | BoxNode::Penalty { .. } => {
                    if save_discards {
                        self.boxes.split_discards.try_reserve(1).map_err(|_| {
                            self.source_map
                                .error(origin, "could not allocate split discards")
                        })?;
                        let mut saved = node.clone();
                        selection.make_shrink_finite(first, std::slice::from_mut(&mut saved));
                        self.boxes.split_discards.push(saved);
                    }
                }
                _ => break,
            }
            first += 1;
        }
        let remainder = if first == source.nodes.len() && leading_marks == 0 {
            None
        } else {
            let has_box = first < source.nodes.len();
            let count = source.nodes.len() - first + leading_marks + usize::from(has_box);
            if count > MAX_LIST_NODES {
                return Err(self
                    .source_map
                    .error(origin, "box list node budget exceeded"));
            }
            let mut nodes = Vec::new();
            nodes.try_reserve_exact(count).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate remaining box list")
            })?;
            nodes.extend(
                source.nodes[split..first]
                    .iter()
                    .filter(|node| {
                        matches!(
                            node,
                            BoxNode::Mark { .. }
                                | BoxNode::Insertion { .. }
                                | BoxNode::DeferredOutput(_)
                                | BoxNode::Special(_)
                                | BoxNode::PdfGraphics { .. }
                                | BoxNode::PdfSavePos { .. }
                                | BoxNode::PdfObject { .. }
                                | BoxNode::PdfLink { .. }
                                | BoxNode::Language { .. }
                                | BoxNode::Image { .. }
                        )
                    })
                    .cloned(),
            );
            if has_box {
                let first_height = match &source.nodes[first] {
                    BoxNode::Box { value, .. } => value.height,
                    BoxNode::Rule { height, .. } => height.unwrap_or(0),
                    BoxNode::Glyph(glyph) => {
                        return Err(self.source_map.error(
                            glyph.origin,
                            "glyph nodes cannot be pruned as a vertical TeX list",
                        ));
                    }
                    _ => unreachable!("discardable top nodes pruned"),
                };
                let mut top_skip =
                    self.measurement_value(RegisterKind::Skip, super::parameters::SPLIT_TOP_SKIP);
                top_skip.width = if top_skip.width > first_height {
                    self.box_sum(top_skip.width, -first_height, origin)?
                } else {
                    0
                };
                nodes.push(BoxNode::parameter_glue(
                    GlueParameter::SplitTop,
                    top_skip,
                    origin,
                ));
            }
            let start = nodes.len();
            nodes.extend(source.nodes[first..].iter().cloned());
            selection.make_shrink_finite(first, &mut nodes[start..]);
            Some(self.pack_vertical_nodes(nodes, Packing::Natural, MAX_DIMENSION, origin)?)
        };
        let result = self.pack_vertical_nodes(prefix, Packing::To(target), max_depth, origin)?;
        // WEB preserves eq_level: a local replacement restores its independent
        // outer box, whereas an inherited global register stays split on unsave.
        self.replace_box_preserving_level(index, remainder);
        Ok(Some(result))
    }

    pub(super) fn append_mark_node(
        &mut self,
        class: u16,
        tokens: Rc<[TexToken]>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let node = BoxNode::Mark {
            class,
            tokens,
            origin,
        };
        if self.in_source_math() {
            return self.append_source_math_passthrough(node, origin);
        }
        if self.boxes.active.is_empty() && self.runtime.native_bootstrap {
            return Err(self.source_map.error(
                origin,
                "mark requires a restricted TeX list; unrestricted page marks are not implemented",
            ));
        }
        self.append_box_node(node, origin)
    }

    pub(super) fn pack_horizontal_nodes(
        &mut self,
        nodes: Vec<BoxNode>,
        packing: Packing,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        self.pack_nodes(
            BoxKind::Horizontal,
            nodes,
            packing,
            0,
            PackingContext::Box,
            origin,
        )
    }

    pub(super) fn pack_vertical_nodes(
        &mut self,
        nodes: Vec<BoxNode>,
        packing: Packing,
        max_depth: i64,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        self.pack_nodes(
            BoxKind::Vertical,
            nodes,
            packing,
            max_depth,
            PackingContext::Box,
            origin,
        )
    }

    fn pack_nodes(
        &mut self,
        kind: BoxKind,
        nodes: Vec<BoxNode>,
        packing: Packing,
        max_depth: i64,
        context: PackingContext,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        self.layout_box(
            Builder {
                mode_entry: Default::default(),
                kind,
                paragraph: false,
                adjusted_marks: false,
                nodes,
                word: Default::default(),
                word_left_boundary: true,
                language: 0,
                prevdepth: IGNORE_DEPTH,
                prev_graf: 0,
                spacefactor: 1_000,
                body_depth: 0,
                packing_max_depth: max_depth,
            },
            packing,
            max_depth,
            context,
            origin,
        )
        .map(Rc::new)
    }

    pub(super) fn build_math_vcenter(
        &mut self,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        if self.boxes.active.len() >= MAX_BOX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "vcenter/box nesting depth exceeded"));
        }
        let packing = if self.measurement_keyword("to", origin)? {
            Packing::To(self.read_dimension(origin)?)
        } else if self.measurement_keyword("spread", origin)? {
            Packing::Spread(self.read_dimension(origin)?)
        } else {
            Packing::Natural
        };
        let boundary = self.group_depth();
        self.begin_group(GroupEntry::Vcenter(packing), origin)?;
        // scan_spec installs group 12 before expanding its left-brace scan;
        // the independent vertical nest and everyvbox start only afterwards.
        self.scan_math_construction_brace(origin)?;
        self.normal_source_paragraph(origin)?;
        let suspended = self.suspend_source_math();
        let result = (|| {
            self.boxes.active.push(Builder {
                mode_entry: self.current_mode_entry(),
                kind: BoxKind::Vertical,
                paragraph: false,
                adjusted_marks: false,
                nodes: Vec::new(),
                word: Default::default(),
                word_left_boundary: true,
                language: 0,
                prevdepth: IGNORE_DEPTH,
                prev_graf: 0,
                spacefactor: 1000,
                body_depth: boundary + 1,
                packing_max_depth: MAX_DIMENSION,
            });
            self.replay_token_hook(40031, origin)?;
            self.read_box_body(BoxKind::Vertical, boundary, origin)?;
            let builder = self.boxes.active.pop().expect("vcenter body builder");
            // WEB vcenter uses vpack, whose depth is unconstrained. Explicit
            // vboxes instead use vpackage with box_max_depth; confusing these
            // changes the total size of a vcenter constructed with `to`.
            self.pack_box(builder, packing, MAX_DIMENSION, origin)
                .map(Rc::new)
        })();
        let unfinished_math = self.in_source_math();
        self.restore_source_math(suspended);
        if unfinished_math && result.is_ok() {
            return Err(self
                .source_map
                .error(origin, "unfinished math inside vcenter"));
        }
        result
    }

    fn build_box(
        &mut self,
        kind: BoxKind,
        origin: Origin,
        context: BoxContext,
    ) -> Result<Rc<TexBox>, CompileError> {
        if self.boxes.active.len() >= MAX_BOX_DEPTH {
            return Err(self.source_map.error(origin, "box nesting depth exceeded"));
        }
        let packing = if self.measurement_keyword("to", origin)? {
            Packing::To(self.read_dimension(origin)?)
        } else if self.measurement_keyword("spread", origin)? {
            Packing::Spread(self.read_dimension(origin)?)
        } else {
            Packing::Natural
        };
        let boundary = self.group_depth();
        // WEB uses adjusted_hbox_group for hboxes appended in vertical mode.
        let adjusted_marks = kind == BoxKind::Horizontal
            && matches!(context, BoxContext::Append | BoxContext::Shift { .. })
            && !self.in_source_math()
            && self
                .boxes
                .active
                .last()
                .is_none_or(|parent| parent.kind != BoxKind::Horizontal);
        // TeX's scan_spec installs the group before scanning the left brace.
        self.begin_group(
            GroupEntry::Box {
                kind,
                context,
                packing,
                adjusted: adjusted_marks,
            },
            origin,
        )?;
        let opening = self.next_nonspace_nonrelax()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing opening brace for box")
        })?;
        self.require_left_brace(opening)?;
        // Packing dimensions and the opening token were scanned in the outer
        // mode. Only the box body enters an independent restricted nest.
        let suspended_math = self.suspend_source_math();
        let restore_math = suspended_math.is_some();
        let result = (|| {
            if kind != BoxKind::Horizontal && !self.runtime.native_bootstrap {
                self.normal_source_paragraph(opening.origin)?;
            }
            self.boxes.active.push(Builder {
                mode_entry: self.current_mode_entry(),
                kind,
                paragraph: false,
                adjusted_marks,
                nodes: Vec::new(),
                word: Default::default(),
                word_left_boundary: true,
                language: 0,
                prevdepth: IGNORE_DEPTH,
                prev_graf: 0,
                spacefactor: 1_000,
                body_depth: boundary + 1,
                packing_max_depth: self.measurement_value(RegisterKind::Dimen, 40013).width,
            });
            let hook = if kind == BoxKind::Horizontal {
                40030
            } else {
                40031
            };
            self.replay_token_hook(hook, origin)?;
            if self.callbacks.box_assignment {
                self.callbacks.box_assignment = false;
                self.complete_assignment()?;
            }
            self.read_box_body(kind, boundary, origin)?;
            let builder = self.boxes.active.pop().expect("active box body exists");
            let boxmaxdepth = builder.packing_max_depth;
            self.pack_box(builder, packing, boxmaxdepth, origin)
                .map(Rc::new)
        })();
        let unfinished_math = restore_math && self.in_source_math();
        self.restore_source_math(suspended_math);
        if unfinished_math && result.is_ok() {
            return Err(self
                .source_map
                .error(origin, "unfinished math formula inside a box"));
        }
        result
    }

    pub(super) fn read_box_body(
        &mut self,
        _kind: BoxKind,
        boundary: usize,
        origin: Origin,
    ) -> Result<Origin, CompileError> {
        loop {
            self.run_text()?;
            let token = self
                .next()?
                .ok_or_else(|| self.source_map.error(origin, "unclosed box body"))?;
            if self.group_depth() == boundary {
                if !matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup)) {
                    return Err(self
                        .source_map
                        .error(token.origin, "box body closed with an incompatible group"));
                }
                return Ok(token.origin);
            }
            self.consume_restricted_list_token(token)?;
        }
    }

    /// The ordinary box reader and a live alignment cell use the same text
    /// shaping and spacing path. The current semantic nest decides spacing;
    /// an enclosing vertical box can contain a restricted horizontal cell.
    pub(super) fn consume_restricted_list_token(
        &mut self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup) => {}
            TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => {
                self.require_builder_axis(true, token.origin)?;
                self.append_box_character(character, token.origin)?;
            }
            TexTokenKind::Space => {
                if self
                    .boxes
                    .active
                    .last()
                    .is_some_and(|builder| builder.kind == BoxKind::Horizontal)
                {
                    let factor = self
                        .boxes
                        .active
                        .last()
                        .expect("active space builder")
                        .spacefactor;
                    let space = self.box_space_node(factor, token.origin)?;
                    self.append_box_node(space, token.origin)?;
                }
            }
            TexTokenKind::Control(id) if self.name(id) == "par" => {
                self.flush_box_word(token.origin)?;
            }
            TexTokenKind::Control(id) if self.name(id) == " " => {
                self.require_builder_axis(true, token.origin)?;
                let space = self.box_space_node(1_000, token.origin)?;
                self.append_box_node(space, token.origin)?;
            }
            TexTokenKind::Control(id) => {
                return Err(self.source_map.error(
                    token.origin,
                    format!(
                        "unsupported command \\{} in a restricted TeX box",
                        self.name(id)
                    ),
                ));
            }
            _ => {
                return Err(self
                    .source_map
                    .error(token.origin, "unsupported token in a restricted TeX box"));
            }
        }
        Ok(())
    }

    fn read_discretionary_fragment(
        &mut self,
        part: DiscretionaryPart,
        origin: Origin,
    ) -> Result<Rc<[BoxNode]>, CompileError> {
        if self.boxes.active.len() >= MAX_BOX_DEPTH {
            return Err(self
                .source_map
                .error(origin, "discretionary/box nesting depth exceeded"));
        }
        let boundary = self.group_depth();
        self.begin_group(GroupEntry::Discretionary(part), origin)?;
        let opening = self.next_nonspace_nonrelax()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing discretionary fragment")
        })?;
        self.require_left_brace(opening)?;
        let suspended = self.suspend_source_math();
        self.boxes.active.push(Builder {
            mode_entry: self.current_mode_entry(),
            kind: BoxKind::Horizontal,
            paragraph: false,
            adjusted_marks: false,
            nodes: Vec::new(),
            word: Default::default(),
            word_left_boundary: true,
            language: 0,
            prevdepth: IGNORE_DEPTH,
            prev_graf: 0,
            spacefactor: 1_000,
            body_depth: boundary + 1,
            packing_max_depth: self.measurement_value(RegisterKind::Dimen, 40013).width,
        });
        let close = self.read_box_body(BoxKind::Horizontal, boundary, origin);
        self.restore_source_math(suspended);
        let close = close?;
        let mut nodes = self
            .boxes
            .active
            .pop()
            .expect("discretionary fragment")
            .nodes;
        if let Some(first) = nodes.iter().position(|node| {
            !matches!(
                node,
                BoxNode::Glyph(_)
                    | BoxNode::Box { .. }
                    | BoxNode::Rule { .. }
                    | BoxNode::Kern { .. }
            )
        }) {
            self.recover_discretionary_list(&nodes[first..], close)?;
            nodes.truncate(first);
        }
        if matches!(part, DiscretionaryPart::Replace) {
            if self.in_source_math() && !nodes.is_empty() {
                let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                    self.source_map
                        .error(close, "math discretionary replacement must be empty")
                })?;
                self.report_math_error(MathError::IllegalDiscretionary, recovery, close)?;
                nodes.clear();
            } else if nodes.len() > 255 {
                return Err(self.source_map.error(
                    origin,
                    "discretionary replacement exceeds TeX's 255-node limit",
                ));
            }
        }
        self.discretionary_dimensions(&nodes, origin)?;
        Ok(nodes.into())
    }

    fn execute_discretionary(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        use DiscretionaryPart::{Post, Pre, Replace};
        let hyphen = command == Command::DiscretionaryHyphen;
        let node = BoxNode::Discretionary {
            pre: if hyphen {
                self.source_font_hyphen_glyph(
                    self.fonts.current,
                    origin,
                    Self::report_missing_character,
                )?
                .map_or_else(|| Rc::from([]), |glyph| Rc::from([BoxNode::Glyph(glyph)]))
            } else {
                Rc::from([])
            },
            post: Rc::from([]),
            replace: Rc::from([]),
            origin,
        };
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)?;
        } else {
            self.require_builder_axis(true, origin)?;
            self.append_box_node(node, origin)?;
        }
        if hyphen {
            return Ok(());
        }
        for part in [Pre, Post, Replace] {
            let nodes = self.read_discretionary_fragment(part, origin)?;
            let tail = if self.in_source_math() {
                self.source_math_box_tail_mut()
            } else {
                self.boxes
                    .active
                    .last_mut()
                    .and_then(|builder| builder.nodes.last_mut())
            };
            let Some(BoxNode::Discretionary {
                pre, post, replace, ..
            }) = tail
            else {
                return Err(self.source_map.error(
                    origin,
                    "discretionary arguments changed their construction list",
                ));
            };
            match part {
                Pre => *pre = nodes,
                Post => *post = nodes,
                Replace => *replace = nodes,
            }
        }
        Ok(())
    }

    fn box_adjustment_allowed(&self, command: Command) -> bool {
        match command {
            Command::Raise | Command::Lower => {
                self.in_source_math()
                    || self
                        .boxes
                        .active
                        .last()
                        .is_some_and(|builder| builder.kind == BoxKind::Horizontal)
            }
            Command::Moveleft | Command::Moveright => {
                !self.in_source_math()
                    && (self
                        .boxes
                        .active
                        .last()
                        .is_some_and(|builder| builder.kind != BoxKind::Horizontal)
                        || (self.boxes.active.is_empty() && !self.runtime.native_bootstrap))
            }
            _ => true,
        }
    }

    fn require_builder_axis(&self, horizontal: bool, origin: Origin) -> Result<(), CompileError> {
        if self.in_source_math() {
            return Err(self.source_map.error(
                origin,
                "this box-list operation requires horizontal or vertical mode, not math mode",
            ));
        }
        match self.boxes.active.last() {
            Some(builder) if (builder.kind == BoxKind::Horizontal) == horizontal => Ok(()),
            Some(_) => Err(self.source_map.error(
                origin,
                if horizontal {
                    "horizontal operation requires horizontal TeX mode"
                } else {
                    "vertical operation requires vertical TeX mode"
                },
            )),
            None if !horizontal && !self.runtime.native_bootstrap => Ok(()),
            None => Err(self.source_map.error(
                origin,
                "rule, kern, glue, or unpacking requires an active TeX box",
            )),
        }
    }

    fn vertical_builder(&mut self, origin: Origin) -> Result<&mut Builder, CompileError> {
        self.require_builder_axis(false, origin)?;
        Ok(self
            .boxes
            .active
            .last_mut()
            .expect("vertical builder checked"))
    }

    pub(super) fn append_box_node(
        &mut self,
        node: BoxNode,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.flush_box_word(origin)?;
        self.append_box_node_raw(node, origin)
    }

    pub(super) fn box_space_node(
        &self,
        factor: i64,
        origin: Origin,
    ) -> Result<BoxNode, CompileError> {
        let extended =
            self.measurement_value(RegisterKind::Skip, GlueParameter::ExtraSpace.index());
        if factor >= 2_000 && nonzero_glue(extended) {
            return Ok(BoxNode::parameter_glue(
                GlueParameter::ExtraSpace,
                extended,
                origin,
            ));
        }
        let custom = self.measurement_value(RegisterKind::Skip, GlueParameter::Space.index());
        let is_custom = nonzero_glue(custom);
        let mut spec = if is_custom {
            custom
        } else {
            self.box_font_space()
        };
        if factor >= 2_000 {
            spec.width = self.box_sum(spec.width, self.box_font_extra_space(), origin)?;
        }
        spec.stretch.amount = self.box_scaled_flex(spec.stretch.amount, factor, 1_000, origin)?;
        spec.shrink.amount = self.box_scaled_flex(spec.shrink.amount, 1_000, factor, origin)?;
        Ok(if is_custom && factor == 1_000 {
            BoxNode::parameter_glue(GlueParameter::Space, spec, origin)
        } else {
            BoxNode::glue(spec, origin)
        })
    }

    fn box_scaled_flex(
        &self,
        value: i64,
        numerator: i64,
        denominator: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let result = i128::from(value) * i128::from(numerator) / i128::from(denominator);
        i64::try_from(result)
            .ok()
            .filter(|value| (-MAX_DIMENSION..=MAX_DIMENSION).contains(value))
            .ok_or_else(|| self.source_map.error(origin, "spacefactor glue overflow"))
    }

    pub(super) fn append_box_node_raw(
        &mut self,
        node: BoxNode,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let Some(node) = self.append_alignment_tail(node, origin)? else {
            return Ok(());
        };
        if self.boxes.active.is_empty() && !self.runtime.native_bootstrap {
            return self.enqueue_source_node(node, origin);
        }
        let Some(builder) = self.boxes.active.last_mut() else {
            return Err(self
                .source_map
                .error(origin, "list node requires an active TeX box"));
        };
        if builder.nodes.len() >= MAX_LIST_NODES || self.boxes.node_work >= MAX_NODE_WORK {
            return Err(self
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        self.boxes.node_work += 1;
        builder.nodes.push(node);
        Ok(())
    }

    /// WEB hpack migrates immediate nodes only. A nested hbox remains opaque;
    /// an adjustment contributes its already-built vertical list in order.
    pub(super) fn collect_box_adjustments(
        &mut self,
        value: Rc<TexBox>,
        origin: Origin,
    ) -> Result<MigratedBox, CompileError> {
        if !value.nodes.iter().any(|node| {
            matches!(
                node,
                BoxNode::Mark { .. } | BoxNode::Adjustment { .. } | BoxNode::Insertion { .. }
            )
        }) {
            return Ok(MigratedBox {
                value,
                before: Vec::new(),
                after: Vec::new(),
            });
        }
        let (before_count, after_count) = value
            .nodes
            .iter()
            .try_fold((0_usize, 0_usize), |(before, after), node| match node {
                BoxNode::Adjustment {
                    value, pre: true, ..
                } => Some((before.checked_add(value.nodes.len())?, after)),
                BoxNode::Adjustment { value, .. } => {
                    Some((before, after.checked_add(value.nodes.len())?))
                }
                BoxNode::Mark { .. } | BoxNode::Insertion { .. } => {
                    Some((before, after.checked_add(1)?))
                }
                _ => Some((before, after)),
            })
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "adjustment migration node budget exceeded")
            })?;
        let count = before_count.checked_add(after_count).ok_or_else(|| {
            self.source_map
                .error(origin, "adjustment migration node budget exceeded")
        })?;
        let work = value.nodes.len().saturating_add(count);
        if count > MAX_LIST_NODES || work > MAX_NODE_WORK.saturating_sub(self.boxes.node_work) {
            return Err(self
                .source_map
                .error(origin, "adjustment migration node budget exceeded"));
        }
        self.boxes.node_work += work;
        let mut retained = Vec::new();
        let mut before = Vec::new();
        let mut migrated = Vec::new();
        retained.try_reserve_exact(value.nodes.len()).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate adjusted hbox list")
        })?;
        migrated.try_reserve_exact(after_count).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate adjustment migration list")
        })?;
        before.try_reserve_exact(before_count).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate pre-adjustment migration list")
        })?;
        for node in value.nodes.iter() {
            match node {
                BoxNode::Adjustment {
                    value, pre: true, ..
                } => before.extend(value.nodes.iter().cloned()),
                BoxNode::Adjustment { value, .. } => migrated.extend(value.nodes.iter().cloned()),
                BoxNode::Mark { .. } | BoxNode::Insertion { .. } => migrated.push(node.clone()),
                _ => retained.push(node.clone()),
            }
        }
        let mut value = value;
        let header = Rc::make_mut(&mut value);
        header.nodes = retained.into();
        header.adjusted_marks = false;
        Ok(MigratedBox {
            value,
            before,
            after: migrated,
        })
    }

    pub(super) fn emit_box(
        &mut self,
        mut value: Rc<TexBox>,
        shift: i64,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.in_source_math() {
            return self.append_source_math_box(value, shift, origin);
        }
        let (before, adjustments) = if value.adjusted_marks {
            if self.boxes.active.is_empty() && self.runtime.native_bootstrap {
                return Err(self.source_map.error(
                    origin,
                    "direct hbox adjustment migration requires a source vertical list",
                ));
            }
            let migrated = self.collect_box_adjustments(value, origin)?;
            value = migrated.value;
            (migrated.before, migrated.after)
        } else {
            (Vec::new(), Vec::new())
        };
        // pdfTeX appends pre-adjustments without changing prev_depth, then
        // append_to_vlist computes the ordinary baseline glue for the box.
        for node in before {
            self.append_box_node_raw(node, origin)?;
        }
        if self.boxes.active.is_empty() {
            if !self.runtime.native_bootstrap {
                let previous = self.source_prevdepth();
                if previous > IGNORE_DEPTH {
                    self.enqueue_source_node(
                        self.interline_glue(previous, value.height, origin),
                        origin,
                    )?;
                }
                self.set_source_prevdepth(value.depth);
                self.enqueue_source_node(
                    BoxNode::Box {
                        value,
                        shift,
                        origin,
                    },
                    origin,
                )?;
                for node in adjustments {
                    self.enqueue_source_node(node, origin)?;
                }
                self.request_page_build();
                return Ok(());
            }
            if shift != 0 {
                return Err(self
                    .source_map
                    .error(origin, "shifted boxes require an active TeX list"));
            }
            self.boxes.output.push_back(value);
            return self.queue_frontend_token("latech@boxoutput", origin);
        }
        if self
            .boxes
            .active
            .last()
            .is_some_and(|builder| builder.kind != BoxKind::Horizontal)
        {
            let previous = self.boxes.active.last().expect("builder exists").prevdepth;
            if previous > IGNORE_DEPTH {
                self.append_box_node(self.interline_glue(previous, value.height, origin), origin)?;
            }
            self.boxes
                .active
                .last_mut()
                .expect("builder exists")
                .prevdepth = value.depth;
        } else {
            self.boxes
                .active
                .last_mut()
                .expect("horizontal box builder")
                .spacefactor = 1_000;
        }
        self.append_box_node(
            BoxNode::Box {
                value,
                shift,
                origin,
            },
            origin,
        )?;
        for node in adjustments {
            self.append_box_node_raw(node, origin)?;
        }
        Ok(())
    }

    fn interline_glue(&self, previous_depth: i64, height: i64, origin: Origin) -> BoxNode {
        let baseline = self.measurement_value(RegisterKind::Skip, GlueParameter::Baseline.index());
        let gap = baseline.width - previous_depth - height;
        let limit = self.measurement_value(RegisterKind::Dimen, 40012).width;
        let (parameter, spec) = if gap < limit {
            let parameter = GlueParameter::Line;
            let spec = self.measurement_value(RegisterKind::Skip, parameter.index());
            (parameter, spec)
        } else {
            (
                GlueParameter::Baseline,
                Glue {
                    width: gap,
                    ..baseline
                },
            )
        };
        BoxNode::parameter_glue(parameter, spec, origin)
    }

    fn append_rule(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        let horizontal = command == Command::Vrule;
        self.require_builder_axis(horizontal, origin)?;
        let node = self.scan_rule(command, origin)?;
        if !horizontal {
            if self.boxes.active.is_empty() {
                self.set_source_prevdepth(IGNORE_DEPTH);
            } else {
                self.boxes
                    .active
                    .last_mut()
                    .expect("vertical rule builder")
                    .prevdepth = IGNORE_DEPTH;
            }
        } else {
            self.boxes
                .active
                .last_mut()
                .expect("horizontal rule builder")
                .spacefactor = 1_000;
        }
        self.append_box_node(node, origin)
    }

    pub(super) fn scan_rule(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<BoxNode, CompileError> {
        let horizontal = command == Command::Vrule;
        let (mut width, mut height, mut depth) = if horizontal {
            (Some(26_214), None, None)
        } else {
            (None, Some(26_214), Some(0))
        };
        for _ in 0..256 {
            if self.measurement_keyword("width", origin)? {
                width = Some(self.read_dimension(origin)?);
            } else if self.measurement_keyword("height", origin)? {
                height = Some(self.read_dimension(origin)?);
            } else if self.measurement_keyword("depth", origin)? {
                depth = Some(self.read_dimension(origin)?);
            } else {
                return Ok(BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                });
            }
        }
        Err(self
            .source_map
            .error(origin, "rule dimension keyword budget exceeded"))
    }

    fn unpackage_box(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        let horizontal = matches!(command, Command::Unhbox | Command::Unhcopy);
        if !(horizontal && self.in_source_math()) {
            self.require_builder_axis(horizontal, origin)?;
        }
        let discards = match command {
            Command::Pagediscards => Some(&mut self.page.builder.discards),
            Command::Splitdiscards => Some(&mut self.boxes.split_discards),
            _ => None,
        };
        if let Some(discards) = discards {
            for node in std::mem::take(discards) {
                self.append_box_node_raw(node, origin)?;
            }
            return Ok(());
        }
        // TeX accepts a void register even in math mode. An allocated
        // empty box still has a list type and must pass the mode check.
        let index = self.read_box_index(origin)?;
        let Some(existing) = self.boxes.registers.get(&index) else {
            return Ok(());
        };
        if self.in_source_math() || (existing.kind == BoxKind::Horizontal) != horizontal {
            return self.recover_incompatible_unbox(origin);
        }
        let copy = matches!(command, Command::Unhcopy | Command::Unvcopy);
        if existing.alignment_tail.is_some() && !copy {
            return Err(self.source_map.error(origin, "destructively unpacking a live shifted alignment rule wrapper is not yet implemented"));
        }
        let value = self.extract_box(index, copy).expect("box presence checked");
        let value = if copy {
            self.snapshot_alignment_box(value, origin)?
        } else {
            value
        };
        for node in value.nodes.iter() {
            if !matches!(
                node,
                BoxNode::Kern {
                    kind: KernKind::LeftMargin | KernKind::RightMargin,
                    ..
                }
            ) {
                self.append_box_node(node.clone(), origin)?;
            }
        }
        Ok(())
    }

    /// Geometry of legal TeX discretionary fragments, without packing or
    /// cloning their nodes. Nested discretionary/glue/penalty/whatsit material
    /// is not permitted by TeX's discretionary scanner.
    pub(super) fn discretionary_dimensions(
        &self,
        nodes: &[BoxNode],
        origin: Origin,
    ) -> Result<(i64, i64, i64), CompileError> {
        if nodes.len() > MAX_LIST_NODES {
            return Err(self
                .source_map
                .error(origin, "discretionary fragment node limit exceeded"));
        }
        let (mut width, mut height, mut depth) = (0, 0, 0);
        for node in nodes {
            match node {
                BoxNode::Glyph(glyph) => {
                    width = self.box_sum(width, glyph.width, origin)?;
                    height = height.max(glyph.height);
                    depth = depth.max(glyph.depth);
                }
                BoxNode::Box { value, shift, .. } => {
                    width = self.box_sum(width, value.width, origin)?;
                    height = height.max(self.box_sum(value.height, -*shift, origin)?);
                    depth = depth.max(self.box_sum(value.depth, *shift, origin)?);
                }
                BoxNode::Rule {
                    width: w,
                    height: h,
                    depth: d,
                    ..
                } => {
                    width = self.box_sum(width, w.unwrap_or(0), origin)?;
                    height = height.max(h.unwrap_or(0));
                    depth = depth.max(d.unwrap_or(0));
                }
                BoxNode::Kern { width: advance, .. } => {
                    width = self.box_sum(width, *advance, origin)?;
                }
                _ => {
                    return Err(self
                        .source_map
                        .error(origin, "improper node in discretionary text"));
                }
            }
        }
        Ok((width, height, depth))
    }

    fn repair_box_directions(
        &mut self,
        nodes: &mut Vec<BoxNode>,
        origin: Origin,
    ) -> Result<(usize, usize), CompileError> {
        let mut stack = DirectionStack::default();
        let mut extra = 0;
        for node in nodes.iter_mut() {
            if let BoxNode::MathBoundary {
                width,
                origin,
                direction,
                after,
            } = *node
                && !stack.accept(direction, after)
            {
                *node = BoxNode::Kern {
                    width,
                    kind: KernKind::Explicit,
                    origin,
                };
                extra += 1;
            }
        }
        stack.append_markers(self, nodes, true, origin)?;
        Ok((stack.0.len(), extra))
    }

    pub(super) fn pack_box(
        &mut self,
        builder: Builder,
        packing: Packing,
        boxmaxdepth: i64,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        self.layout_box(builder, packing, boxmaxdepth, PackingContext::Box, origin)
    }

    fn measure_box_nodes(
        &self,
        nodes: &[BoxNode],
        horizontal: bool,
        adjusted_marks: bool,
        origin: Origin,
    ) -> Result<BoxMeasurements, CompileError> {
        let mut width = 0;
        let mut height = 0;
        let mut depth = 0;
        let mut stretch = [0_i64; 4];
        let mut shrink = [0_i64; 4];
        let mut nesting = 1;
        let mut migrated_nodes = 0;
        let mut has_boundary = false;
        for node in NoBreakNodes::new(nodes, horizontal) {
            let node = node.map_err(|(origin, message)| self.source_map.error(origin, message))?;
            match node {
                BoxNode::Glyph(glyph) => {
                    width = self.packed_sum(width, glyph.width, origin)?;
                    height = height.max(glyph.height);
                    depth = depth.max(glyph.depth);
                }
                BoxNode::Box { value, shift, .. } => {
                    nesting = nesting.max(value.nesting + 1);
                    if nesting > MAX_PACKED_BOX_DEPTH {
                        return Err(self
                            .source_map
                            .error(origin, "packed box tree nesting depth exceeded"));
                    }
                    if horizontal {
                        width = self.packed_sum(width, value.width, origin)?;
                        height = height.max(self.packed_sum(value.height, -*shift, origin)?);
                        depth = depth.max(self.packed_sum(value.depth, *shift, origin)?);
                    } else {
                        height = self.packed_sum(height, depth, origin)?;
                        height = self.packed_sum(height, value.height, origin)?;
                        depth = value.depth;
                        width = width.max(self.packed_sum(value.width, *shift, origin)?);
                    }
                }
                BoxNode::Image { image, origin } => {
                    if horizontal {
                        width = self.packed_sum(width, image.width, *origin)?;
                        height = height.max(image.height);
                        depth = depth.max(image.depth);
                    } else {
                        height = self.packed_sum(height, depth, *origin)?;
                        height = self.packed_sum(height, image.height, *origin)?;
                        depth = image.depth;
                        width = width.max(image.width);
                    }
                }
                BoxNode::Rule {
                    width: w,
                    height: h,
                    depth: d,
                    ..
                } => {
                    if horizontal {
                        width = self.packed_sum(width, w.unwrap_or(0), origin)?;
                        height = height.max(h.unwrap_or(0));
                        depth = depth.max(d.unwrap_or(0));
                    } else {
                        height = self.packed_sum(height, depth, origin)?;
                        height = self.packed_sum(height, h.unwrap_or(0), origin)?;
                        depth = d.unwrap_or(0);
                        width = width.max(w.unwrap_or(0));
                    }
                }
                BoxNode::Glue { spec, kind, .. } => {
                    if let GlueKind::Leaders(leaders) = kind {
                        let (leader_width, leader_height, leader_depth) = leaders.body.dimensions();
                        if let super::leaders::LeaderBody::Box(value) = &leaders.body {
                            nesting = nesting.max(value.nesting + 1);
                            if nesting > MAX_PACKED_BOX_DEPTH {
                                return Err(self
                                    .source_map
                                    .error(origin, "packed leader tree nesting depth exceeded"));
                            }
                        }
                        if horizontal {
                            height = height.max(leader_height);
                            depth = depth.max(leader_depth);
                        } else {
                            width = width.max(leader_width);
                        }
                    }
                    stretch[usize::from(spec.stretch.order)] = self.box_sum(
                        stretch[usize::from(spec.stretch.order)],
                        spec.stretch.amount,
                        origin,
                    )?;
                    shrink[usize::from(spec.shrink.order)] = self.box_sum(
                        shrink[usize::from(spec.shrink.order)],
                        spec.shrink.amount,
                        origin,
                    )?;
                    if horizontal {
                        width = self.packed_sum(width, spec.width, origin)?;
                    } else {
                        height = self.packed_sum(height, depth, origin)?;
                        height = self.packed_sum(height, spec.width, origin)?;
                        depth = 0;
                    }
                }
                BoxNode::Kern { width: advance, .. } => {
                    if horizontal {
                        width = self.packed_sum(width, *advance, origin)?;
                    } else {
                        height = self.packed_sum(height, depth, origin)?;
                        height = self.packed_sum(height, *advance, origin)?;
                        depth = 0;
                    }
                }
                BoxNode::MathBoundary {
                    width: advance,
                    origin,
                    ..
                } => {
                    if !horizontal {
                        return Err(self
                            .source_map
                            .error(*origin, "math boundary in vertical TeX list"));
                    }
                    has_boundary = true;
                    width = self.packed_sum(width, *advance, *origin)?;
                }
                BoxNode::Penalty { .. }
                | BoxNode::DeferredOutput(_)
                | BoxNode::Special(_)
                | BoxNode::PdfGraphics { .. }
                | BoxNode::PdfSavePos { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::Language { .. } => {}
                BoxNode::Mark { .. } => migrated_nodes += usize::from(adjusted_marks),
                BoxNode::Adjustment { value, .. } | BoxNode::Insertion { value, .. } => {
                    migrated_nodes += usize::from(adjusted_marks);
                    nesting = nesting.max(value.nesting + 1);
                    if nesting > MAX_PACKED_BOX_DEPTH {
                        return Err(self
                            .source_map
                            .error(origin, "adjustment tree nesting depth exceeded"));
                    }
                }
                BoxNode::Discretionary { .. } => {
                    unreachable!("no-break iterator expands discretionaries")
                }
            }
        }
        Ok(BoxMeasurements {
            width,
            height,
            depth,
            stretch,
            shrink,
            nesting,
            migrated_nodes,
            has_boundary,
        })
    }

    /// Fence sizing and script placement only need the natural hbox extents.
    /// Share the packer's checks and avoid cloning a list into a temporary box.
    pub(super) fn math_extents(
        &mut self,
        nodes: &[BoxNode],
        origin: Origin,
    ) -> Result<(i64, i64), CompileError> {
        let measured = self.measure_box_nodes(nodes, true, false, origin)?;
        if measured.has_boundary && self.count_value(super::parameters::TEXXET_STATE) > 0 {
            // Full packing repairs direction boundaries and emits diagnostics.
            let packed = self.math_pack(nodes.to_vec(), BoxKind::Horizontal, origin)?;
            return Ok((packed.height, packed.depth));
        }
        self.boxes.last_badness = 0;
        Ok((measured.height, measured.depth))
    }

    pub(super) fn layout_box(
        &mut self,
        mut builder: Builder,
        packing: Packing,
        boxmaxdepth: i64,
        context: PackingContext,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        let freeze_tail = self.alignment_builder_owns_tail(&builder);
        let horizontal = builder.kind == BoxKind::Horizontal;
        let BoxMeasurements {
            mut width,
            mut height,
            mut depth,
            stretch,
            shrink,
            nesting,
            migrated_nodes,
            has_boundary,
        } = self.measure_box_nodes(&builder.nodes, horizontal, builder.adjusted_marks, origin)?;
        if !horizontal && depth > boxmaxdepth {
            height = self.packed_sum(height, depth - boxmaxdepth, origin)?;
            depth = boxmaxdepth;
        }
        let natural = if horizontal { width } else { height };
        let target = match packing {
            Packing::Natural => natural,
            Packing::To(value) => value,
            Packing::Spread(value) => self.packed_sum(natural, value, origin)?,
        };
        let mut delta = self.packed_sum(target, -natural, origin)?;
        if builder.paragraph
            && delta != 0
            && self.count_value(super::parameters::PDF_ADJUST_SPACING) > 0
            && (if delta > 0 { stretch } else { shrink })[1..] == [0; 3]
        {
            let change = self
                .expand_paragraph_line(&mut builder.nodes, delta)
                .map_err(|error| self.source_map.error(origin, error.to_string()))?;
            delta = self.packed_sum(delta, -change, origin)?;
        }
        let mut glue_set = GlueSet::default();
        let mut badness = 0;
        let mut warning = None;
        if delta != 0 {
            let values = if delta > 0 { stretch } else { shrink };
            let order = (1..4).rev().find(|&order| values[order] != 0).unwrap_or(0);
            let total = values[order];
            let requested = delta.abs();
            let overfull = delta < 0 && order == 0 && requested > total;
            if order == 0 && builder.nodes.len() > migrated_nodes {
                badness = if overfull {
                    1_000_000
                } else {
                    i64::from(
                        super::line_break::badness(requested, total)
                            .expect("absolute box delta is nonnegative"),
                    )
                };
                if context != PackingContext::UnsetCell {
                    // TeX suppresses ordinary page-building warnings while
                    // packing box 255. Explicit splits still use the registers.
                    let limit = if context == PackingContext::Page {
                        Some(10_000)
                    } else {
                        self.counts
                            .get(&if horizontal { H_BADNESS } else { V_BADNESS })
                            .copied()
                    };
                    if overfull {
                        let excess = requested - total;
                        let fuzz = if context == PackingContext::Page {
                            MAX_DIMENSION
                        } else {
                            self.measurement_value(
                                RegisterKind::Dimen,
                                if horizontal { H_FUZZ } else { V_FUZZ },
                            )
                            .width
                        };
                        let beyond_fuzz = excess > fuzz;
                        if horizontal && beyond_fuzz && context == PackingContext::Box {
                            self.append_overfull_rule(&mut builder.nodes, origin)?;
                        }
                        if limit.is_some_and(|limit| beyond_fuzz || limit < 100) {
                            warning = Some(PackingProblem::Overfull(excess));
                        }
                    } else if limit.is_some_and(|limit| badness > limit) {
                        warning = Some(if delta < 0 {
                            PackingProblem::Tight(badness)
                        } else {
                            PackingProblem::Stretched(badness)
                        });
                    }
                }
            }
            if total != 0 {
                glue_set = GlueSet {
                    sign: if delta > 0 {
                        GlueSign::Stretch
                    } else {
                        GlueSign::Shrink
                    },
                    order: order as u8,
                    numerator: if overfull { total } else { requested },
                    denominator: total,
                };
            }
        }
        if horizontal {
            width = target;
        } else {
            height = target;
        }
        let (missing, extra) = if has_boundary
            && context != PackingContext::UnsetCell
            && self.count_value(super::parameters::TEXXET_STATE) > 0
        {
            self.repair_box_directions(&mut builder.nodes, origin)?
        } else {
            (0, 0)
        };
        let mut value = TexBox {
            nesting,
            adjusted_marks: migrated_nodes != 0,
            display: false,
            unresolved_alignment: false,
            alignment_tail: None,
            kind: builder.kind,
            width,
            height,
            depth,
            nodes: builder.nodes.into(),
            glue_set,
            origin,
        };
        if warning.is_some() || missing != 0 || extra != 0 {
            let location = if builder.paragraph {
                PackingLocation::Paragraph(builder.mode_entry)
            } else if context == PackingContext::AlignmentPreamble {
                PackingLocation::Alignment(builder.mode_entry)
            } else {
                PackingLocation::Explicit
            };
            if let Some(problem) = warning {
                self.report_packing_problem(&value, problem, location, missing)?;
            }
            if missing != 0 || extra != 0 {
                self.report_packing_problem(
                    &value,
                    PackingProblem::Directions { missing, extra },
                    location,
                    0,
                )?;
            }
        }
        // A vtop is diagnosed as the vbox returned by vpackage, before
        // its reference point moves to the first item's baseline.
        if value.kind == BoxKind::Top {
            let first_height = match value.nodes.first() {
                Some(BoxNode::Box { value, .. }) => value.height,
                Some(BoxNode::Rule { height, .. }) => height.unwrap_or(0),
                _ => 0,
            };
            value.depth = self.packed_sum(
                self.packed_sum(value.height, value.depth, origin)?,
                -first_height,
                origin,
            )?;
            value.height = first_height;
        }
        if freeze_tail {
            value = Rc::unwrap_or_clone(self.snapshot_alignment_box(Rc::new(value), origin)?);
        }
        if context != PackingContext::UnsetCell {
            self.boxes.last_badness = badness;
        }
        Ok(value)
    }

    fn append_overfull_rule(
        &mut self,
        nodes: &mut Vec<BoxNode>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let width = self.measurement_value(RegisterKind::Dimen, 40002).width;
        if width <= 0 {
            return Ok(());
        }
        if nodes.len() >= MAX_LIST_NODES {
            return Err(self
                .source_map
                .error(origin, "box list node budget exceeded"));
        }
        self.count_source_node(origin)?;
        // WEB appends the rule after measuring the box. Its running dimensions
        // follow the packed height and depth, including later changes to either.
        nodes.push(BoxNode::Rule {
            width: Some(width),
            height: None,
            depth: None,
            origin,
        });
        Ok(())
    }

    /// Natural horizontal packing for a clean math character. TeX keeps
    /// the width of the final italic kern but removes it from the list.
    pub(super) fn pack_math_character(
        &mut self,
        glyph: FontGlyph,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        let width = self.packed_sum(0, glyph.width, origin)?;
        let width = self.packed_sum(width, glyph.italic, origin)?;
        let height = glyph.height.max(0);
        let depth = glyph.depth.max(0);
        self.boxes.last_badness = 0;
        Ok(TexBox {
            height,
            depth,
            ..TexBox::with_nodes(
                BoxKind::Horizontal,
                width,
                Rc::from([BoxNode::Glyph(glyph)]),
                origin,
            )
        })
    }

    // WEB hpack and vpackage add scaled integers. A packed extent can
    // exceed max_dimen before ship_out checks the page and its offsets.
    fn packed_sum(&self, left: i64, right: i64, origin: Origin) -> Result<i64, CompileError> {
        left.checked_add(right)
            .filter(|value| (-super::MAX_TEX_INTEGER..=super::MAX_TEX_INTEGER).contains(value))
            .ok_or_else(|| self.source_map.error(origin, "box dimension overflow"))
    }

    fn box_sum(&self, left: i64, right: i64, origin: Origin) -> Result<i64, CompileError> {
        left.checked_add(right)
            .filter(|value| (-MAX_DIMENSION..=MAX_DIMENSION).contains(value))
            .ok_or_else(|| self.source_map.error(origin, "box dimension overflow"))
    }
}

pub(super) fn default_sfcode(character: char, native_bootstrap: bool) -> i64 {
    match character {
        'A'..='Z' => 999,
        // INITEX initializes every other byte to 1000. Punctuation spacing
        // conventions belong to executed format source, not engine defaults.
        _ if !native_bootstrap => 1_000,
        '.' | '!' | '?' => 3_000,
        ':' => 2_000,
        ';' => 1_500,
        ',' => 1_250,
        ')' | ']' | '\'' => 0,
        _ => 1_000,
    }
}

/// WEB `adjust_space_factor`.
#[inline]
pub(super) fn next_space_factor(current: i64, factor: i64) -> i64 {
    if factor == 0 {
        current
    } else if factor > 1_000 && current < 1_000 {
        1_000
    } else {
        factor
    }
}

fn nonzero_glue(value: Glue) -> bool {
    value.width != 0 || value.stretch.amount != 0 || value.shrink.amount != 0
}

/// Native format graphs retain allocation identity, including distinct box
/// headers sharing one immutable list. Cached summaries bound the expanded
/// graph as well as the wire graph: repeatedly referencing a small DAG must
/// not manufacture an exponential shipout or ligature-component walk.
/// Stored integer measurements retain their full representation: internal
/// quantities can bypass the literal scanners' narrower numeric ranges.
pub(super) mod format {
    use super::*;
    use crate::tex::format::CaptureProfile;
    use crate::tex::format_io::{Decoder, Encoder, Result, SharedKind};
    use crate::tex::specials::{Special, SpecialText};
    use crate::tex::token_lists::MAX_WHATSIT_TOKENS;
    use std::mem::size_of;

    const MAX_OUTPUT_NAME_BYTES: usize = 4_100;
    const MAX_SFCODES: usize = 0x11_0000 - 0x800;

    #[derive(Clone, Copy)]
    struct Summary {
        work: usize,
        depth: usize,
        nesting: usize,
        vertical: bool,
        fragment: bool,
    }

    impl Default for Summary {
        fn default() -> Self {
            Self {
                work: 0,
                depth: 0,
                nesting: 0,
                vertical: true,
                fragment: true,
            }
        }
    }

    impl Summary {
        fn leaf() -> Self {
            Self {
                work: 1,
                ..Self::default()
            }
        }

        fn add(&mut self, child: Self) -> Result<()> {
            self.work = self
                .work
                .checked_add(child.work)
                .filter(|&work| work <= MAX_NODE_WORK)
                .ok_or("native format expanded box graph exceeds its work limit")?;
            self.depth = self.depth.max(child.depth);
            self.nesting = self.nesting.max(child.nesting);
            Ok(())
        }

        fn at_depth(self, depth: usize) -> Result<Self> {
            if depth.saturating_add(self.depth) > MAX_BOX_DEPTH {
                return Err("native format box graph exceeds nesting depth 32".into());
            }
            Ok(self)
        }
    }

    fn validate_glue(value: Glue) -> Result<()> {
        if value.stretch.order > 3 || value.shrink.order > 3 {
            return Err("native format contains an invalid glue order".into());
        }
        Ok(())
    }

    fn encode_glue(encoder: &mut Encoder, value: Glue) -> Result<()> {
        validate_glue(value)?;
        encoder.i64(value.width)?;
        encoder.i64(value.stretch.amount)?;
        encoder.u8(value.stretch.order)?;
        encoder.i64(value.shrink.amount)?;
        encoder.u8(value.shrink.order)
    }

    fn decode_glue(decoder: &mut Decoder<'_>) -> Result<Glue> {
        let value = Glue {
            width: decoder.i64()?,
            stretch: Flex {
                amount: decoder.i64()?,
                order: decoder.u8()?,
            },
            shrink: Flex {
                amount: decoder.i64()?,
                order: decoder.u8()?,
            },
        };
        validate_glue(value)?;
        Ok(value)
    }

    fn validate_glue_set(value: GlueSet) -> Result<()> {
        if value.order > 3
            || match value.sign {
                GlueSign::Normal => {
                    value.order != 0 || value.numerator != 0 || value.denominator != 0
                }
                GlueSign::Stretch | GlueSign::Shrink => {
                    value.numerator == 0 || value.denominator == 0
                }
            }
        {
            return Err("native format contains an invalid packed glue ratio".into());
        }
        Ok(())
    }

    fn encode_optional_dimension(encoder: &mut Encoder, value: Option<i64>) -> Result<()> {
        encoder.bool(value.is_some())?;
        if let Some(value) = value {
            encoder.i64(value)?;
        }
        Ok(())
    }

    fn decode_optional_dimension(decoder: &mut Decoder<'_>) -> Result<Option<i64>> {
        if decoder.bool()? {
            Ok(Some(decoder.i64()?))
        } else {
            Ok(None)
        }
    }

    fn validate_name(name: &str) -> Result<()> {
        if name.is_empty() || name.len() > MAX_OUTPUT_NAME_BYTES || name.contains('\0') {
            return Err("native format contains an invalid deferred output filename".into());
        }
        Ok(())
    }

    fn decode_name(decoder: &mut Decoder<'_>) -> Result<String> {
        let bytes = decoder.bytes(MAX_OUTPUT_NAME_BYTES)?;
        let value = std::str::from_utf8(bytes)
            .map_err(|_| "native format deferred output filename is not UTF-8")?;
        validate_name(value)?;
        decoder.claim(value.len())?;
        let mut name = String::new();
        name.try_reserve_exact(value.len())
            .map_err(|_| "could not allocate native format deferred output filename")?;
        name.push_str(value);
        Ok(name)
    }

    pub(in crate::tex) fn validate_tokens(tokens: &[TexToken]) -> Result<()> {
        if tokens.len() > MAX_WHATSIT_TOKENS {
            return Err("native format whatsit token limit exceeded".into());
        }
        Ok(())
    }

    fn validate_box(value: &TexBox, nodes: Summary) -> Result<()> {
        if value.unresolved_alignment || value.alignment_tail.is_some() {
            return Err("native format retains an unresolved alignment box or live tail".into());
        }
        if !(1..=MAX_BOX_DEPTH).contains(&value.nesting) || value.nesting <= nodes.nesting {
            return Err("native format contains invalid packed box nesting".into());
        }
        if value.kind != BoxKind::Horizontal && !nodes.vertical {
            return Err("native format contains a horizontal node in a vertical box".into());
        }
        validate_glue_set(value.glue_set)?;
        validate_glue_totals(value)
    }

    fn validate_glue_totals(value: &TexBox) -> Result<()> {
        if value.glue_set.sign == GlueSign::Normal {
            return Ok(());
        }
        // GlueSet::advance accumulates only the selected flex order, before
        // clamping its rounded adjustment. A bounded individual measurement
        // does not bound those partial sums. Replay exactly the no-break
        // material that shipout will pass to advance, including cancellation
        // order and shrink's sign reversal, without descending into children.
        // This runs once per box identity; cached expanded graph work already
        // bounds repeated shared lists, so validation cannot expand a DAG.
        let mut total = 0_i64;
        for node in NoBreakNodes::new(&value.nodes, value.kind == BoxKind::Horizontal) {
            let node = node.map_err(|(_, message)| {
                format!("native format contains invalid no-break material: {message}")
            })?;
            let BoxNode::Glue { spec, .. } = node else {
                continue;
            };
            let flex = match value.glue_set.sign {
                GlueSign::Stretch => spec.stretch,
                GlueSign::Shrink => spec.shrink,
                GlueSign::Normal => unreachable!("normal glue has no running flex total"),
            };
            if flex.order != value.glue_set.order {
                continue;
            }
            let amount = if value.glue_set.sign == GlueSign::Shrink {
                flex.amount
                    .checked_neg()
                    .ok_or("native format packed glue sign reversal overflows")?
            } else {
                flex.amount
            };
            total = total
                .checked_add(amount)
                .ok_or("native format packed glue partial sum overflows")?;
        }
        Ok(())
    }

    pub(in crate::tex) fn encode_deferred(
        encoder: &mut Encoder,
        value: &super::super::streams::DeferredOutput,
    ) -> Result<()> {
        use super::super::streams::DeferredOutput;
        match value {
            DeferredOutput::Open {
                index,
                name,
                origin,
            } => {
                if *index >= 16 {
                    return Err("native format contains an invalid open stream".into());
                }
                validate_name(name)?;
                encoder.u8(0)?;
                encoder.u8(*index)?;
                encoder.string(name)?;
                encoder.origin(*origin)
            }
            DeferredOutput::Write {
                index,
                tokens,
                origin,
            } => {
                validate_tokens(tokens)?;
                encoder.u8(1)?;
                encoder.i64(*index)?;
                encoder.tokens(tokens)?;
                encoder.origin(*origin)
            }
            DeferredOutput::Close { index, origin } => {
                if *index > 17 {
                    return Err("native format contains an invalid close stream".into());
                }
                encoder.u8(2)?;
                encoder.u8(*index)?;
                encoder.origin(*origin)
            }
        }
    }

    pub(in crate::tex) fn decode_deferred(
        decoder: &mut Decoder<'_>,
    ) -> Result<super::super::streams::DeferredOutput> {
        use super::super::streams::DeferredOutput;
        Ok(match decoder.u8()? {
            0 => {
                let index = decoder.u8()?;
                if index >= 16 {
                    return decoder.fail("invalid deferred open stream");
                }
                DeferredOutput::Open {
                    index,
                    name: decode_name(decoder)?,
                    origin: decoder.origin()?,
                }
            }
            1 => {
                let index = decoder.i64()?;
                let tokens = decoder.tokens()?;
                validate_tokens(&tokens)?;
                DeferredOutput::Write {
                    index,
                    tokens,
                    origin: decoder.origin()?,
                }
            }
            2 => {
                let index = decoder.u8()?;
                if index > 17 {
                    return decoder.fail("invalid deferred close stream");
                }
                DeferredOutput::Close {
                    index,
                    origin: decoder.origin()?,
                }
            }
            _ => return decoder.fail("invalid deferred output operation"),
        })
    }

    #[derive(Default)]
    struct GraphEncoder {
        objects: HashMap<(SharedKind, usize), Option<Summary>>,
    }

    impl GraphEncoder {
        fn begin(
            &mut self,
            encoder: &mut Encoder,
            kind: SharedKind,
            address: usize,
        ) -> Result<Option<Summary>> {
            let key = (kind, address);
            if !encoder.shared(kind, address)? {
                return self
                    .objects
                    .get(&key)
                    .copied()
                    .flatten()
                    .map(Some)
                    .ok_or_else(|| {
                        "native format contains an unfinished box graph identity".into()
                    });
            }
            self.objects
                .try_reserve(1)
                .map_err(|_| "could not allocate native format graph summaries")?;
            self.objects.insert(key, None);
            Ok(None)
        }

        fn finish(&mut self, kind: SharedKind, address: usize, summary: Summary) {
            *self
                .objects
                .get_mut(&(kind, address))
                .expect("reserved graph identity") = Some(summary);
        }

        fn box_value(
            &mut self,
            encoder: &mut Encoder,
            value: &Rc<TexBox>,
            depth: usize,
        ) -> Result<Summary> {
            if depth >= MAX_BOX_DEPTH {
                return Err("native format box graph exceeds nesting depth 32".into());
            }
            let address = Rc::as_ptr(value) as usize;
            if let Some(summary) = self.begin(encoder, SharedKind::Box, address)? {
                return summary.at_depth(depth);
            }
            if value.unresolved_alignment || value.alignment_tail.is_some() {
                return Err(
                    "native format retains an unresolved alignment box or live tail".into(),
                );
            }
            if !(1..=MAX_BOX_DEPTH).contains(&value.nesting) {
                return Err("native format contains invalid packed box nesting".into());
            }
            encoder.u8(match (value.kind, value.display) {
                (BoxKind::Horizontal, false) => 0,
                (BoxKind::Vertical, false) => 1,
                (BoxKind::Top, false) => 2,
                (BoxKind::Horizontal, true) => 3,
                _ => return Err("display box must be horizontal".into()),
            })?;
            encoder.usize(value.nesting)?;
            encoder.bool(value.adjusted_marks)?;
            encoder.i64(value.width)?;
            encoder.i64(value.height)?;
            encoder.i64(value.depth)?;
            validate_glue_set(value.glue_set)?;
            encoder.u8(match value.glue_set.sign {
                GlueSign::Normal => 0,
                GlueSign::Stretch => 1,
                GlueSign::Shrink => 2,
            })?;
            encoder.u8(value.glue_set.order)?;
            encoder.i64(value.glue_set.numerator)?;
            encoder.i64(value.glue_set.denominator)?;
            encoder.origin(value.origin)?;
            let nodes = self.nodes(encoder, &value.nodes, depth + 1)?;
            validate_box(value, nodes)?;
            let mut summary = Summary::leaf();
            summary.add(nodes)?;
            summary.depth += 1;
            summary.nesting = value.nesting;
            let summary = summary.at_depth(depth)?;
            self.finish(SharedKind::Box, address, summary);
            Ok(summary)
        }

        fn nodes(
            &mut self,
            encoder: &mut Encoder,
            nodes: &Rc<[BoxNode]>,
            depth: usize,
        ) -> Result<Summary> {
            if depth > MAX_BOX_DEPTH || nodes.len() > MAX_LIST_NODES {
                return Err("native format box list exceeds its depth or node limit".into());
            }
            let address = Rc::as_ptr(nodes) as *const () as usize;
            if let Some(summary) = self.begin(encoder, SharedKind::BoxNodes, address)? {
                return summary.at_depth(depth);
            }
            encoder.usize(nodes.len())?;
            let mut summary = Summary::default();
            for node in nodes.iter() {
                summary.add(self.node(encoder, node, depth)?)?;
                summary.vertical &= !matches!(
                    node,
                    BoxNode::Glyph(_)
                        | BoxNode::MathBoundary { .. }
                        | BoxNode::Discretionary { .. }
                );
                summary.fragment &= matches!(
                    node,
                    BoxNode::Glyph(_)
                        | BoxNode::Box { .. }
                        | BoxNode::Rule { .. }
                        | BoxNode::Kern { .. }
                );
            }
            let summary = summary.at_depth(depth)?;
            self.finish(SharedKind::BoxNodes, address, summary);
            Ok(summary)
        }

        fn glyphs(
            &mut self,
            encoder: &mut Encoder,
            glyphs: &Rc<[FontGlyph]>,
            depth: usize,
        ) -> Result<Summary> {
            if depth > MAX_BOX_DEPTH || glyphs.len() > MAX_LIST_NODES {
                return Err(
                    "native format glyph components exceed their depth or count limit".into(),
                );
            }
            let address = Rc::as_ptr(glyphs) as *const () as usize;
            if let Some(summary) = self.begin(encoder, SharedKind::Glyphs, address)? {
                return summary.at_depth(depth);
            }
            encoder.usize(glyphs.len())?;
            let mut summary = Summary::default();
            for glyph in glyphs.iter() {
                summary.add(self.glyph(encoder, glyph, depth)?)?;
            }
            let summary = summary.at_depth(depth)?;
            self.finish(SharedKind::Glyphs, address, summary);
            Ok(summary)
        }

        fn glyph(
            &mut self,
            encoder: &mut Encoder,
            glyph: &FontGlyph,
            depth: usize,
        ) -> Result<Summary> {
            encoder.u16(glyph.font)?;
            encoder.char(glyph.character)?;
            for value in [
                glyph.width,
                glyph.height,
                glyph.depth,
                glyph.italic,
                glyph.size,
            ] {
                encoder.i64(value)?;
            }
            if !(0..(1 << 27)).contains(&glyph.size) {
                return Err("native format contains an invalid glyph size".into());
            }
            encoder.origin(glyph.origin)?;
            encoder.bool(glyph.left_boundary_hit)?;
            encoder.bool(glyph.right_boundary_hit)?;
            let (tag, components) = match &glyph.components {
                GlyphComponents::None => (0, None),
                GlyphComponents::Ligature(components) => (1, Some(components)),
                GlyphComponents::MathSource(components) => (2, Some(components)),
            };
            if glyph.expansion == 0 {
                encoder.u8(tag)?;
            } else {
                encoder.u8(tag | 0x80)?;
                encoder.u16(glyph.expansion.cast_unsigned())?;
            }
            let mut summary = Summary::leaf();
            if let Some(components) = components {
                summary.add(self.glyphs(encoder, components, depth + 1)?)?;
                summary.depth += 1;
            }
            summary.at_depth(depth)
        }

        fn node(&mut self, encoder: &mut Encoder, node: &BoxNode, depth: usize) -> Result<Summary> {
            let mut summary = Summary::leaf();
            match node {
                BoxNode::Glyph(glyph) => {
                    encoder.u8(0)?;
                    return self.glyph(encoder, glyph, depth);
                }
                BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } => {
                    encoder.u8(1)?;
                    encode_optional_dimension(encoder, *width)?;
                    encode_optional_dimension(encoder, *height)?;
                    encode_optional_dimension(encoder, *depth)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Glue {
                    kind: GlueKind::ConditionalMath,
                    origin,
                    ..
                } => {
                    encoder.u8(16)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Glue {
                    spec,
                    kind: GlueKind::Parameter(parameter),
                    origin,
                } => {
                    encoder.u8(17)?;
                    encoder.u16(parameter.index())?;
                    encode_glue(encoder, *spec)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Glue { spec, kind, origin } => {
                    encoder.u8(2)?;
                    encode_glue(encoder, *spec)?;
                    encoder.bool(matches!(kind, GlueKind::Leaders(_)))?;
                    if let GlueKind::Leaders(leaders) = kind {
                        use crate::tex::leaders::{LeaderBody, LeaderKind};
                        encoder.u8(match leaders.kind {
                            LeaderKind::Aligned => 0,
                            LeaderKind::Centered => 1,
                            LeaderKind::Expanded => 2,
                        })?;
                        match &leaders.body {
                            LeaderBody::Box(value) => {
                                encoder.u8(0)?;
                                summary.add(self.box_value(encoder, value, depth)?)?;
                            }
                            LeaderBody::Rule {
                                width,
                                height,
                                depth,
                                origin,
                            } => {
                                encoder.u8(1)?;
                                encode_optional_dimension(encoder, *width)?;
                                encode_optional_dimension(encoder, *height)?;
                                encode_optional_dimension(encoder, *depth)?;
                                encoder.origin(*origin)?;
                                summary.add(Summary::leaf())?;
                            }
                        }
                    }
                    encoder.origin(*origin)?;
                }
                BoxNode::Kern {
                    width,
                    kind,
                    origin,
                } => {
                    encoder.u8(3)?;
                    encoder.i64(*width)?;
                    encoder.u8(match kind {
                        KernKind::Normal => 0,
                        KernKind::Explicit => 1,
                        KernKind::Accent => 2,
                        KernKind::LeftMargin => 3,
                        KernKind::RightMargin => 4,
                    })?;
                    encoder.origin(*origin)?;
                }
                BoxNode::MathBoundary {
                    width,
                    after,
                    direction,
                    origin,
                } => {
                    if let Some(direction) = direction {
                        if *width != 0 {
                            return Err("nonzero width on a direction marker".into());
                        }
                        encoder.u8(18)?;
                        encoder.u8(match direction {
                            Direction::Left => 0,
                            Direction::Right => 1,
                            Direction::Math => 2,
                        })?;
                    } else {
                        encoder.u8(4)?;
                        encoder.i64(*width)?;
                    }
                    encoder.bool(*after)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Discretionary {
                    pre,
                    post,
                    replace,
                    origin,
                } => {
                    encoder.u8(5)?;
                    let mut replacement_nesting = 0;
                    for (index, nodes) in [pre, post, replace].into_iter().enumerate() {
                        let child = self.nodes(encoder, nodes, depth + 1)?;
                        if !child.fragment {
                            return Err(
                                "native format contains an improper discretionary fragment".into(),
                            );
                        }
                        // Only the no-break replacement contributes to TeX's
                        // packed box nesting header, but all alternatives
                        // contribute to the graph's safety bounds.
                        if index == 2 {
                            replacement_nesting = child.nesting;
                        }
                        summary.add(child)?;
                    }
                    summary.nesting = replacement_nesting;
                    summary.depth += 1;
                    encoder.origin(*origin)?;
                }
                BoxNode::Penalty { value, origin } => {
                    encoder.u8(6)?;
                    encoder.i64(*value)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Mark {
                    class,
                    tokens,
                    origin,
                } => {
                    if *class > MAX_REGISTER {
                        return Err("native format contains an invalid mark class".into());
                    }
                    encoder.u8(7)?;
                    encoder.u16(*class)?;
                    encoder.tokens(tokens)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Adjustment { value, pre, origin } => {
                    if value.kind == BoxKind::Horizontal {
                        return Err("native format contains a horizontal adjustment box".into());
                    }
                    encoder.u8(8)?;
                    summary.add(self.box_value(encoder, value, depth)?)?;
                    encoder.bool(*pre)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Insertion {
                    class,
                    value,
                    split_top_skip,
                    split_max_depth,
                    float_cost,
                    origin,
                } => {
                    if *class == 255 || value.kind == BoxKind::Horizontal {
                        return Err("native format contains an invalid insertion".into());
                    }
                    encoder.u8(9)?;
                    encoder.u8(*class)?;
                    summary.add(self.box_value(encoder, value, depth)?)?;
                    encode_glue(encoder, *split_top_skip)?;
                    encoder.i64(*split_max_depth)?;
                    encoder.i64(*float_cost)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::DeferredOutput(value) => {
                    encoder.u8(10)?;
                    encode_deferred(encoder, value)?;
                }
                BoxNode::Special(value) => {
                    let (tag, tokens) = match &value.text {
                        SpecialText::Expanded(tokens) => (11, tokens),
                        SpecialText::Shipout(tokens) => (15, tokens),
                    };
                    validate_tokens(tokens)?;
                    encoder.u8(tag)?;
                    encoder.tokens(tokens)?;
                    encoder.origin(value.origin)?;
                }
                BoxNode::Image { .. } => {
                    return Err("images in saved format boxes are unsupported".into());
                }
                BoxNode::PdfObject { .. } => {
                    return Err("PDF objects in saved format boxes are unsupported".into());
                }
                BoxNode::PdfLink {
                    operation: super::super::pdf_links::Operation::Running(enabled),
                    origin,
                } => {
                    encoder.u8(19)?;
                    encoder.bool(*enabled)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::PdfLink { .. } => {
                    return Err("PDF links in saved format boxes are unsupported".into());
                }
                BoxNode::PdfGraphics { operation, origin } => {
                    encoder.u8(14)?;
                    super::super::pdf_graphics::encode(encoder, operation)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::PdfSavePos { origin } => {
                    encoder.u8(20)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Language { value, origin } => {
                    if !(1..=63).contains(&value.left_min) || !(1..=63).contains(&value.right_min) {
                        return Err(
                            "native format contains invalid language hyphenation minima".into()
                        );
                    }
                    encoder.u8(12)?;
                    encoder.u8(value.language)?;
                    encoder.u8(value.left_min)?;
                    encoder.u8(value.right_min)?;
                    encoder.origin(*origin)?;
                }
                BoxNode::Box {
                    value,
                    shift,
                    origin,
                } => {
                    encoder.u8(13)?;
                    summary.add(self.box_value(encoder, value, depth)?)?;
                    encoder.i64(*shift)?;
                    encoder.origin(*origin)?;
                }
            }
            summary.at_depth(depth)
        }
    }

    struct GraphDecoder {
        capture: CaptureProfile,
        has_direction_nodes: bool,
        boxes: Vec<Option<(Rc<TexBox>, Summary)>>,
        nodes: Vec<Option<(Rc<[BoxNode]>, Summary)>>,
        glyphs: Vec<Option<(Rc<[FontGlyph]>, Summary)>>,
    }

    fn reserve_slot<T>(
        decoder: &mut Decoder<'_>,
        pool: &mut Vec<Option<T>>,
        id: usize,
    ) -> Result<()> {
        if id != pool.len() || pool.len() >= MAX_NODE_WORK {
            return decoder.fail("invalid native box graph identity");
        }
        if pool.len() == pool.capacity() {
            // Charge the actual geometric growth before allocating. Reserving
            // exactly one entry per object would make large graphs quadratic.
            let capacity = pool.capacity().max(4).saturating_mul(2).min(MAX_NODE_WORK);
            let additional = capacity - pool.capacity();
            decoder.claim(
                additional
                    .checked_mul(size_of::<Option<T>>())
                    .ok_or("native format identity allocation overflow")?,
            )?;
            pool.try_reserve_exact(capacity - pool.len())
                .map_err(|_| "could not allocate native format graph identities")?;
        }
        pool.push(None);
        Ok(())
    }

    fn claim_rc_slice<T>(decoder: &mut Decoder<'_>, count: usize) -> Result<()> {
        decoder.claim(
            count
                .checked_mul(size_of::<T>())
                .and_then(|bytes| bytes.checked_add(2 * size_of::<usize>()))
                .ok_or("native format shared slice allocation overflow")?,
        )
    }

    impl GraphDecoder {
        fn box_value(
            &mut self,
            decoder: &mut Decoder<'_>,
            depth: usize,
        ) -> Result<(Rc<TexBox>, Summary)> {
            if depth >= MAX_BOX_DEPTH {
                return decoder.fail("box graph exceeds nesting depth 32");
            }
            let (id, new) = decoder.shared_header()?;
            if !new {
                let (value, summary) = self
                    .boxes
                    .get(id)
                    .and_then(Option::as_ref)
                    .ok_or("native format has a forward or cyclic box reference")?;
                return Ok((Rc::clone(value), summary.at_depth(depth)?));
            }
            reserve_slot(decoder, &mut self.boxes, id)?;
            let (kind, display) = match decoder.u8()? {
                0 => (BoxKind::Horizontal, false),
                1 => (BoxKind::Vertical, false),
                2 => (BoxKind::Top, false),
                3 if self.capture == CaptureProfile::Profile3 => (BoxKind::Horizontal, true),
                _ => return decoder.fail("invalid box kind"),
            };
            let nesting = decoder.usize()?;
            if !(1..=MAX_BOX_DEPTH).contains(&nesting) {
                return decoder.fail("invalid packed box nesting");
            }
            let adjusted_marks = decoder.bool()?;
            let width = decoder.i64()?;
            let height = decoder.i64()?;
            let box_depth = decoder.i64()?;
            let sign = match decoder.u8()? {
                0 => GlueSign::Normal,
                1 => GlueSign::Stretch,
                2 => GlueSign::Shrink,
                _ => return decoder.fail("invalid glue sign"),
            };
            let glue_set = GlueSet {
                sign,
                order: decoder.u8()?,
                numerator: decoder.i64()?,
                denominator: decoder.i64()?,
            };
            validate_glue_set(glue_set)?;
            let origin = decoder.origin()?;
            let (nodes, child_summary) = self.nodes(decoder, depth + 1)?;
            let value = TexBox {
                nesting,
                adjusted_marks,
                display,
                unresolved_alignment: false,
                alignment_tail: None,
                kind,
                width,
                height,
                depth: box_depth,
                nodes,
                glue_set,
                origin,
            };
            validate_box(&value, child_summary)?;
            let mut summary = Summary::leaf();
            summary.add(child_summary)?;
            summary.depth += 1;
            summary.nesting = nesting;
            let summary = summary.at_depth(depth)?;
            decoder.claim(size_of::<TexBox>() + 2 * size_of::<usize>())?;
            let value = Rc::new(value);
            self.boxes[id] = Some((Rc::clone(&value), summary));
            Ok((value, summary))
        }

        fn nodes(
            &mut self,
            decoder: &mut Decoder<'_>,
            depth: usize,
        ) -> Result<(Rc<[BoxNode]>, Summary)> {
            if depth > MAX_BOX_DEPTH {
                return decoder.fail("box list exceeds nesting depth 32");
            }
            let (id, new) = decoder.shared_header()?;
            if !new {
                let (value, summary) = self
                    .nodes
                    .get(id)
                    .and_then(Option::as_ref)
                    .ok_or("native format has a forward or cyclic box-list reference")?;
                return Ok((Rc::clone(value), summary.at_depth(depth)?));
            }
            reserve_slot(decoder, &mut self.nodes, id)?;
            let count = decoder.count(MAX_LIST_NODES, 1)?;
            let mut values = decoder.vector(count)?;
            let mut summary = Summary::default();
            for _ in 0..count {
                let (node, child_summary) = self.node(decoder, depth)?;
                summary.add(child_summary)?;
                summary.vertical &= !matches!(
                    &node,
                    BoxNode::Glyph(_)
                        | BoxNode::MathBoundary { .. }
                        | BoxNode::Discretionary { .. }
                );
                summary.fragment &= matches!(
                    &node,
                    BoxNode::Glyph(_)
                        | BoxNode::Box { .. }
                        | BoxNode::Rule { .. }
                        | BoxNode::Kern { .. }
                );
                values.push(node);
            }
            let summary = summary.at_depth(depth)?;
            claim_rc_slice::<BoxNode>(decoder, count)?;
            let value: Rc<[BoxNode]> = values.into();
            self.nodes[id] = Some((Rc::clone(&value), summary));
            Ok((value, summary))
        }

        fn glyphs(
            &mut self,
            decoder: &mut Decoder<'_>,
            depth: usize,
        ) -> Result<(Rc<[FontGlyph]>, Summary)> {
            if depth > MAX_BOX_DEPTH {
                return decoder.fail("glyph components exceed nesting depth 32");
            }
            let (id, new) = decoder.shared_header()?;
            if !new {
                let (value, summary) = self
                    .glyphs
                    .get(id)
                    .and_then(Option::as_ref)
                    .ok_or("native format has a forward or cyclic glyph reference")?;
                return Ok((Rc::clone(value), summary.at_depth(depth)?));
            }
            reserve_slot(decoder, &mut self.glyphs, id)?;
            let count = decoder.count(MAX_LIST_NODES, 69)?;
            let mut values = decoder.vector(count)?;
            let mut summary = Summary::default();
            for _ in 0..count {
                let (glyph, child_summary) = self.glyph(decoder, depth)?;
                summary.add(child_summary)?;
                values.push(glyph);
            }
            let summary = summary.at_depth(depth)?;
            claim_rc_slice::<FontGlyph>(decoder, count)?;
            let value: Rc<[FontGlyph]> = values.into();
            self.glyphs[id] = Some((Rc::clone(&value), summary));
            Ok((value, summary))
        }

        fn glyph(
            &mut self,
            decoder: &mut Decoder<'_>,
            depth: usize,
        ) -> Result<(FontGlyph, Summary)> {
            let font = decoder.font_id()?;
            let character = decoder.char()?;
            let width = decoder.i64()?;
            let height = decoder.i64()?;
            let glyph_depth = decoder.i64()?;
            let italic = decoder.i64()?;
            let size = decoder.i64()?;
            if !(0..(1 << 27)).contains(&size) {
                return decoder.fail("invalid glyph size");
            }
            let origin = decoder.origin()?;
            let left_boundary_hit = decoder.bool()?;
            let right_boundary_hit = decoder.bool()?;
            let mut summary = Summary::leaf();
            let tag = decoder.u8()?;
            let expansion = if tag & 0x80 != 0 {
                let ratio = decoder.u16()?.cast_signed();
                if !matches!(ratio, -500..=-1 | 1..=1000) {
                    return decoder.fail("invalid glyph expansion");
                }
                ratio
            } else {
                0
            };
            let components = match (self.capture, tag & 0x7f) {
                (_, 0) => GlyphComponents::None,
                (CaptureProfile::Profile2, 1) => {
                    return decoder.fail(
                        "profile 2 snapshot contains glyph components with ambiguous text and math provenance. Recapture it with make-format or use a profile 2 engine",
                    );
                }
                (CaptureProfile::Profile3, tag @ (1 | 2)) => {
                    let (components, child_summary) = self.glyphs(decoder, depth + 1)?;
                    summary.add(child_summary)?;
                    summary.depth += 1;
                    if tag == 1 {
                        GlyphComponents::Ligature(components)
                    } else {
                        GlyphComponents::MathSource(components)
                    }
                }
                _ => return decoder.fail("invalid glyph components tag"),
            };
            let summary = summary.at_depth(depth)?;
            Ok((
                FontGlyph {
                    font,
                    expansion,
                    character,
                    width,
                    height,
                    depth: glyph_depth,
                    italic,
                    size,
                    origin,
                    components,
                    left_boundary_hit,
                    right_boundary_hit,
                },
                summary,
            ))
        }

        fn node(&mut self, decoder: &mut Decoder<'_>, depth: usize) -> Result<(BoxNode, Summary)> {
            let mut summary = Summary::leaf();
            let node = match decoder.u8()? {
                0 => {
                    let (glyph, summary) = self.glyph(decoder, depth)?;
                    return Ok((BoxNode::Glyph(glyph), summary));
                }
                1 => BoxNode::Rule {
                    width: decode_optional_dimension(decoder)?,
                    height: decode_optional_dimension(decoder)?,
                    depth: decode_optional_dimension(decoder)?,
                    origin: decoder.origin()?,
                },
                2 => {
                    use crate::tex::leaders::{LeaderBody, LeaderKind, Leaders};
                    let spec = decode_glue(decoder)?;
                    let kind = if decoder.bool()? {
                        let kind = match decoder.u8()? {
                            0 => LeaderKind::Aligned,
                            1 => LeaderKind::Centered,
                            2 => LeaderKind::Expanded,
                            _ => return decoder.fail("invalid leader placement kind"),
                        };
                        let body = match decoder.u8()? {
                            0 => {
                                let (value, child) = self.box_value(decoder, depth)?;
                                summary.add(child)?;
                                LeaderBody::Box(value)
                            }
                            1 => {
                                let body = LeaderBody::Rule {
                                    width: decode_optional_dimension(decoder)?,
                                    height: decode_optional_dimension(decoder)?,
                                    depth: decode_optional_dimension(decoder)?,
                                    origin: decoder.origin()?,
                                };
                                summary.add(Summary::leaf())?;
                                body
                            }
                            _ => return decoder.fail("invalid leader body kind"),
                        };
                        decoder.claim(size_of::<Leaders>())?;
                        GlueKind::Leaders(Box::new(Leaders { kind, body }))
                    } else {
                        GlueKind::Normal
                    };
                    BoxNode::Glue {
                        spec,
                        kind,
                        origin: decoder.origin()?,
                    }
                }
                3 => BoxNode::Kern {
                    width: decoder.i64()?,
                    kind: match decoder.u8()? {
                        0 => KernKind::Normal,
                        1 => KernKind::Explicit,
                        2 => KernKind::Accent,
                        3 => KernKind::LeftMargin,
                        4 => KernKind::RightMargin,
                        _ => return decoder.fail("unknown kern subtype"),
                    },
                    origin: decoder.origin()?,
                },
                4 => BoxNode::MathBoundary {
                    width: decoder.i64()?,
                    after: decoder.bool()?,
                    direction: None,
                    origin: decoder.origin()?,
                },
                18 => {
                    let direction = match decoder.u8()? {
                        0 => Direction::Left,
                        1 => Direction::Right,
                        2 => Direction::Math,
                        _ => return decoder.fail("invalid direction marker"),
                    };
                    self.has_direction_nodes = true;
                    BoxNode::MathBoundary {
                        width: 0,
                        after: decoder.bool()?,
                        direction: Some(direction),
                        origin: decoder.origin()?,
                    }
                }
                5 => {
                    let (pre, pre_summary) = self.nodes(decoder, depth + 1)?;
                    let (post, post_summary) = self.nodes(decoder, depth + 1)?;
                    let (replace, replace_summary) = self.nodes(decoder, depth + 1)?;
                    for child in [pre_summary, post_summary, replace_summary] {
                        if !child.fragment {
                            return decoder.fail("improper discretionary fragment");
                        }
                        summary.add(child)?;
                    }
                    summary.nesting = replace_summary.nesting;
                    summary.depth += 1;
                    BoxNode::Discretionary {
                        pre,
                        post,
                        replace,
                        origin: decoder.origin()?,
                    }
                }
                6 => BoxNode::Penalty {
                    value: decoder.i64()?,
                    origin: decoder.origin()?,
                },
                7 => {
                    let class = decoder.u16()?;
                    if class > decoder.code_limits().max_register_index() {
                        return decoder.fail("invalid mark class");
                    }
                    BoxNode::Mark {
                        class,
                        tokens: decoder.tokens()?,
                        origin: decoder.origin()?,
                    }
                }
                8 => {
                    let (value, child_summary) = self.box_value(decoder, depth)?;
                    if value.kind == BoxKind::Horizontal {
                        return decoder.fail("horizontal adjustment box");
                    }
                    summary.add(child_summary)?;
                    BoxNode::Adjustment {
                        value,
                        pre: decoder.bool()?,
                        origin: decoder.origin()?,
                    }
                }
                9 => {
                    let class = decoder.u8()?;
                    let (value, child_summary) = self.box_value(decoder, depth)?;
                    if class == 255 || value.kind == BoxKind::Horizontal {
                        return decoder.fail("invalid insertion class or box kind");
                    }
                    summary.add(child_summary)?;
                    BoxNode::Insertion {
                        class,
                        value,
                        split_top_skip: decode_glue(decoder)?,
                        split_max_depth: decoder.i64()?,
                        float_cost: decoder.i64()?,
                        origin: decoder.origin()?,
                    }
                }
                10 => BoxNode::DeferredOutput(decode_deferred(decoder)?),
                tag @ (11 | 15) => {
                    let tokens = decoder.tokens()?;
                    validate_tokens(&tokens)?;
                    let text = if tag == 15 {
                        SpecialText::Shipout(tokens)
                    } else {
                        SpecialText::Expanded(tokens)
                    };
                    BoxNode::Special(Special {
                        text,
                        origin: decoder.origin()?,
                    })
                }
                12 => {
                    let value = super::super::paragraph::Language {
                        language: decoder.u8()?,
                        left_min: decoder.u8()?,
                        right_min: decoder.u8()?,
                    };
                    if !(1..=63).contains(&value.left_min) || !(1..=63).contains(&value.right_min) {
                        return decoder.fail("invalid language hyphenation minima");
                    }
                    BoxNode::Language {
                        value,
                        origin: decoder.origin()?,
                    }
                }
                13 => {
                    let (value, child_summary) = self.box_value(decoder, depth)?;
                    summary.add(child_summary)?;
                    BoxNode::Box {
                        value,
                        shift: decoder.i64()?,
                        origin: decoder.origin()?,
                    }
                }
                14 => BoxNode::PdfGraphics {
                    operation: super::super::pdf_graphics::decode(decoder)?,
                    origin: decoder.origin()?,
                },
                16 => BoxNode::conditional_math_glue(decoder.origin()?),
                17 => {
                    let Some(parameter) = GlueParameter::from_index(decoder.u16()?) else {
                        return decoder.fail("invalid box glue parameter");
                    };
                    BoxNode::parameter_glue(parameter, decode_glue(decoder)?, decoder.origin()?)
                }
                19 => BoxNode::PdfLink {
                    operation: super::super::pdf_links::Operation::Running(decoder.bool()?),
                    origin: decoder.origin()?,
                },
                20 => BoxNode::PdfSavePos {
                    origin: decoder.origin()?,
                },
                _ => return decoder.fail("invalid box node kind"),
            };
            Ok((node, summary.at_depth(depth)?))
        }
    }

    fn claim_map<K, V>(decoder: &mut Decoder<'_>, count: usize) -> Result<()> {
        // Include bucket padding, empty buckets and control bytes before
        // HashMap::try_reserve can allocate, independently of vector charges.
        decoder.claim(
            count
                .checked_mul(size_of::<(K, V)>() + 1)
                .and_then(|bytes| bytes.checked_mul(4))
                .and_then(|bytes| bytes.checked_add(128))
                .ok_or("native format map allocation overflow")?,
        )
    }

    impl State {
        pub(in crate::tex) fn encode_format(&self, encoder: &mut Encoder) -> Result<()> {
            if let Some(error) = self.format_boundary_error() {
                return Err(error.into());
            }
            if !(10..=MAX_REGISTER + 1).contains(&self.next)
                || self.registers.len() > usize::from(MAX_REGISTER) + 1
                || self.sfcodes.codes().len() > MAX_SFCODES
            {
                return Err("native format contains invalid box register state".into());
            }
            encoder.u16(self.next)?;
            let mut registers = Vec::new();
            registers
                .try_reserve_exact(self.registers.len())
                .map_err(|_| "could not allocate sorted format box registers")?;
            registers.extend(self.registers.iter());
            registers.sort_unstable_by_key(|&(index, _)| *index);
            encoder.usize(registers.len())?;
            let mut graph = GraphEncoder::default();
            let mut roots = Summary::default();
            for (&index, value) in registers {
                if index > MAX_REGISTER {
                    return Err("native format contains an invalid box register index".into());
                }
                encoder.u16(index)?;
                roots.add(graph.box_value(encoder, value, 0)?)?;
            }
            let mut sfcodes = Vec::new();
            sfcodes
                .try_reserve_exact(self.sfcodes.codes().len())
                .map_err(|_| "could not allocate sorted format spacefactor codes")?;
            sfcodes.extend(self.sfcodes.codes().iter());
            sfcodes.sort_unstable_by_key(|&(character, _)| *character);
            encoder.usize(sfcodes.len())?;
            for (&character, &value) in sfcodes {
                if !(0..=32_767).contains(&value) {
                    return Err("native format contains an invalid spacefactor code".into());
                }
                encoder.char(character)?;
                encoder.i64(value)?;
            }
            self.paragraphs.encode_format(encoder)
        }

        pub(in crate::tex) fn decode_format(
            decoder: &mut Decoder<'_>,
            capture: CaptureProfile,
        ) -> Result<Self> {
            let next = decoder.u16()?;
            let max_register = decoder.code_limits().max_register_index();
            if !(10..=max_register + 1).contains(&next) {
                return decoder.fail("invalid next box register");
            }
            let count = decoder.count(usize::from(max_register) + 1, 6)?;
            claim_map::<u16, Rc<TexBox>>(decoder, count)?;
            let mut registers = HashMap::new();
            registers
                .try_reserve(count)
                .map_err(|_| "could not allocate native format box registers")?;
            let mut graph = GraphDecoder {
                capture,
                has_direction_nodes: false,
                boxes: Vec::new(),
                nodes: Vec::new(),
                glyphs: Vec::new(),
            };
            let mut roots = Summary::default();
            let mut previous = None;
            for _ in 0..count {
                let index = decoder.u16()?;
                if index > max_register || previous.is_some_and(|previous| previous >= index) {
                    return decoder.fail("invalid or duplicate box register index");
                }
                previous = Some(index);
                let (value, summary) = graph.box_value(decoder, 0)?;
                roots.add(summary)?;
                registers.insert(index, value);
            }
            let count = decoder.count(MAX_SFCODES, 12)?;
            claim_map::<char, i64>(decoder, count)?;
            let mut sfcodes = HashMap::new();
            sfcodes
                .try_reserve(count)
                .map_err(|_| "could not allocate native format spacefactor codes")?;
            let mut previous = None;
            for _ in 0..count {
                let character = decoder.character_code()?;
                let value = decoder.i64()?;
                if previous.is_some_and(|previous| previous >= character)
                    || !(0..=32_767).contains(&value)
                {
                    return decoder.fail("invalid or duplicate spacefactor code");
                }
                previous = Some(character);
                sfcodes.insert(character, value);
            }
            Ok(Self {
                registers,
                next,
                last_badness: 0,
                active: Vec::new(),
                shaping: Default::default(),
                paragraphs: super::super::paragraph::State::decode_format(decoder)?,
                split_discards: Vec::new(),
                has_direction_nodes: graph.has_direction_nodes,
                output: VecDeque::new(),
                node_work: 0,
                scanner_depth: 0,
                closed_insertion: None,
                sfcodes: sfcodes.into(),
                empty_nodes: Rc::from([]),
            })
        }
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.split_discards.is_empty()
            && self.closed_insertion.is_none()
            && self.paragraphs.checkpoint_ready()
    }
}
