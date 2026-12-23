mod encoder;
pub(crate) use encoder::{encode_zlib, encode_zlib_level, encode_zlib_with_random_tail};

use std::sync::OnceLock;

const LIT_PREFIX_BITS: u8 = 10;
const LIT_PREFIX_SIZE: usize = 1 << LIT_PREFIX_BITS;
// Power-of-two size lets the hot loop mask indices and elide bounds checks.
// RFC 1951 max primary + subtable entries for 286 lit/len symbols at root=10 is < 1400.
const LIT_TABLE_SIZE: usize = 2048;
const LIT_TABLE_MASK: usize = LIT_TABLE_SIZE - 1;

const DIST_PREFIX_BITS: u8 = 9;
const DIST_PREFIX_SIZE: usize = 1 << DIST_PREFIX_BITS;
// RFC 1951 max primary + subtable entries for 32 distance symbols at root=9 is < 800.
const DIST_TABLE_SIZE: usize = 1024;
const DIST_TABLE_MASK: usize = DIST_TABLE_SIZE - 1;

const CODE_LEN_BITS: u8 = 7;
const CODE_LEN_SIZE: usize = 1 << CODE_LEN_BITS;

const MAX_CODE_BITS: usize = 15;
const END_OF_BLOCK: usize = 256;

// Fast-loop output slack: 1 extra literal + max 258-byte match + 16-byte copy overshoot.
const FAST_SLACK: usize = 280;
const WINDOW_SIZE: usize = 32_768;
const VALIDATE_FLUSH_AT: usize = 65_536;
const VALIDATE_BUF_SIZE: usize = VALIDATE_FLUSH_AT + FAST_SLACK;

const FLAG_LITERAL: u32 = 1 << 31;
const FLAG_LENGTH: u32 = 1 << 30;
const FLAG_SUBTABLE: u32 = 1 << 29;
const FLAG_EOB: u32 = 1 << 28;
const FLAG_DIST_SUBTABLE: u32 = 1 << 31;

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

pub(crate) struct InflateScratch {
    literals: LitLenTable,
    distances: DistTable,
    window: Vec<u8>,
}

impl InflateScratch {
    pub(crate) fn new() -> Self {
        Self {
            literals: LitLenTable::empty(),
            distances: DistTable::empty(),
            window: Vec::new(),
        }
    }

    fn ensure_window(&mut self) -> Result<&mut Vec<u8>, InflateError> {
        if self.window.len() < VALIDATE_BUF_SIZE {
            self.window
                .try_reserve_exact(VALIDATE_BUF_SIZE - self.window.len())
                .map_err(|_| InflateError::Allocation)?;
            self.window.resize(VALIDATE_BUF_SIZE, 0);
        }
        Ok(&mut self.window)
    }
}

pub(crate) fn inflate_zlib(
    data: &[u8],
    size: OutputSize,
    allow_trailing: bool,
) -> Result<Vec<u8>, InflateError> {
    let (bytes, consumed) = inflate_zlib_prefix(data, size)?;
    if !allow_trailing && consumed != data.len() {
        return Err(InflateError::Invalid("trailing bytes after zlib stream"));
    }
    Ok(bytes)
}

/// Decode a stream that may have trailing bytes, also returning its own length.
pub(crate) fn inflate_zlib_prefix(
    data: &[u8],
    size: OutputSize,
) -> Result<(Vec<u8>, usize), InflateError> {
    let mut literals = LitLenTable::empty();
    let mut distances = DistTable::empty();
    inflate_zlib_tables(data, size, &mut literals, &mut distances)
}

pub(crate) fn inflate_zlib_with_scratch(
    data: &[u8],
    size: OutputSize,
    allow_trailing: bool,
    scratch: &mut InflateScratch,
) -> Result<Vec<u8>, InflateError> {
    let (bytes, consumed) =
        inflate_zlib_tables(data, size, &mut scratch.literals, &mut scratch.distances)?;
    if !allow_trailing && consumed != data.len() {
        return Err(InflateError::Invalid("trailing bytes after zlib stream"));
    }
    Ok(bytes)
}

pub(crate) fn validate_zlib(
    data: &[u8],
    size: OutputSize,
    allow_trailing: bool,
    scratch: &mut InflateScratch,
) -> Result<usize, InflateError> {
    let (total, consumed) = stream_zlib(data, size, scratch, &mut |_| {})?;
    if !allow_trailing && consumed != data.len() {
        return Err(InflateError::Invalid("trailing bytes after zlib stream"));
    }
    Ok(total)
}

/// Validate a stream that may have trailing bytes, passing its output to the
/// observer in order. The output is only trustworthy after this succeeds.
/// Returns the length of the zlib stream.
pub(crate) fn observe_zlib(
    data: &[u8],
    size: OutputSize,
    scratch: &mut InflateScratch,
    mut observer: impl FnMut(&[u8]),
) -> Result<usize, InflateError> {
    stream_zlib(data, size, scratch, &mut observer).map(|(_, consumed)| consumed)
}

