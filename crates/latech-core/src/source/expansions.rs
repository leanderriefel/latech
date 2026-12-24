use super::{ExpansionTrace, Origin, Span};
use std::{fmt, mem::size_of};

mod interned;
pub(crate) use interned::DefinitionIndex;

pub(crate) const MAX_FORMAT_TRACE_ENTRIES: usize = 1_000_000;
pub(crate) const MAX_TRACE_BYTES: usize = MAX_FORMAT_TRACE_ENTRIES * size_of::<ExpansionTrace>();
const WIDE_END_BYTES: usize = size_of::<(u32, u32)>();
const PARENT_BITS: u32 = 24;
const PARENT_MASK: u32 = (1 << PARENT_BITS) - 1;
const WIDE_SPAN: u32 = u32::MAX >> PARENT_BITS;

/// Immutable expansion records in their original ID order.
#[derive(Default, Clone)]
pub struct ExpansionTraces(interned::Arena);

impl fmt::Debug for ExpansionTraces {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

impl ExpansionTraces {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.len() == 0
    }

    pub fn get(&self, index: usize) -> Option<ExpansionTrace> {
        self.0.get(index)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = ExpansionTrace> + '_ {
        self.0.iter()
    }

    /// Move every job span that starts at or after an address towards zero.
    pub(super) fn shift(&mut self, after: usize, by: usize) {
        self.0.shift(after as u32, by as u32);
    }

    pub(crate) fn freeze_format(&mut self) {
        self.0.freeze_format();
    }

    pub(crate) fn decode_budget(count: usize) -> usize {
        interned::Arena::decode_budget(count)
    }

    pub(crate) fn with_capacity(count: usize) -> Result<Self, String> {
        interned::Arena::with_capacity(count).map(Self)
    }

    pub(crate) fn push(
        &mut self,
        trace: ExpansionTrace,
        lookup: &mut DefinitionIndex,
        budget: usize,
    ) -> Result<u32, String> {
        self.0.push(trace, lookup, budget)
    }
}

fn limit_error(budget: usize) -> String {
    format!("expansion provenance storage limit exceeded ({budget} bytes)")
}

fn grow<T>(values: &mut Vec<T>, capacity: usize) -> Result<(), String> {
    if capacity > values.capacity() {
        values
            .try_reserve_exact(capacity - values.len())
            .map_err(|_| "could not allocate expansion provenance")?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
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

    fn shift(&mut self, after: u32, by: u32) {
        if self.start >= after {
            self.start -= by;
        }
    }

    fn wide_end(self, key: u32, ends: &[(u32, u32)]) -> Option<u32> {
        (self.parent_and_width >> PARENT_BITS == WIDE_SPAN).then(|| {
            let at = ends
                .binary_search_by_key(&key, |&(id, _)| id)
                .expect("stored wide expansion span");
            ends[at].1
        })
    }

    fn unpack(self, key: u32, ends: &[(u32, u32)]) -> Origin {
        let width = self.parent_and_width >> PARENT_BITS;
        let end = self.wide_end(key, ends).unwrap_or(self.start + width);
        Origin {
            span: Span {
                start: self.start as usize,
                end: end as usize,
            },
            expansion: (self.parent_and_width & PARENT_MASK).checked_sub(1),
        }
    }
}
