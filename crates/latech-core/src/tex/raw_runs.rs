//! Bounded walks over unread token-list frames.
//!
//! Skipped branches, macro arguments, balanced bodies, and unexpanded
//! replacement bodies mostly read plain tokens from one macro body, argument,
//! or non-frozen token list. Specialized slice walkers consume those tokens
//! directly without per-token `next_raw` overhead or outlined closures.
//! `next_raw` still handles everything with a side effect: frame exhaustion,
//! parameters, file input, outer recovery, alignment state, and budget checks.

use super::{
    BodyItem, CatCode, InputFrame, Key, MAX_EXPANSION_DEPTH, Primitive, TexEngine, TexToken,
    TexTokenKind, bindings::Bindings, conditionals, diagnostics,
};
use crate::Origin;

trait RunItem {
    fn raw_token(&self, trace: Option<u32>) -> Option<TexToken>;
}

impl RunItem for BodyItem {
    #[inline(always)]
    fn raw_token(&self, trace: Option<u32>) -> Option<TexToken> {
        match *self {
            Self::Token(mut token) => {
                token.origin.expansion = trace;
                Some(token)
            }
            Self::Parameter(_) => None,
        }
    }
}

impl RunItem for TexToken {
    #[inline(always)]
    fn raw_token(&self, trace: Option<u32>) -> Option<TexToken> {
        let mut token = *self;
        if let Some(expansion) = trace {
            token.origin.expansion = Some(expansion);
        }
        Some(token)
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn scan_grouped_slice<T: RunItem, const CAPTURE: bool>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    trace: Option<u32>,
    bindings: &Bindings,
    outer_or_watch: u64,
    par_token: Option<TexTokenKind>,
    preview: bool,
    depth: &mut usize,
    tokens: &mut Vec<TexToken>,
) -> (usize, bool) {
    let start = *index;
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut pos = start;
    let mut finished = false;
    while pos < end {
        let Some(token) = items[pos].raw_token(trace) else {
            break;
        };
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                if *depth == 0 {
                    pos += 1;
                    finished = true;
                    break;
                }
                *depth -= 1;
            }
            TexTokenKind::Control(id) => {
                if (outer_or_watch & 1u64.wrapping_shl(id)) != 0
                    && bindings.is_outer(Key::Control(id))
                {
                    break;
                }
                if par_token == Some(token.kind) {
                    break;
                }
            }
            TexTokenKind::Active(ch) => {
                if bindings.is_outer(Key::Active(ch)) || par_token == Some(token.kind) {
                    break;
                }
            }
            _ => {}
        }
        if CAPTURE || (preview && tokens.len() < diagnostics::RUNAWAY_PREVIEW_TOKENS) {
            tokens.push(token);
        }
        pos += 1;
    }
    *index = pos;
    (pos - start, finished)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn scan_delimited_slice<T: RunItem>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    trace: Option<u32>,
    bindings: &Bindings,
    outer_or_watch: u64,
    par_token: Option<TexTokenKind>,
    delimiter0: TexTokenKind,
    single: bool,
    depth: &mut usize,
    first_group_end: &mut Option<usize>,
    tokens: &mut Vec<TexToken>,
) -> (usize, bool) {
    let start = *index;
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut pos = start;
    let mut finished = false;
    while pos < end {
        let Some(token) = items[pos].raw_token(trace) else {
            break;
        };
        match token.kind {
            TexTokenKind::Control(id) => {
                if (outer_or_watch & 1u64.wrapping_shl(id)) != 0
                    && bindings.is_outer(Key::Control(id))
                {
                    break;
                }
            }
            TexTokenKind::Active(ch) => {
                if bindings.is_outer(Key::Active(ch)) {
                    break;
                }
            }
            _ => {}
        }
        if *depth == 0 {
            if token.kind == delimiter0 {
                if single {
                    pos += 1;
                    finished = true;
                }
                break;
            }
            if matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup)) {
                break;
            }
        }
        if par_token == Some(token.kind) {
            break;
        }
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                *depth -= 1;
                if *depth == 0 && first_group_end.is_none() {
                    *first_group_end = Some(tokens.len() + 1);
                }
            }
            _ => {}
        }
        tokens.push(token);
        pos += 1;
    }
    *index = pos;
    (pos - start, finished)
}

