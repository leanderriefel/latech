//! Bounded OpenType shaping for native article text layout.
//!
//! Canonical combining-class ordering runs before horizontal GPOS PairPos
//! `xPlacement`/`xAdvance` values, GPOS MarkBasePos/MarkMarkPos anchor
//! attachments and GPOS CursivePos format 1 attachment chains. GSUB
//! default-feature lookups run before GPOS: single, multiple, alternate,
//! ligature, contextual, chaining-contextual and reverse-chaining contextual
//! single substitutions (including extension lookup type 7) use the first
//! strong script's default language system. The `kern` feature uses PairPos
//! formats 1 and 2, the `mark`/`mkmk` features use MarkBasePos and MarkMarkPos
//! format 1, and the `curs` feature uses CursivePos format 1 entry/exit anchor
//! records with LTR horizontal adjustments and attachment-offset propagation.
//! GDEF glyph classes, mark attachment classes and mark glyph sets filter
//! lookups with nonzero lookup flags. Other GPOS features and lookups, vertical
//! positioning, language-specific LangSys records and bidi reordering remain
//! separate work.

use crate::{Font, Glyph};

const GPOS_HEADER_SIZE: usize = 10;
const GSUB_HEADER_SIZE: usize = 10;
const MAX_PAIR_CLASS_ENTRIES: usize = 1_000_000;
const MAX_MARK_CLASSES: usize = 256;
const MAX_MARK_ANCHORS: usize = 1_000_000;
const MAX_MARK_GLYPH_SETS: usize = 4096;
const MAX_MARK_GLYPH_SET_GLYPHS: usize = 1_000_000;
const MAX_LIGATURE_RULES: usize = 65_536;
const MAX_LIGATURE_COMPONENTS: usize = 32;
const MAX_LIGATURE_SOURCE_BYTES: usize = 64;
const MAX_SUBSTITUTION_RULES: usize = 65_536;
const MAX_MULTIPLE_GLYPHS: usize = 32;
const MAX_ALTERNATE_GLYPHS: usize = 64;
const MAX_CONTEXT_GLYPHS: usize = 32;
const MAX_CONTEXT_RECORDS: usize = 64;
const MAX_CONTEXT_DEPTH: u8 = 8;
const LOOKUP_FLAG_RIGHT_TO_LEFT: u16 = 0x0001;
const LOOKUP_FLAG_IGNORE_BASE_GLYPHS: u16 = 0x0002;
const LOOKUP_FLAG_IGNORE_LIGATURES: u16 = 0x0004;
const LOOKUP_FLAG_IGNORE_MARKS: u16 = 0x0008;
const LOOKUP_FLAG_USE_MARK_FILTERING_SET: u16 = 0x0010;
const GSUB_DEFAULT_FEATURES: [[u8; 4]; 7] = [
    *b"ccmp", *b"locl", *b"rlig", *b"liga", *b"clig", *b"calt", *b"rclt",
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    /// Horizontal placement relative to the pen before this glyph, in design units.
    pub x_offset: i64,
    /// Vertical placement relative to the baseline, in design units.
    pub y_offset: i64,
    /// Advance after GSUB/GPOS adjustments, in design units.
    pub advance: i64,
    /// Source byte range represented by this shaped glyph, relative to the shaped text.
    pub byte_start: usize,
    pub byte_len: usize,
    /// Substituted physical glyph; `None` keeps the source character's glyph.
    pub glyph_id: Option<u16>,
}

#[derive(Debug, Default)]
pub(crate) struct ShapedText {
    pub glyphs: Vec<ShapedGlyph>,
    pub width: i64,
    pub adjusted: bool,
}

#[derive(Debug, Default)]
pub(crate) struct KernData {
    gdef: Option<GdefData>,
    kern_scripts: Vec<ScriptLookups>,
    mark_scripts: Vec<ScriptLookups>,
    mark_mark_scripts: Vec<ScriptLookups>,
    cursive_scripts: Vec<ScriptLookups>,
    kern_lookups: Vec<Option<PairLookup>>,
    mark_lookups: Vec<Option<MarkLookup>>,
    mark_mark_lookups: Vec<Option<MarkAttachmentLookup>>,
    cursive_lookups: Vec<Option<CursiveLookup>>,
}

#[derive(Debug, Default)]
pub(crate) struct GsubData {
    gdef: Option<GdefData>,
    scripts: Vec<ScriptLookups>,
    lookups: Vec<Option<GsubLookup>>,
}

#[derive(Clone, Copy, Debug, Default)]
struct LookupFlags {
    raw: u16,
    mark_filtering_set: Option<u16>,
}

#[derive(Debug, Default)]
struct GdefData {
    glyph_classes: ClassDef,
    mark_attach_classes: ClassDef,
    mark_glyph_sets: Vec<Coverage>,
}

impl GdefData {
    fn has_glyph_classes(&self) -> bool {
        !matches!(self.glyph_classes, ClassDef::Empty)
    }

    fn glyph_class(&self, glyph: u16) -> u8 {
        u8::try_from(self.glyph_classes.class(glyph)).unwrap_or(0)
    }

    fn is_mark(&self, glyph: u16) -> bool {
        self.glyph_class(glyph) == 3
    }

    fn mark_attach_class(&self, glyph: u16) -> u16 {
        self.mark_attach_classes.class(glyph)
    }

    fn mark_in_set(&self, set: u16, glyph: u16) -> bool {
        self.mark_glyph_sets
            .get(usize::from(set))
            .is_some_and(|coverage| coverage.index(glyph).is_some())
    }
}

#[derive(Clone, Copy)]
struct LookupFilter<'a> {
    gdef: Option<&'a GdefData>,
    flags: LookupFlags,
}

impl<'a> LookupFilter<'a> {
    fn new(gdef: Option<&'a GdefData>, flags: LookupFlags) -> Self {
        Self { gdef, flags }
    }

    fn ignores(&self, glyph: u16) -> bool {
        let Some(gdef) = self.gdef else {
            return false;
        };
        match gdef.glyph_class(glyph) {
            1 => self.flags.raw & LOOKUP_FLAG_IGNORE_BASE_GLYPHS != 0,
            2 => self.flags.raw & LOOKUP_FLAG_IGNORE_LIGATURES != 0,
            3 => {
                if self.flags.raw & LOOKUP_FLAG_IGNORE_MARKS != 0 {
                    return true;
                }
                if self.flags.raw & LOOKUP_FLAG_USE_MARK_FILTERING_SET != 0 {
                    return !self
                        .flags
                        .mark_filtering_set
                        .is_some_and(|set| gdef.mark_in_set(set, glyph));
                }
                let attachment_type = self.flags.raw >> 8;
                attachment_type != 0 && gdef.mark_attach_class(glyph) != attachment_type
            }
            _ => false,
        }
    }
}

fn glyph_is_mark_in(gdef: Option<&GdefData>, lookup: &MarkLookup, glyph: u16) -> bool {
    match gdef {
        Some(gdef) if gdef.has_glyph_classes() => gdef.is_mark(glyph),
        _ => lookup.is_mark(glyph),
    }
}

#[derive(Debug)]
struct ScriptLookups {
    tag: [u8; 4],
    lookups: Vec<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GposLookupKind {
    Pair,
    Mark,
    MarkMark,
    Cursive,
}

impl KernData {
    fn kern_lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.kern_scripts, tag)
    }

    fn mark_lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.mark_scripts, tag)
    }

    fn mark_mark_lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.mark_mark_scripts, tag)
    }

    fn cursive_lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.cursive_scripts, tag)
    }

    fn ordered_lookups_for(&self, tag: [u8; 4]) -> Vec<(u16, GposLookupKind)> {
        let mut lookups = Vec::new();
        for &(indices, kind) in &[
            (self.kern_lookups_for(tag), GposLookupKind::Pair),
            (self.mark_lookups_for(tag), GposLookupKind::Mark),
            (self.mark_mark_lookups_for(tag), GposLookupKind::MarkMark),
            (self.cursive_lookups_for(tag), GposLookupKind::Cursive),
        ] {
            if let Some(indices) = indices {
                lookups.extend(indices.iter().map(|&index| (index, kind)));
            }
        }
        lookups.sort_unstable_by_key(|&(index, _)| index);
        lookups.dedup_by_key(|entry| entry.0);
        lookups
    }

    fn pair_lookup(&self, index: u16) -> Option<&PairLookup> {
        self.kern_lookups.get(usize::from(index))?.as_ref()
    }

    fn mark_lookup(&self, index: u16) -> Option<&MarkLookup> {
        self.mark_lookups.get(usize::from(index))?.as_ref()
    }

    fn mark_mark_lookup(&self, index: u16) -> Option<&MarkAttachmentLookup> {
        self.mark_mark_lookups.get(usize::from(index))?.as_ref()
    }

    fn cursive_lookup(&self, index: u16) -> Option<&CursiveLookup> {
        self.cursive_lookups.get(usize::from(index))?.as_ref()
    }
}

impl GsubData {
    fn lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.scripts, tag)
    }

    fn lookup(&self, index: u16) -> Option<&GsubLookup> {
        self.lookups.get(usize::from(index))?.as_ref()
    }
}

fn lookups_for(scripts: &[ScriptLookups], tag: [u8; 4]) -> Option<&[u16]> {
    scripts
        .iter()
        .find(|script| script.tag == tag)
        .or_else(|| scripts.iter().find(|script| &script.tag == b"DFLT"))
        .map(|script| script.lookups.as_slice())
}

#[derive(Debug)]
struct GsubLookup {
    flags: LookupFlags,
    subtables: Vec<GsubSubtable>,
}

impl GsubLookup {
    fn is_reverse(&self) -> bool {
        !self.subtables.is_empty()
            && self
                .subtables
                .iter()
                .all(|subtable| matches!(subtable, GsubSubtable::ReverseChaining(_)))
    }
}

#[derive(Debug)]
enum GsubSubtable {
    Single(SingleSubtable),
    Multiple(MultipleSubtable),
    Alternate(AlternateSubtable),
    Ligature(LigatureSubtable),
    Contextual(ContextualSubtable),
    Chaining(ChainingSubtable),
    ReverseChaining(ReverseChainingSubtable),
}

#[derive(Debug)]
struct SingleSubtable {
    coverage: Coverage,
    substitutes: Vec<u16>,
}

#[derive(Debug)]
struct MultipleSubtable {
    coverage: Coverage,
    sequences: Vec<Vec<u16>>,
}

#[derive(Debug)]
struct AlternateSubtable {
    coverage: Coverage,
    alternates: Vec<Vec<u16>>,
}

#[derive(Debug)]
struct LigatureSubtable {
    coverage: Coverage,
    sets: Vec<Vec<LigatureRule>>,
}

#[derive(Debug)]
struct LigatureRule {
    output: u16,
    /// Following component glyphs; the first component comes from coverage.
    components: Vec<u16>,
}

#[derive(Debug)]
struct ContextualSubtable {
    kind: ContextualKind,
}

#[derive(Debug)]
enum ContextualKind {
    Format1 {
        coverage: Coverage,
        sets: Vec<Vec<ContextRule>>,
    },
    Format2 {
        coverage: Coverage,
        classes: ClassDef,
        sets: Vec<Option<Vec<ContextRule>>>,
        set_count: u16,
    },
    Format3 {
        input: Vec<Coverage>,
        records: Vec<LookupRecord>,
    },
}

#[derive(Debug)]
struct ChainingSubtable {
    kind: ChainingKind,
}

#[derive(Debug)]
enum ChainingKind {
    Format1 {
        coverage: Coverage,
        sets: Vec<Vec<ChainRule>>,
    },
    Format2 {
        coverage: Coverage,
        backtrack_classes: ClassDef,
        input_classes: ClassDef,
        lookahead_classes: ClassDef,
        sets: Vec<Option<Vec<ChainRule>>>,
        set_count: u16,
    },
    Format3 {
        backtrack: Vec<Coverage>,
        input: Vec<Coverage>,
        lookahead: Vec<Coverage>,
        records: Vec<LookupRecord>,
    },
}

#[derive(Debug)]
struct ContextRule {
    /// Glyph IDs (format 1) or class IDs (format 2) after the first input glyph.
    input: Vec<u16>,
    records: Vec<LookupRecord>,
}

#[derive(Debug)]
struct ReverseChainingSubtable {
    coverage: Coverage,
    /// Coverages in nearest-preceding-first order.
    backtrack: Vec<Coverage>,
    /// Coverages in nearest-following-first order.
    lookahead: Vec<Coverage>,
    /// Substitutes indexed by input coverage index.
    substitutes: Vec<u16>,
}

#[derive(Debug)]
struct ChainRule {
    /// Stored closest-preceding glyph first, as in the OpenType table.
    backtrack: Vec<u16>,
    /// Glyph IDs (format 1) or class IDs (format 2) after the first input glyph.
    input: Vec<u16>,
    lookahead: Vec<u16>,
    records: Vec<LookupRecord>,
}

#[derive(Clone, Copy, Debug)]
struct LookupRecord {
    sequence_index: u16,
    lookup_index: u16,
}

#[derive(Debug)]
struct PairLookup {
    flags: LookupFlags,
    subtables: Vec<PairSubtable>,
}

#[derive(Debug)]
struct MarkAttachmentLookup {
    flags: LookupFlags,
    subtables: Vec<MarkAttachmentSubtable>,
}

#[derive(Debug)]
struct MarkLookup {
    flags: LookupFlags,
    subtables: Vec<MarkSubtable>,
}

#[derive(Debug)]
enum MarkSubtable {
    Base(MarkAttachmentSubtable),
    Ligature(MarkLigatureSubtable),
}

#[derive(Debug)]
struct MarkLigatureSubtable {
    mark_coverage: Coverage,
    ligature_coverage: Coverage,
    marks: Vec<MarkRecord>,
    /// Component anchors indexed by ligature coverage, component, and mark class.
    ligatures: Vec<Vec<Vec<Option<Anchor>>>>,
}

#[derive(Debug)]
struct CursiveLookup {
    flags: LookupFlags,
    subtables: Vec<CursiveSubtable>,
}

#[derive(Debug)]
struct CursiveSubtable {
    coverage: Coverage,
    records: Vec<CursiveRecord>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CursiveRecord {
    entry: Option<Anchor>,
    exit: Option<Anchor>,
}

#[derive(Debug)]
struct MarkAttachmentSubtable {
    mark_coverage: Coverage,
    base_coverage: Coverage,
    marks: Vec<MarkRecord>,
    bases: Vec<Vec<Option<Anchor>>>,
}

#[derive(Clone, Copy, Debug)]
struct MarkRecord {
    class: u16,
    anchor: Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Anchor {
    x: i16,
    y: i16,
}

impl MarkLookup {
    fn is_mark(&self, glyph: u16) -> bool {
        self.subtables.iter().any(|subtable| match subtable {
            MarkSubtable::Base(base) => base.mark_coverage.index(glyph).is_some(),
            MarkSubtable::Ligature(ligature) => ligature.mark_coverage.index(glyph).is_some(),
        })
    }
}

impl MarkLigatureSubtable {
    #[cfg(test)]
    fn attachment(&self, ligature: u16, mark: u16, component: usize) -> Option<(Anchor, Anchor)> {
        let mark_index = self.mark_coverage.index(mark)?;
        let record = self.marks.get(mark_index)?;
        let ligature_index = self.ligature_coverage.index(ligature)?;
        let anchor = *self
            .ligatures
            .get(ligature_index)?
            .get(component)?
            .get(usize::from(record.class))?
            .as_ref()?;
        Some((anchor, record.anchor))
    }

    fn has_mark_anchor(&self, mark: u16) -> bool {
        let Some(mark_index) = self.mark_coverage.index(mark) else {
            return false;
        };
        let Some(record) = self.marks.get(mark_index) else {
            return false;
        };
        self.ligatures.iter().any(|components| {
            components.iter().any(|anchors| {
                anchors
                    .get(usize::from(record.class))
                    .is_some_and(Option::is_some)
            })
        })
    }
}

impl MarkAttachmentSubtable {
    fn attachment(&self, base: u16, mark: u16) -> Option<(Anchor, Anchor)> {
        let mark_index = self.mark_coverage.index(mark)?;
        let record = self.marks.get(mark_index)?;
        let base_index = self.base_coverage.index(base)?;
        let anchor = *self
            .bases
            .get(base_index)?
            .get(usize::from(record.class))?
            .as_ref()?;
        Some((anchor, record.anchor))
    }
}

#[derive(Debug)]
enum PairSubtable {
    Format1(PairPos1),
    Format2(PairPos2),
}

#[derive(Debug)]
struct PairPos1 {
    coverage: Coverage,
    sets: Vec<Vec<(u16, PairAdjust)>>,
}

#[derive(Debug)]
struct PairPos2 {
    coverage: Coverage,
    classes1: ClassDef,
    classes2: ClassDef,
    class1_count: u16,
    class2_count: u16,
    matrix: Vec<PairAdjust>,
}

#[derive(Debug)]
enum Coverage {
    Glyphs(Vec<u16>),
    Ranges(Vec<(u16, u16, u16)>),
}

impl Coverage {
    fn index(&self, glyph: u16) -> Option<usize> {
        match self {
            Self::Glyphs(glyphs) => glyphs.binary_search(&glyph).ok(),
            Self::Ranges(ranges) => {
                let position = ranges.partition_point(|&(start, _, _)| start <= glyph);
                let &(start, end, index) = ranges.get(position.checked_sub(1)?)?;
                (glyph <= end).then(|| usize::from(index) + usize::from(glyph - start))
            }
        }
    }

    fn glyphs(&self) -> Vec<u16> {
        match self {
            Self::Glyphs(glyphs) => glyphs.clone(),
            Self::Ranges(ranges) => {
                let mut glyphs = Vec::new();
                for &(start, end, _) in ranges {
                    glyphs.extend(start..=end);
                }
                glyphs
            }
        }
    }

    fn glyph_count(&self) -> Option<usize> {
        match self {
            Self::Glyphs(glyphs) => Some(glyphs.len()),
            Self::Ranges(ranges) => ranges.iter().try_fold(0_usize, |total, &(start, end, _)| {
                total.checked_add(usize::from(end - start) + 1)
            }),
        }
    }
}

#[derive(Debug, Default)]
enum ClassDef {
    #[default]
    Empty,
    Ranges(Vec<(u16, u16, u16)>),
}

impl ClassDef {
    fn class(&self, glyph: u16) -> u16 {
        let Self::Ranges(ranges) = self else {
            return 0;
        };
        let position = ranges.partition_point(|&(start, _, _)| start <= glyph);
        let Some(&(start, end, class)) = position.checked_sub(1).and_then(|i| ranges.get(i)) else {
            return 0;
        };
        if start <= glyph && glyph <= end {
            class
        } else {
            0
        }
    }

