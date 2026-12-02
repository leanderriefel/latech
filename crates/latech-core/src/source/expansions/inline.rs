use super::{
    ExpansionTrace, MAX_TRACE_BYTES, PARENT_MASK, PackedOrigin, WIDE_END_BYTES, grow, limit_error,
};
use std::mem::size_of;

const TRACE_BYTES: usize = size_of::<PackedTrace>();
const _: () = assert!(MAX_TRACE_BYTES / TRACE_BYTES < PARENT_MASK as usize);

#[derive(Default)]
pub(crate) struct DefinitionIndex {}

#[derive(Default, Clone)]
pub(super) struct Arena {
    entries: Vec<PackedTrace>,
    // Sorted by (trace ID * 2 + origin side). Only the wide endpoint is stored here.
    wide_ends: Vec<(u32, u32)>,
}

impl Arena {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn get(&self, index: usize) -> Option<ExpansionTrace> {
        self.entries
            .get(index)
            .map(|&entry| self.unpack(index, entry))
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = ExpansionTrace> + '_ {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, &entry)| self.unpack(index, entry))
    }

    pub(super) fn decode_budget(count: usize) -> usize {
        count * size_of::<ExpansionTrace>()
    }

    pub(super) fn with_capacity(count: usize) -> Result<Self, String> {
        let mut traces = Self::default();
        grow(&mut traces.entries, count)?;
        Ok(traces)
    }

    pub(super) fn push(
        &mut self,
        trace: ExpansionTrace,
        _lookup: &mut DefinitionIndex,
        budget: usize,
    ) -> Result<u32, String> {
        let (call, call_end) = PackedOrigin::pack(trace.call)?;
        let (definition, definition_end) = PackedOrigin::pack(trace.definition)?;
        let wide_count = usize::from(call_end.is_some()) + usize::from(definition_end.is_some());
        self.reserve(wide_count, budget)?;
        let index = self.entries.len() as u32;
        if let Some(end) = call_end {
            self.wide_ends.push((index * 2, end));
        }
        if let Some(end) = definition_end {
            self.wide_ends.push((index * 2 + 1, end));
        }
        self.entries.push(PackedTrace {
            call,
            definition,
            name: trace.name,
        });
        Ok(index)
    }

    fn reserve(&mut self, wide_count: usize, budget: usize) -> Result<(), String> {
        let needed = self.entries.len() + 1;
        let wide_needed = self.wide_ends.len() + wide_count;
        let capacity = self.entries.capacity();
        let wide_capacity = self.wide_ends.capacity();
        if needed <= capacity && wide_needed <= wide_capacity {
            return Ok(());
        }
        let used = needed * TRACE_BYTES + wide_needed * WIDE_END_BYTES;
        let spare = budget
            .checked_sub(used)
            .ok_or_else(|| limit_error(budget))?;
        let mut next = needed.max(capacity);
        let mut wide_next = wide_needed.max(wide_capacity);
        let keep = next * TRACE_BYTES + wide_next * WIDE_END_BYTES;
        if keep > budget {
            // Recover spare slots from the other vector. Each future trace may also
            // need two wide endpoints, so reserve space for those together.
            let records = spare / (TRACE_BYTES + 2 * WIDE_END_BYTES);
            next = needed + records;
            wide_next = wide_needed + 2 * records;
        } else {
            let mut available = budget - keep;
            if needed > capacity {
                next = clipped_growth(capacity, needed, TRACE_BYTES, &mut available);
            }
            if wide_needed > wide_capacity {
                wide_next =
                    clipped_growth(wide_capacity, wide_needed, WIDE_END_BYTES, &mut available);
            }
        }
        // Release spare slots before allocating the other vector's new capacity.
        if next < capacity {
            resize_capacity(&mut self.entries, next)?;
            resize_capacity(&mut self.wide_ends, wide_next)
        } else {
            resize_capacity(&mut self.wide_ends, wide_next)?;
            resize_capacity(&mut self.entries, next)
        }
    }

    fn unpack(&self, index: usize, entry: PackedTrace) -> ExpansionTrace {
        let key = (index as u32) * 2;
        ExpansionTrace {
            call: entry.call.unpack(key, &self.wide_ends),
            definition: entry.definition.unpack(key + 1, &self.wide_ends),
            name: entry.name,
        }
    }
}

fn clipped_growth(capacity: usize, needed: usize, bytes: usize, available: &mut usize) -> usize {
    let desired = capacity.max(2) * 2;
    let extra = desired.saturating_sub(needed).min(*available / bytes);
    *available -= extra * bytes;
    needed + extra
}

fn resize_capacity<T: Copy>(values: &mut Vec<T>, capacity: usize) -> Result<(), String> {
    const ALLOCATION_ERROR: &str = "could not allocate expansion provenance";
    if capacity < values.capacity() {
        let mut replacement = Vec::new();
        replacement
            .try_reserve_exact(capacity)
            .map_err(|_| ALLOCATION_ERROR)?;
        replacement.extend_from_slice(values);
        *values = replacement;
    }
    grow(values, capacity)
}

#[derive(Clone, Copy)]
struct PackedTrace {
    call: PackedOrigin,
    definition: PackedOrigin,
    name: u32,
}
