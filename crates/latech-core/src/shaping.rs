//! Bounded OpenType shaping for native article text layout.
//!
//! Horizontal `xPlacement` and `xAdvance` values from GPOS PairPos format 1
//! and format 2 subtables in the `kern` feature are applied after bounded GSUB
//! `liga` ligature substitution (LigatureSubst format 1). Script selection uses
//! the default language system for the first strong script in a word. Other
//! GSUB features and lookups, single/multiple/contextual substitutions, mark
//! attachment, vertical positioning, language-specific LangSys records and bidi
//! reordering remain separate work.

use crate::{Font, Glyph};

const GPOS_HEADER_SIZE: usize = 10;
const GSUB_HEADER_SIZE: usize = 10;
const MAX_PAIR_CLASS_ENTRIES: usize = 1_000_000;
const MAX_LIGATURE_RULES: usize = 65_536;
const MAX_LIGATURE_COMPONENTS: usize = 32;
const MAX_LIGATURE_SOURCE_BYTES: usize = 64;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    /// Horizontal placement relative to the pen before this glyph, in design units.
    pub x_offset: i64,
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
    scripts: Vec<ScriptLookups>,
    lookups: Vec<Option<PairLookup>>,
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
    fn lookups_for(&self, tag: [u8; 4]) -> Option<&[u16]> {
        lookups_for(&self.scripts, tag)
    }

    fn lookup(&self, index: u16) -> Option<&PairLookup> {
        self.lookups.get(usize::from(index))?.as_ref()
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
) -> Option<Vec<Option<T>>> {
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
    if scripts.iter().all(|script| script.lookups.is_empty()) {
        return None;
    }
    Some(lookups)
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
    let mut scripts = parse_scripts(data, script_list, &features, b"kern")?;
    let lookups = parse_lookup_list(data, lookup_list, &mut scripts, parse_lookup)?;
    Some(KernData { scripts, lookups })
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
    let lookups = parse_lookup_list(data, lookup_list, &mut scripts, |data, offset| {
        parse_gsub_lookup(data, offset, glyph_count)
    })?;
    Some(GsubData { scripts, lookups })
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

struct SegmentGlyph {
    id: u16,
    advance: i64,
    byte_start: usize,
    byte_len: usize,
    substituted: bool,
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
        };
        glyphs.splice(position..position + consumed, [replacement]);
        *adjusted = true;
        position += 1;
    }
}

fn shape_segment(
    font: &Font<'_>,
    kern: Option<&KernData>,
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
            }
        })
        .collect::<Vec<_>>();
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
    let mut advances = vec![0_i64; count];
    if count >= 2
        && let Some(kern) = kern
        && let Some(lookups) = kern.lookups_for(script)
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
        let advance = glyph.advance + advances[index];
        let placement = placements[index];
        if advance != glyph.advance || placement != 0 {
            adjusted = true;
        }
        output.glyphs.push(ShapedGlyph {
            x_offset: placement,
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
