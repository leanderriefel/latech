//! Bounded OpenType TrueType variation data (`fvar`, `avar`, `gvar`, `HVAR`,
//! `VVAR`, `MVAR`, `STAT`, `cvar`).
//!
//! The supported subset applies design-space coordinates to TrueType `glyf`
//! outlines, horizontal and vertical advances and side bearings (from
//! `HVAR`/`VVAR` or `gvar` phantom points), font-wide horizontal and vertical
//! metrics, gasp ranges, STAT-driven named style selection and CVT values.
//! `avar` version 1.0 segment maps and bounded version 2.0 variation-store
//! mapping are supported. CFF2, GSUB/GPOS variation data and TrueType hinting
//! programs remain outside this module; `cvar` supplies varied CVT values
//! without executing hint bytecode.

use std::ops::Range;

use crate::font::u16_at;

const MAX_AXES: usize = 64;
const MAX_NAMED_INSTANCES: usize = 1024;
const MAX_STAT_AXES: usize = 256;
const MAX_STAT_AXIS_VALUES: usize = 4096;
const STAT_OLDER_SIBLING_FONT_ATTRIBUTE: u16 = 0x0001;
const MAX_TUPLES_PER_GLYPH: usize = 4095;
const MAX_GLYPH_VARIATION_WORK: usize = 8_000_000;
const MAX_CVAR_WORK: usize = 8_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct VariationAxis {
    pub tag: String,
    pub name: String,
    pub min: f32,
    pub default_value: f32,
    pub max: f32,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VariationInstance {
    pub name: String,
    pub postscript_name: Option<String>,
    pub coordinates: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GlyphDeltas {
    pub x: Vec<f32>,
    pub y: Vec<f32>,
}

pub(crate) struct GlyphVariation<'a> {
    pub glyph_id: u16,
    pub points: usize,
    pub composite: bool,
    pub base_x: &'a [f32],
    pub base_y: &'a [f32],
    pub contours: &'a [Range<usize>],
}

#[derive(Debug)]
pub(crate) struct VariationData<'a> {
    axes: Vec<VariationAxis>,
    instances: Vec<VariationInstance>,
    avar: Option<Avar<'a>>,
    gvar: Option<Gvar<'a>>,
    hvar: Option<Hvar<'a>>,
    vvar: Option<Vvar<'a>>,
    mvar: Option<Mvar<'a>>,
    stat: Option<Stat>,
    cvar: Option<Cvar>,
}

#[derive(Debug)]
struct Avar<'a> {
    maps: Vec<Vec<(f32, f32)>>,
    v2: Option<AvarV2<'a>>,
}

#[derive(Debug)]
struct AvarV2<'a> {
    index_map: Option<DeltaSetIndexMap<'a>>,
    store: Option<ItemVariationStore<'a>>,
}

#[derive(Debug)]
struct Stat {
    axes: Vec<StatAxis>,
    values: Vec<StatAxisValue>,
    fallback_name: Option<String>,
}

#[derive(Debug)]
struct StatAxis {
    tag: String,
}

#[derive(Debug)]
struct StatAxisValue {
    name: String,
    older_sibling: bool,
    entries: Vec<(usize, f32)>,
}

#[derive(Debug)]
struct Gvar<'a> {
    data: &'a [u8],
    axis_count: usize,
    shared_tuples: Vec<Vec<f32>>,
    data_offset: usize,
    offsets: Vec<usize>,
}

#[derive(Debug)]
struct Hvar<'a> {
    store: ItemVariationStore<'a>,
    advance_map: Option<DeltaSetIndexMap<'a>>,
    lsb_map: Option<DeltaSetIndexMap<'a>>,
    rsb_map: Option<DeltaSetIndexMap<'a>>,
}

#[derive(Debug)]
struct Vvar<'a> {
    store: ItemVariationStore<'a>,
    advance_map: Option<DeltaSetIndexMap<'a>>,
    tsb_map: Option<DeltaSetIndexMap<'a>>,
    bsb_map: Option<DeltaSetIndexMap<'a>>,
}

#[derive(Debug)]
struct Cvar {
    tuples: Vec<CvarTuple>,
}

#[derive(Debug)]
struct CvarTuple {
    start: Vec<f32>,
    peak: Vec<f32>,
    end: Vec<f32>,
    points: CvarPoints,
    deltas: Vec<f32>,
}

#[derive(Debug)]
enum CvarPoints {
    All,
    Explicit(Vec<usize>),
}

#[derive(Debug)]
struct Mvar<'a> {
    store: Option<ItemVariationStore<'a>>,
    records: Vec<MvarRecord>,
}

#[derive(Debug)]
struct MvarRecord {
    tag: [u8; 4],
    outer: usize,
    inner: usize,
}

#[derive(Debug)]
struct ItemVariationStore<'a> {
    regions: Vec<Vec<(f32, f32, f32)>>,
    data: Vec<Option<ItemVariationData<'a>>>,
}

#[derive(Debug)]
struct ItemVariationData<'a> {
    item_count: usize,
    word_delta_count: usize,
    long_words: bool,
    region_indexes: Vec<usize>,
    rows: &'a [u8],
}

#[derive(Debug)]
struct DeltaSetIndexMap<'a> {
    inner_bits: u32,
    entry_size: usize,
    map_count: usize,
    entries: &'a [u8],
}

struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn at(value: &'a [u8], position: usize) -> Result<Self, String> {
        if position > value.len() {
            return Err("variation table offset outside table".into());
        }
        Ok(Self {
            data: value,
            position,
        })
    }

    fn bytes(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .position
            .checked_add(count)
            .ok_or("variation table range overflow")?;
        let bytes = self
            .data
            .get(self.position..end)
            .ok_or("truncated variation table")?;
        self.position = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn i16(&mut self) -> Result<i16, String> {
        Ok(self.u16()? as i16)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.bytes(4)?;
        Ok(u32::from_be_bytes(bytes.try_into().expect("four bytes")))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    fn f2dot14(&mut self) -> Result<f32, String> {
        Ok(f32::from(self.i16()?) / 16384.0)
    }
}

fn fixed_to_f32(value: i32) -> f32 {
    value as f32 / 65536.0
}

struct NameTable<'a> {
    data: &'a [u8],
    count: usize,
    storage: usize,
}

impl<'a> NameTable<'a> {
    fn parse(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 6 {
            return Err("truncated name table".into());
        }
        let count = usize::from(u16_at(data, 2).ok_or("truncated name count")?);
        let storage = usize::from(u16_at(data, 4).ok_or("truncated name storage")?);
        let end = 6_usize
            .checked_add(count.checked_mul(12).ok_or("name record range overflow")?)
            .ok_or("name record range overflow")?;
        if end > data.len() || storage > data.len() {
            return Err("name records outside table".into());
        }
        Ok(Self {
            data,
            count,
            storage,
        })
    }

    fn lookup(&self, id: u16) -> Option<String> {
        let mut best: Option<(u8, String)> = None;
        for index in 0..self.count {
            let record = &self.data[6 + 12 * index..6 + 12 * (index + 1)];
            let platform = u16::from_be_bytes([record[0], record[1]]);
            let encoding = u16::from_be_bytes([record[2], record[3]]);
            let language = u16::from_be_bytes([record[4], record[5]]);
            if u16::from_be_bytes([record[6], record[7]]) != id {
                continue;
            }
            let length = usize::from(u16::from_be_bytes([record[8], record[9]]));
            let offset = usize::from(u16::from_be_bytes([record[10], record[11]]));
            let Some(bytes) = self
                .storage
                .checked_add(offset)
                .and_then(|start| start.checked_add(length))
                .and_then(|end| self.data.get(self.storage + offset..end))
            else {
                continue;
            };
            let (priority, text) = match platform {
                3 | 0 if length.is_multiple_of(2) => {
                    let words: Vec<u16> = bytes
                        .chunks_exact(2)
                        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                        .collect();
                    let Ok(text) = String::from_utf16(&words) else {
                        continue;
                    };
                    let priority = if platform == 3 && language == 0x0409 {
                        0
                    } else if platform == 3 && encoding == 10 {
                        1
                    } else if platform == 3 {
                        2
                    } else {
                        3
                    };
                    (priority, text)
                }
                1 => (4, bytes.iter().map(|&byte| char::from(byte)).collect()),
                _ => continue,
            };
            if text.is_empty() || text.len() > 4096 {
                continue;
            }
            if best.as_ref().is_none_or(|(current, _)| priority < *current) {
                best = Some((priority, text));
            }
        }
        best.map(|(_, text)| text)
    }

    fn required(&self, id: u16, context: &str) -> Result<String, String> {
        self.lookup(id)
            .ok_or_else(|| format!("missing name ID {id} for {context}"))
    }
}

