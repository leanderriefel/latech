//! Decoded glyph geometry that outlives one expression.
//!
//! A font keeps every glyph that math layout, SVG output or the rasterizer has
//! decoded, so each of them reads the same outline. Slots exist only for used
//! ranges of identifiers, and a font stops keeping glyphs once they hold
//! `MAX_POINTS` charged points. Later glyphs are decoded for each expression.

use std::ops::Deref;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use crate::{Font, GlyphOutline};

const PAGE: usize = 64;
const MAX_POINTS: usize = 2 * 1024 * 1024;

type Page = Box<[OnceLock<Box<CachedGlyph>>]>;

#[derive(Default)]
pub(crate) struct GlyphCache {
    pages: OnceLock<Box<[OnceLock<Page>]>>,
    points: AtomicUsize,
}

impl GlyphCache {
    /// The slot of an identifier below `glyph_count`.
    fn slot(&self, id: u16, glyph_count: u16) -> Option<&OnceLock<Box<CachedGlyph>>> {
        fn empty<T>(length: usize) -> Box<[OnceLock<T>]> {
            (0..length).map(|_| OnceLock::new()).collect()
        }
        let pages = self
            .pages
            .get_or_init(|| empty(usize::from(glyph_count).div_ceil(PAGE)));
        let page = pages.get(usize::from(id) / PAGE)?;
        page.get_or_init(|| empty(PAGE)).get(usize::from(id) % PAGE)
    }
}

pub(crate) struct CachedGlyph {
    id: u16,
    pub outline: GlyphOutline,
    /// `outline.point_count()`, which shared rendering budgets charge.
    pub points: usize,
    pub empty: bool,
    ink: OnceLock<Option<[f32; 4]>>,
    path: OnceLock<String>,
    signed: AtomicBool,
    steps: OnceLock<Box<SignatureSteps>>,
}

impl CachedGlyph {
    fn new(id: u16, outline: GlyphOutline) -> Self {
        Self {
            id,
            points: outline.point_count(),
            empty: outline.is_empty(),
            outline,
            ink: OnceLock::new(),
            path: OnceLock::new(),
            signed: AtomicBool::new(false),
            steps: OnceLock::new(),
        }
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    pub fn ink_bounds(&self) -> Option<[f32; 4]> {
        *self.ink.get_or_init(|| self.outline.ink_bounds())
    }

    pub fn path(&self) -> &str {
        self.path.get_or_init(|| self.outline.svg_path())
    }

    /// Continues an FNV-1a signature over the identifier and the path.
    pub fn sign(&self, signature: u64) -> u64 {
        let bytes = self.id.to_le_bytes();
        let path = self.path();
        // The table repays its size only when the glyph is signed again.
        if !self.signed.swap(true, Relaxed) {
            return sign(signature, bytes.into_iter().chain(path.bytes()));
        }
        self.steps
            .get_or_init(|| Box::new(SignatureSteps::new(bytes.len() + path.len())))
            .apply(signature, || bytes.into_iter().chain(path.bytes()))
    }
}

/// A glyph that the font or, past the cache's limit, one expression owns.
pub(crate) enum GlyphRef<'a> {
    Shared(&'a CachedGlyph),
    Owned(Box<CachedGlyph>),
}

impl Deref for GlyphRef<'_> {
    type Target = CachedGlyph;

    fn deref(&self) -> &CachedGlyph {
        match self {
            Self::Shared(glyph) => glyph,
            Self::Owned(glyph) => glyph,
        }
    }
}

impl Font<'_> {
    pub(crate) fn cached_glyph(&self, id: u16) -> Result<GlyphRef<'_>, String> {
        let slot = self.glyph_cache().slot(id, self.glyph_count());
        if let Some(glyph) = slot.and_then(OnceLock::get) {
            return Ok(GlyphRef::Shared(glyph));
        }
        let glyph = Box::new(CachedGlyph::new(id, self.outline(id)?));
        let points = &self.glyph_cache().points;
        let Some(slot) = slot else {
            return Ok(GlyphRef::Owned(glyph));
        };
        // Each retained glyph can also own 256 signature constants. A
        // minimum charge caps even empty or tiny glyphs at 8192 entries.
        let count = glyph.points.max(256);
        if points
            .fetch_update(Relaxed, Relaxed, |used| {
                (used + count <= MAX_POINTS).then_some(used + count)
            })
            .is_err()
        {
            return Ok(GlyphRef::Owned(glyph));
        }
        if slot.set(glyph).is_err() {
            points.fetch_sub(count, Relaxed);
        }
        Ok(GlyphRef::Shared(slot.get().expect("initialized glyph")))
    }
}

pub(crate) const SIGNATURE_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const SIGNATURE_PRIME: u64 = 0x100_0000_01b3;

fn sign(signature: u64, bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(signature, |signature, byte| {
        (signature ^ u64::from(byte)).wrapping_mul(SIGNATURE_PRIME)
    })
}

