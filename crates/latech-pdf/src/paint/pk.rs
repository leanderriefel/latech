//! PK packed raster fonts. Each mask row starts on a byte boundary for PDF.

use std::collections::BTreeMap;

const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_MASK_BYTES: usize = 16 * 1024 * 1024;
const MAX_GLYPHS: usize = 65_536;
const MAX_DIMENSION: usize = 65_535;

pub(crate) struct PkFont {
    pub checksum: u32,
    pub design_size_sp: i64,
    /// Pixels per TeX point in 16.16 fixed point.
    pub hppp: u32,
    pub vppp: u32,
    pub glyphs: BTreeMap<u32, PkGlyph>,
}

pub(crate) struct PkGlyph {
    pub tfm_width_fix: i32,
    pub width: usize,
    pub height: usize,
    /// The top left pixel is at (-x_offset, y_offset) relative to the baseline.
    pub x_offset: i32,
    pub y_offset: i32,
    /// Top row first, high bit first. Set bits paint ink. Row padding is zero.
    pub bitmap: Vec<u8>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let (data, rest) = self.0.split_at_checked(len).ok_or("truncated PK data")?;
        self.0 = rest;
        Ok(data)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn unsigned(&mut self, len: usize) -> Result<u32, String> {
        Ok(self
            .take(len)?
            .iter()
            .fold(0, |v, &b| (v << 8) | u32::from(b)))
    }

    fn signed(&mut self, len: usize) -> Result<i32, String> {
        let shift = (4 - len) * 8;
        Ok(((self.unsigned(len)? as i32) << shift) >> shift)
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<PkFont, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err("PK file exceeds 16 MiB".into());
    }
    let mut input = Reader(bytes);
    if input.take(2)? != [247, 89] {
        return Err("invalid PK preamble".into());
    }
    let comment = input.byte()?;
    input.take(usize::from(comment))?;
    let design = input.signed(4)?;
    let checksum = input.unsigned(4)?;
    let hppp = input.unsigned(4)?;
    let vppp = input.unsigned(4)?;
    if design < 1 << 20 || hppp as i32 <= 0 || vppp as i32 <= 0 {
        return Err("invalid PK design size or resolution".into());
    }

    let mut glyphs = BTreeMap::new();
    let mut remaining = MAX_MASK_BYTES;
    loop {
        let flag = input.byte()?;
        match flag {
            0..=239 => {
                if glyphs.len() >= MAX_GLYPHS {
                    return Err("PK glyph count limit exceeded".into());
                }
                // Packet length excludes the character code in all three forms.
                let (len, code, field) = match flag & 7 {
                    7 => (input.unsigned(4)?, input.unsigned(4)?, 4),
                    4..=6 => (
                        (u32::from(flag & 3) << 16) | input.unsigned(2)?,
                        u32::from(input.byte()?),
                        2,
                    ),
                    _ => (
                        (u32::from(flag & 3) << 8) | input.unsigned(1)?,
                        u32::from(input.byte()?),
                        1,
                    ),
                };
                let packet = Reader(input.take(len as usize)?);
                let glyph = decode_glyph(packet, flag, field, &mut remaining)
                    .map_err(|e| format!("PK character {code}: {e}"))?;
                if glyphs.insert(code, glyph).is_some() {
                    return Err(format!("duplicate PK character {code}"));
                }
            }
            240..=243 => {
                let len = input.unsigned(usize::from(flag - 239))?;
                input.take(len as usize)?;
            }
            244 => {
                input.take(4)?;
            }
            245 => break,
            246 => (),
            _ => return Err(format!("invalid PK command {flag}")),
        }
    }
    if input.0.iter().any(|&b| b != 246) {
        return Err("invalid PK postamble".into());
    }
    Ok(PkFont {
        checksum,
        design_size_sp: i64::from(design >> 4),
        hppp,
        vppp,
        glyphs,
    })
}

