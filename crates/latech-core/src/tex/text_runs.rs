//! Direct execution of literal text in horizontal lists.
//!
//! A run ends before the next change of category, expansion, tracing or
//! execution budget needs the ordinary token reader. TFM instances have
//! immutable metrics and pair programs, but every origin belongs to this run.

use super::boxes::{BoxKind, BoxNode, FontGlyph, GlyphComponents, KernKind};
use super::command_tracing::TraceLevel;
use super::{BodyItem, CatCode, InputFrame, LineState, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin, Span};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_CACHED_WORD: usize = 48;
const SHAPE_SLOTS: usize = 4_096;

/// An unshaped character of the pending word.
#[derive(Clone, Copy)]
pub(super) struct TextChar {
    pub(super) character: char,
    pub(super) origin: Origin,
}

/// The pending word of a horizontal builder. Every character is in `font`.
#[derive(Clone, Default)]
pub(super) struct TextWord {
    pub(super) font: u16,
    pub(super) characters: Vec<TextChar>,
}

/// Assigned space factor codes, with a direct index for ASCII text.
#[derive(Clone)]
pub(super) struct SpaceFactors {
    codes: HashMap<char, i64>,
    ascii: [i64; 128],
}

const UNASSIGNED: i64 = i64::MIN;

impl Default for SpaceFactors {
    fn default() -> Self {
        Self::from(HashMap::new())
    }
}

impl From<HashMap<char, i64>> for SpaceFactors {
    fn from(codes: HashMap<char, i64>) -> Self {
        let mut ascii = [UNASSIGNED; 128];
        for (&character, &value) in &codes {
            if let Some(slot) = ascii.get_mut(character as usize) {
                *slot = value;
            }
        }
        Self { codes, ascii }
    }
}

impl SpaceFactors {
    pub(super) fn get(&self, character: char) -> Option<i64> {
        match self.ascii.get(character as usize) {
            Some(&UNASSIGNED) => None,
            Some(&value) => Some(value),
            None => self.codes.get(&character).copied(),
        }
    }

    pub(super) fn insert(&mut self, character: char, value: i64) {
        if let Some(slot) = self.ascii.get_mut(character as usize) {
            *slot = value;
        }
        self.codes.insert(character, value);
    }

    pub(super) fn remove(&mut self, character: char) {
        if let Some(slot) = self.ascii.get_mut(character as usize) {
            *slot = UNASSIGNED;
        }
        self.codes.remove(&character);
    }