#[inline(always)]
fn scan_conditional_slice<T: RunItem>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    trace: Option<u32>,
    bindings: &Bindings,
    outer_or_watch: u64,
    depth: &mut usize,
) -> (usize, Option<(Primitive, Origin)>) {
    let start = *index;
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut pos = start;
    let mut finished = None;
    while pos < end {
        let Some(token) = items[pos].raw_token(trace) else {
            break;
        };
        let key = match token.kind {
            TexTokenKind::Control(id) => {
                if (outer_or_watch & 1u64.wrapping_shl(id)) != 0
                    && bindings.is_outer(Key::Control(id))
                {
                    break;
                }
                if !bindings.may_be_conditional_control(id) {
                    pos += 1;
                    continue;
                }
                Key::Control(id)
            }
            TexTokenKind::Active(ch) => {
                if bindings.is_outer(Key::Active(ch)) {
                    break;
                }
                Key::Active(ch)
            }
            _ => {
                pos += 1;
                continue;
            }
        };
        match bindings.conditional_primitive(key) {
            Some(primitive) if conditionals::is_conditional(primitive) => {
                if *depth == MAX_EXPANSION_DEPTH {
                    break;
                }
                *depth += 1;
            }
            Some(primitive @ (Primitive::Else | Primitive::Or | Primitive::Fi)) if *depth == 0 => {
                pos += 1;
                finished = Some((primitive, token.origin));
                break;
            }
            Some(Primitive::Fi) => *depth -= 1,
            _ => {}
        }
        pos += 1;
    }
    *index = pos;
    (pos - start, finished)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn scan_balanced_slice<T: RunItem>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    trace: Option<u32>,
    bindings: &Bindings,
    outer_or_watch: u64,
    depth: &mut usize,
    body: &mut Vec<TexToken>,
) -> (usize, Option<TexToken>) {
    let start = *index;
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut pos = start;
    let mut finished = None;
    while pos < end {
        let Some(token) = items[pos].raw_token(trace) else {
            break;
        };
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                if *depth == 0 {
                    pos += 1;
                    finished = Some(token);
                    break;
                }
                *depth -= 1;
            }
            TexTokenKind::Control(id) => {
                if (outer_or_watch & 1u64.wrapping_shl(id)) != 0
                    && bindings.is_outer(Key::Control(id))
                {
                    break;
                }
            }
            TexTokenKind::Active(ch) => {
                if bindings.is_outer(Key::Active(ch)) {
                    break;
                }
            }
            _ => {}
        }
        body.push(token);
        pos += 1;
    }
    *index = pos;
    (pos - start, finished)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn scan_replacement_slice<T: RunItem>(
    items: &[T],
    index: &mut usize,
    limit: usize,
    trace: Option<u32>,
    bindings: &Bindings,
    stop_mask: u64,
    depth: &mut usize,
    body: &mut Vec<BodyItem>,
) -> (usize, bool) {
    let start = *index;
    let end = items
        .len()
        .saturating_sub(1)
        .min(start.saturating_add(limit));
    let mut pos = start;
    let mut finished = false;
    while pos < end {
        let Some(token) = items[pos].raw_token(trace) else {
            break;
        };
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                if *depth == 0 {
                    pos += 1;
                    finished = true;
                    break;
                }
                *depth -= 1;
            }
            TexTokenKind::Character(_, CatCode::Parameter) | TexTokenKind::Active(_) => break,
            TexTokenKind::Control(id) => {
                if (stop_mask & 1u64.wrapping_shl(id)) != 0
                    && (bindings.is_outer(Key::Control(id))
                        || bindings.parameter_alias(id).is_some())
                {
                    break;
                }
            }
            _ => {}
        }
        body.push(BodyItem::Token(token));
        pos += 1;
    }
    *index = pos;
    (pos - start, finished)
}

