//! Immutable expansion provenance, shared only during format initialization.
//!
//! A call site and its definition are source contexts, not execution timestamps.
//! Identical contexts can therefore share a node. A completed self tail call
//! can retain its existing context when no pending execution state refers to
//! it. Neither operation changes an arena node or its edges; saved origins and
//! IDs remain valid, and nested calls with live parent contexts stay distinct.

use super::{InputFrame, TexEngine};
use crate::{
    CompileError, ExpansionTrace, ExpansionTraces, Origin,
    source::{DefinitionIndex, MAX_FORMAT_TRACE_ENTRIES, MAX_TRACE_BYTES},
};
use std::hash::{BuildHasher, RandomState};

// The trace arena accepts 32-bit offsets and parent IDs below u32::MAX.
// Hash the same fields as a single slice. Wider origins must miss the cache
// so the arena can report the original error without truncating an offset.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Identity([u32; 7]);

impl Identity {
    fn new(call: Origin, definition: Origin, name: u32) -> Option<Self> {
        if call.expansion == Some(u32::MAX) || definition.expansion == Some(u32::MAX) {
            return None;
        }
        Some(Self([
            u32::try_from(call.span.start).ok()?,
            u32::try_from(call.span.end).ok()?,
            call.expansion.unwrap_or(u32::MAX),
            u32::try_from(definition.span.start).ok()?,
            u32::try_from(definition.span.end).ok()?,
            definition.expansion.unwrap_or(u32::MAX),
            name,
        ]))
    }
}

// Only the small recent cache keeps duplicate origins. The append-only arena
// owns every full key, including both overflow spans. A hash never proves equality.
#[derive(Clone, Copy, Default)]
struct Slot {
    hash: u32,
    trace_plus_one: u32,
}

const _: () = assert!(size_of::<Slot>() == 8 && MAX_FORMAT_TRACE_ENTRIES < u32::MAX as usize);

#[derive(Clone, Default)]
struct IdentityIndex {
    hasher: RandomState,
    slots: Vec<Slot>,
    len: usize,
}

impl IdentityIndex {
    fn find(&self, hash: u32, key: Identity, traces: &ExpansionTraces) -> Option<u32> {
        let mask = self.slots.len().checked_sub(1)?;
        let mut at = hash as usize & mask;
        loop {
            let slot = self.slots[at];
            let id = slot.trace_plus_one.checked_sub(1)?;
            if slot.hash == hash {
                let trace = traces
                    .get(id as usize)
                    .expect("recorded initialization trace");
                if Identity::new(trace.call, trace.definition, trace.name) == Some(key) {
                    return Some(id);
                }
            }
            at = (at + 1) & mask;
        }
    }

    fn reserve(&mut self) -> Result<(), std::collections::TryReserveError> {
        if self.len < self.slots.len() / 8 * 7 {
            return Ok(());
        }
        let count = (self.slots.len() * 2).max(8);
        let mut slots = Vec::new();
        slots.try_reserve_exact(count)?;
        slots.resize(count, Slot::default());
        for &slot in &self.slots {
            if slot.trace_plus_one != 0 {
                Self::place(&mut slots, slot);
            }
        }
        self.slots = slots;
        Ok(())
    }

    fn place(slots: &mut [Slot], slot: Slot) {
        let mask = slots.len() - 1;
        let mut at = slot.hash as usize & mask;
        while slots[at].trace_plus_one != 0 {
            at = (at + 1) & mask;
        }
        slots[at] = slot;
    }

    fn insert(&mut self, hash: u32, trace: u32) {
        Self::place(
            &mut self.slots,
            Slot {
                hash,
                trace_plus_one: trace + 1,
            },
        );
        self.len += 1;
    }
}

enum Lookup {
    Hit(u32),
    Miss { hash: u32 },
}

const RECENT_SLOTS: usize = 2048;

