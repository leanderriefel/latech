use super::{PngError, adler32};

const PREFIX_BITS: u8 = 9;
const PREFIX_SIZE: usize = 1 << PREFIX_BITS;
const MAX_CODE_BITS: usize = 15;
const END_OF_BLOCK: usize = 256;
const LENGTHS: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCES: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const TRUNCATED: PngError = PngError::Invalid("truncated zlib stream");
const OVERRUN: PngError = PngError::Invalid("inflated PNG data exceeds the scanline size");

pub(super) fn inflate_zlib(data: &[u8], expected: usize) -> Result<Vec<u8>, PngError> {
    let ([cmf, flags], deflate) = data.split_first_chunk::<2>().ok_or(TRUNCATED)?;
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || u16::from_be_bytes([*cmf, *flags]) % 31 != 0
        || flags & 32 != 0
    {
        return Err(PngError::Invalid("invalid PNG zlib header"));
    }
    let window = 1 << ((cmf >> 4) + 8);
    let mut bits = Bits::new(deflate);
    let mut output = Vec::new();
    output
        .try_reserve_exact(expected)
        .map_err(|_| PngError::Limit("cannot allocate PNG scanlines"))?;
    let mut fixed = None;
    loop {
        let last = bits.read(1)? != 0;
        match bits.read(2)? {
            0 => {
                let [a, b, na, nb] = *bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?;
                let length = u16::from_le_bytes([a, b]);
                if length != !u16::from_le_bytes([na, nb]) {
                    return Err(PngError::Invalid("invalid stored DEFLATE block length"));
                }
                let length = usize::from(length);
                if length > expected - output.len() {
                    return Err(OVERRUN);
                }
                output.extend_from_slice(bits.aligned(length)?);
            }
            1 => {
                let (literals, distances) = fixed.get_or_insert_with(Huffman::fixed);
                decode_block(
                    &mut bits,
                    literals,
                    distances,
                    &mut output,
                    expected,
                    window,
                )?;
            }
            2 => {
                let (literals, distances) = dynamic_codes(&mut bits)?;
                decode_block(
                    &mut bits,
                    &literals,
                    &distances,
                    &mut output,
                    expected,
                    window,
                )?;
            }
            _ => return Err(PngError::Invalid("reserved DEFLATE block type")),
        }
        if last {
            break;
        }
    }

    if output.len() != expected {
        return Err(PngError::Invalid(
            "inflated PNG data is shorter than its scanlines",
        ));
    }
    let expected_checksum = u32::from_be_bytes(*bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?);
    if adler32(&output) != expected_checksum {
        return Err(PngError::Invalid("PNG zlib Adler-32 mismatch"));
    }
    // PNG permits unused bytes following the zlib stream in the final IDAT.
    Ok(output)
}

fn decode_block(
    bits: &mut Bits<'_>,
    literals: &Huffman,
    distances: &Huffman,
    output: &mut Vec<u8>,
    expected: usize,
    window: usize,
) -> Result<(), PngError> {
    loop {
        match literals.symbol(bits)? {
            byte @ 0..END_OF_BLOCK => {
                if output.len() == expected {
                    return Err(OVERRUN);
                }
                output.push(byte as u8);
            }
            END_OF_BLOCK => return Ok(()),
            length_code @ 257..=285 => {
                let index = length_code - 257;
                let length = LENGTHS[index] + bits.read(LENGTH_EXTRA[index])?;
                let distance_code = distances.symbol(bits)?;
                let base = DISTANCES
                    .get(distance_code)
                    .ok_or(PngError::Invalid("reserved DEFLATE distance code"))?;
                let extra = (distance_code as u8 / 2).saturating_sub(1);
                let distance = base + bits.read(extra)?;
                if distance > output.len() || distance > window {
                    return Err(PngError::Invalid(
                        "DEFLATE distance exceeds the available window",
                    ));
                }
                if length > expected - output.len() {
                    return Err(OVERRUN);
                }
                let start = output.len() - distance;
                if distance >= length {
                    output.extend_from_within(start..start + length);
                } else if distance == 1 {
                    output.resize(output.len() + length, output[start]);
                } else {
                    for index in start..start + length {
                        output.push(output[index]);
                    }
                }
            }
            _ => return Err(PngError::Invalid("reserved DEFLATE literal/length code")),
        }
    }
}

