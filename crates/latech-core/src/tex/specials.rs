//! TeX special whatsits: expand tokens now, print their bytes at shipout.
//!
//! TeX WEB do_extension calls scan_toks(false,true), retaining that immutable
//! token list. special_out calls show_token_list only when a particular copy
//! is shipped, so escapechar and single-character control catcodes are live
//! then. No backend language is interpreted by this execution layer.

use super::{CatCode, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_SPECIAL_TOKENS: usize = 262_144;
const MAX_SPECIAL_BYTES: usize = 1024 * 1024;
pub(super) const MAX_JOB_SPECIAL_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Special {
    pub(crate) tokens: Rc<[TexToken]>,
    pub(crate) origin: Origin,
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
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.execute_special_inner(origin)
        })
    }

    pub(super) fn execute_special_inner(&mut self, origin: Origin) -> Result<(), CompileError> {
        // do_extension appends its whatsit before scan_toks. Expandable
        // observers in the operand therefore see this very node as the tail.
        self.append_special_node(Special {
            tokens: Rc::from([]),
            origin,
        })?;
        self.retain_special_trace(origin, origin)?;
        let tokens =
            self.scan_braced_whatsit_tokens_inner(origin, "special", MAX_SPECIAL_TOKENS)?;
        for saved in tokens.iter().map(|token| token.origin) {
            self.retain_special_trace(saved, origin)?;
        }
        self.seal_special_node(Special {
            tokens: tokens.into(),
            origin,
        })
    }

    pub(super) fn scan_braced_whatsit_tokens(
        &mut self,
        origin: Origin,
        context: &str,
        limit: usize,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.scan_braced_whatsit_tokens_inner(origin, context, limit)
        })
    }

    fn scan_braced_whatsit_tokens_inner(
        &mut self,
        origin: Origin,
        context: &str,
        limit: usize,
    ) -> Result<Vec<TexToken>, CompileError> {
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
        self.collect_live_expanded_list_limited(
            origin,
            true,
            &format!("{context} expansion"),
            limit,
        )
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
        let mut bytes = Vec::new();
        for token in special.tokens.iter() {
            // Avoid allocating an unbounded control name before checking the
            // byte cap. Printing itself below never allocates a token string.
            match token.kind {
                TexTokenKind::Control(id) => {
                    self.special_escape(&mut bytes, special.origin)?;
                    let name = self.name(id);
                    if name.is_empty() {
                        self.special_text(&mut bytes, "csname", special.origin)?;
                        self.special_escape(&mut bytes, special.origin)?;
                        self.special_text(&mut bytes, "endcsname ", special.origin)?;
                    } else {
                        self.special_text(&mut bytes, name, special.origin)?;
                        if name.chars().count() > 1
                            || name
                                .chars()
                                .next()
                                .is_some_and(|ch| self.catcode(ch) == CatCode::Letter)
                        {
                            self.special_byte(&mut bytes, b' ', special.origin)?;
                        }
                    }
                }
                TexTokenKind::Character(ch, category) => {
                    self.special_character(&mut bytes, ch, special.origin)?;
                    if category == CatCode::Parameter {
                        self.special_character(&mut bytes, ch, special.origin)?;
                    }
                }
                TexTokenKind::Active(ch) => {
                    self.special_character(&mut bytes, ch, special.origin)?;
                }
                TexTokenKind::Space => self.special_byte(&mut bytes, b' ', special.origin)?,
                // These execution token encodings print their command
                // identity, as show_token_list does for frozen font/mathchar.
                kind @ (TexTokenKind::Font(_) | TexTokenKind::MathCharacter(_)) => {
                    let text = self.converted_write_token(kind, true, true);
                    self.special_text(&mut bytes, &text, special.origin)?;
                }
            }
        }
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
