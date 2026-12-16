//! Native PNG encoding and decoding.

mod decoder;
use crate::deflate::encode_zlib;

pub use decoder::{
    MAX_PNG_INPUT_BYTES, PngColor, PngError, PngIccProfile, PngImage, PngPixelDimensions,
    PngTransparency, decode_png,
};

const MAX_PIXELS: usize = 4_194_304;
pub(crate) const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const fn crc_tables() -> [[u32; 256]; 8] {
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
    let mut tables = [[0_u32; 256]; 8];
    tables[0] = base;
    let mut level = 1;
    while level < 8 {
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
const CRC_TABLES: [[u32; 256]; 8] = crc_tables();

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let low = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ crc;
        crc = CRC_TABLES[7][(low & 0xff) as usize]
            ^ CRC_TABLES[6][((low >> 8) & 0xff) as usize]
            ^ CRC_TABLES[5][((low >> 16) & 0xff) as usize]
            ^ CRC_TABLES[4][(low >> 24) as usize]
            ^ CRC_TABLES[3][usize::from(chunk[4])]
            ^ CRC_TABLES[2][usize::from(chunk[5])]
            ^ CRC_TABLES[1][usize::from(chunk[6])]
            ^ CRC_TABLES[0][usize::from(chunk[7])];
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
