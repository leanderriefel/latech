//! Expanded token-list scanning follows emitted group tokens, not raw source.
//!
//! Expansion can consume a brace as an operand (string/meaning/ifdefined),
//! introduce a brace through a macro, or obtain the closing brace from an EOF
//! hook. Reading a balanced raw body before expansion cannot model those cases.

use super::{CatCode, InputFrame, Key, Meaning, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

pub(super) const MAX_WHATSIT_TOKENS: usize = 262_144;

impl TexEngine<'_> {
    /// Capture the unexpanded body after the opening group has been consumed.
    pub(super) fn collect_raw_whatsit_tokens(
        &mut self,
        origin: Origin,
        context: &str,
    ) -> Result<Rc<[TexToken]>, CompileError> {
        let mut tokens = Vec::new();
        let mut depth = 0_usize;
        loop {
            let token = self
                .next_raw()?
                .ok_or_else(|| self.source_map.error(origin, format!("unclosed {context}")))?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => break,
                TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                _ => {}
            }
            if tokens.len() >= MAX_WHATSIT_TOKENS {
                return Err(self
                    .source_map
                    .error(token.origin, format!("{context} token budget exceeded")));
            }
            if tokens.len() == tokens.capacity() {
                tokens.try_reserve(1).map_err(|_| {
                    self.source_map
                        .error(origin, format!("could not allocate {context} tokens"))
                })?;
            }
            tokens.push(token);
        }
        Ok(tokens.into())
    }

    /// The opening group has already been consumed. Scan the live execution
    /// stream through its matching emitted closing group, preserving input
    /// frames and conditionals for the surrounding execution context.
    pub(super) fn collect_live_expanded_list(
        &mut self,
        origin: Origin,
        literal: bool,
        context: &str,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.collect_live_expanded_list_limited(origin, literal, context, usize::MAX)
    }

    pub(super) fn collect_live_expanded_list_limited(
        &mut self,
        origin: Origin,
        literal: bool,
        context: &str,
        limit: usize,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.with_expanded_list(origin, literal, |engine| {
            engine.scan_expanded_list_tokens_limited(origin, context, limit)
        })
    }

    pub(super) fn with_expanded_list<T>(
        &mut self,
        origin: Origin,
        literal: bool,
        scan: impl FnOnce(&mut Self) -> Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        let previous_scanner = self.definition_scanner_depth;
        let previous_literal = self.literal_collection;
        let previous_after = self.expand_after_depth;
        self.definition_depth += 1;
        self.definition_scanner_depth = self.expanded_token_depth + 1;
        self.literal_collection = literal;
        self.expand_after_depth = 0;
        let result = self.scan_balanced(origin, scan);
        self.definition_scanner_depth = previous_scanner;
        self.literal_collection = previous_literal;
        self.expand_after_depth = previous_after;
        self.definition_depth -= 1;
        result
    }

    pub(super) fn next_expanded_list_token(
        &mut self,
        context: &str,
    ) -> Result<Option<TexToken>, Box<CompileError>> {
        let Some((token, frozen)) = self.next_expanded_token()? else {
            return Ok(None);
        };
        let key = match token.kind {
            TexTokenKind::Control(id) => Some(Key::Control(id)),
            TexTokenKind::Active(ch) => Some(Key::Active(ch)),
            _ => None,
        };
        if !frozen
            && key.is_some_and(|key| {
                matches!(self.bindings.get(&key), None | Some(Meaning::Undefined))
            })
        {
            return Err(Box::new(self.source_map.error(
                token.origin,
                format!(
                    "undefined control sequence in {context}: {}",
                    self.converted_token(token.kind, false, false)
                ),
            )));
        }
        Ok(Some(token))
    }

    /// Also used for already captured macro arguments replayed by a caller.
    pub(super) fn scan_expanded_list_tokens(
        &mut self,
        origin: Origin,
        context: &str,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.scan_expanded_list_tokens_limited(origin, context, usize::MAX)
    }

    fn scan_expanded_list_tokens_limited(
        &mut self,
        origin: Origin,
        context: &str,
        limit: usize,
    ) -> Result<Vec<TexToken>, CompileError> {
        let mut output = Vec::new();
        let mut depth = 1_usize;
        // A nested conversion can reach the same boundary. Only the saved
        // write list owns the marker and its runaway preview.
        let write = matches!(self.frames.last(), Some(InputFrame::Write { index: 0, .. }));
        loop {
            let token = match self.next_expanded_list_token(context)? {
                Some(token) => token,
                None if write && self.recover_write_end(&output, origin)? => TexToken {
                    kind: TexTokenKind::Space,
                    origin,
                },
                None => {
                    return Err(self
                        .source_map
                        .error(origin, format!("unclosed group in {context}")));
                }
            };
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(output);
                    }
                }
                _ => {}
            }
            if output.len() >= limit {
                return Err(self.source_map.error(
                    token.origin,
                    format!("{context} token budget exceeded ({limit} tokens)"),
                ));
            }
            if output.len() == output.capacity() {
                output.try_reserve(1).map_err(|_| {
                    self.source_map
                        .error(origin, format!("could not allocate {context} tokens"))
                })?;
            }
            output.push(token);
            self.unproductive_expansions = 0;
        }
    }
}
