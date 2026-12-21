//! Bounded OpenType shaping for native article text layout.
//!
//! Canonical combining-class ordering runs before horizontal GPOS PairPos
//! `xPlacement`/`xAdvance` values and GPOS MarkBasePos/MarkMarkPos anchor
//! attachments. GSUB `liga` ligature substitution (LigatureSubst format 1)
//! runs before GPOS; the `kern` feature uses PairPos formats 1 and 2, and the
//! `mark`/`mkmk` features use MarkBasePos and MarkMarkPos format 1. Script
//! selection uses the default language system for the first strong script in
//! a word. Other GSUB features and lookups, single/multiple/contextual
//! substitutions, cursive attachment, vertical positioning, language-specific
//! LangSys records and bidi reordering remain separate work.

use crate::{Font, Glyph};

const GPOS_HEADER_SIZE: usize = 10;
const GSUB_HEADER_SIZE: usize = 10;
const MAX_PAIR_CLASS_ENTRIES: usize = 1_000_000;
const MAX_MARK_CLASSES: usize = 256;
const MAX_MARK_ANCHORS: usize = 1_000_000;
const MAX_LIGATURE_RULES: usize = 65_536;
const MAX_LIGATURE_COMPONENTS: usize = 32;
const MAX_LIGATURE_SOURCE_BYTES: usize = 64;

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
    kern_scripts: Vec<ScriptLookups>,
    mark_scripts: Vec<ScriptLookups>,
    mark_mark_scripts: Vec<ScriptLookups>,
    kern_lookups: Vec<Option<PairLookup>>,
    mark_lookups: Vec<Option<MarkAttachmentLookup>>,
    mark_mark_lookups: Vec<Option<MarkAttachmentLookup>>,
}

#[derive(Debug, Default)]
pub(crate) struct GsubData {
    scripts: Vec<ScriptLookups>,
    lookups: Vec<Option<LigatureLookup>>,
}

#[derive(Debug)]
struct ScriptLookups {
    tag: [u8; 4],
    lookups: Vec<u16>,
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

    fn pair_lookup(&self, index: u16) -> Option<&PairLookup> {
        self.kern_lookups.get(usize::from(index))?.as_ref()
    }

    fn mark_lookup(&self, index: u16) -> Option<&MarkAttachmentLookup> {
        self.mark_lookups.get(usize::from(index))?.as_ref()
    }

    fn mark_mark_lookup(&self, index: u16) -> Option<&MarkAttachmentLookup> {
        self.mark_mark_lookups.get(usize::from(index))?.as_ref()
    }
}