fn stream_zlib(
    data: &[u8],
    size: OutputSize,
    scratch: &mut InflateScratch,
    observer: &mut dyn FnMut(&[u8]),
) -> Result<(usize, usize), InflateError> {
    let (deflate, window) = parse_zlib_header(data)?;
    scratch.ensure_window()?;
    let mut bits = Bits::new(deflate);
    let mut sink = WindowSink {
        bytes: &mut scratch.window,
        pos: 0,
        flushed: 0,
        limit: size.limit,
        adler: Adler32::new(),
        observer,
    };
    decode_blocks(
        &mut bits,
        &mut scratch.literals,
        &mut scratch.distances,
        &mut sink,
        window,
    )?;
    let total = sink.total_written();
    if total < size.minimum {
        return Err(InflateError::Short);
    }
    let expected_checksum = u32::from_be_bytes(*bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?);
    let pending = &sink.bytes[..sink.pos];
    sink.adler.update(pending);
    (sink.observer)(pending);
    if sink.adler.finish() != expected_checksum {
        return Err(InflateError::Checksum);
    }
    Ok((total, data.len() - deflate.len() + bits.offset))
}

fn inflate_zlib_tables(
    data: &[u8],
    size: OutputSize,
    literals: &mut LitLenTable,
    distances: &mut DistTable,
) -> Result<(Vec<u8>, usize), InflateError> {
    let (deflate, window) = parse_zlib_header(data)?;
    let limit = size.limit;
    let initial_capacity = if size.minimum == limit {
        limit
    } else {
        deflate.len().saturating_mul(4).clamp(512, 8192).min(limit)
    };
    let mut bits = Bits::new(deflate);
    let mut output = OutputBuffer::new(initial_capacity, limit)?;
    decode_blocks(&mut bits, literals, distances, &mut output, window)?;

    if output.position < size.minimum {
        return Err(InflateError::Short);
    }
    let expected_checksum = u32::from_be_bytes(*bits.aligned(4)?.first_chunk().ok_or(TRUNCATED)?);
    if adler32(&output.bytes[..output.position]) != expected_checksum {
        return Err(InflateError::Checksum);
    }
    let mut bytes = output.bytes;
    bytes.truncate(output.position);
    Ok((bytes, data.len() - deflate.len() + bits.offset))
}

fn parse_zlib_header(data: &[u8]) -> Result<(&[u8], usize), InflateError> {
    let ([cmf, flags], deflate) = data.split_first_chunk::<2>().ok_or(TRUNCATED)?;
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || u16::from_be_bytes([*cmf, *flags]) % 31 != 0
        || flags & 32 != 0
    {
        return Err(InflateError::Header);
    }
    let window = 1 << ((cmf >> 4) + 8);
    Ok((deflate, window))
}

fn decode_blocks<S: InflateSink>(
    bits: &mut Bits<'_>,
    literals: &mut LitLenTable,
    distances: &mut DistTable,
    sink: &mut S,
    window: usize,
) -> Result<(), InflateError> {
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
                sink.check_room(length)?;
                let raw = bits.aligned(length)?;
                sink.append_stored(raw)?;
            }
            1 => {
                let (fixed_lit, fixed_dist) = fixed_tables();
                decode_block(bits, fixed_lit, fixed_dist, sink, window)?;
            }
            2 => {
                dynamic_codes(bits, literals, distances)?;
                decode_block(bits, literals, distances, sink, window)?;
            }
            _ => return Err(InflateError::Invalid("reserved DEFLATE block type")),
        }
        if last {
            break;
        }
    }
    Ok(())
}

trait InflateSink {
    /// Returns a slice bounded by both buffer capacity and remaining stream limit, plus `pos`.
    fn fast_slice(&mut self) -> (&mut [u8], usize);
    fn set_pos(&mut self, pos: usize);
    fn check_room(&mut self, additional: usize) -> Result<(), InflateError>;
    fn append_stored(&mut self, data: &[u8]) -> Result<(), InflateError>;
    fn literal(&mut self, byte: u8) -> Result<(), InflateError>;
    fn copy_match(&mut self, distance: usize, length: usize) -> Result<(), InflateError>;
    fn available_history(&self) -> usize;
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
}

impl InflateSink for OutputBuffer {
    #[inline(always)]
    fn fast_slice(&mut self) -> (&mut [u8], usize) {
        (&mut self.bytes, self.position)
    }

    #[inline(always)]
    fn set_pos(&mut self, pos: usize) {
        self.position = pos;
    }

    #[inline(always)]
    fn check_room(&mut self, additional: usize) -> Result<(), InflateError> {
        self.ensure(additional)
    }

    #[inline(always)]
    fn append_stored(&mut self, data: &[u8]) -> Result<(), InflateError> {
        let end = self.position + data.len();
        self.bytes[self.position..end].copy_from_slice(data);
        self.position = end;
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
    fn copy_match(&mut self, distance: usize, length: usize) -> Result<(), InflateError> {
        self.ensure(length)?;
        copy_match_slice(&mut self.bytes, self.position, distance, length);
        self.position += length;
        Ok(())
    }

    #[inline(always)]
    fn available_history(&self) -> usize {
        self.position
    }
}

struct WindowSink<'a> {
    bytes: &'a mut [u8],
    pos: usize,
    flushed: usize,
    limit: usize,
    adler: Adler32,
    observer: &'a mut dyn FnMut(&[u8]),
}

impl WindowSink<'_> {
    #[inline(always)]
    fn total_written(&self) -> usize {
        self.flushed + self.pos
    }

    #[cold]
    fn flush_window(&mut self) {
        if self.pos > WINDOW_SIZE {
            let flush_len = self.pos - WINDOW_SIZE;
            self.adler.update(&self.bytes[..flush_len]);
            (self.observer)(&self.bytes[..flush_len]);
            self.bytes.copy_within(flush_len..self.pos, 0);
            self.flushed += flush_len;
            self.pos = WINDOW_SIZE;
        }
    }

    #[inline(always)]
    fn ensure_space(&mut self, additional: usize) -> Result<(), InflateError> {
        if additional > self.limit - self.total_written() {
            return Err(InflateError::Overrun);
        }
        if self.pos + additional > VALIDATE_FLUSH_AT {
            self.flush_window();
        }
        Ok(())
    }
}

