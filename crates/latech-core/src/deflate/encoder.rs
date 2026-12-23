//! Zlib framing with fixed-Huffman DEFLATE and a stored-block fallback.

use super::{DISTANCES, END_OF_BLOCK, LENGTH_EXTRA, LENGTHS, adler32};

const STORED_BLOCK: usize = 65_535;
const WINDOW: usize = 32_768;
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 4;
const HEADER: [u8; 2] = [0x78, 0x01];

pub(crate) fn encode_zlib(input: &[u8]) -> Vec<u8> {
    let mut output = encode_blocks::<true>(input, 1, 256);
    output.extend_from_slice(&adler32(input).to_be_bytes());
    output
}

pub(crate) fn encode_zlib_level(input: &[u8], level: u8) -> Vec<u8> {
    let mut output = encode_level_blocks::<true>(input, level);
    output.extend_from_slice(&adler32(input).to_be_bytes());
    output
}

/// Compress text followed by bytes known to be random, such as ciphertext.
/// The random part goes straight into stored blocks without a match search.
pub(crate) fn encode_zlib_with_random_tail(input: &[u8], text_len: usize, level: u8) -> Vec<u8> {
    let (text, random) = input.split_at(text_len);
    if random.is_empty() {
        return encode_zlib_level(input, level);
    }
    let mut output = encode_level_blocks::<false>(text, level);
    output.reserve_exact(random.len() + random.len().div_ceil(STORED_BLOCK) * 5 + 4);
    push_stored::<true>(&mut output, random);
    output.extend_from_slice(&adler32(input).to_be_bytes());
    output
}

fn encode_level_blocks<const LAST: bool>(input: &[u8], level: u8) -> Vec<u8> {
    // Higher levels search more candidates in the same 32 KiB history window.
    let depth = [1, 2, 4, 8, 12, 16, 24, 32, 64][usize::from(level - 1)];
    let mut output = encode_blocks::<LAST>(input, depth, 0);
    output[1] = match level {
        1 => 0x01,
        2..=5 => 0x5e,
        6 => 0x9c,
        _ => 0xda,
    };
    output
}

/// Write the header and blocks. Without `LAST` the output ends on a byte
/// boundary with the stream still open.
fn encode_blocks<const LAST: bool>(input: &[u8], depth: usize, minimum: usize) -> Vec<u8> {
    let stored_size = input.len() + input.len().max(1).div_ceil(STORED_BLOCK) * 5 + 6;
    let compressed = if (minimum..=u32::MAX as usize).contains(&input.len())
        && (input.len() <= 16 * 1024 || has_short_repeats(input))
    {
        if input.len() <= u16::MAX as usize && depth > 1 {
            fixed_block::<true, LAST>(input, stored_size, depth)
        } else {
            fixed_block::<false, LAST>(input, stored_size, depth)
        }
    } else {
        None
    };
    compressed.unwrap_or_else(|| {
        let mut output = Vec::with_capacity(stored_size);
        output.extend_from_slice(&HEADER);
        push_stored::<LAST>(&mut output, input);
        output
    })
}

fn push_stored<const LAST: bool>(output: &mut Vec<u8>, input: &[u8]) {
    for start in (0..input.len().max(1)).step_by(STORED_BLOCK) {
        let end = (start + STORED_BLOCK).min(input.len());
        let length = (end - start) as u16;
        output.push(u8::from(LAST && end == input.len()));
        output.extend_from_slice(&length.to_le_bytes());
        output.extend_from_slice(&(!length).to_le_bytes());
        output.extend_from_slice(&input[start..end]);
    }
}

