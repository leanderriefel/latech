//! Command diagnostics follow the expansion and execution scanners. Operand
//! reads belong to their consuming command, except after prefixes at level 3.
use super::{
    CatCode, Primitive, TexEngine, TexToken, TexTokenKind, conditionals, expansion, parameters,
    primitives,
};
use crate::{CompileError, Origin};

/// Keep only the dispatch level on the hot path. The count register retains
/// the exact integer, including out-of-range values and scoped assignments.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TraceLevel {
    Off,
    Execution,
    Expansion,
    Prefixes,
}

impl From<i64> for TraceLevel {
    fn from(value: i64) -> Self {
        match value {
            ..=0 => Self::Off,
            1 => Self::Execution,
            2 => Self::Expansion,
            _ => Self::Prefixes,
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn command_trace_opening(&mut self) -> String {
        let mode = self.semantic_mode();
        if self.last_trace_mode.replace(mode) == Some(mode) {
            String::from("{")
        } else {
            format!("{{{} mode: ", mode.name())
        }
    }

    pub(super) fn trace_executed_command(&mut self, token: TexToken) -> Result<(), CompileError> {
        // A frozen character replay is the result of an already traced \char.
        if self.raw_frozen && matches!(token.kind, TexTokenKind::Character(_, CatCode::Other)) {
            return Ok(());
        }
        // TeX's horizontal ligature loop handles following character commands
        // without returning to the main command dispatcher.
        if self.has_pending_box_word()
            && (matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::Letter | CatCode::Other)
            ) || self.character_code(token.kind).is_some()
                || self.primitive_meaning(token.kind)
                    == Some(Primitive::Extra(primitives::Command::Char)))
        {
            return Ok(());
        }
        let name = if self.raw_noexpand {
            format!("{}relax", self.escape_prefix())
        } else {
            self.token_meaning(token.kind)?
        };
        self.report_command(name, token.origin)
    }

    pub(super) fn trace_expansion(
        &mut self,
        token: TexToken,
        reversed: bool,
    ) -> Result<(), CompileError> {
        let Some(command) = self.primitive_meaning(token.kind) else {
            return Ok(());
        };
        let test = conditionals::conditional_type_code(command, reversed).is_some();
        if test || matches!(command, Primitive::Or | Primitive::Else | Primitive::Fi) {
            if self.count_value(parameters::TRACING_IFS) > 0 {
                return Ok(());
            }
        } else if !self.token_command_expandable(token.kind)
            || command == super::alignments::END_TEMPLATE
        {
            return Ok(());
        }
        // Expanded token lists copy the results of these primitives directly.
        if self.collecting_definition_tokens()
            && matches!(
                command,
                Primitive::The
                    | Primitive::Expansion(
                        expansion::Command::Unexpanded | expansion::Command::Detokenize
                    )
            )
        {
            return Ok(());
        }
        let mut name = self.token_meaning(token.kind)?;
        if reversed {
            name = format!("{}unless{name}", self.escape_prefix());
        }
        self.report_command(name, token.origin)
    }

    pub(super) fn report_command(
        &mut self,
        name: String,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let mut text = self.command_trace_opening();
        text.push_str(&name);
        text.push('}');
        self.report_traced_diagnostic(text, false, origin)
    }
}
