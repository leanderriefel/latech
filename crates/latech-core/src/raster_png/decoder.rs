use std::{borrow::Cow, fmt, rc::Rc, sync::Arc};

use super::{SIGNATURE, chunk_crc, paeth};
use crate::deflate::{
    InflateError, InflateScratch, OutputSize, inflate_zlib, inflate_zlib_prefix, observe_zlib,
};

/// Maximum encoded size accepted by the native PNG decoder.
pub const MAX_PNG_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_ICC_BYTES: usize = 16 * 1024 * 1024;
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: usize = 8_388_608;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngImage {
    pub width: u32,
    pub height: u32,
    pub bits_per_component: u8,
    pub color: PngColor,
    /// Top-down rows without filter bytes. Sub-byte samples are packed MSB-first
    /// with zero row padding. Sixteen-bit samples are big-endian.
    pub samples: Vec<u8>,
    pub transparency: PngTransparency,
    /// The sRGB rendering intent as stored in the PNG, if explicitly declared.
    pub srgb_intent: Option<u8>,
    /// Original decompressed color profile, mutually exclusive with sRGB.
    pub icc_profile: Option<PngIccProfile>,
    pub pixel_dimensions: Option<PngPixelDimensions>,
}

/// ICC input profile with a checked header, color space and tag directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngIccProfile(Arc<[u8]>);

impl PngIccProfile {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_gray(&self) -> bool {
        &self.0[16..20] == b"GRAY"
    }

    pub fn rendering_intent(&self) -> u8 {
        self.0[67]
    }