    fn fits(&self, class_count: u16) -> bool {
        match self {
            Self::Empty => true,
            Self::Ranges(ranges) => ranges.iter().all(|&(_, _, class)| class < class_count),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PairAdjust {
    first_x_placement: i16,
    first_x_advance: i16,
    second_x_placement: i16,
    second_x_advance: i16,
}

impl PairAdjust {
    fn is_zero(self) -> bool {
        self.first_x_placement == 0
            && self.first_x_advance == 0
            && self.second_x_placement == 0
            && self.second_x_advance == 0
    }
}

impl PairSubtable {
    fn adjust(&self, first: u16, second: u16) -> Option<PairAdjust> {
        match self {
            Self::Format1(position) => {
                let index = position.coverage.index(first)?;
                let pairs = position.sets.get(index)?;
                let found = pairs
                    .binary_search_by_key(&second, |&(glyph, _)| glyph)
                    .ok()?;
                Some(pairs[found].1)
            }
            Self::Format2(position) => {
                position.coverage.index(first)?;
                let class1 = position.classes1.class(first);
                let class2 = position.classes2.class(second);
                if class1 >= position.class1_count || class2 >= position.class2_count {
                    return None;
                }
                let index =
                    usize::from(class1) * usize::from(position.class2_count) + usize::from(class2);
                position.matrix.get(index).copied()
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ValueFormat {
    bits: u16,
    size: usize,
}

impl ValueFormat {
    fn parse(bits: u16) -> Option<Self> {
        if bits & !0x00ff != 0 {
            return None;
        }
        Some(Self {
            bits,
            size: bits.count_ones() as usize * 2,
        })
    }
}

#[derive(Clone, Copy, Default)]
struct XValue {
    placement: i16,
    advance: i16,
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn i16_at(data: &[u8], offset: usize) -> Option<i16> {
    u16_at(data, offset).map(|value| value as i16)
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn add(left: usize, right: usize) -> Option<usize> {
    left.checked_add(right)
}

fn read_x_value(data: &[u8], offset: usize, format: ValueFormat) -> Option<XValue> {
    let mut position = offset;
    let mut value = XValue::default();
    for bit in 0..8 {
        let flag = 1_u16 << bit;
        if format.bits & flag == 0 {
            continue;
        }
        let field = i16_at(data, position)?;
        position = position.checked_add(2)?;
        match flag {
            0x0001 => value.placement = field,
            0x0004 => value.advance = field,
            _ => {}
        }
    }
    Some(value)
}

fn parse_coverage(data: &[u8], offset: usize) -> Option<Coverage> {
    let format = u16_at(data, offset)?;
    let count = usize::from(u16_at(data, offset + 2)?);
    match format {
        1 => {
            let bytes_len = count.checked_mul(2)?;
            let bytes = data.get(offset + 4..offset + 4 + bytes_len)?;
            let mut glyphs = Vec::with_capacity(count);
            let mut previous = None;
            for chunk in bytes.chunks_exact(2) {
                let glyph = u16::from_be_bytes([chunk[0], chunk[1]]);
                if previous.is_some_and(|last| glyph <= last) {
                    return None;
                }
                previous = Some(glyph);
                glyphs.push(glyph);
            }
            Some(Coverage::Glyphs(glyphs))
        }
        2 => {
            let bytes_len = count.checked_mul(6)?;
            let bytes = data.get(offset + 4..offset + 4 + bytes_len)?;
            let mut ranges = Vec::with_capacity(count);
            let mut previous_end = None;
            let mut expected_index = 0_usize;
            for chunk in bytes.chunks_exact(6) {
                let start = u16::from_be_bytes([chunk[0], chunk[1]]);
                let end = u16::from_be_bytes([chunk[2], chunk[3]]);
                let index = u16::from_be_bytes([chunk[4], chunk[5]]);
                if start > end
                    || previous_end.is_some_and(|last| start <= last)
                    || usize::from(index) != expected_index
                {
                    return None;
                }
                expected_index = expected_index.checked_add(usize::from(end - start) + 1)?;
                if expected_index > usize::from(u16::MAX) + 1 {
                    return None;
                }
                ranges.push((start, end, index));
                previous_end = Some(end);
            }
            Some(Coverage::Ranges(ranges))
        }
        _ => None,
    }
}

fn parse_class_def(data: &[u8], offset: usize) -> Option<ClassDef> {
    let format = u16_at(data, offset)?;
    match format {
        0 => Some(ClassDef::Empty),
        1 => {
            let start = u16_at(data, offset + 2)?;
            let count = usize::from(u16_at(data, offset + 4)?);
            if u32::from(start) + count as u32 > 0x1_0000 {
                return None;
            }
            let bytes_len = count.checked_mul(2)?;
            let bytes = data.get(offset + 6..offset + 6 + bytes_len)?;
            let mut ranges: Vec<(u16, u16, u16)> = Vec::new();
            for (index, chunk) in bytes.chunks_exact(2).enumerate() {
                let glyph = u16::try_from(u32::from(start) + index as u32).ok()?;
                let class = u16::from_be_bytes([chunk[0], chunk[1]]);
                if let Some((_, end, last_class)) = ranges.last_mut()
                    && *last_class == class
                    && *end != u16::MAX
                {
                    *end = glyph;
                } else {
                    ranges.push((glyph, glyph, class));
                }
            }
            Some(ClassDef::Ranges(ranges))
        }
        2 => {
            let count = usize::from(u16_at(data, offset + 2)?);
            let bytes_len = count.checked_mul(6)?;
            let bytes = data.get(offset + 4..offset + 4 + bytes_len)?;
            let mut ranges = Vec::with_capacity(count);
            let mut previous_end = None;
            for chunk in bytes.chunks_exact(6) {
                let start = u16::from_be_bytes([chunk[0], chunk[1]]);
                let end = u16::from_be_bytes([chunk[2], chunk[3]]);
                let class = u16::from_be_bytes([chunk[4], chunk[5]]);
                if start > end || previous_end.is_some_and(|last| start <= last) {
                    return None;
                }
                ranges.push((start, end, class));
                previous_end = Some(end);
            }
            Some(ClassDef::Ranges(ranges))
        }
        _ => None,
    }
}

fn parse_pair_subtable(data: &[u8], offset: usize) -> Option<PairSubtable> {
    let format = u16_at(data, offset)?;
    let coverage = parse_coverage(data, add(offset, usize::from(u16_at(data, offset + 2)?))?)?;
    let first_format = ValueFormat::parse(u16_at(data, offset + 4)?)?;
    let second_format = ValueFormat::parse(u16_at(data, offset + 6)?)?;
    match format {
        1 => {
            let set_count = usize::from(u16_at(data, offset + 8)?);
            if Some(set_count) != coverage.glyph_count() {
                return None;
            }
            let offsets_len = set_count.checked_mul(2)?;
            let offsets = data.get(offset + 10..offset + 10 + offsets_len)?;
            let record_size = 2_usize
                .checked_add(first_format.size)?
                .checked_add(second_format.size)?;
            let mut sets = Vec::with_capacity(set_count);
            for chunk in offsets.chunks_exact(2) {
                let set_offset = add(
                    offset,
                    usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
                )?;
                let pair_count = usize::from(u16_at(data, set_offset)?);
                let pair_bytes = pair_count.checked_mul(record_size)?;
                let pairs = data.get(set_offset + 2..set_offset + 2 + pair_bytes)?;
                let mut parsed = Vec::with_capacity(pair_count);
                let mut previous = None;
                for (index, record) in pairs.chunks_exact(record_size).enumerate() {
                    let second = u16::from_be_bytes([record[0], record[1]]);
                    if previous.is_some_and(|last| second <= last) {
                        return None;
                    }
                    previous = Some(second);
                    let position = set_offset + 2 + index * record_size + 2;
                    let value1 = read_x_value(data, position, first_format)?;
                    let value2 = read_x_value(data, position + first_format.size, second_format)?;
                    parsed.push((
                        second,
                        PairAdjust {
                            first_x_placement: value1.placement,
                            first_x_advance: value1.advance,
                            second_x_placement: value2.placement,
                            second_x_advance: value2.advance,
                        },
                    ));
                }
                sets.push(parsed);
            }
            Some(PairSubtable::Format1(PairPos1 { coverage, sets }))
        }
        2 => {
            let classes1_offset = add(offset, usize::from(u16_at(data, offset + 8)?))?;
            let classes2_offset = add(offset, usize::from(u16_at(data, offset + 10)?))?;
            let classes1 = parse_class_def(data, classes1_offset)?;
            let classes2 = parse_class_def(data, classes2_offset)?;
            let class1_count = u16_at(data, offset + 12)?;
            let class2_count = u16_at(data, offset + 14)?;
            if class1_count == 0
                || class2_count == 0
                || !classes1.fits(class1_count)
                || !classes2.fits(class2_count)
            {
                return None;
            }
            let entries = usize::from(class1_count).checked_mul(usize::from(class2_count))?;
            if entries > MAX_PAIR_CLASS_ENTRIES {
                return None;
            }
            let record_size = first_format.size.checked_add(second_format.size)?;
            let matrix_bytes = entries.checked_mul(record_size)?;
            let base = offset.checked_add(16)?;
            data.get(base..base.checked_add(matrix_bytes)?)?;
            let mut matrix = Vec::with_capacity(entries);
            for index in 0..entries {
                let position = base + index * record_size;
                let value1 = read_x_value(data, position, first_format)?;
                let value2 = read_x_value(data, position + first_format.size, second_format)?;
                matrix.push(PairAdjust {
                    first_x_placement: value1.placement,
                    first_x_advance: value1.advance,
                    second_x_placement: value2.placement,
                    second_x_advance: value2.advance,
                });
            }
            Some(PairSubtable::Format2(PairPos2 {
                coverage,
                classes1,
                classes2,
                class1_count,
                class2_count,
                matrix,
            }))
        }
        _ => None,
    }
}

fn parse_lookup_header(data: &[u8], offset: usize) -> Option<(u16, LookupFlags, Vec<usize>)> {
    let lookup_type = u16_at(data, offset)?;
    let raw = u16_at(data, add(offset, 2)?)?;
    let subtable_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if subtable_count == 0 {
        return None;
    }
    let offsets_start = add(offset, 6)?;
    let offsets_len = subtable_count.checked_mul(2)?;
    let offsets_end = add(offsets_start, offsets_len)?;
    let offsets = data.get(offsets_start..offsets_end)?;
    let mut subtables = Vec::with_capacity(subtable_count);
    for chunk in offsets.chunks_exact(2) {
        subtables.push(add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?);
    }
    let mark_filtering_set = if raw & LOOKUP_FLAG_USE_MARK_FILTERING_SET != 0 {
        Some(u16_at(data, offsets_end)?)
    } else {
        None
    };
    Some((
        lookup_type,
        LookupFlags {
            raw,
            mark_filtering_set,
        },
        subtables,
    ))
}

fn parse_pair_lookup(data: &[u8], offset: usize) -> Option<PairLookup> {
    let (lookup_type, flags, subtable_offsets) = parse_lookup_header(data, offset)?;
    if lookup_type != 2 && lookup_type != 9 {
        return None;
    }
    let mut subtables = Vec::with_capacity(subtable_offsets.len());
    for subtable_offset in subtable_offsets {
        let subtable = match lookup_type {
            2 => parse_pair_subtable(data, subtable_offset)?,
            9 => {
                if u16_at(data, subtable_offset)? != 1
                    || u16_at(data, add(subtable_offset, 2)?)? != 2
                {
                    return None;
                }
                let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
                parse_pair_subtable(data, add(subtable_offset, extension_offset)?)?
            }
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(PairLookup { flags, subtables })
}

fn parse_anchor(data: &[u8], offset: usize) -> Option<Anchor> {
    let format = u16_at(data, offset)?;
    if !(1..=3).contains(&format) {
        return None;
    }
    Some(Anchor {
        x: i16_at(data, add(offset, 2)?)?,
        y: i16_at(data, add(offset, 4)?)?,
    })
}

fn parse_mark_array(
    data: &[u8],
    mark_array: usize,
    mark_coverage: &Coverage,
    class_count: usize,
) -> Option<Vec<MarkRecord>> {
    let mark_count = usize::from(u16_at(data, mark_array)?);
    if Some(mark_count) != mark_coverage.glyph_count() {
        return None;
    }
    let mut marks = Vec::with_capacity(mark_count);
    for index in 0..mark_count {
        let record = add(mark_array, 2_usize.checked_add(index.checked_mul(4)?)?)?;
        let class = u16_at(data, record)?;
        if usize::from(class) >= class_count {
            return None;
        }
        let anchor_offset = add(mark_array, usize::from(u16_at(data, add(record, 2)?)?))?;
        let anchor = parse_anchor(data, anchor_offset)?;
        marks.push(MarkRecord { class, anchor });
    }
    Some(marks)
}

fn parse_mark_attachment_subtable(data: &[u8], offset: usize) -> Option<MarkAttachmentSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let mark_coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let base_coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 4)?)?))?,
    )?;
    let class_count = usize::from(u16_at(data, add(offset, 6)?)?);
    if class_count == 0 || class_count > MAX_MARK_CLASSES {
        return None;
    }
    let mark_array = add(offset, usize::from(u16_at(data, add(offset, 8)?)?))?;
    let base_array = add(offset, usize::from(u16_at(data, add(offset, 10)?)?))?;
    let marks = parse_mark_array(data, mark_array, &mark_coverage, class_count)?;

    let base_count = usize::from(u16_at(data, base_array)?);
    if Some(base_count) != base_coverage.glyph_count() {
        return None;
    }
    let total_anchors = base_count.checked_mul(class_count)?;
    if total_anchors > MAX_MARK_ANCHORS {
        return None;
    }
    let mut bases = Vec::with_capacity(base_count);
    for index in 0..base_count {
        let record = add(
            base_array,
            2_usize.checked_add(index.checked_mul(class_count)?.checked_mul(2)?)?,
        )?;
        let mut anchors = Vec::with_capacity(class_count);
        for class in 0..class_count {
            let anchor_offset = usize::from(u16_at(data, add(record, class.checked_mul(2)?)?)?);
            if anchor_offset == 0 {
                anchors.push(None);
            } else {
                let anchor = parse_anchor(data, add(base_array, anchor_offset)?)?;
                anchors.push(Some(anchor));
            }
        }
        bases.push(anchors);
    }
    Some(MarkAttachmentSubtable {
        mark_coverage,
        base_coverage,
        marks,
        bases,
    })
}

fn parse_mark_ligature_subtable(data: &[u8], offset: usize) -> Option<MarkLigatureSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let mark_coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let ligature_coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 4)?)?))?,
    )?;
    let class_count = usize::from(u16_at(data, add(offset, 6)?)?);
    if class_count == 0 || class_count > MAX_MARK_CLASSES {
        return None;
    }
    let mark_array = add(offset, usize::from(u16_at(data, add(offset, 8)?)?))?;
    let ligature_array = add(offset, usize::from(u16_at(data, add(offset, 10)?)?))?;
    let marks = parse_mark_array(data, mark_array, &mark_coverage, class_count)?;

    let ligature_count = usize::from(u16_at(data, ligature_array)?);
    if Some(ligature_count) != ligature_coverage.glyph_count() {
        return None;
    }
    let offsets_start = add(ligature_array, 2)?;
    let offsets_len = ligature_count.checked_mul(2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut ligatures = Vec::with_capacity(ligature_count);
    let mut total_anchors = 0_usize;
    for chunk in offsets.chunks_exact(2) {
        let relative = usize::from(u16::from_be_bytes([chunk[0], chunk[1]]));
        if relative == 0 {
            return None;
        }
        let attach = add(ligature_array, relative)?;
        let component_count = usize::from(u16_at(data, attach)?);
        let anchor_count = component_count.checked_mul(class_count)?;
        total_anchors = total_anchors.checked_add(anchor_count)?;
        if total_anchors > MAX_MARK_ANCHORS {
            return None;
        }
        let records_start = add(attach, 2)?;
        let records_bytes = anchor_count.checked_mul(2)?;
        data.get(records_start..add(records_start, records_bytes)?)?;
        let mut components = Vec::with_capacity(component_count);
        for component in 0..component_count {
            let mut anchors = Vec::with_capacity(class_count);
            for class in 0..class_count {
                let index = component.checked_mul(class_count)?.checked_add(class)?;
                let anchor_offset =
                    usize::from(u16_at(data, add(records_start, index.checked_mul(2)?)?)?);
                if anchor_offset == 0 {
                    anchors.push(None);
                } else {
                    let anchor = parse_anchor(data, add(attach, anchor_offset)?)?;
                    anchors.push(Some(anchor));
                }
            }
            components.push(anchors);
        }
        ligatures.push(components);
    }
    Some(MarkLigatureSubtable {
        mark_coverage,
        ligature_coverage,
        marks,
        ligatures,
    })
}

fn parse_mark_feature_lookup(data: &[u8], offset: usize) -> Option<MarkLookup> {
    let (lookup_type, flags, subtable_offsets) = parse_lookup_header(data, offset)?;
    if !matches!(lookup_type, 4 | 5 | 9) {
        return None;
    }
    let mut subtables = Vec::with_capacity(subtable_offsets.len());
    for subtable_offset in subtable_offsets {
        let (subtable_type, actual_offset) = match lookup_type {
            4 | 5 => (lookup_type, subtable_offset),
            9 => {
                if u16_at(data, subtable_offset)? != 1 {
                    return None;
                }
                let kind = u16_at(data, add(subtable_offset, 2)?)?;
                if kind != 4 && kind != 5 {
                    return None;
                }
                let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
                (kind, add(subtable_offset, extension_offset)?)
            }
            _ => return None,
        };
        let subtable = match subtable_type {
            4 => MarkSubtable::Base(parse_mark_attachment_subtable(data, actual_offset)?),
            5 => MarkSubtable::Ligature(parse_mark_ligature_subtable(data, actual_offset)?),
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(MarkLookup { flags, subtables })
}

fn parse_mark_lookup(
    data: &[u8],
    offset: usize,
    direct_type: u16,
    extension_type: u16,
) -> Option<MarkAttachmentLookup> {
    let (lookup_type, flags, subtable_offsets) = parse_lookup_header(data, offset)?;
    if lookup_type != direct_type && lookup_type != 9 {
        return None;
    }
    let mut subtables = Vec::with_capacity(subtable_offsets.len());
    for subtable_offset in subtable_offsets {
        let subtable = match lookup_type {
            lookup_type if lookup_type == direct_type => {
                parse_mark_attachment_subtable(data, subtable_offset)?
            }
            9 => {
                if u16_at(data, subtable_offset)? != 1
                    || u16_at(data, add(subtable_offset, 2)?)? != extension_type
                {
                    return None;
                }
                let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
                parse_mark_attachment_subtable(data, add(subtable_offset, extension_offset)?)?
            }
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(MarkAttachmentLookup { flags, subtables })
}

#[cfg(test)]
fn parse_mark_base_lookup(data: &[u8], offset: usize) -> Option<MarkAttachmentLookup> {
    parse_mark_lookup(data, offset, 4, 4)
}

fn parse_mark_mark_lookup(data: &[u8], offset: usize) -> Option<MarkAttachmentLookup> {
    parse_mark_lookup(data, offset, 6, 6)
}

fn parse_cursive_subtable(data: &[u8], offset: usize) -> Option<CursiveSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let record_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if Some(record_count) != coverage.glyph_count() {
        return None;
    }
    let records_start = add(offset, 6)?;
    data.get(records_start..add(records_start, record_count.checked_mul(4)?)?)?;
    let mut records = Vec::with_capacity(record_count);
    for index in 0..record_count {
        let record = add(records_start, index.checked_mul(4)?)?;
        let entry_offset = usize::from(u16_at(data, record)?);
        let exit_offset = usize::from(u16_at(data, add(record, 2)?)?);
        let entry = if entry_offset == 0 {
            None
        } else {
            Some(parse_anchor(data, add(offset, entry_offset)?)?)
        };
        let exit = if exit_offset == 0 {
            None
        } else {
            Some(parse_anchor(data, add(offset, exit_offset)?)?)
        };
        records.push(CursiveRecord { entry, exit });
    }
    Some(CursiveSubtable { coverage, records })
}

fn parse_cursive_lookup(data: &[u8], offset: usize) -> Option<CursiveLookup> {
    let (lookup_type, flags, subtable_offsets) = parse_lookup_header(data, offset)?;
    if lookup_type != 3 && lookup_type != 9 {
        return None;
    }
    let mut subtables = Vec::with_capacity(subtable_offsets.len());
    for subtable_offset in subtable_offsets {
        let subtable = match lookup_type {
            3 => parse_cursive_subtable(data, subtable_offset)?,
            9 => {
                if u16_at(data, subtable_offset)? != 1
                    || u16_at(data, add(subtable_offset, 2)?)? != 3
                {
                    return None;
                }
                let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
                parse_cursive_subtable(data, add(subtable_offset, extension_offset)?)?
            }
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(CursiveLookup { flags, subtables })
}

fn parse_ligature_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<LigatureSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let coverage_offset = add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?;
    let coverage = parse_coverage(data, coverage_offset)?;
    let set_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if Some(set_count) != coverage.glyph_count() {
        return None;
    }
    let offsets_start = add(offset, 6)?;
    let offsets_len = set_count.checked_mul(2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut sets = Vec::with_capacity(set_count);
    let mut total_rules = 0_usize;
    for chunk in offsets.chunks_exact(2) {
        let set_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
        let ligature_count = usize::from(u16_at(data, set_offset)?);
        total_rules = total_rules.checked_add(ligature_count)?;
        if total_rules > MAX_LIGATURE_RULES {
            return None;
        }
        let set_offsets_start = add(set_offset, 2)?;
        let set_offsets_len = ligature_count.checked_mul(2)?;
        let set_offsets = data.get(set_offsets_start..add(set_offsets_start, set_offsets_len)?)?;
        let mut rules = Vec::with_capacity(ligature_count);
        for ligature_chunk in set_offsets.chunks_exact(2) {
            let ligature_offset = add(
                set_offset,
                usize::from(u16::from_be_bytes([ligature_chunk[0], ligature_chunk[1]])),
            )?;
            let output = u16_at(data, ligature_offset)?;
            if output == 0 || output >= glyph_count {
                return None;
            }
            let component_count = usize::from(u16_at(data, add(ligature_offset, 2)?)?);
            if !(2..=MAX_LIGATURE_COMPONENTS).contains(&component_count) {
                return None;
            }
            let components_start = add(ligature_offset, 4)?;
            let components_len = (component_count - 1).checked_mul(2)?;
            let component_bytes =
                data.get(components_start..add(components_start, components_len)?)?;
            let mut components = Vec::with_capacity(component_count - 1);
            for component in component_bytes.chunks_exact(2) {
                let glyph = u16::from_be_bytes([component[0], component[1]]);
                if glyph >= glyph_count {
                    return None;
                }
                components.push(glyph);
            }
            rules.push(LigatureRule { output, components });
        }
        sets.push(rules);
    }
    Some(LigatureSubtable { coverage, sets })
}

fn parse_lookup_records(data: &[u8], offset: usize, count: u16) -> Option<Vec<LookupRecord>> {
    let count = usize::from(count);
    if count > MAX_CONTEXT_RECORDS {
        return None;
    }
    let bytes_len = count.checked_mul(4)?;
    let bytes = data.get(offset..add(offset, bytes_len)?)?;
    let mut records = Vec::with_capacity(count);
    for chunk in bytes.chunks_exact(4) {
        records.push(LookupRecord {
            sequence_index: u16::from_be_bytes([chunk[0], chunk[1]]),
            lookup_index: u16::from_be_bytes([chunk[2], chunk[3]]),
        });
    }
    Some(records)
}

fn parse_u16_sequence(
    data: &[u8],
    offset: usize,
    count: u16,
    value_limit: Option<u16>,
) -> Option<(Vec<u16>, usize)> {
    let count = usize::from(count);
    if count > MAX_CONTEXT_GLYPHS {
        return None;
    }
    let bytes_len = count.checked_mul(2)?;
    let end = add(offset, bytes_len)?;
    let bytes = data.get(offset..end)?;
    let mut values = Vec::with_capacity(count);
    for chunk in bytes.chunks_exact(2) {
        let value = u16::from_be_bytes([chunk[0], chunk[1]]);
        if value_limit.is_some_and(|limit| value >= limit) {
            return None;
        }
        values.push(value);
    }
    Some((values, end))
}

fn parse_context_rule(data: &[u8], offset: usize, value_limit: Option<u16>) -> Option<ContextRule> {
    let glyph_count = u16_at(data, offset)?;
    if !(1..=MAX_CONTEXT_GLYPHS as u16).contains(&glyph_count) {
        return None;
    }
    let subst_count = u16_at(data, add(offset, 2)?)?;
    let (input, cursor) = parse_u16_sequence(data, add(offset, 4)?, glyph_count - 1, value_limit)?;
    let records = parse_lookup_records(data, cursor, subst_count)?;
    if records
        .iter()
        .any(|record| record.sequence_index >= glyph_count)
    {
        return None;
    }
    Some(ContextRule { input, records })
}

fn parse_chain_rule(
    data: &[u8],
    offset: usize,
    glyph_limit: Option<u16>,
    input_class_limit: Option<u16>,
) -> Option<ChainRule> {
    let mut cursor = offset;
    let backtrack_count = u16_at(data, cursor)?;
    cursor = add(cursor, 2)?;
    let (backtrack, next) = parse_u16_sequence(data, cursor, backtrack_count, glyph_limit)?;
    cursor = next;
    let input_count = u16_at(data, cursor)?;
    cursor = add(cursor, 2)?;
    if !(1..=MAX_CONTEXT_GLYPHS as u16).contains(&input_count) {
        return None;
    }
    let input_limit = input_class_limit.or(glyph_limit);
    let (input, next) = parse_u16_sequence(data, cursor, input_count - 1, input_limit)?;
    cursor = next;
    let lookahead_count = u16_at(data, cursor)?;
    cursor = add(cursor, 2)?;
    let (lookahead, next) = parse_u16_sequence(data, cursor, lookahead_count, glyph_limit)?;
    cursor = next;
    let subst_count = u16_at(data, cursor)?;
    cursor = add(cursor, 2)?;
    let records = parse_lookup_records(data, cursor, subst_count)?;
    if records
        .iter()
        .any(|record| record.sequence_index >= input_count)
    {
        return None;
    }
    Some(ChainRule {
        backtrack,
        input,
        lookahead,
        records,
    })
}

fn parse_rule_offsets(
    data: &[u8],
    set_offset: usize,
    total_rules: &mut usize,
) -> Option<Vec<usize>> {
    let rule_count = usize::from(u16_at(data, set_offset)?);
    *total_rules = total_rules.checked_add(rule_count)?;
    if *total_rules > MAX_SUBSTITUTION_RULES {
        return None;
    }
    let offsets_start = add(set_offset, 2)?;
    let offsets_len = rule_count.checked_mul(2)?;
    let bytes = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut offsets = Vec::with_capacity(rule_count);
    for chunk in bytes.chunks_exact(2) {
        offsets.push(add(
            set_offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?);
    }
    Some(offsets)
}

fn parse_single_subtable(data: &[u8], offset: usize, glyph_count: u16) -> Option<SingleSubtable> {
    let format = u16_at(data, offset)?;
    let coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let expected = coverage.glyph_count()?;
    let mut substitutes = Vec::with_capacity(expected);
    match format {
        1 => {
            let delta = i32::from(i16_at(data, add(offset, 4)?)?);
            for glyph in coverage.glyphs() {
                let output = (i32::from(glyph) + delta).rem_euclid(65536) as u16;
                if output == 0 || output >= glyph_count {
                    return None;
                }
                substitutes.push(output);
            }
        }
        2 => {
            let count = usize::from(u16_at(data, add(offset, 4)?)?);
            if count != expected {
                return None;
            }
            let start = add(offset, 6)?;
            let bytes = data.get(start..add(start, count.checked_mul(2)?)?)?;
            for chunk in bytes.chunks_exact(2) {
                let output = u16::from_be_bytes([chunk[0], chunk[1]]);
                if output == 0 || output >= glyph_count {
                    return None;
                }
                substitutes.push(output);
            }
        }
        _ => return None,
    }
    Some(SingleSubtable {
        coverage,
        substitutes,
    })
}

fn parse_multiple_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<MultipleSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let sequence_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if Some(sequence_count) != coverage.glyph_count() || sequence_count > MAX_SUBSTITUTION_RULES {
        return None;
    }
    let offsets_start = add(offset, 6)?;
    let offsets_len = sequence_count.checked_mul(2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut sequences = Vec::with_capacity(sequence_count);
    let mut total_glyphs = 0_usize;
    for chunk in offsets.chunks_exact(2) {
        let sequence_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
        let count = u16_at(data, sequence_offset)?;
        if !(1..=MAX_MULTIPLE_GLYPHS as u16).contains(&count) {
            return None;
        }
        let count = usize::from(count);
        total_glyphs = total_glyphs.checked_add(count)?;
        if total_glyphs > MAX_SUBSTITUTION_RULES {
            return None;
        }
        let start = add(sequence_offset, 2)?;
        let bytes = data.get(start..add(start, count.checked_mul(2)?)?)?;
        let mut sequence = Vec::with_capacity(count);
        for glyph in bytes.chunks_exact(2) {
            let output = u16::from_be_bytes([glyph[0], glyph[1]]);
            if output == 0 || output >= glyph_count {
                return None;
            }
            sequence.push(output);
        }
        sequences.push(sequence);
    }
    Some(MultipleSubtable {
        coverage,
        sequences,
    })
}

fn parse_alternate_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<AlternateSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let set_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if Some(set_count) != coverage.glyph_count() || set_count > MAX_SUBSTITUTION_RULES {
        return None;
    }
    let offsets_start = add(offset, 6)?;
    let offsets_len = set_count.checked_mul(2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut alternates = Vec::with_capacity(set_count);
    let mut total_glyphs = 0_usize;
    for chunk in offsets.chunks_exact(2) {
        let set_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
        let count = u16_at(data, set_offset)?;
        if !(1..=MAX_ALTERNATE_GLYPHS as u16).contains(&count) {
            return None;
        }
        let count = usize::from(count);
        total_glyphs = total_glyphs.checked_add(count)?;
        if total_glyphs > MAX_SUBSTITUTION_RULES {
            return None;
        }
        let start = add(set_offset, 2)?;
        let bytes = data.get(start..add(start, count.checked_mul(2)?)?)?;
        let mut set = Vec::with_capacity(count);
        for glyph in bytes.chunks_exact(2) {
            let output = u16::from_be_bytes([glyph[0], glyph[1]]);
            if output == 0 || output >= glyph_count {
                return None;
            }
            set.push(output);
        }
        alternates.push(set);
    }
    Some(AlternateSubtable {
        coverage,
        alternates,
    })
}

fn parse_contextual_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<ContextualSubtable> {
    let format = u16_at(data, offset)?;
    let kind = match format {
        1 => {
            let coverage = parse_coverage(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
            )?;
            let set_count = usize::from(u16_at(data, add(offset, 4)?)?);
            if Some(set_count) != coverage.glyph_count() {
                return None;
            }
            let offsets_start = add(offset, 6)?;
            let offsets_len = set_count.checked_mul(2)?;
            let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
            let mut sets = Vec::with_capacity(set_count);
            let mut total_rules = 0_usize;
            for chunk in offsets.chunks_exact(2) {
                let set_offset = add(
                    offset,
                    usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
                )?;
                let rule_offsets = parse_rule_offsets(data, set_offset, &mut total_rules)?;
                let mut rules = Vec::with_capacity(rule_offsets.len());
                for rule_offset in rule_offsets {
                    rules.push(parse_context_rule(data, rule_offset, Some(glyph_count))?);
                }
                sets.push(rules);
            }
            ContextualKind::Format1 { coverage, sets }
        }
        2 => {
            let coverage = parse_coverage(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
            )?;
            let classes = parse_class_def(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 4)?)?))?,
            )?;
            let set_count = u16_at(data, add(offset, 6)?)?;
            if set_count == 0 || !classes.fits(set_count) {
                return None;
            }
            let offsets_start = add(offset, 8)?;
            let offsets_len = usize::from(set_count).checked_mul(2)?;
            let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
            let mut sets = Vec::with_capacity(usize::from(set_count));
            let mut total_rules = 0_usize;
            for chunk in offsets.chunks_exact(2) {
                let relative = usize::from(u16::from_be_bytes([chunk[0], chunk[1]]));
                if relative == 0 {
                    sets.push(None);
                    continue;
                }
                let set_offset = add(offset, relative)?;
                let rule_offsets = parse_rule_offsets(data, set_offset, &mut total_rules)?;
                let mut rules = Vec::with_capacity(rule_offsets.len());
                for rule_offset in rule_offsets {
                    rules.push(parse_context_rule(data, rule_offset, Some(set_count))?);
                }
                sets.push(Some(rules));
            }
            ContextualKind::Format2 {
                coverage,
                classes,
                sets,
                set_count,
            }
        }
        3 => {
            let input_count = u16_at(data, add(offset, 2)?)?;
            if !(1..=MAX_CONTEXT_GLYPHS as u16).contains(&input_count) {
                return None;
            }
            let subst_count = u16_at(data, add(offset, 4)?)?;
            let mut cursor = add(offset, 6)?;
            let mut input = Vec::with_capacity(usize::from(input_count));
            for _ in 0..input_count {
                let relative = usize::from(u16_at(data, cursor)?);
                cursor = add(cursor, 2)?;
                input.push(parse_coverage(data, add(offset, relative)?)?);
            }
            let records = parse_lookup_records(data, cursor, subst_count)?;
            if records
                .iter()
                .any(|record| record.sequence_index >= input_count)
            {
                return None;
            }
            ContextualKind::Format3 { input, records }
        }
        _ => return None,
    };
    Some(ContextualSubtable { kind })
}

fn parse_chaining_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<ChainingSubtable> {
    let format = u16_at(data, offset)?;
    let kind = match format {
        1 => {
            let coverage = parse_coverage(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
            )?;
            let set_count = usize::from(u16_at(data, add(offset, 4)?)?);
            if Some(set_count) != coverage.glyph_count() {
                return None;
            }
            let offsets_start = add(offset, 6)?;
            let offsets_len = set_count.checked_mul(2)?;
            let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
            let mut sets = Vec::with_capacity(set_count);
            let mut total_rules = 0_usize;
            for chunk in offsets.chunks_exact(2) {
                let set_offset = add(
                    offset,
                    usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
                )?;
                let rule_offsets = parse_rule_offsets(data, set_offset, &mut total_rules)?;
                let mut rules = Vec::with_capacity(rule_offsets.len());
                for rule_offset in rule_offsets {
                    rules.push(parse_chain_rule(
                        data,
                        rule_offset,
                        Some(glyph_count),
                        None,
                    )?);
                }
                sets.push(rules);
            }
            ChainingKind::Format1 { coverage, sets }
        }
        2 => {
            let coverage = parse_coverage(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
            )?;
            let backtrack_classes = parse_class_def(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 4)?)?))?,
            )?;
            let input_classes = parse_class_def(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 6)?)?))?,
            )?;
            let lookahead_classes = parse_class_def(
                data,
                add(offset, usize::from(u16_at(data, add(offset, 8)?)?))?,
            )?;
            let set_count = u16_at(data, add(offset, 10)?)?;
            if set_count == 0 || !input_classes.fits(set_count) {
                return None;
            }
            let offsets_start = add(offset, 12)?;
            let offsets_len = usize::from(set_count).checked_mul(2)?;
            let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
            let mut sets = Vec::with_capacity(usize::from(set_count));
            let mut total_rules = 0_usize;
            for chunk in offsets.chunks_exact(2) {
                let relative = usize::from(u16::from_be_bytes([chunk[0], chunk[1]]));
                if relative == 0 {
                    sets.push(None);
                    continue;
                }
                let set_offset = add(offset, relative)?;
                let rule_offsets = parse_rule_offsets(data, set_offset, &mut total_rules)?;
                let mut rules = Vec::with_capacity(rule_offsets.len());
                for rule_offset in rule_offsets {
                    rules.push(parse_chain_rule(data, rule_offset, None, Some(set_count))?);
                }
                sets.push(Some(rules));
            }
            ChainingKind::Format2 {
                coverage,
                backtrack_classes,
                input_classes,
                lookahead_classes,
                sets,
                set_count,
            }
        }
        3 => {
            let mut cursor = add(offset, 2)?;
            let backtrack_count = u16_at(data, cursor)?;
            if usize::from(backtrack_count) > MAX_CONTEXT_GLYPHS {
                return None;
            }
            cursor = add(cursor, 2)?;
            let mut backtrack = Vec::with_capacity(usize::from(backtrack_count));
            for _ in 0..backtrack_count {
                let relative = usize::from(u16_at(data, cursor)?);
                cursor = add(cursor, 2)?;
                backtrack.push(parse_coverage(data, add(offset, relative)?)?);
            }
            let input_count = u16_at(data, cursor)?;
            if !(1..=MAX_CONTEXT_GLYPHS as u16).contains(&input_count) {
                return None;
            }
            cursor = add(cursor, 2)?;
            let mut input = Vec::with_capacity(usize::from(input_count));
            for _ in 0..input_count {
                let relative = usize::from(u16_at(data, cursor)?);
                cursor = add(cursor, 2)?;
                input.push(parse_coverage(data, add(offset, relative)?)?);
            }
            let lookahead_count = u16_at(data, cursor)?;
            if usize::from(lookahead_count) > MAX_CONTEXT_GLYPHS {
                return None;
            }
            cursor = add(cursor, 2)?;
            let mut lookahead = Vec::with_capacity(usize::from(lookahead_count));
            for _ in 0..lookahead_count {
                let relative = usize::from(u16_at(data, cursor)?);
                cursor = add(cursor, 2)?;
                lookahead.push(parse_coverage(data, add(offset, relative)?)?);
            }
            let subst_count = u16_at(data, cursor)?;
            cursor = add(cursor, 2)?;
            let records = parse_lookup_records(data, cursor, subst_count)?;
            if records
                .iter()
                .any(|record| record.sequence_index >= input_count)
            {
                return None;
            }
            ChainingKind::Format3 {
                backtrack,
                input,
                lookahead,
                records,
            }
        }
        _ => return None,
    };
    Some(ChainingSubtable { kind })
}