fn dynamic_codes(bits: &mut Bits<'_>) -> Result<(Huffman, Huffman), PngError> {
    let literals = bits.read(5)? + 257;
    let distances = bits.read(5)? + 1;
    let length_codes = bits.read(4)? + 4;
    if literals > 286 {
        return Err(PngError::Invalid("too many DEFLATE literal/length codes"));
    }
    let mut lengths = [0; 19];
    for &index in &CODE_LENGTH_ORDER[..length_codes] {
        lengths[index] = bits.read(3)? as u8;
    }
    let code_lengths = Huffman::new(&lengths, Alphabet::CodeLengths)?;
    let mut lengths = [0; 286 + 32];
    let lengths = &mut lengths[..literals + distances];
    let mut offset = 0;
    while offset < lengths.len() {
        let (length, count) = match code_lengths.symbol(bits)? {
            length @ 0..=15 => (length as u8, 1),
            16 if offset != 0 => (lengths[offset - 1], bits.read(2)? + 3),
            17 => (0, bits.read(3)? + 3),
            18 => (0, bits.read(7)? + 11),
            _ => return Err(PngError::Invalid("invalid DEFLATE code length repeat")),
        };
        let end = offset + count;
        lengths
            .get_mut(offset..end)
            .ok_or(PngError::Invalid(
                "DEFLATE code length repeat exceeds its alphabet",
            ))?
            .fill(length);
        offset = end;
    }
    let (literals, distances) = lengths.split_at(literals);
    Ok((
        Huffman::new(literals, Alphabet::Literals)?,
        Huffman::new(distances, Alphabet::Distances)?,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    CodeLengths,
    Literals,
    Distances,
}

struct Huffman {
    prefixes: [u16; PREFIX_SIZE],
    counts: [u16; MAX_CODE_BITS + 1],
    first_code: [u16; MAX_CODE_BITS + 1],
    first_symbol: [u16; MAX_CODE_BITS + 1],
    symbols: [u16; 288],
    longest: usize,
}

impl Huffman {
    fn new(lengths: &[u8], alphabet: Alphabet) -> Result<Self, PngError> {
        let mut table = Self {
            prefixes: [0; PREFIX_SIZE],
            counts: [0; MAX_CODE_BITS + 1],
            first_code: [0; MAX_CODE_BITS + 1],
            first_symbol: [0; MAX_CODE_BITS + 1],
            symbols: [0; 288],
            longest: 0,
        };
        if alphabet == Alphabet::Literals && lengths[END_OF_BLOCK] == 0 {
            return Err(PngError::Invalid("DEFLATE has no end-of-block code"));
        }
        for &length in lengths {
            if length != 0 {
                let length = usize::from(length);
                table.counts[length] += 1;
                table.longest = table.longest.max(length);
            }
        }
        if table.longest == 0 && alphabet == Alphabet::Distances {
            return Ok(table);
        }
        let mut remaining = 1_i32;
        for length in 1..=table.longest {
            let count = table.counts[length];
            remaining = remaining * 2 - i32::from(count);
            if remaining < 0 {
                return Err(PngError::Invalid("oversubscribed DEFLATE Huffman code"));
            }
            table.first_code[length] =
                (table.first_code[length - 1] + table.counts[length - 1]) << 1;
            table.first_symbol[length] = table.first_symbol[length - 1] + table.counts[length - 1];
        }
        if remaining != 0 && (table.longest != 1 || alphabet == Alphabet::CodeLengths) {
            return Err(PngError::Invalid("incomplete DEFLATE Huffman code"));
        }

        let mut next = table.first_symbol;
        for (symbol, &length) in lengths.iter().enumerate() {
            if length == 0 {
                continue;
            }
            let symbol = symbol as u16;
            let index = usize::from(length);
            let position = next[index];
            next[index] += 1;
            table.symbols[usize::from(position)] = symbol;
            if length <= PREFIX_BITS {
                let code = table.first_code[index] + position - table.first_symbol[index];
                let reversed = usize::from(code.reverse_bits() >> (16 - length));
                let entry = (symbol << 4) | u16::from(length);
                for prefix in (reversed..PREFIX_SIZE).step_by(1 << length) {
                    table.prefixes[prefix] = entry;
                }
            }
        }
        Ok(table)
    }

    fn fixed() -> (Self, Self) {
        let mut literals = [8; 288];
        literals[144..256].fill(9);
        literals[256..280].fill(7);
        (
            Self::new(&literals, Alphabet::Literals).expect("fixed literal code"),
            Self::new(&[5; 32], Alphabet::Distances).expect("fixed distance code"),
        )
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, PngError> {
        bits.fill(PREFIX_BITS);
        let prefix = bits.buffer as usize & (PREFIX_SIZE - 1);
        let entry = self.prefixes[prefix];
        if entry != 0 {
            bits.skip((entry & 15) as u8)?;
            return Ok(usize::from(entry >> 4));
        }

        let mut code = (prefix as u16).reverse_bits() >> (16 - PREFIX_BITS);
        if self.longest > usize::from(PREFIX_BITS) {
            bits.skip(PREFIX_BITS)?;
        }
        for length in usize::from(PREFIX_BITS) + 1..=self.longest {
            code = (code << 1) | bits.read(1)? as u16;
            let index = code.wrapping_sub(self.first_code[length]);
            if index < self.counts[length] {
                return Ok(usize::from(
                    self.symbols[usize::from(self.first_symbol[length] + index)],
                ));
            }
        }
        Err(PngError::Invalid("invalid DEFLATE Huffman symbol"))
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    offset: usize,
    buffer: u32,
    count: u8,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            buffer: 0,
            count: 0,
        }
    }

    fn fill(&mut self, count: u8) {
        while self.count < count {
            let Some(&next) = self.bytes.get(self.offset) else {
                break;
            };
            self.offset += 1;
            self.buffer |= u32::from(next) << self.count;
            self.count += 8;
        }
    }

    fn skip(&mut self, count: u8) -> Result<(), PngError> {
        if count > self.count {
            return Err(TRUNCATED);
        }
        self.buffer >>= count;
        self.count -= count;
        Ok(())
    }

    fn read(&mut self, count: u8) -> Result<usize, PngError> {
        self.fill(count);
        let result = self.buffer & ((1 << count) - 1);
        self.skip(count)?;
        Ok(result as usize)
    }

    fn aligned(&mut self, count: usize) -> Result<&'a [u8], PngError> {
        // Huffman lookahead can already hold bytes past the next byte boundary.
        self.offset -= usize::from(self.count / 8);
        self.count = 0;
        self.buffer = 0;
        let end = self.offset + count;
        let bytes = self.bytes.get(self.offset..end).ok_or(TRUNCATED)?;
        self.offset = end;
        Ok(bytes)
    }
}