impl Stat {
    fn parse(data: &[u8], names: &NameTable<'_>) -> Result<Self, String> {
        if data.len() < 18 {
            return Err("truncated STAT header".into());
        }
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor > 2 {
            return Err(format!(
                "unsupported STAT table version {major}.{minor}; only 1.0 through 1.2 are supported"
            ));
        }
        let axis_size = usize::from(cursor.u16()?);
        let axis_count = usize::from(cursor.u16()?);
        let axes_offset = cursor.u32()? as usize;
        let value_count = usize::from(cursor.u16()?);
        let values_offset = cursor.u32()? as usize;
        if minor >= 1 && data.len() < 20 {
            return Err("truncated STAT header".into());
        }
        let fallback_name = if minor >= 1 {
            let name_id = cursor.u16()?;
            Some(names.required(name_id, "STAT elided fallback name")?)
        } else {
            None
        };
        if axis_size < 8 {
            return Err("invalid STAT design axis record size".into());
        }
        if axis_count == 0 && value_count > 0 {
            return Err("STAT axis values require a design axis".into());
        }
        if axis_count > MAX_STAT_AXES {
            return Err("STAT design axis limit exceeded".into());
        }
        if value_count > MAX_STAT_AXIS_VALUES {
            return Err("STAT axis value limit exceeded".into());
        }
        let mut axes = Vec::with_capacity(axis_count);
        if axis_count == 0 {
            if axes_offset != 0 {
                return Err("STAT design axis offset must be zero without axes".into());
            }
        } else {
            if axes_offset == 0 || axes_offset >= data.len() {
                return Err("STAT design axes outside table".into());
            }
            let axes_bytes = axis_count
                .checked_mul(axis_size)
                .ok_or("STAT design axes range overflow")?;
            let axes_end = axes_offset
                .checked_add(axes_bytes)
                .ok_or("STAT design axes range overflow")?;
            if axes_end > data.len() {
                return Err("STAT design axes outside table".into());
            }
            let mut axis_cursor = Cursor::at(data, axes_offset)?;
            for _ in 0..axis_count {
                let tag_bytes = axis_cursor.bytes(4)?;
                if !tag_bytes.iter().all(|&byte| (0x20..=0x7e).contains(&byte)) {
                    return Err("STAT axis tag is not printable ASCII".into());
                }
                let tag = std::str::from_utf8(tag_bytes)
                    .map_err(|_| "STAT axis tag is not UTF-8")?
                    .to_owned();
                if axes.iter().any(|axis: &StatAxis| axis.tag == tag) {
                    return Err("duplicate STAT design axis tag".into());
                }
                let name_id = axis_cursor.u16()?;
                let _ordering = axis_cursor.u16()?;
                names.required(name_id, "STAT design axis")?;
                if axis_size > 8 {
                    axis_cursor.bytes(axis_size - 8)?;
                }
                axes.push(StatAxis { tag });
            }
        }
        let mut values = Vec::with_capacity(value_count);
        if value_count == 0 {
            if values_offset != 0 {
                return Err("STAT axis value offset must be zero without values".into());
            }
        } else {
            if values_offset == 0 || values_offset >= data.len() {
                return Err("STAT axis value offsets outside table".into());
            }
            let offsets_bytes = value_count
                .checked_mul(2)
                .ok_or("STAT axis value offsets range overflow")?;
            let offsets_end = values_offset
                .checked_add(offsets_bytes)
                .ok_or("STAT axis value offsets range overflow")?;
            if offsets_end > data.len() {
                return Err("STAT axis value offsets outside table".into());
            }
            let mut offsets_cursor = Cursor::at(data, values_offset)?;
            let mut offsets = Vec::with_capacity(value_count);
            for _ in 0..value_count {
                offsets.push(usize::from(offsets_cursor.u16()?));
            }
            for relative in offsets {
                let start = values_offset
                    .checked_add(relative)
                    .ok_or("STAT axis value table range overflow")?;
                if start >= data.len() {
                    return Err("STAT axis value table outside table".into());
                }
                let mut value_cursor = Cursor::at(data, start)?;
                let format = value_cursor.u16()?;
                let (flags, name, entries) = match format {
                    1 => {
                        let axis_index = usize::from(value_cursor.u16()?);
                        validate_stat_axis(&axes, axis_index)?;
                        let flags = value_cursor.u16()?;
                        let name_id = value_cursor.u16()?;
                        let name = names.required(name_id, "STAT axis value")?;
                        let value = fixed_to_f32(value_cursor.i32()?);
                        (flags, name, vec![(axis_index, value)])
                    }
                    2 => {
                        let axis_index = usize::from(value_cursor.u16()?);
                        validate_stat_axis(&axes, axis_index)?;
                        let flags = value_cursor.u16()?;
                        let name_id = value_cursor.u16()?;
                        let name = names.required(name_id, "STAT axis value")?;
                        let nominal = value_cursor.i32()?;
                        let minimum = value_cursor.i32()?;
                        let maximum = value_cursor.i32()?;
                        if minimum > nominal || nominal > maximum {
                            return Err("invalid STAT axis value range".into());
                        }
                        (flags, name, vec![(axis_index, fixed_to_f32(nominal))])
                    }
                    3 => {
                        let axis_index = usize::from(value_cursor.u16()?);
                        validate_stat_axis(&axes, axis_index)?;
                        let flags = value_cursor.u16()?;
                        let name_id = value_cursor.u16()?;
                        let name = names.required(name_id, "STAT axis value")?;
                        let value = fixed_to_f32(value_cursor.i32()?);
                        let _linked = fixed_to_f32(value_cursor.i32()?);
                        (flags, name, vec![(axis_index, value)])
                    }
                    4 => {
                        if minor < 2 {
                            return Err(
                                "STAT axis value format 4 requires table version 1.2".into()
                            );
                        }
                        let combo_count = usize::from(value_cursor.u16()?);
                        if combo_count <= 1 {
                            return Err("invalid STAT format 4 axis count".into());
                        }
                        if combo_count > MAX_STAT_AXES {
                            return Err("STAT format 4 axis limit exceeded".into());
                        }
                        let flags = value_cursor.u16()?;
                        let name_id = value_cursor.u16()?;
                        let name = names.required(name_id, "STAT axis value")?;
                        let mut combo = Vec::with_capacity(combo_count);
                        for _ in 0..combo_count {
                            let axis_index = usize::from(value_cursor.u16()?);
                            validate_stat_axis(&axes, axis_index)?;
                            if combo.iter().any(|(existing, _)| *existing == axis_index) {
                                return Err("duplicate STAT format 4 axis".into());
                            }
                            let value = fixed_to_f32(value_cursor.i32()?);
                            combo.push((axis_index, value));
                        }
                        combo.sort_unstable_by_key(|&(axis_index, _)| axis_index);
                        (flags, name, combo)
                    }
                    _ => return Err(format!("unsupported STAT axis value format {format}")),
                };
                if flags & 0xfffc != 0 {
                    return Err("reserved STAT axis value flag".into());
                }
                values.push(StatAxisValue {
                    name,
                    older_sibling: flags & STAT_OLDER_SIBLING_FONT_ATTRIBUTE != 0,
                    entries,
                });
            }
        }
        Ok(Self {
            axes,
            values,
            fallback_name,
        })
    }

    fn resolve(&self, name: &str, axes: &[VariationAxis]) -> Result<Option<Vec<f32>>, String> {
        let matches: Vec<&StatAxisValue> = self
            .values
            .iter()
            .filter(|value| !value.older_sibling && value.name == name)
            .collect();
        if matches.is_empty() {
            if self.fallback_name.as_deref() == Some(name) {
                return Ok(Some(axes.iter().map(|axis| axis.default_value).collect()));
            }
            return Ok(None);
        }
        let combos: Vec<&StatAxisValue> = matches
            .iter()
            .copied()
            .filter(|value| value.entries.len() > 1)
            .collect();
        let selected: Vec<&StatAxisValue> = if let Some(first) = combos.first() {
            if combos.iter().any(|value| value.entries != first.entries) {
                return Err(format!("ambiguous STAT axis value name {name:?}"));
            }
            vec![*first]
        } else {
            matches
        };
        let mut coordinates: Vec<f32> = axes.iter().map(|axis| axis.default_value).collect();
        let mut applied = vec![false; axes.len()];
        for value in selected {
            for &(stat_axis, coordinate) in &value.entries {
                let tag = &self.axes[stat_axis].tag;
                let Some(index) = axes.iter().position(|axis| axis.tag == *tag) else {
                    continue;
                };
                let axis = &axes[index];
                if !(axis.min..=axis.max).contains(&coordinate) {
                    return Err(format!(
                        "STAT axis value {name:?} outside fvar axis {tag:?} range"
                    ));
                }
                if applied[index] && coordinates[index] != coordinate {
                    return Err(format!("ambiguous STAT axis value name {name:?}"));
                }
                applied[index] = true;
                coordinates[index] = coordinate;
            }
        }
        Ok(Some(coordinates))
    }
}

fn validate_stat_axis(axes: &[StatAxis], index: usize) -> Result<(), String> {
    if index < axes.len() {
        Ok(())
    } else {
        Err("STAT axis value references unknown design axis".into())
    }
}

impl<'a> VariationData<'a> {
    pub(crate) fn parse(
        data: &'a [u8],
        glyph_count: u16,
        cvt_count: Option<usize>,
    ) -> Result<Option<Self>, String> {
        let Some(range) = crate::font::optional_table_range(data, b"fvar")? else {
            return Ok(None);
        };
        let name_table = NameTable::parse(crate::font::table(data, b"name")?)?;
        let fvar = &data[range];
        let (axes, instances) = parse_fvar(fvar, &name_table)?;
        let avar = match crate::font::optional_table_range(data, b"avar")? {
            Some(range) => Some(Avar::parse(&data[range], axes.len())?),
            None => None,
        };
        let gvar = match crate::font::optional_table_range(data, b"gvar")? {
            Some(range) => Some(Gvar::parse(&data[range], axes.len(), glyph_count)?),
            None => None,
        };
        let hvar = match crate::font::optional_table_range(data, b"HVAR")? {
            Some(range) => Some(Hvar::parse(&data[range], axes.len())?),
            None => None,
        };
        let vvar = match crate::font::optional_table_range(data, b"VVAR")? {
            Some(range) => Some(Vvar::parse(&data[range], axes.len())?),
            None => None,
        };
        let mvar = match crate::font::optional_table_range(data, b"MVAR")? {
            Some(range) => Some(Mvar::parse(&data[range], axes.len())?),
            None => None,
        };
        let stat = match crate::font::optional_table_range(data, b"STAT")? {
            Some(range) => Some(Stat::parse(&data[range], &name_table)?),
            None => None,
        };
        let cvar = match crate::font::optional_table_range(data, b"cvar")? {
            Some(range) => {
                let count = cvt_count.ok_or("cvar requires a cvt table")?;
                Some(Cvar::parse(&data[range], axes.len(), count)?)
            }
            None => None,
        };
        Ok(Some(Self {
            axes,
            instances,
            avar,
            gvar,
            hvar,
            vvar,
            mvar,
            stat,
            cvar,
        }))
    }

    pub(crate) fn axes(&self) -> &[VariationAxis] {
        &self.axes
    }

    pub(crate) fn instances(&self) -> &[VariationInstance] {
        &self.instances
    }

    pub(crate) fn default_coordinates(&self) -> Vec<f32> {
        self.axes.iter().map(|axis| axis.default_value).collect()
    }

    pub(crate) fn resolve_axes(&self, requested: &[(&str, f32)]) -> Result<Vec<f32>, String> {
        let mut coordinates = self.default_coordinates();
        let mut seen = vec![false; self.axes.len()];
        for &(tag, value) in requested {
            if !value.is_finite() {
                return Err(format!("variation axis {tag:?} value must be finite"));
            }
            let Some(index) = self.axes.iter().position(|axis| axis.tag == tag) else {
                return Err(format!("font has no variation axis {tag:?}"));
            };
            if std::mem::replace(&mut seen[index], true) {
                return Err(format!(
                    "variation axis {tag:?} was specified more than once"
                ));
            }
            let axis = &self.axes[index];
            coordinates[index] = value.clamp(axis.min, axis.max);
        }
        Ok(coordinates)
    }

    pub(crate) fn named_instance(&self, name: &str) -> Result<Vec<f32>, String> {
        if let Some(instance) = self
            .instances
            .iter()
            .find(|instance| instance.name == name)
            .or_else(|| {
                self.instances
                    .iter()
                    .find(|instance| instance.postscript_name.as_deref() == Some(name))
            })
        {
            return Ok(instance.coordinates.clone());
        }
        if name == "default" {
            return Ok(self.default_coordinates());
        }
        if let Some(stat) = &self.stat
            && let Some(coordinates) = stat.resolve(name, &self.axes)?
        {
            return Ok(coordinates);
        }
        Err(format!("font has no named variation instance {name:?}"))
    }

