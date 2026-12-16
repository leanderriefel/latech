//! TeX Font Metric parsing and portable TeX82 fixed-point scaling.
//!
//! A TFM describes metrics and ligature programs, not glyph outlines. Character
//! codes in this format are font-local bytes; they are not Unicode code points.

use std::rc::Rc;

const UNITY: i64 = 65_536;
const MAX_FONT_SIZE: i64 = (1 << 27) - 1;

/// Interpretation of the two-bit character-info tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TfmGlyphTag {
    None,
    LigKern { start: u16 },
    NextLarger { code: u8 },
    Extensible { recipe: u8 },
}

/// Unscaled dimensions are signed fix_words: one design-size unit is 2^20.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TfmGlyph {
    pub width_fix: i32,
    pub height_fix: i32,
    pub depth_fix: i32,
    pub italic_fix: i32,
    pub tag: TfmGlyphTag,
}

/// Dimensions after TeX's exact font-loading conversion, in scaled points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaledTfmGlyph {
    pub width_sp: i64,
    pub height_sp: i64,
    pub depth_sp: i64,
    pub italic_sp: i64,
    pub tag: TfmGlyphTag,
}

/// A validated four-byte ligature/kern instruction, retaining the original bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TfmLigKernStep {
    pub skip: u8,
    pub next_char: u8,
    pub op: u8,
    pub remainder: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TfmLigKernOperation {
    Ligature {
        code: u8,
        keep_left: bool,
        keep_right: bool,
        pass_over: u8,
    },
    Kern {
        index: u16,
    },
    /// Follow this address only at a program's initial instruction. Encountered
    /// during its ordinary execution, this instruction halts without an action.
    Restart {
        target: u16,
    },
}

impl TfmLigKernStep {
    pub fn operation(self) -> TfmLigKernOperation {
        if self.skip > 128 {
            TfmLigKernOperation::Restart {
                target: u16::from(self.op) * 256 + u16::from(self.remainder),
            }
        } else if self.op >= 128 {
            TfmLigKernOperation::Kern {
                index: u16::from(self.op - 128) * 256 + u16::from(self.remainder),
            }
        } else {
            TfmLigKernOperation::Ligature {
                code: self.remainder,
                keep_left: self.op & 2 != 0,
                keep_right: self.op & 1 != 0,
                pass_over: self.op / 4,
            }
        }
    }

