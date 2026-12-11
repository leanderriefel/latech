//! TeX WEB make_accent and its intervening assignments.

use super::boxes::{BoxKind, BoxNode, FontGlyph, KernKind, Packing};
use super::diagnostics::IntegerRangeError;
use super::{CatCode, MissingNumber, Primitive, TexEngine, TexTokenKind, primitives};
use crate::{CompileError, Origin};

impl TexEngine<'_> {
    pub(super) fn make_text_accent(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self
            .boxes
            .active
            .last()
            .is_none_or(|builder| builder.kind != BoxKind::Horizontal)
        {
            return Err(self.source_map.error(
                origin,
                "\\accent requires a source paragraph or horizontal TeX box",
            ));
        }
        let slot = self.scan_accent_slot(origin)?;
        let Some(accent) = self.box_font_glyph(slot, origin)? else {
            return Ok(());
        };
        // Assignments can change both the selected font and its fontdimens.
        let x_height = self.source_font_parameter(accent.font, 5).unwrap_or(0);
        let slant = self.source_font_parameter(accent.font, 1).unwrap_or(0);
        let tail = if let Some(base) = self.scan_accent_base()? {
            let base_slant = self.source_font_parameter(base.font, 1).unwrap_or(0);
            let width = accent.width;
            let delta = ((base.width - width) as f64 / 2.0
                + base.height as f64 * base_slant as f64 / 65_536.0
                - x_height as f64 * slant as f64 / 65_536.0)
                .round() as i64;
            let shift = x_height - base.height;
            let mut mark = BoxNode::Glyph(accent);
            if shift != 0 {
                mark = BoxNode::Box {
                    value: self.pack_horizontal_nodes(vec![mark], Packing::Natural, origin)?,
                    shift,
                    origin,
                };
            }
            let kern = |width| BoxNode::Kern {
                width,
                kind: KernKind::Accent,
                origin,
            };
            for node in [kern(delta), mark, kern(-width - delta)] {
                self.append_box_node_raw(node, origin)?;
            }
            base
        } else {
            accent
        };
        self.append_box_node_raw(BoxNode::Glyph(tail), origin)?;
        self.boxes
            .active
            .last_mut()
            .expect("horizontal builder")
            .spacefactor = 1_000;
        Ok(())
    }

    fn scan_accent_slot(&mut self, origin: Origin) -> Result<char, CompileError> {
        let value = self.scan_integer(origin, MissingNumber::Recover)?;
        match u8::try_from(value) {
            Ok(slot) => Ok(char::from(slot)),
            Err(_) => {
                self.recover_integer_range_error(IntegerRangeError::Character(value), origin)?;
                Ok('\0')
            }
        }
    }

    fn scan_accent_base(&mut self) -> Result<Option<FontGlyph>, CompileError> {
        while let Some(token) = self.next_nonspace_expanded()? {
            let primitive = self.primitive_meaning(token.kind);
            if self.raw_noexpand
                || matches!(primitive, Some(Primitive::Relax | Primitive::NoexpandRelax))
            {
                continue;
            }
            if self.starts_assignment(token.kind) {
                self.unread(token);
                let saved = std::mem::replace(&mut self.callbacks.accent_assignment, true);
                let result = self.prefixed_assignment(false, false, token.origin);
                self.callbacks.accent_assignment = saved;
                result?;
                continue;
            }
            let character = match token.kind {
                TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => character,
                _ if primitive == Some(Primitive::Extra(primitives::Command::Char)) => {
                    self.scan_accent_slot(token.origin)?
                }
                _ => {
                    let Some(code) = self.character_code(token.kind) else {
                        self.unread(token);
                        return Ok(None);
                    };
                    char::from_u32(code).expect("validated character code")
                }
            };
            return self.box_font_glyph(character, token.origin);
        }
        Ok(None)
    }
}