    pub(crate) fn normalize(&self, coordinates: &[f32]) -> Result<Vec<f32>, String> {
        if let Some(avar) = &self.avar
            && let Some(v2) = &avar.v2
        {
            let mut coords_16_16 = Vec::with_capacity(self.axes.len());
            for (index, (axis, &coordinate)) in self.axes.iter().zip(coordinates).enumerate() {
                let value = coordinate.clamp(axis.min, axis.max);
                let normalized = if value == axis.default_value {
                    0.0_f32
                } else if value < axis.default_value {
                    (value - axis.default_value) / (axis.default_value - axis.min)
                } else {
                    (value - axis.default_value) / (axis.max - axis.default_value)
                };
                let default_16_16 = round_half_up_f32(normalized * 65536.0_f32) as i32;
                let mapped = avar.map_f32(index, default_16_16 as f32 / 65536.0_f32);
                coords_16_16.push(round_half_up_f32(mapped * 65536.0_f32) as i32);
            }
            v2.map(&mut coords_16_16)?;
            return Ok(coords_16_16
                .into_iter()
                .map(|value| ((i64::from(value) + 2) >> 2) as f32 / 16384.0)
                .collect());
        }
        let mut normalized = Vec::with_capacity(self.axes.len());
        for (index, (axis, &coordinate)) in self.axes.iter().zip(coordinates).enumerate() {
            let raw = ((coordinate.clamp(axis.min, axis.max) as f64) * 65536.0).round() as i64;
            let min = f64::from(axis.min) * 65536.0;
            let default = f64::from(axis.default_value) * 65536.0;
            let max = f64::from(axis.max) * 65536.0;
            let mut value = if raw < default.round() as i64 {
                let denominator = default - min;
                if denominator <= 0.0 {
                    0.0
                } else {
                    -((default.round() as i64 - raw) as f64 / denominator)
                }
            } else if raw > default.round() as i64 {
                let denominator = max - default;
                if denominator <= 0.0 {
                    0.0
                } else {
                    (raw - default.round() as i64) as f64 / denominator
                }
            } else {
                0.0
            };
            if let Some(avar) = &self.avar {
                value = avar.map(index, value).clamp(-1.0, 1.0);
            }
            value = value.clamp(-1.0, 1.0);
            // OpenType 16.16 -> 2.14 rounds by adding 2 and shifting by 2.
            let quantized = ((value * 65536.0).round() as i64 + 2) >> 2;
            normalized.push(quantized as f32 / 16384.0);
        }
        Ok(normalized)
    }

    pub(crate) fn is_default_normalized(normalized: &[f32]) -> bool {
        normalized.iter().all(|&value| value == 0.0)
    }

    pub(crate) fn advance_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Vec<f32>, String> {
        match &self.hvar {
            Some(hvar) => hvar.advance_deltas(normalized, glyph_count),
            None => Ok(vec![0.0; usize::from(glyph_count)]),
        }
    }

    pub(crate) fn has_hvar(&self) -> bool {
        self.hvar.is_some()
    }

    pub(crate) fn horizontal_left_side_bearing_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        match &self.hvar {
            Some(hvar) => hvar.side_bearing_deltas(hvar.lsb_map.as_ref(), normalized, glyph_count),
            None => Ok(None),
        }
    }

    pub(crate) fn horizontal_right_side_bearing_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        match &self.hvar {
            Some(hvar) => hvar.side_bearing_deltas(hvar.rsb_map.as_ref(), normalized, glyph_count),
            None => Ok(None),
        }
    }

    pub(crate) fn has_vvar(&self) -> bool {
        self.vvar.is_some()
    }

    pub(crate) fn vertical_advance_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Vec<f32>, String> {
        match &self.vvar {
            Some(vvar) => vvar.metric_deltas(vvar.advance_map.as_ref(), normalized, glyph_count),
            None => Ok(vec![0.0; usize::from(glyph_count)]),
        }
    }

    pub(crate) fn vertical_top_side_bearing_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        match &self.vvar {
            Some(vvar) => vvar.side_bearing_deltas(vvar.tsb_map.as_ref(), normalized, glyph_count),
            None => Ok(None),
        }
    }

    pub(crate) fn vertical_bottom_side_bearing_deltas(
        &self,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        match &self.vvar {
            Some(vvar) => vvar.side_bearing_deltas(vvar.bsb_map.as_ref(), normalized, glyph_count),
            None => Ok(None),
        }
    }

    pub(crate) fn has_cvar(&self) -> bool {
        self.cvar.is_some()
    }

    pub(crate) fn cvt_deltas(
        &self,
        normalized: &[f32],
        cvt_count: usize,
    ) -> Result<Vec<f32>, String> {
        match &self.cvar {
            Some(cvar) => cvar.deltas(normalized, cvt_count),
            None => Ok(vec![0.0; cvt_count]),
        }
    }

    fn phantom_point_deltas(
        &self,
        normalized: &[f32],
        glyph_id: u16,
        points: usize,
        composite: bool,
    ) -> Result<Option<GlyphDeltas>, String> {
        let Some(gvar) = &self.gvar else {
            return Ok(None);
        };
        if Self::is_default_normalized(normalized) {
            return Ok(None);
        }
        // Phantom points are never interpolated by contour IUP, and their
        // deltas do not depend on outline coordinates. Reuse the full tuple
        // decoder with zeroed coordinates and no contours so table validation,
        // packed-point decoding and work limits stay identical.
        let base_x = if composite {
            Vec::new()
        } else {
            vec![0.0; points]
        };
        let base_y = if composite {
            Vec::new()
        } else {
            vec![0.0; points]
        };
        let glyph = GlyphVariation {
            glyph_id,
            points,
            composite,
            base_x: &base_x,
            base_y: &base_y,
            contours: &[],
        };
        gvar.glyph_deltas(normalized, &glyph)
    }

    /// Horizontal phantom-point deltas in design units. Phantom points follow
    /// the glyph's outline or component points; only X deltas affect metrics.
    pub(crate) fn phantom_deltas(
        &self,
        normalized: &[f32],
        glyph_id: u16,
        points: usize,
        composite: bool,
    ) -> Result<(f32, f32), String> {
        let Some(deltas) = self.phantom_point_deltas(normalized, glyph_id, points, composite)?
        else {
            return Ok((0.0, 0.0));
        };
        Ok((deltas.x[points], deltas.x[points + 1]))
    }

    /// Vertical phantom-point deltas in design units. Only Y deltas on the
    /// top and bottom phantom points affect vertical metrics.
    pub(crate) fn vertical_phantom_deltas(
        &self,
        normalized: &[f32],
        glyph_id: u16,
        points: usize,
        composite: bool,
    ) -> Result<(f32, f32), String> {
        let Some(deltas) = self.phantom_point_deltas(normalized, glyph_id, points, composite)?
        else {
            return Ok((0.0, 0.0));
        };
        Ok((deltas.y[points + 2], deltas.y[points + 3]))
    }

    pub(crate) fn metric_deltas(&self, normalized: &[f32]) -> Result<Vec<([u8; 4], f32)>, String> {
        let Some(mvar) = &self.mvar else {
            return Ok(Vec::new());
        };
        mvar.deltas(normalized)
    }

    pub(crate) fn glyph_deltas(
        &self,
        normalized: &[f32],
        glyph: &GlyphVariation<'_>,
    ) -> Result<Option<GlyphDeltas>, String> {
        let Some(gvar) = &self.gvar else {
            return Ok(None);
        };
        if Self::is_default_normalized(normalized) {
            return Ok(None);
        }
        if glyph.composite {
            if !glyph.base_x.is_empty() || !glyph.base_y.is_empty() || !glyph.contours.is_empty() {
                return Err("composite variation requires no outline points".into());
            }
        } else if glyph.base_x.len() != glyph.points || glyph.base_y.len() != glyph.points {
            return Err("variation point coordinates do not match point count".into());
        }
        gvar.glyph_deltas(normalized, glyph)
    }
}

fn round_half_up_f32(value: f32) -> f32 {
    (value + 0.5_f32).floor()
}

pub(crate) fn parse_cvt_values(data: &[u8]) -> Result<Vec<i16>, String> {
    if !data.len().is_multiple_of(2) {
        return Err("cvt table length must be a multiple of two".into());
    }
    Ok(data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_be_bytes(*pair))
        .collect())
}

impl<'a> Avar<'a> {
    fn parse(data: &'a [u8], axis_count: usize) -> Result<Self, String> {
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if !matches!(major, 1 | 2) || minor != 0 {
            return Err(format!(
                "unsupported avar table version {major}.{minor}; only 1.0 and 2.0 are supported"
            ));
        }
        let _reserved = cursor.u16()?;
        let map_count = usize::from(cursor.u16()?);
        if map_count != axis_count {
            return Err("avar axis segment map count does not match fvar".into());
        }
        let mut maps = Vec::with_capacity(map_count);
        for _ in 0..axis_count {
            let count = usize::from(cursor.u16()?);
            if !(2..=4096).contains(&count) {
                return Err("invalid avar position map count".into());
            }
            let mut map = Vec::with_capacity(count);
            let mut previous = f32::NEG_INFINITY;
            for _ in 0..count {
                let from = cursor.f2dot14()?;
                let to = cursor.f2dot14()?;
                if !(-1.0..=1.0).contains(&from) || !(-1.0..=1.0).contains(&to) || from <= previous
                {
                    return Err("invalid avar axis value map".into());
                }
                previous = from;
                map.push((from, to));
            }
            maps.push(map);
        }
        for map in &maps {
            if map.first().is_none_or(|entry| entry.0 != -1.0)
                || map.last().is_none_or(|entry| entry.0 != 1.0)
            {
                return Err("avar position map must span normalized -1 to 1".into());
            }
            if !map.iter().any(|entry| entry.0 == 0.0 && entry.1 == 0.0) {
                return Err("avar position map must map normalized zero to zero".into());
            }
        }
        let v2 = if major == 2 {
            if cursor
                .position
                .checked_add(8)
                .is_none_or(|end| end > data.len())
            {
                return Err("truncated avar version 2 tail".into());
            }
            let index_map_offset = cursor.u32()? as usize;
            let store_offset = cursor.u32()? as usize;
            let index_map = if index_map_offset == 0 {
                None
            } else if index_map_offset >= data.len() {
                return Err("avar delta-set index map outside table".into());
            } else {
                Some(DeltaSetIndexMap::parse(&data[index_map_offset..], "avar")?)
            };
            let store = if store_offset == 0 {
                None
            } else if store_offset >= data.len() {
                return Err("avar item variation store outside table".into());
            } else {
                Some(ItemVariationStore::parse(
                    &data[store_offset..],
                    axis_count,
                )?)
            };
            Some(AvarV2 { index_map, store })
        } else {
            None
        };
        Ok(Self { maps, v2 })
    }