fn parse_reverse_chaining_subtable(
    data: &[u8],
    offset: usize,
    glyph_count: u16,
) -> Option<ReverseChainingSubtable> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let coverage = parse_coverage(
        data,
        add(offset, usize::from(u16_at(data, add(offset, 2)?)?))?,
    )?;
    let mut cursor = add(offset, 4)?;
    let backtrack_count = u16_at(data, cursor)?;
    if usize::from(backtrack_count) > MAX_CONTEXT_GLYPHS {
        return None;
    }
    cursor = add(cursor, 2)?;
    let mut backtrack = Vec::with_capacity(usize::from(backtrack_count));
    for _ in 0..backtrack_count {
        let relative = usize::from(u16_at(data, cursor)?);
        cursor = add(cursor, 2)?;
        backtrack.push(parse_coverage(data, add(offset, relative)?)?);
    }
    let lookahead_count = u16_at(data, cursor)?;
    if usize::from(lookahead_count) > MAX_CONTEXT_GLYPHS {
        return None;
    }
    cursor = add(cursor, 2)?;
    let mut lookahead = Vec::with_capacity(usize::from(lookahead_count));
    for _ in 0..lookahead_count {
        let relative = usize::from(u16_at(data, cursor)?);
        cursor = add(cursor, 2)?;
        lookahead.push(parse_coverage(data, add(offset, relative)?)?);
    }
    let substitute_count = usize::from(u16_at(data, cursor)?);
    cursor = add(cursor, 2)?;
    let expected = coverage.glyph_count()?;
    if substitute_count != expected || substitute_count > MAX_SUBSTITUTION_RULES {
        return None;
    }
    let bytes = data.get(cursor..add(cursor, substitute_count.checked_mul(2)?)?)?;
    let mut substitutes = Vec::with_capacity(substitute_count);
    for chunk in bytes.chunks_exact(2) {
        let output = u16::from_be_bytes([chunk[0], chunk[1]]);
        if output == 0 || output >= glyph_count {
            return None;
        }
        substitutes.push(output);
    }
    Some(ReverseChainingSubtable {
        coverage,
        backtrack,
        lookahead,
        substitutes,
    })
}

fn parse_gsub_subtable(
    data: &[u8],
    offset: usize,
    lookup_type: u16,
    glyph_count: u16,
) -> Option<GsubSubtable> {
    match lookup_type {
        1 => Some(GsubSubtable::Single(parse_single_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        2 => Some(GsubSubtable::Multiple(parse_multiple_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        3 => Some(GsubSubtable::Alternate(parse_alternate_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        4 => Some(GsubSubtable::Ligature(parse_ligature_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        5 => Some(GsubSubtable::Contextual(parse_contextual_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        6 => Some(GsubSubtable::Chaining(parse_chaining_subtable(
            data,
            offset,
            glyph_count,
        )?)),
        8 => Some(GsubSubtable::ReverseChaining(
            parse_reverse_chaining_subtable(data, offset, glyph_count)?,
        )),
        _ => None,
    }
}

fn parse_gsub_lookup(data: &[u8], offset: usize, glyph_count: u16) -> Option<GsubLookup> {
    let (lookup_type, flags, subtable_offsets) = parse_lookup_header(data, offset)?;
    let mut subtables = Vec::with_capacity(subtable_offsets.len());
    let mut effective_type = None;
    for subtable_offset in subtable_offsets {
        let (subtable_type, effective_offset) = if lookup_type == 7 {
            if u16_at(data, subtable_offset)? != 1 {
                return None;
            }
            let extension_type = u16_at(data, add(subtable_offset, 2)?)?;
            let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
            (extension_type, add(subtable_offset, extension_offset)?)
        } else {
            (lookup_type, subtable_offset)
        };
        if effective_type.is_some_and(|expected| expected != subtable_type) {
            return None;
        }
        effective_type = Some(subtable_type);
        let subtable = parse_gsub_subtable(data, effective_offset, subtable_type, glyph_count)?;
        subtables.push(subtable);
    }
    Some(GsubLookup { flags, subtables })
}

fn gsub_lookup_references_valid(lookup: &GsubLookup, lookup_count: usize) -> bool {
    let records_valid = |records: &[LookupRecord]| {
        records
            .iter()
            .all(|record| usize::from(record.lookup_index) < lookup_count)
    };
    lookup.subtables.iter().all(|subtable| match subtable {
        GsubSubtable::Contextual(contextual) => match &contextual.kind {
            ContextualKind::Format1 { sets, .. } => sets
                .iter()
                .flatten()
                .all(|rule| records_valid(&rule.records)),
            ContextualKind::Format2 { sets, .. } => sets
                .iter()
                .flatten()
                .flatten()
                .all(|rule| records_valid(&rule.records)),
            ContextualKind::Format3 { records, .. } => records_valid(records),
        },
        GsubSubtable::Chaining(chaining) => match &chaining.kind {
            ChainingKind::Format1 { sets, .. } => sets
                .iter()
                .flatten()
                .all(|rule| records_valid(&rule.records)),
            ChainingKind::Format2 { sets, .. } => sets
                .iter()
                .flatten()
                .flatten()
                .all(|rule| records_valid(&rule.records)),
            ChainingKind::Format3 { records, .. } => records_valid(records),
        },
        GsubSubtable::Single(_)
        | GsubSubtable::Multiple(_)
        | GsubSubtable::Alternate(_)
        | GsubSubtable::Ligature(_)
        | GsubSubtable::ReverseChaining(_) => true,
    })
}

fn parse_features(data: &[u8], feature_list: usize) -> Option<Vec<([u8; 4], Vec<u16>)>> {
    let feature_count = usize::from(u16_at(data, feature_list)?);
    let feature_records_len = feature_count.checked_mul(6)?;
    let records_start = add(feature_list, 2)?;
    let feature_records = data.get(records_start..add(records_start, feature_records_len)?)?;
    let mut features = Vec::with_capacity(feature_count);
    for record in feature_records.chunks_exact(6) {
        let tag: [u8; 4] = record[..4].try_into().ok()?;
        let offset = add(
            feature_list,
            usize::from(u16::from_be_bytes([record[4], record[5]])),
        )?;
        let lookup_count = usize::from(u16_at(data, add(offset, 2)?)?);
        let lookups_len = lookup_count.checked_mul(2)?;
        let lookups_start = add(offset, 4)?;
        let lookups = data.get(lookups_start..add(lookups_start, lookups_len)?)?;
        let indices = lookups
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect::<Vec<_>>();
        features.push((tag, indices));
    }
    Some(features)
}

fn parse_scripts(
    data: &[u8],
    script_list: usize,
    features: &[([u8; 4], Vec<u16>)],
    feature_tags: &[[u8; 4]],
) -> Option<Vec<ScriptLookups>> {
    let script_count = usize::from(u16_at(data, script_list)?);
    let records_len = script_count.checked_mul(6)?;
    let records_start = add(script_list, 2)?;
    let script_records = data.get(records_start..add(records_start, records_len)?)?;
    let mut scripts = Vec::with_capacity(script_count);
    for record in script_records.chunks_exact(6) {
        let tag: [u8; 4] = record[..4].try_into().ok()?;
        if scripts
            .iter()
            .any(|script: &ScriptLookups| script.tag == tag)
        {
            return None;
        }
        let offset = add(
            script_list,
            usize::from(u16::from_be_bytes([record[4], record[5]])),
        )?;
        let default_offset = usize::from(u16_at(data, offset)?);
        let mut lookups = Vec::new();
        if default_offset != 0 {
            let langsys = add(offset, default_offset)?;
            if u16_at(data, langsys)? != 0 {
                return None;
            }
            let required = u16_at(data, add(langsys, 2)?)?;
            let feature_index_count = usize::from(u16_at(data, add(langsys, 4)?)?);
            let indices_len = feature_index_count.checked_mul(2)?;
            let indices_start = add(langsys, 6)?;
            let indices = data.get(indices_start..add(indices_start, indices_len)?)?;
            let mut feature_indices = Vec::new();
            if required != u16::MAX {
                feature_indices.push(required);
            }
            feature_indices.extend(
                indices
                    .chunks_exact(2)
                    .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]])),
            );
            for feature_index in feature_indices {
                let (tag, indices) = features.get(usize::from(feature_index))?;
                let is_required = required != u16::MAX && feature_index == required;
                if is_required || feature_tags.contains(tag) {
                    for &lookup in indices {
                        if !lookups.contains(&lookup) {
                            lookups.push(lookup);
                        }
                    }
                }
            }
            lookups.sort_unstable();
        }
        scripts.push(ScriptLookups { tag, lookups });
    }
    Some(scripts)
}

fn parse_lookup_list<T>(
    data: &[u8],
    lookup_list: usize,
    scripts: &mut [ScriptLookups],
    parse_lookup: impl Fn(&[u8], usize) -> Option<T>,
) -> Option<(Vec<Option<T>>, bool)> {
    let lookup_count = usize::from(u16_at(data, lookup_list)?);
    let offsets_len = lookup_count.checked_mul(2)?;
    let offsets_start = add(lookup_list, 2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut lookups = Vec::with_capacity(lookup_count);
    for chunk in offsets.chunks_exact(2) {
        let offset = usize::from(u16::from_be_bytes([chunk[0], chunk[1]]));
        let parsed = add(lookup_list, offset).and_then(|start| parse_lookup(data, start));
        lookups.push(parsed);
    }
    for script in scripts.iter_mut() {
        for &lookup in &script.lookups {
            if usize::from(lookup) >= lookup_count {
                return None;
            }
        }
        script
            .lookups
            .retain(|&lookup| lookups[usize::from(lookup)].is_some());
    }
    let any = scripts.iter().any(|script| !script.lookups.is_empty());
    Some((lookups, any))
}

fn parse_mark_glyph_sets(data: &[u8], offset: usize) -> Option<Vec<Coverage>> {
    if u16_at(data, offset)? != 1 {
        return None;
    }
    let set_count = usize::from(u16_at(data, add(offset, 2)?)?);
    if set_count > MAX_MARK_GLYPH_SETS {
        return None;
    }
    let offsets_start = add(offset, 4)?;
    let offsets_len = set_count.checked_mul(4)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut sets = Vec::with_capacity(set_count);
    let mut total_glyphs = 0_usize;
    for chunk in offsets.chunks_exact(4) {
        let relative =
            usize::try_from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).ok()?;
        let coverage = parse_coverage(data, add(offset, relative)?)?;
        total_glyphs = total_glyphs.checked_add(coverage.glyph_count()?)?;
        if total_glyphs > MAX_MARK_GLYPH_SET_GLYPHS {
            return None;
        }
        sets.push(coverage);
    }
    Some(sets)
}

fn parse_gdef_table(data: &[u8]) -> Option<GdefData> {
    if data.len() < 12 {
        return None;
    }
    let major = u16_at(data, 0)?;
    let minor = u16_at(data, 2)?;
    if major != 1 || minor > 3 {
        return None;
    }
    if minor >= 2 && data.len() < 14 {
        return None;
    }
    if minor >= 3 && data.len() < 18 {
        return None;
    }
    let glyph_class_offset = usize::from(u16_at(data, 4)?);
    let mark_attach_offset = usize::from(u16_at(data, 10)?);
    let glyph_classes = if glyph_class_offset == 0 {
        ClassDef::Empty
    } else {
        let classes = parse_class_def(data, glyph_class_offset)?;
        if !classes.fits(5) {
            return None;
        }
        classes
    };
    let mark_attach_classes = if mark_attach_offset == 0 {
        ClassDef::Empty
    } else {
        let classes = parse_class_def(data, mark_attach_offset)?;
        if !classes.fits(256) {
            return None;
        }
        classes
    };
    let mark_glyph_sets = if minor >= 2 {
        let sets_offset = usize::from(u16_at(data, 12)?);
        if sets_offset == 0 {
            Vec::new()
        } else {
            parse_mark_glyph_sets(data, sets_offset)?
        }
    } else {
        Vec::new()
    };
    Some(GdefData {
        glyph_classes,
        mark_attach_classes,
        mark_glyph_sets,
    })
}

fn parse_gdef(font: &Font<'_>) -> Option<GdefData> {
    parse_gdef_table(font.table_bytes(b"GDEF")?)
}

pub(crate) fn parse_kern(font: &Font<'_>) -> Option<KernData> {
    let data = font.table_bytes(b"GPOS")?;
    if data.len() < GPOS_HEADER_SIZE || u16_at(data, 0)? != 1 || u16_at(data, 2)? > 1 {
        return None;
    }
    let gdef = parse_gdef(font);
    let script_list = usize::from(u16_at(data, 4)?);
    let feature_list = usize::from(u16_at(data, 6)?);
    let lookup_list = usize::from(u16_at(data, 8)?);
    let features = parse_features(data, feature_list)?;
    let mut kern_scripts = parse_scripts(data, script_list, &features, &[*b"kern"])?;
    let mut mark_scripts = parse_scripts(data, script_list, &features, &[*b"mark"])?;
    let mut mark_mark_scripts = parse_scripts(data, script_list, &features, &[*b"mkmk"])?;
    let mut cursive_scripts = parse_scripts(data, script_list, &features, &[*b"curs"])?;
    let (kern_lookups, has_kern) =
        parse_lookup_list(data, lookup_list, &mut kern_scripts, parse_pair_lookup)?;
    let (mark_lookups, has_mark) = parse_lookup_list(
        data,
        lookup_list,
        &mut mark_scripts,
        parse_mark_feature_lookup,
    )?;
    let (mark_mark_lookups, has_mark_mark) = parse_lookup_list(
        data,
        lookup_list,
        &mut mark_mark_scripts,
        parse_mark_mark_lookup,
    )?;
    let (cursive_lookups, has_cursive) = parse_lookup_list(
        data,
        lookup_list,
        &mut cursive_scripts,
        parse_cursive_lookup,
    )?;
    if !has_kern && !has_mark && !has_mark_mark && !has_cursive {
        return None;
    }
    Some(KernData {
        gdef,
        kern_scripts,
        mark_scripts,
        mark_mark_scripts,
        cursive_scripts,
        kern_lookups,
        mark_lookups,
        mark_mark_lookups,
        cursive_lookups,
    })
}

pub(crate) fn parse_gsub(font: &Font<'_>) -> Option<GsubData> {
    let gdef = parse_gdef(font);
    let mut data = parse_gsub_table(font.table_bytes(b"GSUB")?, font.glyph_count())?;
    data.gdef = gdef;
    Some(data)
}

fn parse_gsub_table(data: &[u8], glyph_count: u16) -> Option<GsubData> {
    if data.len() < GSUB_HEADER_SIZE || u16_at(data, 0)? != 1 || u16_at(data, 2)? > 1 {
        return None;
    }
    let script_list = usize::from(u16_at(data, 4)?);
    let feature_list = usize::from(u16_at(data, 6)?);
    let lookup_list = usize::from(u16_at(data, 8)?);
    let features = parse_features(data, feature_list)?;
    let mut scripts = parse_scripts(data, script_list, &features, &GSUB_DEFAULT_FEATURES)?;
    let (mut lookups, _) = parse_lookup_list(data, lookup_list, &mut scripts, |data, offset| {
        parse_gsub_lookup(data, offset, glyph_count)
    })?;
    let lookup_count = lookups.len();
    for slot in &mut lookups {
        if let Some(lookup) = slot
            && !gsub_lookup_references_valid(lookup, lookup_count)
        {
            *slot = None;
        }
    }
    for script in &mut scripts {
        script.lookups.retain(|&lookup| {
            lookups
                .get(usize::from(lookup))
                .is_some_and(Option::is_some)
        });
    }
    let has_substitutions = scripts.iter().any(|script| !script.lookups.is_empty());
    if !has_substitutions {
        return None;
    }
    Some(GsubData {
        gdef: None,
        scripts,
        lookups,
    })
}

pub(crate) fn is_combining_mark(character: char) -> bool {
    matches!(u32::from(character), 0x0300..=0x036F)
}

/// Canonical Combining Class for the accepted U+0300-U+036F mark repertoire.
fn canonical_combining_class(character: char) -> u8 {
    match u32::from(character) {
        0x0334..=0x0338 => 1,
        0x0321..=0x0322 | 0x0327..=0x0328 => 202,
        0x031B => 216,
        0x0316..=0x0319
        | 0x031C..=0x0320
        | 0x0323..=0x0326
        | 0x0329..=0x0333
        | 0x0339..=0x033C
        | 0x0347..=0x0349
        | 0x034D..=0x034E
        | 0x0353..=0x0356
        | 0x0359..=0x035A => 220,
        0x0300..=0x0314
        | 0x033D..=0x0344
        | 0x0346
        | 0x034A..=0x034C
        | 0x0350..=0x0352
        | 0x0357
        | 0x035B
        | 0x0363..=0x036F => 230,
        0x0315 | 0x031A | 0x0358 => 232,
        0x035C | 0x035F | 0x0362 => 233,
        0x035D..=0x035E | 0x0360..=0x0361 => 234,
        0x0345 => 240,
        _ => 0,
    }
}

fn character_script(character: char) -> Option<[u8; 4]> {
    if !character.is_alphabetic() {
        return None;
    }
    match u32::from(character) {
        0x0041..=0x005A
        | 0x0061..=0x007A
        | 0x00C0..=0x024F
        | 0x1E00..=0x1EFF
        | 0x2C60..=0x2C7F
        | 0xA720..=0xA7FF => Some(*b"latn"),
        0x0370..=0x03FF | 0x1F00..=0x1FFF => Some(*b"grek"),
        0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Some(*b"cyrl"),
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => Some(*b"hebr"),
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Some(*b"arab")
        }
        0x0900..=0x097F | 0xA8E0..=0xA8FF => Some(*b"deva"),
        _ => None,
    }
}

fn script_tag(text: &str) -> [u8; 4] {
    text.chars().find_map(character_script).unwrap_or(*b"DFLT")
}

fn glyph_for(font: &Font<'_>, character: char) -> Glyph {
    font.glyph(character)
        .expect("article frontend validates glyphs before shaping")
}

#[derive(Clone, Copy, Debug, Default)]
struct LigatureInfo {
    id: u8,
    comp: u16,
    num_comps: u16,
    base: bool,
}

impl LigatureInfo {
    fn components(&self) -> u16 {
        if self.base && self.num_comps > 0 {
            self.num_comps
        } else {
            1
        }
    }

    fn comp_index(&self) -> u16 {
        if self.base { 0 } else { self.comp }
    }

    fn set_mark(&mut self, id: u8, comp: u16) {
        self.id = id;
        self.comp = comp;
        self.num_comps = 0;
        self.base = false;
    }
}

#[derive(Clone, Copy)]
struct SegmentGlyph {
    id: u16,
    advance: i64,
    byte_start: usize,
    byte_len: usize,
    substituted: bool,
    combining_class: u8,
    ligature: LigatureInfo,
}

fn canonical_order(glyphs: &mut [SegmentGlyph]) {
    let mut index = 0;
    while index < glyphs.len() {
        if glyphs[index].combining_class == 0 {
            index += 1;
            continue;
        }
        let start = index;
        while index < glyphs.len() && glyphs[index].combining_class != 0 {
            index += 1;
        }
        glyphs[start..index].sort_by_key(|glyph| glyph.combining_class);
    }
}

#[derive(Clone, Copy, Debug)]
struct LookupResult {
    consumed: usize,
    new_len: usize,
}

#[derive(Default)]
struct GsubState {
    adjusted: bool,
    ligature_serial: u8,
}

fn replace_glyph(
    font: &Font<'_>,
    glyphs: &mut [SegmentGlyph],
    position: usize,
    output: u16,
) -> Option<()> {
    let replacement = font.glyph_by_id(output)?;
    let source = glyphs.get(position)?;
    let mut updated = *source;
    updated.id = output;
    updated.advance = i64::from(replacement.advance);
    updated.substituted = true;
    updated.combining_class = 0;
    glyphs[position] = updated;
    Some(())
}

fn apply_single_at(
    font: &Font<'_>,
    subtable: &SingleSubtable,
    glyphs: &mut [SegmentGlyph],
    position: usize,
    state: &mut GsubState,
) -> Option<LookupResult> {
    let index = subtable.coverage.index(glyphs.get(position)?.id)?;
    let output = *subtable.substitutes.get(index)?;
    replace_glyph(font, glyphs, position, output)?;
    state.adjusted = true;
    Some(LookupResult {
        consumed: 1,
        new_len: 1,
    })
}

fn apply_alternate_at(
    font: &Font<'_>,
    subtable: &AlternateSubtable,
    glyphs: &mut [SegmentGlyph],
    position: usize,
    state: &mut GsubState,
) -> Option<LookupResult> {
    let index = subtable.coverage.index(glyphs.get(position)?.id)?;
    let output = *subtable.alternates.get(index)?.first()?;
    replace_glyph(font, glyphs, position, output)?;
    state.adjusted = true;
    Some(LookupResult {
        consumed: 1,
        new_len: 1,
    })
}

fn apply_multiple_at(
    font: &Font<'_>,
    subtable: &MultipleSubtable,
    glyphs: &mut Vec<SegmentGlyph>,
    position: usize,
    state: &mut GsubState,
) -> Option<LookupResult> {
    let index = subtable.coverage.index(glyphs.get(position)?.id)?;
    let sequence = subtable.sequences.get(index)?;
    if sequence.is_empty() {
        return None;
    }
    let source = *glyphs.get(position)?;
    let mut replacements = Vec::with_capacity(sequence.len());
    for (output_index, &output) in sequence.iter().enumerate() {
        let glyph = font.glyph_by_id(output)?;
        replacements.push(SegmentGlyph {
            id: output,
            advance: i64::from(glyph.advance),
            byte_start: source.byte_start,
            byte_len: source.byte_len,
            substituted: true,
            combining_class: 0,
            ligature: LigatureInfo {
                comp: output_index as u16,
                ..LigatureInfo::default()
            },
        });
    }
    let new_len = replacements.len();
    glyphs.splice(position..position + 1, replacements);
    state.adjusted = true;
    Some(LookupResult {
        consumed: 1,
        new_len,
    })
}

fn next_visible(
    glyphs: &[SegmentGlyph],
    filter: LookupFilter<'_>,
    mut position: usize,
) -> Option<usize> {
    while position < glyphs.len() {
        if !filter.ignores(glyphs[position].id) {
            return Some(position);
        }
        position += 1;
    }
    None
}

fn prev_visible(
    glyphs: &[SegmentGlyph],
    filter: LookupFilter<'_>,
    position: usize,
) -> Option<usize> {
    let mut position = position;
    while position > 0 {
        position -= 1;
        if !filter.ignores(glyphs[position].id) {
            return Some(position);
        }
    }
    None
}

fn match_ligature<'a>(
    subtable: &'a LigatureSubtable,
    glyphs: &[SegmentGlyph],
    position: usize,
    filter: LookupFilter<'_>,
) -> Option<(&'a LigatureRule, Vec<usize>)> {
    let index = subtable.coverage.index(glyphs.get(position)?.id)?;
    let rules = subtable.sets.get(index)?;
    for rule in rules {
        let mut positions = Vec::with_capacity(1 + rule.components.len());
        positions.push(position);
        let mut cursor = position;
        let mut matched = true;
        for &component in &rule.components {
            let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                matched = false;
                break;
            };
            if glyphs[next].id != component {
                matched = false;
                break;
            }
            cursor = next;
            positions.push(next);
        }
        if matched {
            return Some((rule, positions));
        }
    }
    None
}

fn next_ligature_id(serial: &mut u8) -> u8 {
    loop {
        *serial = serial.wrapping_add(1);
        let id = *serial & 0x07;
        if id != 0 {
            return id;
        }
    }
}

fn apply_ligature_at(
    font: &Font<'_>,
    subtable: &LigatureSubtable,
    glyphs: &mut Vec<SegmentGlyph>,
    position: usize,
    filter: LookupFilter<'_>,
    gdef: Option<&GdefData>,
    state: &mut GsubState,
) -> Option<LookupResult> {
    let (rule, positions) = match_ligature(subtable, glyphs, position, filter)?;
    let glyph = font.glyph_by_id(rule.output)?;
    let first_position = *positions.first()?;
    let last_position = *positions.last()?;
    let start_byte = glyphs.get(first_position)?.byte_start;
    let last = glyphs.get(last_position)?;
    let end_byte = last.byte_start.checked_add(last.byte_len)?;
    if end_byte <= start_byte || end_byte - start_byte > MAX_LIGATURE_SOURCE_BYTES {
        return None;
    }
    let consumed = last_position.checked_sub(first_position)?.checked_add(1)?;
    let glyph_class = |id: u16| {
        gdef.filter(|gdef| gdef.has_glyph_classes())
            .map_or(0, |gdef| gdef.glyph_class(id))
    };
    let first_class = glyph_class(glyphs[first_position].id);
    let mut is_base_ligature = first_class == 1;
    let mut is_mark_ligature = first_class == 3;
    for &component_position in &positions[1..] {
        if glyph_class(glyphs[component_position].id) != 3 {
            is_base_ligature = false;
            is_mark_ligature = false;
            break;
        }
    }
    let is_ligature = !is_base_ligature && !is_mark_ligature;
    let lig_id = if is_ligature {
        next_ligature_id(&mut state.ligature_serial)
    } else {
        0
    };
    let first_info = glyphs[first_position].ligature;
    let mut last_lig_id = first_info.id;
    let mut last_num_components = first_info.components();
    let mut components_so_far = last_num_components;
    let mut replacement = SegmentGlyph {
        id: rule.output,
        advance: i64::from(glyph.advance),
        byte_start: start_byte,
        byte_len: end_byte - start_byte,
        substituted: true,
        combining_class: 0,
        ligature: if is_ligature {
            LigatureInfo::default()
        } else {
            first_info
        },
    };
    for index in 1..positions.len() {
        let previous_position = positions[index - 1];
        let component_position = positions[index];
        if is_ligature {
            for glyph in glyphs
                .iter_mut()
                .take(component_position)
                .skip(previous_position + 1)
            {
                let this_comp = glyph.ligature.comp_index();
                let this_comp = if this_comp == 0 {
                    last_num_components
                } else {
                    this_comp
                };
                let new_comp =
                    components_so_far - last_num_components + this_comp.min(last_num_components);
                glyph.ligature.set_mark(lig_id, new_comp);
            }
        }
        last_lig_id = glyphs[component_position].ligature.id;
        last_num_components = glyphs[component_position].ligature.components();
        components_so_far += last_num_components;
    }
    if is_ligature {
        replacement.ligature = LigatureInfo {
            id: lig_id,
            comp: 0,
            num_comps: components_so_far,
            base: true,
        };
    }
    if !is_mark_ligature && last_lig_id != 0 {
        for glyph in glyphs.iter_mut().skip(last_position + 1) {
            if glyph.ligature.id != last_lig_id {
                break;
            }
            let this_comp = glyph.ligature.comp_index();
            if this_comp == 0 {
                break;
            }
            let new_comp =
                components_so_far - last_num_components + this_comp.min(last_num_components);
            glyph.ligature.set_mark(lig_id, new_comp);
        }
    }
    glyphs[first_position] = replacement;
    for &component_position in positions[1..].iter().rev() {
        glyphs.remove(component_position);
    }
    let new_len = consumed - (positions.len() - 1);
    state.adjusted = true;
    Some(LookupResult { consumed, new_len })
}

fn coverage_matches(glyphs: &[SegmentGlyph], position: usize, coverage: &Coverage) -> bool {
    glyphs
        .get(position)
        .is_some_and(|candidate| coverage.index(candidate.id).is_some())
}

fn match_contextual<'a>(
    subtable: &'a ContextualSubtable,
    glyphs: &[SegmentGlyph],
    position: usize,
    filter: LookupFilter<'_>,
) -> Option<(&'a [LookupRecord], Vec<usize>)> {
    if filter.ignores(glyphs.get(position)?.id) {
        return None;
    }
    match &subtable.kind {
        ContextualKind::Format1 { coverage, sets } => {
            let index = coverage.index(glyphs.get(position)?.id)?;
            for rule in sets.get(index)? {
                let mut positions = Vec::with_capacity(1 + rule.input.len());
                positions.push(position);
                let mut cursor = position;
                let mut matched = true;
                for &expected in &rule.input {
                    let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                        matched = false;
                        break;
                    };
                    if glyphs[next].id != expected {
                        matched = false;
                        break;
                    }
                    cursor = next;
                    positions.push(next);
                }
                if matched {
                    return Some((&rule.records, positions));
                }
            }
            None
        }
        ContextualKind::Format2 {
            coverage,
            classes,
            sets,
            set_count,
        } => {
            let first = glyphs.get(position)?.id;
            coverage.index(first)?;
            let class = classes.class(first);
            if class >= *set_count {
                return None;
            }
            for rule in sets.get(usize::from(class))?.as_ref()? {
                let mut positions = Vec::with_capacity(1 + rule.input.len());
                positions.push(position);
                let mut cursor = position;
                let mut matched = true;
                for &expected in &rule.input {
                    let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                        matched = false;
                        break;
                    };
                    if classes.class(glyphs[next].id) != expected {
                        matched = false;
                        break;
                    }
                    cursor = next;
                    positions.push(next);
                }
                if matched {
                    return Some((&rule.records, positions));
                }
            }
            None
        }
        ContextualKind::Format3 { input, records } => {
            let (first_coverage, rest) = input.split_first()?;
            if !coverage_matches(glyphs, position, first_coverage) {
                return None;
            }
            let mut positions = Vec::with_capacity(input.len());
            positions.push(position);
            let mut cursor = position;
            for coverage in rest {
                let next = next_visible(glyphs, filter, cursor + 1)?;
                if !coverage_matches(glyphs, next, coverage) {
                    return None;
                }
                cursor = next;
                positions.push(next);
            }
            Some((records, positions))
        }
    }
}

