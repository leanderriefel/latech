use super::{
    ExpansionTrace, MAX_FORMAT_TRACE_ENTRIES, MAX_TRACE_BYTES, Origin, PARENT_BITS, PARENT_MASK,
    PackedOrigin, Span, WIDE_END_BYTES, grow, limit_error,
};
use std::mem::size_of;
use std::sync::Arc;

const BLOCK_LEN: usize = u64::BITS as usize;
// Keep snapshot decoding and small jobs on the original two-row layout.
const FIRST_REUSE_BLOCK: usize = MAX_FORMAT_TRACE_ENTRIES.div_ceil(BLOCK_LEN);
const SITE_SLOTS: usize = 4096;
type Capacities = [usize; 10];
const GROWABLE: usize = 8;
const ELEMENT_BYTES: Capacities = [
    size_of::<CompactTrace>(),
    size_of::<FullTrace>(),
    size_of::<TraceBlock>(),
    size_of::<PackedDefinition>(),
    WIDE_END_BYTES,
    WIDE_END_BYTES,
    size_of::<RepeatedCall>(),
    size_of::<u64>(),
    size_of::<u32>(),
    size_of::<u32>(),
];
// A block of entirely repeated calls is the densest possible representation.
const MIN_BLOCK_BYTES: usize =
    BLOCK_LEN * size_of::<RepeatedCall>() + size_of::<TraceBlock>() + size_of::<u64>();
const _: () = assert!(MAX_TRACE_BYTES.div_ceil(MIN_BLOCK_BYTES) * BLOCK_LEN < PARENT_MASK as usize);
const _: () = assert!(MAX_TRACE_BYTES / size_of::<PackedDefinition>() < 1 << 24);

#[derive(Default, Clone)]
pub(super) struct Arena {
    format_compact: Option<Arc<Vec<CompactTrace>>>,
    compact: Vec<CompactTrace>,
    full: Vec<FullTrace>,
    blocks: Vec<TraceBlock>,
    definitions: Vec<PackedDefinition>,
    call_ends: Vec<(u32, u32)>,
    definition_ends: Vec<(u32, u32)>,
    repeated: Vec<RepeatedCall>,
    repeat_masks: Vec<u64>,
}

impl Arena {
    pub(super) fn freeze_format(&mut self) {
        debug_assert!(self.format_compact.is_none() && self.repeated.is_empty());
        if !self.compact.is_empty() {
            self.compact.shrink_to_fit();
            self.format_compact = Some(Arc::new(std::mem::take(&mut self.compact)));
        }
    }

    /// Saved format rows precede the job and repeated calls follow their anchor.
    pub(super) fn shift(&mut self, after: u32, by: u32) {
        const START_MASK: u64 = (1 << START_BITS) - 1;
        for row in &mut self.compact {
            if row.0 & START_MASK >= u64::from(after) {
                row.0 -= u64::from(by);
            }
        }
        for row in &mut self.full {
            let mut call = row.call;
            call.shift(after, by);
            row.call = call;
        }
        for definition in &mut self.definitions {
            definition.origin.shift(after, by);
        }
        for (_, end) in self.call_ends.iter_mut().chain(&mut self.definition_ends) {
            if *end >= after {
                *end -= by;
            }
        }
    }

    fn format_rows(&self) -> &[CompactTrace] {
        self.format_compact.as_deref().map_or(&[], Vec::as_slice)
    }

    pub(super) fn len(&self) -> usize {
        self.format_rows().len() + self.compact.len() + self.full.len() + self.repeated.len()
    }

    pub(super) fn get(&self, index: usize) -> Option<ExpansionTrace> {
        (index < self.len()).then(|| self.unpack(index))
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = ExpansionTrace> + '_ {
        (0..self.len()).map(|index| self.unpack(index))
    }

    pub(super) fn decode_budget(count: usize) -> usize {
        storage_bytes([
            0,
            count,
            count.div_ceil(BLOCK_LEN),
            count,
            count,
            count,
            0,
            0,
            DefinitionIndex::slots_for(count),
            0,
        ])
        .saturating_add(if count == 0 {
            0
        } else {
            size_of::<Vec<CompactTrace>>() + 2 * size_of::<usize>()
        })
        .min(MAX_TRACE_BYTES)
    }

