//! Native static CFF1 / Type 2 outline decoding.
//!
//! Format definitions: Adobe Technical Notes 5176 (CFF) and 5177 (Type 2),
//! https://adobe-type-tools.github.io/font-tech-notes/pdfs/5176.CFF.pdf and
//! https://adobe-type-tools.github.io/font-tech-notes/pdfs/5177.Type2.pdf.
//! Hints are consumed and bounded, but do not grid-fit the design geometry.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::font::{Cff1Charset, Cff1FontInfo};
use crate::font_outline::{CubicPathCommand, GlyphOutline};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 262_144;
const MAX_OPERANDS: usize = 48;
const MAX_OPERATIONS: usize = 1_000_000;
const MAX_SEGMENTS: usize = 262_144;
const MAX_COORDINATE: f64 = 16_777_216.0;
const DEFAULT_MATRIX: [f64; 6] = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];

fn byte(data: &[u8], cursor: &mut usize) -> Result<u8, String> {
    let value = *data.get(*cursor).ok_or("truncated CFF data")?;
    *cursor += 1;
    Ok(value)
}

fn unsigned(data: &[u8], cursor: &mut usize, size: usize) -> Result<usize, String> {
    let mut value = 0usize;
    for _ in 0..size {
        value = value * 256 + usize::from(byte(data, cursor)?);
    }
    Ok(value)
}

fn integer(value: f64) -> Result<usize, String> {
    if !value.is_finite() || value.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&value) {
        return Err("CFF requires a nonnegative integral operand".into());
    }
    Ok(value as usize)
}

fn signed(value: f64) -> Result<i32, String> {
    if !value.is_finite()
        || value.fract() != 0.0
        || !(i32::MIN as f64..=i32::MAX as f64).contains(&value)
    {
        return Err("CFF requires an integral operand in the signed 32-bit range".into());
    }
    Ok(value as i32)
}

fn checked(value: f64) -> Result<f64, String> {
    if !value.is_finite() || value.abs() > MAX_COORDINATE {
        return Err("CFF numeric or coordinate limit exceeded".into());
    }
    Ok(value)
}

/// A validated INDEX, located by offsets into the CFF table.
#[derive(Default)]
struct Index {
    count: usize,
    /// Bytes per stored offset.
    size: usize,
    /// Where the offset array starts.
    offsets: usize,
    /// What the stored offsets count from.
    base: usize,
    /// Length of the longest entry.
    longest: usize,
}

impl Index {
    fn parse(data: &[u8], cursor: &mut usize, budget: &mut usize) -> Result<Self, String> {
        let count = unsigned(data, cursor, 2)?;
        *budget = budget
            .checked_sub(count)
            .ok_or("CFF INDEX entry limit exceeded")?;
        if count == 0 {
            return Ok(Self::default());
        }
        let size = usize::from(byte(data, cursor)?);
        let stored = &data[*cursor..];
        let (first, last, longest) = match size {
            1 => Self::scan::<1>(stored, count),
            2 => Self::scan::<2>(stored, count),
            3 => Self::scan::<3>(stored, count),
            4 => Self::scan::<4>(stored, count),
            _ => Err("invalid CFF INDEX offSize".into()),
        }?;
        if first != 1 {
            return Err("CFF INDEX first offset is not one".into());
        }
        let base = *cursor + (count + 1) * size - 1;
        let end = base.checked_add(last).ok_or("CFF INDEX range overflow")?;
        if end > data.len() {
            return Err("CFF INDEX outside table".into());
        }
        let offsets = std::mem::replace(cursor, end);
        Ok(Self {
            count,
            size,
            offsets,
            base,
            longest,
        })
    }

    /// Checks that `count + 1` offsets ascend from a nonzero one. Returns the
    /// first, the last and the largest step.
    fn scan<const SIZE: usize>(
        stored: &[u8],
        count: usize,
    ) -> Result<(usize, usize, usize), String> {
        let (stored, _) = stored.as_chunks::<SIZE>();
        let stored = &stored[..stored.len().min(count + 1)];
        let value = |bytes: &[u8; SIZE]| {
            bytes
                .iter()
                .fold(0_u32, |value, &byte| value << 8 | u32::from(byte))
        };
        let first = stored.first().map(value).ok_or("truncated CFF data")?;
        let (mut last, mut longest, mut ascending) = (first, 0, first != 0);
        for bytes in &stored[1..] {
            let offset = value(bytes);
            ascending &= offset >= last;
            longest = longest.max(offset.wrapping_sub(last));
            last = offset;
        }
        if !ascending {
            return Err("invalid CFF INDEX offsets".into());
        }
        if stored.len() <= count {
            return Err("truncated CFF data".into());
        }
        Ok((first as usize, last as usize, longest as usize))
    }

    fn get<'a>(&self, data: &'a [u8], item: usize) -> Option<&'a [u8]> {
        if item >= self.count {
            return None;
        }
        let mut cursor = self.offsets + item * self.size;
        let start = unsigned(data, &mut cursor, self.size).ok()?;
        let end = unsigned(data, &mut cursor, self.size).ok()?;
        data.get(self.base + start..self.base + end)
    }
}

type Dict = BTreeMap<u16, Vec<f64>>;

#[inline(always)]
fn number(data: &[u8], cursor: &mut usize, first: u8, dict: bool) -> Result<f64, String> {
    let value = match first {
        28 => unsigned(data, cursor, 2)? as u16 as i16 as f64,
        29 if dict => unsigned(data, cursor, 4)? as u32 as i32 as f64,
        30 if dict => {
            let mut text = String::new();
            'digits: loop {
                if text.len() > 96 {
                    return Err("CFF real operand length limit exceeded".into());
                }
                let pair = byte(data, cursor)?;
                for nibble in [pair >> 4, pair & 15] {
                    match nibble {
                        0..=9 => text.push(char::from(b'0' + nibble)),
                        10 => text.push('.'),
                        11 => text.push('E'),
                        12 => text.push_str("E-"),
                        14 => text.push('-'),
                        15 => break 'digits,
                        _ => return Err("reserved CFF real operand nibble".into()),
                    }
                }
            }
            text.parse::<f64>()
                .map_err(|_| "invalid CFF real operand")?
        }
        32..=246 => f64::from(first) - 139.0,
        247..=250 => f64::from(first - 247) * 256.0 + f64::from(byte(data, cursor)?) + 108.0,
        251..=254 => -f64::from(first - 251) * 256.0 - f64::from(byte(data, cursor)?) - 108.0,
        255 if !dict => unsigned(data, cursor, 4)? as u32 as i32 as f64 / 65_536.0,
        _ => return Err("invalid CFF number encoding".into()),
    };
    if dict && !value.is_finite() {
        return Err("nonfinite CFF number".into());
    }
    Ok(value)
}