fn match_chaining<'a>(
    subtable: &'a ChainingSubtable,
    glyphs: &[SegmentGlyph],
    position: usize,
    filter: LookupFilter<'_>,
) -> Option<(&'a [LookupRecord], Vec<usize>)> {
    if filter.ignores(glyphs.get(position)?.id) {
        return None;
    }
    match &subtable.kind {
        ChainingKind::Format1 { coverage, sets } => {
            let index = coverage.index(glyphs.get(position)?.id)?;
            for rule in sets.get(index)? {
                let mut positions = Vec::with_capacity(1 + rule.input.len());
                positions.push(position);
                let mut cursor = position;
                let mut matched = true;
                for &expected in &rule.input {
                    let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                        matched = false;
                        break;
                    };
                    if glyphs[next].id != expected {
                        matched = false;
                        break;
                    }
                    cursor = next;
                    positions.push(next);
                }
                if !matched {
                    continue;
                }
                let mut backtrack_ok = true;
                let mut cursor = position;
                for &expected in &rule.backtrack {
                    let Some(previous) = prev_visible(glyphs, filter, cursor) else {
                        backtrack_ok = false;
                        break;
                    };
                    if glyphs[previous].id != expected {
                        backtrack_ok = false;
                        break;
                    }
                    cursor = previous;
                }
                if !backtrack_ok {
                    continue;
                }
                let lookahead_ok = {
                    let mut cursor = *positions.last()?;
                    let mut ok = true;
                    for &expected in &rule.lookahead {
                        let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                            ok = false;
                            break;
                        };
                        if glyphs[next].id != expected {
                            ok = false;
                            break;
                        }
                        cursor = next;
                    }
                    ok
                };
                if lookahead_ok {
                    return Some((&rule.records, positions));
                }
            }
            None
        }
        ChainingKind::Format2 {
            coverage,
            backtrack_classes,
            input_classes,
            lookahead_classes,
            sets,
            set_count,
        } => {
            let first = glyphs.get(position)?.id;
            coverage.index(first)?;
            let class = input_classes.class(first);
            if class >= *set_count {
                return None;
            }
            for rule in sets.get(usize::from(class))?.as_ref()? {
                let mut positions = Vec::with_capacity(1 + rule.input.len());
                positions.push(position);
                let mut cursor = position;
                let mut matched = true;
                for &expected in &rule.input {
                    let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                        matched = false;
                        break;
                    };
                    if input_classes.class(glyphs[next].id) != expected {
                        matched = false;
                        break;
                    }
                    cursor = next;
                    positions.push(next);
                }
                if !matched {
                    continue;
                }
                let mut backtrack_ok = true;
                let mut cursor = position;
                for &expected in &rule.backtrack {
                    let Some(previous) = prev_visible(glyphs, filter, cursor) else {
                        backtrack_ok = false;
                        break;
                    };
                    if backtrack_classes.class(glyphs[previous].id) != expected {
                        backtrack_ok = false;
                        break;
                    }
                    cursor = previous;
                }
                if !backtrack_ok {
                    continue;
                }
                let lookahead_ok = {
                    let mut cursor = *positions.last()?;
                    let mut ok = true;
                    for &expected in &rule.lookahead {
                        let Some(next) = next_visible(glyphs, filter, cursor + 1) else {
                            ok = false;
                            break;
                        };
                        if lookahead_classes.class(glyphs[next].id) != expected {
                            ok = false;
                            break;
                        }
                        cursor = next;
                    }
                    ok
                };
                if lookahead_ok {
                    return Some((&rule.records, positions));
                }
            }
            None
        }
        ChainingKind::Format3 {
            backtrack,
            input,
            lookahead,
            records,
        } => {
            let (first_coverage, rest) = input.split_first()?;
            if !coverage_matches(glyphs, position, first_coverage) {
                return None;
            }
            let mut positions = Vec::with_capacity(input.len());
            positions.push(position);
            let mut cursor = position;
            for coverage in rest {
                let next = next_visible(glyphs, filter, cursor + 1)?;
                if !coverage_matches(glyphs, next, coverage) {
                    return None;
                }
                cursor = next;
                positions.push(next);
            }
            let mut cursor = position;
            for coverage in backtrack {
                let previous = prev_visible(glyphs, filter, cursor)?;
                if !coverage_matches(glyphs, previous, coverage) {
                    return None;
                }
                cursor = previous;
            }
            let mut cursor = *positions.last()?;
            for coverage in lookahead {
                let next = next_visible(glyphs, filter, cursor + 1)?;
                if !coverage_matches(glyphs, next, coverage) {
                    return None;
                }
                cursor = next;
            }
            Some((records, positions))
        }
    }
}

fn apply_context_records(
    font: &Font<'_>,
    gsub: &GsubData,
    glyphs: &mut Vec<SegmentGlyph>,
    positions: Vec<usize>,
    records: &[LookupRecord],
    depth: u8,
    state: &mut GsubState,
) -> usize {
    let Some(&start) = positions.first() else {
        return 1;
    };
    let mut positions = positions;
    let mut end = positions.last().copied().unwrap_or(start) + 1;
    for record in records {
        let Some(&current) = positions.get(usize::from(record.sequence_index)) else {
            continue;
        };
        if current >= glyphs.len() {
            continue;
        }
        let Some(result) = apply_lookup_at(
            font,
            gsub,
            record.lookup_index,
            glyphs,
            current,
            depth,
            state,
        ) else {
            continue;
        };
        let delta = result.new_len as isize - result.consumed as isize;
        for position in &mut positions {
            if *position >= current + result.consumed {
                *position = (*position as isize + delta) as usize;
            } else if *position > current {
                *position = current;
            }
        }
        if end >= current + result.consumed {
            end = (end as isize + delta) as usize;
        } else if end > current {
            end = current + result.new_len;
        }
    }
    end.saturating_sub(start).max(1)
}

fn apply_reverse_chaining_at(
    font: &Font<'_>,
    subtable: &ReverseChainingSubtable,
    glyphs: &mut [SegmentGlyph],
    position: usize,
    filter: LookupFilter<'_>,
    state: &mut GsubState,
) -> Option<LookupResult> {
    if filter.ignores(glyphs.get(position)?.id) {
        return None;
    }
    let index = subtable.coverage.index(glyphs[position].id)?;
    let mut cursor = position;
    for coverage in &subtable.backtrack {
        let previous = prev_visible(glyphs, filter, cursor)?;
        if !coverage_matches(glyphs, previous, coverage) {
            return None;
        }
        cursor = previous;
    }
    let mut cursor = position;
    for coverage in &subtable.lookahead {
        let next = next_visible(glyphs, filter, cursor + 1)?;
        if !coverage_matches(glyphs, next, coverage) {
            return None;
        }
        cursor = next;
    }
    let output = *subtable.substitutes.get(index)?;
    replace_glyph(font, glyphs, position, output)?;
    state.adjusted = true;
    Some(LookupResult {
        consumed: 1,
        new_len: 1,
    })
}

fn apply_lookup_at(
    font: &Font<'_>,
    gsub: &GsubData,
    lookup_index: u16,
    glyphs: &mut Vec<SegmentGlyph>,
    position: usize,
    depth: u8,
    state: &mut GsubState,
) -> Option<LookupResult> {
    if depth > MAX_CONTEXT_DEPTH {
        return None;
    }
    let lookup = gsub.lookup(lookup_index)?;
    let filter = LookupFilter::new(gsub.gdef.as_ref(), lookup.flags);
    if filter.ignores(glyphs.get(position)?.id) {
        return None;
    }
    for subtable in &lookup.subtables {
        let result = match subtable {
            GsubSubtable::Single(single) => apply_single_at(font, single, glyphs, position, state),
            GsubSubtable::Multiple(multiple) => {
                apply_multiple_at(font, multiple, glyphs, position, state)
            }
            GsubSubtable::Alternate(alternate) => {
                apply_alternate_at(font, alternate, glyphs, position, state)
            }
            GsubSubtable::Ligature(ligature) => apply_ligature_at(
                font,
                ligature,
                glyphs,
                position,
                filter,
                gsub.gdef.as_ref(),
                state,
            ),
            GsubSubtable::Contextual(contextual) => {
                let Some((records, positions)) =
                    match_contextual(contextual, glyphs, position, filter)
                else {
                    continue;
                };
                let consumed = positions
                    .last()
                    .and_then(|&end| end.checked_sub(position))
                    .and_then(|offset| offset.checked_add(1))?;
                let new_len =
                    apply_context_records(font, gsub, glyphs, positions, records, depth + 1, state);
                Some(LookupResult { consumed, new_len })
            }
            GsubSubtable::Chaining(chaining) => {
                let Some((records, positions)) = match_chaining(chaining, glyphs, position, filter)
                else {
                    continue;
                };
                let consumed = positions
                    .last()
                    .and_then(|&end| end.checked_sub(position))
                    .and_then(|offset| offset.checked_add(1))?;
                let new_len =
                    apply_context_records(font, gsub, glyphs, positions, records, depth + 1, state);
                Some(LookupResult { consumed, new_len })
            }
            GsubSubtable::ReverseChaining(reverse) => {
                apply_reverse_chaining_at(font, reverse, glyphs, position, filter, state)
            }
        };
        if let Some(result) = result {
            return Some(result);
        }
    }
    None
}

fn apply_lookup(
    font: &Font<'_>,
    gsub: &GsubData,
    lookup_index: u16,
    glyphs: &mut Vec<SegmentGlyph>,
    state: &mut GsubState,
) {
    if gsub
        .lookup(lookup_index)
        .is_some_and(GsubLookup::is_reverse)
    {
        let mut position = glyphs.len();
        while position > 0 {
            position -= 1;
            apply_lookup_at(font, gsub, lookup_index, glyphs, position, 0, state);
        }
        return;
    }
    let mut position = 0;
    while position < glyphs.len() {
        if let Some(result) = apply_lookup_at(font, gsub, lookup_index, glyphs, position, 0, state)
        {
            position += result.new_len.max(1);
        } else {
            position += 1;
        }
    }
}

fn apply_mark_lookup(
    lookup: &MarkLookup,
    gdef: Option<&GdefData>,
    glyphs: &[SegmentGlyph],
    placements: &mut [i64],
    y_placements: &mut [i64],
    advances: &[i64],
    adjusted: &mut bool,
) {
    let filter = LookupFilter::new(gdef, lookup.flags);
    for mark_position in 0..glyphs.len() {
        let mark = glyphs[mark_position].id;
        if filter.ignores(mark) {
            continue;
        }
        for subtable in &lookup.subtables {
            let (base_position, base_anchor, mark_anchor) = match subtable {
                MarkSubtable::Base(subtable) => {
                    let Some(mark_index) = subtable.mark_coverage.index(mark) else {
                        continue;
                    };
                    let Some(record) = subtable.marks.get(mark_index) else {
                        continue;
                    };
                    let mut base_position = mark_position;
                    let mut base_anchor = None;
                    while base_position > 0 {
                        base_position -= 1;
                        let candidate = glyphs[base_position].id;
                        if glyph_is_mark_in(gdef, lookup, candidate) {
                            continue;
                        }
                        if let Some(index) = subtable.base_coverage.index(candidate)
                            && let Some(anchor) = subtable
                                .bases
                                .get(index)
                                .and_then(|anchors| anchors.get(usize::from(record.class)))
                                .and_then(|anchor| *anchor)
                        {
                            base_anchor = Some(anchor);
                        }
                        break;
                    }
                    let Some(base_anchor) = base_anchor else {
                        continue;
                    };
                    (base_position, base_anchor, record.anchor)
                }
                MarkSubtable::Ligature(subtable) => {
                    let Some(mark_index) = subtable.mark_coverage.index(mark) else {
                        continue;
                    };
                    let Some(record) = subtable.marks.get(mark_index) else {
                        continue;
                    };
                    let mut base_position = mark_position;
                    let mut ligature_index = None;
                    while base_position > 0 {
                        base_position -= 1;
                        let candidate = glyphs[base_position].id;
                        if glyph_is_mark_in(gdef, lookup, candidate) {
                            continue;
                        }
                        ligature_index = subtable.ligature_coverage.index(candidate);
                        break;
                    }
                    let Some(ligature_index) = ligature_index else {
                        continue;
                    };
                    let Some(components) = subtable.ligatures.get(ligature_index) else {
                        continue;
                    };
                    let comp_count = components.len();
                    if comp_count == 0 {
                        continue;
                    }
                    let ligature = glyphs[base_position].ligature;
                    let mark_ligature = glyphs[mark_position].ligature;
                    let comp_index = if ligature.id != 0
                        && ligature.id == mark_ligature.id
                        && mark_ligature.comp > 0
                    {
                        usize::from(mark_ligature.comp).min(comp_count) - 1
                    } else {
                        comp_count - 1
                    };
                    let Some(base_anchor) = components
                        .get(comp_index)
                        .and_then(|anchors| anchors.get(usize::from(record.class)))
                        .and_then(|anchor| *anchor)
                    else {
                        continue;
                    };
                    (base_position, base_anchor, record.anchor)
                }
            };
            let mut pen_delta = 0_i64;
            for index in base_position..mark_position {
                pen_delta += glyphs[index].advance + advances[index];
            }
            placements[mark_position] = placements[base_position] + i64::from(base_anchor.x)
                - i64::from(mark_anchor.x)
                - pen_delta;
            y_placements[mark_position] =
                y_placements[base_position] + i64::from(base_anchor.y) - i64::from(mark_anchor.y);
            *adjusted = true;
            break;
        }
    }
}

