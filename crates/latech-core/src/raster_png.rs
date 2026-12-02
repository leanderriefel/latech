//! Native PNG encoding and decoding.

mod decoder;
use crate::deflate::adler32;

pub use decoder::{
    MAX_PNG_INPUT_BYTES, PngColor, PngError, PngImage, PngPixelDimensions, PngTransparency,
    decode_png,
};

const MAX_PIXELS: usize = 4_194_304;
pub(crate) const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const fn crc_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 {
                0xedb8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}
const CRC_TABLE: [u32; 256] = crc_table();

fn chunk_crc(kind: &[u8; 4], data: &[u8]) -> u32 {
    let crc = kind.iter().chain(data).fold(u32::MAX, |crc, &byte| {
        CRC_TABLE[((crc ^ u32::from(byte)) & 255) as usize] ^ (crc >> 8)
    });
    !crc
}

fn chunk(output: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    output.extend_from_slice(&(data.len() as u32).to_be_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(data);
    output.extend_from_slice(&chunk_crc(kind, data).to_be_bytes());
}

/// Encode top-down straight-alpha RGBA pixels without an external image codec.
/// Dimensions must be positive, at most 4096 per side and four million pixels.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let width = width as usize;
    let height = height as usize;
    let pixels = width.checked_mul(height).ok_or("PNG dimension overflow")?;
    if width == 0 || height == 0 || width > 4096 || height > 4096 || pixels > MAX_PIXELS {
        return Err("PNG dimensions exceed the supported pixel bounds".into());
    }
    if rgba.len() != pixels * 4 {
        return Err("PNG requires exactly width*height*4 RGBA bytes".into());
    }
    let row_len = width * 4;
    let mut filtered = Vec::with_capacity(rgba.len() + height);
    for row in rgba.chunks_exact(row_len) {
        filtered.push(0); // Filter type None.
        filtered.extend_from_slice(row);
    }
    let mut zlib = Vec::with_capacity(filtered.len() + filtered.len() / 65535 * 5 + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let blocks = filtered.chunks(65_535);
    let count = blocks.len();
    for (i, block) in blocks.enumerate() {
        zlib.push(u8::from(i + 1 == count)); // Stored block, byte-aligned.
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&filtered).to_be_bytes());
    let mut output = Vec::with_capacity(zlib.len() + 57);
    output.extend_from_slice(SIGNATURE);
    let mut header = [0_u8; 13];
    header[..4].copy_from_slice(&(width as u32).to_be_bytes());
    header[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    header[8] = 8;
    header[9] = 6; // RGBA.
    chunk(&mut output, b"IHDR", &header);
    chunk(&mut output, b"IDAT", &zlib);
    chunk(&mut output, b"IEND", &[]);
    Ok(output)
}

pub(crate) fn paeth(left: u8, up: u8, upper_left: u8) -> u8 {
    let left_error = i16::from(up) - i16::from(upper_left);
    let up_error = i16::from(left) - i16::from(upper_left);
    let corner_error = (left_error + up_error).abs();
    let left_error = left_error.abs();
    let up_error = up_error.abs();
    if left_error <= up_error && left_error <= corner_error {
        left
    } else if up_error <= corner_error {
        up
    } else {
        upper_left
    }
}