    /// The next instruction when the comparison does not match; a stop or
    /// restart instruction has no fall-through address.
    pub fn next_step(self, index: usize) -> Option<usize> {
        if self.skip < 128 {
            index.checked_add(usize::from(self.skip) + 1)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TfmExtensibleRecipe {
    pub top: Option<u8>,
    pub middle: Option<u8>,
    pub bottom: Option<u8>,
    /// Unlike the optional pieces, character zero is a valid repeat piece.
    pub repeat: u8,
}

#[derive(Debug, Clone, Copy)]
struct CharInfo {
    width: u8,
    height: u8,
    depth: u8,
    italic: u8,
    tag: TfmGlyphTag,
}

#[derive(Debug)]
struct TfmData {
    header: Vec<u32>,
    first: u16,
    chars: Vec<CharInfo>,
    width: Vec<i32>,
    height: Vec<i32>,
    depth: Vec<i32>,
    italic: Vec<i32>,
    lig_kern: Vec<TfmLigKernStep>,
    kern: Vec<i32>,
    extensible: Vec<TfmExtensibleRecipe>,
    parameters: Vec<i32>,
    boundary_char: Option<u8>,
    boundary_program: Option<u16>,
}

/// Immutable, owned TFM data. Cloning shares the validated tables.
#[derive(Debug, Clone)]
pub struct Tfm {
    data: Rc<TfmData>,
}

/// A font instance at an explicit positive size, sharing the unscaled TFM.
#[derive(Debug, Clone)]
pub struct ScaledTfm {
    tfm: Tfm,
    size_sp: i64,
    width: Vec<i64>,
    height: Vec<i64>,
    depth: Vec<i64>,
    italic: Vec<i64>,
    kern: Vec<i64>,
    parameters: Vec<i64>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Reader<'_> {
    fn word(&mut self) -> Result<[u8; 4], String> {
        let word = self
            .bytes
            .get(self.offset..self.offset + 4)
            .ok_or("truncated TFM table")?;
        self.offset += 4;
        Ok([word[0], word[1], word[2], word[3]])
    }

    fn dimensions(&mut self, count: usize, table: &str) -> Result<Vec<i32>, String> {
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            let word = self.word()?;
            if !matches!(word[0], 0 | 255) {
                return Err(format!("TFM {table} value exceeds 16 design-size units"));
            }
            values.push(i32::from_be_bytes(word));
        }
        Ok(values)
    }
}

impl Tfm {
    /// Encode the validated tables as a canonical ordinary TFM file. Reserved
    /// character-info bytes have no runtime meaning; all header words, metric
    /// slots (including absent characters), and programs retain their values.
    pub(crate) fn encode_format(
        &self,
        e: &mut crate::tex::format_io::Encoder,
    ) -> Result<(), String> {
        use crate::tex::format_io::SharedKind;
        if !e.shared(SharedKind::Tfm, Rc::as_ptr(&self.data) as usize)? {
            return Ok(());
        }
        let value = &self.data;
        let tables = [
            value.header.len(),
            value.chars.len(),
            value.width.len(),
            value.height.len(),
            value.depth.len(),
            value.italic.len(),
            value.lig_kern.len(),
            value.kern.len(),
            value.extensible.len(),
            value.parameters.len(),
        ];
        let words = 6 + tables.iter().sum::<usize>();
        let end = usize::from(value.first) + value.chars.len() - 1;
        e.usize(words * 4)?;
        for count in [
            words,
            value.header.len(),
            usize::from(value.first),
            end,
            value.width.len(),
            value.height.len(),
            value.depth.len(),
            value.italic.len(),
            value.lig_kern.len(),
            value.kern.len(),
            value.extensible.len(),
            value.parameters.len(),
        ] {
            e.raw(
                &u16::try_from(count)
                    .map_err(|_| "invalid retained TFM size")?
                    .to_be_bytes(),
            )?;
        }
        for &word in &value.header {
            e.raw(&word.to_be_bytes())?;
        }
        for info in &value.chars {
            let (tag, remainder) = match info.tag {
                TfmGlyphTag::None => (0, 0),
                TfmGlyphTag::LigKern { start } => (1, start as u8),
                TfmGlyphTag::NextLarger { code } => (2, code),
                TfmGlyphTag::Extensible { recipe } => (3, recipe),
            };
            e.raw(&[
                info.width,
                (info.height << 4) | info.depth,
                (info.italic << 2) | tag,
                remainder,
            ])?;
        }
        for table in [&value.width, &value.height, &value.depth, &value.italic] {
            for &word in table {
                e.raw(&word.to_be_bytes())?;
            }
        }
        for step in &value.lig_kern {
            e.raw(&[step.skip, step.next_char, step.op, step.remainder])?;
        }
        for &word in &value.kern {
            e.raw(&word.to_be_bytes())?;
        }
        for recipe in &value.extensible {
            e.raw(&[
                recipe.top.unwrap_or(0),
                recipe.middle.unwrap_or(0),
                recipe.bottom.unwrap_or(0),
                recipe.repeat,
            ])?;
        }
        for &word in &value.parameters {
            e.raw(&word.to_be_bytes())?;
        }
        Ok(())
    }

    pub(crate) fn decode_format(
        d: &mut crate::tex::format_io::Decoder<'_>,
        pool: &mut Vec<Option<Self>>,
    ) -> Result<Self, String> {
        let (id, new) = d.shared_header()?;
        if !new {
            return pool
                .get(id)
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| "invalid, forward, or cyclic TFM reference".into());
        }
        if id != pool.len() {
            return d.fail("invalid TFM-object ID");
        }
        d.claim(std::mem::size_of::<Option<Self>>())?;
        pool.try_reserve(1)
            .map_err(|_| "could not allocate TFM identities")?;
        pool.push(None);
        let bytes = d.bytes(32_767 * 4)?;
        let directory = bytes.get(..24).ok_or("truncated native TFM directory")?;
        let mut counts = [0_usize; 12];
        for (value, pair) in counts.iter_mut().zip(directory.chunks_exact(2)) {
            *value = usize::from(u16::from_be_bytes([pair[0], pair[1]]));
            if *value >= 32_768 {
                return d.fail("excessive native TFM table size");
            }
        }
        let [lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np] = counts;
        if bytes.len() != lf * 4 || ec > 255 || bc > ec + 1 {
            return d.fail("invalid native TFM directory");
        }
        let chars = ec + 1 - bc;
        if lf != 6 + lh + chars + nw + nh + nd + ni + nl + nk + ne + np {
            return d.fail("native TFM directory does not match tables");
        }
        // The ordinary parser has at most 32767 words, so charge all retained
        // vectors, its temporary parameter vector, and the Rc before parsing.
        d.claim(
            std::mem::size_of::<TfmData>()
                + 2 * std::mem::size_of::<usize>()
                + lh * std::mem::size_of::<u32>()
                + chars * std::mem::size_of::<CharInfo>()
                + (nw + nh + nd + ni + nk + np + np.saturating_sub(1)) * std::mem::size_of::<i32>()
                + nl * std::mem::size_of::<TfmLigKernStep>()
                + ne * std::mem::size_of::<TfmExtensibleRecipe>(),
        )?;
        let value = Self::parse(bytes)?;
        pool[id] = Some(value.clone());
        Ok(value)
    }

    /// Charge the exact derived vectors before rebuilding the scaled tables.
    pub(crate) fn scaled_format(
        &self,
        size_sp: i64,
        d: &mut crate::tex::format_io::Decoder<'_>,
    ) -> Result<ScaledTfm, String> {
        let value = &self.data;
        d.claim(
            (value.width.len()
                + value.height.len()
                + value.depth.len()
                + value.italic.len()
                + value.kern.len()
                + value.parameters.len().max(7))
                * std::mem::size_of::<i64>(),
        )?;
        self.scaled(size_sp)
    }

    /// Parse ordinary 8-bit TFM data. Extended OFM/JFM formats are rejected.
    /// TeX ignores data beyond the declared word count, and so does this reader.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let sizes = bytes.get(..24).ok_or("truncated TFM size directory")?;
        let mut counts = [0_usize; 12];
        for (count, pair) in counts.iter_mut().zip(sizes.chunks_exact(2)) {
            *count = usize::from(u16::from_be_bytes([pair[0], pair[1]]));
            if *count >= 32_768 {
                return Err("TFM size directory contains a value above 32767".into());
            }
        }
        let [lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np] = counts;
        if ec > 255 || bc > ec + 1 {
            return Err("TFM requires an ordinary 8-bit character range".into());
        }
        let char_count = ec + 1 - bc;
        if lf != 6 + lh + char_count + nw + nh + nd + ni + nl + nk + ne + np {
            return Err("TFM table sizes do not sum to the declared file length".into());
        }
        if lh < 2 {
            return Err("TFM header requires a checksum and design size".into());
        }
        if nw == 0 || nh == 0 || nd == 0 || ni == 0 {
            return Err("TFM dimension tables must each contain a zero entry".into());
        }
        let declared = bytes
            .get(..lf * 4)
            .ok_or("TFM file is shorter than its declared word count")?;
        let mut reader = Reader {
            bytes: declared,
            offset: 24,
        };
        let mut header = Vec::with_capacity(lh);
        for _ in 0..lh {
            header.push(u32::from_be_bytes(reader.word()?));
        }
        if header[1] >> 31 != 0 || i64::from(header[1] >> 4) < UNITY {
            return Err("TFM design size must be at least one point and below 2048 points".into());
        }
        let mut chars = Vec::with_capacity(char_count);
        for code in bc..=ec {
            let [width, hd, it, remainder] = reader.word()?;
            let height = hd >> 4;
            let depth = hd & 15;
            let italic = it >> 2;
            if usize::from(width) >= nw
                || usize::from(height) >= nh
                || usize::from(depth) >= nd
                || usize::from(italic) >= ni
            {
                return Err(format!(
                    "TFM character {code} references an absent metric entry"
                ));
            }
            let tag = match it & 3 {
                0 => TfmGlyphTag::None,
                1 if usize::from(remainder) < nl => TfmGlyphTag::LigKern {
                    start: u16::from(remainder),
                },
                2 if usize::from(remainder) >= bc && usize::from(remainder) <= ec => {
                    TfmGlyphTag::NextLarger { code: remainder }
                }
                3 if usize::from(remainder) < ne => TfmGlyphTag::Extensible { recipe: remainder },
                _ => {
                    return Err(format!(
                        "TFM character {code} has an out-of-range tag target"
                    ));
                }
            };
            chars.push(CharInfo {
                width,
                height,
                depth,
                italic,
                tag,
            });
        }
        // A size chain can contain at most 256 different character codes.
        // Validate even absent character slots, as TeX does when loading fonts.
        for code in bc..=ec {
            let mut current = code;
            for hops in 0..=char_count {
                match chars[current - bc].tag {
                    TfmGlyphTag::NextLarger { code: next } => {
                        if hops == char_count {
                            return Err("TFM next-larger character chain contains a cycle".into());
                        }
                        current = usize::from(next);
                    }
                    _ => break,
                }
            }
        }
        let width = reader.dimensions(nw, "width")?;
        let height = reader.dimensions(nh, "height")?;
        let depth = reader.dimensions(nd, "depth")?;
        let italic = reader.dimensions(ni, "italic correction")?;
        let exists = |code: u8| {
            let code = usize::from(code);
            code >= bc && code <= ec && chars[code - bc].width != 0
        };
        let mut lig_kern = Vec::with_capacity(nl);
        let mut boundary_char = None;
        let mut boundary_program = None;
        for index in 0..nl {
            let [skip, next_char, op, remainder] = reader.word()?;
            let step = TfmLigKernStep {
                skip,
                next_char,
                op,
                remainder,
            };
            if skip > 128 {
                let target = u16::from(op) * 256 + u16::from(remainder);
                if usize::from(target) >= nl {
                    return Err(format!(
                        "TFM ligature instruction {index} restarts outside its table"
                    ));
                }
                if skip == 255 {
                    if index == 0 {
                        boundary_char = Some(next_char);
                    }
                    if index + 1 == nl {
                        boundary_program = Some(target);
                    }
                }
            } else {
                if boundary_char != Some(next_char) && !exists(next_char) {
                    return Err(format!(
                        "TFM ligature instruction {index} compares an absent character"
                    ));
                }
                if op < 128 {
                    if !exists(remainder) {
                        return Err(format!(
                            "TFM ligature instruction {index} creates an absent character"
                        ));
                    }
                } else if usize::from(op - 128) * 256 + usize::from(remainder) >= nk {
                    return Err(format!(
                        "TFM ligature instruction {index} references an absent kern"
                    ));
                }
                if skip < 128 && index + usize::from(skip) + 1 >= nl {
                    return Err(format!(
                        "TFM ligature instruction {index} skips outside its table"
                    ));
                }
            }
            lig_kern.push(step);
        }
        let kern = reader.dimensions(nk, "kern")?;
        let mut extensible = Vec::with_capacity(ne);
        for index in 0..ne {
            let [top, middle, bottom, repeat] = reader.word()?;
            if [top, middle, bottom]
                .into_iter()
                .any(|code| code != 0 && !exists(code))
                || !exists(repeat)
            {
                return Err(format!(
                    "TFM extensible recipe {index} references an absent character"
                ));
            }
            extensible.push(TfmExtensibleRecipe {
                top: (top != 0).then_some(top),
                middle: (middle != 0).then_some(middle),
                bottom: (bottom != 0).then_some(bottom),
                repeat,
            });
        }
        let mut parameters = Vec::with_capacity(np);
        if np != 0 {
            parameters.push(i32::from_be_bytes(reader.word()?));
            parameters.extend(reader.dimensions(np - 1, "font parameter")?);
        }
        Ok(Self {
            data: Rc::new(TfmData {
                header,
                first: bc as u16,
                chars,
                width,
                height,
                depth,
                italic,
                lig_kern,
                kern,
                extensible,
                parameters,
                boundary_char,
                boundary_program,
            }),
        })
    }

