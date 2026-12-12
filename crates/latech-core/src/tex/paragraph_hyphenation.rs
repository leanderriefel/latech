//! TeX's second-pass word eligibility and font reconstruction context.
//!
//! The paragraph traversal initiates a scan after each glue node. Glyph runs
//! elsewhere, including the paragraph's first word, are not independent
//! attempts. Discretionary replacement lists and child boxes are never flattened
//! into this traversal. Language whatsits update the current language and
//! minima both in the outer traversal and before the first candidate letter.

use super::TexEngine;
use super::boxes::{BoxNode, FontGlyph, KernKind};
use super::hyphenation::HyphenationPoint;
use super::paragraph::Language;
use crate::{CompileError, Origin};

const MAX_LETTERS: usize = 63;
const MAX_WORDS: usize = 65_536;
const MAX_SCAN_WORK: usize = 2_000_000;

/// An eligible TeX word prefix, using original characters and byte offsets.
/// A longer glyph run may contribute only its first 63 characters. Ligatures
/// that do not fit completely are excluded completely, rather than split.
pub(super) struct Word {
    pub(super) font: u16,
    pub(super) text: String,
    pub(super) origin: Origin,
    pub(super) points: Vec<HyphenationPoint>,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) letters: Vec<FontGlyph>,
    pub(super) initial: Option<FontGlyph>,
    pub(super) left_boundary: bool,
    pub(super) right_boundary: Option<u8>,
}