    fn decode(data: &[u8], format: PixelFormat) -> Result<Self, PngError> {
        let end = data
            .iter()
            .take(80)
            .position(|&b| b == 0)
            .ok_or(PngError::Invalid("iCCP profile name"))?;
        let name = &data[..end];
        if name.is_empty()
            || name.starts_with(b" ")
            || name.ends_with(b" ")
            || name.windows(2).any(|pair| pair == b"  ")
            || !name.iter().all(|&b| matches!(b, 32..=126 | 161..=255))
        {
            return Err(PngError::Invalid("iCCP profile name"));
        }
        let compressed = data[end + 1..]
            .strip_prefix(&[0])
            .ok_or(PngError::Invalid("iCCP compression method"))?;
        let bytes = inflate_zlib(compressed, OutputSize::bounded(MAX_ICC_BYTES), false).map_err(
            |error| match error {
                InflateError::Overrun => PngError::Limit("ICC profile exceeds 16 MiB"),
                InflateError::Allocation => PngError::Limit("cannot allocate ICC profile"),
                _ => PngError::Invalid("iCCP zlib stream"),
            },
        )?;
        if bytes.len() < 132
            || big_endian_u32(&bytes[..4]) as usize != bytes.len()
            || &bytes[36..40] != b"acsp"
            || big_endian_u32(&bytes[64..68]) > 3
        {
            return Err(PngError::Invalid("ICC profile header"));
        }
        if !matches!(bytes[8], 2 | 4)
            || !matches!(&bytes[12..16], b"scnr" | b"mntr" | b"prtr" | b"spac")
            || !matches!(&bytes[20..24], b"XYZ " | b"Lab ")
        {
            return Err(PngError::Unsupported(
                "ICC version, class or connection space",
            ));
        }
        let gray = matches!(format, PixelFormat::Gray | PixelFormat::GrayAlpha);
        let space = if gray { b"GRAY" } else { b"RGB " };
        if &bytes[16..20] != space {
            return Err(PngError::Invalid("ICC color space does not match PNG"));
        }
        let count = big_endian_u32(&bytes[128..132]) as usize;
        if count == 0 || count > (bytes.len() - 132) / 12 {
            return Err(PngError::Invalid("ICC tag count"));
        }
        let start = 132 + count * 12;
        for tag in bytes[132..start].chunks_exact(12) {
            let offset = big_endian_u32(&tag[4..8]) as usize;
            let size = big_endian_u32(&tag[8..]) as usize;
            if offset < start
                || !offset.is_multiple_of(4)
                || size < 8
                || size > bytes.len().saturating_sub(offset)
            {
                return Err(PngError::Invalid("ICC tag offset or length"));
            }
        }
        Ok(Self(bytes.into()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PngColor {
    Gray,
    Rgb,
    Indexed {
        /// Consecutive 8-bit RGB triples, in index order.
        palette: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PngTransparency {
    Opaque,
    /// A native sample value per color channel identifies fully transparent pixels.
    ColorKey(Vec<u16>),
    Alpha {
        bits_per_component: u8,
        /// Straight alpha, in top-down order, big-endian at 16 bits.
        samples: Vec<u8>,
    },
}

/// Physical pixel density or aspect ratio from a pHYs chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PngPixelDimensions {
    pub x: u32,
    pub y: u32,
    /// The density is in pixels per meter when true. Otherwise only the ratio is known.
    pub meters: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngError {
    Invalid(&'static str),
    ChunkCrc([u8; 4]),
    UnsupportedChunk([u8; 4]),
    Unsupported(&'static str),
    Limit(&'static str),
}

impl fmt::Display for PngError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => write!(formatter, "invalid PNG ({reason})"),
            Self::ChunkCrc(kind) => write!(
                formatter,
                "PNG CRC mismatch in {}",
                std::str::from_utf8(kind).unwrap_or("chunk")
            ),
            Self::UnsupportedChunk(kind) => write!(
                formatter,
                "unsupported PNG chunk {}",
                std::str::from_utf8(kind).unwrap_or("type")
            ),
            Self::Unsupported(reason) => write!(formatter, "unsupported PNG ({reason})"),
            Self::Limit(reason) => write!(formatter, "PNG limit ({reason})"),
        }
    }
}

impl std::error::Error for PngError {}

/// Decode a static PNG at its native bit depth, including Adam7 images.
/// Images are limited to 16,384 pixels per side and 8,388,608 pixels total.
pub fn decode_png(input: &[u8]) -> Result<PngImage, PngError> {
    parse_container(input)?.decode()
}

/// Checked chunks of a static PNG. The image data is still compressed.
struct Container<'a> {
    header: Header,
    compressed: Cow<'a, [u8]>,
    /// Offset of the first IDAT chunk's contents.
    data_start: usize,
    palette: Option<&'a [u8]>,
    transparency: Option<&'a [u8]>,
    srgb_intent: Option<u8>,
    icc_profile: Option<PngIccProfile>,
    pixel_dimensions: Option<PngPixelDimensions>,
}

impl Container<'_> {
    fn decode(self) -> Result<PngImage, PngError> {
        let (filtered, _) = inflate_scanlines(&self.header, &self.compressed)?;
        drop(self.compressed);
        let samples = decode_scanlines(&self.header, filtered)?;
        let (color, samples, transparency) =
            prepare_samples(&self.header, samples, self.palette, self.transparency)?;
        Ok(PngImage {
            width: self.header.width as u32,
            height: self.header.height as u32,
            bits_per_component: self.header.depth,
            color,
            samples,
            transparency,
            srgb_intent: self.srgb_intent,
            icc_profile: self.icc_profile,
            pixel_dimensions: self.pixel_dimensions,
        })
    }
}

fn parse_container(input: &[u8]) -> Result<Container<'_>, PngError> {
    if input.len() > MAX_PNG_INPUT_BYTES {
        return Err(PngError::Limit("encoded image exceeds 64 MiB"));
    }
    let remaining = input
        .strip_prefix(SIGNATURE)
        .ok_or(PngError::Invalid("signature"))?;
    let mut chunks = Chunks { remaining };
    let (kind, data) = chunks.next()?;
    if &kind != b"IHDR" {
        return Err(PngError::Invalid("IHDR must be the first chunk"));
    }
    let header = Header::parse(data)?;
    let mut compressed = Cow::Borrowed(&[][..]);
    let mut data_start = 0;
    let mut phase = ImageData::Before;
    let mut palette = None;
    let mut transparency = None;
    let mut srgb_intent = None;
    let mut icc_profile = None;
    let mut pixel_dimensions = None;
    let mut gamma = false;
    let mut chromaticity = false;
    let mut significant_bits = false;

    loop {
        let (kind, data) = chunks.next()?;
        if &kind != b"IDAT" && phase == ImageData::Inside {
            phase = ImageData::After;
        }
        match &kind {
            b"IHDR" => return Err(PngError::Invalid("duplicate IHDR")),
            b"PLTE" => {
                if phase != ImageData::Before || palette.is_some() || transparency.is_some() {
                    return Err(PngError::Invalid("duplicate or misplaced PLTE"));
                }
                header.check_palette(data)?;
                palette = Some(data);
            }
            b"IDAT" => {
                if phase == ImageData::After {
                    return Err(PngError::Invalid("nonconsecutive IDAT chunks"));
                }
                if header.format == PixelFormat::Indexed && palette.is_none() {
                    return Err(PngError::Invalid("indexed image is missing PLTE"));
                }
                if phase == ImageData::Before {
                    data_start = data.as_ptr() as usize - input.as_ptr() as usize;
                }
                phase = ImageData::Inside;
                append_image_data(&mut compressed, data)?;
            }
            b"IEND" => {
                if phase == ImageData::Before || !data.is_empty() || !chunks.remaining.is_empty() {
                    return Err(PngError::Invalid("missing IDAT or invalid IEND"));
                }
                break;
            }
            b"tRNS" => {
                if phase != ImageData::Before || transparency.is_some() {
                    return Err(PngError::Invalid("duplicate or misplaced tRNS"));
                }
                header.check_transparency(data, palette)?;
                transparency = Some(data);
            }
            b"pHYs" => {
                if phase != ImageData::Before
                    || pixel_dimensions.is_some()
                    || data.len() != 9
                    || data[8] > 1
                {
                    return Err(PngError::Invalid("invalid or misplaced pHYs"));
                }
                pixel_dimensions = Some(PngPixelDimensions {
                    x: big_endian_u32(&data[..4]),
                    y: big_endian_u32(&data[4..8]),
                    meters: data[8] == 1,
                });
            }
            b"sRGB" | b"iCCP" | b"gAMA" | b"cHRM" | b"sBIT" => {
                if phase != ImageData::Before || palette.is_some() {
                    return Err(PngError::Invalid("color metadata follows PLTE or IDAT"));
                }
                match &kind {
                    b"iCCP" if srgb_intent.is_none() && icc_profile.is_none() => {
                        icc_profile = Some(PngIccProfile::decode(data, header.format)?);
                    }
                    b"sRGB"
                        if srgb_intent.is_none()
                            && icc_profile.is_none()
                            && data.len() == 1
                            && data[0] <= 3 =>
                    {
                        srgb_intent = Some(data[0]);
                    }
                    b"gAMA" if !gamma && data.len() == 4 && big_endian_u32(data) != 0 => {
                        gamma = true
                    }
                    b"cHRM" if !chromaticity && data.len() == 32 => chromaticity = true,
                    b"sBIT" if !significant_bits && header.valid_significant_bits(data) => {
                        significant_bits = true;
                    }
                    _ => return Err(PngError::Invalid("invalid or duplicate color metadata")),
                }
            }
            b"acTL" | b"fcTL" | b"fdAT" => return Err(PngError::Unsupported("APNG animation")),
            b"cICP" | b"mDCV" | b"cLLI" => return Err(PngError::UnsupportedChunk(kind)),
            _ if kind[0].is_ascii_uppercase() => return Err(PngError::UnsupportedChunk(kind)),
            _ => {}
        }
    }
    if srgb_intent.is_none() && icc_profile.is_none() && (gamma || chromaticity) {
        return Err(PngError::Unsupported(
            "gAMA/cHRM color space without sRGB or iCCP",
        ));
    }

    Ok(Container {
        header,
        compressed,
        data_start,
        palette,
        transparency,
        srgb_intent,
        icc_profile,
        pixel_dimensions,
    })
}

fn inflate_error(error: InflateError) -> PngError {
    match error {
        InflateError::Invalid(message) => PngError::Invalid(message),
        InflateError::Header => PngError::Invalid("invalid PNG zlib header"),
        InflateError::Checksum => PngError::Invalid("PNG zlib Adler-32 mismatch"),
        InflateError::Overrun => PngError::Invalid("inflated PNG data exceeds the scanline size"),
        InflateError::Short => PngError::Invalid("inflated PNG data is shorter than its scanlines"),
        InflateError::Allocation => PngError::Limit("cannot allocate PNG scanlines"),
    }
}

/// Scanlines with their filter bytes, and the length of the zlib stream.
/// PNG permits unused bytes following that stream in its final IDAT.
fn inflate_scanlines(header: &Header, data: &[u8]) -> Result<(Vec<u8>, usize), PngError> {
    inflate_zlib_prefix(data, OutputSize::exact(header.filtered_size())).map_err(inflate_error)
}

/// How a retained PNG stream describes transparent pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodedPngTransparency {
    Opaque,
    /// A native sample value per color channel identifies fully transparent pixels.
    ColorKey(Vec<u16>),
    /// The palette supplies 8-bit alpha for each index.
    Palette(Vec<u8>),
    /// Alpha is interleaved with the color channels at the image's sample depth.
    Interleaved,
}

/// Filtered scanlines, each starting with its PNG filter byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngScanlines {
    pub color: Vec<u8>,
    pub alpha: Vec<u8>,
}

/// A noninterlaced PNG whose complete contents have been checked, retaining the
/// original file instead of decoded samples.
#[derive(Clone, Debug)]
pub struct EncodedPng {
    header: Header,
    file: Rc<[u8]>,
    /// Offset of the first IDAT chunk's contents.
    data_start: usize,
    /// Length of the zlib stream across consecutive IDAT chunks.
    stream_length: usize,
    pub color: PngColor,
    pub transparency: EncodedPngTransparency,
    pub srgb_intent: Option<u8>,
    pub icc_profile: Option<PngIccProfile>,
    pub pixel_dimensions: Option<PngPixelDimensions>,
}

/// A checked PNG in the cheapest form that preserves every sample.
pub(crate) enum CheckedPng {
    Decoded(PngImage),
    Encoded(EncodedPng),
}

impl CheckedPng {
    /// Accepts and rejects exactly the inputs of `decode_png`, with the same errors.
    pub(crate) fn read(file: &Rc<[u8]>) -> Result<Self, PngError> {
        let png = parse_container(file)?;
        if png.header.interlaced {
            return png.decode().map(Self::Decoded);
        }
        let header = png.header;
        let entries = png.palette.map_or(0, |palette| palette.len() / 3);
        let stream_length = if header.format == PixelFormat::Indexed && entries < 1 << header.depth
        {
            // Only decoded samples can be checked against a partial palette.
            let (filtered, length) = inflate_scanlines(&header, &png.compressed)?;
            let samples = decode_scanlines(&header, filtered)?;
            indexed_alpha(&header, &samples, entries, None)?;
            length
        } else {
            check_scanlines(&header, &png.compressed)?
        };
        let color = match header.format {
            PixelFormat::Gray | PixelFormat::GrayAlpha => PngColor::Gray,
            PixelFormat::Rgb | PixelFormat::Rgba => PngColor::Rgb,
            PixelFormat::Indexed => PngColor::Indexed {
                palette: png.palette.unwrap_or_default().to_vec(),
            },
        };
        let transparency = match (header.format, png.transparency) {
            (PixelFormat::GrayAlpha | PixelFormat::Rgba, _) => EncodedPngTransparency::Interleaved,
            (_, None) => EncodedPngTransparency::Opaque,
            (PixelFormat::Indexed, Some(table)) => EncodedPngTransparency::Palette(table.to_vec()),
            (_, Some(key)) => EncodedPngTransparency::ColorKey(color_key(&header, key)),
        };
        Ok(Self::Encoded(EncodedPng {
            header,
            file: Rc::clone(file),
            data_start: png.data_start,
            stream_length,
            color,
            transparency,
            srgb_intent: png.srgb_intent,
            icc_profile: png.icc_profile,
            pixel_dimensions: png.pixel_dimensions,
        }))
    }
}

/// Validate the complete stream and every filter byte without storing scanlines.
/// Returns the zlib stream's length, excluding unused bytes in its final chunk.
fn check_scanlines(header: &Header, compressed: &[u8]) -> Result<usize, PngError> {
    let stride = header.row_size(header.width) + 1;
    let mut next = 0;
    let mut valid = true;
    let mut scratch = Box::new(InflateScratch::new());
    let length = observe_zlib(
        compressed,
        OutputSize::exact(header.filtered_size()),
        &mut scratch,
        |bytes| {
            while let Some(&filter) = bytes.get(next) {
                valid &= filter <= 4;
                next += stride;
            }
            next -= bytes.len();
        },
    )
    .map_err(inflate_error)?;
    if valid {
        Ok(length)
    } else {
        Err(PngError::Invalid("scanline filter type"))
    }
}

impl EncodedPng {
    pub fn width(&self) -> u32 {
        self.header.width as u32
    }