impl TexEngine<'_> {
    #[inline(always)]
    fn finish_raw_run(&mut self, taken: usize, finished: bool) {
        self.raw_tokens += taken;
        if finished {
            // Leave the per-read state as next_raw does for a frame token.
            self.converted_alias = None;
            self.raw_noexpand = false;
            self.raw_frozen = false;
            self.diagnostic_frame = None;
            self.diagnostic_backup = None;
        }
    }

    #[inline(always)]
    pub(super) fn walk_grouped_argument<const CAPTURE: bool>(
        &mut self,
        long: bool,
        preview: bool,
        depth: &mut usize,
        tokens: &mut Vec<TexToken>,
    ) -> bool {
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let par_token = self
            .argument_rejects_paragraph(long)
            .then(|| self.paragraph_token_kind())
            .flatten();
        let outer_or_watch = self.bindings.outer_or_watch_mask();
        let bindings = &self.bindings;
        if self.lookahead.is_some() || self.alignment_active() {
            return false;
        }
        let (taken, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let mut pos = *index as usize;
                let res = scan_grouped_slice::<BodyItem, CAPTURE>(
                    &definition.body,
                    &mut pos,
                    limit,
                    Some(*trace),
                    bindings,
                    outer_or_watch,
                    par_token,
                    preview,
                    depth,
                    tokens,
                );
                *index = pos as u32;
                res
            }
            Some(InputFrame::Argument {
                tokens: frame_tokens,
                index,
                trace,
                ..
            }) => scan_grouped_slice::<TexToken, CAPTURE>(
                frame_tokens,
                index,
                limit,
                Some(*trace),
                bindings,
                outer_or_watch,
                par_token,
                preview,
                depth,
                tokens,
            ),
            Some(
                InputFrame::TokenList {
                    tokens: frame_tokens,
                    index,
                    ..
                }
                | InputFrame::BackedList {
                    tokens: frame_tokens,
                    index,
                }
                | InputFrame::Replay {
                    tokens: frame_tokens,
                    index,
                    frozen: false,
                },
            ) => scan_grouped_slice::<TexToken, CAPTURE>(
                frame_tokens,
                index,
                limit,
                None,
                bindings,
                outer_or_watch,
                par_token,
                preview,
                depth,
                tokens,
            ),
            _ => return false,
        };
        self.finish_raw_run(taken, finished);
        finished
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn walk_delimited_argument(
        &mut self,
        delimiter0: TexTokenKind,
        single: bool,
        long: bool,
        depth: &mut usize,
        first_group_end: &mut Option<usize>,
        tokens: &mut Vec<TexToken>,
    ) -> bool {
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let par_token = self
            .argument_rejects_paragraph(long)
            .then(|| self.paragraph_token_kind())
            .flatten();
        let outer_or_watch = self.bindings.outer_or_watch_mask();
        let bindings = &self.bindings;
        if self.lookahead.is_some() || self.alignment_active() {
            return false;
        }
        let (taken, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let mut pos = *index as usize;
                let res = scan_delimited_slice(
                    &definition.body,
                    &mut pos,
                    limit,
                    Some(*trace),
                    bindings,
                    outer_or_watch,
                    par_token,
                    delimiter0,
                    single,
                    depth,
                    first_group_end,
                    tokens,
                );
                *index = pos as u32;
                res
            }
            Some(InputFrame::Argument {
                tokens: frame_tokens,
                index,
                trace,
                ..
            }) => scan_delimited_slice(
                frame_tokens,
                index,
                limit,
                Some(*trace),
                bindings,
                outer_or_watch,
                par_token,
                delimiter0,
                single,
                depth,
                first_group_end,
                tokens,
            ),
            Some(
                InputFrame::TokenList {
                    tokens: frame_tokens,
                    index,
                    ..
                }
                | InputFrame::BackedList {
                    tokens: frame_tokens,
                    index,
                }
                | InputFrame::Replay {
                    tokens: frame_tokens,
                    index,
                    frozen: false,
                },
            ) => scan_delimited_slice(
                frame_tokens,
                index,
                limit,
                None,
                bindings,
                outer_or_watch,
                par_token,
                delimiter0,
                single,
                depth,
                first_group_end,
                tokens,
            ),
            _ => return false,
        };
        self.finish_raw_run(taken, finished);
        finished
    }

    #[inline(always)]
    pub(super) fn walk_conditional_skip(
        &mut self,
        depth: &mut usize,
    ) -> Option<(Primitive, Origin)> {
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let outer_or_watch = self.bindings.outer_or_watch_mask();
        let bindings = &self.bindings;
        if self.lookahead.is_some() || self.alignment_active() {
            return None;
        }
        let (taken, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let mut pos = *index as usize;
                let res = scan_conditional_slice(
                    &definition.body,
                    &mut pos,
                    limit,
                    Some(*trace),
                    bindings,
                    outer_or_watch,
                    depth,
                );
                *index = pos as u32;
                res
            }
            Some(InputFrame::Argument {
                tokens: frame_tokens,
                index,
                trace,
                ..
            }) => scan_conditional_slice(
                frame_tokens,
                index,
                limit,
                Some(*trace),
                bindings,
                outer_or_watch,
                depth,
            ),
            Some(
                InputFrame::TokenList {
                    tokens: frame_tokens,
                    index,
                    ..
                }
                | InputFrame::BackedList {
                    tokens: frame_tokens,
                    index,
                }
                | InputFrame::Replay {
                    tokens: frame_tokens,
                    index,
                    frozen: false,
                },
            ) => scan_conditional_slice(
                frame_tokens,
                index,
                limit,
                None,
                bindings,
                outer_or_watch,
                depth,
            ),
            _ => return None,
        };
        self.finish_raw_run(taken, finished.is_some());
        finished
    }

    #[inline(always)]
    pub(super) fn walk_balanced_body(
        &mut self,
        depth: &mut usize,
        body: &mut Vec<TexToken>,
    ) -> Option<TexToken> {
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let outer_or_watch = self.bindings.outer_or_watch_mask();
        let bindings = &self.bindings;
        if self.lookahead.is_some() || self.alignment_active() {
            return None;
        }
        let (taken, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let mut pos = *index as usize;
                let res = scan_balanced_slice(
                    &definition.body,
                    &mut pos,
                    limit,
                    Some(*trace),
                    bindings,
                    outer_or_watch,
                    depth,
                    body,
                );
                *index = pos as u32;
                res
            }
            Some(InputFrame::Argument {
                tokens: frame_tokens,
                index,
                trace,
                ..
            }) => scan_balanced_slice(
                frame_tokens,
                index,
                limit,
                Some(*trace),
                bindings,
                outer_or_watch,
                depth,
                body,
            ),
            Some(
                InputFrame::TokenList {
                    tokens: frame_tokens,
                    index,
                    ..
                }
                | InputFrame::BackedList {
                    tokens: frame_tokens,
                    index,
                }
                | InputFrame::Replay {
                    tokens: frame_tokens,
                    index,
                    frozen: false,
                },
            ) => scan_balanced_slice(
                frame_tokens,
                index,
                limit,
                None,
                bindings,
                outer_or_watch,
                depth,
                body,
            ),
            _ => return None,
        };
        self.finish_raw_run(taken, finished.is_some());
        finished
    }

    #[inline(always)]
    pub(super) fn walk_replacement_body(
        &mut self,
        depth: &mut usize,
        body: &mut Vec<BodyItem>,
    ) -> bool {
        let limit = self.next_token_check.saturating_sub(self.raw_tokens);
        let stop_mask =
            self.bindings.outer_or_watch_mask() | self.bindings.parameter_or_watch_mask();
        let bindings = &self.bindings;
        if self.lookahead.is_some() || self.alignment_active() {
            return false;
        }
        let (taken, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let mut pos = *index as usize;
                let res = scan_replacement_slice(
                    &definition.body,
                    &mut pos,
                    limit,
                    Some(*trace),
                    bindings,
                    stop_mask,
                    depth,
                    body,
                );
                *index = pos as u32;
                res
            }
            Some(InputFrame::Argument {
                tokens: frame_tokens,
                index,
                trace,
                ..
            }) => scan_replacement_slice(
                frame_tokens,
                index,
                limit,
                Some(*trace),
                bindings,
                stop_mask,
                depth,
                body,
            ),
            Some(
                InputFrame::TokenList {
                    tokens: frame_tokens,
                    index,
                    ..
                }
                | InputFrame::BackedList {
                    tokens: frame_tokens,
                    index,
                }
                | InputFrame::Replay {
                    tokens: frame_tokens,
                    index,
                    frozen: false,
                },
            ) => scan_replacement_slice(
                frame_tokens,
                index,
                limit,
                None,
                bindings,
                stop_mask,
                depth,
                body,
            ),
            _ => return false,
        };
        self.finish_raw_run(taken, finished);
        finished
    }
}