    pub(super) fn codes(&self) -> &HashMap<char, i64> {
        &self.codes
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct ShapeKey {
    font: u16,
    hyphen: i64,
    left_boundary: bool,
    right_boundary: bool,
    automatic_discretionary: bool,
}

enum Piece {
    /// `count` source characters from `first`. A boundary-only ligature has
    /// none and takes the origin of the word.
    Glyph {
        template: FontGlyph,
        first: usize,
        count: usize,
    },
    Kern(i64),
    Discretionary(usize),
}

struct WordShape {
    key: ShapeKey,
    text: Box<[u8]>,
    pieces: Box<[Piece]>,
}

#[derive(Default)]
struct ShapeSlot {
    last_miss: u64,
    shape: Option<Box<WordShape>>,
}

/// A bounded direct-mapped cache of recurring words.
#[derive(Default)]
pub(super) struct ShapeCache {
    slots: Vec<ShapeSlot>,
}

// A restored engine may assign the same font number to a different font.
impl Clone for ShapeCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn shape_hash(key: &ShapeKey, text: &[TextChar]) -> u64 {
    let mut hash = u64::from(key.font)
        | u64::from(key.left_boundary) << 16
        | u64::from(key.right_boundary) << 17
        | u64::from(key.automatic_discretionary) << 18;
    for item in text {
        hash = (hash.rotate_left(5) ^ u64::from(item.character as u32))
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    hash
}

impl ShapeCache {
    fn get(&self, hash: u64, key: &ShapeKey, text: &[TextChar]) -> Option<&WordShape> {
        let slot = (hash >> 32) as usize % SHAPE_SLOTS;
        let shape = self.slots.get(slot)?.shape.as_deref()?;
        (shape.key == *key
            && shape.text.len() == text.len()
            && shape
                .text
                .iter()
                .zip(text)
                .all(|(&byte, item)| char::from(byte) == item.character))
        .then_some(shape)
    }

    fn record_miss(&mut self, hash: u64, key: ShapeKey, word: &[TextChar], nodes: &[BoxNode]) {
        if self.slots.is_empty() {
            self.slots.resize_with(SHAPE_SLOTS, ShapeSlot::default);
        }
        let slot = &mut self.slots[(hash >> 32) as usize % SHAPE_SLOTS];
        // A one-off number or identifier should neither allocate a template
        // nor evict a frequent word. Hits still compare the whole key and text.
        if slot.last_miss == hash {
            if let Some(shape) = WordShape::new(key, word, nodes) {
                slot.shape = Some(Box::new(shape));
            }
        } else {
            slot.last_miss = hash;
        }
    }
}

impl WordShape {
    // Pair programs preserve input order. Each character belongs to one
    // output glyph, possibly as one of a ligature's original components.
    fn new(key: ShapeKey, word: &[TextChar], nodes: &[BoxNode]) -> Option<Self> {
        if nodes.len() > 2 * MAX_CACHED_WORD {
            return None;
        }
        let mut pieces = Vec::with_capacity(nodes.len());
        let mut used = 0_usize;
        for node in nodes {
            pieces.push(match node {
                BoxNode::Glyph(template) => {
                    let count = template.ligature_components().map_or(1, <[_]>::len);
                    let first = if count == 0 { 0 } else { used };
                    used += count;
                    Piece::Glyph {
                        template: template.clone(),
                        first,
                        count,
                    }
                }
                BoxNode::Kern {
                    width,
                    kind: KernKind::Normal,
                    ..
                } => Piece::Kern(*width),
                BoxNode::Discretionary { .. } => Piece::Discretionary(used.checked_sub(1)?),
                _ => return None,
            });
        }
        if used != word.len() {
            return None;
        }
        let text = word.iter().map(|item| item.character as u8).collect();
        Some(Self {
            key,
            text,
            pieces: pieces.into(),
        })
    }

    fn append(
        &self,
        word: &[TextChar],
        sources: &crate::SourceMap,
        empty: &Rc<[BoxNode]>,
        output: &mut Vec<BoxNode>,
    ) {
        let mut left = word[0].origin;
        output.extend(self.pieces.iter().map(|piece| match piece {
            Piece::Glyph {
                template,
                first,
                count,
            } => {
                let origin = match count {
                    0 => word[0].origin,
                    1 => word[*first].origin,
                    _ => join_origins(&word[*first..first + count], sources),
                };
                left = origin;
                let components = match &template.components {
                    GlyphComponents::Ligature(parts) => GlyphComponents::Ligature(
                        parts
                            .iter()
                            .zip(&word[*first..])
                            .map(|(part, item)| FontGlyph {
                                origin: item.origin,
                                ..part.clone()
                            })
                            .collect(),
                    ),
                    other => other.clone(),
                };
                BoxNode::Glyph(FontGlyph {
                    origin,
                    components,
                    ..*template
                })
            }
            Piece::Kern(width) => BoxNode::Kern {
                width: *width,
                kind: KernKind::Normal,
                origin: left,
            },
            Piece::Discretionary(index) => BoxNode::Discretionary {
                pre: Rc::clone(empty),
                post: Rc::clone(empty),
                replace: Rc::clone(empty),
                origin: word[*index].origin,
            },
        }));
    }
}

fn join_origins(word: &[TextChar], sources: &crate::SourceMap) -> Origin {
    let mut origin = word[0].origin;
    let mut span = origin.span;
    for item in &word[1..] {
        if origin.expansion != item.origin.expansion {
            return origin;
        }
        span.start = span.start.min(item.origin.span.start);
        span.end = span.end.max(item.origin.span.end);
    }
    if sources.locate(span).is_some() {
        origin.span = span;
    }
    origin
}

fn text_kind(kind: TexTokenKind) -> Option<char> {
    match kind {
        TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => Some(character),
        _ => None,
    }
}

fn with_origin(node: &BoxNode, origin: Origin) -> BoxNode {
    let mut node = node.clone();
    if let BoxNode::Glue {
        origin: current, ..
    } = &mut node
    {
        *current = origin;
    }
    node
}

/// A token list whose next entries can be read without expansion.
enum TextList {
    Body(Rc<super::Macro>, u32),
    Tokens(Rc<[TexToken]>, Option<u32>),
}

impl TextList {
    fn len(&self) -> usize {
        match self {
            Self::Body(definition, _) => definition.body.len(),
            Self::Tokens(tokens, _) => tokens.len(),
        }
    }

    fn get(&self, index: usize) -> Option<TexToken> {
        match self {
            Self::Body(definition, trace) => match definition.body.get(index) {
                Some(&BodyItem::Token(mut token)) => {
                    token.origin.expansion = Some(*trace);
                    Some(token)
                }
                _ => None,
            },
            Self::Tokens(tokens, trace) => {
                let mut token = *tokens.get(index)?;
                if trace.is_some() {
                    token.origin.expansion = *trace;
                }
                Some(token)
            }
        }
    }
}

impl TexEngine<'_> {
    /// Append the waiting literal text to the active horizontal list. Every
    /// caller would append the same characters and spaces one token at a time.
    #[inline]
    pub(super) fn run_text(&mut self) -> Result<(), CompileError> {
        let Some(builder) = self.boxes.active.last() else {
            return Ok(());
        };
        if builder.kind != BoxKind::Horizontal || self.lookahead.is_some() || self.in_source_math()
        {
            return Ok(());
        }
        self.run_horizontal_text()
    }

    fn run_horizontal_text(&mut self) -> Result<(), CompileError> {
        let next_is_text = match self.frames.last() {
            None | Some(InputFrame::File(_)) => self.input_line.is_some_and(|line| {
                self.cursor < line.end
                    && self
                        .source
                        .as_bytes()
                        .get(self.cursor)
                        .and_then(|&byte| self.ascii_catcodes.get(usize::from(byte)))
                        .is_some_and(|cat| {
                            matches!(cat, CatCode::Letter | CatCode::Other | CatCode::Space)
                        })
            }),
            Some(
                InputFrame::Body {
                    definition, index, ..
                }
                | InputFrame::BodyMany {
                    definition, index, ..
                },
            ) => {
                let index = *index as usize;
                index + 1 < definition.body.len()
                    && matches!(definition.body[index], BodyItem::Token(token)
                        if token.kind == TexTokenKind::Space || text_kind(token.kind).is_some())
            }
            Some(
                InputFrame::Argument { tokens, index, .. }
                | InputFrame::Replay { tokens, index, .. },
            ) => {
                index + 1 < tokens.len()
                    && (tokens[*index].kind == TexTokenKind::Space
                        || text_kind(tokens[*index].kind).is_some())
            }
            _ => false,
        };
        if !next_is_text
            || self.runtime.finished
            || self.command_trace != TraceLevel::Off
            || self.expanded_token_depth >= super::MAX_EXPANSION_DEPTH
            || self.raw_tokens >= self.next_token_check
            || self.preamble.is_some()
            || self.runtime.startup != super::runtime::Startup::Inactive
            || self.page.build_requested
            || self.alignment_display_waiting()
        {
            return Ok(());
        }
        let font = self.fonts.current;
        let builder = self.boxes.active.last().expect("horizontal builder");
        if self.fonts.text_metrics(font).is_none()
            || (!builder.word.characters.is_empty() && builder.word.font != font)
            || (builder.paragraph
                && (!self.typesets_paragraphs_here()
                    || builder.language
                        != super::hyphenation::language(
                            self.count_value(super::parameters::LANGUAGE),
                        )))
        {
            return Ok(());
        }
        self.converted_alias = None;
        self.raw_noexpand = false;
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        let mut spaces = None;
        let (list, frozen) = match self.frames.last() {
            Some(
                InputFrame::Body {
                    definition, trace, ..
                }
                | InputFrame::BodyMany {
                    definition, trace, ..
                },
            ) => (TextList::Body(Rc::clone(definition), *trace), false),
            Some(InputFrame::Argument { tokens, trace, .. }) => {
                (TextList::Tokens(Rc::clone(tokens), Some(*trace)), false)
            }
            Some(InputFrame::Replay { tokens, frozen, .. }) => {
                (TextList::Tokens(Rc::clone(tokens), None), *frozen)
            }
            _ => {
                self.raw_frozen = false;
                return self.run_source_text(&mut spaces);
            }
        };
        self.raw_frozen = frozen;
        self.run_list_text(&list, &mut spaces)
    }

    fn run_source_text(&mut self, spaces: &mut Option<(i64, BoxNode)>) -> Result<(), CompileError> {
        let source = self.source.clone();
        let bytes = source.as_bytes();
        let end = self.input_line.expect("text line checked").end;
        loop {
            let start = self.cursor;
            let base = self.source_base;
            let catcodes = &self.ascii_catcodes;
            let characters = bytes[start..end]
                .iter()
                .enumerate()
                .map_while(|(offset, &byte)| {
                    let cat = catcodes.get(usize::from(byte))?;
                    let at = base + start + offset;
                    matches!(cat, CatCode::Letter | CatCode::Other).then(|| TextChar {
                        character: char::from(byte),
                        origin: Origin {
                            span: Span {
                                start: at,
                                end: at + 1,
                            },
                            expansion: None,
                        },
                    })
                });
            let limit = self.next_token_check.saturating_sub(self.raw_tokens);
            let taken = append_characters(
                &mut self.boxes,
                &self.fonts,
                self.runtime.native_bootstrap,
                limit,
                characters,
            );
            if taken != 0 {
                self.unproductive_expansions = 0;
                self.cursor += taken;
                self.raw_tokens += taken;
                self.line_state = LineState::MidLine;
            }
            if self.cursor >= end
                || self.raw_tokens >= self.next_token_check
                || self.ascii_catcodes.get(usize::from(bytes[self.cursor])) != Some(&CatCode::Space)
            {
                return Ok(());
            }
            let at = self.source_base + self.cursor;
            self.cursor += 1;
            match self.line_state {
                LineState::MidLine => {
                    self.line_state = LineState::SkipBlanks;
                    self.unproductive_expansions = 0;
                    self.raw_tokens += 1;
                    let origin = Origin {
                        span: Span {
                            start: at,
                            end: at + 1,
                        },
                        expansion: None,
                    };
                    self.append_text_space(origin, spaces)?;
                }
                LineState::SkipBlanks | LineState::NewLine => {}
            }
        }
    }

    fn run_list_text(
        &mut self,
        list: &TextList,
        spaces: &mut Option<(i64, BoxNode)>,
    ) -> Result<(), CompileError> {
        // The last token retires its list and becomes diagnostic context.
        let end = list.len() - 1;
        loop {
            let start = self.text_list_index();
            let limit = self
                .next_token_check
                .saturating_sub(self.raw_tokens)
                .min(end.saturating_sub(start));
            let characters = (start..).map_while(|index| {
                let token = list.get(index)?;
                Some(TextChar {
                    character: text_kind(token.kind)?,
                    origin: token.origin,
                })
            });
            let taken = append_characters(
                &mut self.boxes,
                &self.fonts,
                self.runtime.native_bootstrap,
                limit,
                characters,
            );
            self.raw_tokens += taken;
            let at = start + taken;
            let space = (at < end && self.raw_tokens < self.next_token_check)
                .then(|| list.get(at))
                .flatten()
                .filter(|token| token.kind == TexTokenKind::Space);
            if taken != 0 || space.is_some() {
                self.unproductive_expansions = 0;
            }
            self.advance_text_list(taken + usize::from(space.is_some()));
            let Some(space) = space else {
                return Ok(());
            };
            self.raw_tokens += 1;
            self.append_text_space(space.origin, spaces)?;
        }
    }

    fn text_list_index(&self) -> usize {
        match self.frames.last() {
            Some(InputFrame::Body { index, .. } | InputFrame::BodyMany { index, .. }) => {
                *index as usize
            }
            Some(InputFrame::Argument { index, .. } | InputFrame::Replay { index, .. }) => *index,
            _ => unreachable!("text list frame checked"),
        }
    }

    fn advance_text_list(&mut self, count: usize) {
        match self.frames.last_mut() {
            Some(InputFrame::Body { index, .. } | InputFrame::BodyMany { index, .. }) => {
                *index += count as u32;
            }
            Some(InputFrame::Argument { index, .. } | InputFrame::Replay { index, .. }) => {
                *index += count;
            }
            _ => unreachable!("text list frame checked"),
        }
    }

    /// The font and glue parameters cannot change during one run.
    fn append_text_space(
        &mut self,
        origin: Origin,
        spaces: &mut Option<(i64, BoxNode)>,
    ) -> Result<(), CompileError> {
        let factor = self
            .boxes
            .active
            .last()
            .expect("horizontal builder")
            .spacefactor;
        let space = match spaces {
            Some((known, node)) if *known == factor => with_origin(node, origin),
            _ => {
                let node = self.box_space_node(factor, origin)?;
                *spaces = Some((factor, node.clone()));
                node
            }
        };
        self.append_box_node(space, origin)
    }

    /// Shape a finished word and append its nodes.
    pub(super) fn append_shaped_word(
        &mut self,
        word: &TextWord,
        origin: Origin,
        left_boundary: bool,
        right_boundary: bool,
    ) -> Result<(), CompileError> {
        let text = word.characters.as_slice();
        let cache = (text.len() <= MAX_CACHED_WORD
            && self.fonts.text_metrics(word.font).is_some()
            && self.command_trace == TraceLevel::Off
            && self.current_alignment_tail().is_none())
        .then(|| {
            let automatic_discretionary = self.in_source_paragraph();
            let key = ShapeKey {
                font: word.font,
                hyphen: if automatic_discretionary {
                    self.source_font_hyphen_char(word.font)
                } else {
                    0
                },
                left_boundary,
                right_boundary,
                automatic_discretionary,
            };
            (shape_hash(&key, text), key)
        });
        if let Some((hash, key)) = cache
            && let Some(shape) = self.fonts.shapes.get(hash, &key, text)
            && self.boxes.reserve_nodes(shape.pieces.len())
        {
            let builder = self.boxes.active.last_mut().expect("active glyph builder");
            shape.append(
                text,
                &self.source_map,
                &self.boxes.empty_nodes,
                &mut builder.nodes,
            );
            return Ok(());
        }
        let mut scratch = std::mem::take(&mut self.boxes.shaping);
        let mut glyphs = std::mem::take(&mut scratch.glyphs);
        glyphs.try_reserve(text.len()).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate box word glyphs")
        })?;
        for item in text {
            glyphs.push(self.font_glyph(word.font, item.character, item.origin)?);
        }
        self.box_shape_word(&mut glyphs, &mut scratch, left_boundary, right_boundary)?;
        if let Some((hash, key)) = cache {
            self.fonts
                .shapes
                .record_miss(hash, key, text, &scratch.output);
        }
        for node in scratch.output.drain(..) {
            self.append_box_node_raw(node, origin)?;
        }
        scratch.glyphs = glyphs;
        scratch.clear();
        self.boxes.shaping = scratch;
        Ok(())
    }
}