fn dictionary(data: &[u8]) -> Result<Dict, String> {
    if data.len() > 65_535 {
        return Err("CFF DICT byte limit exceeded".into());
    }
    let mut cursor = 0;
    let mut stack = Vec::new();
    let mut dict = Dict::new();
    while cursor < data.len() {
        let first = byte(data, &mut cursor)?;
        if matches!(first, 28..=30 | 32..=254) {
            if stack.len() >= MAX_OPERANDS {
                return Err("CFF DICT operand stack limit exceeded".into());
            }
            stack.push(number(data, &mut cursor, first, true)?);
        } else if first <= 21 {
            let op = if first == 12 {
                0x0c00 | u16::from(byte(data, &mut cursor)?)
            } else {
                u16::from(first)
            };
            if dict.insert(op, std::mem::take(&mut stack)).is_some() {
                return Err(format!("duplicate CFF DICT operator {op:#x}"));
            }
        } else {
            return Err(format!("reserved CFF DICT byte {first}"));
        }
    }
    if !stack.is_empty() {
        return Err("CFF DICT ends with unconsumed operands".into());
    }
    Ok(dict)
}

fn entry(dict: &Dict, op: u16, arity: usize) -> Result<Option<&[f64]>, String> {
    dict.get(&op)
        .map(|args| {
            if args.len() != arity {
                Err(format!(
                    "CFF DICT operator {op:#x} requires {arity} operands"
                ))
            } else {
                Ok(args.as_slice())
            }
        })
        .transpose()
}

fn scalar(dict: &Dict, op: u16, default: f64) -> Result<f64, String> {
    Ok(entry(dict, op, 1)?.map_or(default, |value| value[0]))
}

fn offset(dict: &Dict, op: u16) -> Result<usize, String> {
    integer(entry(dict, op, 1)?.ok_or_else(|| format!("missing CFF DICT operator {op:#x}"))?[0])
}

fn validate_top(dict: &Dict, strings: usize, fd: bool) -> Result<(), String> {
    for (&op, args) in dict {
        let arity =
            match op {
                0..=4 | 13 | 15..=17 | 0x0c00..=0x0c06 | 0x0c08 | 0x0c16 | 0x0c1f..=0x0c26 => 1,
                5 => 4,
                18 => 2,
                0x0c07 => 6,
                0x0c1e => 3,
                14 if !args.is_empty() => args.len(),
                0x0c14 | 0x0c15 | 0x0c17 => return Err(
                    "synthetic, embedded PostScript or multiple-master CFF fonts are unsupported"
                        .into(),
                ),
                _ => return Err(format!("unsupported CFF Top/Font DICT operator {op:#x}")),
            };
        entry(dict, op, arity)?;
        if matches!(op, 0..=4 | 0x0c00 | 0x0c16 | 0x0c26) {
            validate_sid(integer(args[0])?, strings)?;
        }
        if fd && matches!(op, 0x0c1e | 0x0c24 | 0x0c25) {
            return Err("nested CFF CID font dictionaries are invalid".into());
        }
    }
    if scalar(dict, 0x0c05, 0.0)? != 0.0 {
        return Err("stroked CFF PaintType is unsupported".into());
    }
    if scalar(dict, 0x0c06, 2.0)? != 2.0 {
        return Err("only CFF Type 2 charstrings are supported".into());
    }
    if scalar(dict, 0x0c21, 0.0)? != 0.0 {
        return Err("unsupported CFF CIDFontType".into());
    }
    Ok(())
}

fn validate_sid(sid: usize, strings: usize) -> Result<(), String> {
    if sid >= 65_000 || sid >= 391 + strings {
        return Err("CFF SID outside String INDEX".into());
    }
    Ok(())
}

// Standard and custom SIDs share the same namespace. Keep the original bytes
// for PDF CIDSystemInfo strings; they are not Unicode or glyph identifiers.
fn sid_bytes(data: &[u8], sid: usize, strings: &Index) -> Result<Box<[u8]>, String> {
    STANDARD_STRINGS
        .get(sid)
        .copied()
        .or_else(|| strings.get(data, sid - STANDARD_STRINGS.len()))
        .map(Box::from)
        .ok_or_else(|| "CFF SID outside String INDEX".into())
}

struct Private {
    subrs: Index,
    default_width: f64,
    nominal_width: f64,
}

fn private(data: &[u8], dict: &Dict, budget: &mut usize) -> Result<Private, String> {
    let location = entry(dict, 18, 2)?.ok_or("CFF font lacks its required Private DICT")?;
    let length = integer(location[0])?;
    let start = integer(location[1])?;
    let end = start
        .checked_add(length)
        .ok_or("CFF Private DICT range overflow")?;
    let dict = dictionary(
        data.get(start..end)
            .ok_or("CFF Private DICT outside table")?,
    )?;
    for (&op, args) in &dict {
        let arity = match op {
            6 | 8 if args.len().is_multiple_of(2) && args.len() <= 14 => args.len(),
            7 | 9 if args.len().is_multiple_of(2) && args.len() <= 10 => args.len(),
            0x0c0c | 0x0c0d if args.len() <= 12 => args.len(),
            10 | 11 | 19..=21 | 0x0c09..=0x0c0b | 0x0c0e | 0x0c10..=0x0c13 => 1,
            _ => return Err(format!("unsupported CFF Private DICT operator {op:#x}")),
        };
        entry(&dict, op, arity)?;
    }
    if scalar(&dict, 0x0c10, -1.0)? != -1.0 {
        return Err("encrypted CFF charstrings are unsupported".into());
    }
    let subrs = if let Some(relative) = entry(&dict, 19, 1)? {
        let relative = integer(relative[0])?;
        if relative < length {
            return Err("CFF local Subrs overlaps Private DICT".into());
        }
        let mut cursor = start
            .checked_add(relative)
            .ok_or("CFF local Subrs offset overflow")?;
        Index::parse(data, &mut cursor, budget)?
    } else {
        Index::default()
    };
    Ok(Private {
        subrs,
        default_width: checked(scalar(&dict, 20, 0.0)?)?,
        nominal_width: checked(scalar(&dict, 21, 0.0)?)?,
    })
}