    fn map_f32(&self, axis: usize, value: f32) -> f32 {
        let Some(map) = self.maps.get(axis) else {
            return value;
        };
        for &(from, to) in map {
            if value == from {
                return to;
            }
        }
        if value < map[0].0 {
            return value - map[0].0 + map[0].1;
        }
        let mut end = 1;
        while end < map.len() && value > map[end].0 {
            end += 1;
        }
        if end == map.len() {
            let (from, to) = map[map.len() - 1];
            return value - from + to;
        }
        let (from0, to0) = map[end - 1];
        let (from1, to1) = map[end];
        let span = from1 - from0;
        if span == 0.0 {
            return to1;
        }
        to0 + ((to1 - to0) * (value - from0)) / span
    }

    fn map(&self, axis: usize, value: f64) -> f64 {
        let Some(map) = self.maps.get(axis) else {
            return value;
        };
        let mut end = 1;
        while end < map.len() && f64::from(map[end].0) < value {
            end += 1;
        }
        let (from0, to0) = map[end - 1];
        let (from1, to1) = map[end];
        if f64::from(from1) == value {
            return f64::from(to1);
        }
        let span = f64::from(from1) - f64::from(from0);
        if span == 0.0 {
            return f64::from(to1);
        }
        let ratio = (value - f64::from(from0)) / span;
        f64::from(to0) + ratio * (f64::from(to1) - f64::from(to0))
    }
}

impl AvarV2<'_> {
    fn map(&self, coordinates: &mut [i32]) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let coords_2_14: Vec<i32> = coordinates
            .iter()
            .map(|&value| round_half_up_f32(value as f32 / 4.0_f32) as i32)
            .collect();
        let normalized: Vec<f32> = coords_2_14
            .iter()
            .map(|&value| value as f32 / 16384.0)
            .collect();
        let scalars = store.region_scalars(&normalized);
        let mut output = Vec::with_capacity(coordinates.len());
        for (axis, &value) in coordinates.iter().enumerate() {
            let (outer, inner) = match &self.index_map {
                Some(map) => map.lookup(axis)?,
                None => (0, axis),
            };
            let delta = if outer == 0xffff && inner == 0xffff {
                0.0_f32
            } else if outer >= store.data.len() {
                return Err("avar delta-set outer index outside item variation store".into());
            } else {
                store.delta(outer, inner, &scalars)?
            };
            let adjustment = round_half_up_f32(delta * 4.0_f32);
            if !adjustment.is_finite() {
                return Err("avar coordinate delta is not finite".into());
            }
            output.push((i64::from(value) + adjustment as i64).clamp(-65536, 65536) as i32);
        }
        coordinates.copy_from_slice(&output);
        Ok(())
    }
}

fn parse_fvar(
    data: &[u8],
    names: &NameTable<'_>,
) -> Result<(Vec<VariationAxis>, Vec<VariationInstance>), String> {
    if data.len() < 16 {
        return Err("truncated fvar header".into());
    }
    let mut cursor = Cursor::new(data);
    let major = cursor.u16()?;
    let minor = cursor.u16()?;
    if major != 1 || minor != 0 {
        return Err(format!(
            "unsupported fvar table version {major}.{minor}; only 1.0 is supported"
        ));
    }
    let axes_offset = usize::from(cursor.u16()?);
    let reserved = cursor.u16()?;
    let axis_count = usize::from(cursor.u16()?);
    let axis_size = usize::from(cursor.u16()?);
    let instance_count = usize::from(cursor.u16()?);
    let instance_size = usize::from(cursor.u16()?);
    if reserved != 2 {
        return Err("invalid fvar reserved field".into());
    }
    if axis_count == 0 || axis_count > MAX_AXES {
        return Err("variable font has an unsupported number of axes".into());
    }
    if instance_count > MAX_NAMED_INSTANCES {
        return Err("variable font named-instance limit exceeded".into());
    }
    if axis_size != 20 {
        return Err("unsupported fvar axis record size".into());
    }
    let expected_instance_size = 4 + 4 * axis_count;
    if instance_size != expected_instance_size && instance_size != expected_instance_size + 2 {
        return Err("unsupported fvar instance record size".into());
    }
    if axes_offset < 16 || axes_offset > data.len() {
        return Err("fvar axes outside table".into());
    }
    let axes_bytes = axis_count
        .checked_mul(axis_size)
        .ok_or("fvar axes range overflow")?;
    let instances_offset = axes_offset
        .checked_add(axes_bytes)
        .ok_or("fvar axes range overflow")?;
    let instances_bytes = instance_count
        .checked_mul(instance_size)
        .ok_or("fvar instance range overflow")?;
    let instances_end = instances_offset
        .checked_add(instances_bytes)
        .ok_or("fvar instance range overflow")?;
    if instances_end > data.len() {
        return Err("fvar records outside table".into());
    }
    let mut axes = Vec::with_capacity(axis_count);
    let mut axis_cursor = Cursor::at(data, axes_offset)?;
    let mut tags = Vec::with_capacity(axis_count);
    for _ in 0..axis_count {
        let tag_bytes = axis_cursor.bytes(4)?;
        if !tag_bytes.iter().all(|&byte| (0x20..=0x7e).contains(&byte)) {
            return Err("fvar axis tag is not printable ASCII".into());
        }
        let tag = std::str::from_utf8(tag_bytes)
            .map_err(|_| "fvar axis tag is not UTF-8")?
            .to_owned();
        if tags.contains(&tag) {
            return Err("duplicate fvar axis tag".into());
        }
        tags.push(tag.clone());
        let min = axis_cursor.i32()?;
        let default = axis_cursor.i32()?;
        let max = axis_cursor.i32()?;
        let flags = axis_cursor.u16()?;
        let name_id = axis_cursor.u16()?;
        if flags & 0xfffe != 0 {
            return Err("reserved fvar axis flag".into());
        }
        if min > default || default > max {
            return Err("invalid fvar axis range".into());
        }
        let name = names.required(name_id, "variation axis")?;
        axes.push(VariationAxis {
            tag,
            name,
            min: fixed_to_f32(min),
            default_value: fixed_to_f32(default),
            max: fixed_to_f32(max),
            hidden: flags & 1 != 0,
        });
    }
    let mut instances = Vec::with_capacity(instance_count);
    let mut instance_cursor = Cursor::at(data, instances_offset)?;
    for _ in 0..instance_count {
        let name_id = instance_cursor.u16()?;
        let flags = instance_cursor.u16()?;
        if flags != 0 {
            return Err("reserved fvar instance flag".into());
        }
        let mut coordinates = Vec::with_capacity(axis_count);
        for axis in &axes {
            let raw = instance_cursor.i32()?;
            let value = fixed_to_f32(raw);
            if !(axis.min..=axis.max).contains(&value) {
                return Err("fvar named instance coordinate outside axis range".into());
            }
            coordinates.push(value);
        }
        let postscript_name = if instance_size == expected_instance_size + 2 {
            match instance_cursor.u16()? {
                0xffff => None,
                id => Some(names.required(id, "variation instance PostScript name")?),
            }
        } else {
            None
        };
        let name = names.required(name_id, "named variation instance")?;
        instances.push(VariationInstance {
            name,
            postscript_name,
            coordinates,
        });
    }
    Ok((axes, instances))
}

fn region_scalar(instance: &[f32], start: &[f32], peak: &[f32], end: &[f32]) -> f32 {
    let mut scalar = 1.0_f32;
    for axis in 0..instance.len() {
        let (start, peak, end) = (start[axis], peak[axis], end[axis]);
        let ignores_axis =
            start > peak || peak > end || (start < 0.0 && end > 0.0 && peak != 0.0) || peak == 0.0;
        let axis_scalar = if ignores_axis {
            1.0
        } else if instance[axis] < start || instance[axis] > end {
            0.0
        } else if instance[axis] == peak {
            1.0
        } else if instance[axis] < peak {
            (instance[axis] - start) / (peak - start)
        } else {
            (end - instance[axis]) / (end - peak)
        };
        scalar *= axis_scalar;
    }
    scalar.clamp(0.0, 1.0)
}

struct TupleHeader {
    size: usize,
    flags: u16,
    peak: Vec<f32>,
    start: Vec<f32>,
    end: Vec<f32>,
}

impl<'a> Gvar<'a> {
    fn parse(data: &'a [u8], axis_count: usize, glyph_count: u16) -> Result<Self, String> {
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor != 0 {
            return Err(format!(
                "unsupported gvar table version {major}.{minor}; only 1.0 is supported"
            ));
        }
        let gvar_axes = usize::from(cursor.u16()?);
        if gvar_axes != axis_count {
            return Err("gvar axis count does not match fvar".into());
        }
        let shared_tuple_count = usize::from(cursor.u16()?);
        let shared_tuples_offset = cursor.u32()? as usize;
        let gvar_glyph_count = cursor.u16()?;
        if gvar_glyph_count != glyph_count {
            return Err("gvar glyph count does not match maxp".into());
        }
        let flags = cursor.u16()?;
        if flags & !1 != 0 {
            return Err("reserved gvar header flag".into());
        }
        let data_offset = cursor.u32()? as usize;
        if data_offset > data.len() {
            return Err("gvar glyph data offset outside table".into());
        }
        let shared_end = shared_tuple_count
            .checked_mul(axis_count)
            .and_then(|count| count.checked_mul(2))
            .and_then(|bytes| shared_tuples_offset.checked_add(bytes))
            .ok_or("gvar shared tuple range overflow")?;
        if shared_end > data.len() {
            return Err("gvar shared tuples outside table".into());
        }
        let mut shared_tuples = Vec::with_capacity(shared_tuple_count);
        let mut shared_cursor = Cursor::at(data, shared_tuples_offset)?;
        for _ in 0..shared_tuple_count {
            let mut tuple = Vec::with_capacity(axis_count);
            for _ in 0..axis_count {
                tuple.push(shared_cursor.f2dot14()?);
            }
            shared_tuples.push(tuple);
        }
        let offset_count = usize::from(glyph_count) + 1;
        let offsets_end = 20_usize
            .checked_add(offset_count * if flags & 1 != 0 { 4 } else { 2 })
            .ok_or("gvar offset array range overflow")?;
        if offsets_end > data.len() {
            return Err("truncated gvar offset array".into());
        }
        let mut offsets = Vec::with_capacity(offset_count);
        let mut previous = 0_usize;
        let mut offset_cursor = Cursor::at(data, 20)?;
        for _ in 0..offset_count {
            let offset = if flags & 1 != 0 {
                offset_cursor.u32()? as usize
            } else {
                usize::from(offset_cursor.u16()?) * 2
            };
            if offset < previous {
                return Err("gvar glyph data offsets are not monotonic".into());
            }
            let end = data_offset
                .checked_add(offset)
                .ok_or("gvar glyph data range overflow")?;
            if end > data.len() {
                return Err("gvar glyph data outside table".into());
            }
            offsets.push(offset);
            previous = offset;
        }
        Ok(Self {
            data,
            axis_count,
            shared_tuples,
            data_offset,
            offsets,
        })
    }