fn fixed_block<const FILTER: bool, const LAST: bool>(
    input: &[u8],
    stored_size: usize,
    depth: usize,
) -> Option<Vec<u8>> {
    let mut writer = BitWriter {
        output: Vec::with_capacity(input.len().min(16 * 1024)),
        pending: 0,
        bits: 0,
    };
    writer.output.extend_from_slice(&HEADER);
    writer.write(0b010 | u16::from(LAST), 3);

    let mut matches = Matches::<FILTER>::new(input.len(), depth);
    let mut current = 0;
    while let Some(bytes) = input[current..].first_chunk::<MIN_MATCH>() {
        if writer.output.len() + usize::from(writer.bits / 8) + 5 >= stored_size {
            return None;
        }
        if let Some((length, distance)) = matches.longest(input, current, *bytes) {
            writer.write_match(length, distance);
            current += length;
            if let Some(tail) = input[current - 1..].first_chunk::<MIN_MATCH>() {
                matches.remember(current - 1, *tail);
            }
            continue;
        }
        writer.symbol(usize::from(bytes[0]));
        current += 1;
    }
    for &byte in &input[current..] {
        writer.symbol(usize::from(byte));
    }
    writer.symbol(END_OF_BLOCK);
    if !LAST {
        // An empty stored block pads to a byte boundary.
        writer.write(0, 3);
    }
    writer
        .output
        .extend_from_slice(&writer.pending.to_le_bytes()[..usize::from(writer.bits.div_ceil(8))]);
    if !LAST {
        writer.output.extend_from_slice(&[0, 0, 0xff, 0xff]);
    }
    (writer.output.len() + 4 < stored_size).then_some(writer.output)
}

struct Matches<const FILTER: bool> {
    heads: Vec<u32>,
    older: Vec<u32>,
    shift: u32,
    depth: usize,
}

impl<const FILTER: bool> Matches<FILTER> {
    fn new(size: usize, depth: usize) -> Self {
        debug_assert!(!FILTER || (size <= u16::MAX as usize && depth > 1));
        let buckets = (size / 4).clamp(256, WINDOW).next_power_of_two();
        Self {
            heads: vec![0; buckets],
            older: vec![0; if depth == 1 { 0 } else { size.min(WINDOW) }],
            shift: u32::BITS - buckets.trailing_zeros(),
            depth,
        }
    }

    fn remember(&mut self, current: usize, bytes: [u8; MIN_MATCH]) -> u32 {
        let head = &mut self.heads[hash(bytes, self.shift)];
        let next = current as u32 + 1;
        if !FILTER && self.older.is_empty() {
            return std::mem::replace(head, next);
        }
        let link = &mut self.older[current % WINDOW];
        if FILTER {
            // Short streams leave 16 bits for a two-byte prefix filter.
            // A miss skips this search, but later searches still need the link
            // to count hash collisions against their exact depth budget.
            let mask = (1u32 << (16 + (bytes[0] & 15))) | (1u32 << (16 + (bytes[1] & 15)));
            let seen = *head & 0xffff_0000;
            *link = *head & 0xffff;
            *head = seen | mask | next;
            if seen & mask != mask {
                return 0;
            }
        } else {
            *link = std::mem::replace(head, next);
        }
        *link
    }

    fn longest(
        &mut self,
        input: &[u8],
        current: usize,
        bytes: [u8; MIN_MATCH],
    ) -> Option<(usize, usize)> {
        let mut candidate = self.remember(current, bytes);
        let mut best = 0;
        let mut distance = 0;
        for _ in 0..self.depth {
            if candidate == 0 {
                break;
            }
            let previous = candidate as usize - 1;
            let offset = current - previous;
            if offset > WINDOW {
                break;
            }
            // A tie keeps the nearer match. Reaching the end breaks the loop below.
            if input[previous + best] == input[current + best]
                && input[previous..previous + MIN_MATCH] == bytes
            {
                let length = match_length(input, previous, current);
                if length > best {
                    best = length;
                    distance = offset;
                    if best == MAX_MATCH || current + best == input.len() {
                        break;
                    }
                }
            }
            if offset == WINDOW || (!FILTER && self.older.is_empty()) {
                break;
            }
            candidate = self.older[previous % WINDOW];
        }
        (best > 0).then_some((best, distance))
    }
}

// Sampling bounds the failed search cost on high-entropy rasters.
fn has_short_repeats(input: &[u8]) -> bool {
    const SAMPLE: usize = 512;
    let last = input.len() - SAMPLE;
    for offset in [0, last / 2, last] {
        let mut seen = [0_u64; 256];
        for bytes in input[offset..offset + SAMPLE].windows(MIN_MATCH) {
            let bytes = *bytes.first_chunk::<MIN_MATCH>().expect("sample window");
            let value = u64::from(u32::from_le_bytes(bytes)) + 1;
            let position = hash(bytes, 24);
            if std::mem::replace(&mut seen[position], value) == value {
                return true;
            }
        }
    }
    false
}