    pub(super) fn with_capacity(count: usize) -> Result<Self, String> {
        let mut traces = Self::default();
        grow(&mut traces.compact, count)?;
        grow(&mut traces.blocks, count.div_ceil(BLOCK_LEN))?;
        Ok(traces)
    }

    pub(super) fn push(
        &mut self,
        trace: ExpansionTrace,
        lookup: &mut DefinitionIndex,
        budget: usize,
    ) -> Result<u32, String> {
        let (call, call_end) = PackedOrigin::pack(trace.call)?;
        let (origin, definition_end) = PackedOrigin::pack(trace.definition)?;
        let definition = PackedDefinition {
            origin,
            name: trace.name,
        };
        let key = DefinitionKey {
            definition,
            end: definition_end,
        };
        if lookup.slots.is_empty() && !self.definitions.is_empty() {
            self.reserve(lookup, [0; 7], budget)?;
        }
        let index = self.len() as u32;
        let offset = index as usize % BLOCK_LEN;
        if !lookup.sites.is_empty()
            && let Some(repeated) = lookup.repeated_call(self, index, call, key)
        {
            if offset == 0 || self.repeated.len() == self.repeated.capacity() {
                self.reserve(lookup, [0, 0, usize::from(offset == 0), 0, 0, 0, 1], budget)?;
                if offset == 0 {
                    self.start_block();
                }
            }
            self.repeated.push(repeated);
            *self.repeat_masks.last_mut().expect("current repeat mask") |= 1 << offset;
            return Ok(index);
        }

        let (existing, vacant) = match lookup.find(self, key) {
            DefinitionLookup::Found(id) => (Some(id), None),
            DefinitionLookup::Vacant(slot) => (None, Some(slot)),
            DefinitionLookup::Unindexed => (None, None),
        };
        let slots_len = lookup.slots.len();
        let new_definition = existing.is_none();
        let definition_id = existing.unwrap_or(self.definitions.len() as u32);
        let entry = CompactTrace::pack(index, call, definition_id);
        if offset == 0
            || new_definition
            || entry.is_none()
            || self.compact.len() == self.compact.capacity()
        {
            self.reserve(
                lookup,
                [
                    usize::from(entry.is_some()),
                    usize::from(entry.is_none()),
                    usize::from(offset == 0),
                    usize::from(new_definition),
                    usize::from(call_end.is_some()),
                    usize::from(new_definition && definition_end.is_some()),
                    0,
                ],
                budget,
            )?;
        }
        if new_definition {
            self.definitions.push(definition);
            if let Some(end) = definition_end {
                self.definition_ends.push((definition_id, end));
            }
            match vacant {
                Some(slot) if lookup.slots.len() == slots_len => {
                    lookup.insert_at(slot, key, definition_id);
                }
                _ => lookup.insert(self, key, definition_id),
            }
        }
        if offset == 0 {
            self.start_block();
        }
        if let Some(entry) = entry {
            self.compact.push(entry);
            if !lookup.sites.is_empty() {
                lookup.sites[site_slot(call, trace.name)] = self.compact.len() as u32;
            }
        } else {
            if let Some(end) = call_end {
                self.call_ends.push((index, end));
            }
            self.blocks
                .last_mut()
                .expect("current trace block")
                .full_mask |= 1 << offset;
            self.full.push(FullTrace::pack(call, definition_id));
        }
        Ok(index)
    }

    fn start_block(&mut self) {
        if self.blocks.len() >= FIRST_REUSE_BLOCK {
            self.repeat_masks.push(0);
        }
        self.blocks.push(TraceBlock {
            full_before: self.full.len() as u32,
            repeated_before: self.repeated.len() as u32,
            full_mask: 0,
        });
    }

    fn capacities(&self, lookup: &DefinitionIndex) -> Capacities {
        [
            self.compact.capacity(),
            self.full.capacity(),
            self.blocks.capacity(),
            self.definitions.capacity(),
            self.call_ends.capacity(),
            self.definition_ends.capacity(),
            self.repeated.capacity(),
            self.repeat_masks.capacity(),
            lookup.slots.capacity(),
            lookup.sites.capacity(),
        ]
    }

