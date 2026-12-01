//! e-TeX's immediate, unexpanded boolean-conditional reversal.
//!
//! `unless` consumes exactly one raw token. Its current meaning must already
//! be a boolean conditional: a macro which would expand to one is not enough.
//! The following conditional keeps its normal operand scanner and stack node;
//! only its completed truth value is reversed. In skipped text the prefix is
//! inert, while the following raw conditional still establishes nesting.
//!
//! Reference: TeX Live's `etex.ch`, the conditional-reversal section:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/etexdir/etex.ch

use super::{Primitive, TexEngine, TexTokenKind, boxes, dimensions, streams};
use crate::{CompileError, Origin};

pub(super) fn conditional_type_code(primitive: Primitive, reversed: bool) -> i8 {
    // e-TeX reports cur_if + 1 and negates reversed tests. The numbers are
    // the TeX/e-TeX command codes, independent of Rust's enum representation.
    let code = match primitive {
        Primitive::If => 1,
        Primitive::Ifcat => 2,
        Primitive::Ifnum => 3,
        Primitive::Dimension(dimensions::Command::Ifdim) => 4,
        Primitive::Ifodd => 5,
        Primitive::Box(boxes::Command::Ifvmode) => 6,
        Primitive::Box(boxes::Command::Ifhmode) => 7,
        Primitive::Box(boxes::Command::Ifmmode) => 8,
        Primitive::Box(boxes::Command::Ifinner) => 9,
        Primitive::Box(boxes::Command::Ifvoid) => 10,
        Primitive::Box(boxes::Command::Ifhbox) => 11,
        Primitive::Box(boxes::Command::Ifvbox) => 12,
        Primitive::Ifx => 13,
        Primitive::Stream(streams::Command::Ifeof) => 14,
        Primitive::Iftrue => 15,
        Primitive::Iffalse => 16,
        Primitive::Ifcase => 17,
        Primitive::Ifdefined => 18,
        Primitive::Ifcsname => 19,
        Primitive::Iffontchar => 20,
        Primitive::Ifincsname => 21,
        _ => unreachable!("conditional type code requires a supported test"),
    };
    if reversed { -code } else { code }
}

impl TexEngine<'_> {
    pub(super) fn start_unless_conditional(&mut self, origin: Origin) -> Result<(), CompileError> {
        let token = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing boolean conditional after \\unless")
        })?;
        let primitive = self.primitive_meaning(token.kind);
        // A token preceded by TeX's dont_expand marker has the current
        // unexpandable relax meaning, even though its saved identity is an if.
        if !self.raw_noexpand
            && let Some(primitive) = primitive
            && matches!(
                primitive,
                Primitive::Iftrue
                    | Primitive::Iffalse
                    | Primitive::Ifdefined
                    | Primitive::Ifcsname
                    | Primitive::Iffontchar
                    | Primitive::Ifincsname
                    | Primitive::Ifx
                    | Primitive::Ifnum
                    | Primitive::If
                    | Primitive::Ifcat
                    | Primitive::Ifodd
                    | Primitive::Dimension(dimensions::Command::Ifdim)
                    | Primitive::Stream(streams::Command::Ifeof)
                    | Primitive::Box(
                        boxes::Command::Ifvoid
                            | boxes::Command::Ifhbox
                            | boxes::Command::Ifvbox
                            | boxes::Command::Ifhmode
                            | boxes::Command::Ifvmode
                            | boxes::Command::Ifmmode
                            | boxes::Command::Ifinner,
                    )
            )
        {
            return self.start_conditional_reversed(primitive, token.origin, true);
        }
        Err(self.source_map.error(
            token.origin,
            format!(
                "\\unless requires an unexpanded boolean conditional; found {}{}",
                if token.kind == TexTokenKind::Space {
                    "a space token".to_owned()
                } else {
                    self.converted_token(token.kind, false, false)
                },
                if self.raw_noexpand {
                    " (currently frozen as \\relax)"
                } else if primitive == Some(Primitive::Ifcase) {
                    " (\\ifcase is not boolean)"
                } else {
                    ""
                }
            ),
        ))
    }
}