    fn glyph_deltas(
        &self,
        normalized: &[f32],
        glyph: &GlyphVariation<'_>,
    ) -> Result<Option<GlyphDeltas>, String> {
        let GlyphVariation {
            glyph_id,
            points,
            composite,
            base_x,
            base_y,
            contours,
        } = *glyph;
        let total_points = points
            .checked_add(4)
            .ok_or("variation point count overflow")?;
        let index = usize::from(glyph_id);
        let start = *self
            .offsets
            .get(index)
            .ok_or("gvar glyph identifier outside font")?;
        let end = *self
            .offsets
            .get(index + 1)
            .ok_or("gvar glyph identifier outside font")?;
        if start == end {
            return Ok(None);
        }
        let data_start = self
            .data_offset
            .checked_add(start)
            .ok_or("gvar glyph data range overflow")?;
        let data_end = self
            .data_offset
            .checked_add(end)
            .ok_or("gvar glyph data range overflow")?;
        let glyph_data = self
            .data
            .get(data_start..data_end)
            .ok_or("gvar glyph data outside table")?;
        let mut cursor = Cursor::new(glyph_data);
        let tuple_header = cursor.u16()?;
        if tuple_header & 0x7000 != 0 {
            return Err("reserved gvar tuple variation flag".into());
        }
        let tuple_count = usize::from(tuple_header & 0x0fff);
        if tuple_count == 0 || tuple_count > MAX_TUPLES_PER_GLYPH {
            return Err("invalid gvar tuple variation count".into());
        }
        let data_offset = cursor.u16()? as usize;
        if data_offset > glyph_data.len() {
            return Err("gvar serialized data offset outside glyph data".into());
        }
        let mut headers = Vec::with_capacity(tuple_count);
        for _ in 0..tuple_count {
            let size = usize::from(cursor.u16()?);
            let tuple_index = cursor.u16()?;
            if tuple_index & 0x1000 != 0 {
                return Err("reserved gvar tuple index flag".into());
            }
            let peak = if tuple_index & 0x8000 != 0 {
                let mut tuple = Vec::with_capacity(self.axis_count);
                for _ in 0..self.axis_count {
                    tuple.push(cursor.f2dot14()?);
                }
                tuple
            } else {
                self.shared_tuples
                    .get(usize::from(tuple_index & 0x0fff))
                    .cloned()
                    .ok_or("gvar shared tuple index outside table")?
            };
            let (start, end) = if tuple_index & 0x4000 != 0 {
                let mut start = Vec::with_capacity(self.axis_count);
                for _ in 0..self.axis_count {
                    start.push(cursor.f2dot14()?);
                }
                let mut end = Vec::with_capacity(self.axis_count);
                for _ in 0..self.axis_count {
                    end.push(cursor.f2dot14()?);
                }
                (start, end)
            } else {
                (
                    peak.iter().map(|&value| value.min(0.0)).collect(),
                    peak.iter().map(|&value| value.max(0.0)).collect(),
                )
            };
            headers.push(TupleHeader {
                size,
                flags: tuple_index,
                peak,
                start,
                end,
            });
        }
        if cursor.position > data_offset {
            return Err("gvar tuple headers exceed serialized data offset".into());
        }
        let mut data_cursor = Cursor::at(glyph_data, data_offset)?;
        let shared_points = if tuple_header & 0x8000 != 0 {
            Some(read_packed_points(
                &mut data_cursor,
                glyph_data.len(),
                total_points,
            )?)
        } else {
            None
        };
        let mut net_x = vec![0.0_f32; total_points];
        let mut net_y = vec![0.0_f32; total_points];
        let mut work = 0_usize;
        for header in &headers {
            let block_start = data_cursor.position;
            let block_end = block_start
                .checked_add(header.size)
                .ok_or("gvar tuple data range overflow")?;
            if block_end > glyph_data.len() {
                return Err("truncated gvar tuple data".into());
            }
            let scalar = region_scalar(normalized, &header.start, &header.peak, &header.end);
            if scalar != 0.0 {
                work = work
                    .checked_add(total_points)
                    .ok_or("glyph variation work overflow")?;
                if work > MAX_GLYPH_VARIATION_WORK {
                    return Err("glyph variation work limit exceeded".into());
                }
                let mut tuple_cursor = Cursor::at(glyph_data, block_start)?;
                let private_points = header.flags & 0x2000 != 0;
                let explicit_points = if private_points {
                    Some(read_packed_points(
                        &mut tuple_cursor,
                        block_end,
                        total_points,
                    )?)
                } else if let Some(points) = &shared_points {
                    Some(points.clone())
                } else {
                    return Err("gvar tuple lacks point number data".into());
                };
                let (point_ids, explicit_count) = match &explicit_points {
                    Some(Some(points)) => (points.clone(), points.len()),
                    Some(None) => ((0..total_points).collect::<Vec<_>>(), total_points),
                    None => return Err("gvar tuple lacks point number data".into()),
                };
                if explicit_count == 0 {
                    return Err("gvar tuple has no explicit deltas".into());
                }
                let mut dx = Vec::with_capacity(explicit_count);
                let mut dy = Vec::with_capacity(explicit_count);
                read_packed_deltas(&mut tuple_cursor, block_end, explicit_count, &mut dx)?;
                read_packed_deltas(&mut tuple_cursor, block_end, explicit_count, &mut dy)?;
                if tuple_cursor.position != block_end {
                    return Err("gvar tuple data size mismatch".into());
                }
                for (&point, (&x, &y)) in point_ids.iter().zip(dx.iter().zip(dy.iter())) {
                    if point >= total_points {
                        return Err("gvar point number outside glyph".into());
                    }
                    if composite {
                        net_x[point] += scalar * x;
                        net_y[point] += scalar * y;
                    }
                }
                if !composite {
                    let all_points = explicit_points.is_none();
                    let mut ex = vec![0.0_f32; total_points];
                    let mut ey = vec![0.0_f32; total_points];
                    let mut touched = vec![false; total_points];
                    for (&point, (&x, &y)) in point_ids.iter().zip(dx.iter().zip(dy.iter())) {
                        ex[point] += x;
                        ey[point] += y;
                        touched[point] = true;
                    }
                    if !all_points {
                        for contour in contours {
                            if contour.start > contour.end || contour.end > points {
                                return Err("variation contour range outside glyph".into());
                            }
                            if !contour.clone().any(|point| touched[point]) {
                                continue;
                            }
                            for point in contour.clone() {
                                if touched[point] {
                                    continue;
                                }
                                let mut previous = None;
                                for offset in 1..=contour.len() {
                                    let candidate = contour.start
                                        + (point - contour.start + contour.len() - offset)
                                            % contour.len();
                                    if touched[candidate] {
                                        previous = Some(candidate);
                                        break;
                                    }
                                }
                                let mut next = None;
                                for offset in 1..=contour.len() {
                                    let candidate = contour.start
                                        + (point - contour.start + offset) % contour.len();
                                    if touched[candidate] {
                                        next = Some(candidate);
                                        break;
                                    }
                                }
                                let (previous, next) = (
                                    previous.ok_or("variation contour interpolation failed")?,
                                    next.ok_or("variation contour interpolation failed")?,
                                );
                                ex[point] = infer_delta(
                                    base_x[previous],
                                    base_x[next],
                                    base_x[point],
                                    ex[previous],
                                    ex[next],
                                );
                                ey[point] = infer_delta(
                                    base_y[previous],
                                    base_y[next],
                                    base_y[point],
                                    ey[previous],
                                    ey[next],
                                );
                            }
                        }
                    }
                    for point in 0..total_points {
                        net_x[point] += scalar * ex[point];
                        net_y[point] += scalar * ey[point];
                    }
                }
            }
            data_cursor = Cursor::at(glyph_data, block_end)?;
        }
        if glyph_data[data_cursor.position..]
            .iter()
            .any(|&byte| byte != 0)
        {
            return Err("gvar trailing glyph variation data".into());
        }
        Ok(Some(GlyphDeltas { x: net_x, y: net_y }))
    }
}

fn infer_delta(coord0: f32, coord1: f32, coord: f32, delta0: f32, delta1: f32) -> f32 {
    if coord0 == coord1 {
        return if delta0 == delta1 { delta0 } else { 0.0 };
    }
    let low = coord0.min(coord1);
    let high = coord0.max(coord1);
    if coord <= low {
        return if coord0 < coord1 { delta0 } else { delta1 };
    }
    if coord >= high {
        return if coord0 > coord1 { delta0 } else { delta1 };
    }
    let proportion = (coord - coord0) / (coord1 - coord0);
    (1.0 - proportion) * delta0 + proportion * delta1
}

fn read_packed_points(
    cursor: &mut Cursor<'_>,
    limit: usize,
    allowed: usize,
) -> Result<Option<Vec<usize>>, String> {
    let first = cursor.u8()?;
    let count = if first == 0 {
        return Ok(None);
    } else if first & 0x80 != 0 {
        ((usize::from(first & 0x7f)) << 8) | usize::from(cursor.u8()?)
    } else {
        usize::from(first)
    };
    if count > allowed {
        return Err("gvar point count exceeds glyph points".into());
    }
    let mut points = Vec::with_capacity(count);
    let mut previous = 0_usize;
    while points.len() < count {
        let control = cursor.u8()?;
        if cursor.position > limit {
            return Err("gvar point numbers exceed tuple data".into());
        }
        let words = control & 0x80 != 0;
        let run = usize::from(control & 0x7f) + 1;
        if points.len() + run > count {
            return Err("gvar point number run exceeds declared count".into());
        }
        for _ in 0..run {
            let delta = if words {
                usize::from(cursor.u16()?)
            } else {
                usize::from(cursor.u8()?)
            };
            previous = previous
                .checked_add(delta)
                .ok_or("gvar point number overflow")?;
            points.push(previous);
        }
        if cursor.position > limit {
            return Err("gvar point numbers exceed tuple data".into());
        }
    }
    if points.iter().any(|&point| point >= allowed) {
        return Err("gvar point number outside glyph".into());
    }
    Ok(Some(points))
}

fn read_packed_deltas(
    cursor: &mut Cursor<'_>,
    limit: usize,
    count: usize,
    output: &mut Vec<f32>,
) -> Result<(), String> {
    while output.len() < count {
        if cursor.position >= limit {
            return Err("truncated gvar packed deltas".into());
        }
        let control = cursor.u8()?;
        let run = usize::from(control & 0x3f) + 1;
        if output.len() + run > count {
            return Err("gvar delta run exceeds declared count".into());
        }
        if control & 0x80 != 0 {
            output.resize(output.len() + run, 0.0);
        } else if control & 0x40 != 0 {
            for _ in 0..run {
                output.push(f32::from(cursor.i16()?));
            }
        } else {
            for _ in 0..run {
                output.push(cursor.u8()? as i8 as f32);
            }
        }
        if cursor.position > limit {
            return Err("gvar deltas exceed tuple data".into());
        }
    }
    Ok(())
}