    pub fn height(&self) -> u32 {
        self.header.height as u32
    }

    pub fn bits_per_component(&self) -> u8 {
        self.header.depth
    }

    /// The file this image was read from.
    pub(crate) fn file(&self) -> &Rc<[u8]> {
        &self.file
    }

    /// The original zlib stream of filtered scanlines, including interleaved alpha.
    pub fn zlib_bytes(&self) -> Cow<'_, [u8]> {
        let mut start = self.data_start;
        let mut joined = Vec::new();
        loop {
            // Reading checked this run of IDAT chunks. Each has an 8-byte
            // header before its contents and a 4-byte checksum after them.
            let length = big_endian_u32(&self.file[start - 8..start - 4]) as usize;
            let missing = self.stream_length - joined.len();
            let data = &self.file[start..start + length.min(missing)];
            if data.len() == missing && joined.is_empty() {
                return Cow::Borrowed(data);
            }
            joined.reserve_exact(missing);
            joined.extend_from_slice(data);
            if data.len() == missing {
                return Cow::Owned(joined);
            }
            start += length + 12;
        }
    }

    /// Bytes of color samples and soft-mask samples in the decoded image.
    pub fn sample_bytes(&self) -> [usize; 2] {
        let header = &self.header;
        let row = header.row_size(header.width);
        let pixels = header.width * header.height;
        match self.transparency {
            EncodedPngTransparency::Interleaved => {
                let alpha = pixels * usize::from(header.depth) / 8;
                [row * header.height - alpha, alpha]
            }
            EncodedPngTransparency::Palette(_) => [row * header.height, pixels],
            _ => [row * header.height, 0],
        }
    }