    fn reserve(
        &mut self,
        lookup: &mut DefinitionIndex,
        [
            compact,
            full,
            block,
            definition,
            call_end,
            definition_end,
            repeated,
        ]: [usize; 7],
        budget: usize,
    ) -> Result<(), String> {
        let definitions_needed = self.definitions.len() + definition;
        let masks = (self.blocks.len() + block).saturating_sub(FIRST_REUSE_BLOCK);
        let needed = [
            self.compact.len() + compact,
            self.full.len() + full,
            self.blocks.len() + block,
            definitions_needed,
            self.call_ends.len() + call_end,
            self.definition_ends.len() + definition_end,
            self.repeated.len() + repeated,
            masks,
            DefinitionIndex::slots_for(definitions_needed),
            if masks == 0 { 0 } else { SITE_SLOTS },
        ];
        let current = self.capacities(lookup);
        if needed
            .into_iter()
            .zip(current)
            .all(|(need, have)| need <= have)
        {
            return Ok(());
        }
        let available = budget
            .checked_sub(std::mem::size_of_val(self.format_rows()))
            .ok_or_else(|| limit_error(budget))?;
        let desired = capacity_plan(current, needed, available).map_err(|_| limit_error(budget))?;
        let [
            compact,
            full,
            blocks,
            definitions,
            call_ends,
            definition_ends,
            repeated,
            repeat_masks,
            slots,
            sites,
        ] = desired;
        self.compact.shrink_to(compact);
        self.full.shrink_to(full);
        self.blocks.shrink_to(blocks);
        self.definitions.shrink_to(definitions);
        self.call_ends.shrink_to(call_ends);
        self.definition_ends.shrink_to(definition_ends);
        self.repeated.shrink_to(repeated);
        self.repeat_masks.shrink_to(repeat_masks);
        let retained = self.capacities(lookup);
        if storage_bytes(std::array::from_fn(|i| desired[i].max(retained[i]))) > available {
            return Err(limit_error(budget));
        }
        grow(&mut self.compact, compact)?;
        grow(&mut self.full, full)?;
        grow(&mut self.blocks, blocks)?;
        grow(&mut self.definitions, definitions)?;
        grow(&mut self.call_ends, call_ends)?;
        grow(&mut self.definition_ends, definition_ends)?;
        grow(&mut self.repeated, repeated)?;
        grow(&mut self.repeat_masks, repeat_masks)?;
        grow(&mut lookup.sites, sites)?;
        lookup.sites.resize(sites, 0);
        grow(&mut lookup.slots, slots)?;
        if slots > lookup.slots.len() {
            lookup.rebuild(self, slots);
        }
        Ok(())
    }

    fn unpack(&self, index: usize) -> ExpansionTrace {
        let block_index = index / BLOCK_LEN;
        let block = self.blocks[block_index];
        let bit = 1 << (index % BLOCK_LEN);
        let mut full_before = block.full_before as usize;
        if block.full_mask != 0 {
            full_before += (block.full_mask & (bit - 1)).count_ones() as usize;
        }
        let (call, definition_id) = if block.full_mask & bit == 0 {
            let mask = if block_index < FIRST_REUSE_BLOCK {
                0
            } else {
                self.repeat_masks[block_index - FIRST_REUSE_BLOCK]
            };
            let repeated_before =
                block.repeated_before as usize + (mask & (bit - 1)).count_ones() as usize;
            let compact_before = index - full_before - repeated_before;
            let saved = self.format_rows();
            let entry = if let Some(&entry) = saved.get(compact_before) {
                entry
            } else if mask & bit == 0 {
                self.compact[compact_before - saved.len()]
            } else {
                // Repeated calls start beyond the format limit and only anchor to job rows.
                self.repeated[repeated_before].unpack(&self.compact[..compact_before - saved.len()])
            };
            entry.unpack(index as u32)
        } else {
            let full = self.full[full_before];
            (
                full.call.unpack(index as u32, &self.call_ends),
                full.definition(),
            )
        };
        let definition = self.definitions[definition_id as usize];
        ExpansionTrace {
            call,
            definition: definition
                .origin
                .unpack(definition_id, &self.definition_ends),
            name: definition.name,
        }
    }

    fn definition_key(&self, id: u32) -> DefinitionKey {
        let definition = self.definitions[id as usize];
        DefinitionKey {
            definition,
            end: definition.origin.wide_end(id, &self.definition_ends),
        }
    }
}

