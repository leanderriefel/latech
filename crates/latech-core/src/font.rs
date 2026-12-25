//! Bounds-checked OpenType metrics, TrueType/CFF1 outlines and bounded
//! TrueType variation instancing. Bounded GPOS/GSUB shaping is in shaping.rs.

use std::ops::{Deref, Range};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use crate::cff::Cff;
use crate::cover_cache::CoverCache;
use crate::font_math::{MathTable, MathTableError};
use crate::glyph_cache::GlyphCache;
use crate::variation::{
    GlyphDeltas, GlyphVariation, VariationAxis, VariationData, VariationInstance, parse_cvt_values,
};

/// Character identifiers used by an embedded CFF1 font, independently of its
/// OpenType Unicode cmap. Name-keyed CFF uses glyph indices as PDF CIDs.
#[derive(Debug, Clone, Copy)]
pub enum Cff1Charset<'a> {
    NameKeyed,
    CidKeyed {
        registry: &'a [u8],
        ordering: &'a [u8],
        supplement: u32,
        /// Indexed by OpenType glyph identifier, including .notdef at zero.
        glyph_cids: &'a [u16],
    },
}

/// Borrowed embedding metadata from the validated CFF1 table. Charstrings
/// remain lazy; this does not establish that unused glyphs will execute.
#[derive(Debug, Clone, Copy)]
pub struct Cff1FontInfo<'a> {
    /// Original complete CFF1 table, without the OpenType sfnt container.
    pub data: &'a [u8],
    /// CFF Name INDEX entry, which can differ from the OpenType name table.
    pub postscript_name: &'a [u8],
    /// Charstring-space to em-space matrix. Outline APIs additionally scale
    /// the result to the OpenType face's units per em.
    pub font_matrix: [f64; 6],
    pub charset: Cff1Charset<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontOutlineFormat {
    TrueType,
    Cff1,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Glyph {
    pub id: u16,
    pub advance: u16,
}

#[derive(Clone, Copy)]
enum Cmap<'a> {
    Format4 { data: &'a [u8], segments: usize },
    Format12 { data: &'a [u8], groups: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerticalMetrics {
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub caret_slope_rise: i16,
    pub caret_slope_run: i16,
    pub caret_offset: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GaspRange {
    pub max_ppem: u16,
    pub behavior: u16,
}

#[derive(Debug, Clone, Copy)]
struct FontMetricValues {
    ascender: i16,
    descender: i16,
    line_gap: i16,
    clipping_ascent: u16,
    clipping_descent: u16,
    caret_slope_rise: i16,
    caret_slope_run: i16,
    caret_offset: i16,
    cap_height: i16,
    x_height: Option<i16>,
    subscript_x_size: i16,
    subscript_y_size: i16,
    subscript_x_offset: i16,
    subscript_y_offset: i16,
    superscript_x_size: i16,
    superscript_y_size: i16,
    superscript_x_offset: i16,
    superscript_y_offset: i16,
    strikeout_size: i16,
    strikeout_position: i16,
    underline_thickness: i16,
    underline_position: i16,
}

struct GlyphShape {
    inherited: Option<u16>,
    points: usize,
    composite: bool,
}

/// A parsed face over borrowed font bytes. Clones share what parsing and later
/// lookups derived, including decoded glyphs.
#[derive(Clone)]
pub struct Font<'a> {
    data: &'a [u8],
    cmap: Cmap<'a>,
    metrics: &'a [u8],
    metric_count: u16,
    glyph_count: u16,
    glyf: &'a [u8],
    loca: &'a [u8],
    long_loca: bool,
    cff: Option<Cff<'a>>,
    vertical_metrics: Option<(&'a [u8], u16)>,
    vertical_metric_values: Option<VerticalMetrics>,
    units: u16,
    bbox: [i16; 4],
    metric_values: FontMetricValues,
    angle: f32,
    variation: Option<Arc<VariationData<'a>>>,
    derived: Arc<Derived>,
}

/// The parts of a face that do not borrow from its bytes.
struct Derived {
    gasp_ranges: Vec<GaspRange>,
    advances: Vec<u16>,
    horizontal_left_bearings: Vec<i16>,
    horizontal_right_bearings: Vec<i32>,
    vertical_advances: Vec<u16>,
    vertical_top_bearings: Vec<i16>,
    vertical_bottom_bearings: Vec<i32>,
    cvt_values: Option<Vec<i16>>,
    name: String,
    ascii: [Glyph; 128],
    /// Found characters beyond ASCII, each packed as character, glyph and advance.
    found: [AtomicU64; 256],
    variation_coordinates: Vec<f32>,
    variation_normalized: Vec<f32>,
    math: OnceLock<Result<Option<Range<usize>>, MathTableError>>,
    kern: OnceLock<Option<crate::shaping::KernData>>,
    gsub: OnceLock<Option<crate::shaping::GsubData>>,
    glyph_cache: GlyphCache,
    cover_cache: CoverCache,
}

pub(crate) fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn i16_field(data: &[u8], offset: usize, name: &str) -> Result<i16, String> {
    u16_at(data, offset)
        .map(|value| value as i16)
        .ok_or_else(|| format!("truncated {name}"))
}

fn u16_field(data: &[u8], offset: usize, name: &str) -> Result<u16, String> {
    u16_at(data, offset).ok_or_else(|| format!("truncated {name}"))
}

fn round_metric(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn apply_signed_delta(base: i16, delta: f32, name: &str) -> Result<i16, String> {
    let varied = f64::from(base) + f64::from(delta);
    let rounded = round_metric(varied);
    if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
        return Err(format!("variable {name} outside OpenType range"));
    }
    Ok(rounded as i16)
}

fn apply_unsigned_delta(base: u16, delta: f32, name: &str) -> Result<u16, String> {
    let varied = f64::from(base) + f64::from(delta);
    let rounded = round_metric(varied);
    if !varied.is_finite() || !(0.0..=f64::from(u16::MAX)).contains(&rounded) {
        return Err(format!("variable {name} outside OpenType range"));
    }
    Ok(rounded as u16)
}

fn apply_vertical_side_bearing_deltas(
    values: &mut [i16],
    deltas: &[f32],
    name: &str,
) -> Result<(), String> {
    if values.len() != deltas.len() {
        return Err(format!(
            "variable vertical {name} side bearing count mismatch"
        ));
    }
    for (value, delta) in values.iter_mut().zip(deltas) {
        let varied = f64::from(*value) + f64::from(*delta);
        let rounded = round_metric(varied);
        if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
            return Err(format!(
                "variable vertical {name} side bearing outside OpenType range"
            ));
        }
        *value = rounded as i16;
    }
    Ok(())
}

fn apply_vertical_bottom_side_bearing_deltas(
    values: &mut [i32],
    deltas: &[f32],
) -> Result<(), String> {
    if values.len() != deltas.len() {
        return Err("variable vertical bottom side bearing count mismatch".into());
    }
    for (value, delta) in values.iter_mut().zip(deltas) {
        let varied = f64::from(*value) + f64::from(*delta);
        let rounded = round_metric(varied);
        if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
            return Err("variable vertical bottom side bearing outside OpenType range".into());
        }
        *value = rounded as i32;
    }
    Ok(())
}

fn glyph_bbox_height(data: &[u8]) -> Result<i32, String> {
    if data.is_empty() {
        return Ok(0);
    }
    if data.len() < 10 {
        return Err("truncated TrueType glyph header".into());
    }
    let y_min = u16_at(data, 4).ok_or("truncated TrueType glyph header")? as i16;
    let y_max = u16_at(data, 8).ok_or("truncated TrueType glyph header")? as i16;
    if y_min > y_max {
        return Err("invalid TrueType glyph bounds".into());
    }
    Ok(i32::from(y_max) - i32::from(y_min))
}

fn glyph_bbox_width(data: &[u8]) -> Result<i32, String> {
    if data.is_empty() {
        return Ok(0);
    }
    if data.len() < 10 {
        return Err("truncated TrueType glyph header".into());
    }
    let x_min = u16_at(data, 2).ok_or("truncated TrueType glyph header")? as i16;
    let x_max = u16_at(data, 6).ok_or("truncated TrueType glyph header")? as i16;
    if x_min > x_max {
        return Err("invalid TrueType glyph bounds".into());
    }
    Ok(i32::from(x_max) - i32::from(x_min))
}

fn apply_horizontal_side_bearing_deltas(
    values: &mut [i16],
    deltas: &[f32],
    name: &str,
) -> Result<(), String> {
    if values.len() != deltas.len() {
        return Err(format!(
            "variable horizontal {name} side bearing count mismatch"
        ));
    }
    for (value, delta) in values.iter_mut().zip(deltas) {
        let varied = f64::from(*value) + f64::from(*delta);
        let rounded = round_metric(varied);
        if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
            return Err(format!(
                "variable horizontal {name} side bearing outside OpenType range"
            ));
        }
        *value = rounded as i16;
    }
    Ok(())
}