fn apply_mark_mark(
    lookup: &MarkAttachmentLookup,
    gdef: Option<&GdefData>,
    glyphs: &[SegmentGlyph],
    placements: &mut [i64],
    y_placements: &mut [i64],
    advances: &[i64],
    adjusted: &mut bool,
) {
    let filter = LookupFilter::new(gdef, lookup.flags);
    for mark_position in 1..glyphs.len() {
        let mark = glyphs[mark_position].id;
        if filter.ignores(mark) {
            continue;
        }
        let Some(previous_position) = prev_visible(glyphs, filter, mark_position) else {
            continue;
        };
        let mark_info = glyphs[mark_position].ligature;
        let previous_info = glyphs[previous_position].ligature;
        let compatible = if mark_info.id == previous_info.id {
            mark_info.id == 0 || mark_info.comp_index() == previous_info.comp_index()
        } else {
            (mark_info.id != 0 && mark_info.comp_index() == 0)
                || (previous_info.id != 0 && previous_info.comp_index() == 0)
        };
        if !compatible {
            continue;
        }
        let previous = glyphs[previous_position].id;
        for subtable in &lookup.subtables {
            let Some((previous_anchor, mark_anchor)) = subtable.attachment(previous, mark) else {
                continue;
            };
            let mut pen_delta = 0_i64;
            for index in previous_position..mark_position {
                pen_delta += glyphs[index].advance + advances[index];
            }
            placements[mark_position] = placements[previous_position]
                + i64::from(previous_anchor.x)
                - i64::from(mark_anchor.x)
                - pen_delta;
            y_placements[mark_position] = y_placements[previous_position]
                + i64::from(previous_anchor.y)
                - i64::from(mark_anchor.y);
            *adjusted = true;
            break;
        }
    }
}

fn reverse_cursive_minor_offset(
    y_placements: &mut [i64],
    chains: &mut [Option<usize>],
    index: usize,
    new_parent: usize,
    nesting: u8,
) {
    if nesting > 64 {
        return;
    }
    let Some(old_parent) = chains.get(index).copied().flatten() else {
        return;
    };
    chains[index] = None;
    if old_parent >= y_placements.len() || old_parent == new_parent {
        return;
    }
    reverse_cursive_minor_offset(y_placements, chains, old_parent, new_parent, nesting + 1);
    y_placements[old_parent] = -y_placements[index];
    chains[old_parent] = Some(index);
}

fn propagate_cursive_offset_at(
    y_placements: &mut [i64],
    chains: &mut [Option<usize>],
    index: usize,
    nesting: u8,
) {
    let Some(parent) = chains.get_mut(index).and_then(Option::take) else {
        return;
    };
    if parent >= y_placements.len() || nesting == 0 {
        return;
    }
    if chains[parent].is_some() {
        propagate_cursive_offset_at(y_placements, chains, parent, nesting - 1);
    }
    y_placements[index] += y_placements[parent];
}

fn propagate_cursive_offsets(y_placements: &mut [i64], chains: &mut [Option<usize>]) {
    for index in 0..chains.len() {
        if chains[index].is_some() {
            propagate_cursive_offset_at(y_placements, chains, index, 64);
        }
    }
}

fn apply_cursive(
    lookup: &CursiveLookup,
    gdef: Option<&GdefData>,
    glyphs: &[SegmentGlyph],
    placements: &mut [i64],
    y_placements: &mut [i64],
    advances: &mut [i64],
    chains: &mut [Option<usize>],
) -> bool {
    let filter = LookupFilter::new(gdef, lookup.flags);
    let right_to_left = lookup.flags.raw & LOOKUP_FLAG_RIGHT_TO_LEFT != 0;
    let mut applied = false;
    for position in 0..glyphs.len() {
        let glyph = glyphs[position].id;
        if filter.ignores(glyph) {
            continue;
        }
        let Some(previous) = prev_visible(glyphs, filter, position) else {
            continue;
        };
        let previous_glyph = glyphs[previous].id;
        for subtable in &lookup.subtables {
            let Some(record_index) = subtable.coverage.index(glyph) else {
                continue;
            };
            let Some(entry) = subtable
                .records
                .get(record_index)
                .and_then(|record| record.entry)
            else {
                continue;
            };
            let Some(previous_index) = subtable.coverage.index(previous_glyph) else {
                continue;
            };
            let Some(exit) = subtable
                .records
                .get(previous_index)
                .and_then(|record| record.exit)
            else {
                continue;
            };
            let exit_x = i64::from(exit.x);
            let exit_y = i64::from(exit.y);
            let entry_x = i64::from(entry.x);
            let entry_y = i64::from(entry.y);
            advances[previous] = exit_x + placements[previous] - glyphs[previous].advance;
            let delta = entry_x + placements[position];
            advances[position] -= delta;
            placements[position] -= delta;
            let y_delta = entry_y - exit_y;
            let (child, parent, y_offset) = if right_to_left {
                (previous, position, y_delta)
            } else {
                (position, previous, -y_delta)
            };
            reverse_cursive_minor_offset(y_placements, chains, child, parent, 0);
            chains[child] = Some(parent);
            y_placements[child] = y_offset;
            if chains[parent] == Some(child) {
                chains[parent] = None;
                y_placements[parent] = 0;
            }
            applied = true;
            break;
        }
    }
    applied
}

fn shape_segment(
    font: &Font<'_>,
    gpos: Option<&KernData>,
    gsub: Option<&GsubData>,
    text: &str,
    base: usize,
    output: &mut ShapedText,
) {
    let mut glyphs = text
        .char_indices()
        .map(|(byte_start, character)| {
            let glyph = glyph_for(font, character);
            SegmentGlyph {
                id: glyph.id,
                advance: i64::from(glyph.advance),
                byte_start,
                byte_len: character.len_utf8(),
                substituted: false,
                combining_class: canonical_combining_class(character),
                ligature: LigatureInfo::default(),
            }
        })
        .collect::<Vec<_>>();
    canonical_order(&mut glyphs);
    let script = script_tag(text);
    let mut gsub_state = GsubState::default();
    if let Some(gsub) = gsub
        && let Some(lookups) = gsub.lookups_for(script)
    {
        for &lookup_index in lookups {
            apply_lookup(font, gsub, lookup_index, &mut glyphs, &mut gsub_state);
        }
    }
    let mut adjusted = gsub_state.adjusted;
    let count = glyphs.len();
    let mut placements = vec![0_i64; count];
    let mut y_placements = vec![0_i64; count];
    let mut advances = vec![0_i64; count];
    let mut cursive_chains = vec![None; count];
    if count >= 2
        && let Some(gpos) = gpos
    {
        let ordered = gpos.ordered_lookups_for(script);
        for &(lookup_index, kind) in &ordered {
            match kind {
                GposLookupKind::Pair => {
                    let Some(lookup) = gpos.pair_lookup(lookup_index) else {
                        continue;
                    };
                    let filter = LookupFilter::new(gpos.gdef.as_ref(), lookup.flags);
                    for position in 0..count {
                        if filter.ignores(glyphs[position].id) {
                            continue;
                        }
                        let Some(next) = next_visible(&glyphs, filter, position + 1) else {
                            continue;
                        };
                        let first = glyphs[position].id;
                        let second = glyphs[next].id;
                        for subtable in &lookup.subtables {
                            let Some(adjust) = subtable.adjust(first, second) else {
                                continue;
                            };
                            if !adjust.is_zero() {
                                placements[position] += i64::from(adjust.first_x_placement);
                                advances[position] += i64::from(adjust.first_x_advance);
                                placements[next] += i64::from(adjust.second_x_placement);
                                advances[next] += i64::from(adjust.second_x_advance);
                            }
                            break;
                        }
                    }
                }
                GposLookupKind::Cursive => {
                    let Some(lookup) = gpos.cursive_lookup(lookup_index) else {
                        continue;
                    };
                    adjusted |= apply_cursive(
                        lookup,
                        gpos.gdef.as_ref(),
                        &glyphs,
                        &mut placements,
                        &mut y_placements,
                        &mut advances,
                        &mut cursive_chains,
                    );
                }
                GposLookupKind::Mark | GposLookupKind::MarkMark => {}
            }
        }
        propagate_cursive_offsets(&mut y_placements, &mut cursive_chains);
        for &(lookup_index, kind) in &ordered {
            if kind != GposLookupKind::Mark {
                continue;
            }
            let Some(lookup) = gpos.mark_lookup(lookup_index) else {
                continue;
            };
            apply_mark_lookup(
                lookup,
                gpos.gdef.as_ref(),
                &glyphs,
                &mut placements,
                &mut y_placements,
                &advances,
                &mut adjusted,
            );
        }
        for &(lookup_index, kind) in &ordered {
            if kind != GposLookupKind::MarkMark {
                continue;
            }
            let Some(lookup) = gpos.mark_mark_lookup(lookup_index) else {
                continue;
            };
            apply_mark_mark(
                lookup,
                gpos.gdef.as_ref(),
                &glyphs,
                &mut placements,
                &mut y_placements,
                &advances,
                &mut adjusted,
            );
        }
    }
    for (index, glyph) in glyphs.into_iter().enumerate() {
        let advance = glyph.advance + advances[index];
        let placement = placements[index];
        let y_placement = y_placements[index];
        if advance != glyph.advance || placement != 0 || y_placement != 0 {
            adjusted = true;
        }
        output.glyphs.push(ShapedGlyph {
            x_offset: placement,
            y_offset: y_placement,
            advance,
            byte_start: base + glyph.byte_start,
            byte_len: glyph.byte_len,
            glyph_id: glyph.substituted.then_some(glyph.id),
        });
        output.width += advance;
    }
    if adjusted {
        output.adjusted = true;
    }
}

impl Font<'_> {
    pub(crate) fn shape_text(&self, text: &str) -> ShapedText {
        shape_text(self, text)
    }

    pub(crate) fn has_pair_kerning(&self) -> bool {
        self.kern_data().is_some()
    }

    pub(crate) fn has_gsub_shaping(&self) -> bool {
        self.gsub_data().is_some()
    }

    pub(crate) fn has_mark_positioning(&self) -> bool {
        self.kern_data().is_some_and(|gpos| {
            gpos.mark_scripts
                .iter()
                .any(|script| !script.lookups.is_empty())
        })
    }

    pub(crate) fn can_attach_mark(&self, base: char, mark: char) -> bool {
        let Some(gpos) = self.kern_data() else {
            return false;
        };
        let Some(base_glyph) = self.glyph(base) else {
            return false;
        };
        let Some(mark_glyph) = self.glyph(mark) else {
            return false;
        };
        let script = character_script(base).unwrap_or(*b"DFLT");
        let Some(lookups) = gpos.mark_lookups_for(script) else {
            return false;
        };
        lookups.iter().any(|&index| {
            gpos.mark_lookup(index).is_some_and(|lookup| {
                let filter = LookupFilter::new(gpos.gdef.as_ref(), lookup.flags);
                !filter.ignores(mark_glyph.id)
                    && lookup.subtables.iter().any(|subtable| match subtable {
                        MarkSubtable::Base(subtable) => {
                            subtable.attachment(base_glyph.id, mark_glyph.id).is_some()
                        }
                        MarkSubtable::Ligature(subtable) => subtable.has_mark_anchor(mark_glyph.id),
                    })
            })
        })
    }
}

