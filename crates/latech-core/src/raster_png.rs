//! Native PNG encoding and decoding.

mod decoder;
#[cfg(test)]
mod tests;
use crate::deflate::encode_zlib;

pub(crate) use decoder::CheckedPng;
pub use decoder::{
    EncodedPng, EncodedPngTransparency, MAX_PNG_INPUT_BYTES, PngColor, PngError, PngIccProfile,
    PngImage, PngPixelDimensions, PngScanlines, PngTransparency, decode_png,
};

const MAX_PIXELS: usize = 4_194_304;
pub(crate) const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const fn crc_tables() -> [[u32; 256]; 16] {
    let mut base = [0_u32; 256];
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
        base[i] = value;
        i += 1;
    }
    let mut tables = [[0_u32; 256]; 16];
    tables[0] = base;
    let mut level = 1;
    while level < 16 {
        let mut index = 0;
        while index < 256 {
            let previous = tables[level - 1][index];
            tables[level][index] = (previous >> 8) ^ base[(previous & 0xff) as usize];
            index += 1;
        }
        level += 1;
    }
    tables
}
const CRC_TABLES: [[u32; 256]; 16] = crc_tables();

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    let mut chunks = bytes.chunks_exact(16);
    for chunk in &mut chunks {
        let low = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ crc;
        crc = CRC_TABLES[15][(low & 0xff) as usize]
            ^ CRC_TABLES[14][((low >> 8) & 0xff) as usize]
            ^ CRC_TABLES[13][((low >> 16) & 0xff) as usize]
            ^ CRC_TABLES[12][(low >> 24) as usize];
        for i in 4..16 {
            crc ^= CRC_TABLES[15 - i][usize::from(chunk[i])];
        }
    }
    for &byte in chunks.remainder() {
        crc = CRC_TABLES[0][((crc ^ u32::from(byte)) & 255) as usize] ^ (crc >> 8);
    }
    crc
}

fn chunk_crc(kind: &[u8; 4], data: &[u8]) -> u32 {
    let crc = crc32_update(u32::MAX, kind);
    !crc32_update(crc, data)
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
    let zlib = encode_zlib(&filtered);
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
    let low = left.min(up);
    let high = left.max(up);
    // The corner wins only in the open middle third between left and up.
    // Scale by three to keep the Paeth tie breaks exact.
    let threshold = 3 * i16::from(upper_left) - i16::from(left) - i16::from(up);
    if threshold <= i16::from(low) {
        high
    } else if threshold >= i16::from(high) {
        low
    } else {
        upper_left
    }
}