/// Add characters present in the current font to the pending word and fold
/// their space factors. Returns how many were taken.
fn append_characters(
    boxes: &mut super::boxes::State,
    fonts: &super::fonts::State,
    native_bootstrap: bool,
    limit: usize,
    characters: impl Iterator<Item = TextChar>,
) -> usize {
    let metrics = fonts
        .text_metrics(fonts.current)
        .expect("text font checked");
    let (builder, factors) = boxes.text_builder();
    let word = &mut builder.word;
    word.font = fonts.current;
    let before = word.characters.len();
    let limit = limit.min(super::boxes::MAX_LIST_NODES.saturating_sub(before));
    let mut spacefactor = builder.spacefactor;
    for item in characters.take(limit) {
        // Leave the first unhandled token to the ordinary reader so that
        // missing glyphs and failed allocations report the right origin.
        if !u8::try_from(item.character as u32).is_ok_and(|code| metrics.has_glyph(code))
            || word.characters.try_reserve(1).is_err()
        {
            break;
        }
        let factor = factors
            .get(item.character)
            .unwrap_or_else(|| super::boxes::default_sfcode(item.character, native_bootstrap));
        spacefactor = super::boxes::next_space_factor(spacefactor, factor);
        word.characters.push(item);
    }
    builder.spacefactor = spacefactor;
    word.characters.len() - before
}
