use super::{
    ExpansionTrace, MAX_TRACE_BYTES, PARENT_MASK, PackedOrigin, WIDE_END_BYTES, grow, limit_error,
};
use std::hash::{BuildHasher, RandomState};
use std::mem::size_of;

const ELEMENT_BYTES: [usize; 5] = [
    size_of::<PackedTrace>(),
    size_of::<PackedDefinition>(),
    WIDE_END_BYTES,
    WIDE_END_BYTES,
    size_of::<u32>(),
];
const _: () = assert!(MAX_TRACE_BYTES / size_of::<PackedTrace>() < PARENT_MASK as usize);

#[derive(Default, Clone)]
pub(super) struct Arena {
    entries: Vec<PackedTrace>,
    definitions: Vec<PackedDefinition>,
    call_ends: Vec<(u32, u32)>,
    definition_ends: Vec<(u32, u32)>,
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
        storage_bytes([
            count,
            count,
            count,
            count,
            DefinitionIndex::slots_for(count),
        ])
        .min(MAX_TRACE_BYTES)
    }

    pub(super) fn with_capacity(count: usize) -> Result<Self, String> {
        let mut traces = Self::default();
        grow(&mut traces.entries, count)?;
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
            self.reserve(lookup, [0; 4], budget)?;
        }
        let existing = lookup.find(self, key);
        let new_definition = existing.is_none();
        self.reserve(
            lookup,
            [
                1,
                usize::from(new_definition),
                usize::from(call_end.is_some()),
                usize::from(new_definition && definition_end.is_some()),
            ],
            budget,
        )?;
        let definition_id = match existing {
            Some(id) => id,
            None => {
                let id = self.definitions.len() as u32;
                self.definitions.push(definition);
                if let Some(end) = definition_end {
                    self.definition_ends.push((id, end));
                }
                lookup.insert(self, key, id);
                id
            }
        };
        let index = self.entries.len() as u32;
        if let Some(end) = call_end {
            self.call_ends.push((index, end));
        }
        self.entries.push(PackedTrace {
            call,
            definition: definition_id,
        });
        Ok(index)
    }

    fn capacities(&self, lookup: &DefinitionIndex) -> [usize; 5] {
        [
            self.entries.capacity(),
            self.definitions.capacity(),
            self.call_ends.capacity(),
            self.definition_ends.capacity(),
            lookup.slots.capacity(),
        ]
    }

    fn reserve(
        &mut self,
        lookup: &mut DefinitionIndex,
        [entry, definition, call_end, definition_end]: [usize; 4],
        budget: usize,
    ) -> Result<(), String> {
        let definitions_needed = self.definitions.len() + definition;
        let needed = [
            self.entries.len() + entry,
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
        let [entries, definitions, call_ends, definition_ends, slots] = desired;
        self.entries.shrink_to(entries);
        self.definitions.shrink_to(definitions);
        self.call_ends.shrink_to(call_ends);
        self.definition_ends.shrink_to(definition_ends);
        let retained = self.capacities(lookup);
        if storage_bytes(std::array::from_fn(|i| desired[i].max(retained[i]))) > budget {
            return Err(limit_error(budget));
        }
        grow(&mut self.entries, entries)?;
        grow(&mut self.definitions, definitions)?;
        grow(&mut self.call_ends, call_ends)?;
        grow(&mut self.definition_ends, definition_ends)?;
        grow(&mut lookup.slots, slots)?;
        if slots > lookup.slots.len() {
            lookup.rebuild(self, slots);
        }
        Ok(())
    }

    fn unpack(&self, index: usize, entry: PackedTrace) -> ExpansionTrace {
        let definition = self.definitions[entry.definition as usize];
        ExpansionTrace {
            call: entry.call.unpack(index as u32, &self.call_ends),
            definition: definition
                .origin
                .unpack(entry.definition, &self.definition_ends),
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

fn storage_bytes(capacities: [usize; 5]) -> usize {
    capacities
        .into_iter()
        .zip(ELEMENT_BYTES)
        .map(|(count, size)| count * size)
        .sum()
}

fn capacity_plan(
    current: [usize; 5],
    needed: [usize; 5],
    budget: usize,
) -> Result<[usize; 5], String> {
    let mut next = std::array::from_fn(|i| current[i].max(needed[i]));
    let kept = storage_bytes(next);
    if kept > budget {
        let spare = budget
            .checked_sub(storage_bytes(needed))
            .ok_or_else(|| limit_error(budget))?;
        let entries = spare / ELEMENT_BYTES[..4].iter().sum::<usize>();
        for (next, need) in next[..4].iter_mut().zip(needed) {
            *next = need + entries;
        }
    } else {
        let mut available = budget - kept;
        for i in 0..4 {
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

#[derive(Clone, Copy)]
struct PackedTrace {
    call: PackedOrigin,
    definition: u32,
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