    /// Buffer capacity that decoding this image requires, excluding metadata.
    pub(crate) fn decoded_bytes(&self) -> usize {
        let [color, alpha] = self.sample_bytes();
        match self.transparency {
            EncodedPngTransparency::Interleaved => color + alpha,
            _ => self.header.filtered_size() + alpha,
        }
    }

    pub fn decode(&self) -> Result<PngImage, PngError> {
        let palette = match &self.color {
            PngColor::Indexed { palette } => Some(palette.as_slice()),
            _ => None,
        };
        let (filtered, _) = inflate_scanlines(&self.header, &self.zlib_bytes())?;
        let samples = decode_scanlines(&self.header, filtered)?;
        let table = match &self.transparency {
            EncodedPngTransparency::Palette(table) => Some(table.as_slice()),
            _ => None,
        };
        let (color, samples, mut transparency) =
            prepare_samples(&self.header, samples, palette, table)?;
        if let EncodedPngTransparency::ColorKey(key) = &self.transparency {
            transparency = PngTransparency::ColorKey(key.clone());
        }
        Ok(PngImage {
            width: self.width(),
            height: self.height(),
            bits_per_component: self.header.depth,
            color,
            samples,
            transparency,
            srgb_intent: self.srgb_intent,
            icc_profile: self.icc_profile.clone(),
            pixel_dimensions: self.pixel_dimensions,
        })
    }