fn storage_bytes(capacities: Capacities) -> usize {
    capacities
        .into_iter()
        .zip(ELEMENT_BYTES)
        .map(|(count, size)| count * size)
        .sum()
}

fn capacity_plan(
    current: Capacities,
    needed: Capacities,
    budget: usize,
) -> Result<Capacities, String> {
    let mut next = std::array::from_fn(|i| current[i].max(needed[i]));
    let kept = storage_bytes(next);
    if kept > budget {
        let spare = budget
            .checked_sub(storage_bytes(needed))
            .ok_or_else(|| limit_error(budget))?;
        let entries = spare / ELEMENT_BYTES[..GROWABLE].iter().sum::<usize>();
        for (next, need) in next[..GROWABLE].iter_mut().zip(needed) {
            *next = if need == 0 { 0 } else { need + entries };
        }
    } else {
        let mut available = budget - kept;
        for i in 0..GROWABLE {
            if needed[i] > current[i] {
                let extra = (current[i].max(2) * 2)
                    .saturating_sub(needed[i])
                    .min(available / ELEMENT_BYTES[i]);
                available -= extra * ELEMENT_BYTES[i];
                next[i] += extra;
            }
        }
    }
    Ok(next)
}

const RECENT_DEFINITIONS: usize = 4096;

#[derive(Clone)]
pub(crate) struct DefinitionIndex {
    slots: Vec<u32>,
    sites: Vec<u32>,
    recent: Box<[u32; RECENT_DEFINITIONS]>,
}

impl Default for DefinitionIndex {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            sites: Vec::new(),
            recent: Box::new([0; RECENT_DEFINITIONS]),
        }
    }
}

fn recent_slot(name: u32) -> usize {
    (name as usize) & (RECENT_DEFINITIONS - 1)
}

enum DefinitionLookup {
    Found(u32),
    Vacant(usize),
    Unindexed,
}

fn site_slot(call: PackedOrigin, name: u32) -> usize {
    let hash = (call.start ^ name.rotate_left(11)).wrapping_mul(0x9e37_79b1);
    (hash >> (u32::BITS - SITE_SLOTS.ilog2())) as usize
}

impl DefinitionIndex {
    fn repeated_call(
        &self,
        traces: &Arena,
        index: u32,
        call: PackedOrigin,
        key: DefinitionKey,
    ) -> Option<RepeatedCall> {
        let anchor = self.sites[site_slot(call, key.definition.name)].checked_sub(1)? as usize;
        let back = traces.compact.len() - 1 - anchor;
        if back > RepeatedCall::MASK as usize {
            return None;
        }
        // A collision or a redefinition must fall back to the normal intern table.
        let prior = traces.compact[anchor];
        let id = (prior.0 >> DEFINITION_SHIFT) as u32;
        let entry = CompactTrace::pack(index, call, id)?;
        if prior.site() != entry.site() || traces.definition_key(id) != key {
            return None;
        }
        RepeatedCall::pack(entry, back as u32)
    }

    fn slots_for(definitions: usize) -> usize {
        if definitions == 0 {
            0
        } else {
            (definitions * 4).div_ceil(3).next_power_of_two()
        }
    }

    fn find(&mut self, traces: &Arena, key: DefinitionKey) -> DefinitionLookup {
        let recent = recent_slot(key.definition.name);
        if let Some(id) = self.recent[recent].checked_sub(1)
            && traces.definition_key(id) == key
        {
            return DefinitionLookup::Found(id);
        }
        if self.slots.is_empty() {
            return DefinitionLookup::Unindexed;
        }
        let slot = self.slot(traces, key);
        let stored = self.slots[slot];
        self.recent[recent] = stored;
        match stored.checked_sub(1) {
            Some(id) => DefinitionLookup::Found(id),
            None => DefinitionLookup::Vacant(slot),
        }
    }

    fn insert(&mut self, traces: &Arena, key: DefinitionKey, id: u32) {
        let slot = self.slot(traces, key);
        self.insert_at(slot, key, id);
    }

    fn insert_at(&mut self, slot: usize, key: DefinitionKey, id: u32) {
        self.slots[slot] = id + 1;
        self.recent[recent_slot(key.definition.name)] = id + 1;
    }