fn charset(
    data: &[u8],
    start: usize,
    count: usize,
    strings: usize,
    cid: bool,
) -> Result<Vec<u16>, String> {
    if start <= 2 {
        if cid {
            return Err("CID-keyed CFF requires an explicit charset".into());
        }
        let values: Vec<u16> = match start {
            0 => (0..229).collect(),
            1 => EXPERT_CHARSET.to_vec(),
            2 => EXPERT_SUBSET_CHARSET.to_vec(),
            _ => unreachable!(),
        };
        return values
            .get(..count)
            .map(<[u16]>::to_vec)
            .ok_or_else(|| "CFF glyph count exceeds predefined charset".into());
    }
    let mut cursor = start;
    let format = byte(data, &mut cursor)?;
    if format > 2 {
        return Err("unsupported CFF charset format".into());
    }
    let mut values = Vec::with_capacity(count);
    values.push(0);
    let mut seen = [0u64; (u16::MAX as usize + 1) / 64];
    seen[0] = 1;
    let mut duplicate = false;
    while values.len() < count {
        let first = unsigned(data, &mut cursor, 2)?;
        let additional = match format {
            0 => 0,
            1 => unsigned(data, &mut cursor, 1)?,
            2 => unsigned(data, &mut cursor, 2)?,
            _ => unreachable!(),
        };
        if additional + 1 > count - values.len() || first + additional > u16::MAX as usize {
            return Err("invalid CFF charset range".into());
        }
        let last = first + additional;
        if !cid {
            validate_sid(last, strings)?;
        }
        values.extend(first as u16..=last as u16);
        for (word, seen) in (first / 64..).zip(&mut seen[first / 64..=last / 64]) {
            let from = first.max(word * 64) % 64;
            let to = last.min(word * 64 + 63) % 64;
            let ids = u64::MAX << from & u64::MAX >> (63 - to);
            duplicate |= *seen & ids != 0;
            *seen |= ids;
        }
    }
    if duplicate {
        return Err("duplicate CFF charset identifier".into());
    }
    Ok(values)
}

fn encoding(data: &[u8], start: usize, charset: &[u16], strings: usize) -> Result<(), String> {
    if start <= 1 {
        return Ok(());
    }
    let mut cursor = start;
    let format = byte(data, &mut cursor)?;
    let count = usize::from(byte(data, &mut cursor)?);
    let mut used = [false; 256];
    let mut gids = 1usize;
    let mut assign = |code: usize| -> Result<(), String> {
        if code >= used.len() || used[code] || gids >= charset.len() {
            return Err("invalid CFF encoding code or glyph range".into());
        }
        used[code] = true;
        gids += 1;
        Ok(())
    };
    match format & 0x7f {
        0 => {
            for _ in 0..count {
                assign(usize::from(byte(data, &mut cursor)?))?;
            }
        }
        1 => {
            for _ in 0..count {
                let first = usize::from(byte(data, &mut cursor)?);
                let additional = usize::from(byte(data, &mut cursor)?);
                for code in first..=first + additional {
                    assign(code)?;
                }
            }
        }
        _ => return Err("unsupported CFF encoding format".into()),
    }
    if format & 0x80 != 0 {
        let count = byte(data, &mut cursor)?;
        for _ in 0..count {
            let code = usize::from(byte(data, &mut cursor)?);
            let sid = unsigned(data, &mut cursor, 2)?;
            validate_sid(sid, strings)?;
            if used[code] || !charset.contains(&(sid as u16)) {
                return Err("invalid CFF encoding supplement".into());
            }
            used[code] = true;
        }
    }
    Ok(())
}

fn fdselect(data: &[u8], start: usize, count: usize, fds: usize) -> Result<Vec<u8>, String> {
    let mut cursor = start;
    let format = byte(data, &mut cursor)?;
    let values = match format {
        0 => {
            let end = cursor
                .checked_add(count)
                .ok_or("CFF FDSelect range overflow")?;
            data.get(cursor..end)
                .ok_or("truncated CFF FDSelect array")?
                .to_vec()
        }
        3 => {
            let ranges = unsigned(data, &mut cursor, 2)?;
            if ranges == 0 || ranges > count {
                return Err("invalid CFF FDSelect range count".into());
            }
            let mut values = Vec::with_capacity(count);
            let mut first = unsigned(data, &mut cursor, 2)?;
            if first != 0 {
                return Err("CFF FDSelect first range is not zero".into());
            }
            for _ in 0..ranges {
                let fd = byte(data, &mut cursor)?;
                let end = unsigned(data, &mut cursor, 2)?;
                if end <= first || end > count {
                    return Err("invalid CFF FDSelect range".into());
                }
                values.resize(end, fd);
                first = end;
            }
            if first != count {
                return Err("CFF FDSelect sentinel differs from glyph count".into());
            }
            values
        }
        _ => return Err("unsupported CFF1 FDSelect format".into()),
    };
    if values.iter().any(|value| usize::from(*value) >= fds) {
        return Err("CFF FDSelect references a missing font dictionary".into());
    }
    Ok(values)
}

#[derive(Clone)]
pub(crate) struct Cff<'a> {
    data: &'a [u8],
    program: Arc<Program>,
}

/// What parsing learned about a CFF table, without borrowing from it.
struct Program {
    name: Box<[u8]>,
    charstrings: Index,
    global: Index,
    private: Vec<Private>,
    fdselect: Vec<u8>,
    charset: Vec<u16>,
    cid: bool,
    collection: Option<Collection>,
    matrix: [f64; 6],
}

struct Collection {
    registry: Box<[u8]>,
    ordering: Box<[u8]>,
    supplement: u32,
}

