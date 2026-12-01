//! Immutable physical source bytes and an encoding-neutral Unicode display.
use crate::Span;
use std::rc::Rc;

pub const MAX_SOURCE_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// A source snapshot. Valid UTF-8 keeps the ordinary shared string fast path.
/// Other input retains its original bytes; only its display escapes invalid
/// UTF-8 bytes as `^^hh`. Execution never reads that derived display string.
#[derive(Clone, Debug)]
pub struct SourceText {
    display: Rc<str>,
    raw: Option<Rc<RawText>>,
}

#[derive(Debug)]
struct RawText {
    bytes: Rc<[u8]>,
    invalid: Box<[u64]>,
    rank: Box<[u32]>,
}

impl SourceText {
    pub fn utf8(text: impl Into<Rc<str>>) -> Self {
        Self {
            display: text.into(),
            raw: None,
        }
    }

    /// Validate once, retaining a normal shared string whenever possible.
    /// Physical inputs are bounded before allocating their display and index.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > MAX_SOURCE_TEXT_BYTES {
            return Err("source input exceeds 16 MiB".into());
        }
        let bytes = match String::from_utf8(bytes) {
            Ok(text) => return Ok(Self::utf8(text)),
            Err(error) => error.into_bytes(),
        };
        let words = bytes.len().div_ceil(64);
        let mut invalid = Vec::new();
        invalid
            .try_reserve_exact(words)
            .map_err(|_| "could not allocate source display index")?;
        invalid.resize(words, 0_u64);
        let mut cursor = 0;
        while cursor < bytes.len() {
            let Err(error) = std::str::from_utf8(&bytes[cursor..]) else {
                break;
            };
            cursor += error.valid_up_to();
            let end = cursor + error.error_len().unwrap_or(bytes.len() - cursor);
            while cursor < end {
                invalid[cursor / 64] |= 1_u64 << (cursor % 64);
                cursor += 1;
            }
        }
        let mut rank = Vec::new();
        rank.try_reserve_exact(words + 1)
            .map_err(|_| "could not allocate source display rank")?;
        rank.push(0_u32);
        for &word in &invalid {
            rank.push(rank.last().copied().unwrap() + word.count_ones());
        }
        let display_len = bytes.len() + 3 * rank.last().copied().unwrap() as usize;
        // At most four display bytes and 3/16 index bytes per physical byte.
        // The 16 MiB input cap therefore bounds both derived allocations.
        let mut display = String::new();
        display
            .try_reserve_exact(display_len)
            .map_err(|_| "could not allocate source display")?;
        const HEX: &[u8; 16] = b"0123456789abcdef";
        cursor = 0;
        while cursor < bytes.len() {
            if invalid[cursor / 64] & (1_u64 << (cursor % 64)) != 0 {
                let byte = bytes[cursor];
                display.push_str("^^");
                display.push(char::from(HEX[usize::from(byte >> 4)]));
                display.push(char::from(HEX[usize::from(byte & 15)]));
                cursor += 1;
            } else {
                let start = cursor;
                while cursor < bytes.len() && invalid[cursor / 64] & (1_u64 << (cursor % 64)) == 0 {
                    cursor += 1;
                }
                display.push_str(
                    std::str::from_utf8(&bytes[start..cursor]).expect("validated UTF-8 run"),
                );
            }
        }
        debug_assert_eq!(display.len(), display_len);
        Ok(Self {
            display: display.into(),
            raw: Some(Rc::new(RawText {
                bytes: bytes.into(),
                invalid: invalid.into_boxed_slice(),
                rank: rank.into_boxed_slice(),
            })),
        })
    }

    pub fn is_utf8(&self) -> bool {
        self.raw.is_none()
    }

    pub fn as_utf8(&self) -> Option<&str> {
        self.is_utf8().then_some(&self.display)
    }

    pub fn display_text(&self) -> &Rc<str> {
        &self.display
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.raw
            .as_ref()
            .map_or_else(|| self.display.as_bytes(), |raw| &raw.bytes)
    }

    pub fn len(&self) -> usize {
        self.as_bytes().len()
    }
    pub fn is_empty(&self) -> bool {
        self.as_bytes().is_empty()
    }

    /// Bound used before decoding a raw snapshot's derived allocations.
    pub(crate) fn storage_bound(bytes: usize) -> Option<usize> {
        // Includes temporary input/display buffers during Rc construction.
        bytes
            .checked_mul(10)?
            .checked_add(bytes.div_ceil(64).checked_mul(12)?)?
            .checked_add(128)
    }

    pub fn storage_bytes(&self) -> usize {
        self.display.len()
            + self.raw.as_ref().map_or(0, |raw| {
                raw.bytes.len() + raw.invalid.len() * 8 + raw.rank.len() * 4
            })
    }

    pub(crate) fn raw_identity(&self) -> Option<usize> {
        self.raw.as_ref().map(|raw| Rc::as_ptr(raw) as usize)
    }

    pub(crate) fn display_span(&self, mut span: Span) -> Option<Span> {
        if span.start > span.end || span.end > self.len() {
            return None;
        }
        if let Some(raw) = &self.raw {
            let offset = |at: usize| {
                let word = at / 64;
                let bits = at % 64;
                let mask = if bits == 0 { 0 } else { (1_u64 << bits) - 1 };
                let partial = raw.invalid.get(word).copied().unwrap_or(0) & mask;
                at + 3 * (raw.rank[word] + partial.count_ones()) as usize
            };
            span.start = offset(span.start);
            span.end = offset(span.end);
        }
        while !self.display.is_char_boundary(span.start) {
            span.start -= 1
        }
        while !self.display.is_char_boundary(span.end) {
            span.end += 1
        }
        Some(span)
    }
}