impl InflateSink for WindowSink<'_> {
    #[inline(always)]
    fn fast_slice(&mut self) -> (&mut [u8], usize) {
        let remaining_limit = self.limit - self.flushed;
        let cap = self.bytes.len().min(remaining_limit);
        (&mut self.bytes[..cap], self.pos)
    }

    #[inline(always)]
    fn set_pos(&mut self, pos: usize) {
        self.pos = pos;
    }

    #[inline(always)]
    fn check_room(&mut self, additional: usize) -> Result<(), InflateError> {
        if additional > self.limit - self.total_written() {
            return Err(InflateError::Overrun);
        }
        Ok(())
    }

    fn append_stored(&mut self, data: &[u8]) -> Result<(), InflateError> {
        if data.len() >= WINDOW_SIZE {
            self.adler.update(&self.bytes[..self.pos]);
            (self.observer)(&self.bytes[..self.pos]);
            let keep_from = data.len() - WINDOW_SIZE;
            self.adler.update(&data[..keep_from]);
            (self.observer)(&data[..keep_from]);
            self.bytes[..WINDOW_SIZE].copy_from_slice(&data[keep_from..]);
            self.flushed += self.pos + keep_from;
            self.pos = WINDOW_SIZE;
        } else {
            if self.pos + data.len() > VALIDATE_FLUSH_AT {
                self.flush_window();
            }
            let end = self.pos + data.len();
            self.bytes[self.pos..end].copy_from_slice(data);
            self.pos = end;
        }
        Ok(())
    }

    #[inline(always)]
    fn literal(&mut self, byte: u8) -> Result<(), InflateError> {
        self.ensure_space(1)?;
        self.bytes[self.pos] = byte;
        self.pos += 1;
        Ok(())
    }

    #[inline(always)]
    fn copy_match(&mut self, distance: usize, length: usize) -> Result<(), InflateError> {
        self.ensure_space(length)?;
        copy_match_slice(self.bytes, self.pos, distance, length);
        self.pos += length;
        Ok(())
    }

    #[inline(always)]
    fn available_history(&self) -> usize {
        self.pos
    }
}

#[inline(always)]
fn copy_match_slice(bytes: &mut [u8], destination: usize, distance: usize, length: usize) {
    let start = destination - distance;
    if distance >= length {
        bytes.copy_within(start..start + length, destination);
    } else if distance == 1 {
        let value = bytes[start];
        bytes[destination..destination + length].fill(value);
    } else {
        bytes.copy_within(start..start + distance, destination);
        let mut produced = distance;
        let mut remaining = length - distance;
        while remaining > 0 {
            let chunk = produced.min(remaining);
            bytes.copy_within(destination..destination + chunk, destination + produced);
            produced += chunk;
            remaining -= chunk;
        }
    }
}

#[inline(always)]
fn copy_match_fast(bytes: &mut [u8], destination: usize, distance: usize, length: usize) {
    let start = destination - distance;
    if distance >= 8 {
        if let (Some(src), Some(dst)) = (
            bytes.get(start..start + 8),
            bytes.get(destination..destination + 8),
        ) {
            let _ = dst;
            let chunk: [u8; 8] = src.try_into().unwrap();
            bytes[destination..destination + 8].copy_from_slice(&chunk);
            if length <= 8 {
                return;
            }
            let chunk2: [u8; 8] = bytes[start + 8..start + 16].try_into().unwrap();
            bytes[destination + 8..destination + 16].copy_from_slice(&chunk2);
            if length <= 16 {
                return;
            }
            if distance >= length {
                bytes.copy_within(start + 16..start + length, destination + 16);
            } else {
                let mut copied = 16;
                while copied < length {
                    let chunk: [u8; 8] = bytes[start + copied..start + copied + 8]
                        .try_into()
                        .unwrap();
                    bytes[destination + copied..destination + copied + 8].copy_from_slice(&chunk);
                    copied += 8;
                }
            }
            return;
        }
    } else if distance == 1 {
        let value = bytes[start];
        if length <= 8 {
            bytes[destination..destination + 8].copy_from_slice(&[value; 8]);
        } else if length <= 16 {
            bytes[destination..destination + 16].copy_from_slice(&[value; 16]);
        } else {
            bytes[destination..destination + length].fill(value);
        }
        return;
    } else if length <= 16 {
        for i in 0..length {
            bytes[destination + i] = bytes[start + i];
        }
        return;
    }
    copy_match_slice(bytes, destination, distance, length);
}