impl<'a> Cff<'a> {
    pub(crate) fn parse(data: &'a [u8], glyphs: u16) -> Result<Self, String> {
        if data.len() > MAX_BYTES {
            return Err("CFF exceeds the 64 MiB input budget".into());
        }
        let mut cursor = 0;
        if byte(data, &mut cursor)? != 1 || byte(data, &mut cursor)? != 0 {
            return Err("only CFF version 1.0 is supported".into());
        }
        let header = usize::from(byte(data, &mut cursor)?);
        let off_size = byte(data, &mut cursor)?;
        if header < 4 || header > data.len() || !(1..=4).contains(&off_size) {
            return Err("invalid CFF header".into());
        }
        cursor = header;
        let mut budget = MAX_ENTRIES;
        let names = Index::parse(data, &mut cursor, &mut budget)?;
        let top = Index::parse(data, &mut cursor, &mut budget)?;
        let strings = Index::parse(data, &mut cursor, &mut budget)?;
        let global = Index::parse(data, &mut cursor, &mut budget)?;
        let (Some(name @ [_, ..]), 1, 1) = (names.get(data, 0), names.count, top.count) else {
            return Err("OpenType CFF requires exactly one named font".into());
        };
        if name.len() > 127 {
            return Err("OpenType CFF requires exactly one named font".into());
        }
        let top = dictionary(top.get(data, 0).expect("validated INDEX entry"))?;
        validate_top(&top, strings.count, false)?;
        let matrix = if let Some(values) = entry(&top, 0x0c07, 6)? {
            values.try_into().expect("checked matrix arity")
        } else {
            DEFAULT_MATRIX
        };
        for value in matrix {
            checked(value)?;
        }
        if matrix[0] * matrix[3] - matrix[1] * matrix[2] == 0.0 {
            return Err("singular CFF FontMatrix".into());
        }
        let mut cursor = offset(&top, 17)?;
        let charstrings = Index::parse(data, &mut cursor, &mut budget)?;
        if charstrings.count != usize::from(glyphs) || glyphs == 0 {
            return Err("CFF CharStrings count differs from maxp glyph count".into());
        }
        if charstrings.longest > 65_535 {
            return Err("CFF charstring byte limit exceeded".into());
        }
        let cid = top.contains_key(&0x0c1e);
        let mut collection = None;
        let (private, fdselect) = if cid {
            let ros = entry(&top, 0x0c1e, 3)?.expect("present ROS");
            validate_sid(integer(ros[0])?, strings.count)?;
            validate_sid(integer(ros[1])?, strings.count)?;
            collection = Some(Collection {
                registry: sid_bytes(data, integer(ros[0])?, &strings)?,
                ordering: sid_bytes(data, integer(ros[1])?, &strings)?,
                supplement: integer(ros[2])? as u32,
            });
            if top.contains_key(&16) || top.contains_key(&18) {
                return Err("CID-keyed CFF has a top-level Encoding or Private dictionary".into());
            }
            let mut cursor = offset(&top, 0x0c24)?;
            let dictionaries = Index::parse(data, &mut cursor, &mut budget)?;
            if dictionaries.count == 0 || dictionaries.count > 256 {
                return Err("CFF Font DICT count must be between one and 256".into());
            }
            let mut private_dicts = Vec::with_capacity(dictionaries.count);
            for item in 0..dictionaries.count {
                let bytes = dictionaries.get(data, item).expect("validated INDEX entry");
                let dict = dictionary(bytes)?;
                validate_top(&dict, strings.count, true)?;
                if dict.contains_key(&0x0c07) {
                    return Err("per-FD CFF FontMatrix is unsupported".into());
                }
                if !dict.contains_key(&18) {
                    return Err("CFF Font DICT lacks its Private dictionary".into());
                }
                private_dicts.push(private(data, &dict, &mut budget)?);
            }
            let select = fdselect(
                data,
                offset(&top, 0x0c25)?,
                usize::from(glyphs),
                private_dicts.len(),
            )?;
            (private_dicts, select)
        } else {
            if top.contains_key(&0x0c24) || top.contains_key(&0x0c25) {
                return Err("CFF FDArray/FDSelect without ROS".into());
            }
            (
                vec![private(data, &top, &mut budget)?],
                vec![0; usize::from(glyphs)],
            )
        };
        let charset_start = integer(scalar(&top, 15, 0.0)?)?;
        let charset = charset(data, charset_start, usize::from(glyphs), strings.count, cid)?;
        if !cid {
            encoding(
                data,
                integer(scalar(&top, 16, 0.0)?)?,
                &charset,
                strings.count,
            )?;
        }
        Ok(Self {
            data,
            program: Arc::new(Program {
                name: name.into(),
                charstrings,
                global,
                private,
                fdselect,
                charset,
                cid,
                collection,
                matrix,
            }),
        })
    }

    /// The program without its table. Only [`Cff::attach`] makes it usable.
    pub(crate) fn detach(self) -> Cff<'static> {
        self.attach(&[])
    }

    /// The program over the table it was parsed from.
    pub(crate) fn attach(self, data: &[u8]) -> Cff<'_> {
        Cff {
            data,
            program: self.program,
        }
    }

    pub(crate) fn data(&self) -> &'a [u8] {
        self.data
    }

    pub(crate) fn info(&self) -> Cff1FontInfo<'_> {
        let program = &*self.program;
        let charset = match &program.collection {
            Some(collection) => Cff1Charset::CidKeyed {
                registry: &collection.registry,
                ordering: &collection.ordering,
                supplement: collection.supplement,
                glyph_cids: &program.charset,
            },
            None => Cff1Charset::NameKeyed,
        };
        Cff1FontInfo {
            data: self.data,
            postscript_name: &program.name,
            font_matrix: program.matrix,
            charset,
        }
    }

    pub(crate) fn outline(
        &self,
        id: u16,
        advance: u16,
        units: u16,
    ) -> Result<GlyphOutline, String> {
        let mut budget = MAX_OPERATIONS;
        let mut commands = self.decode(usize::from(id), true, &mut budget)?;
        // Convert the matrix to OpenType design units before applying it. The
        // common 0.001 matrix with a 1000-unit em is then exactly identity,
        // retaining integral Type 2 coordinates without a floating roundtrip.
        let matrix = self.program.matrix.map(|value| value * f64::from(units));
        let transform = |point: &mut [f64; 2]| -> Result<(), String> {
            let [x, y] = *point;
            *point = [
                checked(matrix[0] * x + matrix[2] * y + matrix[4])?,
                checked(matrix[1] * x + matrix[3] * y + matrix[5])?,
            ];
            Ok(())
        };
        for command in &mut commands {
            match command {
                CubicPathCommand::Move(p) | CubicPathCommand::Line(p) => transform(p)?,
                CubicPathCommand::Curve(a, b, c) => {
                    transform(a)?;
                    transform(b)?;
                    transform(c)?;
                }
                CubicPathCommand::Close => {}
            }
        }
        GlyphOutline::from_cubic_commands(commands, f32::from(advance))
    }

    fn decode(
        &self,
        id: usize,
        composite: bool,
        budget: &mut usize,
    ) -> Result<Vec<CubicPathCommand>, String> {
        let program = &*self.program;
        let bytes = program
            .charstrings
            .get(self.data, id)
            .ok_or("CFF glyph identifier outside font")?;
        let private = &program.private[usize::from(program.fdselect[id])];
        let mut exec = Executor::new(private.default_width);
        if exec.run(self, private, bytes, false, 0, budget)? != End::Glyph {
            return Err("CFF charstring lacks endchar".into());
        }
        if let Some([dx, dy, base, accent]) = exec.composite {
            if !composite || program.cid || !exec.path.commands.is_empty() {
                return Err(
                    "nested, CID-keyed or path-bearing CFF endchar composition is invalid".into(),
                );
            }
            let gid = |code: f64| -> Result<usize, String> {
                let code = integer(code)?;
                let sid =
                    standard_sid(code).ok_or("undefined CFF composition StandardEncoding code")?;
                program
                    .charset
                    .iter()
                    .position(|value| *value == sid)
                    .ok_or_else(|| "missing CFF composition glyph".into())
            };
            exec.path.commands = self.decode(gid(base)?, false, budget)?;
            let accent = self.decode(gid(accent)?, false, budget)?;
            for mut command in accent {
                let translate = |point: &mut [f64; 2]| -> Result<(), String> {
                    point[0] = checked(point[0] + dx)?;
                    point[1] = checked(point[1] + dy)?;
                    Ok(())
                };
                match &mut command {
                    CubicPathCommand::Move(p) | CubicPathCommand::Line(p) => translate(p)?,
                    CubicPathCommand::Curve(a, b, c) => {
                        translate(a)?;
                        translate(b)?;
                        translate(c)?;
                    }
                    CubicPathCommand::Close => {}
                }
                exec.path.push_command(command)?;
            }
        }
        Ok(exec.path.commands)
    }
}