fn hash(bytes: [u8; MIN_MATCH], shift: u32) -> usize {
    (u32::from_le_bytes(bytes).wrapping_mul(0x9e37_79b1) >> shift) as usize
}

fn match_length(input: &[u8], previous: usize, current: usize) -> usize {
    let limit = (input.len() - current).min(MAX_MATCH);
    let earlier = &input[previous + MIN_MATCH..previous + limit];
    let later = &input[current + MIN_MATCH..current + limit];
    let mut length = MIN_MATCH;
    let left = earlier.chunks_exact(8);
    let right = later.chunks_exact(8);
    for (a, b) in left.clone().zip(right.clone()) {
        let diff = u64::from_le_bytes(a.try_into().expect("eight-byte chunk"))
            ^ u64::from_le_bytes(b.try_into().expect("eight-byte chunk"));
        if diff != 0 {
            return length + diff.trailing_zeros() as usize / 8;
        }
        length += 8;
    }
    length
        + left
            .remainder()
            .iter()
            .zip(right.remainder())
            .take_while(|(a, b)| a == b)
            .count()
}

const fn length_codes() -> [u8; MAX_MATCH + 1] {
    let mut codes = [0; MAX_MATCH + 1];
    let mut length = 3;
    let mut code = 0;
    while length <= MAX_MATCH {
        if code + 1 < LENGTHS.len() && length == LENGTHS[code + 1] {
            code += 1;
        }
        codes[length] = code as u8;
        length += 1;
    }
    codes
}
const LENGTH_CODES: [u8; MAX_MATCH + 1] = length_codes();

const fn reverse_bits(value: u16, width: u8) -> u16 {
    let mut input = value;
    let mut output = 0u16;
    let mut remaining = width;
    while remaining > 0 {
        output = (output << 1) | (input & 1);
        input >>= 1;
        remaining -= 1;
    }
    output
}

const fn fixed_symbol_table() -> ([u16; 288], [u8; 288]) {
    let mut codes = [0u16; 288];
    let mut widths = [0u8; 288];
    let mut value = 0usize;
    while value < 288 {
        let (code, width) = if value <= 143 {
            ((0x30 + value) as u16, 8)
        } else if value <= 255 {
            ((0x190 + value - 144) as u16, 9)
        } else if value <= 279 {
            ((value - 256) as u16, 7)
        } else {
            ((0xc0 + value - 280) as u16, 8)
        };
        codes[value] = reverse_bits(code, width);
        widths[value] = width;
        value += 1;
    }
    (codes, widths)
}

const FIXED_SYMBOL_CODES: [u16; 288] = fixed_symbol_table().0;
const FIXED_SYMBOL_WIDTHS: [u8; 288] = fixed_symbol_table().1;

const fn distance_symbol_table() -> [u16; 30] {
    let mut codes = [0u16; 30];
    let mut code = 0usize;
    while code < 30 {
        codes[code] = reverse_bits(code as u16, 5);
        code += 1;
    }
    codes
}

const DISTANCE_SYMBOL_CODES: [u16; 30] = distance_symbol_table();

struct BitWriter {
    output: Vec<u8>,
    pending: u64,
    bits: u8,
}

impl BitWriter {
    #[inline(always)]
    fn write(&mut self, value: u16, count: u8) {
        self.pending |= u64::from(value) << self.bits;
        self.bits += count;
        if self.bits >= 32 {
            self.output
                .extend_from_slice(&(self.pending as u32).to_le_bytes());
            self.pending >>= 32;
            self.bits -= 32;
        }
    }

    #[inline(always)]
    fn symbol(&mut self, value: usize) {
        self.write(FIXED_SYMBOL_CODES[value], FIXED_SYMBOL_WIDTHS[value]);
    }