    pub fn checksum(&self) -> u32 {
        self.data.header[0]
    }

    /// The design size converted to SP, discarding its four low fractional bits.
    pub fn design_size_sp(&self) -> i64 {
        i64::from(self.data.header[1] >> 4)
    }

    pub fn header_words(&self) -> &[u32] {
        &self.data.header
    }

    /// Inclusive character-code range, or None for an empty font.
    pub fn character_range(&self) -> Option<(u8, u8)> {
        if self.data.chars.is_empty() {
            None
        } else {
            Some((
                self.data.first as u8,
                (usize::from(self.data.first) + self.data.chars.len() - 1) as u8,
            ))
        }
    }

    fn slot(&self, code: u8) -> Option<CharInfo> {
        let index = u16::from(code).checked_sub(self.data.first)?;
        self.data.chars.get(usize::from(index)).copied()
    }

    fn info(&self, code: u8) -> Option<CharInfo> {
        let info = self.slot(code)?;
        (info.width != 0).then_some(info)
    }

    pub fn glyph(&self, code: u8) -> Option<TfmGlyph> {
        let info = self.info(code)?;
        Some(TfmGlyph {
            width_fix: self.data.width[usize::from(info.width)],
            height_fix: self.data.height[usize::from(info.height)],
            depth_fix: self.data.depth[usize::from(info.depth)],
            italic_fix: self.data.italic[usize::from(info.italic)],
            tag: info.tag,
        })
    }