#[derive(PartialEq)]
enum End {
    Return,
    Glyph,
}

struct Operands {
    values: [f64; MAX_OPERANDS],
    len: usize,
}

impl Operands {
    fn push(&mut self, value: f64) -> Result<(), String> {
        self.push_literal(checked(value)?)
    }

    // Type 2 literals are signed 16-bit integers or 16.16 fixed point at most.
    fn push_literal(&mut self, value: f64) -> Result<(), String> {
        if self.len >= self.values.len() {
            return Err("Type 2 operand stack limit exceeded".into());
        }
        self.values[self.len] = value;
        self.len += 1;
        Ok(())
    }

    fn pop(&mut self) -> Result<f64, String> {
        self.len = self
            .len
            .checked_sub(1)
            .ok_or("Type 2 operand stack underflow")?;
        Ok(self.values[self.len])
    }

    fn take(&mut self) -> &[f64] {
        &self.values[..std::mem::take(&mut self.len)]
    }

    fn args(&mut self, count: usize) -> Result<&[f64], String> {
        if self.len != count {
            return Err(format!(
                "Type 2 operator requires {count} operands, got {}",
                self.len
            ));
        }
        Ok(self.take())
    }

    fn remove_width(&mut self) -> f64 {
        let width = self.values[0];
        self.values.copy_within(1..self.len, 0);
        self.len -= 1;
        width
    }
}

#[derive(Default)]
struct Path {
    commands: Vec<CubicPathCommand>,
    current: [f64; 2],
    open: bool,
}

impl Path {
    fn push_command(&mut self, command: CubicPathCommand) -> Result<(), String> {
        if self.commands.len() >= MAX_SEGMENTS {
            return Err("Type 2 path segment limit exceeded".into());
        }
        self.commands.push(command);
        Ok(())
    }
    fn close(&mut self) -> Result<(), String> {
        if self.open {
            self.push_command(CubicPathCommand::Close)?;
            self.open = false;
        }
        Ok(())
    }
    fn point(&mut self, dx: f64, dy: f64) -> Result<[f64; 2], String> {
        self.current = [
            checked(self.current[0] + dx)?,
            checked(self.current[1] + dy)?,
        ];
        Ok(self.current)
    }
    fn line(&mut self, dx: f64, dy: f64) -> Result<(), String> {
        if !self.open {
            return Err("Type 2 line without moveto".into());
        }
        let point = self.point(dx, dy)?;
        self.push_command(CubicPathCommand::Line(point))
    }
    fn curve(&mut self, values: &[f64]) -> Result<(), String> {
        if !self.open {
            return Err("Type 2 curve without moveto".into());
        }
        let a = self.point(values[0], values[1])?;
        let b = self.point(values[2], values[3])?;
        let c = self.point(values[4], values[5])?;
        self.push_command(CubicPathCommand::Curve(a, b, c))
    }
}

struct Executor {
    stack: Operands,
    transient: [Option<f64>; 32],
    path: Path,
    width_seen: bool,
    width: f64,
    stems: usize,
    masked: bool,
    composite: Option<[f64; 4]>,
}

impl Executor {
    fn new(width: f64) -> Self {
        Self {
            stack: Operands {
                values: [0.0; MAX_OPERANDS],
                len: 0,
            },
            transient: [None; 32],
            path: Path::default(),
            width_seen: false,
            width,
            stems: 0,
            masked: false,
            composite: None,
        }
    }