fn decode_block<S: InflateSink>(
    bits: &mut Bits<'_>,
    literals: &LitLenTable,
    distances: &DistTable,
    sink: &mut S,
    window: usize,
) -> Result<(), InflateError> {
    let input = bits.bytes;
    let lit_entries = &literals.entries;
    let lit_mask = literals.mask & LIT_TABLE_MASK;
    let dist_entries = &distances.entries;
    let dist_mask = distances.mask & DIST_TABLE_MASK;

    loop {
        if input.len() >= 8 {
            let in_fast_end = input.len() - 8;
            if bits.offset <= in_fast_end {
                let (out, mut out_pos) = sink.fast_slice();
                if out.len() > FAST_SLACK && out_pos + FAST_SLACK <= out.len() {
                    let out_fast_end = out.len() - FAST_SLACK;
                    let mut in_pos = bits.offset;
                    let mut bitbuf = bits.buffer;
                    let mut bitcnt = bits.count;
                    let mut hit_eob = false;
                    let mut error: Option<InflateError> = None;

                    while in_pos <= in_fast_end && out_pos <= out_fast_end {
                        // Branchless 64-bit refill leaves 56..=63 valid bits in `bitbuf`.
                        let word =
                            u64::from_le_bytes(input[in_pos..in_pos + 8].try_into().unwrap());
                        bitbuf |= word << bitcnt;
                        in_pos += usize::from((63 - bitcnt) >> 3);
                        bitcnt |= 56;

                        let mut entry =
                            lit_entries[((bitbuf as usize) & lit_mask) & LIT_TABLE_MASK];
                        if (entry as i32) < 0 {
                            out[out_pos] = (entry >> 16) as u8;
                            out_pos += 1;
                            let len = (entry & 0xff) as u8;
                            bitbuf >>= len;
                            bitcnt -= len;

                            entry = lit_entries[((bitbuf as usize) & lit_mask) & LIT_TABLE_MASK];
                            if (entry as i32) < 0 {
                                out[out_pos] = (entry >> 16) as u8;
                                out_pos += 1;
                                let len = (entry & 0xff) as u8;
                                bitbuf >>= len;
                                bitcnt -= len;
                                continue;
                            }
                        }

                        if entry & FLAG_LENGTH == 0 {
                            if entry & FLAG_SUBTABLE != 0 {
                                if bitcnt < 48 {
                                    if in_pos > in_fast_end {
                                        break;
                                    }
                                    let word = u64::from_le_bytes(
                                        input[in_pos..in_pos + 8].try_into().unwrap(),
                                    );
                                    bitbuf |= word << bitcnt;
                                    in_pos += usize::from((63 - bitcnt) >> 3);
                                    bitcnt |= 56;
                                }
                                bitbuf >>= LIT_PREFIX_BITS;
                                bitcnt -= LIT_PREFIX_BITS;
                                let sub_base = ((entry >> 16) & 0x0fff) as usize;
                                let sub_mask = (1_usize << (entry & 0xff)) - 1;
                                entry = lit_entries
                                    [(sub_base + ((bitbuf as usize) & sub_mask)) & LIT_TABLE_MASK];
                                if (entry as i32) < 0 {
                                    out[out_pos] = (entry >> 16) as u8;
                                    out_pos += 1;
                                    let len = (entry & 0xff) as u8;
                                    bitbuf >>= len;
                                    bitcnt -= len;
                                    continue;
                                }
                                if entry & FLAG_LENGTH == 0 {
                                    if entry & FLAG_EOB != 0 {
                                        let len = (entry & 0xff) as u8;
                                        bitbuf >>= len;
                                        bitcnt -= len;
                                        hit_eob = true;
                                        break;
                                    }
                                    error = Some(InflateError::Invalid(
                                        "reserved DEFLATE literal/length code",
                                    ));
                                    break;
                                }
                            } else if entry & FLAG_EOB != 0 {
                                let len = (entry & 0xff) as u8;
                                bitbuf >>= len;
                                bitcnt -= len;
                                hit_eob = true;
                                break;
                            } else if entry == 0 {
                                error =
                                    Some(InflateError::Invalid("invalid DEFLATE Huffman symbol"));
                                break;
                            } else {
                                error = Some(InflateError::Invalid(
                                    "reserved DEFLATE literal/length code",
                                ));
                                break;
                            }
                        }

                        let len = (entry & 0xff) as u8;
                        let extra = ((entry >> 8) & 0xff) as u8;
                        let base_len = ((entry >> 16) & 0x0fff) as usize;
                        bitbuf >>= len;
                        let match_len = base_len + ((bitbuf & ((1_u64 << extra) - 1)) as usize);
                        bitbuf >>= extra;
                        bitcnt -= len + extra;

                        let mut dist_entry =
                            dist_entries[((bitbuf as usize) & dist_mask) & DIST_TABLE_MASK];
                        if (dist_entry as i32) < 0 {
                            bitbuf >>= DIST_PREFIX_BITS;
                            bitcnt -= DIST_PREFIX_BITS;
                            let sub_base = ((dist_entry >> 16) & 0x7fff) as usize;
                            let sub_mask = (1_usize << (dist_entry & 0xff)) - 1;
                            dist_entry = dist_entries
                                [(sub_base + ((bitbuf as usize) & sub_mask)) & DIST_TABLE_MASK];
                        }
                        if dist_entry == 0 {
                            error = Some(InflateError::Invalid("invalid DEFLATE Huffman symbol"));
                            break;
                        }
                        let dlen = (dist_entry & 0xff) as u8;
                        let dextra = ((dist_entry >> 8) & 0xff) as u8;
                        let dbase = ((dist_entry >> 16) & 0x7fff) as usize;
                        bitbuf >>= dlen;
                        bitcnt -= dlen;
                        if dbase == 0 {
                            error = Some(InflateError::Invalid("reserved DEFLATE distance code"));
                            break;
                        }
                        let distance = dbase + ((bitbuf & ((1_u64 << dextra) - 1)) as usize);
                        bitbuf >>= dextra;
                        bitcnt -= dextra;
                        if distance > out_pos || distance > window {
                            error = Some(InflateError::Invalid(
                                "DEFLATE distance exceeds the available window",
                            ));
                            break;
                        }
                        copy_match_fast(out, out_pos, distance, match_len);
                        out_pos += match_len;
                    }

                    // Clear preview bits above `bitcnt` before returning to `Bits`.
                    bitbuf &= (1_u64 << bitcnt) - 1;
                    bits.offset = in_pos;
                    bits.buffer = bitbuf;
                    bits.count = bitcnt;
                    sink.set_pos(out_pos);

                    if let Some(err) = error {
                        return Err(err);
                    }
                    if hit_eob {
                        return Ok(());
                    }
                }
            }
        }

        if decode_step_slow(bits, literals, distances, sink, window)? {
            return Ok(());
        }
    }
}