#[derive(Clone, Default)]
pub(super) struct State {
    identities: IdentityIndex,
    recent: Vec<Option<(Identity, u32)>>,
    pub(super) definitions: DefinitionIndex,
}

impl State {
    fn lookup(&mut self, identity: Identity, traces: &ExpansionTraces) -> Lookup {
        let Identity([start, _, parent, .., name]) = identity;
        let key = start ^ parent.rotate_left(11) ^ name.rotate_left(21);
        let slot = (key.wrapping_mul(0x9e37_79b1) >> (u32::BITS - RECENT_SLOTS.ilog2())) as usize;
        if let Some(Some((stored, trace))) = self.recent.get(slot)
            && *stored == identity
        {
            return Lookup::Hit(*trace);
        }

        // Promote only exact hits. Self tail calls must repeat the liveness check.
        let hash = self.identities.hasher.hash_one(identity) as u32;
        let Some(trace) = self.identities.find(hash, identity, traces) else {
            return Lookup::Miss { hash };
        };
        if self.recent.is_empty() && self.recent.try_reserve_exact(RECENT_SLOTS).is_ok() {
            self.recent.resize(RECENT_SLOTS, None);
        }
        if let Some(entry) = self.recent.get_mut(slot) {
            *entry = Some((identity, trace));
        }
        Lookup::Hit(trace)
    }
}