    fn width(&mut self, optional: bool, private: &Private) -> Result<(), String> {
        if !self.width_seen {
            if optional {
                self.width = checked(private.nominal_width + self.stack.remove_width())?;
            }
            self.width_seen = true;
        }
        Ok(())
    }
    fn stems(&mut self, private: &Private, mask: bool) -> Result<(), String> {
        self.width(!self.stack.len.is_multiple_of(2), private)?;
        if !self.stack.len.is_multiple_of(2) || (!mask && self.stack.len == 0) {
            return Err("Type 2 stem operator has an invalid operand count".into());
        }
        if self.stack.len != 0 && (self.masked || !self.path.commands.is_empty()) {
            return Err("Type 2 declares stems after masks or path construction".into());
        }
        self.stems += self.stack.len / 2;
        if self.stems > 96 {
            return Err("Type 2 stem hint limit exceeded".into());
        }
        self.stack.len = 0;
        Ok(())
    }
    fn run(
        &mut self,
        font: &Cff<'_>,
        private: &Private,
        data: &[u8],
        subr: bool,
        depth: usize,
        budget: &mut usize,
    ) -> Result<End, String> {
        if depth > 10 {
            return Err("Type 2 subroutine nesting limit exceeded".into());
        }
        if data.len() > 65_535 {
            return Err("Type 2 charstring byte limit exceeded".into());
        }
        let mut cursor = 0;
        while cursor < data.len() {
            *budget = budget
                .checked_sub(1)
                .ok_or("Type 2 operation limit exceeded")?;
            let op = byte(data, &mut cursor)?;
            if matches!(op, 28 | 32..=255) {
                self.stack
                    .push_literal(number(data, &mut cursor, op, false)?)?;
                continue;
            }
            match op {
                1 | 3 | 18 | 23 => self.stems(private, false)?,
                19 | 20 => {
                    self.stems(private, true)?;
                    if self.stems == 0 {
                        return Err("Type 2 hint mask has no stem hints".into());
                    }
                    let count = self.stems.div_ceil(8);
                    let end = cursor
                        .checked_add(count)
                        .ok_or("Type 2 mask range overflow")?;
                    data.get(cursor..end).ok_or("truncated Type 2 hint mask")?;
                    cursor = end;
                    self.masked = true;
                }
                4 | 21 | 22 => {
                    let count = if op == 21 { 2 } else { 1 };
                    self.width(self.stack.len == count + 1, private)?;
                    let args = self.stack.args(count)?;
                    self.path.close()?;
                    let (dx, dy) = match op {
                        4 => (0.0, args[0]),
                        22 => (args[0], 0.0),
                        _ => (args[0], args[1]),
                    };
                    let point = self.path.point(dx, dy)?;
                    self.path.push_command(CubicPathCommand::Move(point))?;
                    self.path.open = true;
                }
                5 => {
                    let args = self.stack.take();
                    if args.is_empty() || !args.len().is_multiple_of(2) {
                        return Err("invalid Type 2 rlineto operands".into());
                    }
                    for pair in args.chunks_exact(2) {
                        self.path.line(pair[0], pair[1])?;
                    }
                }
                6 | 7 => {
                    let args = self.stack.take();
                    if args.is_empty() {
                        return Err("empty Type 2 alternating lineto".into());
                    }
                    let mut horizontal = op == 6;
                    for &value in args {
                        self.path.line(
                            if horizontal { value } else { 0.0 },
                            if horizontal { 0.0 } else { value },
                        )?;
                        horizontal = !horizontal;
                    }
                }
                8 => {
                    let args = self.stack.take();
                    if args.is_empty() || !args.len().is_multiple_of(6) {
                        return Err("invalid Type 2 rrcurveto operands".into());
                    }
                    for values in args.chunks_exact(6) {
                        self.path.curve(values)?;
                    }
                }
                10 | 29 => {
                    let index = signed(self.stack.pop()?)?;
                    let subrs = if op == 10 {
                        &private.subrs
                    } else {
                        &font.program.global
                    };
                    let bias = if subrs.count < 1240 {
                        107i64
                    } else if subrs.count < 33_900 {
                        1131
                    } else {
                        32_768
                    };
                    let index = i64::from(index) + bias;
                    let bytes = usize::try_from(index)
                        .ok()
                        .and_then(|index| subrs.get(font.data, index))
                        .ok_or("Type 2 subroutine identifier outside INDEX")?;
                    if self.run(font, private, bytes, true, depth + 1, budget)? == End::Glyph {
                        if cursor != data.len() {
                            return Err("Type 2 bytes follow terminal endchar subroutine".into());
                        }
                        return Ok(End::Glyph);
                    }
                }
                11 => {
                    if !subr || cursor != data.len() {
                        return Err("Type 2 return outside a terminal subroutine position".into());
                    }
                    return Ok(End::Return);
                }
                12 => {
                    let escaped = byte(data, &mut cursor)?;
                    self.escape(escaped)?;
                }
                14 => {
                    self.width(matches!(self.stack.len, 1 | 5), private)?;
                    if self.stack.len == 4 {
                        self.composite = Some(
                            self.stack
                                .args(4)?
                                .try_into()
                                .expect("checked composite arity"),
                        );
                    } else {
                        self.stack.args(0)?;
                    }
                    self.path.close()?;
                    if cursor != data.len() {
                        return Err("Type 2 bytes follow endchar".into());
                    }
                    return Ok(End::Glyph);
                }
                24 | 25 => {
                    let args = self.stack.take();
                    if args.len() < 8 {
                        return Err("insufficient Type 2 combined path operands".into());
                    }
                    if op == 24 {
                        let end = args.len() - 2;
                        if !end.is_multiple_of(6) {
                            return Err("invalid Type 2 rcurveline operands".into());
                        }
                        for values in args[..end].chunks_exact(6) {
                            self.path.curve(values)?;
                        }
                        self.path.line(args[end], args[end + 1])?;
                    } else {
                        let end = args.len() - 6;
                        if !end.is_multiple_of(2) {
                            return Err("invalid Type 2 rlinecurve operands".into());
                        }
                        for values in args[..end].chunks_exact(2) {
                            self.path.line(values[0], values[1])?;
                        }
                        self.path.curve(&args[end..])?;
                    }
                }
                26 | 27 | 30 | 31 => {
                    let args = self.stack.take();
                    if args.len() < 4 || !matches!(args.len() % 4, 0 | 1) {
                        return Err("invalid Type 2 specialized curveto operands".into());
                    }
                    if op == 26 || op == 27 {
                        let optional = args.len() % 4 == 1;
                        for (index, values) in
                            args[usize::from(optional)..].chunks_exact(4).enumerate()
                        {
                            let extra = if index == 0 && optional { args[0] } else { 0.0 };
                            if op == 26 {
                                self.path.curve(&[
                                    extra, values[0], values[1], values[2], 0.0, values[3],
                                ])?;
                            } else {
                                self.path.curve(&[
                                    values[0], extra, values[1], values[2], values[3], 0.0,
                                ])?;
                            }
                        }
                    } else {
                        let curves = args.len() / 4;
                        let mut horizontal = op == 31;
                        for (index, values) in args[..curves * 4].chunks_exact(4).enumerate() {
                            let extra = if index + 1 == curves && args.len() % 4 == 1 {
                                args[args.len() - 1]
                            } else {
                                0.0
                            };
                            if horizontal {
                                self.path.curve(&[
                                    values[0], 0.0, values[1], values[2], extra, values[3],
                                ])?;
                            } else {
                                self.path.curve(&[
                                    0.0, values[0], values[1], values[2], values[3], extra,
                                ])?;
                            }
                            horizontal = !horizontal;
                        }
                    }
                }
                _ => return Err(format!("unsupported Type 2 charstring operator {op}")),
            }
        }
        Err(if subr {
            "Type 2 subroutine lacks return or endchar"
        } else {
            "Type 2 glyph lacks endchar"
        }
        .into())
    }
    fn escape(&mut self, op: u8) -> Result<(), String> {
        match op {
            0 => {} // Deprecated dotsection is an unhinted design-geometry no-op.
            3 | 4 | 10..=12 | 15 | 24 => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                let value = match op {
                    3 => f64::from(u8::from(a != 0.0 && b != 0.0)),
                    4 => f64::from(u8::from(a != 0.0 || b != 0.0)),
                    10 => a + b,
                    11 => a - b,
                    12 if b != 0.0 => a / b,
                    12 => return Err("Type 2 division by zero".into()),
                    15 => f64::from(u8::from(a == b)),
                    24 => a * b,
                    _ => unreachable!(),
                };
                self.stack.push(value)?;
            }
            5 | 9 | 14 | 26 => {
                let value = self.stack.pop()?;
                self.stack.push(match op {
                    5 => f64::from(u8::from(value == 0.0)),
                    9 => value.abs(),
                    14 => -value,
                    26 if value >= 0.0 => value.sqrt(),
                    _ => return Err("negative Type 2 square root".into()),
                })?;
            }
            18 => {
                self.stack.pop()?;
            }
            20 => {
                let index = integer(self.stack.pop()?)?;
                let value = self.stack.pop()?;
                *self
                    .transient
                    .get_mut(index)
                    .ok_or("Type 2 transient array index outside bounds")? = Some(value);
            }
            21 => {
                let index = integer(self.stack.pop()?)?;
                let value = self
                    .transient
                    .get(index)
                    .copied()
                    .flatten()
                    .ok_or("Type 2 transient array read is outside bounds or uninitialized")?;
                self.stack.push(value)?;
            }
            22 => {
                let v2 = self.stack.pop()?;
                let v1 = self.stack.pop()?;
                let s2 = self.stack.pop()?;
                let s1 = self.stack.pop()?;
                self.stack.push(if v1 <= v2 { s1 } else { s2 })?;
            }
            23 => return Err("Type 2 random operator is unsupported".into()),
            27 => {
                let value = *self.stack.values[..self.stack.len]
                    .last()
                    .ok_or("Type 2 dup stack underflow")?;
                self.stack.push(value)?;
            }
            28 => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                self.stack.push(b)?;
                self.stack.push(a)?;
            }
            29 => {
                let index = signed(self.stack.pop()?)?.max(0) as usize;
                let index = self
                    .stack
                    .len
                    .checked_sub(index + 1)
                    .ok_or("Type 2 index stack underflow")?;
                self.stack.push(self.stack.values[index])?;
            }
            30 => {
                let shift = signed(self.stack.pop()?)?;
                let count = integer(self.stack.pop()?)?;
                let start = self
                    .stack
                    .len
                    .checked_sub(count)
                    .ok_or("Type 2 roll stack underflow")?;
                if count != 0 {
                    self.stack.values[start..self.stack.len]
                        .rotate_right(i64::from(shift).rem_euclid(count as i64) as usize);
                }
            }
            34 => {
                let a = self.stack.args(7)?;
                self.path.curve(&[a[0], 0.0, a[1], a[2], a[3], 0.0])?;
                self.path.curve(&[a[4], 0.0, a[5], -a[2], a[6], 0.0])?;
            }
            35 => {
                let a = self.stack.args(13)?;
                self.path.curve(&a[..6])?;
                self.path.curve(&a[6..12])?;
            }
            36 => {
                let a = self.stack.args(9)?;
                self.path.curve(&[a[0], a[1], a[2], a[3], a[4], 0.0])?;
                self.path
                    .curve(&[a[5], 0.0, a[6], a[7], a[8], -(a[1] + a[3] + a[7])])?;
            }
            37 => {
                let a = self.stack.args(11)?;
                let dx = a[..10].iter().step_by(2).sum::<f64>();
                let dy = a[1..10].iter().step_by(2).sum::<f64>();
                self.path.curve(&a[..6])?;
                self.path.curve(&[
                    a[6],
                    a[7],
                    a[8],
                    a[9],
                    if dx.abs() > dy.abs() { a[10] } else { -dx },
                    if dx.abs() > dy.abs() { -dy } else { a[10] },
                ])?;
            }
            _ => return Err(format!("unsupported Type 2 escaped operator {op}")),
        }
        Ok(())
    }
}

