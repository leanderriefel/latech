//! e-TeX's category-preserving tokens inserted before natural input EOF.
//!
//! The scanner asks for this hook before closing the exhausted physical file.
//! A source snapshot is marked before replay, so a hook which changes itself
//! or opens another input never repeats for the same file. A forced EOF suppresses
//! the hook even on the file's last physical line. The scanner must apply TeX's
//! global pending `\endinput` at the next physical-line read, since an intervening
//! input can consume it in a different file. Text streams
//! use their separate scanner and must not call this execution hook.
//!
//! `everyjob` is separately stored by the INITEX parameter owner at 45000.
//! Setting it during a job must not execute it: its eventual execution belongs
//! to format restoration, which is still unimplemented.
//!
//! Reference: https://tug.ctan.org/systems/doc/etex/etex_ref.html

use super::parameters::Command;
use super::{Key, MAX_INPUT_SNAPSHOTS, Meaning, Primitive, TexEngine};
use crate::{CompileError, Origin, Span};

// User token registers stop at 32767. The other private token indices are
// everyhbox=40030, everyvbox=40031, and everyjob=45000.
const EVERY_EOF_INDEX: u16 = 45001;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileEnd {
    Pending,
    Closed,
    SyntheticLine,
}

#[derive(Clone, Default)]
pub(super) struct State {
    files: Vec<FileEnd>,
    disabled: bool,
    forced_pending: bool,
}

impl TexEngine<'_> {
    /// Register in both the normal and unformatted execution profiles. Existing
    /// token-register assignment, aliases, \the, and undo implement its value.
    pub(super) fn register_end_of_file_parameter(&mut self) {
        let id = self.intern("everyeof");
        let primitive = Primitive::Parameter(Command::Tokens(EVERY_EOF_INDEX));
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(primitive));
        self.primitive_labels.push((primitive, id));
    }

    /// TeX's force_eof flag is global, rather than saved in file frames. The
    /// physical line already loaded continues, including nested \input calls.
    pub(super) fn request_end_input(&mut self) {
        self.end_of_file.forced_pending = true;
    }

    /// Called while preparing a physical line, before checking natural EOF.
    /// TeX opens an input with its first line already loaded. This lazy reader
    /// must likewise allow the first nonempty line before consuming force_eof.
    /// Numbered read streams never consume that flag or receive EOF hooks.
    pub(super) fn consume_forced_input_end(&mut self) -> bool {
        if !self.end_of_file.forced_pending
            || self.source_map.stream_sources.contains(&self.source_index)
            || (self.pseudo_input.is_none() && self.cursor == 0 && self.source_limit != 0)
        {
            return false;
        }
        self.end_of_file.forced_pending = false;
        self.mark_file_closed();
        true
    }

    /// Only the first EOF can run the hook. An \endinput inside the hook
    /// must preserve its empty line until the file frame is popped.
    fn mark_file_closed(&mut self) -> bool {
        if self.end_of_file.files.len() <= self.source_index {
            self.end_of_file
                .files
                .resize(self.source_index + 1, FileEnd::Pending);
        }
        let state = &mut self.end_of_file.files[self.source_index];
        if *state != FileEnd::Pending {
            return false;
        }
        *state = FileEnd::Closed;
        true
    }

    pub(super) fn synthetic_eof_line(&self) -> bool {
        self.end_of_file.files.get(self.physical_source_index()) == Some(&FileEnd::SyntheticLine)
    }

    /// The article frontend checks a raw unread tail after \end{document}.
    /// That terminal check must not execute EOF tokens after the job has ended.
    pub(super) fn disable_end_of_file_hooks(&mut self) {
        self.end_of_file.disabled = true;
    }

    /// Called only after scan_source returned None, while that source is still
    /// current. Returns true if replay was pushed; next_raw must continue its
    /// loop before popping a File frame or returning root EOF in that case.
    pub(super) fn replay_end_of_file_hook(&mut self) -> Result<bool, CompileError> {
        if self.end_of_file.disabled {
            return Ok(false);
        }
        let end = self.source_base + self.source_limit;
        let call = Origin {
            span: Span { start: end, end },
            expansion: None,
        };
        if self.source_index >= MAX_INPUT_SNAPSHOTS {
            return Err(self.source_map.error(
                call,
                "input snapshot count exceeded while inserting EOF tokens",
            ));
        }
        if !self.mark_file_closed() {
            return Ok(false);
        }
        let hook = self.tok_value(EVERY_EOF_INDEX);
        let Some(first) = hook.first() else {
            return Ok(false);
        };
        if self
            .raw_tokens
            .checked_add(hook.len())
            .is_none_or(|count| count > self.execution_token_budget())
        {
            return Err(self
                .source_map
                .error(call, "TeX token budget exceeded while inserting EOF tokens"));
        }
        let source = super::diagnostics::TokenListSource::Parameter(EVERY_EOF_INDEX);
        self.trace_token_list(source, &hook, call)?;
        let name = self.intern("everyeof");
        // WEB supplies an empty line for the hook. A final line separator
        // already advances physical byte checkpoints to that line.
        if self.pseudo_input.is_none()
            && !matches!(self.source.as_bytes().last(), Some(b'\r' | b'\n'))
        {
            self.end_of_file.files[self.source_index] = FileEnd::SyntheticLine;
        }
        self.input_nesting.note_eof_hook();
        let trace = self.record_expansion_trace(call, first.origin, name)?;
        // Definition spans stay physical; the invocation trace identifies the
        // file which ended. Copy only when a nonempty hook actually runs.
        let tokens = hook
            .iter()
            .copied()
            .map(|mut token| {
                token.origin.expansion = Some(trace);
                token
            })
            .collect();
        self.push_token_list(source, tokens, call)?;
        Ok(true)
    }
}

impl State {
    pub(super) fn write_checkpoint(&self, w: &mut super::format_io::Encoder) -> Result<(), String> {
        w.usize(self.files.len())?;
        for file in &self.files {
            w.u8(match file {
                FileEnd::Pending => 0,
                FileEnd::Closed => 1,
                FileEnd::SyntheticLine => 2,
            })?;
        }
        Ok(())
    }

    pub(super) fn read_checkpoint(
        &mut self,
        d: &mut super::format_io::Decoder<'_>,
    ) -> Result<(), String> {
        let count = d.count(d.source_map.sources.len(), 1)?;
        self.files = d.vector(count)?;
        for _ in 0..count {
            self.files.push(match d.u8()? {
                0 => FileEnd::Pending,
                1 => FileEnd::Closed,
                2 => FileEnd::SyntheticLine,
                _ => return d.fail("invalid file end state"),
            });
        }
        Ok(())
    }

    pub(super) fn checkpoint_ready(&self, main: usize) -> bool {
        !self.disabled
            && !self.forced_pending
            && self
                .files
                .get(main)
                .is_none_or(|state| *state == FileEnd::Pending)
    }
}
