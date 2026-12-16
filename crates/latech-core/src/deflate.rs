mod encoder;
pub(crate) use encoder::{encode_zlib, encode_zlib_level};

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

const TRUNCATED: InflateError = InflateError::Invalid("truncated zlib stream");

#[derive(Clone, Copy, Debug)]
pub(crate) enum InflateError {
    Invalid(&'static str),
    Header,
    Checksum,
    Overrun,
    Short,
    Allocation,
}

#[derive(Clone, Copy)]
pub(crate) struct OutputSize {
    minimum: usize,
    limit: usize,
}

impl OutputSize {
    pub(crate) const fn exact(length: usize) -> Self {
        Self {
            minimum: length,
            ..Self::bounded(length)
        }
    }

    pub(crate) const fn bounded(limit: usize) -> Self {
        Self { minimum: 0, limit }
    }
}

pub(crate) fn inflate_zlib(
    data: &[u8],
    size: OutputSize,
    allow_trailing: bool,
) -> Result<Vec<u8>, InflateError> {
    let limit = size.limit;
    let initial_capacity = if size.minimum == limit {
        limit
    } else {
        limit.min(8192)
    };
    let ([cmf, flags], deflate) = data.split_first_chunk::<2>().ok_or(TRUNCATED)?;
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || u16::from_be_bytes([*cmf, *flags]) % 31 != 0
        || flags & 32 != 0
    {
        return Err(InflateError::Header);
    }
    let window = 1 << ((cmf >> 4) + 8);
    let mut bits = Bits::new(deflate);
    let mut output = OutputBuffer::new(initial_capacity, limit)?;
    let mut fixed = None;
    loop {
        let last = bits.read(1)? != 0;
        match bits.read(2)? {
            0 => {
                let [a, b, na, nb] = *bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?;
                let length = u16::from_le_bytes([a, b]);
                if length != !u16::from_le_bytes([na, nb]) {
                    return Err(InflateError::Invalid("invalid stored DEFLATE block length"));
                }
                let length = usize::from(length);
                output.ensure(length)?;
                output.append(bits.aligned(length)?);
            }
            1 => {
                let (literals, distances) = fixed.get_or_insert_with(Huffman::fixed);
                decode_block(&mut bits, literals, distances, &mut output, window)?;
            }
            2 => {
                let (literals, distances) = dynamic_codes(&mut bits)?;
                decode_block(&mut bits, &literals, &distances, &mut output, window)?;
            }
            _ => return Err(InflateError::Invalid("reserved DEFLATE block type")),
        }
        if last {
            break;
        }
    }

    if output.position < size.minimum {
        return Err(InflateError::Short);
    }
    let expected_checksum = u32::from_be_bytes(*bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?);
    if adler32(&output.bytes[..output.position]) != expected_checksum {
        return Err(InflateError::Checksum);
    }
    if !allow_trailing && bits.offset != deflate.len() {
        return Err(InflateError::Invalid("trailing bytes after zlib stream"));
    }
    let mut bytes = output.bytes;
    bytes.truncate(output.position);
    Ok(bytes)
}

struct OutputBuffer {
    bytes: Vec<u8>,
    position: usize,
    limit: usize,
}

impl OutputBuffer {
    fn new(initial_capacity: usize, limit: usize) -> Result<Self, InflateError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(initial_capacity)
            .map_err(|_| InflateError::Allocation)?;
        bytes.resize(initial_capacity, 0);
        Ok(Self {
            bytes,
            position: 0,
            limit,
        })
    }

    #[inline(always)]
    fn ensure(&mut self, additional: usize) -> Result<(), InflateError> {
        if additional > self.limit - self.position {
            return Err(InflateError::Overrun);
        }
        if additional > self.bytes.len() - self.position {
            self.grow(additional)?;
        }
        Ok(())
    }

    #[cold]
    fn grow(&mut self, additional: usize) -> Result<(), InflateError> {
        let capacity = self
            .bytes
            .len()
            .saturating_mul(2)
            .max(self.position + additional)
            .min(self.limit);
        self.bytes
            .try_reserve_exact(capacity - self.bytes.len())
            .map_err(|_| InflateError::Allocation)?;
        self.bytes.resize(capacity, 0);
        Ok(())
    }

    #[inline(always)]
    fn literal(&mut self, byte: u8) -> Result<(), InflateError> {
        self.ensure(1)?;
        self.bytes[self.position] = byte;
        self.position += 1;
        Ok(())
    }

    #[inline(always)]
    fn append(&mut self, data: &[u8]) {
        let end = self.position + data.len();
        self.bytes[self.position..end].copy_from_slice(data);
        self.position = end;
    }

    #[inline(always)]
    fn copy_match(&mut self, distance: usize, length: usize) -> Result<(), InflateError> {
        self.ensure(length)?;
        let start = self.position - distance;
        let destination = self.position;
        if distance >= length {
            self.bytes.copy_within(start..start + length, destination);
        } else if distance == 1 {
            let value = self.bytes[start];
            self.bytes[destination..destination + length].fill(value);
        } else {
            self.bytes.copy_within(start..start + distance, destination);
            let mut produced = distance;
            let mut remaining = length - distance;
            while remaining > 0 {
                let chunk = produced.min(remaining);
                self.bytes
                    .copy_within(destination..destination + chunk, destination + produced);
                produced += chunk;
                remaining -= chunk;
            }
        }
        self.position += length;
        Ok(())
    }
}

