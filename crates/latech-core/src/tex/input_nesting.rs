//! e-TeX's group and conditional warnings across physical and pseudo inputs.

use super::diagnostics::MAX_DIAGNOSTIC_BYTES;
use super::parameters::TRACING_NESTING;
use super::streams::InputLineCheckpoint;
use super::{Group, InputFrame, InputLine, TexEngine, pseudo_input};
use crate::{CompileError, Origin};
use std::fmt::Write;

#[derive(Default)]
pub(super) struct State {
    files: Vec<FileScope>,
}

// Keep the inherited prefix of each stack. An input may close an inherited
// scope and open another at exactly the same depth.
struct FileScope {
    groups: usize,
    conditionals: usize,
    last_line: Option<InputLine>,
    start: usize,
    hook: bool,
}

pub(super) struct EofContext {
    pub(super) line: Option<InputLine>,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) number: i64,
}

impl State {
    pub(super) fn note_line(&mut self, line: InputLine, pseudo: Option<&pseudo_input::Input>) {
        if let Some(file) = self.files.last_mut() {
            file.last_line = Some(line);
            file.start = pseudo.map_or(0, |input| input.line_start);
        }
    }

    pub(super) fn note_eof_hook(&mut self) {
        if let Some(file) = self.files.last_mut() {
            file.hook = true;
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn begin_input_scope(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.input_nesting.files.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate file nesting state")
        })?;
        self.input_nesting.files.push(FileScope {
            groups: self.groups.len(),
            conditionals: self.conditionals.len(),
            last_line: None,
            start: 0,
            hook: false,
        });
        Ok(())
    }

    pub(super) fn check_group_input(
        &mut self,
        group: &Group,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let Some(file) = self.input_nesting.files.last_mut() else {
            return Ok(());
        };
        if file.groups <= self.groups.len() {
            return Ok(());
        }
        file.groups = self.groups.len();
        let tracing = self.count_value(TRACING_NESTING);
        if tracing > 0 {
            let level = self.groups.len() + 1;
            let line = self.line_at_checkpoint(group.start);
            let name = group.entry.name();
            let text = format!(
                "Warning: end of {name} group (level {level}) entered at line {line} of a different file"
            );
            self.report_nesting(text, tracing, origin, None)?;
        }
        Ok(())
    }

    pub(super) fn pop_conditional(&mut self, origin: Origin) -> Result<(), CompileError> {
        let test = self.conditionals.pop().expect("active conditional");
        let Some(file) = self.input_nesting.files.last_mut() else {
            return Ok(());
        };
        if file.conditionals <= self.conditionals.len() {
            return Ok(());
        }
        file.conditionals = self.conditionals.len();
        let tracing = self.count_value(TRACING_NESTING);
        if tracing > 0 {
            let name = self.conditional_label(&test, origin)?;
            let line = self.line_at_checkpoint(test.start);
            let text = format!("Warning: end of {name} entered on line {line} of a different file");
            self.report_nesting(text, tracing, origin, None)?;
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    pub(super) fn finish_input_scope(&mut self) -> Result<(), CompileError> {
        let file = self.input_nesting.files.pop().expect("file input scope");
        if let Some(parent) = self.input_nesting.files.last_mut() {
            parent.groups = parent.groups.min(file.groups);
            parent.conditionals = parent.conditionals.min(file.conditionals);
        }
        let groups = &self.groups[file.groups..];
        let tests = &self.conditionals[file.conditionals..];
        if groups.is_empty() && tests.is_empty() {
            return Ok(());
        }
        let tracing = self.count_value(TRACING_NESTING);
        if tracing <= 0 {
            return Ok(());
        }
        let origin = self.source_map.sources[self.source_index]
            .included_from
            .expect("nested input origin");
        let too_large = || {
            self.source_map
                .error(origin, "TeX file nesting diagnostic exceeds 1 MiB")
        };
        if groups.len() + tests.len() > MAX_DIAGNOSTIC_BYTES / 32 {
            return Err(too_large());
        }
        let mut text = String::new();
        let lines = self.stack_lines(groups.iter().map(|group| group.start));
        for (index, (group, line)) in groups.iter().zip(lines).enumerate().rev() {
            let level = file.groups + index + 1;
            let name = group.entry.name();
            writeln!(text, "Warning: end of file when {name} group (level {level}) entered at line {line} is incomplete").unwrap();
            if text.len() > MAX_DIAGNOSTIC_BYTES {
                return Err(too_large());
            }
        }
        let lines = self.stack_lines(tests.iter().map(|test| test.start));
        for (test, line) in tests.iter().zip(lines).rev() {
            let name = self.conditional_label(test, origin)?;
            write!(text, "Warning: end of file when {name}").unwrap();
            if test.in_else {
                write!(text, "{}else", self.escape_prefix()).unwrap();
            }
            writeln!(text, " entered on line {line} is incomplete").unwrap();
            if text.len() > MAX_DIAGNOSTIC_BYTES {
                return Err(too_large());
            }
        }
        text.pop();
        self.report_nesting(text, tracing, origin, Some(file))
    }

    fn report_nesting(
        &mut self,
        mut text: String,
        tracing: i64,
        origin: Origin,
        file: Option<FileScope>,
    ) -> Result<(), CompileError> {
        if tracing > 1 {
            text.push('\n');
            // The warning ends its own line. A leading macro body starts
            // another unconditionally, even for its last token.
            let frame = self.diagnostic_frame.as_ref().or(self.frames.last());
            if self.streams.read_context.is_none()
                && self.lookahead.is_none()
                && self.diagnostic_backup.is_none()
                && matches!(
                    frame,
                    Some(InputFrame::Body { .. } | InputFrame::BodyMany { .. })
                )
            {
                text.push('\n');
            }
            let eof = file.map(|file| {
                // WEB increments the line before reading EOF. An everyeof
                // token list inserts one more, empty, line in its place.
                let line = file.last_line.filter(|_| !file.hook);
                let number = match (self.pseudo_input.as_deref(), file.last_line) {
                    (Some(input), _) => input.line as i64,
                    (_, Some(last)) => {
                        self.line_at_checkpoint(InputLineCheckpoint::Physical {
                            source: self.source_index,
                            end: last.raw_end,
                        }) + 1
                            + i64::from(file.hook)
                    }
                    _ => 2 + i64::from(file.hook),
                };
                EofContext {
                    line,
                    start: if file.hook { self.cursor } else { file.start },
                    end: line.map_or(self.cursor, |last| last.end),
                    number,
                }
            });
            self.append_context_at(&mut text, origin, eof)?;
        }
        self.report_traced_diagnostic(text, true, origin)
    }
}
