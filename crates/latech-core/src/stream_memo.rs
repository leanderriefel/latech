//! Compressed streams of recent jobs, for hosts that compile a document often.
//!
//! Most pages, fonts and images of an edited document do not change. The memo
//! compares all input bytes, so it only saves the work of compressing them.

use std::{cell::RefCell, collections::HashMap};

/// Shorter streams compress faster than the memo pays off.
const MIN_BYTES: usize = 512;

thread_local! {
    static MEMO: RefCell<Memo> = RefCell::default();
}

type Key = (u8, usize, u64);

struct Entry {
    raw: Box<[u8]>,
    compressed: Box<[u8]>,
}

/// Two generations. A full recent generation replaces the older one, and a hit
/// moves an entry back to the recent one.
#[derive(Default)]
struct Memo {
    limit: usize,
    recent: HashMap<Key, Entry>,
    recent_bytes: usize,
    older: HashMap<Key, Entry>,
}

impl Memo {
    fn insert(&mut self, key: Key, entry: Entry) {
        let bytes = entry.raw.len() + entry.compressed.len();
        if bytes > self.limit / 2 {
            return;
        }
        if self.recent_bytes + bytes > self.limit / 2 {
            self.older = std::mem::take(&mut self.recent);
            self.recent_bytes = 0;
        }
        self.recent_bytes += bytes;
        if let Some(old) = self.recent.insert(key, entry) {
            self.recent_bytes -= old.raw.len() + old.compressed.len();
        }
    }

    fn get(&mut self, key: &Key, raw: &[u8]) -> Option<Vec<u8>> {
        if !self.recent.contains_key(key) {
            let entry = self.older.remove(key)?;
            self.insert(*key, entry);
        }
        let entry = self.recent.get(key)?;
        (*entry.raw == *raw).then(|| entry.compressed.to_vec())
    }
}

/// Keep up to this many bytes of streams on this thread. Zero drops them.
pub fn retain_compressed_streams(limit: usize) {
    MEMO.with_borrow_mut(|memo| {
        if memo.limit != limit {
            *memo = Memo {
                limit,
                ..Memo::default()
            };
        }
    });
}

fn hash(bytes: &[u8]) -> u64 {
    const FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
    let mix = |hash: u64, word: u64| (hash ^ word).wrapping_mul(FACTOR).rotate_left(29);
    let (words, rest) = bytes.as_chunks::<8>();
    let hash = words
        .iter()
        .fold(FACTOR, |hash, word| mix(hash, u64::from_le_bytes(*word)));
    rest.iter()
        .fold(hash, |hash, byte| mix(hash, (*byte).into()))
}

pub(crate) fn compress(raw: &[u8], level: u8, encode: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
    if raw.len() < MIN_BYTES || MEMO.with_borrow(|memo| memo.limit == 0) {
        return encode();
    }
    let key = (level, raw.len(), hash(raw));
    if let Some(compressed) = MEMO.with_borrow_mut(|memo| memo.get(&key, raw)) {
        return compressed;
    }
    let compressed = encode();
    let entry = Entry {
        raw: raw.into(),
        compressed: compressed.as_slice().into(),
    };
    MEMO.with_borrow_mut(|memo| memo.insert(key, entry));
    compressed
}

#[test]
fn repeated_streams_reuse_the_same_bytes_within_the_limit() {
    let encodes = std::cell::Cell::new(0);
    let run = |raw: &[u8], level: u8| {
        compress(raw, level, || {
            encodes.set(encodes.get() + 1);
            [&[level], raw].concat()
        })
    };
    let stream = |byte: u8| vec![byte; 1000];
    let expect = |byte: u8, level: u8, new: usize| {
        let before = encodes.get();
        assert_eq!(
            run(&stream(byte), level),
            [&[level], &*stream(byte)].concat()
        );
        assert_eq!(encodes.get() - before, new, "{byte} {level}");
    };
    expect(1, 9, 1);
    expect(1, 9, 1);
    // Each generation has room for two streams.
    retain_compressed_streams(2 * 4100);
    expect(1, 9, 1);
    expect(1, 9, 0);
    expect(1, 1, 1);
    expect(2, 9, 1);
    expect(1, 9, 0);
    expect(3, 9, 1);
    expect(1, 9, 0);
    expect(1, 1, 1);
    // Equal hashes do not make equal streams.
    MEMO.with_borrow_mut(|memo| memo.recent.values_mut().for_each(|e| e.raw[0] ^= 1));
    expect(1, 1, 1);
    let before = encodes.get();
    run(&[0; 100], 9);
    run(&[0; 100], 9);
    run(&[0; 5000], 9);
    run(&[0; 5000], 9);
    assert_eq!(encodes.get() - before, 4);
    retain_compressed_streams(0);
    expect(1, 1, 1);
}