impl TexEngine<'_> {
    /// Identify precisely the word attempts made by TeX's hyphenating pass.
    ///
    /// Minima start at the captured paragraph values and change at language
    /// whatsits. A valid hyphen character code
    /// enables an attempt even when its glyph is absent from the font. Missing
    /// glyph handling belongs to reconstitution, not this eligibility scan.
    pub(super) fn source_hyphenation_words(
        &self,
        nodes: &[BoxNode],
        initial: Language,
    ) -> Result<Vec<Word>, CompileError> {
        let mut work = nodes.len();
        if work > MAX_SCAN_WORK {
            return Err(self.source_map.error(
                self.source_map.main_origin(),
                "paragraph hyphenation eligibility exceeds the node-work budget",
            ));
        }
        let mut language = initial;
        let mut words = Vec::new();
        let mut auto_breaking = true;
        for (index, node) in nodes.iter().enumerate() {
            if let BoxNode::MathBoundary { after, .. } = node
                && !node.is_text_direction()
            {
                auto_breaking = *after;
                continue;
            }
            if let BoxNode::Language { value, .. } = node {
                language = *value;
                continue;
            }
            let BoxNode::Glue { origin, .. } = node else {
                continue;
            };
            if !auto_breaking {
                continue;
            }
            let Some(word) =
                self.source_hyphenation_word(nodes, index + 1, &mut language, &mut work, *origin)?
            else {
                continue;
            };
            if words.len() == MAX_WORDS {
                return Err(self.source_map.error(
                    word.origin,
                    "paragraph hyphenation eligibility exceeds 65536 words",
                ));
            }
            words.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(word.origin, "unable to allocate eligible paragraph words")
            })?;
            words.push(word);
        }
        Ok(words)
    }

    fn source_hyphenation_word(
        &self,
        nodes: &[BoxNode],
        mut cursor: usize,
        language: &mut Language,
        work: &mut usize,
        origin: Origin,
    ) -> Result<Option<Word>, CompileError> {
        // TeX skips punctuation, empty ligatures, normal font kerns and
        // whatsits before the first letter. An uppercase first letter stops
        // the entire attempt when uchyph is not positive.
        let (font, word_origin) = loop {
            let Some(node) = nodes.get(cursor) else {
                return Ok(None);
            };
            self.hyphenation_scan_step(work, origin)?;
            match node {
                BoxNode::Language { value, .. } => *language = *value,
                BoxNode::Glyph(glyph) => {
                    let Some(first) = first_component(glyph) else {
                        cursor += 1;
                        continue;
                    };
                    if let Some(lowercase) =
                        self.hyphenation_lowercase(language.language, first.character)
                    {
                        if lowercase != first.character && self.count_value(41031) <= 0 {
                            return Ok(None);
                        }
                        let hyphen = self.source_font_hyphen_char(first.font);
                        if !(0..=255).contains(&hyphen) {
                            return Ok(None);
                        }
                        break (first.font, first.origin);
                    }
                }
                BoxNode::Kern {
                    kind: KernKind::Normal,
                    ..
                }
                | BoxNode::Special(_)
                | BoxNode::Image { .. }
                | BoxNode::PdfGraphics { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::DeferredOutput(_) => {}
                node if node.is_text_direction() => {}
                _ => return Ok(None),
            }
            cursor += 1;
        };
        let left_min = usize::from(language.left_min);
        let right_min = usize::from(language.right_min);
        if left_min + right_min > MAX_LETTERS {
            return Ok(None);
        }

        let mut text = String::new();
        text.try_reserve(MAX_LETTERS * 4).map_err(|_| {
            self.source_map
                .error(word_origin, "unable to allocate paragraph hyphenation word")
        })?;
        let first = cursor;
        let mut end = cursor;
        let boundary = self.source_font_boundary_char(font);
        let mut right_boundary = None;
        let mut letters = Vec::new();
        letters.try_reserve(8).map_err(|_| {
            self.source_map.error(
                word_origin,
                "unable to allocate original hyphenation letters",
            )
        })?;
        // A ligature commits its components only after every component passed
        // the lccode and 63-character checks. Font identity is the ligature's
        // font here, even though the initial search used its first component.
        while let Some(node) = nodes.get(cursor) {
            self.hyphenation_scan_step(work, word_origin)?;
            match node {
                BoxNode::Glyph(glyph) if glyph.font == font => {
                    if let Some(parts) = glyph.ligature_components() {
                        if let Some(part) = parts.first() {
                            right_boundary = Some(self.hyphenation_character_code(part)?);
                        }
                        let mut count = 0usize;
                        let mut complete = true;
                        for part in parts.iter() {
                            self.hyphenation_scan_step(work, word_origin)?;
                            if letters.len() + count == MAX_LETTERS
                                || self
                                    .hyphenation_lowercase(language.language, part.character)
                                    .is_none()
                            {
                                complete = false;
                                break;
                            }
                            count += 1;
                        }
                        if !complete {
                            break;
                        }
                        text.extend(parts.iter().map(|part| part.character));
                        letters.try_reserve(count).map_err(|_| {
                            self.source_map.error(
                                word_origin,
                                "unable to allocate original hyphenation letters",
                            )
                        })?;
                        letters.extend(parts.iter().cloned());
                        right_boundary = if glyph.right_boundary_hit {
                            boundary
                        } else {
                            None
                        };
                    } else {
                        right_boundary = Some(self.hyphenation_character_code(glyph)?);
                        if letters.len() == MAX_LETTERS
                            || self
                                .hyphenation_lowercase(language.language, glyph.character)
                                .is_none()
                        {
                            break;
                        }
                        text.push(glyph.character);
                        letters.try_reserve(1).map_err(|_| {
                            self.source_map.error(
                                word_origin,
                                "unable to allocate original hyphenation letters",
                            )
                        })?;
                        letters.push(glyph.clone());
                        right_boundary = None;
                    }
                }
                BoxNode::Kern {
                    kind: KernKind::Normal,
                    ..
                } => {
                    right_boundary = boundary;
                }
                _ => break,
            }
            cursor += 1;
            end = cursor;
        }
        if letters.len() < left_min + right_min {
            return Ok(None);
        }

        // TeX validates the entire remaining character/ligature/normal-kern
        // suffix before accepting this prefix. In particular, a following box,
        // rule or discretionary vetoes an otherwise valid word. A font change,
        // punctuation, or the 64th character does not by itself veto it.
        while let Some(node) = nodes.get(cursor) {
            self.hyphenation_scan_step(work, word_origin)?;
            match node {
                BoxNode::Glyph(_)
                | BoxNode::Kern {
                    kind: KernKind::Normal,
                    ..
                } => cursor += 1,
                BoxNode::Kern { .. }
                | BoxNode::Glue { .. }
                | BoxNode::Penalty { .. }
                | BoxNode::Mark { .. }
                | BoxNode::Adjustment { .. }
                | BoxNode::Insertion { .. }
                | BoxNode::Special(_)
                | BoxNode::Image { .. }
                | BoxNode::PdfGraphics { .. }
                | BoxNode::PdfObject { .. }
                | BoxNode::PdfLink { .. }
                | BoxNode::Language { .. }
                | BoxNode::DeferredOutput(_) => break,
                node if node.is_text_direction() => break,
                _ => return Ok(None),
            }
        }
        let points = self
            .hyphenation_points(i64::from(language.language), &text, left_min, right_min)
            .map_err(|message| {
                self.source_map.error(
                    word_origin,
                    format!("source paragraph hyphenation: {message}"),
                )
            })?;
        // A same-font punctuation predecessor participates in hu[0] and is
        // removed with the original word. A foreign-font predecessor remains,
        // but TeX restarts reconstruction at an implicit left boundary. Other
        // predecessors request that restart only for a left-hit ligature.
        let (start, initial, left_boundary) = match first
            .checked_sub(1)
            .and_then(|index| nodes.get(index))
        {
            Some(BoxNode::Glyph(glyph)) if glyph.font == font => {
                (first - 1, Some(glyph.clone()), glyph.left_boundary_hit)
            }
            Some(BoxNode::Glyph(_)) => (first, None, true),
            _ => (
                first,
                None,
                matches!(nodes.get(first), Some(BoxNode::Glyph(glyph)) if glyph.ligature_components().is_some() && glyph.left_boundary_hit),
            ),
        };
        Ok(Some(Word {
            font,
            text,
            origin: word_origin,
            points,
            start,
            end,
            letters,
            initial,
            left_boundary,
            right_boundary,
        }))
    }

    fn hyphenation_character_code(&self, glyph: &FontGlyph) -> Result<u8, CompileError> {
        u8::try_from(glyph.character).map_err(|_| {
            self.source_map.error(
                glyph.origin,
                "TeX hyphenation reconstruction requires byte font character codes",
            )
        })
    }

    fn hyphenation_scan_step(&self, work: &mut usize, origin: Origin) -> Result<(), CompileError> {
        if *work == MAX_SCAN_WORK {
            return Err(self.source_map.error(
                origin,
                "paragraph hyphenation eligibility exceeds the node-work budget",
            ));
        }
        *work += 1;
        Ok(())
    }
}

fn first_component(glyph: &FontGlyph) -> Option<&FontGlyph> {
    match glyph.ligature_components() {
        Some(parts) => parts.first(),
        None => Some(glyph),
    }
}