impl GsubData {
    fn lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.scripts, tag)
    }

    fn lookup(&self, index: u16) -> Option<&LigatureLookup> {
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
struct LigatureLookup {
    subtables: Vec<LigatureSubtable>,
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
struct PairLookup {
    subtables: Vec<PairSubtable>,
}

#[derive(Debug)]
struct MarkAttachmentLookup {
    subtables: Vec<MarkAttachmentSubtable>,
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

impl MarkAttachmentLookup {
    fn is_mark(&self, glyph: u16) -> bool {
        self.subtables
            .iter()
            .any(|subtable| subtable.mark_coverage.index(glyph).is_some())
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

    fn glyph_count(&self) -> Option<usize> {
        match self {
            Self::Glyphs(glyphs) => Some(glyphs.len()),
            Self::Ranges(ranges) => ranges.iter().try_fold(0_usize, |total, &(start, end, _)| {
                total.checked_add(usize::from(end - start) + 1)
            }),
        }
    }
}

#[derive(Debug)]
enum ClassDef {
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

fn parse_pair_lookup(data: &[u8], offset: usize) -> Option<PairLookup> {
    let lookup_type = u16_at(data, offset)?;
    let flags = u16_at(data, add(offset, 2)?)?;
    if flags != 0 {
        return None;
    }
    let subtable_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if subtable_count == 0 {
        return None;
    }
    let offsets_len = subtable_count.checked_mul(2)?;
    let offsets_start = add(offset, 6)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut subtables = Vec::with_capacity(subtable_count);
    for chunk in offsets.chunks_exact(2) {
        let subtable_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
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
    Some(PairLookup { subtables })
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

fn parse_mark_lookup(
    data: &[u8],
    offset: usize,
    direct_type: u16,
    extension_type: u16,
) -> Option<MarkAttachmentLookup> {
    let lookup_type = u16_at(data, offset)?;
    let flags = u16_at(data, add(offset, 2)?)?;
    if flags != 0 {
        return None;
    }
    let subtable_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if subtable_count == 0 {
        return None;
    }
    let offsets_len = subtable_count.checked_mul(2)?;
    let offsets_start = add(offset, 6)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut subtables = Vec::with_capacity(subtable_count);
    for chunk in offsets.chunks_exact(2) {
        let subtable_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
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
    Some(MarkAttachmentLookup { subtables })
}

fn parse_mark_base_lookup(data: &[u8], offset: usize) -> Option<MarkAttachmentLookup> {
    parse_mark_lookup(data, offset, 4, 4)
}

fn parse_mark_mark_lookup(data: &[u8], offset: usize) -> Option<MarkAttachmentLookup> {
    parse_mark_lookup(data, offset, 6, 6)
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

fn parse_gsub_lookup(data: &[u8], offset: usize, glyph_count: u16) -> Option<LigatureLookup> {
    let lookup_type = u16_at(data, offset)?;
    let flags = u16_at(data, add(offset, 2)?)?;
    if flags != 0 {
        return None;
    }
    let subtable_count = usize::from(u16_at(data, add(offset, 4)?)?);
    if subtable_count == 0 {
        return None;
    }
    let offsets_start = add(offset, 6)?;
    let offsets_len = subtable_count.checked_mul(2)?;
    let offsets = data.get(offsets_start..add(offsets_start, offsets_len)?)?;
    let mut subtables = Vec::with_capacity(subtable_count);
    for chunk in offsets.chunks_exact(2) {
        let subtable_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
        let subtable = match lookup_type {
            4 => parse_ligature_subtable(data, subtable_offset, glyph_count)?,
            7 => {
                if u16_at(data, subtable_offset)? != 1
                    || u16_at(data, add(subtable_offset, 2)?)? != 4
                {
                    return None;
                }
                let extension_offset = u32_at(data, add(subtable_offset, 4)?)? as usize;
                parse_ligature_subtable(data, add(subtable_offset, extension_offset)?, glyph_count)?
            }
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(LigatureLookup { subtables })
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
    feature_tag: &[u8; 4],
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
                if tag == feature_tag {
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

pub(crate) fn parse_kern(font: &Font<'_>) -> Option<KernData> {
    let data = font.table_bytes(b"GPOS")?;
    if data.len() < GPOS_HEADER_SIZE || u16_at(data, 0)? != 1 || u16_at(data, 2)? > 1 {
        return None;
    }
    let script_list = usize::from(u16_at(data, 4)?);
    let feature_list = usize::from(u16_at(data, 6)?);
    let lookup_list = usize::from(u16_at(data, 8)?);
    let features = parse_features(data, feature_list)?;
    let mut kern_scripts = parse_scripts(data, script_list, &features, b"kern")?;
    let mut mark_scripts = parse_scripts(data, script_list, &features, b"mark")?;
    let mut mark_mark_scripts = parse_scripts(data, script_list, &features, b"mkmk")?;
    let (kern_lookups, has_kern) =
        parse_lookup_list(data, lookup_list, &mut kern_scripts, parse_pair_lookup)?;
    let (mark_lookups, has_mark) =
        parse_lookup_list(data, lookup_list, &mut mark_scripts, parse_mark_base_lookup)?;
    let (mark_mark_lookups, has_mark_mark) = parse_lookup_list(
        data,
        lookup_list,
        &mut mark_mark_scripts,
        parse_mark_mark_lookup,
    )?;
    if !has_kern && !has_mark && !has_mark_mark {
        return None;
    }
    Some(KernData {
        kern_scripts,
        mark_scripts,
        mark_mark_scripts,
        kern_lookups,
        mark_lookups,
        mark_mark_lookups,
    })
}

pub(crate) fn parse_gsub(font: &Font<'_>) -> Option<GsubData> {
    let data = font.table_bytes(b"GSUB")?;
    if data.len() < GSUB_HEADER_SIZE || u16_at(data, 0)? != 1 || u16_at(data, 2)? > 1 {
        return None;
    }
    let script_list = usize::from(u16_at(data, 4)?);
    let feature_list = usize::from(u16_at(data, 6)?);
    let lookup_list = usize::from(u16_at(data, 8)?);
    let features = parse_features(data, feature_list)?;
    let mut scripts = parse_scripts(data, script_list, &features, b"liga")?;
    let glyph_count = font.glyph_count();
    let (lookups, has_ligatures) =
        parse_lookup_list(data, lookup_list, &mut scripts, |data, offset| {
            parse_gsub_lookup(data, offset, glyph_count)
        })?;
    if !has_ligatures {
        return None;
    }
    Some(GsubData { scripts, lookups })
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

struct SegmentGlyph {
    id: u16,
    advance: i64,
    byte_start: usize,
    byte_len: usize,
    substituted: bool,
    combining_class: u8,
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

fn apply_ligatures(
    font: &Font<'_>,
    lookup: &LigatureLookup,
    glyphs: &mut Vec<SegmentGlyph>,
    adjusted: &mut bool,
) {
    let mut position = 0;
    while position < glyphs.len() {
        let first = glyphs[position].id;
        let mut matched = None;
        for subtable in &lookup.subtables {
            let Some(index) = subtable.coverage.index(first) else {
                continue;
            };
            let Some(rules) = subtable.sets.get(index) else {
                continue;
            };
            for rule in rules {
                let needed = 1 + rule.components.len();
                let Some(candidate) = glyphs.get(position..position + needed) else {
                    continue;
                };
                if candidate
                    .iter()
                    .skip(1)
                    .zip(&rule.components)
                    .all(|(glyph, &component)| glyph.id == component)
                {
                    matched = Some(rule);
                    break;
                }
            }
            if matched.is_some() {
                break;
            }
        }
        let Some(rule) = matched else {
            position += 1;
            continue;
        };
        let Some(glyph) = font.glyph_by_id(rule.output) else {
            position += 1;
            continue;
        };
        let consumed = 1 + rule.components.len();
        let start_byte = glyphs[position].byte_start;
        let last = &glyphs[position + consumed - 1];
        let Some(end_byte) = last.byte_start.checked_add(last.byte_len) else {
            position += 1;
            continue;
        };
        if end_byte <= start_byte || end_byte - start_byte > MAX_LIGATURE_SOURCE_BYTES {
            position += 1;
            continue;
        }
        let replacement = SegmentGlyph {
            id: rule.output,
            advance: i64::from(glyph.advance),
            byte_start: start_byte,
            byte_len: end_byte - start_byte,
            substituted: true,
            combining_class: 0,
        };
        glyphs.splice(position..position + consumed, [replacement]);
        *adjusted = true;
        position += 1;
    }
}

fn apply_mark_base(
    lookup: &MarkAttachmentLookup,
    glyphs: &[SegmentGlyph],
    placements: &mut [i64],
    y_placements: &mut [i64],
    advances: &[i64],
    adjusted: &mut bool,
) {
    for mark_position in 0..glyphs.len() {
        let mark = glyphs[mark_position].id;
        for subtable in &lookup.subtables {
            let Some(mark_index) = subtable.mark_coverage.index(mark) else {
                continue;
            };
            let Some(record) = subtable.marks.get(mark_index) else {
                continue;
            };
            let mut base_position = mark_position;
            let mut base_index = None;
            while base_position > 0 {
                base_position -= 1;
                let candidate = glyphs[base_position].id;
                if lookup.is_mark(candidate) {
                    continue;
                }
                if let Some(index) = subtable.base_coverage.index(candidate)
                    && subtable
                        .bases
                        .get(index)
                        .and_then(|anchors| anchors.get(usize::from(record.class)))
                        .is_some_and(Option::is_some)
                {
                    base_index = Some(index);
                }
                break;
            }
            let Some(base_index) = base_index else {
                continue;
            };
            let Some(base_anchor) = subtable.bases[base_index][usize::from(record.class)] else {
                continue;
            };
            let mut pen_delta = 0_i64;
            for index in base_position..mark_position {
                pen_delta += glyphs[index].advance + advances[index];
            }
            placements[mark_position] = placements[base_position] + i64::from(base_anchor.x)
                - i64::from(record.anchor.x)
                - pen_delta;
            y_placements[mark_position] = i64::from(base_anchor.y) - i64::from(record.anchor.y);
            *adjusted = true;
            break;
        }
    }
}

fn apply_mark_mark(
    lookup: &MarkAttachmentLookup,
    glyphs: &[SegmentGlyph],
    placements: &mut [i64],
    y_placements: &mut [i64],
    advances: &[i64],
    adjusted: &mut bool,
) {
    for mark_position in 1..glyphs.len() {
        let mark = glyphs[mark_position].id;
        let previous = glyphs[mark_position - 1].id;
        for subtable in &lookup.subtables {
            let Some((previous_anchor, mark_anchor)) = subtable.attachment(previous, mark) else {
                continue;
            };
            let pen_delta = glyphs[mark_position - 1].advance + advances[mark_position - 1];
            placements[mark_position] = placements[mark_position - 1]
                + i64::from(previous_anchor.x)
                - i64::from(mark_anchor.x)
                - pen_delta;
            y_placements[mark_position] = y_placements[mark_position - 1]
                + i64::from(previous_anchor.y)
                - i64::from(mark_anchor.y);
            *adjusted = true;
            break;
        }
    }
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
            }
        })
        .collect::<Vec<_>>();
    canonical_order(&mut glyphs);
    let script = script_tag(text);
    let mut adjusted = false;
    if let Some(gsub) = gsub
        && let Some(lookups) = gsub.lookups_for(script)
    {
        for &lookup_index in lookups {
            let Some(lookup) = gsub.lookup(lookup_index) else {
                continue;
            };
            apply_ligatures(font, lookup, &mut glyphs, &mut adjusted);
        }
    }
    let count = glyphs.len();
    let mut placements = vec![0_i64; count];
    let mut y_placements = vec![0_i64; count];
    let mut advances = vec![0_i64; count];
    if count >= 2
        && let Some(gpos) = gpos
        && let Some(lookups) = gpos.kern_lookups_for(script)
    {
        for &lookup_index in lookups {
            let Some(lookup) = gpos.pair_lookup(lookup_index) else {
                continue;
            };
            for position in 0..count - 1 {
                let first = glyphs[position].id;
                let second = glyphs[position + 1].id;
                for subtable in &lookup.subtables {
                    let Some(adjust) = subtable.adjust(first, second) else {
                        continue;
                    };
                    if !adjust.is_zero() {
                        placements[position] += i64::from(adjust.first_x_placement);
                        advances[position] += i64::from(adjust.first_x_advance);
                        placements[position + 1] += i64::from(adjust.second_x_placement);
                        advances[position + 1] += i64::from(adjust.second_x_advance);
                    }
                    break;
                }
            }
        }
    }
    if count >= 2
        && let Some(gpos) = gpos
        && let Some(lookups) = gpos.mark_lookups_for(script)
    {
        for &lookup_index in lookups {
            let Some(lookup) = gpos.mark_lookup(lookup_index) else {
                continue;
            };
            apply_mark_base(
                lookup,
                &glyphs,
                &mut placements,
                &mut y_placements,
                &advances,
                &mut adjusted,
            );
        }
    }
    if count >= 2
        && let Some(gpos) = gpos
        && let Some(lookups) = gpos.mark_mark_lookups_for(script)
    {
        for &lookup_index in lookups {
            let Some(lookup) = gpos.mark_mark_lookup(lookup_index) else {
                continue;
            };
            apply_mark_mark(
                lookup,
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

    pub(crate) fn has_gsub_ligatures(&self) -> bool {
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
                lookup
                    .subtables
                    .iter()
                    .any(|subtable| subtable.attachment(base_glyph.id, mark_glyph.id).is_some())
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
        assert!(!bundled.has_gsub_ligatures());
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
}
