//! Interned spellings. A document repeats a few hundred commands thousands of
//! times, so every fact that depends only on a spelling is looked up once.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use super::*;

/// Index of a spelling in its tree's name table.
pub type NameId = u32;

/// A shared, immutable spelling that behaves like a string slice.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(Arc<str>);

impl Name {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// What the analysis passes need to know about a control sequence, as bits.
/// Each pass skips the commands without one of its bits.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Class(u32);

impl Class {
    pub const LET: Self = Self(1);
    pub const BEGIN: Self = Self(1 << 1);
    pub const INLINE_VERBATIM: Self = Self(1 << 2);
    pub const CUSTOM_VERBATIM: Self = Self(1 << 3);
    /// Read by the tokenizer before the next command.
    pub const TOKENIZE: Self =
        Self(Self::LET.0 | Self::BEGIN.0 | Self::INLINE_VERBATIM.0 | Self::CUSTOM_VERBATIM.0);
    pub const PROTECTS: Self = Self(1 << 4);
    pub const TEXT_BODY: Self = Self(1 << 5);
    /// Can add a symbol other than a macro reference.
    pub const DECLARES: Self = Self(1 << 7);
    /// Its macro reference needs more than the token's own spelling and span.
    pub const IRREGULAR: Self = Self(1 << 8);
    pub const CATEGORY: Self = Self(1 << 9);
    pub const CONDITIONAL_SCAN: Self = Self(1 << 10);
    pub const CONDITIONAL_NAMES: Self = Self(1 << 11);
    /// Reads source bytes up to the next command, or the one after that.
    pub const RAW_OPERANDS: Self = Self(1 << 12);
    /// Reads source bytes at some distance.
    pub const RAW_LINE: Self = Self(1 << 14);
    pub const CITES: Self = Self(1 << 13);

    pub fn has(self, any: Self) -> bool {
        self.0 & any.0 != 0
    }

    pub(super) fn of(text: &str) -> Self {
        if !text.starts_with('\\') {
            return Self::default();
        }
        let definition = matches!(text, "\\def" | "\\edef" | "\\gdef" | "\\xdef");
        let declaration = LatexDeclaration::parse(text);
        let command_declaration = declaration.is_some_and(LatexDeclaration::is_command);
        let bits = [
            (Self::LET, text == "\\let"),
            (Self::BEGIN, text == "\\begin"),
            (Self::INLINE_VERBATIM, is_inline_verbatim(text)),
            (Self::CUSTOM_VERBATIM, defines_verbatim_environment(text)),
            (Self::PROTECTS, command_may_affect_protection(text)),
            (Self::TEXT_BODY, takes_text_body(text)),
            (
                Self::DECLARES,
                definition
                    || declaration.is_some()
                    || matches!(text, "\\font" | "\\let" | "\\label" | "\\begin" | "\\end")
                    || is_register_definition(text)
                    || section_level(text).is_some()
                    || Reference::form(text).is_some(),
            ),
            (
                Self::IRREGULAR,
                text == "\\csname" || has_own_syntax(text) || text.trim() != text,
            ),
            (Self::CATEGORY, changes_categories(text)),
            (Self::RAW_OPERANDS, matches!(text, "\\csname" | "\\font")),
            (
                Self::RAW_LINE,
                matches!(text, "\\endinput" | "\\IncludeInRelease"),
            ),
            (Self::CITES, citations::is_indexed(text)),
            (
                Self::CONDITIONAL_SCAN,
                definition
                    || text.starts_with("\\if")
                    || matches!(
                        text,
                        "\\newcommand"
                            | "\\renewcommand"
                            | "\\csname"
                            | "\\endcsname"
                            | "\\expandafter"
                            | "\\IncludeInRelease"
                            | "\\EndIncludeInRelease"
                            | "\\endinput"
                            | "\\newif"
                            | "\\loop"
                            | "\\repeat"
                            | "\\let"
                            | "\\else"
                            | "\\or"
                            | "\\fi"
                    ),
            ),
            (
                Self::CONDITIONAL_NAMES,
                definition
                    || command_declaration
                    || matches!(
                        text,
                        "\\newif"
                            | "\\let"
                            | "\\FamilyBoolKey"
                            | "\\SetupKeyvalOptions"
                            | "\\DeclareBoolOption"
                    ),
            ),
        ];
        Self(
            bits.iter()
                .filter(|(_, set)| *set)
                .fold(0, |all, (bit, _)| all | bit.0),
        )
    }
}

#[derive(Clone)]
struct Entry {
    name: Name,
    class: Class,
}

/// Append-only table of spellings. Identifiers stay valid until the next
/// [`Names::prune`] that starts a new generation.
#[derive(Clone, Default)]
pub struct Names {
    entries: Vec<Entry>,
    /// Open addressing with linear probing over a power of two: hash and index.
    slots: Vec<(u32, u32)>,
    bytes: usize,
    generation: u32,
    /// Entries and bytes after the first parse with this generation.
    fresh: (usize, usize),
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

const EMPTY: u32 = u32::MAX;

/// Multiply and fold eight bytes at a time. Spellings are short.
#[inline]
fn hash(text: &[u8]) -> u32 {
    const MULTIPLIER: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut state = text.len() as u64;
    let mut mix = |word: u64| {
        state = (state ^ word).wrapping_mul(MULTIPLIER);
        state ^= state >> 32;
    };
    let (words, rest) = text.as_chunks::<8>();
    for &word in words {
        mix(u64::from_le_bytes(word));
    }
    if !rest.is_empty() {
        mix(rest
            .iter()
            .fold(0, |word, &byte| word << 8 | u64::from(byte)));
    }
    state as u32
}

/// Spellings are too short to pay for a call into the platform's `memcmp`.
#[inline]
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b)
}