    /// Separate interleaved alpha from color without undoing the PNG filters.
    ///
    /// Every PNG filter predicts a byte only from the same byte of neighboring
    /// pixels. The channels therefore keep valid residuals after separation.
    pub fn split_scanlines(&self) -> Result<PngScanlines, PngError> {
        if self.transparency != EncodedPngTransparency::Interleaved {
            return Err(PngError::Invalid("PNG has no interleaved alpha"));
        }
        let (filtered, _) = inflate_scanlines(&self.header, &self.zlib_bytes())?;
        match (self.header.format, self.header.depth) {
            (PixelFormat::GrayAlpha, 8) => split_filtered::<2, 1, 1>(&self.header, &filtered),
            (PixelFormat::GrayAlpha, 16) => split_filtered::<4, 2, 2>(&self.header, &filtered),
            (PixelFormat::Rgba, 8) => split_filtered::<4, 3, 1>(&self.header, &filtered),
            (PixelFormat::Rgba, 16) => split_filtered::<8, 6, 2>(&self.header, &filtered),
            _ => unreachable!("validated PNG alpha format"),
        }
    }
}

fn split_filtered<const PIXEL: usize, const COLOR: usize, const ALPHA: usize>(
    header: &Header,
    filtered: &[u8],
) -> Result<PngScanlines, PngError> {
    let [color_row, alpha_row] = [COLOR, ALPHA].map(|size| header.width * size + 1);
    let mut color = buffer(color_row * header.height)?;
    let mut alpha = buffer(alpha_row * header.height)?;
    color.resize(color_row * header.height, 0);
    alpha.resize(alpha_row * header.height, 0);
    for ((row, colors), opacity) in filtered
        .chunks_exact(header.width * PIXEL + 1)
        .zip(color.chunks_exact_mut(color_row))
        .zip(alpha.chunks_exact_mut(alpha_row))
    {
        colors[0] = row[0];
        opacity[0] = row[0];
        for ((pixel, color), alpha) in row[1..]
            .as_chunks::<PIXEL>()
            .0
            .iter()
            .zip(colors[1..].as_chunks_mut::<COLOR>().0)
            .zip(opacity[1..].as_chunks_mut::<ALPHA>().0)
        {
            color.copy_from_slice(&pixel[..COLOR]);
            alpha.copy_from_slice(&pixel[COLOR..]);
        }
    }
    Ok(PngScanlines { color, alpha })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImageData {
    Before,
    Inside,
    After,
}

struct Chunks<'a> {
    remaining: &'a [u8],
}

impl<'a> Chunks<'a> {
    fn next(&mut self) -> Result<([u8; 4], &'a [u8]), PngError> {
        let (header, rest) = self
            .remaining
            .split_first_chunk::<8>()
            .ok_or(PngError::Invalid("truncated chunk or missing IEND"))?;
        let length = big_endian_u32(&header[..4]);
        let kind: [u8; 4] = header[4..].try_into().unwrap();
        if length > i32::MAX as u32 || !kind.iter().all(u8::is_ascii_alphabetic) {
            return Err(PngError::Invalid("invalid chunk type or length"));
        }
        let (data, trailer) = rest
            .split_at_checked(length as usize)
            .ok_or(PngError::Invalid("truncated chunk data"))?;
        let (crc, remaining) = trailer
            .split_first_chunk::<4>()
            .ok_or(PngError::Invalid("truncated chunk CRC"))?;
        if u32::from_be_bytes(*crc) != chunk_crc(&kind, data) {
            return Err(PngError::ChunkCrc(kind));
        }
        self.remaining = remaining;
        Ok((kind, data))
    }
}

fn big_endian_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes.try_into().unwrap())
}

fn append_image_data<'a>(output: &mut Cow<'a, [u8]>, data: &'a [u8]) -> Result<(), PngError> {
    if data.is_empty() {
        return Ok(());
    }
    match output {
        Cow::Borrowed([]) => *output = Cow::Borrowed(data),
        Cow::Borrowed(previous) => {
            let mut combined = buffer(previous.len() + data.len())?;
            combined.extend_from_slice(previous);
            combined.extend_from_slice(data);
            *output = Cow::Owned(combined);
        }
        Cow::Owned(combined) => {
            combined
                .try_reserve(data.len())
                .map_err(|_| PngError::Limit("cannot allocate IDAT data"))?;
            combined.extend_from_slice(data);
        }
    }
    Ok(())
}

fn buffer(bytes: usize) -> Result<Vec<u8>, PngError> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(bytes)
        .map_err(|_| PngError::Limit("cannot allocate PNG data"))?;
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PixelFormat {
    Gray,
    Rgb,
    Indexed,
    GrayAlpha,
    Rgba,
}

