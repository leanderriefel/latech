//! Immutable expansion provenance, shared only during format initialization.
//!
//! A call site and its definition are source contexts, not execution timestamps.
//! Identical contexts can therefore share a node. A completed self tail call
//! can retain its existing context when no pending execution state refers to
//! it. Neither operation changes an arena node or its edges; saved origins and
//! IDs remain valid, and nested calls with live parent contexts stay distinct.

use super::{InputFrame, TexEngine};
use crate::{CompileError, ExpansionTrace, Origin};
use std::collections::HashMap;

const MAX_TRACE_ENTRIES: usize = 1_000_000;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Identity {
    call: Origin,
    definition: Origin,
    name: u32,
}

#[derive(Default)]
pub(super) struct State {
    identities: HashMap<Identity, u32>,
}

impl TexEngine<'_> {
    /// All allocation paths, including EOF hooks, share this finite arena cap.
    /// A cache hit or safe tail reuse does not allocate another trace.
    pub(super) fn check_trace_capacity(&self, origin: Origin) -> Result<(), CompileError> {
        if self.source_map.expansions.len() >= MAX_TRACE_ENTRIES {
            return Err(self.source_map.error(
                origin,
                format!("expansion provenance limit exceeded ({MAX_TRACE_ENTRIES} entries)"),
            ));
        }
        Ok(())
    }

    /// Called after argument scanning has consumed completed caller frames.
    pub(super) fn macro_expansion_trace(
        &mut self,
        call: Origin,
        definition: Origin,
        name: u32,
    ) -> Result<u32, CompileError> {
        let identity = Identity {
            call,
            definition,
            name,
        };
        if self.runtime.initialization {
            if let Some(&trace) = self.provenance.identities.get(&identity) {
                return Ok(trace);
            }
            if let Some(trace) = call.expansion
                && self
                    .source_map
                    .expansions
                    .get(trace as usize)
                    .is_some_and(|entry| entry.name == name && entry.definition == definition)
                && !self.trace_has_pending_execution(trace)
            {
                // Do not cache this different call as an alias of the old
                // node: a later alias hit could bypass the liveness check.
                return Ok(trace);
            }
        }
        self.check_trace_capacity(call)?;
        self.source_map.expansions.try_reserve(1).map_err(|_| {
            self.source_map
                .error(call, "could not allocate expansion provenance")
        })?;
        if self.runtime.initialization {
            // Only newly allocated nodes enter this map, so its identity
            // count cannot exceed the bounded arena entry count.
            self.provenance.identities.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(call, "could not allocate initialization provenance cache")
            })?;
        }
        let trace = u32::try_from(self.source_map.expansions.len()).map_err(|_| {
            self.source_map
                .error(call, "too many macro expansion traces")
        })?;
        self.source_map.expansions.push(ExpansionTrace {
            call,
            definition,
            name,
        });
        if self.runtime.initialization {
            self.provenance.identities.insert(identity, trace);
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
            InputFrame::Replay { tokens, index, .. } => {
                tokens[*index..].iter().any(|token| refers(token.origin))
            }
            InputFrame::Noexpand { token } | InputFrame::BackedUp { token } => refers(token.origin),
            InputFrame::LatexReturn { origin, .. }
            | InputFrame::CloseFrontendGroup { origin, .. }
            | InputFrame::OutputEnd { origin } => refers(*origin),
            InputFrame::Boundary | InputFrame::File { .. } => false,
        })
    }
}