    /// Original, unpadded fix_words. Index zero is the dimensionless slant.
    pub fn parameters_fix(&self) -> &[i32] {
        &self.data.parameters
    }

    pub fn kerns_fix(&self) -> &[i32] {
        &self.data.kern
    }

    pub fn kern_fix(&self, index: usize) -> Option<i32> {
        self.data.kern.get(index).copied()
    }

    pub fn lig_kern(&self) -> &[TfmLigKernStep] {
        &self.data.lig_kern
    }

    pub fn extensible_recipes(&self) -> &[TfmExtensibleRecipe] {
        &self.data.extensible
    }

    pub fn boundary_char(&self) -> Option<u8> {
        self.data.boundary_char
    }

    pub fn boundary_program(&self) -> Option<u16> {
        self.data.boundary_program
    }

    /// Character program entry after its optional initial restart. Restart
    /// instructions later in the program halt; they are not followed again.
    pub fn lig_kern_start(&self, code: u8) -> Option<u16> {
        let TfmGlyphTag::LigKern { start } = self.info(code)?.tag else {
            return None;
        };
        if let TfmLigKernOperation::Restart { target } =
            self.data.lig_kern[usize::from(start)].operation()
        {
            Some(target)
        } else {
            Some(start)
        }
    }

    pub(crate) fn zero_metrics_at_size(&self, size_sp: i64) -> bool {
        self.scaled_zero_metrics(&Scale::new(size_sp))
    }