#[cold]
#[inline(never)]
fn decode_step_slow<S: InflateSink>(
    bits: &mut Bits<'_>,
    literals: &LitLenTable,
    distances: &DistTable,
    sink: &mut S,
    window: usize,
) -> Result<bool, InflateError> {
    let entry = literals.decode_slow(bits)?;
    if (entry as i32) < 0 {
        sink.literal((entry >> 16) as u8)?;
    } else if entry & FLAG_EOB != 0 {
        return Ok(true);
    } else if entry & FLAG_LENGTH != 0 {
        let extra = ((entry >> 8) & 0xff) as u8;
        let base_len = ((entry >> 16) & 0x0fff) as usize;
        let length = base_len + bits.read(extra)?;
        let dist_entry = distances.decode_slow(bits)?;
        let dextra = ((dist_entry >> 8) & 0xff) as u8;
        let dbase = ((dist_entry >> 16) & 0x7fff) as usize;
        if dbase == 0 {
            return Err(InflateError::Invalid("reserved DEFLATE distance code"));
        }
        let distance = dbase + bits.read(dextra)?;
        if distance > sink.available_history() || distance > window {
            return Err(InflateError::Invalid(
                "DEFLATE distance exceeds the available window",
            ));
        }
        sink.copy_match(distance, length)?;
    } else {
        return Err(InflateError::Invalid(
            "reserved DEFLATE literal/length code",
        ));
    }
    Ok(false)
}

fn dynamic_codes(
    bits: &mut Bits<'_>,
    lit_table: &mut LitLenTable,
    dist_table: &mut DistTable,
) -> Result<(), InflateError> {
    let literals = bits.read(5)? + 257;
    let distances = bits.read(5)? + 1;
    let length_codes = bits.read(4)? + 4;
    if literals > 286 {
        return Err(InflateError::Invalid(
            "too many DEFLATE literal/length codes",
        ));
    }
    let mut cl_lengths = [0_u8; 19];
    for &index in &CODE_LENGTH_ORDER[..length_codes] {
        cl_lengths[index] = bits.read(3)? as u8;
    }
    let code_lengths = CodeLenTable::new(&cl_lengths)?;
    let mut lengths = [0_u8; 286 + 32];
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
    let (lit_lengths, dist_lengths) = lengths.split_at(literals);
    lit_table.build(lit_lengths)?;
    dist_table.build(dist_lengths)?;
    Ok(())
}

struct CodeLenTable {
    prefixes: [u8; CODE_LEN_SIZE],
    mask: usize,
}

impl CodeLenTable {
    fn new(lengths: &[u8; 19]) -> Result<Self, InflateError> {
        let mut counts = [0_u16; 8];
        let mut longest = 0_usize;
        for &length in lengths {
            if length != 0 {
                let l = usize::from(length);
                counts[l] += 1;
                longest = longest.max(l);
            }
        }
        let mut remaining = 1_i32;
        let mut first_code = [0_u16; 8];
        for length in 1..=longest {
            remaining = remaining * 2 - i32::from(counts[length]);
            if remaining < 0 {
                return Err(InflateError::Invalid("oversubscribed DEFLATE Huffman code"));
            }
            first_code[length] = (first_code[length - 1] + counts[length - 1]) << 1;
        }
        if remaining != 0 {
            return Err(InflateError::Invalid("incomplete DEFLATE Huffman code"));
        }
        let size = 1_usize << longest;
        let mut prefixes = [0_u8; CODE_LEN_SIZE];
        let mut next_code = first_code;
        for (symbol, &length) in lengths.iter().enumerate() {
            if length == 0 {
                continue;
            }
            let l = usize::from(length);
            let code = next_code[l];
            next_code[l] += 1;
            let entry = ((symbol as u8) << 3) | length;
            let step = 1_usize << l;
            let mut idx = usize::from(code.reverse_bits() >> (16 - l));
            while idx < size {
                prefixes[idx] = entry;
                idx += step;
            }
        }
        Ok(Self {
            prefixes,
            mask: size - 1,
        })
    }

    #[inline(always)]
    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, InflateError> {
        bits.fill(CODE_LEN_BITS);
        let entry = self.prefixes[(bits.buffer as usize) & self.mask];
        if entry == 0 {
            return Err(InflateError::Invalid("invalid DEFLATE Huffman symbol"));
        }
        bits.skip(entry & 7)?;
        Ok(usize::from(entry >> 3))
    }
}

struct LitLenTable {
    entries: [u32; LIT_TABLE_SIZE],
    mask: usize,
}

impl LitLenTable {
    fn empty() -> Self {
        Self {
            entries: [0; LIT_TABLE_SIZE],
            mask: 0,
        }
    }