// Normative SID mappings from the CFF specification's predefined charset tables.
// StandardEncoding codes 32..126 map to SIDs 1..95; its remaining mappings are
// listed explicitly. These describe format data, not an inferred Unicode map.
fn standard_sid(code: usize) -> Option<u16> {
    if (32..=126).contains(&code) {
        return Some((code - 31) as u16);
    }
    STANDARD_SIDS
        .iter()
        .find_map(|&(byte, sid)| (usize::from(byte) == code).then_some(sid))
}

const STANDARD_SIDS: &[(u8, u16)] = &[
    (161, 96),
    (162, 97),
    (163, 98),
    (164, 99),
    (165, 100),
    (166, 101),
    (167, 102),
    (168, 103),
    (169, 104),
    (170, 105),
    (171, 106),
    (172, 107),
    (173, 108),
    (174, 109),
    (175, 110),
    (177, 111),
    (178, 112),
    (179, 113),
    (180, 114),
    (182, 115),
    (183, 116),
    (184, 117),
    (185, 118),
    (186, 119),
    (187, 120),
    (188, 121),
    (189, 122),
    (191, 123),
    (193, 124),
    (194, 125),
    (195, 126),
    (196, 127),
    (197, 128),
    (198, 129),
    (199, 130),
    (200, 131),
    (202, 132),
    (203, 133),
    (205, 134),
    (206, 135),
    (207, 136),
    (208, 137),
    (225, 138),
    (227, 139),
    (232, 140),
    (233, 141),
    (234, 142),
    (235, 143),
    (241, 144),
    (245, 145),
    (248, 146),
    (249, 147),
    (250, 148),
    (251, 149),
];
const EXPERT_CHARSET: &[u16] = &[
    0, 1, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242,
    243, 244, 245, 246, 247, 248, 27, 28, 249, 250, 251, 252, 253, 254, 255, 256, 257, 258, 259,
    260, 261, 262, 263, 264, 265, 266, 109, 110, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276,
    277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295,
    296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314,
    315, 316, 317, 318, 158, 155, 163, 319, 320, 321, 322, 323, 324, 325, 326, 150, 164, 169, 327,
    328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
    347, 348, 349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365,
    366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378,
];
const EXPERT_SUBSET_CHARSET: &[u16] = &[
    0, 1, 231, 232, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242, 243, 244, 245, 246,
    247, 248, 27, 28, 249, 250, 251, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264,
    265, 266, 109, 110, 267, 268, 269, 270, 271, 272, 300, 301, 302, 305, 314, 315, 158, 155, 163,
    320, 321, 322, 323, 324, 325, 326, 150, 164, 169, 327, 328, 329, 330, 331, 332, 333, 334, 335,
    336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
];