fn decode_block(
    bits: &mut Bits<'_>,
    literals: &Huffman,
    distances: &Huffman,
    output: &mut OutputBuffer,
    window: usize,
) -> Result<(), InflateError> {
    loop {
        match literals.symbol(bits)? {
            byte @ 0..END_OF_BLOCK => output.literal(byte as u8)?,
            END_OF_BLOCK => return Ok(()),
            length_code @ 257..=285 => {
                let index = length_code - 257;
                let length = LENGTHS[index] + bits.read(LENGTH_EXTRA[index])?;
                let distance_code = distances.symbol(bits)?;
                let base = DISTANCES
                    .get(distance_code)
                    .ok_or(InflateError::Invalid("reserved DEFLATE distance code"))?;
                let extra = (distance_code as u8 / 2).saturating_sub(1);
                let distance = base + bits.read(extra)?;
                if distance > output.position || distance > window {
                    return Err(InflateError::Invalid(
                        "DEFLATE distance exceeds the available window",
                    ));
                }
                output.copy_match(distance, length)?;
            }
            _ => {
                return Err(InflateError::Invalid(
                    "reserved DEFLATE literal/length code",
                ));
            }
        }
    }
}

fn dynamic_codes(bits: &mut Bits<'_>) -> Result<(Huffman, Huffman), InflateError> {
    let literals = bits.read(5)? + 257;
    let distances = bits.read(5)? + 1;
    let length_codes = bits.read(4)? + 4;
    if literals > 286 {
        return Err(InflateError::Invalid(
            "too many DEFLATE literal/length codes",
        ));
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
            _ => return Err(InflateError::Invalid("invalid DEFLATE code length repeat")),
        };
        let end = offset + count;
        lengths
            .get_mut(offset..end)
            .ok_or(InflateError::Invalid(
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
    fn new(lengths: &[u8], alphabet: Alphabet) -> Result<Self, InflateError> {
        let mut table = Self {
            prefixes: [0; PREFIX_SIZE],
            counts: [0; MAX_CODE_BITS + 1],
            first_code: [0; MAX_CODE_BITS + 1],
            first_symbol: [0; MAX_CODE_BITS + 1],
            symbols: [0; 288],
            longest: 0,
        };
        if alphabet == Alphabet::Literals && lengths[END_OF_BLOCK] == 0 {
            return Err(InflateError::Invalid("DEFLATE has no end-of-block code"));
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
                return Err(InflateError::Invalid("oversubscribed DEFLATE Huffman code"));
            }
            table.first_code[length] =
                (table.first_code[length - 1] + table.counts[length - 1]) << 1;
            table.first_symbol[length] = table.first_symbol[length - 1] + table.counts[length - 1];
        }
        if remaining != 0 && (table.longest != 1 || alphabet == Alphabet::CodeLengths) {
            return Err(InflateError::Invalid("incomplete DEFLATE Huffman code"));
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

    #[inline(always)]
    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, InflateError> {
        bits.fill(PREFIX_BITS);
        let prefix = bits.buffer as usize & (PREFIX_SIZE - 1);
        let entry = self.prefixes[prefix];
        if entry != 0 {
            bits.skip((entry & 15) as u8)?;
            return Ok(usize::from(entry >> 4));
        }
        self.symbol_slow(bits, prefix)
    }

    #[cold]
    #[inline(never)]
    fn symbol_slow(&self, bits: &mut Bits<'_>, prefix: usize) -> Result<usize, InflateError> {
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
        Err(InflateError::Invalid("invalid DEFLATE Huffman symbol"))
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    offset: usize,
    buffer: u64,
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

    #[inline(always)]
    fn fill(&mut self, count: u8) {
        while self.count < count {
            if self.count <= 32 && self.offset + 4 <= self.bytes.len() {
                let bytes = &self.bytes[self.offset..self.offset + 4];
                let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                self.buffer |= u64::from(word) << self.count;
                self.offset += 4;
                self.count += 32;
            } else {
                let Some(&next) = self.bytes.get(self.offset) else {
                    break;
                };
                self.offset += 1;
                self.buffer |= u64::from(next) << self.count;
                self.count += 8;
            }
        }
    }

    fn skip(&mut self, count: u8) -> Result<(), InflateError> {
        if count > self.count {
            return Err(TRUNCATED);
        }
        self.buffer >>= count;
        self.count -= count;
        Ok(())
    }

    fn read(&mut self, count: u8) -> Result<usize, InflateError> {
        self.fill(count);
        let result = self.buffer & ((1_u64 << count) - 1);
        self.skip(count)?;
        Ok(result as usize)
    }

    fn aligned(&mut self, count: usize) -> Result<&'a [u8], InflateError> {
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

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for block in data.chunks(5552) {
        for &byte in block {
            a += u32::from(byte);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}