    fn build(&mut self, lengths: &[u8]) -> Result<(), InflateError> {
        if lengths[END_OF_BLOCK] == 0 {
            return Err(InflateError::Invalid("DEFLATE has no end-of-block code"));
        }
        let mut counts = [0_u16; MAX_CODE_BITS + 1];
        let mut longest = 0_usize;
        for &length in lengths {
            if length != 0 {
                let l = usize::from(length);
                counts[l] += 1;
                longest = longest.max(l);
            }
        }
        let mut remaining = 1_i32;
        let mut first_code = [0_u16; MAX_CODE_BITS + 1];
        let mut first_symbol = [0_u16; MAX_CODE_BITS + 1];
        for length in 1..=longest {
            remaining = remaining * 2 - i32::from(counts[length]);
            if remaining < 0 {
                return Err(InflateError::Invalid("oversubscribed DEFLATE Huffman code"));
            }
            first_code[length] = (first_code[length - 1] + counts[length - 1]) << 1;
            first_symbol[length] = first_symbol[length - 1] + counts[length - 1];
        }
        if remaining != 0 && longest != 1 {
            return Err(InflateError::Invalid("incomplete DEFLATE Huffman code"));
        }

        let mut symbols = [0_u16; 288];
        let mut next = first_symbol;
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let l = usize::from(length);
                let pos = usize::from(next[l]);
                next[l] += 1;
                symbols[pos] = symbol as u16;
            }
        }

        let primary_bits = longest.min(usize::from(LIT_PREFIX_BITS));
        let primary_size = 1_usize << primary_bits;
        self.mask = primary_size - 1;
        if remaining != 0 {
            self.entries[1] = 0;
        }

        for length in 1..=primary_bits {
            let count = usize::from(counts[length]);
            if count == 0 {
                continue;
            }
            let mut code = first_code[length];
            let step = 1_usize << length;
            let start = usize::from(first_symbol[length]);
            for &symbol in &symbols[start..start + count] {
                let entry = encode_litlen(symbol, length as u32);
                let mut idx = usize::from(code.reverse_bits() >> (16 - length));
                while idx < primary_size {
                    self.entries[idx] = entry;
                    idx += step;
                }
                code += 1;
            }
        }

        if longest > usize::from(LIT_PREFIX_BITS) {
            let root_bits = usize::from(LIT_PREFIX_BITS);
            let mut sub_bits_for_prefix = [0_u8; LIT_PREFIX_SIZE];
            for length in (root_bits + 1)..=longest {
                let shift = length - root_bits;
                let start = first_code[length];
                let end = start + counts[length];
                for code in start..end {
                    sub_bits_for_prefix[usize::from(code >> shift)] = shift as u8;
                }
            }
            let first_long_prefix = usize::from(first_code[root_bits] + counts[root_bits]);
            let mut next_slot = primary_size;
            for (prefix_msb, &sub_bits) in sub_bits_for_prefix
                .iter()
                .enumerate()
                .skip(first_long_prefix)
            {
                let root_idx = usize::from((prefix_msb as u16).reverse_bits() >> (16 - root_bits));
                self.entries[root_idx] =
                    FLAG_SUBTABLE | ((next_slot as u32) << 16) | u32::from(sub_bits);
                next_slot += 1_usize << sub_bits;
            }
            for length in (root_bits + 1)..=longest {
                let count = usize::from(counts[length]);
                if count == 0 {
                    continue;
                }
                let shift = length - root_bits;
                let sub_step = 1_usize << shift;
                let mut code = first_code[length];
                let sym_start = usize::from(first_symbol[length]);
                let low_mask = (1_u16 << shift) - 1;
                for &symbol in &symbols[sym_start..sym_start + count] {
                    let prefix_msb = code >> shift;
                    let root_idx = usize::from(prefix_msb.reverse_bits() >> (16 - root_bits));
                    let root_entry = self.entries[root_idx];
                    let sub_base = ((root_entry >> 16) & 0x0fff) as usize;
                    let sub_size = 1_usize << (root_entry & 0xff);
                    let mut sub_idx = usize::from((code & low_mask).reverse_bits() >> (16 - shift));
                    let entry = encode_litlen(symbol, shift as u32);
                    while sub_idx < sub_size {
                        self.entries[sub_base + sub_idx] = entry;
                        sub_idx += sub_step;
                    }
                    code += 1;
                }
            }
        }
        Ok(())
    }

    #[inline(always)]
    fn decode_slow(&self, bits: &mut Bits<'_>) -> Result<u32, InflateError> {
        bits.fill(MAX_CODE_BITS as u8);
        let entry = self.entries[(bits.buffer as usize) & self.mask & LIT_TABLE_MASK];
        if entry == 0 {
            return Err(InflateError::Invalid("invalid DEFLATE Huffman symbol"));
        }
        if entry & FLAG_SUBTABLE != 0 {
            bits.skip(LIT_PREFIX_BITS)?;
            let sub_base = ((entry >> 16) & 0x0fff) as usize;
            let sub_mask = (1_usize << (entry & 0xff)) - 1;
            let sub_entry =
                self.entries[(sub_base + ((bits.buffer as usize) & sub_mask)) & LIT_TABLE_MASK];
            bits.skip((sub_entry & 0xff) as u8)?;
            return Ok(sub_entry);
        }
        bits.skip((entry & 0xff) as u8)?;
        Ok(entry)
    }
}

#[inline(always)]
fn encode_litlen(symbol: u16, bits: u32) -> u32 {
    if symbol < END_OF_BLOCK as u16 {
        FLAG_LITERAL | (u32::from(symbol) << 16) | bits
    } else if symbol == END_OF_BLOCK as u16 {
        FLAG_EOB | bits
    } else if symbol <= 285 {
        let index = usize::from(symbol - 257);
        FLAG_LENGTH | ((LENGTHS[index] as u32) << 16) | (u32::from(LENGTH_EXTRA[index]) << 8) | bits
    } else {
        bits
    }
}

