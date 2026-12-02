use super::{
    ExpansionTrace, MAX_TRACE_BYTES, Origin, PARENT_BITS, PARENT_MASK, PackedOrigin, Span,
    WIDE_END_BYTES, grow, limit_error,
};
use std::hash::{BuildHasher, RandomState};
use std::mem::size_of;

const BLOCK_LEN: usize = u64::BITS as usize;
const ELEMENT_BYTES: [usize; 7] = [
    size_of::<CompactTrace>(),
    size_of::<FullTrace>(),
    size_of::<TraceBlock>(),
    size_of::<PackedDefinition>(),
    WIDE_END_BYTES,
    WIDE_END_BYTES,
    size_of::<u32>(),
];
const _: () = assert!(MAX_TRACE_BYTES / size_of::<CompactTrace>() < PARENT_MASK as usize);
const _: () = assert!(MAX_TRACE_BYTES / size_of::<PackedDefinition>() < 1 << 24);

#[derive(Default, Clone)]
pub(super) struct Arena {
    compact: Vec<CompactTrace>,
    full: Vec<FullTrace>,
    blocks: Vec<TraceBlock>,
    definitions: Vec<PackedDefinition>,
    call_ends: Vec<(u32, u32)>,
    definition_ends: Vec<(u32, u32)>,
}