// CFF specification, Appendix A: the 391 standard String IDs.
const STANDARD_STRINGS: [&[u8]; 391] = [
    b".notdef",
    b"space",
    b"exclam",
    b"quotedbl",
    b"numbersign",
    b"dollar",
    b"percent",
    b"ampersand",
    b"quoteright",
    b"parenleft",
    b"parenright",
    b"asterisk",
    b"plus",
    b"comma",
    b"hyphen",
    b"period",
    b"slash",
    b"zero",
    b"one",
    b"two",
    b"three",
    b"four",
    b"five",
    b"six",
    b"seven",
    b"eight",
    b"nine",
    b"colon",
    b"semicolon",
    b"less",
    b"equal",
    b"greater",
    b"question",
    b"at",
    b"A",
    b"B",
    b"C",
    b"D",
    b"E",
    b"F",
    b"G",
    b"H",
    b"I",
    b"J",
    b"K",
    b"L",
    b"M",
    b"N",
    b"O",
    b"P",
    b"Q",
    b"R",
    b"S",
    b"T",
    b"U",
    b"V",
    b"W",
    b"X",
    b"Y",
    b"Z",
    b"bracketleft",
    b"backslash",
    b"bracketright",
    b"asciicircum",
    b"underscore",
    b"quoteleft",
    b"a",
    b"b",
    b"c",
    b"d",
    b"e",
    b"f",
    b"g",
    b"h",
    b"i",
    b"j",
    b"k",
    b"l",
    b"m",
    b"n",
    b"o",
    b"p",
    b"q",
    b"r",
    b"s",
    b"t",
    b"u",
    b"v",
    b"w",
    b"x",
    b"y",
    b"z",
    b"braceleft",
    b"bar",
    b"braceright",
    b"asciitilde",
    b"exclamdown",
    b"cent",
    b"sterling",
    b"fraction",
    b"yen",
    b"florin",
    b"section",
    b"currency",
    b"quotesingle",
    b"quotedblleft",
    b"guillemotleft",
    b"guilsinglleft",
    b"guilsinglright",
    b"fi",
    b"fl",
    b"endash",
    b"dagger",
    b"daggerdbl",
    b"periodcentered",
    b"paragraph",
    b"bullet",
    b"quotesinglbase",
    b"quotedblbase",
    b"quotedblright",
    b"guillemotright",
    b"ellipsis",
    b"perthousand",
    b"questiondown",
    b"grave",
    b"acute",
    b"circumflex",
    b"tilde",
    b"macron",
    b"breve",
    b"dotaccent",
    b"dieresis",
    b"ring",
    b"cedilla",
    b"hungarumlaut",
    b"ogonek",
    b"caron",
    b"emdash",
    b"AE",
    b"ordfeminine",
    b"Lslash",
    b"Oslash",
    b"OE",
    b"ordmasculine",
    b"ae",
    b"dotlessi",
    b"lslash",
    b"oslash",
    b"oe",
    b"germandbls",
    b"onesuperior",
    b"logicalnot",
    b"mu",
    b"trademark",
    b"Eth",
    b"onehalf",
    b"plusminus",
    b"Thorn",
    b"onequarter",
    b"divide",
    b"brokenbar",
    b"degree",
    b"thorn",
    b"threequarters",
    b"twosuperior",
    b"registered",
    b"minus",
    b"eth",
    b"multiply",
    b"threesuperior",
    b"copyright",
    b"Aacute",
    b"Acircumflex",
    b"Adieresis",
    b"Agrave",
    b"Aring",
    b"Atilde",
    b"Ccedilla",
    b"Eacute",
    b"Ecircumflex",
    b"Edieresis",
    b"Egrave",
    b"Iacute",
    b"Icircumflex",
    b"Idieresis",
    b"Igrave",
    b"Ntilde",
    b"Oacute",
    b"Ocircumflex",
    b"Odieresis",
    b"Ograve",
    b"Otilde",
    b"Scaron",
    b"Uacute",
    b"Ucircumflex",
    b"Udieresis",
    b"Ugrave",
    b"Yacute",
    b"Ydieresis",
    b"Zcaron",
    b"aacute",
    b"acircumflex",
    b"adieresis",
    b"agrave",
    b"aring",
    b"atilde",
    b"ccedilla",
    b"eacute",
    b"ecircumflex",
    b"edieresis",
    b"egrave",
    b"iacute",
    b"icircumflex",
    b"idieresis",
    b"igrave",
    b"ntilde",
    b"oacute",
    b"ocircumflex",
    b"odieresis",
    b"ograve",
    b"otilde",
    b"scaron",
    b"uacute",
    b"ucircumflex",
    b"udieresis",
    b"ugrave",
    b"yacute",
    b"ydieresis",
    b"zcaron",
    b"exclamsmall",
    b"Hungarumlautsmall",
    b"dollaroldstyle",
    b"dollarsuperior",
    b"ampersandsmall",
    b"Acutesmall",
    b"parenleftsuperior",
    b"parenrightsuperior",
    b"twodotenleader",
    b"onedotenleader",
    b"zerooldstyle",
    b"oneoldstyle",
    b"twooldstyle",
    b"threeoldstyle",
    b"fouroldstyle",
    b"fiveoldstyle",
    b"sixoldstyle",
    b"sevenoldstyle",
    b"eightoldstyle",
    b"nineoldstyle",
    b"commasuperior",
    b"threequartersemdash",
    b"periodsuperior",
    b"questionsmall",
    b"asuperior",
    b"bsuperior",
    b"centsuperior",
    b"dsuperior",
    b"esuperior",
    b"isuperior",
    b"lsuperior",
    b"msuperior",
    b"nsuperior",
    b"osuperior",
    b"rsuperior",
    b"ssuperior",
    b"tsuperior",
    b"ff",
    b"ffi",
    b"ffl",
    b"parenleftinferior",
    b"parenrightinferior",
    b"Circumflexsmall",
    b"hyphensuperior",
    b"Gravesmall",
    b"Asmall",
    b"Bsmall",
    b"Csmall",
    b"Dsmall",
    b"Esmall",
    b"Fsmall",
    b"Gsmall",
    b"Hsmall",
    b"Ismall",
    b"Jsmall",
    b"Ksmall",
    b"Lsmall",
    b"Msmall",
    b"Nsmall",
    b"Osmall",
    b"Psmall",
    b"Qsmall",
    b"Rsmall",
    b"Ssmall",
    b"Tsmall",
    b"Usmall",
    b"Vsmall",
    b"Wsmall",
    b"Xsmall",
    b"Ysmall",
    b"Zsmall",
    b"colonmonetary",
    b"onefitted",
    b"rupiah",
    b"Tildesmall",
    b"exclamdownsmall",
    b"centoldstyle",
    b"Lslashsmall",
    b"Scaronsmall",
    b"Zcaronsmall",
    b"Dieresissmall",
    b"Brevesmall",
    b"Caronsmall",
    b"Dotaccentsmall",
    b"Macronsmall",
    b"figuredash",
    b"hypheninferior",
    b"Ogoneksmall",
    b"Ringsmall",
    b"Cedillasmall",
    b"questiondownsmall",
    b"oneeighth",
    b"threeeighths",
    b"fiveeighths",
    b"seveneighths",
    b"onethird",
    b"twothirds",
    b"zerosuperior",
    b"foursuperior",
    b"fivesuperior",
    b"sixsuperior",
    b"sevensuperior",
    b"eightsuperior",
    b"ninesuperior",
    b"zeroinferior",
    b"oneinferior",
    b"twoinferior",
    b"threeinferior",
    b"fourinferior",
    b"fiveinferior",
    b"sixinferior",
    b"seveninferior",
    b"eightinferior",
    b"nineinferior",
    b"centinferior",
    b"dollarinferior",
    b"periodinferior",
    b"commainferior",
    b"Agravesmall",
    b"Aacutesmall",
    b"Acircumflexsmall",
    b"Atildesmall",
    b"Adieresissmall",
    b"Aringsmall",
    b"AEsmall",
    b"Ccedillasmall",
    b"Egravesmall",
    b"Eacutesmall",
    b"Ecircumflexsmall",
    b"Edieresissmall",
    b"Igravesmall",
    b"Iacutesmall",
    b"Icircumflexsmall",
    b"Idieresissmall",
    b"Ethsmall",
    b"Ntildesmall",
    b"Ogravesmall",
    b"Oacutesmall",
    b"Ocircumflexsmall",
    b"Otildesmall",
    b"Odieresissmall",
    b"OEsmall",
    b"Oslashsmall",
    b"Ugravesmall",
    b"Uacutesmall",
    b"Ucircumflexsmall",
    b"Udieresissmall",
    b"Yacutesmall",
    b"Thornsmall",
    b"Ydieresissmall",
    b"001.000",
    b"001.001",
    b"001.002",
    b"001.003",
    b"Black",
    b"Bold",
    b"Book",
    b"Light",
    b"Medium",
    b"Regular",
    b"Roman",
    b"Semibold",
];

#[cfg(test)]
mod tests;