struct DistTable {
    entries: [u32; DIST_TABLE_SIZE],
    mask: usize,
}

impl DistTable {
    fn empty() -> Self {
        Self {
            entries: [0; DIST_TABLE_SIZE],
            mask: 0,
        }
    }

    fn build(&mut self, lengths: &[u8]) -> Result<(), InflateError> {
        let mut counts = [0_u16; MAX_CODE_BITS + 1];
        let mut longest = 0_usize;
        for &length in lengths {
            if length != 0 {
                let l = usize::from(length);
                counts[l] += 1;
                longest = longest.max(l);
            }
        }
        if longest == 0 {
            self.mask = 0;
            self.entries[0] = 0;
            return Ok(());
        }
        let mut remaining = 1_i32;
        let mut first_code = [0_u16; MAX_CODE_BITS + 1];
        let mut first_symbol = [0_u16; MAX_CODE_BITS + 1];
        for length in 1..=longest {
            remaining = remaining * 2 - i32::from(counts[length]);
            if remaining < 0 {
                return Err(InflateError::Invalid("oversubscribed DEFLATE Huffman code"));
            }
            first_code[length] = (first_code[length - 1] + counts[length - 1]) << 1;
            first_symbol[length] = first_symbol[length - 1] + counts[length - 1];
        }
        if remaining != 0 && longest != 1 {
            return Err(InflateError::Invalid("incomplete DEFLATE Huffman code"));
        }

        let mut symbols = [0_u16; 32];
        let mut next = first_symbol;
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let l = usize::from(length);
                let pos = usize::from(next[l]);
                next[l] += 1;
                symbols[pos] = symbol as u16;
            }
        }

        let primary_bits = longest.min(usize::from(DIST_PREFIX_BITS));
        let primary_size = 1_usize << primary_bits;
        self.mask = primary_size - 1;
        if remaining != 0 {
            self.entries[1] = 0;
        }

        for length in 1..=primary_bits {
            let count = usize::from(counts[length]);
            if count == 0 {
                continue;
            }
            let mut code = first_code[length];
            let step = 1_usize << length;
            let start = usize::from(first_symbol[length]);
            for &symbol in &symbols[start..start + count] {
                let entry = encode_dist(symbol, length as u32);
                let mut idx = usize::from(code.reverse_bits() >> (16 - length));
                while idx < primary_size {
                    self.entries[idx] = entry;
                    idx += step;
                }
                code += 1;
            }
        }

        if longest > usize::from(DIST_PREFIX_BITS) {
            let root_bits = usize::from(DIST_PREFIX_BITS);
            let mut sub_bits_for_prefix = [0_u8; DIST_PREFIX_SIZE];
            for length in (root_bits + 1)..=longest {
                let shift = length - root_bits;
                let start = first_code[length];
                let end = start + counts[length];
                for code in start..end {
                    sub_bits_for_prefix[usize::from(code >> shift)] = shift as u8;
                }
            }
            let first_long_prefix = usize::from(first_code[root_bits] + counts[root_bits]);
            let mut next_slot = primary_size;
            for (prefix_msb, &sub_bits) in sub_bits_for_prefix
                .iter()
                .enumerate()
                .skip(first_long_prefix)
            {
                let root_idx = usize::from((prefix_msb as u16).reverse_bits() >> (16 - root_bits));
                self.entries[root_idx] =
                    FLAG_DIST_SUBTABLE | ((next_slot as u32) << 16) | u32::from(sub_bits);
                next_slot += 1_usize << sub_bits;
            }
            for length in (root_bits + 1)..=longest {
                let count = usize::from(counts[length]);
                if count == 0 {
                    continue;
                }
                let shift = length - root_bits;
                let sub_step = 1_usize << shift;
                let mut code = first_code[length];
                let sym_start = usize::from(first_symbol[length]);
                let low_mask = (1_u16 << shift) - 1;
                for &symbol in &symbols[sym_start..sym_start + count] {
                    let prefix_msb = code >> shift;
                    let root_idx = usize::from(prefix_msb.reverse_bits() >> (16 - root_bits));
                    let root_entry = self.entries[root_idx];
                    let sub_base = ((root_entry >> 16) & 0x7fff) as usize;
                    let sub_size = 1_usize << (root_entry & 0xff);
                    let mut sub_idx = usize::from((code & low_mask).reverse_bits() >> (16 - shift));
                    let entry = encode_dist(symbol, shift as u32);
                    while sub_idx < sub_size {
                        self.entries[sub_base + sub_idx] = entry;
                        sub_idx += sub_step;
                    }
                    code += 1;
                }
            }
        }
        Ok(())
    }

    #[inline(always)]
    fn decode_slow(&self, bits: &mut Bits<'_>) -> Result<u32, InflateError> {
        bits.fill(MAX_CODE_BITS as u8);
        let entry = self.entries[(bits.buffer as usize) & self.mask & DIST_TABLE_MASK];
        if entry == 0 {
            return Err(InflateError::Invalid("invalid DEFLATE Huffman symbol"));
        }
        if (entry as i32) < 0 {
            bits.skip(DIST_PREFIX_BITS)?;
            let sub_base = ((entry >> 16) & 0x7fff) as usize;
            let sub_mask = (1_usize << (entry & 0xff)) - 1;
            let sub_entry =
                self.entries[(sub_base + ((bits.buffer as usize) & sub_mask)) & DIST_TABLE_MASK];
            bits.skip((sub_entry & 0xff) as u8)?;
            return Ok(sub_entry);
        }
        bits.skip((entry & 0xff) as u8)?;
        Ok(entry)
    }
}

