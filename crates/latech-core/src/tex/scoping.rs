//! Keep one original value per local identity and scope.
//!
//! A global assignment updates the existing saved values in every scope.
//! The identity remains saved: a following local assignment must still
//! restore that latest global value, rather than retaining another history.

use super::{Key, TexEngine};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum SavedKey {
    Meaning(Key),
    Count(u16),
    Catcode(char),
    Toks(u16),
    MathFamilyFont(u8, super::fonts::MathFontSize),
}

impl TexEngine<'_> {
    /// Nested groups save independently; register aliases share one index.
    pub(super) fn save_local_once(&mut self, key: SavedKey) -> bool {
        self.groups
            .last_mut()
            .is_some_and(|group| group.saved.insert(key))
    }
}