impl Cvar {
    fn parse(data: &[u8], axis_count: usize, cvt_count: usize) -> Result<Self, String> {
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor != 0 {
            return Err(format!(
                "unsupported cvar table version {major}.{minor}; only 1.0 is supported"
            ));
        }
        let tuple_variation_count = cursor.u16()?;
        if tuple_variation_count & 0x7000 != 0 {
            return Err("reserved cvar tuple variation count flag".into());
        }
        let tuple_count = usize::from(tuple_variation_count & 0x0fff);
        if tuple_count == 0 || tuple_count > MAX_TUPLES_PER_GLYPH {
            return Err("invalid cvar tuple variation count".into());
        }
        let data_offset = usize::from(cursor.u16()?);
        if data_offset > data.len() {
            return Err("cvar serialized data offset outside table".into());
        }
        let mut headers = Vec::with_capacity(tuple_count);
        for _ in 0..tuple_count {
            let size = usize::from(cursor.u16()?);
            let tuple_index = cursor.u16()?;
            if tuple_index & 0x1000 != 0 {
                return Err("reserved cvar tuple index flag".into());
            }
            if tuple_index & 0x8000 == 0 {
                return Err("cvar tuple lacks embedded peak tuple".into());
            }
            let mut peak = Vec::with_capacity(axis_count);
            for _ in 0..axis_count {
                peak.push(cursor.f2dot14()?);
            }
            let (start, end) = if tuple_index & 0x4000 != 0 {
                let mut start = Vec::with_capacity(axis_count);
                for _ in 0..axis_count {
                    start.push(cursor.f2dot14()?);
                }
                let mut end = Vec::with_capacity(axis_count);
                for _ in 0..axis_count {
                    end.push(cursor.f2dot14()?);
                }
                (start, end)
            } else {
                (
                    peak.iter().map(|&value| value.min(0.0)).collect(),
                    peak.iter().map(|&value| value.max(0.0)).collect(),
                )
            };
            headers.push((size, tuple_index & 0x2000 != 0, start, peak, end));
        }
        if cursor.position > data_offset {
            return Err("cvar tuple headers exceed serialized data offset".into());
        }
        let mut data_cursor = Cursor::at(data, data_offset)?;
        let shared_points = if tuple_variation_count & 0x8000 != 0 {
            Some(read_cvar_packed_points(
                &mut data_cursor,
                data.len(),
                cvt_count,
            )?)
        } else {
            None
        };
        let mut tuples = Vec::with_capacity(tuple_count);
        let mut work = 0_usize;
        for (size, private_points, start, peak, end) in headers {
            let block_start = data_cursor.position;
            let block_end = block_start
                .checked_add(size)
                .ok_or("cvar tuple data range overflow")?;
            if block_end > data.len() {
                return Err("truncated cvar tuple data".into());
            }
            let mut tuple_cursor = Cursor::at(data, block_start)?;
            let selected_points = if private_points {
                Some(read_cvar_packed_points(
                    &mut tuple_cursor,
                    block_end,
                    cvt_count,
                )?)
            } else {
                shared_points.clone()
            };
            let (points, delta_count) = match selected_points {
                Some(Some(points)) => {
                    let count = points.len();
                    (CvarPoints::Explicit(points), count)
                }
                Some(None) => (CvarPoints::All, cvt_count),
                None => (CvarPoints::Explicit(Vec::new()), 0),
            };
            work = work
                .checked_add(delta_count)
                .ok_or("cvar variation work overflow")?;
            if work > MAX_CVAR_WORK {
                return Err("cvar variation work limit exceeded".into());
            }
            let mut deltas = Vec::with_capacity(delta_count);
            read_cvar_packed_deltas(&mut tuple_cursor, block_end, delta_count, &mut deltas)?;
            if tuple_cursor.position != block_end {
                return Err("cvar tuple data size mismatch".into());
            }
            tuples.push(CvarTuple {
                start,
                peak,
                end,
                points,
                deltas,
            });
            data_cursor = Cursor::at(data, block_end)?;
        }
        if data[data_cursor.position..].iter().any(|&byte| byte != 0) {
            return Err("cvar trailing variation data".into());
        }
        Ok(Self { tuples })
    }

    fn deltas(&self, normalized: &[f32], cvt_count: usize) -> Result<Vec<f32>, String> {
        let mut net = vec![0.0_f32; cvt_count];
        for tuple in &self.tuples {
            let scalar = region_scalar(normalized, &tuple.start, &tuple.peak, &tuple.end);
            if scalar == 0.0 {
                continue;
            }
            match &tuple.points {
                CvarPoints::All => {
                    for (value, &delta) in net.iter_mut().zip(&tuple.deltas) {
                        *value += scalar * delta;
                    }
                }
                CvarPoints::Explicit(points) => {
                    for (&point, &delta) in points.iter().zip(&tuple.deltas) {
                        let Some(value) = net.get_mut(point) else {
                            return Err("cvar point number outside CVT values".into());
                        };
                        *value += scalar * delta;
                    }
                }
            }
        }
        Ok(net)
    }
}

fn read_cvar_packed_points(
    cursor: &mut Cursor<'_>,
    limit: usize,
    allowed: usize,
) -> Result<Option<Vec<usize>>, String> {
    let first = cursor.u8()?;
    let count = if first == 0 {
        return Ok(None);
    } else if first & 0x80 != 0 {
        ((usize::from(first & 0x7f)) << 8) | usize::from(cursor.u8()?)
    } else {
        usize::from(first)
    };
    if count > allowed {
        return Err("cvar point count exceeds CVT values".into());
    }
    let mut points = Vec::with_capacity(count);
    let mut previous = 0_usize;
    while points.len() < count {
        let control = cursor.u8()?;
        if cursor.position > limit {
            return Err("cvar point numbers exceed tuple data".into());
        }
        let words = control & 0x80 != 0;
        let run = usize::from(control & 0x7f) + 1;
        if points.len() + run > count {
            return Err("cvar point number run exceeds declared count".into());
        }
        for _ in 0..run {
            let delta = if words {
                usize::from(cursor.u16()?)
            } else {
                usize::from(cursor.u8()?)
            };
            previous = previous
                .checked_add(delta)
                .ok_or("cvar point number overflow")?;
            points.push(previous);
        }
        if cursor.position > limit {
            return Err("cvar point numbers exceed tuple data".into());
        }
    }
    if points.iter().any(|&point| point >= allowed) {
        return Err("cvar point number outside CVT values".into());
    }
    Ok(Some(points))
}

fn read_cvar_packed_deltas(
    cursor: &mut Cursor<'_>,
    limit: usize,
    count: usize,
    output: &mut Vec<f32>,
) -> Result<(), String> {
    while output.len() < count {
        if cursor.position >= limit {
            return Err("truncated cvar packed deltas".into());
        }
        let control = cursor.u8()?;
        let run = usize::from(control & 0x3f) + 1;
        if output.len() + run > count {
            return Err("cvar delta run exceeds declared count".into());
        }
        if control & 0x80 != 0 {
            output.resize(output.len() + run, 0.0);
        } else if control & 0x40 != 0 {
            for _ in 0..run {
                output.push(f32::from(cursor.i16()?));
            }
        } else {
            for _ in 0..run {
                output.push(cursor.u8()? as i8 as f32);
            }
        }
        if cursor.position > limit {
            return Err("cvar deltas exceed tuple data".into());
        }
    }
    Ok(())
}

impl<'a> Hvar<'a> {
    fn parse(data: &'a [u8], axis_count: usize) -> Result<Self, String> {
        if data.len() < 20 {
            return Err("truncated HVAR header".into());
        }
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor != 0 {
            return Err(format!(
                "unsupported HVAR table version {major}.{minor}; only 1.0 is supported"
            ));
        }
        let store_offset = cursor.u32()? as usize;
        let advance_map_offset = cursor.u32()? as usize;
        let lsb_map_offset = cursor.u32()? as usize;
        let rsb_map_offset = cursor.u32()? as usize;
        if store_offset == 0 || store_offset >= data.len() {
            return Err("HVAR item variation store outside table".into());
        }
        let check_map = |offset: usize, name: &str| -> Result<(), String> {
            if offset >= data.len() {
                Err(format!("HVAR {name} map outside table"))
            } else {
                Ok(())
            }
        };
        check_map(advance_map_offset, "advance")?;
        check_map(lsb_map_offset, "left side-bearing")?;
        check_map(rsb_map_offset, "right side-bearing")?;
        let store = ItemVariationStore::parse(&data[store_offset..], axis_count)?;
        let parse_map =
            |offset: usize, context: &str| -> Result<Option<DeltaSetIndexMap<'a>>, String> {
                if offset == 0 {
                    Ok(None)
                } else {
                    Ok(Some(DeltaSetIndexMap::parse(&data[offset..], context)?))
                }
            };
        let advance_map = parse_map(advance_map_offset, "HVAR")?;
        let lsb_map = parse_map(lsb_map_offset, "HVAR")?;
        let rsb_map = parse_map(rsb_map_offset, "HVAR")?;
        Ok(Self {
            store,
            advance_map,
            lsb_map,
            rsb_map,
        })
    }

    fn advance_deltas(&self, normalized: &[f32], glyph_count: u16) -> Result<Vec<f32>, String> {
        let scalars = self.store.region_scalars(normalized);
        let mut deltas = Vec::with_capacity(usize::from(glyph_count));
        for glyph_id in 0..usize::from(glyph_count) {
            let (outer, inner) = match &self.advance_map {
                Some(map) => map.lookup(glyph_id)?,
                None => (0, glyph_id),
            };
            let delta = if outer == 0xffff && inner == 0xffff {
                0.0
            } else {
                self.store.delta(outer, inner, &scalars)?
            };
            deltas.push(delta);
        }
        Ok(deltas)
    }

    fn side_bearing_deltas(
        &self,
        map: Option<&DeltaSetIndexMap<'a>>,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        let Some(map) = map else {
            return Ok(None);
        };
        let scalars = self.store.region_scalars(normalized);
        let mut deltas = Vec::with_capacity(usize::from(glyph_count));
        for glyph_id in 0..usize::from(glyph_count) {
            let (outer, inner) = map.lookup(glyph_id)?;
            let delta = if outer == 0xffff && inner == 0xffff {
                0.0
            } else if outer >= self.store.data.len() {
                return Err("HVAR delta-set outer index outside item variation store".into());
            } else {
                self.store.delta(outer, inner, &scalars)?
            };
            deltas.push(delta);
        }
        Ok(Some(deltas))
    }
}