    fn scaled_zero_metrics(&self, scale: &Scale) -> bool {
        [
            self.data.width[0],
            self.data.height[0],
            self.data.depth[0],
            self.data.italic[0],
        ]
        .into_iter()
        .all(|value| scale.apply(value) == 0)
    }

    /// Construct a font instance at 1..2^27-1 SP, matching TeX's font-size bound.
    /// Width/height/depth/italic zero entries are checked after conversion, as in
    /// TeX: tiny nonzero fix_words can legitimately truncate to zero at a size.
    pub fn scaled(&self, size_sp: i64) -> Result<ScaledTfm, String> {
        if !(1..=MAX_FONT_SIZE).contains(&size_sp) {
            return Err("TFM font size must be positive and below 2048 points".into());
        }
        let scale = Scale::new(size_sp);
        if !self.scaled_zero_metrics(&scale) {
            return Err("TFM zero metric entry is nonzero at the requested size".into());
        }
        let table = |values: &[i32]| values.iter().map(|value| scale.apply(*value)).collect();
        let width: Vec<i64> = table(&self.data.width);
        let height: Vec<i64> = table(&self.data.height);
        let depth: Vec<i64> = table(&self.data.depth);
        let italic: Vec<i64> = table(&self.data.italic);
        let kern = table(&self.data.kern);
        let mut parameters = vec![0; self.data.parameters.len().max(7)];
        for (index, value) in self.data.parameters.iter().copied().enumerate() {
            parameters[index] = if index == 0 {
                i64::from(value >> 4)
            } else {
                scale.apply(value)
            };
        }
        Ok(ScaledTfm {
            tfm: self.clone(),
            size_sp,
            width,
            height,
            depth,
            italic,
            kern,
            parameters,
        })
    }
}

