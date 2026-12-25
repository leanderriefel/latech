//! Glyph coverage that outlives one image.
//!
//! An edited expression mostly draws the glyphs of its last version again, in
//! the same places. A font keeps the alpha of glyphs that were drawn twice with
//! the same transform, together with the work that drawing them was charged, so
//! that limits do not depend on earlier images.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Bytes of coverage after which the older half of the cache is dropped.
const HALF: usize = 4 * 1024 * 1024;
/// Bytes that an entry takes besides its alpha.
const ENTRY: usize = 192;
/// The largest alpha worth keeping.
const LARGEST: usize = 64 * 1024;
const SEEN: usize = 8192;

/// Everything that decides a glyph's coverage within one font.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CoverKey {
    hash: u64,
    /// The identifier, the stroke, the sample rows and the opacity.
    glyph: u64,
    transform: [u32; 5],
}

impl CoverKey {
    pub fn new(id: u16, bold: bool, rows: u8, opacity: u8, transform: [f32; 5]) -> Self {
        let glyph = u64::from(id)
            | u64::from(bold) << 16
            | u64::from(rows) << 24
            | u64::from(opacity) << 32;
        let transform = transform.map(f32::to_bits);
        let hash = transform.iter().fold(glyph, |hash, &part| {
            let mixed = (hash ^ u64::from(part)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            mixed ^ mixed >> 32
        });
        Self {
            hash,
            glyph,
            transform,
        }
    }
}

impl Hash for CoverKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// Passes on the hash that a key already holds.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = self.0.rotate_left(5) ^ value;
    }
}

/// The alpha of one drawn glyph over its ink box.
pub(crate) struct Cover {
    pub ink: [f32; 4],
    pub edges: usize,
    /// Work charged for flattening the outline.
    pub prepare: usize,
    /// Work charged for sweeping the edges.
    pub sweep: usize,
    pub alpha: Vec<u8>,
}

pub(crate) enum Lookup {
    Known(Arc<Cover>),
    /// Drawn before but not kept, so keeping it now is likely to pay off.
    Again,
    New,
}

type Covers = HashMap<CoverKey, Arc<Cover>, BuildHasherDefault<KeyHasher>>;

#[derive(Default)]
pub(crate) struct CoverCache(Mutex<State>);

#[derive(Default)]
struct State {
    /// Marks of recently drawn keys, placed by hash.
    seen: Vec<u32>,
    recent: Covers,
    older: Covers,
    /// Size of `recent`.
    bytes: usize,
}

impl CoverCache {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn look_up(&self, key: &CoverKey) -> Lookup {
        let mut state = self.state();
        if let Some(cover) = state.recent.get(key) {
            return Lookup::Known(Arc::clone(cover));
        }
        if let Some(cover) = state.older.remove(key) {
            state.insert(*key, Arc::clone(&cover));
            return Lookup::Known(cover);
        }
        if state.seen.is_empty() {
            state.seen = vec![0; SEEN];
        }
        let mark = (key.hash >> 32) as u32 | 1;
        let last = std::mem::replace(&mut state.seen[key.hash as usize % SEEN], mark);
        if last == mark {
            Lookup::Again
        } else {
            Lookup::New
        }
    }

    pub fn keep(&self, key: CoverKey, cover: Cover) {
        if cover.alpha.len() <= LARGEST {
            self.state().insert(key, Arc::new(cover));
        }
    }
}

impl State {
    fn insert(&mut self, key: CoverKey, cover: Arc<Cover>) {
        if self.bytes >= HALF {
            self.older = std::mem::take(&mut self.recent);
            self.bytes = 0;
        }
        self.bytes += cover.alpha.len() + ENTRY;
        self.recent.insert(key, cover);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(length: usize) -> Cover {
        Cover {
            ink: [0.0; 4],
            edges: 1,
            prepare: 2,
            sweep: 3,
            alpha: vec![7; length],
        }
    }

    #[test]
    fn a_second_sighting_is_kept_until_two_halves_fill_up() {
        let cache = CoverCache::default();
        let key = |id| CoverKey::new(id, false, 8, 255, [1.0, 0.0, -1.0, f32::from(id), 0.5]);
        assert!(matches!(cache.look_up(&key(0)), Lookup::New));
        assert!(matches!(cache.look_up(&key(0)), Lookup::Again));
        cache.keep(key(0), cover(5));
        let Lookup::Known(known) = cache.look_up(&key(0)) else {
            panic!("kept cover");
        };
        assert_eq!((known.alpha.len(), known.prepare, known.sweep), (5, 2, 3));
        let other = CoverKey::new(0, true, 8, 255, [1.0, 0.0, -1.0, 0.0, 0.5]);
        assert!(matches!(cache.look_up(&other), Lookup::New));

        cache.keep(key(1), cover(LARGEST + 1));
        assert!(!matches!(cache.look_up(&key(1)), Lookup::Known(_)));
        let filling = (HALF / LARGEST + 1) as u16;
        let fill =
            |from: u16| (from..from + filling).for_each(|id| cache.keep(key(id), cover(LARGEST)));
        // A use between two fills moves the entry to the recent half.
        fill(100);
        assert!(matches!(cache.look_up(&key(0)), Lookup::Known(_)));
        fill(1000);
        assert!(matches!(cache.look_up(&key(0)), Lookup::Known(_)));
        fill(2000);
        fill(3000);
        assert!(!matches!(cache.look_up(&key(0)), Lookup::Known(_)));
        let state = cache.state();
        let bytes: usize = [&state.recent, &state.older]
            .into_iter()
            .flat_map(Covers::values)
            .map(|cover| cover.alpha.len())
            .sum();
        assert!(bytes <= 2 * (HALF + LARGEST));
    }
}