#[cfg(test)]
mod tests {
    use super::super::{TexEngine, TexInteractionMode};

    fn collect_text(source: &str) -> String {
        let mut engine = TexEngine::new(source);
        let mut out = String::new();
        while let Some(token) = engine.next().unwrap() {
            match token.kind {
                super::TexTokenKind::Character(ch, _) => out.push(ch),
                super::TexTokenKind::Space => out.push(' '),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn raw_run_replacement_respects_let_parameter_alias_and_outer() {
        let out = collect_text(r"\let\p=#\def\make{\def\f\p\p1{[\p\p1\p\p\p\p]}}\make\f{ok}");
        assert_eq!(out.trim_end(), "[ok#]");

        let mut engine = TexEngine::new(r"\outer\def\bad{}\def\wrap{\def\g{a\bad b}}\wrap");
        let err = loop {
            match engine.next() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("expected outer error"),
                Err(e) => break e,
            }
        };
        assert!(err.message.contains("forbidden outer control sequence"));
    }

    #[test]
    fn raw_run_conditional_skip_respects_let_aliases() {
        let out = collect_text(
            r"\let\myif\iftrue\let\myfi\fi\def\run{\iffalse a\myif b\myfi c\else ok\fi}\run",
        );
        assert_eq!(out, "ok");
    }

    #[test]
    fn raw_run_balanced_body_respects_outer_and_recovery_preview() {
        let mut engine = TexEngine::new(r"\outer\def\bad{}\def\run{\unexpanded{abc\bad def}}\run");
        let err = loop {
            match engine.next() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("expected outer error in unexpanded"),
                Err(e) => break e,
            }
        };
        assert!(err.message.contains("forbidden outer control sequence"));

        let mut rec = TexEngine::new(r"\outer\def\bad{}\def\wrap{\def\g{abcd\bad ef}}\wrap");
        rec.enable_error_recovery(TexInteractionMode::Nonstop)
            .unwrap();
        while rec.next().unwrap().is_some() {}
        assert!(rec.diagnostic_count() > 0);
        assert!(rec.source_map().recovered_errors.iter().any(|error| {
            error
                .diagnostic
                .message
                .contains("Forbidden control sequence found while scanning definition")
        }));
    }
}
