//! Native OpenType GPOS pair-positioning subset for article text layout.
//!
//! Only horizontal `xPlacement` and `xAdvance` values from PairPos format 1
//! and format 2 subtables in the `kern` feature are applied. Script selection
//! uses the default language system for the first strong script in a word.
//! GSUB substitution, ligatures, mark attachment, vertical positioning,
//! language-specific LangSys records and bidi reordering remain separate work.

use crate::{Font, Glyph};

const GPOS_HEADER_SIZE: usize = 10;
const MAX_PAIR_CLASS_ENTRIES: usize = 1_000_000;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    /// Horizontal placement relative to the pen before this glyph, in design units.
    pub x_offset: i64,
    /// Advance after GPOS adjustments, in design units.
    pub advance: i64,
}

#[derive(Debug, Default)]
pub(crate) struct ShapedText {
    pub glyphs: Vec<ShapedGlyph>,
    pub width: i64,
    pub adjusted: bool,
}

#[derive(Debug, Default)]
pub(crate) struct KernData {
    scripts: Vec<ScriptKern>,
    lookups: Vec<Option<PairLookup>>,
}

#[derive(Debug)]
struct ScriptKern {
    tag: [u8; 4],
    lookups: Vec<u16>,
}

impl KernData {
    fn lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        self.scripts
            .iter()
            .find(|script| script.tag == tag)
            .or_else(|| self.scripts.iter().find(|script| &script.tag == b"DFLT"))
            .map(|script| script.lookups.as_slice())
    }

    fn lookup(&self, index: u16) -> Option<&PairLookup> {
        self.lookups.get(usize::from(index))?.as_ref()
    }
}

#[derive(Debug)]
struct PairLookup {
    subtables: Vec<PairSubtable>,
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

fn parse_lookup(data: &[u8], offset: usize) -> Option<PairLookup> {
    let lookup_type = u16_at(data, offset)?;
    let flags = u16_at(data, offset + 2)?;
    if flags != 0 {
        return None;
    }
    let subtable_count = usize::from(u16_at(data, offset + 4)?);
    if subtable_count == 0 {
        return None;
    }
    let offsets_len = subtable_count.checked_mul(2)?;
    let offsets = data.get(offset + 6..offset + 6 + offsets_len)?;
    let mut subtables = Vec::with_capacity(subtable_count);
    for chunk in offsets.chunks_exact(2) {
        let subtable_offset = add(
            offset,
            usize::from(u16::from_be_bytes([chunk[0], chunk[1]])),
        )?;
        let subtable = match lookup_type {
            2 => parse_pair_subtable(data, subtable_offset)?,
            9 => {
                if u16_at(data, subtable_offset)? != 1 || u16_at(data, subtable_offset + 2)? != 2 {
                    return None;
                }
                let extension_offset = u32_at(data, subtable_offset + 4)? as usize;
                parse_pair_subtable(data, add(subtable_offset, extension_offset)?)?
            }
            _ => return None,
        };
        subtables.push(subtable);
    }
    Some(PairLookup { subtables })
}

pub(crate) fn parse_kern(font: &Font<'_>) -> Option<KernData> {
    let data = font.table_bytes(b"GPOS")?;
    if data.len() < GPOS_HEADER_SIZE || u16_at(data, 0)? != 1 || u16_at(data, 2)? > 1 {
        return None;
    }
    let script_list = usize::from(u16_at(data, 4)?);
    let feature_list = usize::from(u16_at(data, 6)?);
    let lookup_list = usize::from(u16_at(data, 8)?);

    let feature_count = usize::from(u16_at(data, feature_list)?);
    let feature_records_len = feature_count.checked_mul(6)?;
    let feature_records = data.get(feature_list + 2..feature_list + 2 + feature_records_len)?;
    let mut features = Vec::with_capacity(feature_count);
    for record in feature_records.chunks_exact(6) {
        let tag: [u8; 4] = record[..4].try_into().ok()?;
        let offset = add(
            feature_list,
            usize::from(u16::from_be_bytes([record[4], record[5]])),
        )?;
        let lookup_count = usize::from(u16_at(data, offset + 2)?);
        let lookups_len = lookup_count.checked_mul(2)?;
        let lookups = data.get(offset + 4..offset + 4 + lookups_len)?;
        let indices = lookups
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect::<Vec<_>>();
        features.push((tag, indices));
    }

    let script_count = usize::from(u16_at(data, script_list)?);
    let script_records_len = script_count.checked_mul(6)?;
    let script_records = data.get(script_list + 2..script_list + 2 + script_records_len)?;
    let mut scripts = Vec::with_capacity(script_count);
    for record in script_records.chunks_exact(6) {
        let tag: [u8; 4] = record[..4].try_into().ok()?;
        if scripts.iter().any(|script: &ScriptKern| script.tag == tag) {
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
            let required = u16_at(data, langsys + 2)?;
            let feature_index_count = usize::from(u16_at(data, langsys + 4)?);
            let indices_len = feature_index_count.checked_mul(2)?;
            let indices = data.get(langsys + 6..langsys + 6 + indices_len)?;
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
                let (feature_tag, indices) = features.get(usize::from(feature_index))?;
                if feature_tag == b"kern" {
                    for &lookup in indices {
                        if !lookups.contains(&lookup) {
                            lookups.push(lookup);
                        }
                    }
                }
            }
            lookups.sort_unstable();
        }
        scripts.push(ScriptKern { tag, lookups });
    }