    fn rebuild(&mut self, traces: &Arena, slots: usize) {
        self.slots.resize(slots, 0);
        self.slots.fill(0);
        for id in 0..traces.definitions.len() as u32 {
            self.insert(traces, traces.definition_key(id), id);
        }
    }

    fn slot(&self, traces: &Arena, key: DefinitionKey) -> usize {
        let mask = self.slots.len() - 1;
        let mut hash = u64::from(key.definition.origin.start)
            | (u64::from(key.definition.origin.parent_and_width) << 32);
        hash ^= u64::from(key.definition.name).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash ^= u64::from(key.end.unwrap_or(u32::MAX)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        hash = (hash ^ (hash >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        hash ^= hash >> 31;
        let mut slot = hash as usize & mask;
        loop {
            let Some(id) = self.slots[slot].checked_sub(1) else {
                return slot;
            };
            let stored = traces.definitions[id as usize];
            if stored == key.definition
                && stored.origin.wide_end(id, &traces.definition_ends) == key.end
            {
                return slot;
            }
            slot = (slot + 1) & mask;
        }
    }
}

// Prefix counts and the rank of each bit give all three array positions.
#[derive(Clone, Copy)]
struct TraceBlock {
    full_before: u32,
    repeated_before: u32,
    full_mask: u64,
}

const START_BITS: u32 = 25;
const WIDTH_BITS: u32 = 6;
const DISTANCE_BITS: u32 = 15;
const WIDTH_SHIFT: u32 = START_BITS;
const DISTANCE_SHIFT: u32 = WIDTH_SHIFT + WIDTH_BITS;
const DEFINITION_SHIFT: u32 = DISTANCE_SHIFT + DISTANCE_BITS;
const DISTANCE_MASK: u64 = ((1 << DISTANCE_BITS) - 1) << DISTANCE_SHIFT;

#[derive(Clone, Copy)]
struct CompactTrace(u64);

impl CompactTrace {
    fn site(self) -> u64 {
        self.0 & !DISTANCE_MASK
    }

    fn pack(index: u32, call: PackedOrigin, definition: u32) -> Option<Self> {
        let parent = call.parent_and_width & PARENT_MASK;
        let distance = if parent == 0 {
            0
        } else {
            index.checked_sub(parent)? + 1
        };
        let width = call.parent_and_width >> PARENT_BITS;
        if call.start >= 1 << START_BITS
            || width >= 1 << WIDTH_BITS
            || distance >= 1 << DISTANCE_BITS
            || definition >= 1 << (u64::BITS - DEFINITION_SHIFT)
        {
            return None;
        }
        Some(Self(
            u64::from(call.start)
                | (u64::from(width) << WIDTH_SHIFT)
                | (u64::from(distance) << DISTANCE_SHIFT)
                | (u64::from(definition) << DEFINITION_SHIFT),
        ))
    }

    fn unpack(self, index: u32) -> (Origin, u32) {
        let start = (self.0 & ((1 << START_BITS) - 1)) as usize;
        let width = ((self.0 >> WIDTH_SHIFT) & ((1 << WIDTH_BITS) - 1)) as usize;
        let distance = ((self.0 >> DISTANCE_SHIFT) & ((1 << DISTANCE_BITS) - 1)) as u32;
        let call = Origin {
            span: Span {
                start,
                end: start + width,
            },
            expansion: (distance != 0).then(|| index - distance),
        };
        (call, (self.0 >> DEFINITION_SHIFT) as u32)
    }
}

// The two 12-bit distances point to a compact row and to this call's own
// parent. Anchors are never references, so any trace takes at most one hop.
#[derive(Clone, Copy)]
struct RepeatedCall([u8; 3]);

impl RepeatedCall {
    const BITS: u32 = 12;
    const MASK: u32 = (1 << Self::BITS) - 1;

    fn pack(entry: CompactTrace, back: u32) -> Option<Self> {
        let parent = ((entry.0 & DISTANCE_MASK) >> DISTANCE_SHIFT) as u32;
        if parent > Self::MASK {
            return None;
        }
        let [a, b, c, _] = (back << Self::BITS | parent).to_le_bytes();
        Some(Self([a, b, c]))
    }

    fn unpack(self, compact: &[CompactTrace]) -> CompactTrace {
        let [a, b, c] = self.0;
        let bits = u32::from_le_bytes([a, b, c, 0]);
        let anchor = compact[compact.len() - 1 - (bits >> Self::BITS) as usize];
        CompactTrace(anchor.site() | (u64::from(bits & Self::MASK) << DISTANCE_SHIFT))
    }
}

// Three definition bytes leave room for the block index within the old
// per-record storage cost, even when every call in a block takes this path.
#[derive(Clone, Copy)]
#[repr(C, packed)]
struct FullTrace {
    call: PackedOrigin,
    definition: [u8; 3],
}

impl FullTrace {
    fn pack(call: PackedOrigin, definition: u32) -> Self {
        let [low, middle, high, _] = definition.to_le_bytes();
        Self {
            call,
            definition: [low, middle, high],
        }
    }

    fn definition(self) -> u32 {
        let [low, middle, high] = self.definition;
        u32::from_le_bytes([low, middle, high, 0])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PackedDefinition {
    origin: PackedOrigin,
    name: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DefinitionKey {
    definition: PackedDefinition,
    end: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_calls_charge_a_row_each_and_survive_a_failed_append() {
        let mut arena = Arena::default();
        let mut lookup = DefinitionIndex::default();
        let origin = Origin {
            span: Span { start: 0, end: 1 },
            expansion: None,
        };
        let trace = ExpansionTrace {
            call: origin,
            definition: origin,
            name: 7,
        };
        let first = size_of::<TraceBlock>()
            + size_of::<CompactTrace>()
            + size_of::<PackedDefinition>()
            + DefinitionIndex::slots_for(1) * size_of::<u32>();
        let second = first + size_of::<CompactTrace>();
        assert_eq!(
            arena.push(trace, &mut lookup, first - 1),
            Err(limit_error(first - 1))
        );
        assert_eq!(arena.push(trace, &mut lookup, first), Ok(0));
        assert_eq!(
            arena.push(trace, &mut lookup, second - 1),
            Err(limit_error(second - 1))
        );
        assert_eq!(arena.len(), 1);
        assert_eq!(arena.get(0).unwrap().call, origin);
        assert_eq!(arena.push(trace, &mut lookup, second), Ok(1));
    }

    #[test]
    fn masked_recent_cache_reuses_definitions_and_distinguishes_wide_ends() {
        let mut arena = Arena::default();
        let mut lookup = DefinitionIndex::default();
        let origin = |start, end| Origin {
            span: Span { start, end },
            expansion: None,
        };
        let budget = MAX_TRACE_BYTES;
        let first = ExpansionTrace {
            call: origin(0, 1),
            definition: origin(10, 12),
            name: 1,
        };
        assert_eq!(arena.push(first, &mut lookup, budget), Ok(0));
        assert_eq!(arena.definitions.len(), 1);
        assert_eq!(arena.push(first, &mut lookup, budget), Ok(1));
        assert_eq!(arena.definitions.len(), 1);

        // name 4097 shares the direct-mapped recent slot with name 1.
        let colliding_name = ExpansionTrace {
            call: origin(2, 3),
            definition: origin(13, 15),
            name: 4097,
        };
        assert_eq!(arena.push(colliding_name, &mut lookup, budget), Ok(2));
        assert_eq!(arena.definitions.len(), 2);
        assert_eq!(arena.push(first, &mut lookup, budget), Ok(3));
        assert_eq!(arena.definitions.len(), 2);
        assert_eq!(arena.get(3).unwrap().definition, first.definition);

        let wide_a = ExpansionTrace {
            call: origin(4, 5),
            definition: origin(20, 300),
            name: 4096,
        };
        let wide_b = ExpansionTrace {
            call: origin(6, 7),
            definition: origin(20, 301),
            name: 4096,
        };
        assert_eq!(arena.push(wide_a, &mut lookup, budget), Ok(4));
        assert_eq!(arena.push(wide_b, &mut lookup, budget), Ok(5));
        assert_eq!(arena.push(wide_a, &mut lookup, budget), Ok(6));
        assert_eq!(arena.definitions.len(), 4);
        assert_eq!(arena.get(4).unwrap().definition.span.end, 300);
        assert_eq!(arena.get(5).unwrap().definition.span.end, 301);
        assert_eq!(arena.get(6).unwrap().definition.span.end, 300);
    }
}