fn apply_horizontal_right_side_bearing_deltas(
    values: &mut [i32],
    deltas: &[f32],
) -> Result<(), String> {
    if values.len() != deltas.len() {
        return Err("variable horizontal right side bearing count mismatch".into());
    }
    for (value, delta) in values.iter_mut().zip(deltas) {
        let varied = f64::from(*value) + f64::from(*delta);
        let rounded = round_metric(varied);
        if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
            return Err("variable horizontal right side bearing outside OpenType range".into());
        }
        *value = rounded as i32;
    }
    Ok(())
}

fn apply_cvt_deltas(values: &mut [i16], deltas: &[f32]) -> Result<(), String> {
    if values.len() != deltas.len() {
        return Err("variable CVT value count mismatch".into());
    }
    for (value, delta) in values.iter_mut().zip(deltas) {
        let varied = f64::from(*value) + f64::from(*delta);
        let rounded = round_metric(varied);
        if !varied.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded) {
            return Err("variable CVT value outside OpenType range".into());
        }
        *value = rounded as i16;
    }
    Ok(())
}

fn parse_gasp(data: &[u8]) -> Result<Vec<GaspRange>, String> {
    if data.len() < 4 {
        return Err("truncated gasp header".into());
    }
    let version = u16_at(data, 0).ok_or("truncated gasp version")?;
    if version > 1 {
        return Err(format!(
            "unsupported gasp table version {version}; only 0 and 1 are supported"
        ));
    }
    let count = usize::from(u16_at(data, 2).ok_or("truncated gasp range count")?);
    if count == 0 || count > 4096 {
        return Err("invalid gasp range count".into());
    }
    let end = 4_usize
        .checked_add(count.checked_mul(4).ok_or("gasp range overflow")?)
        .ok_or("gasp range overflow")?;
    if end != data.len() {
        return Err("gasp table length does not match range count".into());
    }
    let mut ranges = Vec::with_capacity(count);
    let mut previous = None;
    for index in 0..count {
        let offset = 4 + index * 4;
        let max_ppem = u16_at(data, offset).ok_or("truncated gasp range")?;
        let behavior = u16_at(data, offset + 2).ok_or("truncated gasp range")?;
        if behavior & 0xfff0 != 0 {
            return Err("reserved gasp behavior flag".into());
        }
        if previous.is_some_and(|last| max_ppem <= last) {
            return Err("gasp ranges are not strictly increasing".into());
        }
        previous = Some(max_ppem);
        ranges.push(GaspRange { max_ppem, behavior });
    }
    if ranges.last().map(|range| range.max_ppem) != Some(u16::MAX) {
        return Err("gasp table lacks final 0xFFFF range".into());
    }
    Ok(ranges)
}

pub(crate) fn optional_table_range(
    data: &[u8],
    tag: &[u8; 4],
) -> Result<Option<Range<usize>>, &'static str> {
    let count = u16_at(data, 4).ok_or("truncated TrueType directory")? as usize;
    let directory = data
        .get(12..12 + 16 * count)
        .ok_or("truncated TrueType directory")?;
    let mut found = None;
    for record in directory.chunks_exact(16) {
        if &record[..4] == tag {
            if found.is_some() {
                return Err("duplicate TrueType table");
            }
            let start = u32_at(record, 8).ok_or("truncated table offset")? as usize;
            let length = u32_at(record, 12).ok_or("truncated table length")? as usize;
            let end = start
                .checked_add(length)
                .ok_or("TrueType table range overflow")?;
            if end > data.len() {
                return Err("TrueType table outside font");
            }
            found = Some(start..end);
        }
    }
    Ok(found)
}

pub(crate) fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8], String> {
    optional_table_range(data, tag)?
        .map(|range| &data[range])
        .ok_or_else(|| format!("missing TrueType {} table", String::from_utf8_lossy(tag)))
}

fn cmap(data: &[u8], glyph_count: u16) -> Result<Cmap<'_>, String> {
    let count = u16_at(data, 2).ok_or("truncated cmap")? as usize;
    let records = data.get(4..4 + count * 8).ok_or("truncated cmap records")?;
    let mut selected = None;
    let mut score = 0;
    for record in records.chunks_exact(8) {
        let platform = u16_at(record, 0).ok_or("truncated cmap platform")?;
        let encoding = u16_at(record, 2).ok_or("truncated cmap encoding")?;
        if !(platform == 0 || (platform == 3 && matches!(encoding, 1 | 10))) {
            continue;
        }
        let start = u32_at(record, 4).ok_or("truncated cmap offset")? as usize;
        let candidate = data.get(start..).ok_or("cmap offset outside table")?;
        let format = u16_at(candidate, 0).ok_or("truncated cmap format")?;
        let candidate_score = match format {
            12 => 2,
            4 => 1,
            _ => continue,
        };
        if candidate_score > score {
            selected = Some(candidate);
            score = candidate_score;
        }
    }
    let candidate = selected.ok_or("font requires a Unicode cmap format 4 or 12")?;
    if score == 2 {
        let length = u32_at(candidate, 4).ok_or("truncated cmap12 length")? as usize;
        let groups = u32_at(candidate, 12).ok_or("truncated cmap12 count")? as usize;
        let data = candidate.get(..length).ok_or("cmap12 outside table")?;
        let records_end = groups
            .checked_mul(12)
            .and_then(|n| n.checked_add(16))
            .ok_or("cmap12 range overflow")?;
        let records = data.get(16..records_end).ok_or("truncated cmap12 groups")?;
        let mut previous = None;
        for record in records.chunks_exact(12) {
            let start = u32_at(record, 0).ok_or("truncated cmap12 start")?;
            let end = u32_at(record, 4).ok_or("truncated cmap12 end")?;
            let glyph = u32_at(record, 8).ok_or("truncated cmap12 glyph")?;
            if start > end
                || end > 0x10ffff
                || previous.is_some_and(|last| start <= last)
                || glyph
                    .checked_add(end - start)
                    .is_none_or(|last| last >= u32::from(glyph_count))
            {
                return Err("invalid cmap12 group".into());
            }
            previous = Some(end);
        }
        Ok(Cmap::Format12 { data, groups })
    } else {
        let length = u16_at(candidate, 2).ok_or("truncated cmap4 length")? as usize;
        let data = candidate.get(..length).ok_or("cmap4 outside table")?;
        let segment_bytes = u16_at(data, 6).ok_or("truncated cmap4 count")? as usize;
        if segment_bytes == 0 || !segment_bytes.is_multiple_of(2) {
            return Err("invalid cmap4 segment count".into());
        }
        let segments = segment_bytes / 2;
        if data.len() < 16 + 8 * segments {
            return Err("truncated cmap4 arrays".into());
        }
        let mut previous = None;
        for i in 0..segments {
            let end = u16_at(data, 14 + 2 * i).ok_or("truncated cmap4 end")?;
            let start = u16_at(data, 16 + 2 * segments + 2 * i).ok_or("truncated cmap4 start")?;
            let offset_pos = 16 + 6 * segments + 2 * i;
            let range = u16_at(data, offset_pos).ok_or("truncated cmap4 range")? as usize;
            if start > end
                || previous.is_some_and(|last| start <= last)
                || (range != 0
                    && (!range.is_multiple_of(2)
                        || offset_pos + range + 2 * usize::from(end - start) + 2 > data.len()))
            {
                return Err("invalid cmap4 segment".into());
            }
            previous = Some(end);
        }
        if previous != Some(0xffff) {
            return Err("cmap4 lacks final sentinel segment".into());
        }
        Ok(Cmap::Format4 { data, segments })
    }
}

fn postscript_name(data: &[u8]) -> Result<String, String> {
    let count = u16_at(data, 2).ok_or("truncated name count")? as usize;
    let storage = u16_at(data, 4).ok_or("truncated name storage")? as usize;
    let records = data
        .get(6..6 + count * 12)
        .ok_or("truncated name records")?;
    for record in records.chunks_exact(12) {
        let platform = u16_at(record, 0).ok_or("truncated name platform")?;
        if u16_at(record, 6) != Some(6) || !matches!(platform, 0 | 3) {
            continue;
        }
        let length = u16_at(record, 8).ok_or("truncated name length")? as usize;
        let offset = u16_at(record, 10).ok_or("truncated name offset")? as usize;
        let bytes = data
            .get(storage + offset..storage + offset + length)
            .ok_or("name outside table")?;
        if !bytes.len().is_multiple_of(2) {
            continue;
        }
        let utf16: Vec<_> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        if let Ok(name) = String::from_utf16(&utf16)
            && !name.is_empty()
            && name.len() <= 127
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Ok(name);
        }
    }
    Err("font has no supported PostScript name".into())
}