fn decode_glyph(
    mut packet: Reader<'_>,
    flag: u8,
    field: usize,
    remaining: &mut usize,
) -> Result<PkGlyph, String> {
    let tfm_width_fix = if field == 4 {
        packet.signed(4)?
    } else {
        packet.unsigned(3)? as i32
    };
    // Horizontal positioning uses TFM advances, so skip the device dx.
    packet.take(field)?;
    if field == 4 && packet.signed(4)? != 0 {
        return Err("vertical PK escapement is unsupported".into());
    }
    let width = packet.unsigned(field)? as usize;
    let height = packet.unsigned(field)? as usize;
    let x_offset = packet.signed(field)?;
    let y_offset = packet.signed(field)?;
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err("bitmap dimension exceeds 65535 pixels".into());
    }
    let stride = width.div_ceil(8);
    let len = stride * height;
    *remaining = remaining.checked_sub(len).ok_or("PK masks exceed 16 MiB")?;
    let mut bitmap = vec![0; len];
    if len == 0 || flag >> 4 == 14 {
        // Uncompressed PK bits continue across rows without byte alignment.
        if packet.0.len() != (width * height).div_ceil(8) {
            return Err("incorrect raster length".into());
        }
        for i in 0..width * height {
            if packet.0[i / 8] & (0x80 >> (i % 8)) != 0 {
                let x = i % width;
                bitmap[(i / width) * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    } else {
        let mut runs = Runs {
            data: packet.0,
            pos: 0,
            dyn_f: usize::from(flag >> 4),
        };
        runs.unpack(&mut bitmap, width, height, flag & 8 != 0)?;
    }
    Ok(PkGlyph {
        tfm_width_fix,
        width,
        height,
        x_offset,
        y_offset,
        bitmap,
    })
}

struct Runs<'a> {
    data: &'a [u8],
    pos: usize,
    dyn_f: usize,
}

impl Runs<'_> {
    fn nibble(&mut self) -> Result<usize, String> {
        let &byte = self
            .data
            .get(self.pos / 2)
            .ok_or("truncated packed raster")?;
        self.pos += 1;
        Ok(usize::from(if self.pos % 2 == 1 {
            byte >> 4
        } else {
            byte & 15
        }))
    }

    fn count(&mut self, first: usize) -> Result<usize, String> {
        let d = self.dyn_f;
        if first == 0 {
            // Each leading zero adds a hex digit after the first nonzero digit.
            let mut digits = 1;
            let mut n = self.nibble()?;
            while n == 0 {
                digits += 1;
                n = self.nibble()?;
            }
            for _ in 0..digits {
                let digit = self.nibble()?;
                n = n.checked_mul(16).ok_or("packed count overflow")? + digit;
            }
            (n - 15)
                .checked_add((13 - d) * 16 + d)
                .ok_or_else(|| "packed count overflow".into())
        } else if first <= d {
            Ok(first)
        } else if first <= 13 {
            Ok((first - d - 1) * 16 + self.nibble()? + d + 1)
        } else {
            Err("nested row repeat".into())
        }
    }

    fn unpack(
        &mut self,
        bitmap: &mut [u8],
        width: usize,
        height: usize,
        mut ink: bool,
    ) -> Result<(), String> {
        let stride = width.div_ceil(8);
        let (mut x, mut y, mut repeat) = (0, 0, 0);
        while y < height {
            let mut first = self.nibble()?;
            if first >= 14 {
                if repeat != 0 {
                    return Err("multiple repeats in one row".into());
                }
                repeat = if first == 15 {
                    1
                } else {
                    let prefix = self.nibble()?;
                    self.count(prefix)?
                };
                if repeat >= height - y {
                    return Err("row repeat exceeds bitmap height".into());
                }
                first = self.nibble()?;
            }
            let mut left = self.count(first)?;
            while left != 0 {
                if y == height {
                    return Err("run exceeds bitmap height".into());
                }
                let span = left.min(width - x);
                let row = y * stride;
                if ink {
                    for bit in x..x + span {
                        bitmap[row + bit / 8] |= 0x80 >> (bit % 8);
                    }
                }
                x += span;
                left -= span;
                if x == width {
                    // A repeat copies the complete row, even if the run continues.
                    for dst in 1..=repeat {
                        bitmap.copy_within(row..row + stride, row + dst * stride);
                    }
                    y += repeat + 1;
                    x = 0;
                    repeat = 0;
                }
            }
            ink = !ink;
        }
        if self.pos.div_ceil(2) != self.data.len() {
            return Err("extra bytes in packed raster".into());
        }
        Ok(())
    }
}