impl<'a> Vvar<'a> {
    fn parse(data: &'a [u8], axis_count: usize) -> Result<Self, String> {
        if data.len() < 24 {
            return Err("truncated VVAR header".into());
        }
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor != 0 {
            return Err(format!(
                "unsupported VVAR table version {major}.{minor}; only 1.0 is supported"
            ));
        }
        let store_offset = cursor.u32()? as usize;
        let advance_map_offset = cursor.u32()? as usize;
        let tsb_map_offset = cursor.u32()? as usize;
        let bsb_map_offset = cursor.u32()? as usize;
        let vorg_map_offset = cursor.u32()? as usize;
        if store_offset == 0 || store_offset >= data.len() {
            return Err("VVAR item variation store outside table".into());
        }
        if vorg_map_offset != 0 {
            return Err("VVAR vertical-origin variation mappings are unsupported".into());
        }
        let store = ItemVariationStore::parse(&data[store_offset..], axis_count)?;
        let parse_map =
            |offset: usize, name: &str| -> Result<Option<DeltaSetIndexMap<'a>>, String> {
                if offset == 0 {
                    Ok(None)
                } else if offset >= data.len() {
                    Err(format!("VVAR {name} map outside table"))
                } else {
                    Ok(Some(DeltaSetIndexMap::parse(&data[offset..], "VVAR")?))
                }
            };
        let advance_map = parse_map(advance_map_offset, "advance height")?;
        let tsb_map = parse_map(tsb_map_offset, "top side-bearing")?;
        let bsb_map = parse_map(bsb_map_offset, "bottom side-bearing")?;
        Ok(Self {
            store,
            advance_map,
            tsb_map,
            bsb_map,
        })
    }

    fn metric_deltas(
        &self,
        map: Option<&DeltaSetIndexMap<'a>>,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Vec<f32>, String> {
        let scalars = self.store.region_scalars(normalized);
        let mut deltas = Vec::with_capacity(usize::from(glyph_count));
        for glyph_id in 0..usize::from(glyph_count) {
            let (outer, inner) = match map {
                Some(map) => map.lookup(glyph_id)?,
                None => (0, glyph_id),
            };
            let delta = if outer == 0xffff && inner == 0xffff {
                0.0
            } else if outer >= self.store.data.len() {
                return Err("VVAR delta-set outer index outside item variation store".into());
            } else {
                self.store.delta(outer, inner, &scalars)?
            };
            deltas.push(delta);
        }
        Ok(deltas)
    }

    fn side_bearing_deltas(
        &self,
        map: Option<&DeltaSetIndexMap<'a>>,
        normalized: &[f32],
        glyph_count: u16,
    ) -> Result<Option<Vec<f32>>, String> {
        let Some(map) = map else {
            return Ok(None);
        };
        let scalars = self.store.region_scalars(normalized);
        let mut deltas = Vec::with_capacity(usize::from(glyph_count));
        for glyph_id in 0..usize::from(glyph_count) {
            let (outer, inner) = map.lookup(glyph_id)?;
            let delta = if outer == 0xffff && inner == 0xffff {
                0.0
            } else if outer >= self.store.data.len() {
                return Err("VVAR delta-set outer index outside item variation store".into());
            } else {
                self.store.delta(outer, inner, &scalars)?
            };
            deltas.push(delta);
        }
        Ok(Some(deltas))
    }
}

impl<'a> Mvar<'a> {
    fn parse(data: &'a [u8], axis_count: usize) -> Result<Self, String> {
        if data.len() < 12 {
            return Err("truncated MVAR header".into());
        }
        let mut cursor = Cursor::new(data);
        let major = cursor.u16()?;
        let minor = cursor.u16()?;
        if major != 1 || minor != 0 {
            return Err(format!(
                "unsupported MVAR table version {major}.{minor}; only 1.0 is supported"
            ));
        }
        let reserved = cursor.u16()?;
        if reserved != 0 {
            return Err("invalid MVAR reserved field".into());
        }
        let record_size = usize::from(cursor.u16()?);
        let record_count = usize::from(cursor.u16()?);
        let store_offset = usize::from(cursor.u16()?);
        if record_size < 8 {
            return Err("invalid MVAR value record size".into());
        }
        if record_count > 4096 {
            return Err("MVAR value record limit exceeded".into());
        }
        let records_end = record_count
            .checked_mul(record_size)
            .and_then(|bytes| bytes.checked_add(12))
            .ok_or("MVAR value record range overflow")?;
        if records_end > data.len() {
            return Err("MVAR value records outside table".into());
        }
        if record_count == 0 {
            if store_offset != 0 {
                return Err("MVAR item variation store offset must be zero without records".into());
            }
            return Ok(Self {
                store: None,
                records: Vec::new(),
            });
        }
        if store_offset == 0 || store_offset >= data.len() {
            return Err("MVAR item variation store outside table".into());
        }
        let store = ItemVariationStore::parse(&data[store_offset..], axis_count)?;
        let mut records = Vec::with_capacity(record_count);
        let mut previous = None;
        for index in 0..record_count {
            let offset = 12 + index * record_size;
            let tag_bytes = data
                .get(offset..offset + 4)
                .ok_or("truncated MVAR value record")?;
            let tag = [tag_bytes[0], tag_bytes[1], tag_bytes[2], tag_bytes[3]];
            if let Some(previous) = previous {
                if tag == previous {
                    return Err("duplicate MVAR value tag".into());
                }
                if tag < previous {
                    return Err("MVAR value tags are not in binary order".into());
                }
            }
            previous = Some(tag);
            let outer = usize::from(u16_at(data, offset + 4).ok_or("truncated MVAR value record")?);
            let inner = usize::from(u16_at(data, offset + 6).ok_or("truncated MVAR value record")?);
            let Some(data_set) = store.data.get(outer) else {
                return Err("MVAR delta-set outer index outside item variation store".into());
            };
            if data_set.as_ref().is_some_and(|set| inner >= set.item_count) {
                return Err("MVAR delta-set inner index outside item variation store".into());
            }
            records.push(MvarRecord { tag, outer, inner });
        }
        Ok(Self {
            store: Some(store),
            records,
        })
    }

    fn deltas(&self, normalized: &[f32]) -> Result<Vec<([u8; 4], f32)>, String> {
        let Some(store) = &self.store else {
            return Ok(Vec::new());
        };
        let scalars = store.region_scalars(normalized);
        let mut output = Vec::with_capacity(self.records.len());
        for record in &self.records {
            output.push((
                record.tag,
                store.delta(record.outer, record.inner, &scalars)?,
            ));
        }
        Ok(output)
    }
}

impl<'a> ItemVariationStore<'a> {
    fn parse(data: &'a [u8], axis_count: usize) -> Result<Self, String> {
        let mut cursor = Cursor::new(data);
        let format = cursor.u16()?;
        if format != 1 {
            return Err("unsupported item variation store format".into());
        }
        let region_list_offset = cursor.u32()? as usize;
        let data_count = usize::from(cursor.u16()?);
        if data_count == 0 || data_count > 4096 {
            return Err("invalid item variation data count".into());
        }
        let mut data_offsets = Vec::with_capacity(data_count);
        for _ in 0..data_count {
            data_offsets.push(cursor.u32()? as usize);
        }
        if region_list_offset >= data.len() {
            return Err("item variation region list outside store".into());
        }
        let mut region_cursor = Cursor::at(data, region_list_offset)?;
        let region_axes = usize::from(region_cursor.u16()?);
        if region_axes != axis_count {
            return Err("item variation region axis count does not match fvar".into());
        }
        let region_count = usize::from(region_cursor.u16()?);
        if region_count == 0 || region_count >= 0x8000 {
            return Err("invalid item variation region count".into());
        }
        let mut regions = Vec::with_capacity(region_count);
        for _ in 0..region_count {
            let mut axes = Vec::with_capacity(axis_count);
            for _ in 0..axis_count {
                let start = region_cursor.f2dot14()?;
                let peak = region_cursor.f2dot14()?;
                let end = region_cursor.f2dot14()?;
                axes.push((start, peak, end));
            }
            regions.push(axes);
        }
        let mut subtables = Vec::with_capacity(data_count);
        for offset in data_offsets {
            if offset == 0 {
                subtables.push(None);
                continue;
            }
            if offset >= data.len() {
                return Err("item variation data outside store".into());
            }
            let mut cursor = Cursor::at(data, offset)?;
            let item_count = usize::from(cursor.u16()?);
            let word_delta_count = cursor.u16()?;
            let long_words = word_delta_count & 0x8000 != 0;
            let word_count = usize::from(word_delta_count & 0x7fff);
            let region_index_count = usize::from(cursor.u16()?);
            if word_count > region_index_count {
                return Err("item variation word delta count exceeds region count".into());
            }
            let mut region_indexes = Vec::with_capacity(region_index_count);
            for _ in 0..region_index_count {
                let region = usize::from(cursor.u16()?);
                if region >= region_count {
                    return Err("item variation region index outside region list".into());
                }
                region_indexes.push(region);
            }
            let row_size = if long_words {
                2 * (region_index_count + word_count)
            } else {
                region_index_count + word_count
            };
            let total = item_count
                .checked_mul(row_size)
                .ok_or("item variation data size overflow")?;
            let rows = cursor.bytes(total)?;
            subtables.push(Some(ItemVariationData {
                item_count,
                word_delta_count: word_count,
                long_words,
                region_indexes,
                rows,
            }));
        }
        Ok(Self {
            regions,
            data: subtables,
        })
    }

    fn region_scalars(&self, normalized: &[f32]) -> Vec<f32> {
        self.regions
            .iter()
            .map(|region| {
                let start: Vec<f32> = region.iter().map(|axis| axis.0).collect();
                let peak: Vec<f32> = region.iter().map(|axis| axis.1).collect();
                let end: Vec<f32> = region.iter().map(|axis| axis.2).collect();
                region_scalar(normalized, &start, &peak, &end)
            })
            .collect()
    }

    fn delta(&self, outer: usize, inner: usize, scalars: &[f32]) -> Result<f32, String> {
        let Some(data) = self.data.get(outer).and_then(Option::as_ref) else {
            return Ok(0.0);
        };
        if inner >= data.item_count {
            return Err("item variation delta-set index outside subtable".into());
        }
        let region_count = data.region_indexes.len();
        let long_bytes = if data.long_words { 4 } else { 2 };
        let short_bytes = if data.long_words { 2 } else { 1 };
        let row_size = data.word_delta_count * long_bytes
            + (region_count - data.word_delta_count) * short_bytes;
        let row = &data.rows[inner * row_size..(inner + 1) * row_size];
        let mut position = 0_usize;
        let mut delta = 0.0_f32;
        for (index, &region) in data.region_indexes.iter().enumerate() {
            let value = if index < data.word_delta_count {
                if data.long_words {
                    let bytes: [u8; 4] =
                        row[position..position + 4].try_into().expect("four bytes");
                    position += 4;
                    i32::from_be_bytes(bytes) as f32
                } else {
                    let bytes: [u8; 2] = row[position..position + 2].try_into().expect("two bytes");
                    position += 2;
                    i16::from_be_bytes(bytes) as f32
                }
            } else if data.long_words {
                let bytes: [u8; 2] = row[position..position + 2].try_into().expect("two bytes");
                position += 2;
                f32::from(i16::from_be_bytes(bytes))
            } else {
                let value = row[position] as i8;
                position += 1;
                value as f32
            };
            delta += scalars[region] * value;
        }
        Ok(delta)
    }
}

