//! Meanings use the engine's stable interned control IDs directly. Small pages
//! keep late definitions from allocating one full meaning for every earlier,
//! unbound name. Only non-ASCII active characters need a hash table.

use super::{CatCode, Key, Meaning, Primitive, TexTokenKind};
use std::collections::HashMap;
use std::ops::Index;
use std::rc::Rc;

const PAGE_BITS: usize = 5;
const PAGE_LEN: usize = 1 << PAGE_BITS;
type Page = [Option<Meaning>; PAGE_LEN];
type AsciiActive = [Option<Meaning>; 128];

#[derive(Clone, Copy, Default)]
pub(super) enum TimeWatch {
    #[default]
    Inactive,
    Watching([u32; 2], Seed),
    Observed,
}

/// A macro that the host can recompute from the job time, like the constants.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Seed {
    #[default]
    Absent,
    /// The next control sequence to receive a meaning holds the derived value.
    Pending,
    Derived(u32),
}

#[derive(Clone, Default)]
pub(super) struct Bindings {
    // Only internal, source-map-allocated IDs can create entries. File/token
    // limits bound their names; an unbound name costs only a directory slot
    // per PAGE_LEN IDs, rather than a complete Meaning slot per ID.
    controls: Vec<Option<Rc<Page>>>,
    // Bits can collide or outlive a binding. Only a clear bit is conclusive.
    outer_controls: u64,
    parameter_controls: u64,
    conditional_controls: [u64; 4],
    ascii_active: Option<Rc<AsciiActive>>,
    unicode_active: HashMap<char, Meaning>,
    watch_mask: std::cell::Cell<u64>,
    time_watch: std::cell::Cell<TimeWatch>,
    watched: std::cell::Cell<Option<std::num::NonZeroU32>>,
}

impl Meaning {
    fn is_outer(&self) -> bool {
        match self {
            Self::Primitive(super::alignments::END_TEMPLATE) => true,
            Self::Macro(definition) => definition.outer,
            _ => false,
        }
    }

    fn is_parameter_alias(&self) -> bool {
        matches!(
            self,
            Self::Token(TexTokenKind::Character(_, CatCode::Parameter))
        )
    }

    fn is_conditional_or_delimiter(&self) -> bool {
        matches!(
            self,
            Self::Primitive(p)
                if super::conditionals::is_conditional(*p)
                    || matches!(p, Primitive::Or | Primitive::Else | Primitive::Fi)
        )
    }
}

impl Bindings {
    pub(super) fn encode_format(
        &self,
        encoder: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        let count = self
            .controls
            .iter()
            .flatten()
            .map(|page| page.iter().flatten().count())
            .sum();
        encoder.usize(count)?;
        for (page, entries) in self.controls.iter().enumerate() {
            let Some(entries) = entries else {
                continue;
            };
            for (slot, meaning) in entries.iter().enumerate() {
                if let Some(meaning) = meaning {
                    encoder.u32(((page << PAGE_BITS) | slot) as u32)?;
                    encoder.meaning(meaning)?;
                }
            }
        }
        self.encode_active(encoder)
    }

    fn encode_active(
        &self,
        encoder: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        let mut active: Vec<_> = self.unicode_active.iter().map(|(&ch, m)| (ch, m)).collect();
        if let Some(table) = &self.ascii_active {
            for (index, entry) in table.iter().enumerate() {
                if let Some(meaning) = entry {
                    active.push((char::from(index as u8), meaning));
                }
            }
        }
        active.sort_unstable_by_key(|&(character, _)| character);
        encoder.usize(active.len())?;
        for (character, meaning) in active {
            encoder.char(character)?;
            encoder.meaning(meaning)?;
        }
        Ok(())
    }

    pub(super) fn decode_format(
        decoder: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        let mut bindings = Self::default();
        let count = decoder.count(decoder.source_map.names.len(), 5)?;
        let mut previous = None;
        for _ in 0..count {
            let id = decoder.name_id()?;
            if previous.is_some_and(|previous| id <= previous) {
                return decoder.fail("unordered or duplicate control meanings");
            }
            previous = Some(id);
            let page = id as usize >> PAGE_BITS;
            if page >= bindings.controls.len() {
                decoder.claim(
                    (page + 1 - bindings.controls.len()) * std::mem::size_of::<Option<Rc<Page>>>(),
                )?;
                bindings
                    .controls
                    .try_reserve(page + 1 - bindings.controls.len())
                    .map_err(|_| "could not allocate native format control directory")?;
                bindings.controls.resize_with(page + 1, || None);
            }
            if bindings.controls[page].is_none() {
                decoder.claim(std::mem::size_of::<Page>() + 2 * std::mem::size_of::<usize>())?;
            }
            let meaning = decoder.meaning()?;
            bindings.insert(Key::Control(id), meaning);
        }
        let count = decoder.count(0x11_0000, 5)?;
        let mut previous = None;
        for index in 0..count {
            let character = decoder.character_code()?;
            if previous.is_some_and(|previous| character <= previous) {
                return decoder.fail("unordered or duplicate active meanings");
            }
            if character.is_ascii() {
                if bindings.ascii_active.is_none() {
                    decoder.claim(
                        std::mem::size_of::<AsciiActive>() + 2 * std::mem::size_of::<usize>(),
                    )?;
                }
            } else if bindings.unicode_active.is_empty() {
                // Active meanings are sorted, so every remaining key is non-ASCII.
                bindings.unicode_active = decoder.map(count - index)?;
            }
            previous = Some(character);
            bindings.insert(Key::Active(character), decoder.meaning()?);
        }
        Ok(bindings)
    }

