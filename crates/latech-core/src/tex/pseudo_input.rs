//! e-TeX's in-memory input produced by `\scantokens`.

use super::{MAX_INPUT_BYTES, MAX_PSEUDO_INPUTS, TexEngine, TexInputMode, outer, parameters};
use crate::{CompileError, InputSnapshot, Origin, SourceText, source::SCANTOKENS_SOURCE_PREFIX};

pub(super) struct Input {
    newline: Option<char>,
    pub(super) physical_source: usize,
    pub(super) line: usize,
    pub(super) line_start: usize,
    traced: bool,
}

impl Input {
    pub(super) fn line_bounds(
        &self,
        source: &SourceText,
        start: usize,
        limit: usize,
        mode: TexInputMode,
    ) -> (usize, usize) {
        let Some(newline) = self.newline else {
            return (limit, limit);
        };
        if mode == TexInputMode::ClassicBytes {
            source.as_bytes()[start..limit]
                .iter()
                .position(|&byte| char::from(byte) == newline)
                .map_or((limit, limit), |at| (start + at, start + at + 1))
        } else {
            source.as_utf8().expect("Unicode pseudo-file is UTF-8")[start..limit]
                .find(newline)
                .map_or((limit, limit), |at| {
                    (start + at, start + at + newline.len_utf8())
                })
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn expand_scantokens(&mut self, origin: Origin) -> Result<(), CompileError> {
        let bytes = self.scan_restricted(outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.scan_conversion_open(origin)?;
            engine.check_input_depth(origin)?;
            if engine.source_map.pseudo_sources.len() >= MAX_PSEUDO_INPUTS {
                return Err(engine.source_map.error(
                    origin,
                    format!("scantokens input snapshot count exceeded ({MAX_PSEUDO_INPUTS})"),
                ));
            }
            let limit = MAX_INPUT_BYTES.saturating_sub(engine.input_bytes);
            let classic = engine.input_mode == TexInputMode::ClassicBytes;
            let mut bytes = Vec::new();
            let mut spelling = String::new();
            // Inside the opening brace this is a raw scan. Only the resulting
            // pseudo-file can execute assignments or expand the body tokens.
            engine.scan_body(origin, |engine, token| {
                spelling.clear();
                engine.append_write_token(&mut spelling, token.kind, true, true);
                let byte_chars = classic && !spelling.is_ascii();
                let len = if byte_chars {
                    spelling.chars().count()
                } else {
                    spelling.len()
                };
                if len > limit.saturating_sub(bytes.len()) {
                    return Err(engine
                        .source_map
                        .error(token.origin, "scantokens input source byte budget exceeded"));
                }
                bytes.try_reserve(len).map_err(|_| {
                    engine
                        .source_map
                        .error(origin, "could not allocate scantokens input")
                })?;
                if byte_chars {
                    for ch in spelling.chars() {
                        bytes.push(u8::try_from(ch as u32).map_err(|_| {
                            engine.source_map.error(
                                token.origin,
                                "scantokens requires byte characters in classic input mode",
                            )
                        })?);
                    }
                } else {
                    bytes.extend_from_slice(spelling.as_bytes());
                }
                Ok(())
            })?;
            Ok(bytes)
        })?;
        let text = SourceText::from_bytes(bytes)
            .map_err(|message| self.source_map.error(origin, message))?;
        let traced = self.count_value(parameters::TRACING_SCAN_TOKENS) > 0;
        let input = Box::new(Input {
            newline: u8::try_from(self.integer_parameters[5])
                .ok()
                .map(char::from),
            physical_source: self.physical_source_index(),
            line: 0,
            line_start: 0,
            traced,
        });
        let path = format!(
            "{SCANTOKENS_SOURCE_PREFIX}{}",
            self.source_map.sources.len()
        );
        self.push_file_input(InputSnapshot { path, text }, Some(input), None, origin)?;
        if traced {
            self.queue_execution_diagnostic_trace("( ".into(), origin)?;
        }
        Ok(())
    }

    pub(super) fn trace_pseudo_input_end(&mut self) -> Result<(), CompileError> {
        if self.pseudo_input.as_ref().is_some_and(|input| input.traced) {
            let call = self.source_map.sources[self.source_index]
                .included_from
                .expect("pseudo-file has a scantokens call");
            self.queue_execution_diagnostic_trace(")".into(), call)?;
        }
        Ok(())
    }
}
