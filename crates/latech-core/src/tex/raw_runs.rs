//! Bounded walks over unread macro text.
//!
//! Skipped branches and macro arguments mostly read plain tokens from one
//! macro body or argument. A walk offers those tokens straight from the
//! frame's slice. `next_raw` still reads everything with a side effect: frame
//! exhaustion, parameters, file input, outer recovery, alignment state and
//! execution checks.

use super::{BodyItem, InputFrame, Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use super::{bindings::Bindings, paragraph};
use crate::ControlNames;

pub(super) enum Step {
    Take,
    /// Leave this token for `next_raw`.
    Stop,
    /// Consume this token and end the walk with it.
    Finish,
}

pub(super) struct View<'a> {
    bindings: &'a Bindings,
    names: &'a ControlNames,
    paragraph: Option<Key>,
}

impl View<'_> {
    #[inline]
    pub(super) fn is_outer(&self, kind: TexTokenKind) -> bool {
        Key::from_token(kind).is_some_and(|key| self.bindings.is_outer(key))
    }

    #[inline]
    pub(super) fn primitive(&self, kind: TexTokenKind) -> Option<Primitive> {
        match self.bindings.get(&Key::from_token(kind)?) {
            Some(Meaning::Primitive(primitive)) => Some(*primitive),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn is_paragraph(&self, kind: TexTokenKind) -> bool {
        paragraph::is_paragraph_kind(self.paragraph, self.names, kind)
    }
}

#[inline(always)]
fn walk<T>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    token: impl Fn(&T) -> Option<TexToken>,
    mut visit: impl FnMut(TexToken) -> Step,
) -> (usize, Option<TexToken>) {
    let start = *index;
    // Reading the last item completes the frame, which belongs to next_raw.
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut finished = None;
    while *index < end {
        let Some(token) = token(&items[*index]) else {
            break;
        };
        match visit(token) {
            Step::Take => *index += 1,
            Step::Stop => break,
            Step::Finish => {
                *index += 1;
                finished = Some(token);
                break;
            }
        }
    }
    (*index - start, finished)
}

impl TexEngine<'_> {
    /// Offer tokens that `next_raw` would return unchanged, in order, until
    /// `visit` stops or finishes or the next one needs `next_raw`. Returns
    /// the finishing token. `visit` must stop at outer commands.
    #[inline(always)]
    pub(super) fn walk_raw_run(
        &mut self,
        mut visit: impl FnMut(&View<'_>, TexToken) -> Step,
    ) -> Option<TexToken> {
        if self.lookahead.is_some() || self.alignment_active() {
            return None;
        }
        // The read past this limit runs the token budget and cancellation check.
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let view = View {
            bindings: &self.bindings,
            names: &self.source_map.names,
            paragraph: self.boxes.paragraphs.token_name,
        };
        let (taken, finished) = match self.frames.last_mut() {
            Some(InputFrame::Body {
                definition,
                index,
                trace,
                ..
            }) => {
                let trace = Some(*trace);
                walk(
                    &definition.body,
                    index,
                    limit,
                    |item| match *item {
                        BodyItem::Token(mut token) => {
                            token.origin.expansion = trace;
                            Some(token)
                        }
                        BodyItem::Parameter(_) => None,
                    },
                    |token| visit(&view, token),
                )
            }
            Some(InputFrame::Argument {
                tokens,
                index,
                trace,
                ..
            }) => {
                let trace = Some(*trace);
                walk(
                    tokens,
                    index,
                    limit,
                    |token| {
                        let mut token = *token;
                        token.origin.expansion = trace;
                        Some(token)
                    },
                    |token| visit(&view, token),
                )
            }
            _ => return None,
        };
        self.raw_tokens += taken;
        if finished.is_some() {
            // Leave the per-read state as next_raw does for a frame token.
            self.converted_alias = None;
            self.raw_noexpand = false;
            self.raw_frozen = false;
            self.diagnostic_frame = None;
            self.diagnostic_backup = None;
        }
        finished
    }
}