    /// Encode only what differs from the bindings this copy started with.
    pub(super) fn encode_changes(
        &self,
        base: &Self,
        encoder: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        let same = |a: &Meaning, b: &Meaning| match (a, b) {
            (Meaning::Macro(a), Meaning::Macro(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        for index in 0..self.controls.len().max(base.controls.len()) {
            let page = self.controls.get(index).and_then(Option::as_ref);
            let old = base.controls.get(index).and_then(Option::as_ref);
            if let (Some(page), Some(old)) = (page, old)
                && Rc::ptr_eq(page, old)
            {
                continue;
            }
            for slot in 0..PAGE_LEN {
                let meaning = page.and_then(|page| page[slot].as_ref());
                match (meaning, old.and_then(|old| old[slot].as_ref())) {
                    (None, None) => continue,
                    (Some(a), Some(b)) if same(a, b) => continue,
                    _ => {}
                }
                encoder.u32(((index << PAGE_BITS) | slot) as u32)?;
                encoder.bool(meaning.is_some())?;
                if let Some(meaning) = meaning {
                    encoder.meaning(meaning)?;
                }
            }
        }
        encoder.u32(u32::MAX)?;
        self.encode_active(encoder)
    }

    fn update_watch_mask(&self) {
        let mut mask = 0u64;
        if let Some(id) = self.watched.get() {
            mask |= 1u64.wrapping_shl(id.get());
        }
        if let TimeWatch::Watching([a, b], seed) = self.time_watch.get() {
            mask |= 1u64.wrapping_shl(a) | 1u64.wrapping_shl(b);
            match seed {
                Seed::Absent => {}
                Seed::Pending => mask = u64::MAX,
                Seed::Derived(id) => mask |= 1u64.wrapping_shl(id),
            }
        }
        self.watch_mask.set(mask);
    }

    pub(super) fn set_time_watch(&self, watch: TimeWatch) {
        self.time_watch.set(watch);
        self.update_watch_mask();
    }

    pub(super) fn time_watch(&self) -> TimeWatch {
        self.time_watch.get()
    }

    pub(super) fn watch(&self, id: u32) {
        self.watched.set(std::num::NonZeroU32::new(id));
        self.update_watch_mask();
    }

    pub(super) fn watched(&self) -> Option<u32> {
        self.watched.get().map(std::num::NonZeroU32::get)
    }

    #[inline(always)]
    pub(super) fn outer_mask(&self) -> u64 {
        self.outer_controls
    }

    #[inline(always)]
    pub(super) fn parameter_mask(&self) -> u64 {
        self.parameter_controls
    }

    #[inline(always)]
    pub(super) fn may_be_conditional_control(&self, id: u32) -> bool {
        (self.conditional_controls[(id as usize >> 6) & 3] & (1u64 << (id & 63))) != 0
    }

    #[inline(always)]
    fn observe(&self, id: u32) {
        if self.watch_mask.get() & 1u64.wrapping_shl(id) != 0 {
            self.observe_slow(id);
        }
    }

    #[cold]
    #[inline(never)]
    fn observe_slow(&self, id: u32) {
        let mut changed = false;
        if self.watched.get().map_or(0, std::num::NonZeroU32::get) == id {
            self.watched.set(None);
            changed = true;
        }
        if let TimeWatch::Watching(ids, seed) = self.time_watch.get()
            && (ids.contains(&id) || seed == Seed::Derived(id))
        {
            self.time_watch.set(TimeWatch::Observed);
            changed = true;
        }
        if changed {
            self.update_watch_mask();
        }
    }

    // Every watched meaning is a non-outer macro or a mathchardef constant, and
    // refreshing it changes only its value. The three queries below therefore
    // reveal nothing about the clock. Only `get` and assignments count as uses.
    // The masks can collide, so an inspection after a match must not count either.
    #[inline]
    pub(super) fn is_outer(&self, key: Key) -> bool {
        if let Key::Control(id) = key
            && self.outer_controls & 1u64.wrapping_shl(id) == 0
        {
            return false;
        }
        self.probe(&key).is_some_and(Meaning::is_outer)
    }

    #[inline]
    pub(super) fn parameter_alias(&self, id: u32) -> Option<char> {
        if self.parameter_controls & 1u64.wrapping_shl(id) == 0 {
            return None;
        }
        match self.peek(id) {
            Some(Meaning::Token(TexTokenKind::Character(ch, CatCode::Parameter))) => Some(*ch),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn conditional_primitive(&self, key: Key) -> Option<Primitive> {
        if let Key::Control(id) = key
            && !self.may_be_conditional_control(id)
        {
            return None;
        }
        match self.probe(&key) {
            Some(Meaning::Primitive(primitive)) => Some(*primitive),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn get(&self, key: &Key) -> Option<&Meaning> {
        match *key {
            Key::Control(id) => {
                self.observe(id);
                let index = id as usize;
                self.controls.get(index >> PAGE_BITS)?.as_deref()?[index & (PAGE_LEN - 1)].as_ref()
            }
            Key::Active(character) => self.active_meaning(character),
        }
    }

    #[inline(always)]
    fn probe(&self, key: &Key) -> Option<&Meaning> {
        match *key {
            Key::Control(id) => self.peek(id),
            Key::Active(_) => self.get(key),
        }
    }

    /// Inspect a control for the host, without recording a use by the document.
    #[inline]
    pub(super) fn peek(&self, id: u32) -> Option<&Meaning> {
        let index = id as usize;
        self.controls.get(index >> PAGE_BITS)?.as_deref()?[index & (PAGE_LEN - 1)].as_ref()
    }

    #[inline(never)]
    fn active_meaning(&self, character: char) -> Option<&Meaning> {
        if character.is_ascii() {
            self.ascii_active.as_ref()?[character as usize].as_ref()
        } else {
            self.unicode_active.get(&character)
        }
    }

    pub(super) fn insert(&mut self, key: Key, meaning: Meaning) -> Option<Meaning> {
        match key {
            Key::Control(id) => {
                self.observe(id);
                if let TimeWatch::Watching(ids, Seed::Pending) = self.time_watch.get() {
                    self.set_time_watch(TimeWatch::Watching(ids, Seed::Derived(id)));
                }
                if meaning.is_outer() {
                    self.outer_controls |= 1u64.wrapping_shl(id);
                }
                if meaning.is_parameter_alias() {
                    self.parameter_controls |= 1u64.wrapping_shl(id);
                }
                if meaning.is_conditional_or_delimiter() {
                    self.conditional_controls[(id as usize >> 6) & 3] |= 1u64 << (id & 63);
                }
                let index = id as usize;
                let page = index >> PAGE_BITS;
                if self.controls.len() <= page {
                    self.controls.resize_with(page + 1, || None);
                }
                let entries = self.controls[page]
                    .get_or_insert_with(|| Rc::new(std::array::from_fn(|_| None)));
                Rc::make_mut(entries)[index & (PAGE_LEN - 1)].replace(meaning)
            }
            Key::Active(character) if character.is_ascii() => {
                let table = self
                    .ascii_active
                    .get_or_insert_with(|| Rc::new(std::array::from_fn(|_| None)));
                Rc::make_mut(table)[character as usize].replace(meaning)
            }
            Key::Active(character) => self.unicode_active.insert(character, meaning),
        }
    }

    pub(super) fn remove(&mut self, key: &Key) -> Option<Meaning> {
        match *key {
            Key::Control(id) => {
                self.observe(id);
                let index = id as usize;
                let page = self.controls.get_mut(index >> PAGE_BITS)?;
                let entries = Rc::make_mut(page.as_mut()?);
                let previous = entries[index & (PAGE_LEN - 1)].take();
                if previous.is_some() && entries.iter().all(Option::is_none) {
                    *page = None;
                    self.trim_directory();
                }
                previous
            }
            Key::Active(character) if character.is_ascii() => {
                Rc::make_mut(self.ascii_active.as_mut()?)[character as usize].take()
            }
            Key::Active(character) => self.unicode_active.remove(&character),
        }
    }

    pub(super) fn retain(&mut self, mut keep: impl FnMut(&Key, &Meaning) -> bool) {
        for (page_index, page) in self.controls.iter_mut().enumerate() {
            let Some(entries) = page else {
                continue;
            };
            for (slot, entry) in Rc::make_mut(entries).iter_mut().enumerate() {
                let id = ((page_index << PAGE_BITS) | slot) as u32;
                if entry
                    .as_ref()
                    .is_some_and(|meaning| !keep(&Key::Control(id), meaning))
                {
                    *entry = None;
                }
            }
            if entries.iter().all(Option::is_none) {
                *page = None;
            }
        }
        self.trim_directory();
        if let Some(table) = &mut self.ascii_active {
            for (index, entry) in Rc::make_mut(table).iter_mut().enumerate() {
                if entry
                    .as_ref()
                    .is_some_and(|meaning| !keep(&Key::Active(char::from(index as u8)), meaning))
                {
                    *entry = None;
                }
            }
            if table.iter().all(Option::is_none) {
                self.ascii_active = None;
            }
        }
        self.unicode_active
            .retain(|character, meaning| keep(&Key::Active(*character), meaning));
    }

    fn trim_directory(&mut self) {
        while self.controls.last().is_some_and(Option::is_none) {
            self.controls.pop();
        }
    }
}

impl Index<&Key> for Bindings {
    type Output = Meaning;

    fn index(&self, key: &Key) -> &Self::Output {
        self.get(key).expect("control sequence has a meaning")
    }
}
