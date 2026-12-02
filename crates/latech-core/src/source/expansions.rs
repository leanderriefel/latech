use super::{ExpansionTrace, Origin, Span};
use std::{fmt, mem::size_of};

pub(crate) const MAX_FORMAT_TRACE_ENTRIES: usize = 1_000_000;
pub(crate) const MAX_TRACE_BYTES: usize = MAX_FORMAT_TRACE_ENTRIES * size_of::<ExpansionTrace>();
const TRACE_BYTES: usize = size_of::<PackedTrace>();
const WIDE_END_BYTES: usize = size_of::<(u32, u32)>();
const PARENT_BITS: u32 = 22;
const PARENT_MASK: u32 = (1 << PARENT_BITS) - 1;
const WIDE_SPAN: u32 = u32::MAX >> PARENT_BITS;
const _: () = assert!(MAX_TRACE_BYTES / size_of::<PackedTrace>() < PARENT_MASK as usize);

/// Immutable expansion records in their original ID order.
#[derive(Default, Clone)]
pub struct ExpansionTraces {
    entries: Vec<PackedTrace>,
    // Sorted by (trace ID * 2 + origin side). Only the wide endpoint is stored here.
    wide_ends: Vec<(u32, u32)>,
}

impl fmt::Debug for ExpansionTraces {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

impl ExpansionTraces {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<ExpansionTrace> {
        self.entries
            .get(index)
            .map(|&entry| self.unpack(index, entry))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = ExpansionTrace> + '_ {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, &entry)| self.unpack(index, entry))
    }

    pub(crate) fn with_capacity(count: usize) -> Result<Self, String> {
        let mut traces = Self::default();
        traces
            .entries
            .try_reserve_exact(count)
            .map_err(|_| "could not allocate expansion provenance")?;
        Ok(traces)
    }

    pub(crate) fn push(&mut self, trace: ExpansionTrace, budget: usize) -> Result<u32, String> {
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
        let spare = budget.checked_sub(used).ok_or_else(|| {
            format!("expansion provenance storage limit exceeded ({budget} bytes)")
        })?;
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
    } else if capacity > values.capacity() {
        values
            .try_reserve_exact(capacity - values.len())
            .map_err(|_| ALLOCATION_ERROR)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct PackedTrace {
    call: PackedOrigin,
    definition: PackedOrigin,
    name: u32,
}

#[derive(Clone, Copy)]
struct PackedOrigin {
    start: u32,
    parent_and_width: u32,
}

impl PackedOrigin {
    fn pack(origin: Origin) -> Result<(Self, Option<u32>), &'static str> {
        let start =
            u32::try_from(origin.span.start).map_err(|_| "expansion span exceeds 32 bits")?;
        let end = u32::try_from(origin.span.end).map_err(|_| "expansion span exceeds 32 bits")?;
        let width = end.checked_sub(start).ok_or("reversed expansion span")?;
        let parent = match origin.expansion {
            None => 0,
            Some(index) if index < PARENT_MASK => index + 1,
            Some(_) => return Err("expansion provenance parent ID is too large"),
        };
        Ok((
            Self {
                start,
                parent_and_width: parent | (width.min(WIDE_SPAN) << PARENT_BITS),
            },
            (width >= WIDE_SPAN).then_some(end),
        ))
    }

    fn unpack(self, key: u32, wide_ends: &[(u32, u32)]) -> Origin {
        let width = self.parent_and_width >> PARENT_BITS;
        let end = if width == WIDE_SPAN {
            let at = wide_ends
                .binary_search_by_key(&key, |&(index, _)| index)
                .expect("stored wide expansion span");
            wide_ends[at].1
        } else {
            self.start + width
        };
        Origin {
            span: Span {
                start: self.start as usize,
                end: end as usize,
            },
            expansion: (self.parent_and_width & PARENT_MASK).checked_sub(1),
        }
    }
}