/// The effect of signing one glyph, which the signature's low byte selects.
///
/// An FNV-1a step xors a byte into the low byte and multiplies. Multiplication
/// carries only upward, so the higher bits never reach a later low byte and
/// pass through a whole glyph as one product. What remains is a constant for
/// each of the 256 starting low bytes.
struct SignatureSteps {
    power: u64,
    /// Zero marks a constant that is still unknown.
    constants: [AtomicU64; 256],
}

impl SignatureSteps {
    fn new(bytes: usize) -> Self {
        let steps = u32::try_from(bytes).expect("bounded glyph path length");
        Self {
            power: SIGNATURE_PRIME.wrapping_pow(steps),
            constants: [const { AtomicU64::new(0) }; 256],
        }
    }

    fn apply<I: Iterator<Item = u8>>(&self, signature: u64, bytes: impl FnOnce() -> I) -> u64 {
        let constant = &self.constants[usize::from(signature as u8)];
        let product = signature.wrapping_mul(self.power);
        match constant.load(Relaxed) {
            0 => {
                let signed = sign(signature, bytes());
                constant.store(signed.wrapping_sub(product), Relaxed);
                signed
            }
            known => product.wrapping_add(known),
        }
    }
}

/// The distinct glyphs of one expression in order of first use.
pub(crate) struct UsedGlyphs<'a> {
    /// Open-addressed identifiers with one more than the position in `items`.
    slots: Vec<(u16, u16)>,
    items: Vec<GlyphRef<'a>>,
}

impl<'a> UsedGlyphs<'a> {
    /// `pieces` bounds the number of distinct glyphs and is below `u16::MAX`.
    pub fn new(pieces: usize) -> Self {
        Self {
            slots: vec![(0, 0); (pieces * 2).next_power_of_two()],
            items: Vec::new(),
        }
    }

    fn slot(&self, id: u16) -> usize {
        let mask = self.slots.len() - 1;
        let mut slot = ((usize::from(id) * 0x9e35) >> 4) & mask;
        while self.slots[slot].1 != 0 && self.slots[slot].0 != id {
            slot = (slot + 1) & mask;
        }
        slot
    }

    pub fn get_or_insert<E>(
        &mut self,
        id: u16,
        create: impl FnOnce() -> Result<GlyphRef<'a>, E>,
    ) -> Result<&CachedGlyph, E> {
        let slot = self.slot(id);
        let mut position = usize::from(self.slots[slot].1);
        if position == 0 {
            self.items.push(create()?);
            position = self.items.len();
            self.slots[slot] = (id, u16::try_from(position).expect("glyph limit"));
        }
        Ok(&self.items[position - 1])
    }

    pub fn get(&self, id: u16) -> &CachedGlyph {
        &self.items[usize::from(self.slots[self.slot(id)].1) - 1]
    }

    pub fn iter(&self) -> impl Iterator<Item = &CachedGlyph> {
        self.items.iter().map(|glyph| &**glyph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_signature_steps_match_direct_signing_from_every_low_byte() {
        let path = "M12-7.5Q3 4 5 6Z".repeat(20);
        let steps = SignatureSteps::new(path.len());
        for high in [0, 0x9e37_79b9_7f4a_7c00, u64::MAX << 8] {
            for low in 0..256 {
                let signature = high | low;
                assert_eq!(
                    steps.apply(signature, || path.bytes()),
                    sign(signature, path.bytes())
                );
            }
        }
    }

    #[test]
    fn cached_glyphs_keep_their_outline_and_signature() {
        let font = Font::bundled().unwrap();
        for ch in ['a', '∑', ' '] {
            let id = font.glyph(ch).unwrap().id;
            let outline = font.outline(id).unwrap();
            let first = font.cached_glyph(id).unwrap();
            let again = font.cached_glyph(id).unwrap();
            assert!(std::ptr::eq(&*first, &*again));
            assert_eq!(first.path(), outline.svg_path());
            assert_eq!(first.ink_bounds(), outline.ink_bounds());
            assert_eq!(first.points, outline.point_count());
            assert_eq!(first.empty, outline.is_empty());
            let expected = first.sign(SIGNATURE_SEED);
            assert_eq!(first.sign(SIGNATURE_SEED), expected);
            assert_eq!(first.sign(SIGNATURE_SEED), expected);
        }
        assert!(font.cached_glyph(font.glyph_count()).is_err());
    }

    #[test]
    fn used_glyphs_keep_first_use_order_under_collisions() {
        let font = Font::bundled().unwrap();
        let ids: Vec<u16> = (0..200).map(|id| id * 8 % 1024).collect();
        let mut used = UsedGlyphs::new(ids.len());
        for &id in &ids {
            let glyph = used.get_or_insert(id, || font.cached_glyph(id)).unwrap();
            assert_eq!(glyph.id(), id);
        }
        let mut distinct = Vec::new();
        for id in ids {
            assert_eq!(used.get(id).id(), id);
            if !distinct.contains(&id) {
                distinct.push(id);
            }
        }
        assert!(used.iter().map(CachedGlyph::id).eq(distinct));
    }
}
