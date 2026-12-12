//! Numeric comparisons, branch delimiters, and e-TeX conditional reversal.
//!
//! `unless` consumes exactly one raw token. Its current meaning must already
//! be a boolean conditional: a macro which would expand to one is not enough.
//! The following conditional keeps its normal operand scanner and stack node;
//! only its completed truth value is reversed. In skipped text the prefix is
//! inert, while the following raw conditional still establishes nesting.
//!
//! Reference: TeX Live's `etex.ch`, the conditional-reversal section:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/etexdir/etex.ch

use super::{
    CatCode, MissingNumber, Primitive, TexEngine, TexToken, TexTokenKind, boxes, dimensions,
    streams,
};
use crate::{CompileError, Origin};

pub(super) fn conditional_type_code(primitive: Primitive, reversed: bool) -> Option<i8> {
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
        Primitive::Ifpdfabsnum => 23,
        Primitive::Ifpdfabsdim => 24,
        _ => return None,
    };
    Some(if reversed { -code } else { code })
}

pub(super) fn is_conditional(primitive: Primitive) -> bool {
    conditional_type_code(primitive, false).is_some()
}

pub(super) fn boolean_test(primitive: Primitive) -> bool {
    primitive != Primitive::Ifcase && is_conditional(primitive)
}

#[derive(Clone, Copy)]
pub(super) enum Comparison {
    Integer,
    Dimension,
    AbsoluteInteger,
    AbsoluteDimension,
}

impl TexEngine<'_> {
    pub(super) fn compare_operands(
        &mut self,
        kind: Comparison,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        use std::cmp::Ordering;

        let operand = |engine: &mut Self| match kind {
            Comparison::Integer | Comparison::AbsoluteInteger => {
                engine.scan_integer(origin, MissingNumber::Recover)
            }
            Comparison::Dimension | Comparison::AbsoluteDimension => engine.read_dimension(origin),
        };
        let left = operand(self)?;
        let token = self.next_nonspace_expanded()?.ok_or_else(|| {
            self.source_map.error(
                origin,
                match kind {
                    Comparison::Integer => "missing \\ifnum comparison operator",
                    Comparison::Dimension => "missing dimension comparison relation",
                    Comparison::AbsoluteInteger => "missing \\ifpdfabsnum comparison operator",
                    Comparison::AbsoluteDimension => "missing \\ifpdfabsdim comparison operator",
                },
            )
        })?;
        // TeX compares cur_tok here. A control let to '=' is not that token.
        let relation = match self.original_token_alias(token).unwrap_or(token).kind {
            TexTokenKind::Character('<', CatCode::Other) => Ordering::Less,
            TexTokenKind::Character('=', CatCode::Other) => Ordering::Equal,
            TexTokenKind::Character('>', CatCode::Other) => Ordering::Greater,
            _ => {
                self.recover_missing_relation(kind, token)?;
                Ordering::Equal
            }
        };
        let right = operand(self)?;
        let order = match kind {
            Comparison::Integer | Comparison::Dimension => left.cmp(&right),
            Comparison::AbsoluteInteger | Comparison::AbsoluteDimension => {
                left.unsigned_abs().cmp(&right.unsigned_abs())
            }
        };
        Ok(order == relation)
    }

    pub(super) fn expand_conditional_delimiter(
        &mut self,
        delimiter: Primitive,
        token: TexToken,
    ) -> Result<Option<TexToken>, CompileError> {
        let origin = token.origin;
        // A delimiter interrupting an operand is traced both here and when
        // TeX sees it again after the inserted \relax.
        self.trace_conditional(delimiter, origin)?;
        let open = self.conditionals.last();
        if open.is_some_and(|test| test.pending) {
            return self.delay_with_relax(token).map(Some);
        }
        let invalid = match delimiter {
            Primitive::Fi if open.is_none() => Some("unexpected \\fi"),
            Primitive::Else if open.is_none() => Some("unexpected \\else"),
            Primitive::Else if open.is_some_and(|c| c.in_else) => Some("duplicate \\else"),
            Primitive::Or if !open.is_some_and(|c| c.test == Primitive::Ifcase && !c.in_else) => {
                Some("unexpected \\or outside an active \\ifcase branch")
            }
            _ => None,
        };
        if let Some(message) = invalid {
            self.recover_extra_delimiter(delimiter, origin, message)?;
            return Ok(None);
        }
        if delimiter != Primitive::Fi {
            while self.pass_conditional_text(origin)?.0 != Primitive::Fi {}
        }
        self.pop_conditional(origin)?;
        Ok(None)
    }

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
            && boolean_test(primitive)
        {
            if self.command_trace >= super::TraceLevel::Expansion {
                self.trace_expansion(token, true)?;
            }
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