#[inline(always)]
fn encode_dist(symbol: u16, bits: u32) -> u32 {
    if let Some(&base) = DISTANCES.get(usize::from(symbol)) {
        let extra = (symbol as u8 / 2).saturating_sub(1);
        ((base as u32) << 16) | (u32::from(extra) << 8) | bits
    } else {
        bits
    }
}

fn fixed_tables() -> &'static (LitLenTable, DistTable) {
    static FIXED: OnceLock<(LitLenTable, DistTable)> = OnceLock::new();
    FIXED.get_or_init(|| {
        let mut lit_lengths = [8_u8; 288];
        lit_lengths[144..256].fill(9);
        lit_lengths[256..280].fill(7);
        let mut literals = LitLenTable::empty();
        literals.build(&lit_lengths).expect("fixed literal code");
        let mut distances = DistTable::empty();
        distances.build(&[5; 32]).expect("fixed distance code");
        (literals, distances)
    })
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
            if self.count <= 31 && self.offset + 4 <= self.bytes.len() {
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

    #[inline(always)]
    fn skip(&mut self, count: u8) -> Result<(), InflateError> {
        if count > self.count {
            return Err(TRUNCATED);
        }
        self.buffer >>= count;
        self.count -= count;
        Ok(())
    }

    #[inline(always)]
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

struct Adler32 {
    a: u32,
    b: u32,
}

impl Adler32 {
    fn new() -> Self {
        Self { a: 1, b: 0 }
    }

    fn update(&mut self, data: &[u8]) {
        let (mut a, mut b) = (self.a, self.b);
        if data.len() < 16 {
            for &byte in data {
                a += u32::from(byte);
                b += a;
            }
            self.a = a % 65_521;
            self.b = b % 65_521;
            return;
        }
        for block in data.chunks(4096) {
            let (chunks, rem) = block.as_chunks::<8>();
            let n = chunks.len() as u32;
            let mut la = [0_u32; 8];
            let mut lb = [0_u32; 8];
            for chunk in chunks {
                for i in 0..8 {
                    lb[i] += la[i];
                    la[i] += u32::from(chunk[i]);
                }
            }
            b += (n * 8) * a;
            let mut sum_a = 0_u32;
            let mut sum_b = 0_u32;
            let mut weighted_a = 0_u32;
            for i in 0..8 {
                sum_a += la[i];
                sum_b += lb[i];
                weighted_a += (8 - i as u32) * la[i];
            }
            a += sum_a;
            b += sum_b * 8 + weighted_a;
            for &byte in rem {
                a += u32::from(byte);
                b += a;
            }
            a %= 65_521;
            b %= 65_521;
        }
        self.a = a;
        self.b = b;
    }

    fn finish(self) -> u32 {
        (self.b << 16) | self.a
    }
}

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let mut state = Adler32::new();
    state.update(data);
    state.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huffman_tables_cover_deep_subtable_space() {
        let mut lit_lengths = [0_u8; 286];
        let mut index = 0;
        for (length, count) in [
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (6, 1),
            (9, 1),
            (11, 46),
            (12, 46),
            (13, 46),
            (14, 46),
            (15, 92),
        ] {
            for _ in 0..count {
                lit_lengths[index] = length;
                index += 1;
            }
        }
        assert_eq!(index, 282);
        let mut literals = LitLenTable::empty();
        literals.build(&lit_lengths).unwrap();
        let mut distances = DistTable::empty();
        let mut dist_lengths = [0_u8; 32];
        dist_lengths[0] = 1;
        dist_lengths[1] = 1;
        distances.build(&dist_lengths).unwrap();
    }

    #[test]
    fn adler32_matches_reference_across_chunk_boundaries() {
        fn reference(data: &[u8]) -> u32 {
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
        let data: Vec<u8> = (0..9000)
            .map(|index| ((index * 37 + 11) & 255) as u8)
            .collect();
        for len in [
            0usize, 1, 15, 16, 17, 4095, 4096, 4097, 5551, 5552, 5553, 8192, 9000,
        ] {
            let input = &data[..len];
            assert_eq!(adler32(input), reference(input), "length {len}");
        }
    }

    #[test]
    fn validation_and_shared_scratch_match_inflate() {
        let mut scratch = InflateScratch::new();
        let limits = OutputSize::bounded(1 << 20);
        for (case, size) in [0usize, 1, 2, 15, 258, 259, 4096, 20_000, 70_000]
            .into_iter()
            .enumerate()
        {
            let data: Vec<u8> = (0..size)
                .map(|index| ((index * 73 + case * 19) % 251) as u8)
                .collect();
            let encoded = super::encode_zlib_level(&data, 6);
            let inflated = inflate_zlib(&encoded, limits, false).unwrap();
            assert_eq!(inflated, data);
            assert_eq!(
                validate_zlib(&encoded, limits, false, &mut scratch).unwrap(),
                data.len()
            );
            let shared = inflate_zlib_with_scratch(&encoded, limits, false, &mut scratch).unwrap();
            assert_eq!(shared, data);
        }
        let data: Vec<u8> = (0..5000).map(|index| (index % 251) as u8).collect();
        let encoded = super::encode_zlib_level(&data, 6);
        let mut corrupted = encoded.clone();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 1;
        let direct = inflate_zlib(&corrupted, limits, false).unwrap_err();
        let validated = validate_zlib(&corrupted, limits, false, &mut scratch).unwrap_err();
        assert_eq!(format!("{direct:?}"), format!("{validated:?}"));
    }
}