impl PixelFormat {
    fn channels(self) -> usize {
        match self {
            Self::Gray | Self::Indexed => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Header {
    width: usize,
    height: usize,
    depth: u8,
    format: PixelFormat,
    interlaced: bool,
}

impl Header {
    fn parse(data: &[u8]) -> Result<Self, PngError> {
        let data: &[u8; 13] = data
            .try_into()
            .map_err(|_| PngError::Invalid("IHDR length"))?;
        let width = big_endian_u32(&data[..4]);
        let height = big_endian_u32(&data[4..8]);
        if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(PngError::Invalid("IHDR dimensions"));
        }
        if width > MAX_SIDE || height > MAX_SIDE || width as usize * height as usize > MAX_PIXELS {
            return Err(PngError::Limit(
                "dimensions exceed 16,384 per side or 8,388,608 pixels",
            ));
        }
        let depth = data[8];
        let format = match (data[9], depth) {
            (0, 1 | 2 | 4 | 8 | 16) => PixelFormat::Gray,
            (2, 8 | 16) => PixelFormat::Rgb,
            (3, 1 | 2 | 4 | 8) => PixelFormat::Indexed,
            (4, 8 | 16) => PixelFormat::GrayAlpha,
            (6, 8 | 16) => PixelFormat::Rgba,
            _ => return Err(PngError::Invalid("color type or bit depth")),
        };
        if data[10] != 0 || data[11] != 0 || data[12] > 1 {
            return Err(PngError::Unsupported(
                "compression, filter, or interlace method",
            ));
        }
        Ok(Self {
            width: width as usize,
            height: height as usize,
            depth,
            format,
            interlaced: data[12] == 1,
        })
    }

    fn check_palette(&self, data: &[u8]) -> Result<(), PngError> {
        let max_entries = match self.format {
            PixelFormat::Gray | PixelFormat::GrayAlpha => 0,
            PixelFormat::Rgb | PixelFormat::Rgba => 256,
            PixelFormat::Indexed => 1 << self.depth,
        };
        if data.is_empty() || !data.len().is_multiple_of(3) || data.len() / 3 > max_entries {
            return Err(PngError::Invalid("PLTE length or color type"));
        }
        Ok(())
    }

    fn check_transparency(&self, data: &[u8], palette: Option<&[u8]>) -> Result<(), PngError> {
        let valid = match self.format {
            PixelFormat::Gray | PixelFormat::Rgb => data.len() == self.format.channels() * 2,
            PixelFormat::Indexed => palette.is_some_and(|palette| data.len() <= palette.len() / 3),
            PixelFormat::GrayAlpha | PixelFormat::Rgba => false,
        };
        if valid {
            Ok(())
        } else {
            Err(PngError::Invalid("tRNS length, placement, or color type"))
        }
    }

    fn valid_significant_bits(&self, data: &[u8]) -> bool {
        let (channels, max) = if self.format == PixelFormat::Indexed {
            (3, 8)
        } else {
            (self.format.channels(), self.depth)
        };
        data.len() == channels && data.iter().all(|&bits| (1..=max).contains(&bits))
    }

    fn bits_per_pixel(&self) -> usize {
        usize::from(self.depth) * self.format.channels()
    }

    fn row_size(&self, width: usize) -> usize {
        (width * self.bits_per_pixel()).div_ceil(8)
    }

    fn filtered_size(&self) -> usize {
        if !self.interlaced {
            return (self.row_size(self.width) + 1) * self.height;
        }
        ADAM7
            .iter()
            .filter_map(|pass| pass.rows(self))
            .map(|rows| rows.filtered_size())
            .sum()
    }
}

#[derive(Clone, Copy)]
struct Pass {
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
}

const ADAM7: [Pass; 7] = [
    Pass {
        x: 0,
        y: 0,
        dx: 8,
        dy: 8,
    },
    Pass {
        x: 4,
        y: 0,
        dx: 8,
        dy: 8,
    },
    Pass {
        x: 0,
        y: 4,
        dx: 4,
        dy: 8,
    },
    Pass {
        x: 2,
        y: 0,
        dx: 4,
        dy: 4,
    },
    Pass {
        x: 0,
        y: 2,
        dx: 2,
        dy: 4,
    },
    Pass {
        x: 1,
        y: 0,
        dx: 2,
        dy: 2,
    },
    Pass {
        x: 0,
        y: 1,
        dx: 1,
        dy: 2,
    },
];

impl Pass {
    fn rows(self, header: &Header) -> Option<PassRows> {
        let width = header.width.saturating_sub(self.x).div_ceil(self.dx);
        let height = header.height.saturating_sub(self.y).div_ceil(self.dy);
        (width != 0 && height != 0).then(|| PassRows {
            width,
            height,
            row_size: header.row_size(width),
        })
    }
}

struct PassRows {
    width: usize,
    height: usize,
    row_size: usize,
}

impl PassRows {
    fn filtered_size(&self) -> usize {
        (self.row_size + 1) * self.height
    }
}

fn decode_scanlines(header: &Header, filtered: Vec<u8>) -> Result<Vec<u8>, PngError> {
    match header.bits_per_pixel().div_ceil(8) {
        1 => decode_rows::<1>(header, filtered),
        2 => decode_rows::<2>(header, filtered),
        3 => decode_rows::<3>(header, filtered),
        4 => decode_rows::<4>(header, filtered),
        6 => decode_rows::<6>(header, filtered),
        8 => decode_rows::<8>(header, filtered),
        _ => unreachable!("validated PNG pixel size"),
    }
}

fn decode_rows<const BPP: usize>(
    header: &Header,
    mut filtered: Vec<u8>,
) -> Result<Vec<u8>, PngError> {
    let row_size = header.row_size(header.width);
    if !header.interlaced {
        unfilter::<BPP>(&mut filtered, row_size)?;
        let used_bits = header.width * header.bits_per_pixel() % 8;
        for y in 0..header.height {
            let start = y * (row_size + 1) + 1;
            filtered.copy_within(start..start + row_size, y * row_size);
            if used_bits != 0 {
                filtered[(y + 1) * row_size - 1] &= 0xff << (8 - used_bits);
            }
        }
        filtered.truncate(row_size * header.height);
        return Ok(filtered);
    }

    let mut result = buffer(row_size * header.height)?;
    result.resize(row_size * header.height, 0);
    let mut rest = filtered.as_mut_slice();
    for pass in ADAM7 {
        let Some(rows) = pass.rows(header) else {
            continue;
        };
        let (data, remaining) = rest.split_at_mut(rows.filtered_size());
        rest = remaining;
        unfilter::<BPP>(data, rows.row_size)?;
        for (index, filtered) in data.chunks_exact(rows.row_size + 1).enumerate() {
            let y = pass.y + index * pass.dy;
            let output = &mut result[y * row_size..(y + 1) * row_size];
            let row = &filtered[1..];
            if header.depth < 8 {
                for index in 0..rows.width {
                    let x = pass.x + index * pass.dx;
                    let (byte, shift) = packed_position(x, header.depth);
                    output[byte] |= packed_sample(row, index, header.depth) << shift;
                }
            } else if pass.dx == 1 {
                output.copy_from_slice(row);
            } else {
                let pixels = output.as_chunks_mut::<BPP>().0;
                for (index, pixel) in row.as_chunks::<BPP>().0.iter().enumerate() {
                    pixels[pass.x + index * pass.dx] = *pixel;
                }
            }
        }
    }
    Ok(result)
}

fn packed_position(x: usize, depth: u8) -> (usize, usize) {
    let depth = usize::from(depth);
    let bit = x * depth;
    (bit / 8, 8 - depth - bit % 8)
}

fn packed_sample(row: &[u8], x: usize, depth: u8) -> u8 {
    let (byte, shift) = packed_position(x, depth);
    (row[byte] >> shift) & (0xff >> (8 - depth))
}

fn unfilter<const BPP: usize>(data: &mut [u8], row_size: usize) -> Result<(), PngError> {
    let mut above: &[u8] = &[];
    for filtered in data.chunks_exact_mut(row_size + 1) {
        let (filter, row) = filtered.split_first_mut().unwrap();
        match (*filter, above.is_empty()) {
            (0, _) | (2, true) => {}
            (1, _) | (4, true) => {
                for x in BPP..row.len() {
                    row[x] = row[x].wrapping_add(row[x - BPP]);
                }
            }
            (2, false) => {
                for (byte, &up) in row.iter_mut().zip(above) {
                    *byte = byte.wrapping_add(up);
                }
            }
            (3, true) => {
                for x in BPP..row.len() {
                    row[x] = row[x].wrapping_add(row[x - BPP] / 2);
                }
            }
            (3, false) => {
                for x in 0..BPP {
                    row[x] = row[x].wrapping_add(above[x] / 2);
                }
                for x in BPP..row.len() {
                    let average = row[x - BPP].midpoint(above[x]);
                    row[x] = row[x].wrapping_add(average);
                }
            }
            (4, false) => {
                for x in 0..BPP {
                    row[x] = row[x].wrapping_add(above[x]);
                }
                for x in BPP..row.len() {
                    let predictor = paeth(row[x - BPP], above[x], above[x - BPP]);
                    row[x] = row[x].wrapping_add(predictor);
                }
            }
            _ => return Err(PngError::Invalid("scanline filter type")),
        }
        above = row;
    }
    Ok(())
}

fn split_alpha<const COLOR: usize, const ALPHA: usize>(
    samples: &[u8],
    colors: &mut [u8],
    alpha: &mut [u8],
) {
    for ((pixel, color), opacity) in samples
        .chunks_exact(COLOR + ALPHA)
        .zip(colors.as_chunks_mut::<COLOR>().0)
        .zip(alpha.as_chunks_mut::<ALPHA>().0)
    {
        color.copy_from_slice(&pixel[..COLOR]);
        opacity.copy_from_slice(&pixel[COLOR..]);
    }
}

fn prepare_samples(
    header: &Header,
    samples: Vec<u8>,
    palette: Option<&[u8]>,
    transparency: Option<&[u8]>,
) -> Result<(PngColor, Vec<u8>, PngTransparency), PngError> {
    let color = match header.format {
        PixelFormat::Gray | PixelFormat::GrayAlpha => PngColor::Gray,
        PixelFormat::Rgb | PixelFormat::Rgba => PngColor::Rgb,
        PixelFormat::Indexed => {
            let palette = palette.ok_or(PngError::Invalid("indexed image is missing PLTE"))?;
            let alpha = indexed_alpha(header, &samples, palette.len() / 3, transparency)?;
            return Ok((
                PngColor::Indexed {
                    palette: palette.to_vec(),
                },
                samples,
                alpha,
            ));
        }
    };
    let alpha = match header.format {
        PixelFormat::GrayAlpha | PixelFormat::Rgba => {
            let sample_size = usize::from(header.depth) / 8;
            let pixel_size = header.format.channels() * sample_size;
            let pixel_count = header.width * header.height;
            let mut alpha = buffer(pixel_count * sample_size)?;
            let mut colors = buffer(pixel_count * (pixel_size - sample_size))?;
            alpha.resize(pixel_count * sample_size, 0);
            colors.resize(pixel_count * (pixel_size - sample_size), 0);
            if header.depth == 8 && header.format == PixelFormat::Rgba {
                for ((pixels, color), opacity) in samples
                    .chunks_exact(16)
                    .zip(colors.chunks_exact_mut(12))
                    .zip(alpha.chunks_exact_mut(4))
                {
                    color[0] = pixels[0];
                    color[1] = pixels[1];
                    color[2] = pixels[2];
                    color[3] = pixels[4];
                    color[4] = pixels[5];
                    color[5] = pixels[6];
                    color[6] = pixels[8];
                    color[7] = pixels[9];
                    color[8] = pixels[10];
                    color[9] = pixels[12];
                    color[10] = pixels[13];
                    color[11] = pixels[14];
                    opacity.copy_from_slice(&[pixels[3], pixels[7], pixels[11], pixels[15]]);
                }
                let done = pixel_count / 4 * 4;
                for (index, pixel) in samples[done * 4..].chunks_exact(4).enumerate() {
                    let position = done + index;
                    colors[position * 3..position * 3 + 3].copy_from_slice(&pixel[..3]);
                    alpha[position] = pixel[3];
                }
            } else {
                match (header.format, header.depth) {
                    (PixelFormat::GrayAlpha, 8) => {
                        split_alpha::<1, 1>(&samples, &mut colors, &mut alpha)
                    }
                    (PixelFormat::GrayAlpha, 16) => {
                        split_alpha::<2, 2>(&samples, &mut colors, &mut alpha)
                    }
                    (PixelFormat::Rgba, 16) => {
                        split_alpha::<6, 2>(&samples, &mut colors, &mut alpha)
                    }
                    _ => unreachable!("validated PNG alpha format"),
                }
            }
            return Ok((
                color,
                colors,
                PngTransparency::Alpha {
                    bits_per_component: header.depth,
                    samples: alpha,
                },
            ));
        }
        _ => transparency.map_or(PngTransparency::Opaque, |key| {
            PngTransparency::ColorKey(color_key(header, key))
        }),
    };
    Ok((color, samples, alpha))
}

fn color_key(header: &Header, key: &[u8]) -> Vec<u16> {
    let mask = u16::MAX >> (16 - header.depth);
    key.chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]) & mask)
        .collect()
}

fn indexed_alpha(
    header: &Header,
    samples: &[u8],
    palette_entries: usize,
    transparency: Option<&[u8]>,
) -> Result<PngTransparency, PngError> {
    if palette_entries == 1 << header.depth && transparency.is_none() {
        return Ok(PngTransparency::Opaque);
    }
    let mut alpha = transparency
        .map(|_| buffer(header.width * header.height))
        .transpose()?;
    let mut append = |index: usize| {
        if index >= palette_entries {
            return Err(PngError::Invalid("sample indexes past the end of PLTE"));
        }
        if let (Some(alpha), Some(table)) = (&mut alpha, transparency) {
            alpha.push(table.get(index).copied().unwrap_or(255));
        }
        Ok(())
    };
    if header.depth == 8 {
        for &index in samples {
            append(usize::from(index))?;
        }
    } else {
        for row in samples.chunks_exact(header.row_size(header.width)) {
            for x in 0..header.width {
                append(usize::from(packed_sample(row, x, header.depth)))?;
            }
        }
    }
    Ok(
        alpha.map_or(PngTransparency::Opaque, |samples| PngTransparency::Alpha {
            bits_per_component: 8,
            samples,
        }),
    )
}
