//! TeX special whatsits retain tokens and print their bytes at shipout.
//!
//! Ordinary specials expand when scanned. The shipout keyword defers expansion
//! until a particular copy ships. Both print with the then-current escapechar
//! and control-symbol catcodes.

use super::token_lists::MAX_WHATSIT_TOKENS;
use super::{CatCode, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_SPECIAL_BYTES: usize = 1024 * 1024;
pub(super) const MAX_JOB_SPECIAL_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Special {
    pub(crate) text: SpecialText,
    pub(crate) origin: Origin,
}

#[derive(Clone, Debug)]
pub(crate) enum SpecialText {
    Expanded(Rc<[TexToken]>),
    Shipout(Rc<[TexToken]>),
}

/// The immutable bytes emitted by one occurrence of a shipped special.
/// Backend interpretation is separate from TeX token execution.
#[derive(Clone, Debug)]
pub struct ShippedSpecial {
    pub payload: Rc<[u8]>,
    pub origin: Origin,
}

impl TexEngine<'_> {
    pub(super) fn execute_special(&mut self, origin: Origin) -> Result<(), CompileError> {
        let defer = self.scan_special_shipout_keyword(origin)?;
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.execute_special_inner(origin, defer)
        })
    }

    fn scan_special_shipout_keyword(&mut self, origin: Origin) -> Result<bool, CompileError> {
        let mut matched = Vec::new();
        for expected in "shipout".chars() {
            let candidate = loop {
                let candidate = self.next_expanded_token()?;
                if matched.is_empty()
                    && candidate.is_some_and(|(token, _)| token.kind == TexTokenKind::Space)
                {
                    continue;
                }
                break candidate;
            };
            if let Some((token, frozen)) = candidate {
                if !frozen
                    && matches!(token.kind, TexTokenKind::Character(ch, _) if ch.eq_ignore_ascii_case(&expected))
                {
                    matched.push(token);
                    continue;
                }
                self.unread(token);
            }
            self.back_replay(matched, false, origin)?;
            return Ok(false);
        }
        Ok(true)
    }

    fn execute_special_inner(&mut self, origin: Origin, defer: bool) -> Result<(), CompileError> {
        // Operand expansion can see this node through \lastnodetype.
        self.append_special_node(Special {
            text: SpecialText::Expanded(Rc::from([])),
            origin,
        })?;
        self.retain_special_trace(origin, origin)?;
        self.scan_braced_whatsit_opening(origin, "special")?;
        let text = if defer {
            SpecialText::Shipout(self.collect_raw_whatsit_tokens(origin, "special text")?)
        } else {
            SpecialText::Expanded(
                self.collect_live_expanded_list_limited(
                    origin,
                    true,
                    "special expansion",
                    MAX_WHATSIT_TOKENS,
                )?
                .into(),
            )
        };
        let tokens = match &text {
            SpecialText::Expanded(tokens) | SpecialText::Shipout(tokens) => tokens,
        };
        for token in tokens.iter() {
            self.retain_special_trace(token.origin, origin)?;
        }
        self.seal_special_node(Special { text, origin })
    }

    pub(super) fn scan_braced_whatsit_tokens(
        &mut self,
        origin: Origin,
        context: &str,
        limit: usize,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.scan_braced_whatsit_opening(origin, context)?;
            engine.collect_live_expanded_list_limited(
                origin,
                true,
                &format!("{context} expansion"),
                limit,
            )
        })
    }

    pub(super) fn scan_braced_whatsit_opening(
        &mut self,
        origin: Origin,
        context: &str,
    ) -> Result<(), CompileError> {
        let opening = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, format!("missing braced {context} text"))
            })?;
            // scan_left_brace ignores relaxation commands before the brace.
            if self.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                break token;
            }
        };
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self.source_map.error(
                opening.origin,
                format!("{context} text must begin with a group"),
            ));
        }
        Ok(())
    }

    pub(super) fn retain_special_trace(
        &mut self,
        saved: Origin,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if let Some(trace) = saved.expansion
            && !self.page.special_traces.contains(&trace)
        {
            self.page.special_traces.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not retain special token provenance")
            })?;
            self.page.special_traces.insert(trace);
        }
        Ok(())
    }

    pub(super) fn specials_refer_to_trace(&self, trace: u32) -> bool {
        self.page.special_traces.contains(&trace)
    }

    pub(super) fn serialize_special(
        &mut self,
        special: &Special,
    ) -> Result<ShippedSpecial, CompileError> {
        let expanded;
        let tokens = match &special.text {
            SpecialText::Expanded(tokens) => tokens.as_ref(),
            SpecialText::Shipout(tokens) => {
                expanded = self.expand_output_tokens(
                    super::streams::OutputExpansion::Whatsit(tokens, "special shipout expansion"),
                    special.origin,
                )?;
                expanded.as_slice()
            }
        };
        let bytes = self.whatsit_bytes(tokens, special.origin)?;
        if bytes.len() > MAX_JOB_SPECIAL_BYTES.saturating_sub(self.page.special_bytes) {
            return Err(self.source_map.error(
                special.origin,
                "shipped special byte budget exceeded (16 MiB)",
            ));
        }
        self.page.special_bytes += bytes.len();
        Ok(ShippedSpecial {
            payload: bytes.into(),
            origin: special.origin,
        })
    }

    pub(super) fn whatsit_bytes(
        &self,
        tokens: &[TexToken],
        origin: Origin,
    ) -> Result<Vec<u8>, CompileError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(tokens.len().min(MAX_SPECIAL_BYTES))
            .map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate shipped special payload")
            })?;
        for token in tokens {
            // Avoid allocating an unbounded control name before checking the
            // byte cap. Printing itself below never allocates a token string.
            match token.kind {
                TexTokenKind::Control(id) => {
                    self.special_escape(&mut bytes, origin)?;
                    let name = self.name(id);
                    if name.is_empty() {
                        self.special_text(&mut bytes, "csname", origin)?;
                        self.special_escape(&mut bytes, origin)?;
                        self.special_text(&mut bytes, "endcsname ", origin)?;
                    } else {
                        self.special_text(&mut bytes, name, origin)?;
                        if name.chars().count() > 1
                            || name
                                .chars()
                                .next()
                                .is_some_and(|ch| self.catcode(ch) == CatCode::Letter)
                        {
                            self.special_byte(&mut bytes, b' ', origin)?;
                        }
                    }
                }
                TexTokenKind::Character(ch, category) => {
                    self.special_character(&mut bytes, ch, origin)?;
                    if category == CatCode::Parameter {
                        self.special_character(&mut bytes, ch, origin)?;
                    }
                }
                TexTokenKind::Active(ch) => {
                    self.special_character(&mut bytes, ch, origin)?;
                }
                TexTokenKind::Space => self.special_byte(&mut bytes, b' ', origin)?,
                // These execution token encodings print their command
                // identity, as show_token_list does for frozen font/mathchar.
                kind @ (TexTokenKind::Font(_) | TexTokenKind::MathCharacter(_)) => {
                    let text = self.converted_write_token(kind, true, true);
                    self.special_text(&mut bytes, &text, origin)?;
                }
            }
        }
        Ok(bytes)
    }

    fn special_escape(&self, bytes: &mut Vec<u8>, origin: Origin) -> Result<(), CompileError> {
        if let Ok(value) = u8::try_from(self.integer_parameters[0]) {
            self.special_byte(bytes, value, origin)?;
        }
        Ok(())
    }

    fn special_text(
        &self,
        bytes: &mut Vec<u8>,
        text: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        for ch in text.chars() {
            self.special_character(bytes, ch, origin)?;
        }
        Ok(())
    }

    fn special_character(
        &self,
        bytes: &mut Vec<u8>,
        ch: char,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if let Ok(byte) = u8::try_from(u32::from(ch)) {
            self.special_byte(bytes, byte, origin)
        } else {
            // The engine's Unicode scalar extension uses UTF-8 for characters
            // outside TeX82's byte domain, preserving their entire encoding.
            let mut encoded = [0; 4];
            for &byte in ch.encode_utf8(&mut encoded).as_bytes() {
                self.special_byte(bytes, byte, origin)?;
            }
            Ok(())
        }
    }

    #[inline]
    fn special_byte(
        &self,
        bytes: &mut Vec<u8>,
        byte: u8,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if bytes.len() >= MAX_SPECIAL_BYTES {
            return Err(self
                .source_map
                .error(origin, "special payload budget exceeded (1 MiB)"));
        }
        if bytes.len() == bytes.capacity() {
            bytes.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate shipped special payload")
            })?;
        }
        bytes.push(byte);
        Ok(())
    }
}
