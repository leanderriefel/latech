use std::{fmt, io::BufRead, rc::Rc};

mod exif;
#[cfg(test)]
mod tests;

pub(crate) const SIGNATURE: &[u8; 2] = b"\xff\xd8";
const MAX_SIDE: u16 = 16_384;
const MAX_PIXELS: u32 = 8_388_608;
const UNSCANNED: u8 = u8::MAX;

/// A JPEG with validated frame and scan structure and its original compressed bytes.
#[derive(Debug)]
pub struct JpegImage {
    bytes: Rc<[u8]>,
    dimensions: [u16; 2],
    color: JpegColor,
    pub(crate) density: Option<[i64; 2]>,
}

impl JpegImage {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn dimensions(&self) -> [u32; 2] {
        self.dimensions.map(u32::from)
    }

    pub fn color(&self) -> JpegColor {
        self.color
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegColor {
    Gray,
    Rgb,
    Cmyk,
}

impl JpegColor {
    fn channels(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }
}

#[derive(Debug)]
pub(crate) enum JpegError {
    Invalid(&'static str),
    Unsupported(&'static str),
    Limit(&'static str),
}

impl fmt::Display for JpegError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, reason) = match *self {
            Self::Invalid(reason) => ("invalid JPEG", reason),
            Self::Unsupported(reason) => ("unsupported JPEG", reason),
            Self::Limit(reason) => ("JPEG limit", reason),
        };
        write!(formatter, "{kind} ({reason})")
    }
}

pub(crate) fn inspect(bytes: Rc<[u8]>) -> Result<JpegImage, JpegError> {
    let mut remaining = bytes
        .strip_prefix(SIGNATURE)
        .ok_or(JpegError::Invalid("signature"))?;
    let mut frame = None::<Frame>;
    let mut tables = Tables::default();
    let mut leading_marker = true;
    let mut density = None;
    let mut adobe = None;
    let mut restarts = false;
    loop {
        let (marker, after_marker) = read_marker(remaining)?;
        match marker {
            0xd9 => break,
            0 | 1 | 0xd0..=0xd8 => {
                return Err(JpegError::Invalid("unexpected standalone marker"));
            }
            _ => {}
        }
        let (segment, next) = read_segment(after_marker)?;
        remaining = next;
        match marker {
            0xc0..=0xc2 => {
                if frame.is_some() {
                    return Err(JpegError::Unsupported("multiple frames"));
                }
                frame = Some(Frame::parse(marker, segment)?);
            }
            0xc4 => tables.read_huffman(segment)?,
            0xdb => tables.read_quantization(segment)?,
            0xdd => {
                let interval = <[u8; 2]>::try_from(segment)
                    .map_err(|_| JpegError::Invalid("restart interval length"))?;
                restarts = u16::from_be_bytes(interval) != 0;
            }
            0xda => {
                let frame = frame
                    .as_mut()
                    .ok_or(JpegError::Invalid("scan before frame header"))?;
                frame.read_scan(segment, &tables)?;
                remaining = scan_end(remaining, restarts)?;
            }
            // pdfTeX reads physical density only from the APP marker immediately after SOI.
            0xe0 if leading_marker && segment.starts_with(b"JFIF\0") => {
                density = jfif_density(segment)?;
            }
            0xe1 if leading_marker && segment.starts_with(b"Exif\0\0") => {
                density = Some(exif::density(&segment[6..])?);
            }
            0xe2 if segment.starts_with(b"ICC_PROFILE\0") => {
                return Err(JpegError::Unsupported("embedded ICC color profile"));
            }
            0xee if segment.starts_with(b"Adobe") => {
                let transform = *segment
                    .get(11)
                    .ok_or(JpegError::Invalid("truncated Adobe color metadata"))?;
                if adobe
                    .replace(transform)
                    .is_some_and(|prior| prior != transform)
                {
                    return Err(JpegError::Invalid("conflicting Adobe color transforms"));
                }
            }
            0xe0..=0xef | 0xfe => {}
            0xc0..=0xcf | 0xdc | 0xde..=0xdf | 0xf0..=0xfd => {
                return Err(JpegError::Unsupported("compression or frame extension"));
            }
            _ => return Err(JpegError::Invalid("reserved marker")),
        }
        leading_marker = false;
    }

    let frame = frame.ok_or(JpegError::Invalid("missing frame header"))?;
    if frame.levels[..frame.color.channels()]
        .iter()
        .any(|levels| levels[0] == UNSCANNED)
    {
        return Err(JpegError::Invalid(
            "missing image scan for a frame component",
        ));
    }
    if let Some(transform) = adobe
        && !matches!(
            (frame.color, transform),
            (_, 0) | (JpegColor::Rgb, 1) | (JpegColor::Cmyk, 2)
        )
    {
        return Err(JpegError::Unsupported("Adobe color transform"));
    }
    Ok(JpegImage {
        bytes,
        dimensions: frame.dimensions,
        color: frame.color,
        density,
    })
}

fn read_marker(bytes: &[u8]) -> Result<(u8, &[u8]), JpegError> {
    let mut bytes = bytes
        .strip_prefix(&[0xff])
        .ok_or(JpegError::Invalid("expected a marker or end of image"))?;
    while let Some(rest) = bytes.strip_prefix(&[0xff]) {
        bytes = rest;
    }
    bytes
        .split_first()
        .map(|(marker, rest)| (*marker, rest))
        .ok_or(JpegError::Invalid("truncated marker"))
}

fn read_segment(bytes: &[u8]) -> Result<(&[u8], &[u8]), JpegError> {
    let (length, rest) = bytes
        .split_first_chunk::<2>()
        .ok_or(JpegError::Invalid("truncated segment length"))?;
    let length = usize::from(u16::from_be_bytes(*length))
        .checked_sub(2)
        .ok_or(JpegError::Invalid("segment length below two bytes"))?;
    rest.split_at_checked(length)
        .ok_or(JpegError::Invalid("truncated segment"))
}

fn scan_end(mut bytes: &[u8], restarts: bool) -> Result<&[u8], JpegError> {
    let mut next_restart = 0xd0;
    let mut has_data = false;
    loop {
        let mut tail = bytes;
        let consumed = tail.skip_until(0xff).expect("reading a slice cannot fail");
        if consumed == 0 || bytes[consumed - 1] != 0xff {
            return Err(JpegError::Invalid("unterminated scan"));
        }
        let offset = consumed - 1;
        let marker_start = &bytes[offset..];
        let (marker, next) = read_marker(marker_start)?;
        has_data |= offset != 0;
        match marker {
            0 if marker_start.get(1) == Some(&0) => has_data = true,
            0 => return Err(JpegError::Invalid("invalid stuffed scan byte")),
            0xd0..=0xd7 if restarts && has_data && marker == next_restart => {
                next_restart = 0xd0 + (marker + 1) % 8;
                has_data = false;
            }
            0xd0..=0xd7 => return Err(JpegError::Invalid("unexpected restart marker")),
            _ if has_data => return Ok(marker_start),
            _ => return Err(JpegError::Invalid("scan contains no entropy bytes")),
        }
        bytes = next;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quantization {
    EightBit,
    SixteenBit,
}

#[derive(Default)]
struct Tables {
    quantization: [Option<Quantization>; 4],
    huffman: [[bool; 4]; 2],
}

impl Tables {
    fn read_quantization(&mut self, mut bytes: &[u8]) -> Result<(), JpegError> {
        if bytes.is_empty() {
            return Err(JpegError::Invalid("empty quantization segment"));
        }
        while let Some((&header, bytes_after_header)) = bytes.split_first() {
            let slot = self
                .quantization
                .get_mut(usize::from(header & 15))
                .ok_or(JpegError::Invalid("quantization table number"))?;
            let (precision, table_bytes) = match header >> 4 {
                0 => (Quantization::EightBit, 64),
                1 => (Quantization::SixteenBit, 128),
                _ => return Err(JpegError::Invalid("quantization precision")),
            };
            let (values, rest) = bytes_after_header
                .split_at_checked(table_bytes)
                .ok_or(JpegError::Invalid("truncated quantization table"))?;
            let has_zero = match precision {
                Quantization::EightBit => values.contains(&0),
                Quantization::SixteenBit => values.chunks_exact(2).any(|value| value == [0, 0]),
            };
            if has_zero {
                return Err(JpegError::Invalid("zero quantization value"));
            }
            *slot = Some(precision);
            bytes = rest;
        }
        Ok(())
    }

    fn read_huffman(&mut self, mut bytes: &[u8]) -> Result<(), JpegError> {
        if bytes.is_empty() {
            return Err(JpegError::Invalid("empty Huffman segment"));
        }
        while !bytes.is_empty() {
            let (header, rest) = bytes
                .split_first_chunk::<17>()
                .ok_or(JpegError::Invalid("truncated Huffman table"))?;
            let class = usize::from(header[0] >> 4);
            let slot = self
                .huffman
                .get_mut(class)
                .and_then(|tables| tables.get_mut(usize::from(header[0] & 15)))
                .ok_or(JpegError::Invalid("Huffman table selector"))?;
            let mut available = 1u32;
            let mut symbols = 0usize;
            for &count in &header[1..] {
                available = (available * 2)
                    .checked_sub(u32::from(count))
                    .filter(|&remaining| remaining != 0)
                    .ok_or(JpegError::Invalid("invalid Huffman code lengths"))?;
                symbols += usize::from(count);
            }
            if !(1..=256).contains(&symbols) {
                return Err(JpegError::Invalid("Huffman symbol count"));
            }
            let (symbols, next) = rest
                .split_at_checked(symbols)
                .ok_or(JpegError::Invalid("truncated Huffman symbols"))?;
            if class == 0 && symbols.iter().any(|&value| value > 11)
                || class == 1 && symbols.iter().any(|&value| value & 15 > 10)
            {
                return Err(JpegError::Invalid(
                    "Huffman symbol exceeds 8-bit DCT limits",
                ));
            }
            *slot = true;
            bytes = next;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coding {
    Baseline,
    Sequential,
    Progressive,
}

#[derive(Clone, Copy, Default)]
struct Component {
    id: u8,
    blocks: u8,
    quantization: usize,
}

struct Frame {
    dimensions: [u16; 2],
    color: JpegColor,
    coding: Coding,
    components: [Component; 4],
    levels: [[u8; 64]; 4],
}

impl Frame {
    fn parse(marker: u8, bytes: &[u8]) -> Result<Self, JpegError> {
        let (header, descriptors) = bytes
            .split_first_chunk::<6>()
            .ok_or(JpegError::Invalid("truncated frame header"))?;
        let [precision, h1, h2, w1, w2, count] = *header;
        if precision != 8 {
            return Err(JpegError::Unsupported("sample precision must be 8 bits"));
        }
        let color = match count {
            1 => JpegColor::Gray,
            3 => JpegColor::Rgb,
            4 => JpegColor::Cmyk,
            _ => return Err(JpegError::Unsupported("component count must be 1, 3 or 4")),
        };
        let coding = match marker {
            0xc0 => Coding::Baseline,
            0xc1 => Coding::Sequential,
            0xc2 => Coding::Progressive,
            _ => unreachable!("only supported frame markers are parsed"),
        };
        let width = u16::from_be_bytes([w1, w2]);
        let height = u16::from_be_bytes([h1, h2]);
        if width == 0 {
            return Err(JpegError::Invalid("zero image width"));
        }
        if height == 0 {
            return Err(JpegError::Unsupported("deferred image height (DNL)"));
        }
        if width > MAX_SIDE
            || height > MAX_SIDE
            || u32::from(width) * u32::from(height) > MAX_PIXELS
        {
            return Err(JpegError::Limit(
                "dimensions exceed 16,384 pixels per side or 8,388,608 total",
            ));
        }
        if descriptors.len() != 3 * color.channels() {
            return Err(JpegError::Invalid("frame component descriptor length"));
        }

        let mut components = [Component::default(); 4];
        let mut seen = [false; 256];
        for (component, &[id, factors, table]) in
            components.iter_mut().zip(descriptors.as_chunks::<3>().0)
        {
            let h = factors >> 4;
            let v = factors & 15;
            if seen[usize::from(id)] || !(1..=4).contains(&h) || !(1..=4).contains(&v) || table > 3
            {
                return Err(JpegError::Invalid("frame component descriptor"));
            }
            seen[usize::from(id)] = true;
            *component = Component {
                id,
                blocks: h * v,
                quantization: usize::from(table),
            };
        }
        Ok(Self {
            dimensions: [width, height],
            color,
            coding,
            components,
            levels: [[UNSCANNED; 64]; 4],
        })
    }

    fn read_scan(&mut self, bytes: &[u8], tables: &Tables) -> Result<(), JpegError> {
        let (&count, rest) = bytes
            .split_first()
            .ok_or(JpegError::Invalid("missing scan header"))?;
        let count = usize::from(count);
        if count == 0 || count > self.color.channels() || rest.len() != 2 * count + 3 {
            return Err(JpegError::Invalid("scan component descriptor length"));
        }
        let (selectors, parameters) = rest.split_at(2 * count);
        let first = usize::from(parameters[0]);
        let last = usize::from(parameters[1]);
        let high = parameters[2] >> 4;
        let low = parameters[2] & 15;
        let progressive = self.coding == Coding::Progressive;
        if progressive {
            if first > last
                || last > 63
                || (first == 0 && last != 0)
                || (first != 0 && count != 1)
                || low > 13
                || high > 13
                || (high != 0 && high != low + 1)
            {
                return Err(JpegError::Invalid("progressive scan parameters"));
            }
        } else if (first, last, high, low) != (0, 63, 0, 0) {
            return Err(JpegError::Invalid("sequential scan parameters"));
        }

        let mut seen = 0u8;
        let mut interleaved_blocks = 0;
        for &[id, selector] in selectors.as_chunks::<2>().0 {
            let index = self.components[..self.color.channels()]
                .iter()
                .position(|component| component.id == id)
                .ok_or(JpegError::Invalid("scan component absent from frame"))?;
            if seen & (1 << index) != 0 {
                return Err(JpegError::Invalid("duplicate scan component"));
            }
            seen |= 1 << index;
            let component = self.components[index];
            interleaved_blocks += component.blocks;
            let quantization = tables.quantization[component.quantization]
                .ok_or(JpegError::Invalid("scan without quantization table"))?;
            let dc = usize::from(selector >> 4);
            let ac = usize::from(selector & 15);
            let table_limit = if self.coding == Coding::Baseline {
                2
            } else {
                4
            };
            if dc >= table_limit || ac >= table_limit {
                return Err(JpegError::Invalid("scan Huffman table selector"));
            }
            if self.coding == Coding::Baseline && quantization == Quantization::SixteenBit {
                return Err(JpegError::Invalid("16-bit baseline quantization table"));
            }
            if (!progressive || first == 0 && high == 0) && !tables.huffman[0][dc]
                || (!progressive || first != 0) && !tables.huffman[1][ac]
            {
                return Err(JpegError::Invalid("scan without Huffman table"));
            }

            let levels = &mut self.levels[index];
            let expected = if high == 0 { UNSCANNED } else { high };
            if first != 0 && levels[0] == UNSCANNED
                || levels[first..=last].iter().any(|&level| level != expected)
            {
                return Err(JpegError::Invalid(
                    "scan repeats or skips a coefficient pass",
                ));
            }
            levels[first..=last].fill(low);
        }
        if count > 1 && interleaved_blocks > 10 {
            return Err(JpegError::Invalid(
                "interleaved scan exceeds ten blocks per MCU",
            ));
        }
        Ok(())
    }
}

fn jfif_density(bytes: &[u8]) -> Result<Option<[i64; 2]>, JpegError> {
    let &[
        _,
        _,
        _,
        _,
        _,
        major,
        _,
        units,
        x1,
        x2,
        y1,
        y2,
        thumb_x,
        thumb_y,
        ref thumbnail @ ..,
    ] = bytes
    else {
        return Err(JpegError::Invalid("truncated JFIF metadata"));
    };
    if major != 1 {
        return Err(JpegError::Unsupported("JFIF version"));
    }
    if thumbnail.len() != 3 * usize::from(thumb_x) * usize::from(thumb_y) {
        return Err(JpegError::Invalid("JFIF thumbnail length"));
    }
    let mut x = i64::from(u16::from_be_bytes([x1, x2]));
    let mut y = i64::from(u16::from_be_bytes([y1, y2]));
    match units {
        0 => return Ok(None),
        1 => {}
        2 => {
            x = centimeters_to_dpi(x);
            y = centimeters_to_dpi(y);
        }
        _ => return Err(JpegError::Unsupported("JFIF density unit")),
    }
    if x == 0 {
        x = y;
    }
    if y == 0 {
        y = x;
    }
    Ok(Some([x, y]))
}

fn centimeters_to_dpi(density: i64) -> i64 {
    density * 254 / 100
}