impl<'a> DeltaSetIndexMap<'a> {
    fn parse(data: &'a [u8], context: &str) -> Result<Self, String> {
        if data.len() < 4 {
            return Err(format!("truncated {context} delta-set index map"));
        }
        if data[0] != 0 {
            return Err(format!("unsupported {context} delta-set index map format"));
        }
        let entry_format = data[1];
        if entry_format & 0xc0 != 0 {
            return Err(format!(
                "reserved {context} delta-set index map entry format bits"
            ));
        }
        let inner_bits = u32::from(entry_format & 0x0f) + 1;
        let entry_size = usize::from((entry_format & 0x30) >> 4) + 1;
        let map_count = usize::from(u16::from_be_bytes([data[2], data[3]]));
        if map_count == 0 {
            return Err(format!("{context} delta-set index map has no entries"));
        }
        let end = 4_usize
            .checked_add(
                map_count
                    .checked_mul(entry_size)
                    .ok_or_else(|| format!("{context} delta-set index map range overflow"))?,
            )
            .ok_or_else(|| format!("{context} delta-set index map range overflow"))?;
        let entries = data
            .get(4..end)
            .ok_or_else(|| format!("truncated {context} delta-set index map entries"))?;
        Ok(Self {
            inner_bits,
            entry_size,
            map_count,
            entries,
        })
    }

    fn lookup(&self, index: usize) -> Result<(usize, usize), String> {
        let index = index.min(self.map_count - 1);
        let start = index * self.entry_size;
        let bytes = &self.entries[start..start + self.entry_size];
        let mut entry = 0_u32;
        for &byte in bytes {
            entry = (entry << 8) | u32::from(byte);
        }
        let mask = (1_u32 << self.inner_bits) - 1;
        let inner = (entry & mask) as usize;
        let outer = (entry >> self.inner_bits) as usize;
        Ok((outer, inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u16(data: &mut Vec<u8>, value: u16) {
        data.extend_from_slice(&value.to_be_bytes());
    }

    fn push_i16(data: &mut Vec<u8>, value: i16) {
        data.extend_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn region_scalars_cover_linear_intermediate_and_zero_peak_regions() {
        assert!((region_scalar(&[0.5], &[0.0], &[1.0], &[1.0]) - 0.5).abs() < 1e-6);
        assert!((region_scalar(&[-0.5], &[-1.0], &[-1.0], &[0.0]) - 0.5).abs() < 1e-6);
        assert!((region_scalar(&[0.8], &[0.2], &[0.6], &[1.0]) - 0.5).abs() < 1e-6);
        assert_eq!(region_scalar(&[0.9], &[0.0], &[0.0], &[1.0]), 1.0);
        assert_eq!(region_scalar(&[0.9], &[0.0], &[0.5], &[0.7]), 0.0);
        assert_eq!(region_scalar(&[0.5], &[0.8], &[0.2], &[1.0]), 1.0);
    }

    #[test]
    fn inferred_deltas_match_clamping_and_interpolation_rules() {
        assert_eq!(infer_delta(0.0, 0.0, 0.0, 3.0, 3.0), 3.0);
        assert_eq!(infer_delta(0.0, 0.0, 0.0, 3.0, 4.0), 0.0);
        assert_eq!(infer_delta(10.0, 20.0, 5.0, 1.0, 2.0), 1.0);
        assert_eq!(infer_delta(10.0, 20.0, 25.0, 1.0, 2.0), 2.0);
        assert!((infer_delta(10.0, 20.0, 15.0, 2.0, 6.0) - 4.0).abs() < 1e-6);
    }

    #[test]
    fn packed_points_and_deltas_follow_the_opentype_encoding() {
        let points = [2_u8, 1, 0, 0];
        let mut cursor = Cursor::new(&points);
        assert_eq!(
            read_packed_points(&mut cursor, points.len(), 8).unwrap(),
            Some(vec![0, 0])
        );
        let all = [0_u8];
        let mut cursor = Cursor::new(&all);
        assert_eq!(read_packed_points(&mut cursor, all.len(), 8).unwrap(), None);

        let packed = [
            0x03, 0x0a, 0x97, 0x00, 0xc6, 0x87, 0x41, 0x10, 0x22, 0xfb, 0x34,
        ];
        let mut cursor = Cursor::new(&packed);
        let mut values = Vec::new();
        read_packed_deltas(&mut cursor, packed.len(), 14, &mut values).unwrap();
        assert_eq!(
            values,
            vec![
                10.0, -105.0, 0.0, -58.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4130.0, -1228.0
            ]
        );
        assert!(
            read_packed_deltas(&mut Cursor::new(&packed), packed.len(), 15, &mut Vec::new())
                .is_err()
        );
    }

    #[test]
    fn avar_version2_requires_complete_tail_and_supported_version() {
        let mut table = Vec::new();
        push_u16(&mut table, 2);
        push_u16(&mut table, 0);
        push_u16(&mut table, 0);
        push_u16(&mut table, 1);
        push_u16(&mut table, 3);
        for (from, to) in [(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)] {
            push_i16(&mut table, (from * 16384.0) as i16);
            push_i16(&mut table, (to * 16384.0) as i16);
        }
        assert!(
            Avar::parse(&table, 1)
                .err()
                .unwrap()
                .contains("truncated avar version 2 tail")
        );
        table.extend_from_slice(&0_u32.to_be_bytes());
        table.extend_from_slice(&0_u32.to_be_bytes());
        let avar = Avar::parse(&table, 1).unwrap();
        assert!(avar.v2.is_some());
        assert!(avar.map(0, 0.5) > 0.4);
        let mut wrong_minor = table;
        wrong_minor[3] = 1;
        assert!(
            Avar::parse(&wrong_minor, 1)
                .err()
                .unwrap()
                .contains("only 1.0 and 2.0 are supported")
        );
    }

    #[test]
    fn avar_maps_intermediate_normalized_coordinates() {
        let mut table = Vec::new();
        push_u16(&mut table, 1);
        push_u16(&mut table, 0);
        push_u16(&mut table, 0);
        push_u16(&mut table, 1);
        push_u16(&mut table, 5);
        for (from, to) in [
            (-1.0, -1.0),
            (-0.5, -0.25),
            (0.0, 0.0),
            (0.5, 0.75),
            (1.0, 1.0),
        ] {
            push_i16(&mut table, (from * 16384.0) as i16);
            push_i16(&mut table, (to * 16384.0) as i16);
        }
        let avar = Avar::parse(&table, 1).unwrap();
        assert!((avar.map(0, 0.25) - 0.375).abs() < 1e-6);
        assert!((avar.map(0, -0.25) + 0.125).abs() < 1e-6);
        assert_eq!(avar.map(0, -1.0), -1.0);
        assert_eq!(avar.map(0, 1.0), 1.0);
        let mut wrong_version = table.clone();
        wrong_version[1] = 2;
        assert!(Avar::parse(&wrong_version, 1).is_err());
        let mut missing_zero = table;
        missing_zero[21] = 1;
        assert!(Avar::parse(&missing_zero, 1).is_err());
    }

    #[test]
    fn gvar_applies_embedded_peak_intermediate_private_points_and_packed_deltas() {
        let mut table = Vec::new();
        push_u16(&mut table, 1);
        push_u16(&mut table, 0);
        push_u16(&mut table, 1);
        push_u16(&mut table, 0);
        table.extend_from_slice(&28_u32.to_be_bytes());
        push_u16(&mut table, 1);
        push_u16(&mut table, 1);
        table.extend_from_slice(&28_u32.to_be_bytes());
        table.extend_from_slice(&0_u32.to_be_bytes());
        table.extend_from_slice(&22_u32.to_be_bytes());
        push_u16(&mut table, 1);
        push_u16(&mut table, 14);
        push_u16(&mut table, 8);
        push_u16(&mut table, 0xe000);
        push_i16(&mut table, 0x2000);
        push_i16(&mut table, 0x1000);
        push_i16(&mut table, 0x3000);
        table.push(0);
        table.extend_from_slice(&[0x04, 10, 0, 0, 0, 0, 0x84]);
        let gvar = Gvar::parse(&table, 1, 1).unwrap();
        let input = GlyphVariation {
            glyph_id: 0,
            points: 1,
            composite: false,
            base_x: &[0.0],
            base_y: &[0.0],
            contours: &[],
        };
        let at_peak = gvar.glyph_deltas(&[0.5], &input).unwrap().unwrap();
        assert_eq!(at_peak.x[0], 10.0);
        assert_eq!(at_peak.y[0], 0.0);
        assert_eq!(at_peak.x.len(), 5);
        let halfway = gvar.glyph_deltas(&[0.375], &input).unwrap().unwrap();
        assert!((halfway.x[0] - 5.0).abs() < 1e-6);
        let outside = gvar.glyph_deltas(&[0.0], &input).unwrap().unwrap();
        assert_eq!(outside.x[0], 0.0);
    }

    #[test]
    fn hvar_delta_set_index_map_reads_packed_entries_and_clamps() {
        let table = [0, 0x13, 0, 2, 0x00, 0x21, 0x00, 0x12];
        let delta_set_map = DeltaSetIndexMap::parse(&table, "HVAR").unwrap();
        assert_eq!(delta_set_map.lookup(0).unwrap(), (2, 1));
        assert_eq!(delta_set_map.lookup(1).unwrap(), (1, 2));
        assert_eq!(delta_set_map.lookup(99).unwrap(), (1, 2));
        assert!(DeltaSetIndexMap::parse(&[1, 0, 0, 1, 0], "HVAR").is_err());
        assert!(DeltaSetIndexMap::parse(&[0, 0x40, 0, 1, 0], "HVAR").is_err());
    }

    #[test]
    fn mvar_allows_empty_records_and_rejects_nonzero_reserved_fields() {
        let mut table = Vec::new();
        push_u16(&mut table, 1);
        push_u16(&mut table, 0);
        push_u16(&mut table, 0);
        push_u16(&mut table, 8);
        push_u16(&mut table, 0);
        push_u16(&mut table, 0);
        let mvar = Mvar::parse(&table, 1).unwrap();
        assert!(mvar.deltas(&[0.5]).unwrap().is_empty());
        let mut bad = table;
        bad[4] = 1;
        assert!(
            Mvar::parse(&bad, 1)
                .err()
                .unwrap()
                .contains("invalid MVAR reserved field")
        );
    }
}