/// Portable byte-by-byte conversion from TeX: The Program, section 571.
/// Reducing sizes >=2^23 SP before multiplication is deliberate: multiplying
/// the original size by a fix_word in i64 would not reproduce TeX's result.
struct Scale {
    size: i64,
    alpha: i64,
    beta: i64,
}

impl Scale {
    fn new(mut size: i64) -> Self {
        let mut factor = 16;
        while size >= 1 << 23 {
            size /= 2;
            factor *= 2;
        }
        Self {
            size,
            alpha: factor * size,
            beta: 256 / factor,
        }
    }

    fn apply(&self, value: i32) -> i64 {
        let [a, b, c, d] = value.to_be_bytes();
        let magnitude = (((i64::from(d) * self.size / 256 + i64::from(c) * self.size) / 256)
            + i64::from(b) * self.size)
            / self.beta;
        if a == 255 {
            magnitude - self.alpha
        } else {
            magnitude
        }
    }
}

impl ScaledTfm {
    pub fn tfm(&self) -> &Tfm {
        &self.tfm
    }

    pub fn size_sp(&self) -> i64 {
        self.size_sp
    }

    pub fn glyph(&self, code: u8) -> Option<ScaledTfmGlyph> {
        let info = self.tfm.info(code)?;
        Some(ScaledTfmGlyph {
            width_sp: self.width[usize::from(info.width)],
            height_sp: self.height[usize::from(info.height)],
            depth_sp: self.depth[usize::from(info.depth)],
            italic_sp: self.italic[usize::from(info.italic)],
            tag: info.tag,
        })
    }

    pub(crate) fn has_glyph(&self, code: u8) -> bool {
        self.tfm.info(code).is_some()
    }

    pub(crate) fn lig_kern_start_tag(&self, code: u8) -> Option<u16> {
        match self.tfm.info(code)?.tag {
            TfmGlyphTag::LigKern { start } => Some(start),
            _ => None,
        }
    }

    /// e-TeX's fontchar dimensions inspect any in-range character-info slot,
    /// including a missing character (width index zero). The other indices in
    /// that slot can still refer to nonzero height, depth or italic entries.
    /// Glyph existence and rendering continue to use `glyph` instead.
    pub(crate) fn character_dimensions(&self, code: u8) -> Option<[i64; 4]> {
        let info = self.tfm.slot(code)?;
        Some([
            self.width[usize::from(info.width)],
            self.height[usize::from(info.height)],
            self.depth[usize::from(info.depth)],
            self.italic[usize::from(info.italic)],
        ])
    }

    /// One-based \fontdimen index. The first seven entries always exist; the
    /// first entry is dimensionless 16.16 slant, not a size-scaled distance.
    pub fn fontdimen(&self, index: usize) -> Option<i64> {
        self.parameters.get(index.checked_sub(1)?).copied()
    }

    pub fn parameters(&self) -> &[i64] {
        &self.parameters
    }

    pub fn kerns(&self) -> &[i64] {
        &self.kern
    }

    pub fn kern_sp(&self, index: usize) -> Option<i64> {
        self.kern.get(index).copied()
    }

    /// Find one matching instruction without executing the ligature machine.
    /// `left=None` selects the left-boundary program. `right=None` selects the
    /// right-boundary character, if defined. A real right character equal to a
    /// non-existent boundary code is not a valid glyph and yields no action.
    pub fn pair_instruction(&self, left: Option<u8>, right: Option<u8>) -> Option<TfmLigKernStep> {
        let mut index = match left {
            Some(code) => usize::from(self.tfm.lig_kern_start(code)?),
            None => usize::from(self.tfm.boundary_program()?),
        };
        let right = match right {
            Some(code) if self.glyph(code).is_some() => code,
            Some(_) => return None,
            None => self.tfm.boundary_char()?,
        };
        let steps = self.tfm.lig_kern();
        loop {
            let step = steps[index];
            if step.skip <= 128 && step.next_char == right {
                return Some(step);
            }
            index = step.next_step(index)?;
        }
    }
}