    let lookup_count = usize::from(u16_at(data, lookup_list)?);
    let lookup_offsets_len = lookup_count.checked_mul(2)?;
    let lookup_offsets = data.get(lookup_list + 2..lookup_list + 2 + lookup_offsets_len)?;
    let mut lookups = Vec::with_capacity(lookup_count);
    for chunk in lookup_offsets.chunks_exact(2) {
        let offset = usize::from(u16::from_be_bytes([chunk[0], chunk[1]]));
        let parsed = add(lookup_list, offset).and_then(|start| parse_lookup(data, start));
        lookups.push(parsed);
    }
    for script in &mut scripts {
        for &lookup in &script.lookups {
            if usize::from(lookup) >= lookup_count {
                return None;
            }
        }
        script
            .lookups
            .retain(|&lookup| lookups[usize::from(lookup)].is_some());
    }
    if scripts.iter().all(|script| script.lookups.is_empty()) {
        return None;
    }
    Some(KernData { scripts, lookups })
}

fn script_tag(text: &str) -> [u8; 4] {
    for character in text.chars() {
        if !character.is_alphabetic() {
            continue;
        }
        let tag = match u32::from(character) {
            0x0041..=0x005A
            | 0x0061..=0x007A
            | 0x00C0..=0x024F
            | 0x1E00..=0x1EFF
            | 0x2C60..=0x2C7F
            | 0xA720..=0xA7FF => Some(*b"latn"),
            0x0370..=0x03FF | 0x1F00..=0x1FFF => Some(*b"grek"),
            0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Some(*b"cyrl"),
            0x0590..=0x05FF | 0xFB1D..=0xFB4F => Some(*b"hebr"),
            0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF => Some(*b"arab"),
            0x0900..=0x097F | 0xA8E0..=0xA8FF => Some(*b"deva"),
            _ => None,
        };
        if let Some(tag) = tag {
            return tag;
        }
    }
    *b"DFLT"
}

fn glyph_for(font: &Font<'_>, character: char) -> Glyph {
    font.glyph(character)
        .expect("article frontend validates glyphs before shaping")
}

fn shape_segment(
    font: &Font<'_>,
    kern: Option<&KernData>,
    text: &str,
    output: &mut Vec<ShapedGlyph>,
    width: &mut i64,
    adjusted: &mut bool,
) {
    let glyphs = text
        .chars()
        .map(|character| glyph_for(font, character))
        .collect::<Vec<_>>();
    let count = glyphs.len();
    let mut placements = vec![0_i64; count];
    let mut advances = vec![0_i64; count];
    if count >= 2
        && let Some(kern) = kern
        && let Some(lookups) = kern.lookups_for(script_tag(text))
    {
        for &lookup_index in lookups {
            let Some(lookup) = kern.lookup(lookup_index) else {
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
    for (index, glyph) in glyphs.into_iter().enumerate() {
        let advance = i64::from(glyph.advance) + advances[index];
        let placement = placements[index];
        if advance != i64::from(glyph.advance) || placement != 0 {
            *adjusted = true;
        }
        output.push(ShapedGlyph {
            x_offset: placement,
            advance,
        });
        *width += advance;
    }
}

impl Font<'_> {
    pub(crate) fn shape_text(&self, text: &str) -> ShapedText {
        shape_text(self, text)
    }

    pub(crate) fn has_pair_kerning(&self) -> bool {
        self.kern_data().is_some()
    }
}

fn shape_text(font: &Font<'_>, text: &str) -> ShapedText {
    let kern = font.kern_data();
    let mut output = ShapedText::default();
    let mut start = 0;
    while start < text.len() {
        let end = text[start..]
            .find(' ')
            .map_or(text.len(), |relative| start + relative);
        if end > start {
            shape_segment(
                font,
                kern,
                &text[start..end],
                &mut output.glyphs,
                &mut output.width,
                &mut output.adjusted,
            );
        }
        if end == text.len() {
            break;
        }
        let space = glyph_for(font, ' ');
        output.glyphs.push(ShapedGlyph {
            x_offset: 0,
            advance: i64::from(space.advance),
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
        let ligature_scope = font.shape_text("fi");
        assert_eq!(
            ligature_scope.glyphs.len(),
            2,
            "GSUB is outside this subset"
        );
        assert!(!ligature_scope.adjusted);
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
