//! UTF-16 line positions for the many spans of one response.

use std::rc::Rc;

use latech_core::{LineIndex, Span};

/// Set on a line start when the line has characters outside ASCII.
const WIDE: u32 = 1 << 31;

/// Whether a block of source has a line break or a byte outside ASCII. A false
/// match is possible and only costs a closer look.
fn needs_scan(block: [u8; 8]) -> bool {
    const ONES: u64 = u64::from_ne_bytes([1; 8]);
    const HIGH: u64 = u64::from_ne_bytes([0x80; 8]);
    let word = u64::from_ne_bytes(block);
    let line_feeds = word ^ (ONES * b'\n' as u64);
    let returns = word ^ (ONES * b'\r' as u64);
    let zero_byte = |word: u64| word.wrapping_sub(ONES) & !word;
    (word | zero_byte(line_feeds) | zero_byte(returns)) & HIGH != 0
}

fn line_starts(source: &str) -> Vec<u32> {
    let mut starts = vec![0u32];
    let mut scan = |offset: usize, block: &[u8]| {
        for (at, &byte) in (offset..).zip(block) {
            if byte == b'\n' || (byte == b'\r' && source.as_bytes().get(at + 1) != Some(&b'\n')) {
                starts.push(at as u32 + 1);
            } else if !byte.is_ascii()
                && let Some(start) = starts.last_mut()
            {
                *start |= WIDE;
            }
        }
    };
    let (blocks, rest) = source.as_bytes().as_chunks::<8>();
    for (index, &block) in blocks.iter().enumerate() {
        if needs_scan(block) {
            scan(index * 8, &block);
        }
    }
    scan(blocks.len() * 8, rest);
    starts
}

/// UTF-16 positions, for offsets that mostly stay near the previous one.
pub(super) struct Lines<'a> {
    source: &'a str,
    /// Byte offsets of line starts, some with the `WIDE` bit.
    starts: Rc<Vec<u32>>,
    line: usize,
    index: Option<LineIndex<'a>>,
}

impl<'a> Lines<'a> {
    /// Longer distances into a wide line use the sampled index instead.
    const MAX_COUNTED: usize = 1024;

    pub(super) fn new(source: &'a str) -> Self {
        Self::with_starts(source, Rc::new(line_starts(source)))
    }

    /// Reuse the starts from another table of the same text.
    pub(super) fn with_starts(source: &'a str, starts: Rc<Vec<u32>>) -> Self {
        Self {
            source,
            starts,
            line: 0,
            index: None,
        }
    }

    pub(super) fn starts(&self) -> &Rc<Vec<u32>> {
        &self.starts
    }

    fn start(&self, line: usize) -> usize {
        self.starts
            .get(line)
            .map_or(usize::MAX, |start| (start & !WIDE) as usize)
    }

    fn position(&mut self, offset: usize) -> Option<(u32, u32)> {
        if offset > self.source.len() {
            return None;
        }
        if offset >= self.start(self.line + 1) {
            self.line += 1;
        }
        if offset < self.start(self.line) || offset >= self.start(self.line + 1) {
            self.line = self
                .starts
                .partition_point(|start| (start & !WIDE) as usize <= offset)
                - 1;
        }
        let start = self.start(self.line);
        let units = if self.starts[self.line] & WIDE == 0 {
            offset - start
        } else if offset - start > Self::MAX_COUNTED {
            let index = self
                .index
                .get_or_insert_with(|| LineIndex::new(self.source));
            index.position(offset)?.character as usize
        } else {
            // One unit per character, two when it needs a surrogate pair.
            self.source
                .get(start..offset)?
                .bytes()
                .map(|byte| usize::from(byte & 0xc0 != 0x80) + usize::from(byte >= 0xf0))
                .sum()
        };
        Some((self.line as u32, units as u32))
    }

    /// Allocated table storage, excluding the borrowed source text.
    pub(super) fn storage_bytes(&self) -> usize {
        self.starts.capacity() * size_of::<u32>()
            + self.index.as_ref().map_or(0, LineIndex::storage_bytes)
    }

    pub(super) fn range(&mut self, span: Span) -> Option<[(u32, u32); 2]> {
        Some([self.position(span.start)?, self.position(span.end)?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_positions_match_the_line_index() {
        let long = "é😀 plain ".repeat(300);
        for source in [
            "",
            "plain\ntext\r\nand\rmore",
            "é😀\r\nß\n😀😀x\r\r\n\n",
            "\r\n\r\n",
            "1234567\n1234567\r\n12345\r1234567é\u{b}\u{c}\u{e}\u{8a}\u{8d}\nabcdefghijklmnop\n",
            &long,
        ] {
            let index = LineIndex::new(source);
            let expected: Vec<_> = (0..=source.len() + 1)
                .map(|offset| {
                    let point = index.position(offset)?;
                    Some((point.line, point.character))
                })
                .collect();
            let mut lines = Lines::new(source);
            for step in [1, 7, 97] {
                for start in 0..step {
                    for offset in (start..expected.len()).step_by(step) {
                        assert_eq!(lines.position(offset), expected[offset], "{source:?}");
                        let back = offset - offset / 2;
                        assert_eq!(lines.position(back), expected[back], "{source:?}");
                    }
                }
            }
            assert_eq!(lines.range(Span { start: 0, end: 0 }), Some([(0, 0); 2]));
            let past = source.len() + 1;
            assert_eq!(
                lines.range(Span {
                    start: 0,
                    end: past
                }),
                None
            );
        }
    }
}