impl Arena {
    pub(super) fn len(&self) -> usize {
        self.compact.len() + self.full.len()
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
            DefinitionIndex::slots_for(count),
        ])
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
            self.reserve(lookup, [0; 6], budget)?;
        }
        let existing = lookup.find(self, key);
        let new_definition = existing.is_none();
        let definition_id = existing.unwrap_or(self.definitions.len() as u32);
        let index = self.len() as u32;
        let entry = CompactTrace::pack(index, call, definition_id);
        let offset = index as usize % BLOCK_LEN;

        if let Some(entry) = entry
            && !new_definition
            && offset != 0
            && self.compact.len() < self.compact.capacity()
        {
            self.compact.push(entry);
            return Ok(index);
        }
        self.reserve(
            lookup,
            [
                usize::from(entry.is_some()),
                usize::from(entry.is_none()),
                usize::from(offset == 0),
                usize::from(new_definition),
                usize::from(call_end.is_some()),
                usize::from(new_definition && definition_end.is_some()),
            ],
            budget,
        )?;
        if new_definition {
            self.definitions.push(definition);
            if let Some(end) = definition_end {
                self.definition_ends.push((definition_id, end));
            }
            lookup.insert(self, key, definition_id);
        }
        if offset == 0 {
            self.blocks.push(TraceBlock {
                full_before: self.full.len() as u32,
                full_mask: 0,
            });
        }
        if let Some(entry) = entry {
            self.compact.push(entry);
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

    fn capacities(&self, lookup: &DefinitionIndex) -> [usize; 7] {
        [
            self.compact.capacity(),
            self.full.capacity(),
            self.blocks.capacity(),
            self.definitions.capacity(),
            self.call_ends.capacity(),
            self.definition_ends.capacity(),
            lookup.slots.capacity(),
        ]
    }

    fn reserve(
        &mut self,
        lookup: &mut DefinitionIndex,
        [compact, full, block, definition, call_end, definition_end]: [usize; 6],
        budget: usize,
    ) -> Result<(), String> {
        let definitions_needed = self.definitions.len() + definition;
        let needed = [
            self.compact.len() + compact,
            self.full.len() + full,
            self.blocks.len() + block,
            definitions_needed,
            self.call_ends.len() + call_end,
            self.definition_ends.len() + definition_end,
            DefinitionIndex::slots_for(definitions_needed),
        ];
        let current = self.capacities(lookup);
        if needed
            .into_iter()
            .zip(current)
            .all(|(need, have)| need <= have)
        {
            return Ok(());
        }
        let desired = capacity_plan(current, needed, budget)?;
        let [
            compact,
            full,
            blocks,
            definitions,
            call_ends,
            definition_ends,
            slots,
        ] = desired;
        self.compact.shrink_to(compact);
        self.full.shrink_to(full);
        self.blocks.shrink_to(blocks);
        self.definitions.shrink_to(definitions);
        self.call_ends.shrink_to(call_ends);
        self.definition_ends.shrink_to(definition_ends);
        let retained = self.capacities(lookup);
        if storage_bytes(std::array::from_fn(|i| desired[i].max(retained[i]))) > budget {
            return Err(limit_error(budget));
        }
        grow(&mut self.compact, compact)?;
        grow(&mut self.full, full)?;
        grow(&mut self.blocks, blocks)?;
        grow(&mut self.definitions, definitions)?;
        grow(&mut self.call_ends, call_ends)?;
        grow(&mut self.definition_ends, definition_ends)?;
        grow(&mut lookup.slots, slots)?;
        if slots > lookup.slots.len() {
            lookup.rebuild(self, slots);
        }
        Ok(())
    }

    fn unpack(&self, index: usize) -> ExpansionTrace {
        let block = self.blocks[index / BLOCK_LEN];
        let bit = 1 << (index % BLOCK_LEN);
        let mut full_before = block.full_before as usize;
        if block.full_mask != 0 {
            full_before += (block.full_mask & (bit - 1)).count_ones() as usize;
        }
        let (call, definition_id) = if block.full_mask & bit == 0 {
            self.compact[index - full_before].unpack(index as u32)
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

fn storage_bytes(capacities: [usize; 7]) -> usize {
    capacities
        .into_iter()
        .zip(ELEMENT_BYTES)
        .map(|(count, size)| count * size)
        .sum()
}

fn capacity_plan(
    current: [usize; 7],
    needed: [usize; 7],
    budget: usize,
) -> Result<[usize; 7], String> {
    let mut next = std::array::from_fn(|i| current[i].max(needed[i]));
    let kept = storage_bytes(next);
    if kept > budget {
        let spare = budget
            .checked_sub(storage_bytes(needed))
            .ok_or_else(|| limit_error(budget))?;
        let entries = spare / ELEMENT_BYTES[..6].iter().sum::<usize>();
        for (next, need) in next[..6].iter_mut().zip(needed) {
            *next = need + entries;
        }
    } else {
        let mut available = budget - kept;
        for i in 0..6 {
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

#[derive(Default)]
pub(crate) struct DefinitionIndex {
    slots: Vec<u32>,
    hash: RandomState,
}

impl DefinitionIndex {
    fn slots_for(definitions: usize) -> usize {
        if definitions == 0 {
            0
        } else {
            (definitions * 4).div_ceil(3).next_power_of_two()
        }
    }

    fn find(&self, traces: &Arena, key: DefinitionKey) -> Option<u32> {
        if self.slots.is_empty() {
            return None;
        }
        self.slots[self.slot(traces, key)].checked_sub(1)
    }

    fn insert(&mut self, traces: &Arena, key: DefinitionKey, id: u32) {
        let slot = self.slot(traces, key);
        self.slots[slot] = id + 1;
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
        let mut slot = self.hash.hash_one(key) as usize & mask;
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

// Each bit selects a full row. The count from earlier blocks and the rank
// of that bit give both array positions without storing a second index.
#[derive(Clone, Copy)]
struct TraceBlock {
    full_before: u32,
    full_mask: u64,
}

const START_BITS: u32 = 25;
const WIDTH_BITS: u32 = 6;
const DISTANCE_BITS: u32 = 15;
const WIDTH_SHIFT: u32 = START_BITS;
const DISTANCE_SHIFT: u32 = WIDTH_SHIFT + WIDTH_BITS;
const DEFINITION_SHIFT: u32 = DISTANCE_SHIFT + DISTANCE_BITS;

#[derive(Clone, Copy)]
struct CompactTrace(u64);

impl CompactTrace {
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

#[derive(Clone, Copy, Hash)]
struct DefinitionKey {
    definition: PackedDefinition,
    end: Option<u32>,
}