impl TexEngine<'_> {
    pub(super) fn record_expansion_trace(
        &mut self,
        call: Origin,
        definition: Origin,
        name: u32,
    ) -> Result<u32, CompileError> {
        if self.runtime.initialization
            && self.source_map.expansions.len() >= MAX_FORMAT_TRACE_ENTRIES
        {
            return Err(self.source_map.error(
                call,
                format!("expansion provenance limit exceeded ({MAX_FORMAT_TRACE_ENTRIES} entries)"),
            ));
        }
        self.source_map
            .expansions
            .push(
                ExpansionTrace {
                    call,
                    definition,
                    name,
                },
                &mut self.provenance.definitions,
                MAX_TRACE_BYTES,
            )
            .map_err(|message| self.source_map.error(call, message))
    }

    /// Called after argument scanning has consumed completed caller frames.
    pub(super) fn macro_expansion_trace(
        &mut self,
        call: Origin,
        definition: Origin,
        name: u32,
    ) -> Result<u32, CompileError> {
        if !self.runtime.initialization {
            return self.record_expansion_trace(call, definition, name);
        }
        let hash = match Identity::new(call, definition, name)
            .map(|key| self.provenance.lookup(key, &self.source_map.expansions))
        {
            Some(Lookup::Hit(trace)) => return Ok(trace),
            Some(Lookup::Miss { hash }) => Some(hash),
            None => None,
        };
        if let Some(trace) = call.expansion
            && self
                .source_map
                .expansions
                .get(trace as usize)
                .is_some_and(|entry| entry.name == name && entry.definition == definition)
            && !self.trace_has_pending_execution(trace)
        {
            return Ok(trace);
        }
        self.provenance.identities.reserve().map_err(|_| {
            self.source_map
                .error(call, "could not allocate initialization provenance cache")
        })?;
        let trace = self.record_expansion_trace(call, definition, name)?;
        if let Some(hash) = hash {
            self.provenance.identities.insert(hash, trace);
        }
        Ok(trace)
    }

    fn trace_has_pending_execution(&self, trace: u32) -> bool {
        let refers = |origin: Origin| origin.expansion == Some(trace);
        if self.callbacks_refer_to_trace(trace)
            || self.alignments_refer_to_trace(trace)
            || self.alignment_tails_refer_to_trace(trace)
            || self.streams_refer_to_trace(trace)
            || self.specials_refer_to_trace(trace)
            || self.marks_refer_to_trace(trace)
            || self.lookahead.is_some_and(|token| refers(token.origin))
            || self.groups.iter().any(|group| refers(group.origin))
            || self
                .conditionals
                .iter()
                .any(|conditional| refers(conditional.origin))
        {
            return true;
        }
        self.frames.iter().any(|frame| match frame {
            // next_raw replaces emitted body/argument expansion links with
            // this frame trace. Their retained token arrays need no scan.
            InputFrame::Body {
                definition,
                index,
                trace: active,
                ..
            } => *index < definition.body.len() && *active == trace,
            InputFrame::Argument {
                tokens,
                index,
                trace: active,
                ..
            } => *index < tokens.len() && *active == trace,
            InputFrame::AlignmentTemplate { trace: active, .. } => *active == trace,
            InputFrame::Replay { tokens, index, .. }
            | InputFrame::TokenList { tokens, index, .. }
            | InputFrame::Write { tokens, index }
            | InputFrame::BackedList { tokens, index } => {
                tokens[*index..].iter().any(|token| refers(token.origin))
            }
            InputFrame::EndWrite(super::streams::WriteEnd::Closing(origin)) => refers(*origin),
            InputFrame::EndWrite(_) => false,
            InputFrame::Noexpand { token } | InputFrame::BackedUp { token, .. } => {
                refers(token.origin)
            }
            InputFrame::LatexReturn { origin, .. }
            | InputFrame::CloseFrontendGroup { origin, .. }
            | InputFrame::OutputEnd { origin } => refers(*origin),
            InputFrame::Boundary | InputFrame::File { .. } => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colliding_trace_hashes_preserve_wide_origins_across_growth() {
        let mut engine = TexEngine::new_initialization("");
        let mut index = IdentityIndex::default();
        let origin = |width: usize| Origin {
            span: crate::Span {
                start: 1 << 24,
                end: (1 << 24) + width,
            },
            expansion: None,
        };
        let mut keys = Vec::new();
        for width in 255..287 {
            let call = origin(width);
            let definition = origin(300 + width);
            let id = engine.record_expansion_trace(call, definition, 0).unwrap();
            let key = Identity::new(call, definition, 0).unwrap();
            assert_eq!(
                index.find(u32::MAX, key, &engine.source_map.expansions),
                None
            );
            index.reserve().unwrap();
            index.insert(u32::MAX, id);
            keys.push(key);
        }
        let traces = &engine.source_map.expansions;
        for (id, key) in keys.into_iter().enumerate() {
            assert_eq!(index.find(u32::MAX, key, traces), Some(id as u32));
        }
        let mixed = Identity::new(origin(255), origin(556), 0).unwrap();
        assert_eq!(index.find(u32::MAX, mixed, traces), None);
    }

    #[test]
    fn format_trace_limit_keeps_the_last_valid_record() {
        let mut engine = TexEngine::new_initialization("");
        let origin = engine.source_map.main_origin();
        for index in 0..MAX_FORMAT_TRACE_ENTRIES - 1 {
            assert_eq!(
                engine.record_expansion_trace(origin, origin, 0).unwrap() as usize,
                index
            );
        }
        let last = (MAX_FORMAT_TRACE_ENTRIES - 1) as u32;
        let call = Origin {
            expansion: Some(last - 1),
            ..origin
        };
        for _ in 0..3 {
            assert_eq!(engine.macro_expansion_trace(call, origin, 1).unwrap(), last);
        }
        let error = engine
            .record_expansion_trace(origin, origin, 0)
            .unwrap_err();
        assert_eq!(
            error.message,
            format!("expansion provenance limit exceeded ({MAX_FORMAT_TRACE_ENTRIES} entries)")
        );
        assert_eq!(engine.source_map.expansions.len(), MAX_FORMAT_TRACE_ENTRIES);
        assert_eq!(
            engine
                .source_map
                .expansions
                .get(MAX_FORMAT_TRACE_ENTRIES - 1)
                .unwrap()
                .call,
            call
        );
    }
}