    #[inline(always)]
    fn write_match(&mut self, length: usize, distance: usize) {
        let index = usize::from(LENGTH_CODES[length]);
        self.symbol(257 + index);
        self.write((length - LENGTHS[index]) as u16, LENGTH_EXTRA[index]);

        let offset = distance - 1;
        let code = if offset < 4 {
            offset
        } else {
            let high_bit = offset.ilog2();
            (2 * high_bit) as usize + (offset >> (high_bit - 1) & 1)
        };
        self.write(DISTANCE_SYMBOL_CODES[code], 5);
        let extra = (code as u8 / 2).saturating_sub(1);
        self.write((distance - DISTANCES[code]) as u16, extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deflate::{InflateError, OutputSize, inflate_zlib};

    #[test]
    fn fixed_stream_preserves_unaligned_literals_and_maximum_match() {
        let mut input = [0, 144, 255, 1, 2, 3, 4, 5].repeat(34);
        input.extend([4, 3, 2, 1]);
        assert_eq!(
            encode_zlib_level(&input, 9),
            [
                120, 218, 99, 152, 240, 159, 145, 137, 153, 133, 117, 148, 134, 132, 3, 11, 51, 19,
                35, 0, 142, 142, 55, 7
            ]
        );
    }

    #[test]
    fn random_tails_follow_compressed_empty_and_stored_text() {
        let random: Vec<u8> = (0..70_000_u32)
            .map(|n| (n.wrapping_mul(0x9e37_79b1) >> 13) as u8)
            .collect();
        for text in [
            &b"/dup 1 /A put\n".repeat(90)[..],
            b"ab",
            b"",
            &random[..66_000],
        ] {
            for tail in [1, 7, 65_535, 65_536, 70_000] {
                let input = [text, &random[..tail]].concat();
                for level in [1, 9] {
                    let encoded = encode_zlib_with_random_tail(&input, text.len(), level);
                    let size = OutputSize::exact(input.len());
                    assert_eq!(inflate_zlib(&encoded, size, false).unwrap(), input);
                    assert!(encoded.len() <= input.len() + 40);
                }
            }
        }
    }

    #[test]
    fn random_and_repeated_streams_respect_block_and_output_limits() {
        let mut seed = 1u32;
        let noise = (0..=2 * STORED_BLOCK)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect::<Vec<_>>();
        let mut repeated = noise.clone();
        repeated[WINDOW..].fill(42);
        repeated[WINDOW..WINDOW + MAX_MATCH].copy_from_slice(&noise[..MAX_MATCH]);
        for size in [
            0,
            3,
            4,
            255,
            256,
            257,
            258,
            259,
            WINDOW + MAX_MATCH,
            STORED_BLOCK,
            STORED_BLOCK + 1,
            noise.len(),
        ] {
            for input in [&noise[..size], &repeated[..size]] {
                for encoded in [encode_zlib(input), encode_zlib_level(input, 9)] {
                    assert_eq!(
                        inflate_zlib(&encoded, OutputSize::exact(size), false).unwrap(),
                        input
                    );
                    assert!(
                        inflate_zlib(
                            &encoded[..encoded.len() - 1],
                            OutputSize::bounded(usize::MAX),
                            false
                        )
                        .is_err()
                    );
                    if size > 0 {
                        assert!(matches!(
                            inflate_zlib(&encoded, OutputSize::bounded(size - 1), false),
                            Err(InflateError::Overrun)
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn collision_preserves_the_older_match_at_level_two() {
        let input = b"abcdBBAFCDCDabcdabcdabcdabcdabcdabcd";
        assert_eq!(
            encode_zlib_level(input, 2),
            [
                120, 94, 75, 76, 74, 78, 113, 114, 114, 116, 115, 118, 113, 118, 1, 177, 177, 97,
                0, 228, 68, 12, 224,
            ]
        );
    }

    #[test]
    fn streams_across_the_position_boundary_keep_their_output_limits() {
        let input = (0..=u16::MAX).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        for size in [WINDOW, input.len() - 1, input.len()] {
            for level in [1, 2, 9] {
                let encoded = encode_zlib_level(&input[..size], level);
                assert_eq!(
                    inflate_zlib(&encoded, OutputSize::exact(size), false).unwrap(),
                    input[..size]
                );
                assert!(matches!(
                    inflate_zlib(&encoded, OutputSize::bounded(size - 1), false),
                    Err(InflateError::Overrun)
                ));
            }
        }
    }
}