/// Read only composite records needed for USE_MY_METRICS and glyph shape.
/// Simple contour data remains lazy; this metadata pass never decodes outline
/// points.
fn metric_component(data: &[u8], glyph_count: u16) -> Result<(Option<u16>, usize), String> {
    if data.is_empty() {
        return Ok((None, 0));
    }
    let count = u16_at(data, 0).ok_or("truncated TrueType glyph header")? as i16;
    if count >= 0 {
        return Ok((None, 0));
    }
    data.get(..10).ok_or("truncated TrueType glyph header")?;
    let mut cursor = 10;
    let mut selected = None;
    let mut instructions = false;
    let mut components = 0;
    loop {
        components += 1;
        if components > 4096 {
            return Err("TrueType component limit exceeded".into());
        }
        let flags = u16_at(data, cursor).ok_or("truncated TrueType component")?;
        let id = u16_at(data, cursor + 2).ok_or("truncated TrueType component identifier")?;
        if id >= glyph_count {
            return Err("TrueType component identifier outside font".into());
        }
        if flags & 0xe010 != 0 {
            return Err("reserved TrueType component flag".into());
        }
        if (flags & (8 | 64 | 128)).count_ones() > 1 {
            return Err("conflicting TrueType component transforms".into());
        }
        if components == 1 && flags & 2 == 0 {
            return Err("first TrueType component requires an offset".into());
        }
        cursor += 4;
        let arguments = if flags & 1 != 0 { 4 } else { 2 };
        let transform = if flags & 8 != 0 {
            2
        } else if flags & 64 != 0 {
            4
        } else if flags & 128 != 0 {
            8
        } else {
            0
        };
        let end = cursor
            .checked_add(arguments + transform)
            .ok_or("TrueType component range overflow")?;
        data.get(cursor..end)
            .ok_or("truncated TrueType component data")?;
        if flags & 512 != 0 {
            if flags & 128 != 0 {
                let matrix = cursor + arguments;
                if u16_at(data, matrix + 2) != Some(0) || u16_at(data, matrix + 4) != Some(0) {
                    return Err(
                        "USE_MY_METRICS with a rotated TrueType component is undefined".into(),
                    );
                }
            }
            selected = Some(id);
        }
        cursor = end;
        instructions |= flags & 256 != 0;
        if flags & 32 == 0 {
            break;
        }
    }
    if instructions {
        let length =
            usize::from(u16_at(data, cursor).ok_or("truncated composite instruction length")?);
        let end = cursor
            .checked_add(2 + length)
            .ok_or("TrueType instruction range overflow")?;
        data.get(cursor + 2..end)
            .ok_or("truncated composite instructions")?;
    }
    Ok((selected, components))
}

fn simple_point_count(data: &[u8]) -> Result<usize, String> {
    let contours = u16_at(data, 0).ok_or("truncated TrueType glyph header")? as i16;
    if contours < 0 {
        return Err("TrueType glyph is not simple".into());
    }
    if contours == 0 {
        return Ok(0);
    }
    let count = usize::from(contours as u16);
    let end = 10_usize
        .checked_add(
            count
                .checked_mul(2)
                .ok_or("TrueType contour range overflow")?,
        )
        .ok_or("TrueType contour range overflow")?;
    let endpoints = data
        .get(10..end)
        .ok_or("truncated TrueType contour endpoints")?;
    let last = u16::from_be_bytes([
        endpoints[endpoints.len() - 2],
        endpoints[endpoints.len() - 1],
    ]);
    Ok(usize::from(last) + 1)
}

fn resolve_advance(
    index: usize,
    inherited: &[Option<u16>],
    advances: &mut [u16],
    state: &mut [u8],
    depths: &mut [u8],
    nesting: usize,
) -> Result<(), String> {
    if nesting >= 32 {
        return Err("TrueType metric inheritance nesting limit exceeded".into());
    }
    if state[index] == 2 {
        return Ok(());
    }
    if state[index] == 1 {
        return Err("cyclic TrueType metric inheritance".into());
    }
    state[index] = 1;
    if let Some(parent) = inherited[index] {
        let parent = usize::from(parent);
        resolve_advance(parent, inherited, advances, state, depths, nesting + 1)?;
        let depth = depths[parent] + 1;
        if depth >= 32 {
            return Err("TrueType metric inheritance nesting limit exceeded".into());
        }
        depths[index] = depth;
        advances[index] = advances[parent];
    }
    state[index] = 2;
    Ok(())
}

enum VariationRequest<'a> {
    Named(&'a str),
    Axes(&'a [(&'a str, f32)]),
}

/// A face together with the bytes it was parsed from. Borrowing it as a
/// [`Font`] does not parse again and keeps every glyph decoded so far.
pub struct OwnedFont<B = Vec<u8>> {
    data: B,
    /// Missing for variable fonts, whose variation tables borrow the bytes.
    parsed: Option<Parsed>,
}

/// A static face with its slices replaced by their places in the font bytes.
struct Parsed {
    face: Font<'static>,
    cmap: Range<usize>,
    metrics: Range<usize>,
    glyf: Range<usize>,
    loca: Range<usize>,
    vertical: Range<usize>,
    cff: Range<usize>,
}

impl Parsed {
    /// Nothing for variable fonts.
    fn of(font: &Font<'_>) -> Option<Self> {
        font.variation.is_none().then(|| {
            // An empty table may point outside the font.
            let place =
                |part: &[u8]| match part.as_ptr().addr().checked_sub(font.data.as_ptr().addr()) {
                    Some(start) if !part.is_empty() => start..start + part.len(),
                    _ => 0..0,
                };
            let (cmap, blank) = match font.cmap {
                Cmap::Format4 { data, segments } => (
                    data,
                    Cmap::Format4 {
                        data: &[],
                        segments,
                    },
                ),
                Cmap::Format12 { data, groups } => (data, Cmap::Format12 { data: &[], groups }),
            };
            let cff = font.cff.as_ref().map_or(&[][..], Cff::data);
            Parsed {
                cmap: place(cmap),
                metrics: place(font.metrics),
                glyf: place(font.glyf),
                loca: place(font.loca),
                vertical: place(font.vertical_metrics.map_or(&[], |(data, _)| data)),
                cff: place(cff),
                face: Font {
                    data: &[],
                    cmap: blank,
                    metrics: &[],
                    glyf: &[],
                    loca: &[],
                    cff: font.cff.clone().map(Cff::detach),
                    vertical_metrics: font.vertical_metrics.map(|(_, count)| (&[][..], count)),
                    variation: None,
                    derived: Arc::clone(&font.derived),
                    metric_count: font.metric_count,
                    glyph_count: font.glyph_count,
                    long_loca: font.long_loca,
                    vertical_metric_values: font.vertical_metric_values,
                    units: font.units,
                    bbox: font.bbox,
                    metric_values: font.metric_values,
                    angle: font.angle,
                },
            }
        })
    }
}

impl OwnedFont {
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        Self::from_bytes(data)
    }
}

impl<B: Deref<Target = [u8]>> OwnedFont<B> {
    // Reattaching table offsets requires identical bytes on every dereference.
    pub(crate) fn from_bytes(data: B) -> Result<Self, String> {
        let parsed = Parsed::of(&Font::parse(&data)?);
        Ok(Self { data, parsed })
    }

    /// Copies the bytes of a face but shares what it has derived. A variable
    /// face comes back at its default instance.
    pub(crate) fn copy_of(font: &Font<'_>) -> Self
    where
        B: for<'b> From<&'b [u8]>,
    {
        Self {
            data: B::from(font.data),
            parsed: Parsed::of(font),
        }
    }

    pub fn font(&self) -> Result<Font<'_>, String> {
        let data = &*self.data;
        let Some(parsed) = &self.parsed else {
            return Font::parse(data);
        };
        let part = |place: &Range<usize>| &data[place.clone()];
        let cmap = part(&parsed.cmap);
        let face = parsed.face.clone();
        Ok(Font {
            data,
            cmap: match face.cmap {
                Cmap::Format4 { segments, .. } => Cmap::Format4 {
                    data: cmap,
                    segments,
                },
                Cmap::Format12 { groups, .. } => Cmap::Format12 { data: cmap, groups },
            },
            metrics: part(&parsed.metrics),
            glyf: part(&parsed.glyf),
            loca: part(&parsed.loca),
            cff: face.cff.map(|cff| cff.attach(part(&parsed.cff))),
            vertical_metrics: face
                .vertical_metrics
                .map(|(_, count)| (part(&parsed.vertical), count)),
            ..face
        })
    }