fn shape_text(font: &Font<'_>, text: &str) -> ShapedText {
    let kern = font.kern_data();
    let gsub = font.gsub_data();
    let mut output = ShapedText::default();
    let mut start = 0;
    while start < text.len() {
        let end = text[start..]
            .find(' ')
            .map_or(text.len(), |relative| start + relative);
        if end > start {
            shape_segment(font, kern, gsub, &text[start..end], start, &mut output);
        }
        if end == text.len() {
            break;
        }
        let space = glyph_for(font, ' ');
        output.glyphs.push(ShapedGlyph {
            x_offset: 0,
            y_offset: 0,
            advance: i64::from(space.advance),
            byte_start: end,
            byte_len: 1,
            glyph_id: None,
        });
        output.width += i64::from(space.advance);
        start = end + 1;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BUNDLED_FONT, Font};

    const CFF_FIXTURE: &[u8] =
        include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");

    type ExpectedGlyph = (Option<u16>, usize, usize, i64);
    type MarkAdvance = (i64, i64, i64);
    type MarkCase = (&'static str, &'static [MarkAdvance]);

    fn advances(shaped: &ShapedText) -> Vec<i64> {
        shaped.glyphs.iter().map(|glyph| glyph.advance).collect()
    }

    #[test]
    fn bundled_gpos_pair_kerning_matches_harfbuzz_reference() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let cases: &[(&str, &[i64])] = &[
            ("AV", &[583, 652]),
            ("To", &[534, 504]),
            ("Wa", &[891, 457]),
            ("Yo", &[504, 504]),
            ("LT", &[528, 597]),
            ("VA", &[540, 695]),
            ("AW", &[583, 951]),
            ("AVAV", &[583, 540, 583, 652]),
            ("A V", &[695, 250, 652]),
            ("То", &[562, 504]),
            ("ΑΥ", &[635, 575]),
            ("WAVE", &[839, 583, 652, 557]),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            assert_eq!(advances(&shaped), expected, "text {text:?}");
            assert_eq!(shaped.width, expected.iter().sum::<i64>(), "{text:?}");
        }
        assert!(font.shape_text("AV").adjusted);
        assert!(!font.shape_text("A").adjusted);
        assert!(!font.shape_text("A V").adjusted);
        assert_eq!(
            font.glyph('A').unwrap().advance,
            695,
            "base advance stays available"
        );
    }

    #[test]
    fn cff_fixture_pair_format_one_matches_harfbuzz_reference() {
        let font = Font::parse(CFF_FIXTURE).unwrap();
        for (text, expected) in [
            ("AV", vec![639, 750]),
            ("To", vec![639, 500]),
            ("VA", vec![639, 750]),
            ("AVAV", vec![639, 639, 639, 750]),
        ] {
            let shaped = font.shape_text(text);
            assert_eq!(advances(&shaped), expected, "text {text:?}");
            assert!(shaped.adjusted);
        }
        assert_eq!(
            font.glyph('f').unwrap().advance,
            306,
            "base advance stays available"
        );
    }

    #[test]
    fn cff_fixture_liga_ligatures_match_harfbuzz_reference() {
        let font = Font::parse(CFF_FIXTURE).unwrap();
        let cases: &[(&str, &[ExpectedGlyph])] = &[
            ("fi", &[(Some(125), 0, 2, 556)]),
            ("fl", &[(Some(126), 0, 2, 556)]),
            ("ff", &[(Some(122), 0, 2, 583)]),
            ("ffi", &[(Some(123), 0, 3, 833)]),
            ("ffl", &[(Some(124), 0, 3, 833)]),
            ("fifi", &[(Some(125), 0, 2, 556), (Some(125), 2, 2, 556)]),
            (
                "office",
                &[
                    (None, 0, 1, 500),
                    (Some(123), 1, 3, 833),
                    (None, 4, 1, 444),
                    (None, 5, 1, 444),
                ],
            ),
            (
                "waffle",
                &[
                    (None, 0, 1, 694),
                    (None, 1, 1, 500),
                    (Some(124), 2, 3, 833),
                    (None, 5, 1, 444),
                ],
            ),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            let actual = shaped
                .glyphs
                .iter()
                .map(|glyph| {
                    (
                        glyph.glyph_id,
                        glyph.byte_start,
                        glyph.byte_len,
                        glyph.advance,
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "text {text:?}");
            assert_eq!(
                shaped.width,
                expected
                    .iter()
                    .map(|&(_, _, _, advance)| advance)
                    .sum::<i64>(),
                "width for {text:?}"
            );
            assert!(shaped.adjusted, "substitution marks {text:?} adjusted");
        }
        assert_eq!(
            font.glyph('f').unwrap().advance,
            306,
            "base advance stays available after GSUB"
        );
    }

    #[test]
    fn cff_fixture_liga_chains_and_preserves_gpos_kerning() {
        let font = Font::parse(CFF_FIXTURE).unwrap();
        let cases: &[(&str, &[ExpectedGlyph])] = &[
            ("f!", &[(None, 0, 1, 334), (None, 1, 1, 278)]),
            ("ff!", &[(Some(122), 0, 2, 611), (None, 2, 1, 278)]),
            ("fi!", &[(Some(125), 0, 2, 556), (None, 2, 1, 278)]),
            (
                "AVff!",
                &[
                    (None, 0, 1, 639),
                    (None, 1, 1, 750),
                    (Some(122), 2, 2, 611),
                    (None, 4, 1, 278),
                ],
            ),
            (
                "ff!AV",
                &[
                    (Some(122), 0, 2, 611),
                    (None, 2, 1, 278),
                    (None, 3, 1, 639),
                    (None, 4, 1, 750),
                ],
            ),
            ("if", &[(None, 0, 1, 278), (None, 1, 1, 306)]),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            let actual = shaped
                .glyphs
                .iter()
                .map(|glyph| {
                    (
                        glyph.glyph_id,
                        glyph.byte_start,
                        glyph.byte_len,
                        glyph.advance,
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "text {text:?}");
        }
        let if_text = font.shape_text("if");
        assert!(!if_text.adjusted);
        assert!(font.shape_text("f!").adjusted);
    }

    #[test]
    fn ligatures_stay_within_words_and_bundled_font_has_no_gsub_ligatures() {
        let cff = Font::parse(CFF_FIXTURE).unwrap();
        let spaced = cff.shape_text("f i");
        assert_eq!(
            spaced
                .glyphs
                .iter()
                .map(|glyph| (
                    glyph.glyph_id,
                    glyph.byte_start,
                    glyph.byte_len,
                    glyph.advance
                ))
                .collect::<Vec<_>>(),
            vec![(None, 0, 1, 306), (None, 1, 1, 333), (None, 2, 1, 278)]
        );
        assert!(!spaced.adjusted);
        let spaced_ligature = cff.shape_text("fi A");
        assert_eq!(advances(&spaced_ligature), vec![556, 333, 750]);
        assert_eq!(spaced_ligature.glyphs[0].glyph_id, Some(125));
        assert_eq!(spaced_ligature.glyphs[0].byte_start, 0);
        assert_eq!(spaced_ligature.glyphs[0].byte_len, 2);
        let bundled = Font::parse(BUNDLED_FONT).unwrap();
        assert!(!bundled.has_gsub_shaping());
        for (text, expected, adjusted) in [
            ("fi", vec![310, 271], false),
            ("fl", vec![350, 264], true),
            ("ff", vec![310, 310], false),
            ("ffi", vec![310, 310, 271], false),
            ("ffl", vec![310, 350, 264], true),
        ] {
            let shaped = bundled.shape_text(text);
            assert_eq!(advances(&shaped), expected, "bundled {text:?}");
            assert_eq!(shaped.glyphs.len(), text.chars().count());
            assert!(shaped.glyphs.iter().all(|glyph| glyph.glyph_id.is_none()));
            assert_eq!(shaped.adjusted, adjusted, "bundled {text:?}");
        }
    }

    #[test]
    fn bundled_gpos_mark_attachment_matches_harfbuzz_reference() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        assert!(font.has_mark_positioning());
        assert!(font.can_attach_mark('q', '\u{0301}'));
        assert!(font.can_attach_mark('x', '\u{0323}'));
        assert!(font.can_attach_mark('g', '\u{0323}'));
        assert!(!font.can_attach_mark('q', '\u{0327}'));
        let cff = Font::parse(CFF_FIXTURE).unwrap();
        assert!(!cff.has_mark_positioning());
        assert!(!cff.can_attach_mark('q', '\u{0301}'));

        let cases: &[MarkCase] = &[
            ("q\u{0301}", &[(503, 0, 0), (0, -74, -37)]),
            ("q\u{0308}", &[(503, 0, 0), (0, -55, 0)]),
            ("Q\u{0301}", &[(702, 0, 0), (0, -163, 168)]),
            ("x\u{0323}", &[(490, 0, 0), (0, -50, 3)]),
            ("g\u{0323}", &[(500, 0, 0), (0, -55, -206)]),
            (
                "q\u{0301}\u{0308}",
                &[(503, 0, 0), (0, -74, -37), (0, -55, 0)],
            ),
            (
                "x\u{0323}\u{0301}",
                &[(490, 0, 0), (0, -50, 3), (0, -43, -36)],
            ),
            ("Aq\u{0301}", &[(683, 0, 0), (503, 0, 0), (0, -74, -37)]),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            let actual = shaped
                .glyphs
                .iter()
                .map(|glyph| (glyph.advance, glyph.x_offset, glyph.y_offset))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "text {text:?}");
            assert_eq!(
                shaped.width,
                expected.iter().map(|&(advance, _, _)| advance).sum::<i64>(),
                "width for {text:?}"
            );
            assert!(shaped.adjusted, "mark attachment marks {text:?} adjusted");
            assert!(
                shaped.glyphs.iter().all(|glyph| glyph.glyph_id.is_none()),
                "{text:?}"
            );
        }
        let single = font.shape_text("q\u{0301}");
        assert_eq!(
            single
                .glyphs
                .iter()
                .map(|glyph| (glyph.byte_start, glyph.byte_len))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2)]
        );
        let double = font.shape_text("q\u{0301}\u{0308}");
        assert_eq!(
            double
                .glyphs
                .iter()
                .map(|glyph| (glyph.byte_start, glyph.byte_len))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2), (3, 2)]
        );
        let decomposed = font.shape_text("a\u{0301}");
        assert_eq!(
            decomposed
                .glyphs
                .iter()
                .map(|glyph| (glyph.advance, glyph.x_offset, glyph.y_offset))
                .collect::<Vec<_>>(),
            vec![(457, 0, 0), (0, -57, -37)],
            "no Unicode composition: the decomposed mark attaches through GPOS"
        );
    }

    #[test]
    fn bundled_gpos_mark_mark_attachment_matches_harfbuzz_reference() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        assert!(font.kern_data().is_some_and(|gpos| {
            gpos.mark_mark_scripts
                .iter()
                .any(|script| !script.lookups.is_empty())
        }));
        let cases: &[MarkCase] = &[
            (
                "q\u{0301}\u{0300}",
                &[(503, 0, 0), (0, -74, -37), (0, -123, 168)],
            ),
            (
                "q\u{0308}\u{0300}",
                &[(503, 0, 0), (0, -55, 0), (0, -123, 116)],
            ),
            (
                "q\u{0308}\u{0306}",
                &[(503, 0, 0), (0, -55, 0), (0, -104, 134)],
            ),
            (
                "x\u{0301}\u{0306}",
                &[(490, 0, 0), (0, -43, -36), (0, -73, 187)],
            ),
            (
                "q\u{0301}\u{0308}\u{0300}",
                &[(503, 0, 0), (0, -74, -37), (0, -55, 0), (0, -123, 116)],
            ),
            (
                "q\u{0301}\u{0300}\u{0308}",
                &[(503, 0, 0), (0, -74, -37), (0, -123, 168), (0, -55, 0)],
            ),
            (
                "q\u{0300}\u{0301}",
                &[(503, 0, 0), (0, -123, -38), (0, -74, -37)],
            ),
            (
                "q\u{0323}\u{0300}",
                &[(503, 0, 0), (0, 61, -206), (0, -123, -38)],
            ),
            (
                "Aq\u{0301}\u{0300}",
                &[(683, 0, 0), (503, 0, 0), (0, -74, -37), (0, -123, 168)],
            ),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            let actual = shaped
                .glyphs
                .iter()
                .map(|glyph| (glyph.advance, glyph.x_offset, glyph.y_offset))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "text {text:?}");
            assert_eq!(
                shaped.width,
                expected.iter().map(|&(advance, _, _)| advance).sum::<i64>(),
                "width for {text:?}"
            );
            assert!(shaped.adjusted, "mark attachment marks {text:?} adjusted");
            assert!(
                shaped.glyphs.iter().all(|glyph| glyph.glyph_id.is_none()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn canonical_combining_class_reordering_matches_harfbuzz_reference() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        type ReorderedGlyph = (usize, usize, i64, i64, i64);
        let cases: &[(&str, &[ReorderedGlyph])] = &[
            (
                "q\u{0301}\u{0323}\u{0300}",
                &[
                    (0, 1, 503, 0, 0),
                    (3, 2, 0, 61, -206),
                    (1, 2, 0, -74, -37),
                    (5, 2, 0, -123, 168),
                ],
            ),
            (
                "q\u{0301}\u{0334}\u{0323}",
                &[
                    (0, 1, 503, 0, 0),
                    (3, 2, 0, -67, 0),
                    (5, 2, 0, 61, -206),
                    (1, 2, 0, -74, -37),
                ],
            ),
            (
                "q\u{0308}\u{0323}\u{0300}",
                &[
                    (0, 1, 503, 0, 0),
                    (3, 2, 0, 61, -206),
                    (1, 2, 0, -55, 0),
                    (5, 2, 0, -123, 116),
                ],
            ),
            (
                "q\u{0300}\u{0301}\u{0323}",
                &[
                    (0, 1, 503, 0, 0),
                    (5, 2, 0, 61, -206),
                    (1, 2, 0, -123, -38),
                    (3, 2, 0, -74, -37),
                ],
            ),
            (
                "x\u{0301}\u{0323}",
                &[(0, 1, 490, 0, 0), (3, 2, 0, -50, 3), (1, 2, 0, -43, -36)],
            ),
            (
                "x\u{0301}\u{0323}\u{0300}",
                &[
                    (0, 1, 490, 0, 0),
                    (3, 2, 0, -50, 3),
                    (1, 2, 0, -43, -36),
                    (5, 2, 0, -92, 169),
                ],
            ),
            (
                "x\u{0301}\u{0334}\u{0323}",
                &[
                    (0, 1, 490, 0, 0),
                    (3, 2, 0, -53, 0),
                    (5, 2, 0, -50, 3),
                    (1, 2, 0, -43, -36),
                ],
            ),
            (
                "g\u{0308}\u{0323}\u{0300}",
                &[
                    (0, 1, 500, 0, 0),
                    (3, 2, 0, -55, -206),
                    (1, 2, 0, -59, 0),
                    (5, 2, 0, -127, 116),
                ],
            ),
            (
                "g\u{0300}\u{0301}\u{0323}",
                &[
                    (0, 1, 500, 0, 0),
                    (5, 2, 0, -55, -206),
                    (1, 2, 0, -127, -38),
                    (3, 2, 0, -78, -37),
                ],
            ),
            (
                "q\u{0301}\u{0308}\u{0300}\u{0323}",
                &[
                    (0, 1, 503, 0, 0),
                    (7, 2, 0, 61, -206),
                    (1, 2, 0, -74, -37),
                    (3, 2, 0, -55, 0),
                    (5, 2, 0, -123, 116),
                ],
            ),
            (
                "q\u{0301}\u{0323} q\u{0308}\u{0300}",
                &[
                    (0, 1, 503, 0, 0),
                    (3, 2, 0, 61, -206),
                    (1, 2, 0, -74, -37),
                    (5, 1, 250, 0, 0),
                    (6, 1, 503, 0, 0),
                    (7, 2, 0, -55, 0),
                    (9, 2, 0, -123, 116),
                ],
            ),
        ];
        for &(text, expected) in cases {
            let shaped = font.shape_text(text);
            let actual = shaped
                .glyphs
                .iter()
                .map(|glyph| {
                    (
                        glyph.byte_start,
                        glyph.byte_len,
                        glyph.advance,
                        glyph.x_offset,
                        glyph.y_offset,
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "text {text:?}");
            assert_eq!(
                shaped.width,
                expected
                    .iter()
                    .map(|&(_, _, advance, _, _)| advance)
                    .sum::<i64>(),
                "width for {text:?}"
            );
            assert!(
                shaped.adjusted,
                "canonical ordering marks {text:?} adjusted"
            );
            assert!(
                shaped.glyphs.iter().all(|glyph| glyph.glyph_id.is_none()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn canonical_combining_class_table_matches_unicode_data() {
        let expected: [u8; 112] = [
            230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230, 230,
            230, 230, 230, 230, 232, 220, 220, 220, 220, 232, 216, 220, 220, 220, 220, 220, 202,
            202, 220, 220, 220, 220, 202, 202, 220, 220, 220, 220, 220, 220, 220, 220, 220, 220,
            220, 1, 1, 1, 1, 1, 220, 220, 220, 220, 230, 230, 230, 230, 230, 230, 230, 230, 240,
            230, 220, 220, 220, 230, 230, 230, 220, 220, 0, 230, 230, 230, 220, 220, 220, 220, 230,
            232, 220, 220, 230, 233, 234, 234, 233, 234, 234, 233, 230, 230, 230, 230, 230, 230,
            230, 230, 230, 230, 230, 230, 230,
        ];
        for (offset, &class) in expected.iter().enumerate() {
            let character = char::from_u32(0x0300 + offset as u32).unwrap();
            assert_eq!(
                canonical_combining_class(character),
                class,
                "U+{:04X}",
                u32::from(character)
            );
        }
        assert_eq!(canonical_combining_class('q'), 0);
        assert_eq!(canonical_combining_class('\u{0370}'), 0);
    }

    #[test]
    fn canonical_order_is_stable_and_starts_new_sequences_at_class_zero() {
        let glyph = |id: u16, byte_start: usize, combining_class: u8| SegmentGlyph {
            id,
            advance: 0,
            byte_start,
            byte_len: 1,
            substituted: false,
            combining_class,
            ligature: LigatureInfo::default(),
        };
        let mut glyphs = vec![
            glyph(0, 0, 0),
            glyph(1, 1, 230),
            glyph(2, 2, 220),
            glyph(3, 3, 220),
            glyph(4, 4, 230),
            glyph(5, 5, 0),
            glyph(6, 6, 230),
        ];
        canonical_order(&mut glyphs);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![0, 2, 3, 1, 4, 5, 6]
        );
    }

    #[test]
    fn mark_attachment_lookups_parse_direct_and_extension_subtables() {
        fn push_u16(data: &mut Vec<u8>, value: u16) {
            data.extend_from_slice(&value.to_be_bytes());
        }
        fn push_i16(data: &mut Vec<u8>, value: i16) {
            data.extend_from_slice(&value.to_be_bytes());
        }
        let mut subtable = Vec::new();
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 12);
        push_u16(&mut subtable, 18);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 24);
        push_u16(&mut subtable, 36);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 700);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 82);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 0);
        push_u16(&mut subtable, 6);
        push_u16(&mut subtable, 1);
        push_i16(&mut subtable, -191);
        push_i16(&mut subtable, 682);
        push_u16(&mut subtable, 1);
        push_u16(&mut subtable, 4);
        push_u16(&mut subtable, 1);
        push_i16(&mut subtable, 238);
        push_i16(&mut subtable, 645);
        let expected = Some((Anchor { x: 238, y: 645 }, Anchor { x: -191, y: 682 }));
        let table = parse_mark_attachment_subtable(&subtable, 0).unwrap();
        assert_eq!(table.attachment(82, 700), expected);

        let mut direct = Vec::new();
        push_u16(&mut direct, 4);
        push_u16(&mut direct, 0);
        push_u16(&mut direct, 1);
        push_u16(&mut direct, 8);
        direct.extend_from_slice(&subtable);
        let parsed = parse_mark_base_lookup(&direct, 0).unwrap();
        assert_eq!(parsed.subtables[0].attachment(82, 700), expected);

        let mut extension = Vec::new();
        push_u16(&mut extension, 9);
        push_u16(&mut extension, 0);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 8);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 4);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&subtable);
        let parsed = parse_mark_base_lookup(&extension, 0).unwrap();
        assert_eq!(parsed.subtables[0].attachment(82, 700), expected);
        assert_eq!(parsed.subtables[0].attachment(82, 701), None);

        let mut direct_mark_mark = direct.clone();
        direct_mark_mark[1] = 6;
        let parsed = parse_mark_mark_lookup(&direct_mark_mark, 0).unwrap();
        assert_eq!(parsed.subtables[0].attachment(82, 700), expected);
        assert!(parse_mark_base_lookup(&direct_mark_mark, 0).is_none());

        let mut mark_mark_extension = extension.clone();
        mark_mark_extension[10] = 0;
        mark_mark_extension[11] = 6;
        let parsed = parse_mark_mark_lookup(&mark_mark_extension, 0).unwrap();
        assert_eq!(parsed.subtables[0].attachment(82, 700), expected);
        assert!(parse_mark_base_lookup(&mark_mark_extension, 0).is_none());
    }

    fn mark_ligature_subtable() -> Vec<u8> {
        let mut mark_coverage = Vec::new();
        push_coverage(&mut mark_coverage, &[30, 31]);
        let mut ligature_coverage = Vec::new();
        push_coverage(&mut ligature_coverage, &[40, 41]);
        let mut mark_array = Vec::new();
        push_u16(&mut mark_array, 2);
        push_u16(&mut mark_array, 0);
        push_u16(&mut mark_array, 10);
        push_u16(&mut mark_array, 1);
        push_u16(&mut mark_array, 16);
        for (x, y) in [(5, 10), (7, 20)] {
            push_u16(&mut mark_array, 1);
            push_i16(&mut mark_array, x);
            push_i16(&mut mark_array, y);
        }
        let mut ligature_array = Vec::new();
        push_u16(&mut ligature_array, 2);
        push_u16(&mut ligature_array, 6);
        push_u16(&mut ligature_array, 34);
        let mut attach0 = Vec::new();
        push_u16(&mut attach0, 2);
        push_u16(&mut attach0, 10);
        push_u16(&mut attach0, 16);
        push_u16(&mut attach0, 22);
        push_u16(&mut attach0, 0);
        for (x, y) in [(100, 200), (110, 210), (300, 220)] {
            push_u16(&mut attach0, 1);
            push_i16(&mut attach0, x);
            push_i16(&mut attach0, y);
        }
        let mut attach1 = Vec::new();
        push_u16(&mut attach1, 1);
        push_u16(&mut attach1, 6);
        push_u16(&mut attach1, 12);
        for (x, y) in [(50, 60), (70, 80)] {
            push_u16(&mut attach1, 1);
            push_i16(&mut attach1, x);
            push_i16(&mut attach1, y);
        }
        ligature_array.extend_from_slice(&attach0);
        ligature_array.extend_from_slice(&attach1);
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, 12);
        push_u16(&mut data, 20);
        push_u16(&mut data, 2);
        push_u16(&mut data, 28);
        push_u16(&mut data, 50);
        data.extend_from_slice(&mark_coverage);
        data.extend_from_slice(&ligature_coverage);
        data.extend_from_slice(&mark_array);
        data.extend_from_slice(&ligature_array);
        data
    }

    #[test]
    fn mark_ligature_lookups_parse_direct_extension_and_components() {
        let data = mark_ligature_subtable();
        let table = parse_mark_ligature_subtable(&data, 0).unwrap();
        assert_eq!(
            table.attachment(40, 30, 0),
            Some((Anchor { x: 100, y: 200 }, Anchor { x: 5, y: 10 }))
        );
        assert_eq!(
            table.attachment(40, 30, 1),
            Some((Anchor { x: 300, y: 220 }, Anchor { x: 5, y: 10 }))
        );
        assert_eq!(
            table.attachment(41, 31, 0),
            Some((Anchor { x: 70, y: 80 }, Anchor { x: 7, y: 20 }))
        );
        assert_eq!(table.attachment(40, 31, 1), None);
        assert_eq!(table.attachment(40, 30, 2), None);
        assert_eq!(table.attachment(30, 31, 0), None);
        assert!(table.has_mark_anchor(30));
        assert!(!table.has_mark_anchor(32));

        let mut direct = Vec::new();
        push_u16(&mut direct, 5);
        push_u16(&mut direct, 0);
        push_u16(&mut direct, 1);
        push_u16(&mut direct, 8);
        direct.extend_from_slice(&data);
        let parsed = parse_mark_feature_lookup(&direct, 0).unwrap();
        assert_eq!(parsed.flags.raw, 0);
        assert_eq!(parsed.subtables.len(), 1);
        let MarkSubtable::Ligature(subtable) = &parsed.subtables[0] else {
            panic!("expected MarkLigPos");
        };
        assert_eq!(
            subtable.attachment(41, 30, 0),
            Some((Anchor { x: 50, y: 60 }, Anchor { x: 5, y: 10 }))
        );

        let mut extension = Vec::new();
        push_u16(&mut extension, 9);
        push_u16(&mut extension, 0x0010);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 10);
        push_u16(&mut extension, 0);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 5);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&data);
        let parsed = parse_mark_feature_lookup(&extension, 0).unwrap();
        assert_eq!(parsed.flags.raw, 0x0010);
        assert_eq!(parsed.flags.mark_filtering_set, Some(0));
        let MarkSubtable::Ligature(subtable) = &parsed.subtables[0] else {
            panic!("expected extension MarkLigPos");
        };
        assert_eq!(
            subtable.attachment(40, 30, 0),
            Some((Anchor { x: 100, y: 200 }, Anchor { x: 5, y: 10 }))
        );
    }

    #[test]
    fn malformed_mark_ligature_tables_are_rejected() {
        assert!(parse_mark_ligature_subtable(&[0, 2], 0).is_none());
        let data = mark_ligature_subtable();
        let mut malformed = data.clone();
        malformed[6..8].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed[6..8].copy_from_slice(&257_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed[28..30].copy_from_slice(&1_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed[30..32].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed[50..52].copy_from_slice(&3_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed[52..54].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());
        let mut malformed = data.clone();
        malformed.truncate(60);
        assert!(parse_mark_ligature_subtable(&malformed, 0).is_none());

        let mut extension = Vec::new();
        push_u16(&mut extension, 9);
        push_u16(&mut extension, 0);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 8);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 6);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&data);
        assert!(parse_mark_feature_lookup(&extension, 0).is_none());
        extension[10..12].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_mark_feature_lookup(&extension, 0).is_none());
    }

    #[test]
    fn malformed_mark_tables_are_rejected() {
        assert!(parse_anchor(&[0, 4, 0, 0, 0, 0], 0).is_none());
        assert_eq!(
            parse_anchor(&[0, 2, 0, 5, 255, 250], 0).unwrap(),
            Anchor { x: 5, y: -6 }
        );
        assert!(parse_mark_attachment_subtable(&[0, 2], 0).is_none());
        let zero_classes = [0, 1, 0, 12, 0, 16, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0];
        assert!(parse_mark_attachment_subtable(&zero_classes, 0).is_none());
        let too_many_classes = [0, 1, 0, 12, 0, 16, 1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0];
        assert!(parse_mark_attachment_subtable(&too_many_classes, 0).is_none());
        assert!(parse_mark_base_lookup(&[0, 4, 0, 1, 0, 1, 0, 10], 0).is_none());
        assert!(parse_mark_mark_lookup(&[0, 6, 0, 1, 0, 1, 0, 10], 0).is_none());
        let wrong_extension = [0, 9, 0, 0, 0, 1, 0, 8, 0, 1, 0, 3, 0, 0, 0, 0];
        assert!(parse_mark_base_lookup(&wrong_extension, 0).is_none());
        assert!(parse_mark_mark_lookup(&wrong_extension, 0).is_none());
        let cross_extension = [0, 9, 0, 0, 0, 1, 0, 8, 0, 1, 0, 4, 0, 0, 0, 0];
        assert!(parse_mark_mark_lookup(&cross_extension, 0).is_none());
    }

    #[test]
    fn malformed_ligature_tables_are_rejected() {
        assert!(parse_ligature_subtable(&[0, 2], 0, 100).is_none());
        assert!(parse_gsub_lookup(&[0, 4, 0, 1, 0, 1, 0, 10], 0, 100).is_none());
        let component_count_one = [
            0, 1, 0, 16, 0, 1, 0, 8, 0, 1, 0, 4, 0, 5, 0, 1, 0, 1, 0, 1, 0, 3,
        ];
        assert!(parse_ligature_subtable(&component_count_one, 0, 100).is_none());
        let output_outside_font = [
            0, 1, 0, 16, 0, 1, 0, 8, 0, 1, 0, 4, 0, 100, 0, 2, 0, 1, 0, 1, 0, 1, 0, 3,
        ];
        assert!(parse_ligature_subtable(&output_outside_font, 0, 100).is_none());
        let too_many_components = [
            0, 1, 0, 16, 0, 1, 0, 8, 0, 1, 0, 4, 0, 5, 0, 33, 0, 1, 0, 1, 0, 1, 0, 3,
        ];
        assert!(parse_ligature_subtable(&too_many_components, 0, 100).is_none());
    }

    #[test]
    fn script_selection_and_fallback_are_deterministic() {
        assert_eq!(script_tag("AV"), *b"latn");
        assert_eq!(script_tag("123 ΑΥ"), *b"grek");
        assert_eq!(script_tag("То"), *b"cyrl");
        assert_eq!(script_tag("אב"), *b"hebr");
        assert_eq!(script_tag("123"), *b"DFLT");
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let hebrew = font.shape_text("אב");
        let expected: Vec<_> = "אב"
            .chars()
            .map(|character| i64::from(font.glyph(character).unwrap().advance))
            .collect();
        assert_eq!(advances(&hebrew), expected);
        assert!(
            !hebrew.adjusted,
            "hebr has no kern feature in the bundled font"
        );
    }

    #[test]
    fn malformed_coverage_and_value_formats_are_rejected() {
        assert!(ValueFormat::parse(0x0100).is_none());
        assert_eq!(ValueFormat::parse(0x0085).unwrap().size, 6);
        assert!(parse_coverage(&[0, 1, 0, 2, 0, 5, 0, 5], 0).is_none());
        assert!(parse_class_def(&[0, 2, 0, 1, 0, 9, 0, 3, 0, 1], 0).is_none());
    }

    fn push_u16(data: &mut Vec<u8>, value: u16) {
        data.extend_from_slice(&value.to_be_bytes());
    }

    fn push_i16(data: &mut Vec<u8>, value: i16) {
        data.extend_from_slice(&value.to_be_bytes());
    }

    fn push_coverage(data: &mut Vec<u8>, glyphs: &[u16]) {
        push_u16(data, 1);
        push_u16(data, glyphs.len() as u16);
        for &glyph in glyphs {
            push_u16(data, glyph);
        }
    }

    fn single_format2_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 2);
        push_u16(&mut data, 10);
        push_u16(&mut data, 2);
        push_u16(&mut data, 3);
        push_u16(&mut data, 4);
        push_coverage(&mut data, &[1, 2]);
        data
    }

    fn multiple_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, 14);
        push_u16(&mut data, 1);
        push_u16(&mut data, 8);
        push_u16(&mut data, 2);
        push_u16(&mut data, 5);
        push_u16(&mut data, 6);
        push_coverage(&mut data, &[4]);
        data
    }

    fn alternate_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, 14);
        push_u16(&mut data, 1);
        push_u16(&mut data, 8);
        push_u16(&mut data, 2);
        push_u16(&mut data, 7);
        push_u16(&mut data, 8);
        push_coverage(&mut data, &[4]);
        data
    }

    #[test]
    fn gsub_single_multiple_alternate_subtables_parse_and_reject_bad_outputs() {
        let single = parse_single_subtable(&single_format2_subtable(), 0, 10).unwrap();
        assert_eq!(single.substitutes, vec![3, 4]);
        assert_eq!(single.coverage.index(1), Some(0));
        assert_eq!(single.coverage.index(2), Some(1));

        let mut bad_single = single_format2_subtable();
        bad_single[8..10].copy_from_slice(&10_u16.to_be_bytes());
        assert!(parse_single_subtable(&bad_single, 0, 10).is_none());
        let mut zero_single = single_format2_subtable();
        zero_single[6..8].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_single_subtable(&zero_single, 0, 10).is_none());

        let mut format1 = Vec::new();
        push_u16(&mut format1, 1);
        push_u16(&mut format1, 6);
        push_i16(&mut format1, -1);
        push_coverage(&mut format1, &[2]);
        let parsed = parse_single_subtable(&format1, 0, 10).unwrap();
        assert_eq!(parsed.substitutes, vec![1]);
        let mut bad_format1 = format1.clone();
        bad_format1[4..6].copy_from_slice(&(-2_i16).to_be_bytes());
        assert!(parse_single_subtable(&bad_format1, 0, 10).is_none());

        let multiple = parse_multiple_subtable(&multiple_subtable(), 0, 10).unwrap();
        assert_eq!(multiple.sequences, vec![vec![5, 6]]);
        let mut bad_multiple = multiple_subtable();
        bad_multiple[8..10].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_multiple_subtable(&bad_multiple, 0, 10).is_none());
        let mut out_of_range = multiple_subtable();
        out_of_range[10..12].copy_from_slice(&10_u16.to_be_bytes());
        assert!(parse_multiple_subtable(&out_of_range, 0, 10).is_none());

        let alternate = parse_alternate_subtable(&alternate_subtable(), 0, 10).unwrap();
        assert_eq!(alternate.alternates, vec![vec![7, 8]]);
        let mut bad_alternate = alternate_subtable();
        bad_alternate[8..10].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_alternate_subtable(&bad_alternate, 0, 10).is_none());
        let mut zero_alternate = alternate_subtable();
        zero_alternate[10..12].copy_from_slice(&0_u16.to_be_bytes());
        assert!(parse_alternate_subtable(&zero_alternate, 0, 10).is_none());
    }

    fn contextual_format2_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 2);
        push_u16(&mut data, 12);
        push_u16(&mut data, 18);
        push_u16(&mut data, 2);
        push_u16(&mut data, 0);
        push_u16(&mut data, 30);
        push_coverage(&mut data, &[3]);
        push_u16(&mut data, 1);
        push_u16(&mut data, 3);
        push_u16(&mut data, 3);
        for class in [1_u16, 0, 1] {
            push_u16(&mut data, class);
        }
        push_u16(&mut data, 1);
        push_u16(&mut data, 4);
        push_u16(&mut data, 2);
        push_u16(&mut data, 1);
        push_u16(&mut data, 1);
        push_u16(&mut data, 0);
        push_u16(&mut data, 1);
        data
    }

    fn contextual_format3_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 3);
        push_u16(&mut data, 2);
        push_u16(&mut data, 1);
        push_u16(&mut data, 14);
        push_u16(&mut data, 20);
        push_u16(&mut data, 1);
        push_u16(&mut data, 2);
        push_coverage(&mut data, &[3]);
        push_coverage(&mut data, &[5]);
        data
    }

    fn chaining_format1_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, 30);
        push_u16(&mut data, 1);
        push_u16(&mut data, 8);
        push_u16(&mut data, 1);
        push_u16(&mut data, 4);
        push_u16(&mut data, 1);
        push_u16(&mut data, 2);
        push_u16(&mut data, 2);
        push_u16(&mut data, 5);
        push_u16(&mut data, 1);
        push_u16(&mut data, 6);
        push_u16(&mut data, 1);
        push_u16(&mut data, 0);
        push_u16(&mut data, 3);
        push_coverage(&mut data, &[3]);
        data
    }

    fn chaining_format2_subtable() -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 2);
        push_u16(&mut data, 16);
        push_u16(&mut data, 22);
        push_u16(&mut data, 30);
        push_u16(&mut data, 42);
        push_u16(&mut data, 2);
        push_u16(&mut data, 0);
        push_u16(&mut data, 50);
        push_coverage(&mut data, &[3]);
        for (start, count, classes) in [
            (2_u16, 1_u16, vec![1_u16]),
            (3, 3, vec![1, 0, 1]),
            (6, 1, vec![1]),
        ] {
            push_u16(&mut data, 1);
            push_u16(&mut data, start);
            push_u16(&mut data, count);
            for class in classes {
                push_u16(&mut data, class);
            }
        }
        push_u16(&mut data, 1);
        push_u16(&mut data, 4);
        push_u16(&mut data, 1);
        push_u16(&mut data, 1);
        push_u16(&mut data, 2);
        push_u16(&mut data, 1);
        push_u16(&mut data, 1);
        push_u16(&mut data, 1);
        push_u16(&mut data, 1);
        push_u16(&mut data, 0);
        push_u16(&mut data, 4);
        data
    }

    #[test]
    fn gsub_contextual_and_chaining_formats_parse_and_match() {
        let contextual2 = parse_contextual_subtable(&contextual_format2_subtable(), 0, 10).unwrap();
        let glyphs = [
            SegmentGlyph {
                id: 3,
                advance: 1,
                byte_start: 0,
                byte_len: 1,
                substituted: false,
                combining_class: 0,
                ligature: LigatureInfo::default(),
            },
            SegmentGlyph {
                id: 5,
                advance: 1,
                byte_start: 1,
                byte_len: 1,
                substituted: false,
                combining_class: 0,
                ligature: LigatureInfo::default(),
            },
        ];
        let filter = LookupFilter::new(None, LookupFlags::default());
        let (records, positions) = match_contextual(&contextual2, &glyphs, 0, filter).unwrap();
        assert_eq!(positions, vec![0, 1]);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].lookup_index, 1);
        let contextual3 = parse_contextual_subtable(&contextual_format3_subtable(), 0, 10).unwrap();
        let (records, positions) = match_contextual(&contextual3, &glyphs, 0, filter).unwrap();
        assert_eq!(positions, vec![0, 1]);
        assert_eq!(records[0].sequence_index, 1);
        assert_eq!(records[0].lookup_index, 2);

        let chaining_glyphs = [
            SegmentGlyph {
                id: 2,
                advance: 1,
                byte_start: 0,
                byte_len: 1,
                substituted: false,
                combining_class: 0,
                ligature: LigatureInfo::default(),
            },
            glyphs[0],
            glyphs[1],
            SegmentGlyph {
                id: 6,
                advance: 1,
                byte_start: 3,
                byte_len: 1,
                substituted: false,
                combining_class: 0,
                ligature: LigatureInfo::default(),
            },
        ];
        let chaining1 = parse_chaining_subtable(&chaining_format1_subtable(), 0, 10).unwrap();
        let (records, positions) = match_chaining(&chaining1, &chaining_glyphs, 1, filter).unwrap();
        assert_eq!(positions, vec![1, 2]);
        assert_eq!(records[0].lookup_index, 3);
        let chaining2 = parse_chaining_subtable(&chaining_format2_subtable(), 0, 10).unwrap();
        let (records, positions) = match_chaining(&chaining2, &chaining_glyphs, 1, filter).unwrap();
        assert_eq!(positions, vec![1, 2]);
        assert_eq!(records[0].lookup_index, 4);
    }

    #[test]
    fn gsub_extension_lookup_parses_wrapped_single_and_contextual_subtables() {
        let single = single_format2_subtable();
        let mut extension = Vec::new();
        push_u16(&mut extension, 7);
        push_u16(&mut extension, 0);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 8);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 1);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&single);
        let lookup = parse_gsub_lookup(&extension, 0, 10).unwrap();
        assert!(matches!(
            lookup.subtables.as_slice(),
            [GsubSubtable::Single(_)]
        ));

        let contextual = contextual_format3_subtable();
        let mut extension = Vec::new();
        push_u16(&mut extension, 7);
        push_u16(&mut extension, 0);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 8);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 5);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&contextual);
        let lookup = parse_gsub_lookup(&extension, 0, 10).unwrap();
        assert!(matches!(
            lookup.subtables.as_slice(),
            [GsubSubtable::Contextual(_)]
        ));
    }

    #[test]
    fn gsub_default_feature_selection_includes_required_feature() {
        let mut script_list = Vec::new();
        push_u16(&mut script_list, 1);
        script_list.extend_from_slice(b"latn");
        push_u16(&mut script_list, 8);
        push_u16(&mut script_list, 4);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, 4);
        push_u16(&mut script_list, 4);
        for index in [0_u16, 1, 2, 3] {
            push_u16(&mut script_list, index);
        }
        let features = vec![
            (*b"liga", vec![2]),
            (*b"dlig", vec![3]),
            (*b"ccmp", vec![0]),
            (*b"calt", vec![1]),
            (*b"ss01", vec![4]),
        ];
        let scripts = parse_scripts(&script_list, 0, &features, &GSUB_DEFAULT_FEATURES).unwrap();
        assert_eq!(scripts[0].tag, *b"latn");
        assert_eq!(scripts[0].lookups, vec![0, 1, 2, 4]);
    }

    fn class_def(entries: &[(u16, u16)]) -> ClassDef {
        let mut entries = entries.to_vec();
        entries.sort_unstable_by_key(|&(glyph, _)| glyph);
        let mut ranges: Vec<(u16, u16, u16)> = Vec::new();
        for (glyph, class) in entries {
            if let Some((_, end, last_class)) = ranges.last_mut()
                && *last_class == class
                && *end + 1 == glyph
            {
                *end = glyph;
            } else {
                ranges.push((glyph, glyph, class));
            }
        }
        ClassDef::Ranges(ranges)
    }

    fn test_segment(font: &Font<'_>, character: char, byte_start: usize) -> SegmentGlyph {
        let glyph = font.glyph(character).unwrap();
        SegmentGlyph {
            id: glyph.id,
            advance: i64::from(glyph.advance),
            byte_start,
            byte_len: character.len_utf8(),
            substituted: false,
            combining_class: 0,
            ligature: LigatureInfo::default(),
        }
    }

    #[test]
    fn gsub_contextual_application_handles_formats_two_three_and_expansion() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_a = font.glyph('A').unwrap().id;
        let id_b = font.glyph('B').unwrap().id;
        let id_c = font.glyph('C').unwrap().id;
        let id_d = font.glyph('D').unwrap().id;
        let single = SingleSubtable {
            coverage: Coverage::Glyphs(vec![id_b]),
            substitutes: vec![id_c],
        };
        let multiple = MultipleSubtable {
            coverage: Coverage::Glyphs(vec![id_d]),
            sequences: vec![vec![id_a, id_b]],
        };
        let contextual2 = ContextualSubtable {
            kind: ContextualKind::Format2 {
                coverage: Coverage::Glyphs(vec![id_b]),
                classes: class_def(&[(id_b, 1), (id_d, 1)]),
                sets: vec![
                    None,
                    Some(vec![ContextRule {
                        input: vec![1],
                        records: vec![LookupRecord {
                            sequence_index: 0,
                            lookup_index: 0,
                        }],
                    }]),
                ],
                set_count: 2,
            },
        };
        let contextual3 = ContextualSubtable {
            kind: ContextualKind::Format3 {
                input: vec![Coverage::Glyphs(vec![id_b]), Coverage::Glyphs(vec![id_d])],
                records: vec![
                    LookupRecord {
                        sequence_index: 0,
                        lookup_index: 0,
                    },
                    LookupRecord {
                        sequence_index: 1,
                        lookup_index: 1,
                    },
                ],
            },
        };
        let gsub = GsubData {
            gdef: None,
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0, 1, 2, 3],
            }],
            lookups: vec![
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Single(single)],
                }),
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Multiple(multiple)],
                }),
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Contextual(contextual2)],
                }),
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Contextual(contextual3)],
                }),
            ],
        };
        let mut glyphs = vec![test_segment(&font, 'B', 0), test_segment(&font, 'D', 1)];
        let mut state = GsubState::default();
        apply_lookup(&font, &gsub, 2, &mut glyphs, &mut state);
        assert!(state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_c, id_d]
        );

        let mut glyphs = vec![test_segment(&font, 'B', 0), test_segment(&font, 'D', 1)];
        let mut state = GsubState::default();
        apply_lookup(&font, &gsub, 3, &mut glyphs, &mut state);
        assert!(state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_c, id_a, id_b]
        );
        assert_eq!(
            glyphs
                .iter()
                .map(|glyph| (glyph.byte_start, glyph.byte_len))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 1), (1, 1)]
        );
    }

    #[test]
    fn gsub_chaining_application_handles_formats_one_and_two() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_a = font.glyph('A').unwrap().id;
        let id_b = font.glyph('B').unwrap().id;
        let id_c = font.glyph('C').unwrap().id;
        let id_d = font.glyph('D').unwrap().id;
        let id_e = font.glyph('E').unwrap().id;
        let single = SingleSubtable {
            coverage: Coverage::Glyphs(vec![id_b]),
            substitutes: vec![id_c],
        };
        let chaining1 = ChainingSubtable {
            kind: ChainingKind::Format1 {
                coverage: Coverage::Glyphs(vec![id_b]),
                sets: vec![vec![ChainRule {
                    backtrack: vec![id_a],
                    input: vec![id_d],
                    lookahead: vec![id_e],
                    records: vec![LookupRecord {
                        sequence_index: 0,
                        lookup_index: 0,
                    }],
                }]],
            },
        };
        let chaining2 = ChainingSubtable {
            kind: ChainingKind::Format2 {
                coverage: Coverage::Glyphs(vec![id_b]),
                backtrack_classes: class_def(&[(id_a, 1)]),
                input_classes: class_def(&[(id_b, 1), (id_d, 1)]),
                lookahead_classes: class_def(&[(id_e, 1)]),
                sets: vec![
                    None,
                    Some(vec![ChainRule {
                        backtrack: vec![1],
                        input: vec![1],
                        lookahead: vec![1],
                        records: vec![LookupRecord {
                            sequence_index: 0,
                            lookup_index: 0,
                        }],
                    }]),
                ],
                set_count: 2,
            },
        };
        let gsub = GsubData {
            gdef: None,
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0, 1, 2],
            }],
            lookups: vec![
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Single(single)],
                }),
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Chaining(chaining1)],
                }),
                Some(GsubLookup {
                    flags: LookupFlags::default(),
                    subtables: vec![GsubSubtable::Chaining(chaining2)],
                }),
            ],
        };
        for lookup_index in [1, 2] {
            let mut glyphs = vec![
                test_segment(&font, 'A', 0),
                test_segment(&font, 'B', 1),
                test_segment(&font, 'D', 2),
                test_segment(&font, 'E', 3),
            ];
            let mut state = GsubState::default();
            apply_lookup(&font, &gsub, lookup_index, &mut glyphs, &mut state);
            assert!(state.adjusted);
            assert_eq!(
                glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
                vec![id_a, id_c, id_d, id_e]
            );
        }
    }

    #[test]
    fn gdef_table_parsing_reads_classes_sets_and_rejects_malformed_data() {
        let mut glyph_classes = Vec::new();
        push_u16(&mut glyph_classes, 2);
        push_u16(&mut glyph_classes, 2);
        for (start, end, class) in [(2_u16, 4_u16, 1_u16), (5, 6, 3)] {
            push_u16(&mut glyph_classes, start);
            push_u16(&mut glyph_classes, end);
            push_u16(&mut glyph_classes, class);
        }
        let mut mark_attach = Vec::new();
        push_u16(&mut mark_attach, 2);
        push_u16(&mut mark_attach, 1);
        push_u16(&mut mark_attach, 5);
        push_u16(&mut mark_attach, 5);
        push_u16(&mut mark_attach, 2);
        let set0 = [1_u16, 1, 5];
        let set1 = [1_u16, 2, 6, 7];
        let mut mark_sets = Vec::new();
        push_u16(&mut mark_sets, 1);
        push_u16(&mut mark_sets, 2);
        mark_sets.extend_from_slice(&12_u32.to_be_bytes());
        mark_sets.extend_from_slice(&18_u32.to_be_bytes());
        for &value in set0.iter().chain(set1.iter()) {
            push_u16(&mut mark_sets, value);
        }
        let glyph_offset = 14_usize;
        let attach_offset = glyph_offset + glyph_classes.len();
        let sets_offset = attach_offset + mark_attach.len();
        let mut table = Vec::new();
        push_u16(&mut table, 1);
        push_u16(&mut table, 2);
        push_u16(&mut table, glyph_offset as u16);
        push_u16(&mut table, 0);
        push_u16(&mut table, 0);
        push_u16(&mut table, attach_offset as u16);
        push_u16(&mut table, sets_offset as u16);
        table.extend_from_slice(&glyph_classes);
        table.extend_from_slice(&mark_attach);
        table.extend_from_slice(&mark_sets);
        let gdef = parse_gdef_table(&table).unwrap();
        assert_eq!(gdef.glyph_class(2), 1);
        assert_eq!(gdef.glyph_class(4), 1);
        assert_eq!(gdef.glyph_class(5), 3);
        assert_eq!(gdef.glyph_class(7), 0);
        assert!(gdef.is_mark(6));
        assert!(!gdef.is_mark(2));
        assert_eq!(gdef.mark_attach_class(5), 2);
        assert_eq!(gdef.mark_attach_class(6), 0);
        assert!(gdef.mark_in_set(0, 5));
        assert!(!gdef.mark_in_set(0, 6));
        assert!(gdef.mark_in_set(1, 6));
        assert!(gdef.mark_in_set(1, 7));
        assert!(!gdef.mark_in_set(2, 5));

        assert!(parse_gdef_table(&[]).is_none());
        let mut wrong_major = table.clone();
        wrong_major[0..2].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_gdef_table(&wrong_major).is_none());
        let mut wrong_minor = table.clone();
        wrong_minor[2..4].copy_from_slice(&4_u16.to_be_bytes());
        assert!(parse_gdef_table(&wrong_minor).is_none());
        let mut truncated = table[..12].to_vec();
        truncated[2..4].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_gdef_table(&truncated).is_none());

        let mut bad_glyph_class = table.clone();
        let class_field = glyph_offset + 2 + 2 + 4;
        bad_glyph_class[class_field..class_field + 2].copy_from_slice(&5_u16.to_be_bytes());
        assert!(parse_gdef_table(&bad_glyph_class).is_none());
        let mut bad_attach_class = table.clone();
        let attach_class_field = attach_offset + 2 + 2 + 4;
        bad_attach_class[attach_class_field..attach_class_field + 2]
            .copy_from_slice(&256_u16.to_be_bytes());
        assert!(parse_gdef_table(&bad_attach_class).is_none());
        let mut bad_set_format = table.clone();
        bad_set_format[sets_offset..sets_offset + 2].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_gdef_table(&bad_set_format).is_none());
        let mut bad_set_offset = table.clone();
        bad_set_offset[sets_offset + 4..sets_offset + 8].copy_from_slice(&1000_u32.to_be_bytes());
        assert!(parse_gdef_table(&bad_set_offset).is_none());
    }

    #[test]
    fn lookup_header_parsing_reads_mark_filtering_set() {
        let mut header = Vec::new();
        push_u16(&mut header, 1);
        push_u16(&mut header, 0x00B2);
        push_u16(&mut header, 1);
        push_u16(&mut header, 10);
        push_u16(&mut header, 7);
        let (lookup_type, flags, offsets) = parse_lookup_header(&header, 0).unwrap();
        assert_eq!(lookup_type, 1);
        assert_eq!(flags.raw, 0x00B2);
        assert_eq!(flags.mark_filtering_set, Some(7));
        assert_eq!(offsets, vec![10]);
        assert!(parse_lookup_header(&header[..8], 0).is_none());

        let mut plain = Vec::new();
        push_u16(&mut plain, 4);
        push_u16(&mut plain, 0);
        push_u16(&mut plain, 1);
        push_u16(&mut plain, 10);
        let (_, flags, offsets) = parse_lookup_header(&plain, 0).unwrap();
        assert_eq!(flags.raw, 0);
        assert_eq!(flags.mark_filtering_set, None);
        assert_eq!(offsets, vec![10]);
    }

    #[test]
    fn lookup_filters_respect_gdef_classes_sets_and_attachment_types() {
        let gdef = GdefData {
            glyph_classes: class_def(&[(2, 1), (3, 2), (4, 3), (5, 4), (6, 3), (7, 3)]),
            mark_attach_classes: class_def(&[(4, 1), (6, 2), (7, 0)]),
            mark_glyph_sets: vec![Coverage::Glyphs(vec![4]), Coverage::Glyphs(vec![6])],
        };
        let filter = |raw: u16, set: Option<u16>| {
            LookupFilter::new(
                Some(&gdef),
                LookupFlags {
                    raw,
                    mark_filtering_set: set,
                },
            )
        };
        let ignore_base = filter(LOOKUP_FLAG_IGNORE_BASE_GLYPHS, None);
        assert!(ignore_base.ignores(2));
        assert!(!ignore_base.ignores(3));
        assert!(!ignore_base.ignores(4));
        assert!(!ignore_base.ignores(5));
        assert!(!ignore_base.ignores(9));

        let ignore_ligatures = filter(LOOKUP_FLAG_IGNORE_LIGATURES, None);
        assert!(ignore_ligatures.ignores(3));
        assert!(!ignore_ligatures.ignores(2));

        let ignore_marks = filter(LOOKUP_FLAG_IGNORE_MARKS, None);
        for glyph in [4, 6, 7] {
            assert!(ignore_marks.ignores(glyph));
        }
        for glyph in [2, 3, 5, 9] {
            assert!(!ignore_marks.ignores(glyph));
        }

        let all_ignores = filter(
            LOOKUP_FLAG_IGNORE_BASE_GLYPHS
                | LOOKUP_FLAG_IGNORE_LIGATURES
                | LOOKUP_FLAG_IGNORE_MARKS,
            None,
        );
        assert!(all_ignores.ignores(2));
        assert!(all_ignores.ignores(3));
        assert!(all_ignores.ignores(4));
        assert!(!all_ignores.ignores(5), "component class is not skipped");

        let attach_type = filter(2 << 8, None);
        assert!(attach_type.ignores(4));
        assert!(attach_type.ignores(7));
        assert!(!attach_type.ignores(6));
        assert!(!attach_type.ignores(2));

        let filtering_set0 = filter(LOOKUP_FLAG_USE_MARK_FILTERING_SET, Some(0));
        assert!(!filtering_set0.ignores(4));
        assert!(filtering_set0.ignores(6));
        assert!(filtering_set0.ignores(7));

        let ignore_marks_supersedes = filter(
            LOOKUP_FLAG_IGNORE_MARKS | LOOKUP_FLAG_USE_MARK_FILTERING_SET,
            Some(0),
        );
        assert!(ignore_marks_supersedes.ignores(4));

        let filtering_set_supersedes_type =
            filter(LOOKUP_FLAG_USE_MARK_FILTERING_SET | (2 << 8), Some(0));
        assert!(!filtering_set_supersedes_type.ignores(4));
        assert!(filtering_set_supersedes_type.ignores(6));

        let invalid_set = filter(LOOKUP_FLAG_USE_MARK_FILTERING_SET, Some(9));
        for glyph in [4, 6, 7] {
            assert!(invalid_set.ignores(glyph));
        }
        let missing_set = filter(LOOKUP_FLAG_USE_MARK_FILTERING_SET, None);
        assert!(missing_set.ignores(4));
        let no_gdef = LookupFilter::new(
            None,
            LookupFlags {
                raw: 0xFFFE,
                mark_filtering_set: Some(0),
            },
        );
        assert!(!no_gdef.ignores(2));
        assert!(!no_gdef.ignores(4));
    }

    #[test]
    fn ligature_ignore_marks_preserves_and_groups_skipped_marks() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_a = font.glyph('A').unwrap().id;
        let id_b = font.glyph('B').unwrap().id;
        let id_c = font.glyph('C').unwrap().id;
        let mark = '\u{0301}';
        let id_mark = font.glyph(mark).unwrap().id;
        let gdef = GdefData {
            glyph_classes: class_def(&[(id_a, 1), (id_b, 1), (id_c, 2), (id_mark, 3)]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: Vec::new(),
        };
        let ligature = || {
            GsubSubtable::Ligature(LigatureSubtable {
                coverage: Coverage::Glyphs(vec![id_a]),
                sets: vec![vec![LigatureRule {
                    output: id_c,
                    components: vec![id_b],
                }]],
            })
        };
        let mut glyphs = vec![
            test_segment(&font, 'A', 0),
            test_segment(&font, mark, 1),
            test_segment(&font, 'B', 3),
        ];
        let flagged = GsubData {
            gdef: Some(gdef),
            scripts: Vec::new(),
            lookups: vec![Some(GsubLookup {
                flags: LookupFlags {
                    raw: LOOKUP_FLAG_IGNORE_MARKS,
                    mark_filtering_set: None,
                },
                subtables: vec![ligature()],
            })],
        };
        let mut state = GsubState::default();
        apply_lookup(&font, &flagged, 0, &mut glyphs, &mut state);
        assert!(state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_c, id_mark],
            "ligature replaces the first component and keeps skipped marks grouped after it"
        );
        assert_eq!(
            glyphs
                .iter()
                .map(|glyph| (glyph.byte_start, glyph.byte_len))
                .collect::<Vec<_>>(),
            vec![(0, 4), (1, 2)]
        );

        let mut glyphs = vec![
            test_segment(&font, 'A', 0),
            test_segment(&font, mark, 1),
            test_segment(&font, 'B', 3),
        ];
        let unflagged = GsubData {
            gdef: None,
            scripts: Vec::new(),
            lookups: vec![Some(GsubLookup {
                flags: LookupFlags::default(),
                subtables: vec![ligature()],
            })],
        };
        let mut state = GsubState::default();
        apply_lookup(&font, &unflagged, 0, &mut glyphs, &mut state);
        assert!(!state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_a, id_mark, id_b]
        );
    }

    #[test]
    fn gdef_mark_classes_skip_uncovered_marks_and_filter_attachment() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_q = font.glyph('q').unwrap().id;
        let acute = '\u{0301}';
        let cedilla = '\u{0327}';
        let id_acute = font.glyph(acute).unwrap().id;
        let id_cedilla = font.glyph(cedilla).unwrap().id;
        let gdef = GdefData {
            glyph_classes: class_def(&[(id_q, 1), (id_acute, 3), (id_cedilla, 3)]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: Vec::new(),
        };
        let lookup = |flags: LookupFlags| MarkLookup {
            flags,
            subtables: vec![MarkSubtable::Base(MarkAttachmentSubtable {
                mark_coverage: Coverage::Glyphs(vec![id_acute]),
                base_coverage: Coverage::Glyphs(vec![id_q]),
                marks: vec![MarkRecord {
                    class: 0,
                    anchor: Anchor { x: 0, y: 0 },
                }],
                bases: vec![vec![Some(Anchor { x: 100, y: 200 })]],
            })],
        };
        let glyphs = vec![
            test_segment(&font, 'q', 0),
            test_segment(&font, cedilla, 1),
            test_segment(&font, acute, 3),
        ];
        let mut placements = vec![0_i64; glyphs.len()];
        let mut y_placements = vec![0_i64; glyphs.len()];
        let advances = vec![0_i64; glyphs.len()];
        let mut adjusted = false;
        apply_mark_lookup(
            &lookup(LookupFlags::default()),
            Some(&gdef),
            &glyphs,
            &mut placements,
            &mut y_placements,
            &advances,
            &mut adjusted,
        );
        assert!(adjusted);
        let pen_delta = i64::from(font.glyph('q').unwrap().advance)
            + i64::from(font.glyph(cedilla).unwrap().advance);
        assert_eq!(placements[2], 100 - pen_delta);
        assert_eq!(y_placements[2], 200);
        assert_eq!(placements[1], 0);

        let filtered_gdef = GdefData {
            glyph_classes: class_def(&[(id_q, 1), (id_acute, 3), (id_cedilla, 3)]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: vec![Coverage::Glyphs(vec![id_cedilla])],
        };
        let mut placements = vec![0_i64; glyphs.len()];
        let mut y_placements = vec![0_i64; glyphs.len()];
        let mut adjusted = false;
        apply_mark_lookup(
            &lookup(LookupFlags {
                raw: LOOKUP_FLAG_USE_MARK_FILTERING_SET,
                mark_filtering_set: Some(0),
            }),
            Some(&filtered_gdef),
            &glyphs,
            &mut placements,
            &mut y_placements,
            &advances,
            &mut adjusted,
        );
        assert!(!adjusted);
        assert_eq!(placements, vec![0, 0, 0]);
        assert_eq!(y_placements, vec![0, 0, 0]);
    }

    #[test]
    fn mark_mark_filtering_skips_ignored_marks_when_finding_previous_mark() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let grave = '\u{0300}';
        let acute = '\u{0301}';
        let id_grave = font.glyph(grave).unwrap().id;
        let id_acute = font.glyph(acute).unwrap().id;
        let gdef = GdefData {
            glyph_classes: class_def(&[
                (font.glyph('q').unwrap().id, 1),
                (id_grave, 3),
                (id_acute, 3),
            ]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: vec![Coverage::Glyphs(vec![id_grave])],
        };
        let lookup = MarkAttachmentLookup {
            flags: LookupFlags {
                raw: LOOKUP_FLAG_USE_MARK_FILTERING_SET,
                mark_filtering_set: Some(0),
            },
            subtables: vec![MarkAttachmentSubtable {
                mark_coverage: Coverage::Glyphs(vec![id_grave]),
                base_coverage: Coverage::Glyphs(vec![id_grave]),
                marks: vec![MarkRecord {
                    class: 0,
                    anchor: Anchor { x: 10, y: 0 },
                }],
                bases: vec![vec![Some(Anchor { x: 210, y: 640 })]],
            }],
        };
        let glyphs = vec![
            test_segment(&font, 'q', 0),
            test_segment(&font, grave, 1),
            test_segment(&font, acute, 3),
            test_segment(&font, grave, 5),
        ];
        let mut placements = vec![0_i64, -50, 0, 0];
        let mut y_placements = vec![0_i64, 700, 0, 0];
        let advances = vec![0_i64; glyphs.len()];
        let mut adjusted = false;
        apply_mark_mark(
            &lookup,
            Some(&gdef),
            &glyphs,
            &mut placements,
            &mut y_placements,
            &advances,
            &mut adjusted,
        );
        assert!(adjusted);
        assert_eq!(placements, vec![0, -50, 0, 150]);
        assert_eq!(y_placements, vec![0, 700, 0, 1340]);
    }

    fn reverse_chaining_subtable(
        coverage_glyphs: &[u16],
        backtrack: &[&[u16]],
        lookahead: &[&[u16]],
        substitutes: &[u16],
    ) -> Vec<u8> {
        assert_eq!(coverage_glyphs.len(), substitutes.len());
        let input_coverage = {
            let mut data = Vec::new();
            push_coverage(&mut data, coverage_glyphs);
            data
        };
        let backtrack_coverages = backtrack
            .iter()
            .map(|glyphs| {
                let mut data = Vec::new();
                push_coverage(&mut data, glyphs);
                data
            })
            .collect::<Vec<_>>();
        let lookahead_coverages = lookahead
            .iter()
            .map(|glyphs| {
                let mut data = Vec::new();
                push_coverage(&mut data, glyphs);
                data
            })
            .collect::<Vec<_>>();
        let header_size = 10
            + 2 * backtrack_coverages.len()
            + 2 * lookahead_coverages.len()
            + 2 * substitutes.len();
        let mut cursor = header_size + input_coverage.len();
        let mut backtrack_offsets = Vec::with_capacity(backtrack_coverages.len());
        for coverage in &backtrack_coverages {
            backtrack_offsets.push(cursor);
            cursor += coverage.len();
        }
        let mut lookahead_offsets = Vec::with_capacity(lookahead_coverages.len());
        for coverage in &lookahead_coverages {
            lookahead_offsets.push(cursor);
            cursor += coverage.len();
        }
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, header_size as u16);
        push_u16(&mut data, backtrack_coverages.len() as u16);
        for offset in backtrack_offsets {
            push_u16(&mut data, offset as u16);
        }
        push_u16(&mut data, lookahead_coverages.len() as u16);
        for offset in lookahead_offsets {
            push_u16(&mut data, offset as u16);
        }
        push_u16(&mut data, substitutes.len() as u16);
        for &substitute in substitutes {
            push_u16(&mut data, substitute);
        }
        data.extend_from_slice(&input_coverage);
        for coverage in backtrack_coverages {
            data.extend_from_slice(&coverage);
        }
        for coverage in lookahead_coverages {
            data.extend_from_slice(&coverage);
        }
        data
    }

    fn extension_lookup(flags: u16, subtables: &[(u16, &[u8])]) -> Vec<u8> {
        let wrappers = subtables
            .iter()
            .map(|&(extension_type, subtable)| {
                let mut wrapper = Vec::new();
                push_u16(&mut wrapper, 1);
                push_u16(&mut wrapper, extension_type);
                wrapper.extend_from_slice(&8_u32.to_be_bytes());
                wrapper.extend_from_slice(subtable);
                wrapper
            })
            .collect::<Vec<_>>();
        let header_size = 6 + 2 * wrappers.len();
        let mut offsets = Vec::with_capacity(wrappers.len());
        let mut cursor = header_size;
        for wrapper in &wrappers {
            offsets.push(cursor);
            cursor += wrapper.len();
        }
        let mut data = Vec::new();
        push_u16(&mut data, 7);
        push_u16(&mut data, flags);
        push_u16(&mut data, wrappers.len() as u16);
        for offset in offsets {
            push_u16(&mut data, offset as u16);
        }
        for wrapper in wrappers {
            data.extend_from_slice(&wrapper);
        }
        data
    }

    #[test]
    fn gsub_reverse_chaining_parses_and_rewrites_backwards() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_a = font.glyph('A').unwrap().id;
        let id_b = font.glyph('B').unwrap().id;
        let id_c = font.glyph('C').unwrap().id;
        let id_d = font.glyph('D').unwrap().id;
        let id_e = font.glyph('E').unwrap().id;
        let id_f = font.glyph('F').unwrap().id;
        let id_h = font.glyph('H').unwrap().id;
        let id_i = font.glyph('I').unwrap().id;
        let id_j = font.glyph('J').unwrap().id;

        let mapped =
            reverse_chaining_subtable(&[id_b, id_c], &[&[id_a]], &[&[id_d]], &[id_e, id_f]);
        let parsed = parse_reverse_chaining_subtable(&mapped, 0, 100).unwrap();
        assert_eq!(parsed.substitutes, vec![id_e, id_f]);
        let reverse_order = reverse_chaining_subtable(&[id_j], &[], &[], &[id_i]);
        let lookahead = reverse_chaining_subtable(&[id_h], &[], &[&[id_i]], &[id_f]);
        let lookup = extension_lookup(0, &[(8, &mapped), (8, &reverse_order), (8, &lookahead)]);
        let lookup = parse_gsub_lookup(&lookup, 0, 100).unwrap();
        assert!(lookup.is_reverse());
        let gsub = GsubData {
            gdef: None,
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0],
            }],
            lookups: vec![Some(lookup)],
        };
        let run = |characters: &[char]| {
            let mut glyphs = characters
                .iter()
                .enumerate()
                .map(|(index, &character)| test_segment(&font, character, index))
                .collect::<Vec<_>>();
            let mut state = GsubState::default();
            apply_lookup(&font, &gsub, 0, &mut glyphs, &mut state);
            (
                glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
                state.adjusted,
            )
        };
        assert_eq!(run(&['A', 'B', 'D']).0, vec![id_a, id_e, id_d]);
        assert_eq!(run(&['A', 'C', 'D']).0, vec![id_a, id_f, id_d]);
        assert_eq!(run(&['A', 'B']).0, vec![id_a, id_b]);
        assert_eq!(run(&['B', 'D']).0, vec![id_b, id_d]);
        assert_eq!(run(&['H', 'J']), (vec![id_f, id_i], true));
        assert_eq!(run(&['J']).0, vec![id_i]);
    }

    #[test]
    fn gsub_reverse_chaining_matches_multiple_contexts_and_honors_filters() {
        let font = Font::parse(BUNDLED_FONT).unwrap();
        let id_a = font.glyph('A').unwrap().id;
        let id_b = font.glyph('B').unwrap().id;
        let id_c = font.glyph('C').unwrap().id;
        let id_d = font.glyph('D').unwrap().id;
        let id_e = font.glyph('E').unwrap().id;
        let id_f = font.glyph('F').unwrap().id;
        let mark = '\u{0301}';
        let id_mark = font.glyph(mark).unwrap().id;
        let subtable =
            reverse_chaining_subtable(&[id_d], &[&[id_c], &[id_b]], &[&[id_e], &[id_f]], &[id_a]);
        let lookup = parse_gsub_lookup(&lookup_type8(&subtable, 0), 0, 100).unwrap();
        let gsub = GsubData {
            gdef: None,
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0],
            }],
            lookups: vec![Some(lookup)],
        };
        let mut glyphs = vec![
            test_segment(&font, 'B', 0),
            test_segment(&font, 'C', 1),
            test_segment(&font, 'D', 2),
            test_segment(&font, 'E', 3),
            test_segment(&font, 'F', 4),
        ];
        let mut state = GsubState::default();
        apply_lookup(&font, &gsub, 0, &mut glyphs, &mut state);
        assert!(state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_b, id_c, id_a, id_e, id_f]
        );

        let filtered_subtable = reverse_chaining_subtable(&[id_d], &[&[id_c]], &[&[id_e]], &[id_a]);
        let gdef = GdefData {
            glyph_classes: class_def(&[(id_a, 1), (id_c, 1), (id_d, 1), (id_e, 1), (id_mark, 3)]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: Vec::new(),
        };
        let filtered = GsubData {
            gdef: Some(gdef),
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0],
            }],
            lookups: vec![Some(
                parse_gsub_lookup(
                    &lookup_type8(&filtered_subtable, LOOKUP_FLAG_IGNORE_MARKS),
                    0,
                    100,
                )
                .unwrap(),
            )],
        };
        let mut glyphs = vec![
            test_segment(&font, 'C', 0),
            test_segment(&font, mark, 1),
            test_segment(&font, 'D', 3),
            test_segment(&font, mark, 4),
            test_segment(&font, 'E', 6),
        ];
        let mut state = GsubState::default();
        apply_lookup(&font, &filtered, 0, &mut glyphs, &mut state);
        assert!(state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_c, id_mark, id_a, id_mark, id_e]
        );
        assert_eq!(
            glyphs
                .iter()
                .map(|glyph| (glyph.byte_start, glyph.byte_len))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2), (3, 1), (4, 2), (6, 1)]
        );

        let unfiltered = GsubData {
            gdef: None,
            scripts: vec![ScriptLookups {
                tag: *b"latn",
                lookups: vec![0],
            }],
            lookups: vec![Some(
                parse_gsub_lookup(&lookup_type8(&filtered_subtable, 0), 0, 100).unwrap(),
            )],
        };
        let mut glyphs = vec![
            test_segment(&font, 'C', 0),
            test_segment(&font, mark, 1),
            test_segment(&font, 'D', 3),
            test_segment(&font, mark, 4),
            test_segment(&font, 'E', 6),
        ];
        let mut state = GsubState::default();
        apply_lookup(&font, &unfiltered, 0, &mut glyphs, &mut state);
        assert!(!state.adjusted);
        assert_eq!(
            glyphs.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![id_c, id_mark, id_d, id_mark, id_e]
        );
    }

    fn lookup_type8(subtable: &[u8], flags: u16) -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, 8);
        push_u16(&mut data, flags);
        push_u16(&mut data, 1);
        push_u16(&mut data, 8);
        data.extend_from_slice(subtable);
        data
    }

    #[test]
    fn malformed_reverse_chaining_tables_are_rejected() {
        assert!(parse_reverse_chaining_subtable(&[0, 2], 0, 100).is_none());
        let valid = reverse_chaining_subtable(&[3], &[&[2]], &[&[4]], &[5]);
        let parsed = parse_reverse_chaining_subtable(&valid, 0, 100).unwrap();
        assert_eq!(parsed.backtrack.len(), 1);
        assert_eq!(parsed.lookahead.len(), 1);
        assert_eq!(parsed.substitutes, vec![5]);

        let mut bad_backtrack_count = valid.clone();
        let backtrack_count_index = 4;
        bad_backtrack_count[backtrack_count_index..backtrack_count_index + 2]
            .copy_from_slice(&33_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&bad_backtrack_count, 0, 100).is_none());

        let no_context = reverse_chaining_subtable(&[3], &[], &[], &[5]);
        let lookahead_count_index = 6;
        let mut bad_lookahead_count = no_context.clone();
        bad_lookahead_count[lookahead_count_index..lookahead_count_index + 2]
            .copy_from_slice(&33_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&bad_lookahead_count, 0, 100).is_none());

        let mut bad_count = valid.clone();
        let glyph_count_index = 12;
        bad_count[glyph_count_index..glyph_count_index + 2].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&bad_count, 0, 100).is_none());

        let mut zero_substitute = valid.clone();
        let substitute_index = 14;
        zero_substitute[substitute_index..substitute_index + 2].copy_from_slice(&[0, 0]);
        assert!(parse_reverse_chaining_subtable(&zero_substitute, 0, 100).is_none());

        let mut outside_font = valid.clone();
        outside_font[substitute_index..substitute_index + 2]
            .copy_from_slice(&100_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&outside_font, 0, 100).is_none());

        let mut bad_coverage = valid.clone();
        bad_coverage[2..4].copy_from_slice(&1000_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&bad_coverage, 0, 100).is_none());

        let mut bad_offset = valid.clone();
        bad_offset[10..12].copy_from_slice(&1000_u16.to_be_bytes());
        assert!(parse_reverse_chaining_subtable(&bad_offset, 0, 100).is_none());

        let single = single_format2_subtable();
        let mixed = extension_lookup(0, &[(1, &single), (8, &valid)]);
        assert!(parse_gsub_lookup(&mixed, 0, 10).is_none());
    }

    fn cursive_format1_bytes(glyphs: &[u16], records: &[CursiveRecord]) -> Vec<u8> {
        assert_eq!(glyphs.len(), records.len());
        let mut coverage = Vec::new();
        push_coverage(&mut coverage, glyphs);
        let coverage_offset = 6 + 4 * records.len();
        let anchor_base = coverage_offset + coverage.len();
        let mut anchors = Vec::new();
        let mut offsets = Vec::with_capacity(records.len());
        for record in records {
            let mut entry_offset = 0_u16;
            if let Some(anchor) = record.entry {
                entry_offset = (anchor_base + anchors.len()) as u16;
                push_u16(&mut anchors, 1);
                push_i16(&mut anchors, anchor.x);
                push_i16(&mut anchors, anchor.y);
            }
            let mut exit_offset = 0_u16;
            if let Some(anchor) = record.exit {
                exit_offset = (anchor_base + anchors.len()) as u16;
                push_u16(&mut anchors, 1);
                push_i16(&mut anchors, anchor.x);
                push_i16(&mut anchors, anchor.y);
            }
            offsets.push((entry_offset, exit_offset));
        }
        let mut data = Vec::new();
        push_u16(&mut data, 1);
        push_u16(&mut data, coverage_offset as u16);
        push_u16(&mut data, records.len() as u16);
        for (entry_offset, exit_offset) in offsets {
            push_u16(&mut data, entry_offset);
            push_u16(&mut data, exit_offset);
        }
        data.extend_from_slice(&coverage);
        data.extend_from_slice(&anchors);
        data
    }

    fn cursive_lookup_bytes(lookup_type: u16, flags: u16, subtable: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        push_u16(&mut data, lookup_type);
        push_u16(&mut data, flags);
        push_u16(&mut data, 1);
        push_u16(&mut data, 8);
        data.extend_from_slice(subtable);
        data
    }

    #[test]
    fn cursive_positioning_parses_direct_and_extension_subtables() {
        let records = [
            CursiveRecord {
                entry: Some(Anchor { x: 100, y: -20 }),
                exit: None,
            },
            CursiveRecord {
                entry: None,
                exit: Some(Anchor { x: 300, y: 400 }),
            },
            CursiveRecord {
                entry: Some(Anchor { x: 50, y: 60 }),
                exit: Some(Anchor { x: 0, y: 0 }),
            },
        ];
        let subtable = cursive_format1_bytes(&[10, 12, 14], &records);
        let parsed = parse_cursive_subtable(&subtable, 0).unwrap();
        assert_eq!(parsed.coverage.index(10), Some(0));
        assert_eq!(parsed.coverage.index(12), Some(1));
        assert_eq!(parsed.coverage.index(14), Some(2));
        assert_eq!(parsed.records, records);

        let direct = cursive_lookup_bytes(3, 0x0008, &subtable);
        let parsed = parse_cursive_lookup(&direct, 0).unwrap();
        assert_eq!(parsed.flags.raw, 0x0008);
        assert_eq!(parsed.subtables.len(), 1);
        assert_eq!(parsed.subtables[0].records, records);

        let mut extension = Vec::new();
        push_u16(&mut extension, 9);
        push_u16(&mut extension, 0x0101);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 8);
        push_u16(&mut extension, 1);
        push_u16(&mut extension, 3);
        extension.extend_from_slice(&8_u32.to_be_bytes());
        extension.extend_from_slice(&subtable);
        let parsed = parse_cursive_lookup(&extension, 0).unwrap();
        assert_eq!(parsed.flags.raw, 0x0101);
        assert_eq!(parsed.subtables[0].records, records);
    }

    #[test]
    fn malformed_cursive_tables_are_rejected() {
        let records = [CursiveRecord {
            entry: Some(Anchor { x: 100, y: -20 }),
            exit: Some(Anchor { x: 300, y: 400 }),
        }];
        let valid = cursive_format1_bytes(&[10], &records);
        assert!(parse_cursive_subtable(&[0, 2], 0).is_none());

        let mut wrong_format = valid.clone();
        wrong_format[..2].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&wrong_format, 0).is_none());

        let mut count_mismatch = valid.clone();
        count_mismatch[4..6].copy_from_slice(&2_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&count_mismatch, 0).is_none());

        let mut bad_coverage = valid.clone();
        bad_coverage[2..4].copy_from_slice(&0xFFFF_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&bad_coverage, 0).is_none());

        let mut bad_entry = valid.clone();
        bad_entry[6..8].copy_from_slice(&0xFFFF_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&bad_entry, 0).is_none());

        let mut bad_exit = valid.clone();
        bad_exit[8..10].copy_from_slice(&0xFFFF_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&bad_exit, 0).is_none());

        let entry_offset = usize::from(u16::from_be_bytes([valid[6], valid[7]]));
        let mut bad_anchor = valid.clone();
        bad_anchor[entry_offset..entry_offset + 2].copy_from_slice(&4_u16.to_be_bytes());
        assert!(parse_cursive_subtable(&bad_anchor, 0).is_none());
        assert!(parse_cursive_subtable(&[0, 1, 0, 2, 0, 1], 0).is_none());

        let direct = cursive_lookup_bytes(3, 0, &valid);
        assert!(parse_cursive_lookup(&direct, 0).is_some());
        let wrong_lookup = cursive_lookup_bytes(2, 0, &valid);
        assert!(parse_cursive_lookup(&wrong_lookup, 0).is_none());
        let mut wrong_extension = Vec::new();
        push_u16(&mut wrong_extension, 9);
        push_u16(&mut wrong_extension, 0);
        push_u16(&mut wrong_extension, 1);
        push_u16(&mut wrong_extension, 8);
        push_u16(&mut wrong_extension, 1);
        push_u16(&mut wrong_extension, 4);
        wrong_extension.extend_from_slice(&8_u32.to_be_bytes());
        wrong_extension.extend_from_slice(&valid);
        assert!(parse_cursive_lookup(&wrong_extension, 0).is_none());
    }

    fn cursive_segment(id: u16, advance: i64) -> SegmentGlyph {
        SegmentGlyph {
            id,
            advance,
            byte_start: 0,
            byte_len: 1,
            substituted: false,
            combining_class: 0,
            ligature: LigatureInfo::default(),
        }
    }

    #[test]
    fn cursive_application_updates_advances_offsets_and_chains() {
        let lookup = |flags: u16, glyph_ids: Vec<u16>, records: Vec<CursiveRecord>| CursiveLookup {
            flags: LookupFlags {
                raw: flags,
                mark_filtering_set: None,
            },
            subtables: vec![CursiveSubtable {
                coverage: Coverage::Glyphs(glyph_ids),
                records,
            }],
        };
        let first_records = vec![
            CursiveRecord {
                entry: Some(Anchor { x: 100, y: 50 }),
                exit: Some(Anchor { x: 430, y: 180 }),
            },
            CursiveRecord {
                entry: Some(Anchor { x: 90, y: 110 }),
                exit: Some(Anchor { x: 410, y: 60 }),
            },
            CursiveRecord {
                entry: Some(Anchor { x: 70, y: 20 }),
                exit: Some(Anchor { x: 390, y: 130 }),
            },
            CursiveRecord {
                entry: Some(Anchor { x: 60, y: 90 }),
                exit: None,
            },
            CursiveRecord {
                entry: None,
                exit: Some(Anchor { x: 350, y: 40 }),
            },
        ];
        let first = lookup(0, vec![2, 3, 4, 5, 6], first_records);
        let glyphs = vec![
            cursive_segment(2, 500),
            cursive_segment(3, 510),
            cursive_segment(4, 520),
        ];
        let mut placements = vec![0; 3];
        let mut y_placements = vec![0; 3];
        let mut advances = vec![0; 3];
        let mut chains = vec![None; 3];
        let applied = apply_cursive(
            &first,
            None,
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        );
        propagate_cursive_offsets(&mut y_placements, &mut chains);
        assert!(applied);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![430, 320, 450]
        );
        assert_eq!(placements, vec![0, -90, -70]);
        assert_eq!(y_placements, vec![0, 70, 110]);
        assert_eq!(chains, vec![None, None, None]);

        let glyphs = vec![
            cursive_segment(2, 500),
            cursive_segment(3, 510),
            cursive_segment(5, 530),
            cursive_segment(6, 540),
        ];
        let mut placements = vec![0; 4];
        let mut y_placements = vec![0; 4];
        let mut advances = vec![0; 4];
        let mut chains = vec![None; 4];
        assert!(apply_cursive(
            &first,
            None,
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        ));
        propagate_cursive_offsets(&mut y_placements, &mut chains);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![430, 320, 470, 540]
        );
        assert_eq!(placements, vec![0, -90, -60, 0]);
        assert_eq!(y_placements, vec![0, 70, 40, 0]);

        let glyphs = vec![cursive_segment(6, 540), cursive_segment(2, 500)];
        let mut placements = vec![0; 2];
        let mut y_placements = vec![0; 2];
        let mut advances = vec![0; 2];
        let mut chains = vec![None; 2];
        assert!(apply_cursive(
            &first,
            None,
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        ));
        propagate_cursive_offsets(&mut y_placements, &mut chains);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![350, 400]
        );
        assert_eq!(placements, vec![0, -100]);
        assert_eq!(y_placements, vec![0, -10]);

        let right_to_left = lookup(
            0x0001,
            vec![7, 8],
            vec![
                CursiveRecord {
                    entry: Some(Anchor { x: 120, y: 200 }),
                    exit: Some(Anchor { x: 420, y: 60 }),
                },
                CursiveRecord {
                    entry: Some(Anchor { x: 80, y: 40 }),
                    exit: Some(Anchor { x: 390, y: 160 }),
                },
            ],
        );
        let glyphs = vec![cursive_segment(7, 580), cursive_segment(8, 590)];
        let mut placements = vec![0; 2];
        let mut y_placements = vec![0; 2];
        let mut advances = vec![0; 2];
        let mut chains = vec![None; 2];
        assert!(apply_cursive(
            &right_to_left,
            None,
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        ));
        propagate_cursive_offsets(&mut y_placements, &mut chains);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![420, 510]
        );
        assert_eq!(placements, vec![0, -80]);
        assert_eq!(y_placements, vec![-20, 0]);

        let ignore_marks = lookup(
            0x0008,
            vec![9, 10],
            vec![
                CursiveRecord {
                    entry: Some(Anchor { x: 110, y: 30 }),
                    exit: Some(Anchor { x: 430, y: 150 }),
                },
                CursiveRecord {
                    entry: Some(Anchor { x: 60, y: 150 }),
                    exit: None,
                },
            ],
        );
        let gdef = GdefData {
            glyph_classes: class_def(&[(9, 1), (10, 1), (11, 3)]),
            mark_attach_classes: ClassDef::Empty,
            mark_glyph_sets: Vec::new(),
        };
        let glyphs = vec![
            cursive_segment(9, 600),
            cursive_segment(11, 0),
            cursive_segment(10, 610),
        ];
        let mut placements = vec![0; 3];
        let mut y_placements = vec![0; 3];
        let mut advances = vec![0; 3];
        let mut chains = vec![None; 3];
        assert!(apply_cursive(
            &ignore_marks,
            Some(&gdef),
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        ));
        propagate_cursive_offsets(&mut y_placements, &mut chains);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![430, 0, 550]
        );
        assert_eq!(placements, vec![0, 0, -60]);
        assert_eq!(y_placements, vec![0, 0, 0]);

        let glyphs = vec![
            cursive_segment(9, 600),
            cursive_segment(11, 0),
            cursive_segment(10, 610),
        ];
        let mut placements = vec![0; 3];
        let mut y_placements = vec![0; 3];
        let mut advances = vec![0; 3];
        let mut chains = vec![None; 3];
        assert!(!apply_cursive(
            &ignore_marks,
            None,
            &glyphs,
            &mut placements,
            &mut y_placements,
            &mut advances,
            &mut chains,
        ));
        assert_eq!(placements, vec![0, 0, 0]);
        assert_eq!(
            glyphs
                .iter()
                .zip(&advances)
                .map(|(glyph, advance)| glyph.advance + advance)
                .collect::<Vec<_>>(),
            vec![600, 0, 610]
        );
        assert_eq!(y_placements, vec![0, 0, 0]);
    }
}