impl Names {
    /// Distinguishes the identifiers of this table from those before a prune.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Every spelling in identifier order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &str> {
        self.entries.iter().map(|entry| entry.name.as_str())
    }

    pub fn get(&self, id: NameId) -> &Name {
        &self.entries[id as usize].name
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(super) fn class(&self, id: NameId) -> Class {
        self.entries[id as usize].class
    }

    #[inline]
    fn probe(&self, text: &str, hash: u32) -> Result<u32, usize> {
        let mask = self.slots.len() - 1;
        let mut slot = hash as usize & mask;
        loop {
            let (stored, id) = self.slots[slot];
            if id == EMPTY {
                return Err(slot);
            }
            if stored == hash && same(self.entries[id as usize].name.as_bytes(), text.as_bytes()) {
                return Ok(id);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(super) fn find(&self, text: &str) -> Option<NameId> {
        if self.slots.is_empty() {
            return None;
        }
        self.probe(text, hash(text.as_bytes())).ok()
    }

    #[inline]
    pub(super) fn intern(&mut self, text: &str) -> NameId {
        // Keep at least half of the slots empty.
        if self.slots.len() <= 2 * self.entries.len() {
            self.grow();
        }
        let hash = hash(text.as_bytes());
        match self.probe(text, hash) {
            Ok(id) => id,
            Err(slot) => self.insert(text, hash, slot),
        }
    }

    #[cold]
    #[inline(never)]
    fn insert(&mut self, text: &str, hash: u32, slot: usize) -> NameId {
        let id = self.entries.len() as u32;
        self.slots[slot] = (hash, id);
        self.bytes += text.len();
        self.entries.push(Entry {
            name: Name(text.into()),
            class: Class::of(text),
        });
        id
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let mut slots = vec![(0, EMPTY); (4 * self.entries.len()).max(256).next_power_of_two()];
        let mask = slots.len() - 1;
        for &(hash, id) in self.slots.iter().filter(|(_, id)| *id != EMPTY) {
            let mut slot = hash as usize & mask;
            while slots[slot].1 != EMPTY {
                slot = (slot + 1) & mask;
            }
            slots[slot] = (hash, id);
        }
        self.slots = slots;
    }

    /// Whether edits have left many more spellings than the last full parse
    /// with an empty table used.
    pub(super) fn is_stale(&self) -> bool {
        self.entries.len() > 2 * self.fresh.0 + 1024 || self.bytes > 2 * self.fresh.1 + (64 << 10)
    }

    /// Forget every spelling when most of them are stale. Only call this while
    /// rebuilding everything that stores an identifier, then [`Self::settle`].
    pub(super) fn prune(&mut self) {
        if self.is_stale() {
            *self = Self {
                generation: self.generation.wrapping_add(1),
                ..Self::default()
            };
        }
    }

    /// Note how many spellings a parse that started with an empty table needed.
    pub(super) fn settle(&mut self) {
        if self.fresh == (0, 0) {
            self.fresh = (self.entries.len(), self.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_keep_their_identifiers_across_growth() {
        let mut names = Names::default();
        let spelling = |i: usize| format!("\\name{i}{}", "x".repeat(i % 19));
        for i in 0..2000 {
            assert_eq!(names.find(&spelling(i)), None);
            assert_eq!(names.intern(&spelling(i)), i as u32);
        }
        for i in 0..2000 {
            assert_eq!(names.intern(&spelling(i)), i as u32);
            assert_eq!(names.find(&spelling(i)), Some(i as u32));
            assert_eq!(names.get(i as u32), spelling(i).as_str());
        }
        assert_eq!(names.len(), 2000);
        let generation = names.generation();
        names.settle();
        names.prune();
        assert_eq!((names.len(), names.generation()), (2000, generation));
        for i in 2000..5100 {
            names.intern(&spelling(i));
        }
        names.prune();
        assert_eq!((names.len(), names.generation()), (0, generation + 1));
        assert_eq!(names.find("\\name0"), None);
        assert_eq!(names.intern("a"), 0);
    }
}