    pub fn data(&self) -> &B {
        &self.data
    }
}

impl<'a> Font<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        Self::parse_with_request(data, None)
    }

    fn parse_with_request(
        data: &'a [u8],
        request: Option<VariationRequest<'_>>,
    ) -> Result<Self, String> {
        let cff_format = match u32_at(data, 0) {
            Some(0x00010000) => false,
            Some(0x4f54544f) => true,
            _ => {
                return Err("only TrueType glyf or OpenType CFF1 fonts are supported".into());
            }
        };
        if cff_format && table(data, b"CFF2").is_ok() {
            return Err("OpenType CFF2 fonts are unsupported".into());
        }
        if cff_format && optional_table_range(data, b"fvar")?.is_some() {
            return Err("variable OpenType CFF fonts are unsupported".into());
        }
        let glyf = if cff_format {
            &[][..]
        } else {
            table(data, b"glyf")?
        };
        let loca = if cff_format {
            &[][..]
        } else {
            table(data, b"loca")?
        };
        let head = table(data, b"head")?;
        let hhea = table(data, b"hhea")?;
        let os2 = table(data, b"OS/2")?;
        let permissions = u16_at(os2, 8).ok_or("truncated embedding permissions")?;
        if permissions & (0x0002 | 0x0200) != 0 {
            return Err("font does not permit outline embedding".into());
        }
        let units = u16_at(head, 18).ok_or("truncated units per em")?;
        let ascent = i16_field(hhea, 4, "ascender")?;
        let descent = i16_field(hhea, 6, "descender")?;
        let post = table(data, b"post")?;
        let angle = u32_at(post, 4).ok_or("truncated italic angle")? as i32 as f32 / 65536.0;
        let os2_v2 = u16_at(os2, 0).is_some_and(|version| version >= 2);
        let cap_height = if os2_v2 {
            i16_field(os2, 88, "cap height")?
        } else {
            ascent
        };
        let mut x_height_raw = if os2_v2 {
            Some(i16_field(os2, 86, "x height")?)
        } else {
            None
        };
        let mut metric_values = FontMetricValues {
            ascender: ascent,
            descender: descent,
            line_gap: i16_field(hhea, 8, "line gap")?,
            clipping_ascent: u16_field(os2, 74, "clipping ascent")?,
            clipping_descent: u16_field(os2, 76, "clipping descent")?,
            caret_slope_rise: i16_field(hhea, 18, "caret slope rise")?,
            caret_slope_run: i16_field(hhea, 20, "caret slope run")?,
            caret_offset: i16_field(hhea, 22, "caret offset")?,
            cap_height,
            x_height: x_height_raw.filter(|&value| value > 0),
            subscript_x_size: i16_field(os2, 10, "subscript x size")?,
            subscript_y_size: i16_field(os2, 12, "subscript y size")?,
            subscript_x_offset: i16_field(os2, 14, "subscript x offset")?,
            subscript_y_offset: i16_field(os2, 16, "subscript y offset")?,
            superscript_x_size: i16_field(os2, 18, "superscript x size")?,
            superscript_y_size: i16_field(os2, 20, "superscript y size")?,
            superscript_x_offset: i16_field(os2, 22, "superscript x offset")?,
            superscript_y_offset: i16_field(os2, 24, "superscript y offset")?,
            strikeout_size: i16_field(os2, 26, "strikeout size")?,
            strikeout_position: i16_field(os2, 28, "strikeout position")?,
            underline_thickness: i16_field(post, 10, "underline thickness")?,
            underline_position: i16_field(post, 8, "underline position")?,
        };
        let glyph_count = u16_at(table(data, b"maxp")?, 4).ok_or("truncated glyph count")?;
        let long_loca = if cff_format {
            false
        } else {
            match u16_at(head, 50).ok_or("truncated location format")? {
                0 => false,
                1 => true,
                _ => return Err("invalid TrueType location format".into()),
            }
        };
        let loca_size = (usize::from(glyph_count) + 1) * if long_loca { 4 } else { 2 };
        if !cff_format && loca.len() < loca_size {
            return Err("truncated TrueType glyph locations".into());
        }
        let mut previous = 0;
        for index in 0..if cff_format {
            0
        } else {
            usize::from(glyph_count) + 1
        } {
            let offset = if long_loca {
                u32_at(loca, index * 4).ok_or("truncated glyph location")? as usize
            } else {
                usize::from(u16_at(loca, index * 2).ok_or("truncated glyph location")?) * 2
            };
            if offset < previous || offset > glyf.len() {
                return Err("invalid TrueType glyph location".into());
            }
            previous = offset;
        }
        let metric_count = u16_at(hhea, 34).ok_or("truncated metric count")?;
        let mut bbox = [0_i16; 4];
        for (i, value) in bbox.iter_mut().enumerate() {
            *value = u16_at(head, 36 + 2 * i).ok_or("truncated font bounds")? as i16;
        }
        if !(16..=16384).contains(&units)
            || metric_count == 0
            || metric_count > glyph_count
            || ascent <= descent
            || bbox[0] > bbox[2]
            || bbox[1] > bbox[3]
        {
            return Err("invalid TrueType metrics".into());
        }
        let metrics = table(data, b"hmtx")?;
        let expected = usize::from(metric_count) * 4 + usize::from(glyph_count - metric_count) * 2;
        if metrics.len() < expected {
            return Err("truncated horizontal metrics".into());
        }
        let (vertical_metrics, mut vertical_metric_values) = match table(data, b"vhea") {
            Ok(vhea) => {
                let count = u16_at(vhea, 34).ok_or("truncated vertical metric count")?;
                if count == 0 || count > glyph_count {
                    return Err("invalid vertical metric count".into());
                }
                let metrics = table(data, b"vmtx")?;
                let expected = usize::from(count) * 4 + usize::from(glyph_count - count) * 2;
                if metrics.len() < expected {
                    return Err("truncated vertical metrics".into());
                }
                let values = VerticalMetrics {
                    ascender: i16_field(vhea, 4, "vertical ascender")?,
                    descender: i16_field(vhea, 6, "vertical descender")?,
                    line_gap: i16_field(vhea, 8, "vertical line gap")?,
                    caret_slope_rise: i16_field(vhea, 18, "vertical caret slope rise")?,
                    caret_slope_run: i16_field(vhea, 20, "vertical caret slope run")?,
                    caret_offset: i16_field(vhea, 22, "vertical caret offset")?,
                };
                (Some((metrics, count)), Some(values))
            }
            Err(message) if message == "missing TrueType vhea table" => (None, None),
            Err(message) => return Err(message),
        };
        let mut gasp_ranges = match optional_table_range(data, b"gasp")? {
            Some(range) => parse_gasp(&data[range])?,
            None => Vec::new(),
        };
        let mut cvt_values = match optional_table_range(data, b"cvt ")? {
            Some(range) => Some(parse_cvt_values(&data[range])?),
            None => None,
        };
        let has_cvar = optional_table_range(data, b"cvar")?.is_some();
        let variation = VariationData::parse(data, glyph_count, cvt_values.as_ref().map(Vec::len))?;
        if has_cvar && variation.is_none() {
            return Err("cvar requires a variable font".into());
        }
        if variation.as_ref().is_some_and(VariationData::has_vvar) && vertical_metrics.is_none() {
            return Err("VVAR requires vhea and vmtx tables".into());
        }
        let (variation_coordinates, variation_normalized) = match &variation {
            Some(variation) => {
                let coordinates = match request {
                    None => variation.default_coordinates(),
                    Some(VariationRequest::Named(name)) => variation.named_instance(name)?,
                    Some(VariationRequest::Axes(axes)) => variation.resolve_axes(axes)?,
                };
                let normalized = variation.normalize(&coordinates)?;
                (coordinates, normalized)
            }
            None => {
                if request.is_some() {
                    return Err("font is not a variable font".into());
                }
                (Vec::new(), Vec::new())
            }
        };
        if let Some(variation) = &variation
            && !VariationData::is_default_normalized(&variation_normalized)
        {
            if variation.has_cvar() {
                let values = cvt_values.as_mut().ok_or("cvar requires a cvt table")?;
                let deltas = variation.cvt_deltas(&variation_normalized, values.len())?;
                apply_cvt_deltas(values, &deltas)?;
            }
            for (tag, delta) in variation.metric_deltas(&variation_normalized)? {
                match tag.as_slice() {
                    b"hasc" => {
                        metric_values.ascender =
                            apply_signed_delta(metric_values.ascender, delta, "ascender")?;
                    }
                    b"hdsc" => {
                        metric_values.descender =
                            apply_signed_delta(metric_values.descender, delta, "descender")?;
                    }
                    b"hlgp" => {
                        metric_values.line_gap =
                            apply_signed_delta(metric_values.line_gap, delta, "line gap")?;
                    }
                    b"hcla" => {
                        metric_values.clipping_ascent = apply_unsigned_delta(
                            metric_values.clipping_ascent,
                            delta,
                            "clipping ascent",
                        )?;
                    }
                    b"hcld" => {
                        metric_values.clipping_descent = apply_unsigned_delta(
                            metric_values.clipping_descent,
                            delta,
                            "clipping descent",
                        )?;
                    }
                    b"hcrs" => {
                        metric_values.caret_slope_rise = apply_signed_delta(
                            metric_values.caret_slope_rise,
                            delta,
                            "caret slope rise",
                        )?;
                    }
                    b"hcrn" => {
                        metric_values.caret_slope_run = apply_signed_delta(
                            metric_values.caret_slope_run,
                            delta,
                            "caret slope run",
                        )?;
                    }
                    b"hcof" => {
                        metric_values.caret_offset =
                            apply_signed_delta(metric_values.caret_offset, delta, "caret offset")?;
                    }
                    b"xhgt" => {
                        if let Some(base) = x_height_raw {
                            x_height_raw = Some(apply_signed_delta(base, delta, "x height")?);
                        }
                    }
                    b"cpht" => {
                        metric_values.cap_height =
                            apply_signed_delta(metric_values.cap_height, delta, "cap height")?;
                    }
                    b"sbxs" => {
                        metric_values.subscript_x_size = apply_signed_delta(
                            metric_values.subscript_x_size,
                            delta,
                            "subscript x size",
                        )?;
                    }
                    b"sbys" => {
                        metric_values.subscript_y_size = apply_signed_delta(
                            metric_values.subscript_y_size,
                            delta,
                            "subscript y size",
                        )?;
                    }
                    b"sbxo" => {
                        metric_values.subscript_x_offset = apply_signed_delta(
                            metric_values.subscript_x_offset,
                            delta,
                            "subscript x offset",
                        )?;
                    }
                    b"sbyo" => {
                        metric_values.subscript_y_offset = apply_signed_delta(
                            metric_values.subscript_y_offset,
                            delta,
                            "subscript y offset",
                        )?;
                    }
                    b"spxs" => {
                        metric_values.superscript_x_size = apply_signed_delta(
                            metric_values.superscript_x_size,
                            delta,
                            "superscript x size",
                        )?;
                    }
                    b"spys" => {
                        metric_values.superscript_y_size = apply_signed_delta(
                            metric_values.superscript_y_size,
                            delta,
                            "superscript y size",
                        )?;
                    }
                    b"spxo" => {
                        metric_values.superscript_x_offset = apply_signed_delta(
                            metric_values.superscript_x_offset,
                            delta,
                            "superscript x offset",
                        )?;
                    }
                    b"spyo" => {
                        metric_values.superscript_y_offset = apply_signed_delta(
                            metric_values.superscript_y_offset,
                            delta,
                            "superscript y offset",
                        )?;
                    }
                    b"strs" => {
                        metric_values.strikeout_size = apply_signed_delta(
                            metric_values.strikeout_size,
                            delta,
                            "strikeout size",
                        )?;
                    }
                    b"stro" => {
                        metric_values.strikeout_position = apply_signed_delta(
                            metric_values.strikeout_position,
                            delta,
                            "strikeout position",
                        )?;
                    }
                    b"unds" => {
                        metric_values.underline_thickness = apply_signed_delta(
                            metric_values.underline_thickness,
                            delta,
                            "underline thickness",
                        )?;
                    }
                    b"undo" => {
                        metric_values.underline_position = apply_signed_delta(
                            metric_values.underline_position,
                            delta,
                            "underline position",
                        )?;
                    }
                    b"vasc" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.ascender =
                            apply_signed_delta(vertical.ascender, delta, "vertical ascender")?;
                    }
                    b"vdsc" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.descender =
                            apply_signed_delta(vertical.descender, delta, "vertical descender")?;
                    }
                    b"vlgp" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.line_gap =
                            apply_signed_delta(vertical.line_gap, delta, "vertical line gap")?;
                    }
                    b"vcrs" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.caret_slope_rise = apply_signed_delta(
                            vertical.caret_slope_rise,
                            delta,
                            "vertical caret slope rise",
                        )?;
                    }
                    b"vcrn" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.caret_slope_run = apply_signed_delta(
                            vertical.caret_slope_run,
                            delta,
                            "vertical caret slope run",
                        )?;
                    }
                    b"vcof" => {
                        let vertical = vertical_metric_values
                            .as_mut()
                            .ok_or("MVAR vertical metric variation requires a vhea table")?;
                        vertical.caret_offset = apply_signed_delta(
                            vertical.caret_offset,
                            delta,
                            "vertical caret offset",
                        )?;
                    }
                    tag if tag.len() == 4 && tag.starts_with(b"gsp") && tag[3].is_ascii_digit() => {
                        if gasp_ranges.is_empty() {
                            return Err("MVAR gasp variation requires a gasp table".into());
                        }
                        let index = usize::from(tag[3] - b'0');
                        if index + 1 >= gasp_ranges.len() {
                            return Err(
                                "MVAR gasp range index must precede the final 0xFFFF range".into(),
                            );
                        }
                        let range = &mut gasp_ranges[index];
                        range.max_ppem =
                            apply_unsigned_delta(range.max_ppem, delta, "gasp range max PPEM")?;
                    }
                    _ => {}
                }
            }
            if gasp_ranges
                .windows(2)
                .any(|pair| pair[0].max_ppem >= pair[1].max_ppem)
            {
                return Err("variable gasp ranges are not strictly increasing".into());
            }
        }
        metric_values.x_height = x_height_raw.filter(|&value| value > 0);
        let mut font = Self {
            data,
            cmap: cmap(table(data, b"cmap")?, glyph_count)?,
            metrics,
            metric_count,
            glyph_count,
            glyf,
            loca,
            long_loca,
            cff: if cff_format {
                if u32_at(table(data, b"maxp")?, 0) != Some(0x00005000) {
                    return Err("OpenType CFF requires maxp version 0.5".into());
                }
                Some(Cff::parse(table(data, b"CFF ")?, glyph_count)?)
            } else {
                None
            },
            vertical_metrics,
            vertical_metric_values,
            units,
            bbox,
            metric_values,
            angle,
            variation: variation.map(Arc::new),
            derived: Arc::new(Derived {
                gasp_ranges,
                advances: Vec::new(),
                horizontal_left_bearings: Vec::new(),
                horizontal_right_bearings: Vec::new(),
                vertical_advances: Vec::new(),
                vertical_top_bearings: Vec::new(),
                vertical_bottom_bearings: Vec::new(),
                cvt_values,
                name: postscript_name(table(data, b"name")?)?,
                ascii: [Glyph::default(); 128],
                found: [const { AtomicU64::new(0) }; 256],
                variation_coordinates,
                variation_normalized,
                math: OnceLock::new(),
                kern: OnceLock::new(),
                gsub: OnceLock::new(),
                glyph_cache: GlyphCache::default(),
                cover_cache: CoverCache::default(),
            }),
        };
        font.cache_advances()?;
        font.cache_vertical_metrics()?;
        for code in 0..128 {
            font.derived_mut().ascii[code] =
                font.lookup(char::from(code as u8)).unwrap_or_default();
        }
        if font.metric_values.x_height.is_none()
            && let Some(glyph) = font.glyph('x')
            && let Ok(outline) = font.outline(glyph.id)
            && let Some(bounds) = outline.ink_bounds()
        {
            let height = bounds[3].round();
            if height > 0.0
                && height <= f32::from(i16::MAX)
                && bounds[2] > bounds[0]
                && bounds[3] > bounds[1]
            {
                font.metric_values.x_height = Some(height as i16);
            }
        }
        Ok(font)
    }

    fn derived_mut(&mut self) -> &mut Derived {
        Arc::get_mut(&mut self.derived).expect("a face under construction is not shared")
    }

    pub(crate) fn glyph_cache(&self) -> &GlyphCache {
        &self.derived.glyph_cache
    }

    pub(crate) fn cover_cache(&self) -> &CoverCache {
        &self.derived.cover_cache
    }

    fn cache_advances(&mut self) -> Result<(), String> {
        let count = usize::from(self.glyph_count);
        let metric_count = usize::from(self.metric_count);
        let (metrics, _) = self.metrics[..metric_count * 4].as_chunks::<4>();
        let mut advances = Vec::with_capacity(count);
        advances.extend(
            metrics
                .iter()
                .map(|&[a, b, _, _]| u16::from_be_bytes([a, b])),
        );
        // The remaining hmtx records store bearings only and reuse the last advance.
        advances.resize(count, advances[metric_count - 1]);
        if self.cff.is_some() {
            self.derived_mut().advances = advances;
            return Ok(());
        }
        let mut left_bearings = Vec::with_capacity(count);
        let mut right_bearings = Vec::with_capacity(count);
        for (index, &advance) in advances.iter().enumerate() {
            let bearing_offset = if index < metric_count {
                index * 4 + 2
            } else {
                metric_count * 4 + (index - metric_count) * 2
            };
            let left =
                u16_at(self.metrics, bearing_offset).ok_or("truncated glyph bearing")? as i16;
            let glyph_id = u16::try_from(index).expect("glyph index fits u16");
            let width = glyph_bbox_width(self.glyph_data(glyph_id)?)?;
            left_bearings.push(left);
            right_bearings.push(i32::from(advance) - i32::from(left) - width);
        }
        let has_hvar = self.variation.as_ref().is_some_and(|data| data.has_hvar());
        let variation_non_default = self.variation.is_some()
            && !VariationData::is_default_normalized(&self.derived.variation_normalized);
        if variation_non_default
            && has_hvar
            && let Some(variation) = &self.variation
        {
            let deltas =
                variation.advance_deltas(&self.derived.variation_normalized, self.glyph_count)?;
            for (advance, delta) in advances.iter_mut().zip(deltas) {
                let varied = (f64::from(*advance) + f64::from(delta)).round();
                if !varied.is_finite() || !(0.0..=65535.0).contains(&varied) {
                    return Err("variable advance width outside OpenType range".into());
                }
                *advance = varied as u16;
            }
            if let Some(deltas) = variation.horizontal_left_side_bearing_deltas(
                &self.derived.variation_normalized,
                self.glyph_count,
            )? {
                apply_horizontal_side_bearing_deltas(&mut left_bearings, &deltas, "left")?;
            }
            if let Some(deltas) = variation.horizontal_right_side_bearing_deltas(
                &self.derived.variation_normalized,
                self.glyph_count,
            )? {
                apply_horizontal_right_side_bearing_deltas(&mut right_bearings, &deltas)?;
            }
        }
        let derive_phantom_advances = variation_non_default && !has_hvar;
        let mut inherited = Vec::with_capacity(count);
        let mut shapes = derive_phantom_advances.then(|| Vec::with_capacity(count));
        for id in 0..self.glyph_count {
            let data = self.glyph_data(id)?;
            if let Some(shapes) = &mut shapes {
                if data.is_empty() {
                    inherited.push(None);
                    shapes.push((0_usize, false));
                } else if u16_at(data, 0).ok_or("truncated TrueType glyph header")? as i16 >= 0 {
                    inherited.push(None);
                    shapes.push((simple_point_count(data)?, false));
                } else {
                    let (metric_component, components) = metric_component(data, self.glyph_count)?;
                    inherited.push(metric_component);
                    shapes.push((components, true));
                }
            } else {
                let inherited_metric = if data.is_empty() || (data.len() >= 2 && data[0] < 0x80) {
                    None
                } else {
                    metric_component(data, self.glyph_count)?.0
                };
                inherited.push(inherited_metric);
            }
        }
        if derive_phantom_advances {
            let variation = self.variation.as_ref().expect("variable font");
            let shapes = shapes.as_ref().expect("glyph shapes");
            for (index, &(points, composite)) in shapes.iter().enumerate() {
                if inherited[index].is_some() {
                    continue;
                }
                let (left_delta, right_delta) = variation.phantom_deltas(
                    &self.derived.variation_normalized,
                    u16::try_from(index).expect("glyph index fits u16"),
                    points,
                    composite,
                )?;
                let varied =
                    round_metric(f64::from(advances[index]) + f64::from(right_delta - left_delta));
                if !varied.is_finite() || !(0.0..=65535.0).contains(&varied) {
                    return Err("variable advance width outside OpenType range".into());
                }
                advances[index] = varied as u16;
            }
        }
        let mut state = vec![0_u8; count];
        let mut depths = vec![0_u8; count];
        // HVAR advances remain authoritative for composites, while the
        // inheritance graph is still resolved to reject malformed cycles.
        let mut validated_advances = advances.clone();
        let resolve_target = if has_hvar {
            &mut validated_advances
        } else {
            &mut advances
        };
        for index in 0..count {
            if inherited[index].is_some() {
                resolve_advance(
                    index,
                    &inherited,
                    resolve_target,
                    &mut state,
                    &mut depths,
                    0,
                )?;
            }
        }
        self.derived_mut().advances = advances;
        self.derived_mut().horizontal_left_bearings = left_bearings;
        self.derived_mut().horizontal_right_bearings = right_bearings;
        Ok(())
    }

    fn glyph_shape_metadata(&self) -> Result<Vec<GlyphShape>, String> {
        let count = usize::from(self.glyph_count);
        let mut shapes = Vec::with_capacity(count);
        for id in 0..self.glyph_count {
            let data = self.glyph_data(id)?;
            if data.is_empty() {
                shapes.push(GlyphShape {
                    inherited: None,
                    points: 0,
                    composite: false,
                });
            } else if u16_at(data, 0).ok_or("truncated TrueType glyph header")? as i16 >= 0 {
                shapes.push(GlyphShape {
                    inherited: None,
                    points: simple_point_count(data)?,
                    composite: false,
                });
            } else {
                let (component, components) = metric_component(data, self.glyph_count)?;
                shapes.push(GlyphShape {
                    inherited: component,
                    points: components,
                    composite: true,
                });
            }
        }
        Ok(shapes)
    }

    fn cache_vertical_metrics(&mut self) -> Result<(), String> {
        let Some((metrics, metric_count)) = self.vertical_metrics else {
            return Ok(());
        };
        let count = usize::from(self.glyph_count);
        let metric_count = usize::from(metric_count);
        // Parsing checked that the table holds every record. The remaining ones
        // store bearings only and reuse the last advance.
        let (full, short) = metrics.split_at(metric_count * 4);
        let (full, short) = (full.as_chunks::<4>().0, short.as_chunks::<2>().0);
        let mut advances = Vec::with_capacity(count);
        advances.extend(full.iter().map(|&[a, b, _, _]| u16::from_be_bytes([a, b])));
        advances.resize(count, advances[metric_count - 1]);
        let mut top_bearings = Vec::with_capacity(count);
        top_bearings.extend(full.iter().map(|&[_, _, a, b]| i16::from_be_bytes([a, b])));
        top_bearings.extend(
            short[..count - metric_count]
                .iter()
                .map(|&bearing| i16::from_be_bytes(bearing)),
        );
        let cff = self.cff.is_some();
        let mut bottom_bearings = Vec::with_capacity(count);
        if !cff {
            for (index, (&advance, &top_bearing)) in advances.iter().zip(&top_bearings).enumerate()
            {
                let glyph_id = u16::try_from(index).expect("glyph index fits u16");
                let height = glyph_bbox_height(self.glyph_data(glyph_id)?)?;
                bottom_bearings.push(i32::from(advance) - i32::from(top_bearing) - height);
            }
        }
        let variation_non_default = self.variation.is_some()
            && !VariationData::is_default_normalized(&self.derived.variation_normalized);
        if variation_non_default {
            let variation = self.variation.as_ref().expect("variable font");
            if variation.has_vvar() {
                let deltas = variation.vertical_advance_deltas(
                    &self.derived.variation_normalized,
                    self.glyph_count,
                )?;
                for (index, delta) in deltas.into_iter().enumerate() {
                    let varied = round_metric(f64::from(advances[index]) + f64::from(delta));
                    if !varied.is_finite() || varied > f64::from(u16::MAX) {
                        return Err("variable vertical advance outside OpenType range".into());
                    }
                    advances[index] = varied.max(0.0) as u16;
                }
                if let Some(deltas) = variation.vertical_top_side_bearing_deltas(
                    &self.derived.variation_normalized,
                    self.glyph_count,
                )? {
                    apply_vertical_side_bearing_deltas(&mut top_bearings, &deltas, "top")?;
                }
                if let Some(deltas) = variation.vertical_bottom_side_bearing_deltas(
                    &self.derived.variation_normalized,
                    self.glyph_count,
                )? {
                    if bottom_bearings.is_empty() {
                        return Err(
                            "VVAR bottom side-bearing variation requires TrueType outlines".into(),
                        );
                    }
                    apply_vertical_bottom_side_bearing_deltas(&mut bottom_bearings, &deltas)?;
                }
            } else if !cff {
                let shapes = self.glyph_shape_metadata()?;
                let inherited: Vec<Option<u16>> =
                    shapes.iter().map(|shape| shape.inherited).collect();
                for (index, shape) in shapes.iter().enumerate() {
                    if shape.inherited.is_some() {
                        continue;
                    }
                    let glyph_id = u16::try_from(index).expect("glyph index fits u16");
                    let (top_delta, bottom_delta) = variation.vertical_phantom_deltas(
                        &self.derived.variation_normalized,
                        glyph_id,
                        shape.points,
                        shape.composite,
                    )?;
                    let varied = round_metric(
                        f64::from(advances[index]) + f64::from(top_delta - bottom_delta),
                    );
                    if !varied.is_finite() || varied > f64::from(u16::MAX) {
                        return Err("variable vertical advance outside OpenType range".into());
                    }
                    advances[index] = varied.max(0.0) as u16;
                }
                let mut state = vec![0_u8; count];
                let mut depths = vec![0_u8; count];
                for (index, shape) in shapes.iter().enumerate() {
                    if shape.inherited.is_some() {
                        resolve_advance(
                            index,
                            &inherited,
                            &mut advances,
                            &mut state,
                            &mut depths,
                            0,
                        )?;
                    }
                }
            }
        }
        self.derived_mut().vertical_advances = advances;
        self.derived_mut().vertical_top_bearings = top_bearings;
        self.derived_mut().vertical_bottom_bearings = bottom_bearings;
        Ok(())
    }

    fn lookup(&self, character: char) -> Option<Glyph> {
        let code = u32::from(character);
        let id = match &self.cmap {
            Cmap::Format4 { data, segments } => {
                let code = u16::try_from(code).ok()?;
                let mut low = 0;
                let mut high = *segments;
                while low < high {
                    let mid = (low + high) / 2;
                    if u16_at(data, 14 + 2 * mid)? < code {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                if low == *segments {
                    return None;
                }
                let start = u16_at(data, 16 + 2 * segments + 2 * low)?;
                if code < start {
                    return None;
                }
                let delta = u16_at(data, 16 + 4 * segments + 2 * low)?;
                let range_pos = 16 + 6 * segments + 2 * low;
                let range = u16_at(data, range_pos)? as usize;
                if range == 0 {
                    code.wrapping_add(delta)
                } else {
                    let raw = u16_at(data, range_pos + range + 2 * usize::from(code - start))?;
                    if raw == 0 {
                        return None;
                    }
                    raw.wrapping_add(delta)
                }
            }
            Cmap::Format12 { data, groups } => {
                let mut low = 0;
                let mut high = *groups;
                while low < high {
                    let mid = (low + high) / 2;
                    if u32_at(data, 16 + 12 * mid + 4)? < code {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                if low == *groups {
                    return None;
                }
                let start = u32_at(data, 16 + 12 * low)?;
                if code < start {
                    return None;
                }
                u16::try_from(u32_at(data, 16 + 12 * low + 8)? + code - start).ok()?
            }
        };
        if id == 0 || id >= self.glyph_count {
            return None;
        }
        self.glyph_by_id(id)
    }

    pub fn glyph(&self, character: char) -> Option<Glyph> {
        if (character as usize) < self.derived.ascii.len() {
            let glyph = self.derived.ascii[character as usize];
            return (glyph.id != 0).then_some(glyph);
        }
        let code = u64::from(u32::from(character)) << 32;
        let slot = &self.derived.found[character as usize % 256];
        let known = slot.load(Relaxed);
        if known & !0xffff_ffff == code {
            return Some(Glyph {
                id: (known >> 16) as u16,
                advance: known as u16,
            });
        }
        let glyph = self.lookup(character)?;
        let found = code | u64::from(glyph.id) << 16 | u64::from(glyph.advance);
        slot.store(found, Relaxed);
        Some(glyph)
    }

    /// Validate and borrow the font's mathematical typesetting data on first use.
    /// Fonts without a supported MATH table return `Ok(None)`. Values use
    /// unadjusted design units.
    pub fn math(&self) -> Result<Option<MathTable<'a>>, MathTableError> {
        let range = self.derived.math.get_or_init(|| {
            let Some(range) =
                optional_table_range(self.data, b"MATH").map_err(MathTableError::new)?
            else {
                return Ok(None);
            };
            let supported = MathTable::validate(&self.data[range.clone()], self.glyph_count)?;
            Ok(supported.then_some(range))
        });
        Ok(range
            .as_ref()
            .map_err(|&error| error)?
            .as_ref()
            .map(|range| MathTable::from_validated(&self.data[range.clone()])))
    }

    pub fn glyph_count(&self) -> u16 {
        self.glyph_count
    }

    pub fn outline_format(&self) -> FontOutlineFormat {
        if self.cff.is_some() {
            FontOutlineFormat::Cff1
        } else {
            FontOutlineFormat::TrueType
        }
    }

    /// CFF1 metadata for consumers embedding the original font program.
    pub fn cff1_info(&self) -> Option<Cff1FontInfo<'_>> {
        self.cff.as_ref().map(Cff::info)
    }

    pub(crate) fn cff(&self) -> Option<&Cff<'a>> {
        self.cff.as_ref()
    }

    /// Retrieve an actual glyph identifier with its effective composite advance.
    /// Unlike character lookup, this also permits the font's .notdef glyph zero.
    pub fn glyph_by_id(&self, id: u16) -> Option<Glyph> {
        Some(Glyph {
            id,
            advance: *self.derived.advances.get(usize::from(id))?,
        })
    }

    /// Varied vertical advance height for a glyph, when `vhea`/`vmtx` exist.
    pub fn vertical_advance(&self, glyph_id: u16) -> Option<u16> {
        self.derived
            .vertical_advances
            .get(usize::from(glyph_id))
            .copied()
    }

    /// Varied horizontal left and right side bearings for a glyph. For
    /// TrueType outlines the left bearing comes from `hmtx` and the right
    /// bearing is derived from the base advance, left bearing and glyph
    /// bounding-box width. `HVAR` left/right side-bearing maps adjust those
    /// base values. CFF1 fonts derive the right bearing from their outline.
    pub fn horizontal_side_bearings(&self, glyph_id: u16) -> Option<(i16, i16)> {
        let index = usize::from(glyph_id);
        if let Some(&left) = self.derived.horizontal_left_bearings.get(index) {
            let right = i16::try_from(*self.derived.horizontal_right_bearings.get(index)?).ok()?;
            return Some((left, right));
        }
        let (advance, left) = self.glyph_metrics(glyph_id).ok()?;
        let outline = self.outline(glyph_id).ok()?;
        let width = if outline.is_empty() {
            0.0
        } else {
            f64::from(outline.bounds[2] - outline.bounds[0])
        };
        let right = round_metric(f64::from(advance) - f64::from(left) - width);
        if !right.is_finite() || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&right) {
            return None;
        }
        Some((left, right as i16))
    }

    /// Varied vertical top and bottom side bearings for a glyph, when
    /// `vhea`/`vmtx` exist. The top bearing is stored by `vmtx`; the bottom
    /// bearing is derived from the advance height, top bearing and glyph
    /// bounding-box height. `VVAR` side-bearing maps adjust these base values.
    pub fn vertical_side_bearings(&self, glyph_id: u16) -> Option<(i16, i16)> {
        let index = usize::from(glyph_id);
        let top = *self.derived.vertical_top_bearings.get(index)?;
        let bottom = if let Some(&bottom) = self.derived.vertical_bottom_bearings.get(index) {
            i16::try_from(bottom).ok()?
        } else {
            self.cff.as_ref()?;
            let advance = *self.derived.vertical_advances.get(index)?;
            let outline = self.outline(glyph_id).ok()?;
            let height = if outline.is_empty() {
                0.0
            } else {
                f64::from(outline.bounds[3] - outline.bounds[1])
            };
            let rounded = round_metric(f64::from(advance) - f64::from(top) - height);
            if !rounded.is_finite()
                || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&rounded)
            {
                return None;
            }
            rounded as i16
        };
        Some((top, bottom))
    }

    #[inline]
    pub(crate) fn glyph_data(&self, id: u16) -> Result<&[u8], String> {
        if self.cff.is_some() {
            return Err("CFF glyphs do not contain TrueType glyf data".into());
        }
        if id >= self.glyph_count {
            return Err("glyph identifier outside font".into());
        }
        let index = usize::from(id);
        let offset = |index| {
            if self.long_loca {
                u32_at(self.loca, index * 4).map(|n| n as usize)
            } else {
                u16_at(self.loca, index * 2).map(|n| usize::from(n) * 2)
            }
        };
        let start = offset(index).ok_or("truncated glyph location")?;
        let end = offset(index + 1).ok_or("truncated glyph location")?;
        self.glyf
            .get(start..end)
            .ok_or_else(|| "invalid glyph location".into())
    }

    #[inline]
    pub(crate) fn glyph_metrics(&self, id: u16) -> Result<(u16, i16), String> {
        if id >= self.glyph_count {
            return Err("glyph identifier outside font".into());
        }
        let advance_index = id.min(self.metric_count - 1);
        let advance = u16_at(self.metrics, usize::from(advance_index) * 4)
            .ok_or("truncated glyph advance")?;
        let bearing_offset = if id < self.metric_count {
            usize::from(id) * 4 + 2
        } else {
            usize::from(self.metric_count) * 4 + usize::from(id - self.metric_count) * 2
        };
        let bearing = u16_at(self.metrics, bearing_offset).ok_or("truncated glyph bearing")? as i16;
        Ok((advance, bearing))
    }

    pub(crate) fn table_bytes(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        optional_table_range(self.data, tag)
            .ok()
            .flatten()
            .map(|range| &self.data[range])
    }

    pub(crate) fn kern_data(&self) -> Option<&crate::shaping::KernData> {
        self.derived
            .kern
            .get_or_init(|| crate::shaping::parse_kern(self))
            .as_ref()
    }

    pub(crate) fn gsub_data(&self) -> Option<&crate::shaping::GsubData> {
        self.derived
            .gsub
            .get_or_init(|| crate::shaping::parse_gsub(self))
            .as_ref()
    }

    pub(crate) fn glyph_vertical_metrics(&self, id: u16) -> Result<Option<(u16, i16)>, String> {
        let Some((metrics, count)) = self.vertical_metrics else {
            return Ok(None);
        };
        let advance = u16_at(metrics, usize::from(id.min(count - 1)) * 4)
            .ok_or("truncated vertical advance")?;
        let offset = if id < count {
            usize::from(id) * 4 + 2
        } else {
            usize::from(count) * 4 + usize::from(id - count) * 2
        };
        let bearing = u16_at(metrics, offset).ok_or("truncated vertical bearing")? as i16;
        Ok(Some((advance, bearing)))
    }

    pub fn data(&self) -> &[u8] {
        self.data
    }
    pub fn units_per_em(&self) -> u16 {
        self.units
    }
    pub fn bbox(&self) -> [i16; 4] {
        self.bbox
    }
    pub fn ascender(&self) -> i16 {
        self.metric_values.ascender
    }
    pub fn descender(&self) -> i16 {
        self.metric_values.descender
    }
    pub fn line_gap(&self) -> i16 {
        self.metric_values.line_gap
    }
    pub fn clipping_ascent(&self) -> u16 {
        self.metric_values.clipping_ascent
    }
    pub fn clipping_descent(&self) -> u16 {
        self.metric_values.clipping_descent
    }
    pub fn caret_slope_rise(&self) -> i16 {
        self.metric_values.caret_slope_rise
    }
    pub fn caret_slope_run(&self) -> i16 {
        self.metric_values.caret_slope_run
    }
    pub fn caret_offset(&self) -> i16 {
        self.metric_values.caret_offset
    }
    pub fn cap_height(&self) -> i16 {
        self.metric_values.cap_height
    }
    /// Height above the baseline from OS/2 sxHeight, or actual x geometry.
    /// Returns None when neither source supplies a usable positive height.
    pub fn x_height(&self) -> Option<i16> {
        self.metric_values.x_height
    }
    pub fn subscript_x_size(&self) -> i16 {
        self.metric_values.subscript_x_size
    }
    pub fn subscript_y_size(&self) -> i16 {
        self.metric_values.subscript_y_size
    }
    pub fn subscript_x_offset(&self) -> i16 {
        self.metric_values.subscript_x_offset
    }
    pub fn subscript_y_offset(&self) -> i16 {
        self.metric_values.subscript_y_offset
    }
    pub fn superscript_x_size(&self) -> i16 {
        self.metric_values.superscript_x_size
    }
    pub fn superscript_y_size(&self) -> i16 {
        self.metric_values.superscript_y_size
    }
    pub fn superscript_x_offset(&self) -> i16 {
        self.metric_values.superscript_x_offset
    }
    pub fn superscript_y_offset(&self) -> i16 {
        self.metric_values.superscript_y_offset
    }
    pub fn strikeout_size(&self) -> i16 {
        self.metric_values.strikeout_size
    }
    pub fn strikeout_position(&self) -> i16 {
        self.metric_values.strikeout_position
    }
    pub fn underline_thickness(&self) -> i16 {
        self.metric_values.underline_thickness
    }
    pub fn underline_position(&self) -> i16 {
        self.metric_values.underline_position
    }
    /// Varied vertical font-wide metrics from vhea, when that table is present.
    pub fn vertical_metrics(&self) -> Option<VerticalMetrics> {
        self.vertical_metric_values
    }
    /// Varied gasp ranges, including MVAR gsp0..gsp9 adjustments.
    pub fn gasp_ranges(&self) -> &[GaspRange] {
        &self.derived.gasp_ranges
    }

    /// Control-value-table entries after selected `cvar` variation deltas.
    pub fn cvt_values(&self) -> Option<&[i16]> {
        self.derived.cvt_values.as_deref()
    }
    pub fn italic_angle(&self) -> f32 {
        self.angle
    }
    pub fn postscript_name(&self) -> &str {
        &self.derived.name
    }

    pub fn is_variable(&self) -> bool {
        self.variation.is_some()
    }

    pub fn variation_axes(&self) -> &[VariationAxis] {
        self.variation.as_ref().map_or(&[], |data| data.axes())
    }

    pub fn named_instances(&self) -> &[VariationInstance] {
        self.variation.as_ref().map_or(&[], |data| data.instances())
    }

    pub fn variation_coordinates(&self) -> &[f32] {
        &self.derived.variation_coordinates
    }

    pub fn normalized_variation(&self) -> &[f32] {
        &self.derived.variation_normalized
    }

    /// Select a design-space location by user-scale axis coordinates.
    /// Unspecified axes keep their defaults; out-of-range values are clamped.
    pub fn with_variation(&self, location: &[(&str, f32)]) -> Result<Self, String> {
        Self::parse_with_request(self.data, Some(VariationRequest::Axes(location)))
    }

    /// Select a named `fvar` instance by subfamily or PostScript name.
    pub fn with_named_instance(&self, name: &str) -> Result<Self, String> {
        Self::parse_with_request(self.data, Some(VariationRequest::Named(name)))
    }

    pub(crate) fn variation_deltas(
        &self,
        glyph_id: u16,
        points: usize,
        composite: bool,
        base_x: &[f32],
        base_y: &[f32],
        contours: &[Range<usize>],
    ) -> Result<Option<GlyphDeltas>, String> {
        let Some(variation) = &self.variation else {
            return Ok(None);
        };
        variation.glyph_deltas(
            &self.derived.variation_normalized,
            &GlyphVariation {
                glyph_id,
                points,
                composite,
                base_x,
                base_y,
                contours,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BUNDLED_FONT;

    const CFF: &[u8] = include_bytes!("../../../conformance/fixtures/cff/lmroman10-regular.otf");

    #[test]
    fn owned_faces_match_a_fresh_parse_and_share_glyphs() {
        for data in [BUNDLED_FONT, CFF] {
            let fresh = Font::parse(data).unwrap();
            let copy: OwnedFont = OwnedFont::copy_of(&fresh);
            for owned in [OwnedFont::parse(data.to_vec()).unwrap(), copy] {
                assert!(owned.parsed.is_some());
                let font = owned.font().unwrap();
                assert_eq!(font.data(), data);
                assert_eq!(font.postscript_name(), fresh.postscript_name());
                assert_eq!(font.outline_format(), fresh.outline_format());
                assert_eq!(font.cff1_info().is_some(), fresh.cff1_info().is_some());
                if let (Some(info), Some(expected)) = (font.cff1_info(), fresh.cff1_info()) {
                    assert_eq!(info.data, expected.data);
                    assert_eq!(info.postscript_name, expected.postscript_name);
                }
                for id in 0..fresh.glyph_count() {
                    assert_eq!(font.glyph_metrics(id), fresh.glyph_metrics(id));
                    assert_eq!(
                        font.outline(id).map(|outline| outline.svg_path()),
                        fresh.outline(id).map(|outline| outline.svg_path())
                    );
                }
                for code in 0..0x3000 {
                    let glyph = |font: &Font<'_>| {
                        let glyph = font.glyph(char::from_u32(code)?)?;
                        Some((glyph.id, glyph.advance))
                    };
                    assert_eq!(glyph(&font), glyph(&fresh));
                    assert_eq!(glyph(&font), glyph(&fresh));
                }
                let first = std::ptr::from_ref(font.cached_glyph(1).unwrap().path());
                let again = owned.font().unwrap();
                assert!(std::ptr::eq(first, again.cached_glyph(1).unwrap().path()));
            }
        }
    }
}
