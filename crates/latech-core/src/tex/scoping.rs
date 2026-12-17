//! TeX equivalents keep their assignment level independently of their value.
//! The save stack retains earlier local assignments even after a global write.

use super::boxes::TexBox;
use super::characters::Table;
use super::dimensions::{RegisterKind, SavedMeasurement};
use super::fonts::MathFontSize;
use super::paragraph::PenaltyKind;
use super::parameters::{TRACING_ASSIGNS, TRACING_RESTORES};
use super::register_map::RegisterMap;
use super::{CatCode, Key, Meaning, TexCodeLimits, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::collections::hash_map::Entry;
use std::rc::Rc;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum SavedKey {
    Character(Table, char),
    Sfcode(char),
    Parshape,
    Penalties(PenaltyKind),
    Font,
    Box(u16),
    MathFamilyFont(u8, MathFontSize),
    IntegerParameter(usize),
    Meaning(Key),
    Catcode(char),
    Count(u16),
    Toks(u16),
    Measurement(RegisterKind, u16),
    MeasurementFont,
}

impl SavedKey {
    fn is_sparse(self) -> bool {
        matches!(
            self,
            Self::Box(256..=32767)
                | Self::Count(256..=32767)
                | Self::Toks(256..=32767)
                | Self::Measurement(_, 256..=32767)
        )
    }
}

#[derive(Clone)]
pub(super) enum SavedValue {
    Character(Table, char, i64),
    Sfcode(char, i64),
    Parshape(Rc<[(i64, i64)]>),
    Penalties(PenaltyKind, Option<Rc<[i64]>>),
    Font(u16),
    Box(u16, Option<Rc<TexBox>>),
    MathFamilyFont(u8, MathFontSize, u16),
    IntegerParameter(usize, i64),
    Meaning(Key, Option<Meaning>),
    Catcode(char, CatCode),
    Count(u16, Option<i64>),
    Toks(u16, Rc<[TexToken]>),
    Measurement(SavedMeasurement),
    MeasurementFont(i64, i64, bool),
}

impl SavedValue {
    fn key(&self) -> SavedKey {
        match *self {
            Self::Character(table, ch, _) => SavedKey::Character(table, ch),
            Self::Sfcode(ch, _) => SavedKey::Sfcode(ch),
            Self::Parshape(_) => SavedKey::Parshape,
            Self::Penalties(kind, _) => SavedKey::Penalties(kind),
            Self::Font(_) => SavedKey::Font,
            Self::Box(index, _) => SavedKey::Box(index),
            Self::MathFamilyFont(family, size, _) => SavedKey::MathFamilyFont(family, size),
            Self::IntegerParameter(index, _) => SavedKey::IntegerParameter(index),
            Self::Meaning(key, _) => SavedKey::Meaning(key),
            Self::Catcode(ch, _) => SavedKey::Catcode(ch),
            Self::Count(index, _) => SavedKey::Count(index),
            Self::Toks(index, _) => SavedKey::Toks(index),
            Self::Measurement(ref saved) => saved.key(),
            Self::MeasurementFont(..) => SavedKey::MeasurementFont,
        }
    }

    fn restore(self, engine: &mut TexEngine<'_>) {
        match self {
            Self::Character(table, ch, previous) => {
                engine.restore_character_table(table, ch, previous)
            }
            Self::Meaning(key, previous) => match previous {
                Some(meaning) => {
                    engine.bindings.insert(key, meaning);
                }
                None => {
                    engine.bindings.remove(&key);
                }
            },
            Self::Font(previous) => {
                engine.fonts.current = previous;
                engine.sync_font_measurements();
            }
            Self::MathFamilyFont(family, size, previous) => {
                engine.restore_math_family_font(family, size, previous)
            }
            Self::Sfcode(ch, previous) => engine.restore_sfcode(ch, previous),
            Self::Parshape(previous) => engine.boxes.paragraphs.shape = previous,
            Self::Penalties(kind, previous) => {
                engine.boxes.paragraphs.penalties[kind as usize] = previous;
            }
            Self::Box(index, previous) => engine.store_box(index, previous),
            Self::IntegerParameter(index, previous) => engine.integer_parameters[index] = previous,
            Self::Catcode(ch, previous) => engine.set_catcode(ch, previous),
            Self::Count(index, previous) => match previous {
                Some(value) => {
                    engine.store_count(index, value);
                }
                None => {
                    engine.counts.remove(&index);
                }
            },
            Self::Toks(index, previous) => {
                engine.toks.insert(index, previous);
            }
            Self::Measurement(previous) => previous.restore(&mut engine.measurements),
            Self::MeasurementFont(em, ex, known) => {
                engine.measurements.em = em;
                engine.measurements.ex = ex;
                engine.measurements.ex_known = known;
            }
        }
    }
}

#[derive(Clone)]
struct EquivalentSave {
    previous_level: Option<usize>,
    previous: SavedValue,
}

#[derive(Clone)]
enum SaveEntry {
    Equivalent(EquivalentSave),
    SparseBoundary,
}

#[derive(Clone, Copy)]
pub(super) struct GroupBoundary {
    dense: usize,
    sparse: usize,
}

#[derive(Clone, Default)]
pub(super) struct SaveStack {
    local_levels: RegisterMap<SavedKey, usize>,
    dense: Vec<SaveEntry>,
    sparse: Vec<EquivalentSave>,
}

impl SaveStack {
    pub(super) fn boundary(&self) -> GroupBoundary {
        GroupBoundary {
            dense: self.dense.len(),
            sparse: self.sparse.len(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.dense.is_empty() && self.sparse.is_empty() && self.local_levels.is_empty()
    }

    pub(super) fn saved_boxes(&self) -> impl Iterator<Item = &Rc<TexBox>> {
        self.dense
            .iter()
            .filter_map(|entry| match entry {
                SaveEntry::Equivalent(saved) => Some(saved),
                SaveEntry::SparseBoundary => None,
            })
            .chain(&self.sparse)
            .filter_map(|saved| match &saved.previous {
                SavedValue::Box(_, Some(value)) => Some(value),
                _ => None,
            })
    }

    pub(super) fn saved_boxes_mut(&mut self) -> impl Iterator<Item = &mut Rc<TexBox>> {
        self.dense
            .iter_mut()
            .filter_map(|entry| match entry {
                SaveEntry::Equivalent(saved) => Some(saved),
                SaveEntry::SparseBoundary => None,
            })
            .chain(&mut self.sparse)
            .filter_map(|saved| match &mut saved.previous {
                SavedValue::Box(_, Some(value)) => Some(value),
                _ => None,
            })
    }
}

impl TexEngine<'_> {
    pub(super) fn assign_equivalent<T>(
        &mut self,
        key: SavedKey,
        global: bool,
        origin: Origin,
        value: T,
        previous_and_changed: impl FnOnce(&Self, &T) -> (SavedValue, bool),
        store: impl FnOnce(&mut Self, T),
    ) -> Result<(), CompileError> {
        // Assignment tracing, arithmetic and local restoration can expose the old value.
        if let SavedKey::Count(index @ 40020..=40023) = key {
            self.runtime.observe_clock(index);
        }
        // TeX82 saves a local assignment even when the value is unchanged.
        // e-TeX keeps the old assignment level in that case.
        let previous = |engine: &Self| {
            let (old, changed) = previous_and_changed(engine, &value);
            (changed || engine.code_limits() == TexCodeLimits::Tex82).then_some(old)
        };
        let tracing = self.count_value(TRACING_ASSIGNS) > 0;
        if tracing {
            // Local reassignments report only once, even at the outer level
            // where the save stack would never need to compare the values.
            let old = if global { None } else { previous(self) };
            if !global && old.is_none() {
                self.report_equivalent(key, "reassigning", origin)?;
                store(self, value);
                return Ok(());
            }
            let action = if global {
                "globally changing"
            } else {
                "changing"
            };
            self.report_equivalent(key, action, origin)?;
            self.save_equivalent(key, global, |_| old);
        } else {
            self.save_equivalent(key, global, previous);
        }
        store(self, value);
        // Setting the tracing parameter itself can enable or suppress "into".
        let trace_into = if key == SavedKey::Count(TRACING_ASSIGNS) {
            self.count_value(TRACING_ASSIGNS) > 0
        } else {
            tracing
        };
        if trace_into {
            self.report_equivalent(key, "into", origin)?;
        }
        Ok(())
    }

    /// A local write saves once per assignment level, unless a global write
    /// makes the next local write save again. The closure can elide an e-TeX
    /// reassignment of an identical value before the level is changed.
    pub(super) fn save_equivalent(
        &mut self,
        key: SavedKey,
        global: bool,
        previous: impl FnOnce(&Self) -> Option<SavedValue>,
    ) {
        let Some(group) = self.groups.last() else {
            return;
        };
        if global {
            self.saves.local_levels.remove(&key);
            return;
        }
        let level = self.groups.len();
        let previous_level = self.saves.local_levels.get(&key).copied();
        if previous_level == Some(level) {
            return;
        }
        let Some(previous) = previous(self) else {
            return;
        };
        debug_assert!(previous.key() == key);
        self.saves.local_levels.insert(key, level);
        let saved = EquivalentSave {
            previous_level,
            previous,
        };
        if key.is_sparse() {
            // e-TeX unwinds this group's sparse saves together, at the entry
            // created by its first sparse save.
            if self.saves.sparse.len() == group.saves.sparse {
                self.saves.dense.push(SaveEntry::SparseBoundary);
            }
            self.saves.sparse.push(saved);
        } else {
            self.saves.dense.push(SaveEntry::Equivalent(saved));
        }
    }

    pub(super) fn unsave(
        &mut self,
        boundary: GroupBoundary,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.saves.dense.len() == boundary.dense {
            return Ok(());
        }
        let mut tracing = self.count_value(TRACING_RESTORES) > 0;
        let mut report = Ok(());
        while self.saves.dense.len() > boundary.dense {
            match self.saves.dense.pop().expect("group has a save entry") {
                SaveEntry::Equivalent(saved) => {
                    self.unsave_equivalent(saved, origin, &mut tracing, &mut report);
                }
                SaveEntry::SparseBoundary => {
                    while self.saves.sparse.len() > boundary.sparse {
                        let saved = self.saves.sparse.pop().expect("group has a sparse save");
                        self.unsave_equivalent(saved, origin, &mut tracing, &mut report);
                    }
                }
            }
        }
        report
    }

    fn unsave_equivalent(
        &mut self,
        saved: EquivalentSave,
        origin: Origin,
        tracing: &mut bool,
        report: &mut Result<(), CompileError>,
    ) {
        let key = saved.previous.key();
        let restoring = if let Entry::Occupied(mut active) = self.saves.local_levels.entry(key) {
            debug_assert_eq!(*active.get(), self.groups.len() + 1);
            if let Some(level) = saved.previous_level {
                *active.get_mut() = level;
            } else {
                active.remove();
            }
            saved.previous.restore(self);
            true
        } else {
            false
        };
        if restoring && key == SavedKey::Count(TRACING_RESTORES) {
            *tracing = self.count_value(TRACING_RESTORES) > 0;
        }
        if *tracing && report.is_ok() {
            let action = if restoring { "restoring" } else { "retaining" };
            *report = self.report_equivalent(key, action, origin);
        }
    }
}

impl Meaning {
    /// Equivalent values compare command and payload. A macro payload is an
    /// identity (a let alias can share it), rather than equal replacement text.
    pub(super) fn same_equivalent(&self, previous: Option<&Self>) -> bool {
        match (self, previous) {
            (Self::Undefined, None | Some(Self::Undefined)) => true,
            (Self::Macro(a), Some(Self::Macro(b))) => Rc::ptr_eq(a, b),
            (Self::MathCharacter(a), Some(Self::MathCharacter(b)))
            | (Self::Font(a), Some(Self::Font(b)))
            | (Self::CountRegister(a), Some(Self::CountRegister(b)))
            | (Self::TokenRegister(a), Some(Self::TokenRegister(b))) => a == b,
            (Self::Primitive(a), Some(Self::Primitive(b))) => a == b,
            (Self::CharacterCode(a), Some(Self::CharacterCode(b))) => a == b,
            (Self::Token(a), Some(Self::Token(b))) => a == b,
            (Self::MeasurementRegister(ak, ai), Some(Self::MeasurementRegister(bk, bi))) => {
                ak == bk && ai == bi
            }
            _ => false,
        }
    }
}

impl Key {
    #[inline]
    pub(super) fn from_token(kind: TexTokenKind) -> Option<Self> {
        match kind {
            TexTokenKind::Control(id) => Some(Self::Control(id)),
            TexTokenKind::Active(ch) => Some(Self::Active(ch)),
            _ => None,
        }
    }

    pub(super) fn token(self) -> TexTokenKind {
        match self {
            Self::Control(id) => TexTokenKind::Control(id),
            Self::Active(ch) => TexTokenKind::Active(ch),
        }
    }
}
