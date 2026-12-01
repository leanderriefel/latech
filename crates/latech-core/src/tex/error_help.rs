//! Scoped TeX error-help tokens. Help is printed literally, never executed.

use super::{Key, Meaning, Primitive, TexEngine, parameters};
use crate::{CompileError, Origin, TraceNote};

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
        if let Some((origin, text)) = self.error_help(false) {
            self.attach_error_help_note(error, origin, format!("TeX error help: {text}"));
        }
    }

    pub(super) fn error_help(&self, raw: bool) -> Option<(Origin, String)> {
        let tokens = self.tok_value(ERROR_HELP);
        let origin = tokens.first()?.origin;
        let mut text = String::new();
        for token in tokens.iter() {
            let printed = if raw {
                self.converted_write_token(token.kind, true, true)
            } else {
                self.converted_token(token.kind, true, true)
            };
            if text.len() + printed.len() > MAX_HELP_BYTES {
                text.push_str("... (help truncated)");
                break;
            }
            text.push_str(&printed);
        }
        Some((origin, text))
    }

    pub(super) fn attach_error_help_note(
        &self,
        error: &mut CompileError,
        origin: Origin,
        message: String,
    ) {
        let help = self.source_map.error(origin, message);
        error.notes.push(TraceNote {
            span: help.span,
            message: help.message,
        });
        error.notes.extend(help.notes);
    }
}
