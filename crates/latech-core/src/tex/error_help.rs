//! Scoped TeX error-help tokens. Help is printed literally, never executed.

use super::{Key, Meaning, Primitive, TexEngine, parameters};
use crate::{CompileError, TraceNote};

const ERROR_HELP: u16 = 45002;
const MAX_HELP_BYTES: usize = 16_384;

impl TexEngine<'_> {
    pub(super) fn register_error_help_parameter(&mut self) {
        let id = self.intern("errhelp");
        let primitive = Primitive::Parameter(parameters::Command::Tokens(ERROR_HELP));
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(primitive));
        self.primitive_labels.push((primitive, id));
    }

    pub(super) fn attach_error_help(&self, error: &mut CompileError) {
        let tokens = self.tok_value(ERROR_HELP);
        let Some(first) = tokens.first() else {
            return;
        };
        let mut text = String::new();
        for token in tokens.iter() {
            let printed = self.converted_token(token.kind, true, true);
            if text.len() + printed.len() > MAX_HELP_BYTES {
                text.push_str("... (help truncated)");
                break;
            }
            text.push_str(&printed);
        }
        let help = self
            .source_map
            .error(first.origin, format!("TeX error help: {text}"));
        error.notes.push(TraceNote {
            span: help.span,
            message: help.message,
        });
        error.notes.extend(help.notes);
    }
}
