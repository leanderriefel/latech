//! Executed input from this job's staged immediate text outputs.
//!
//! Each open captures an immutable source snapshot. Reopening an output may
//! replace the staged destination, but never changes bytes already executed or
//! retained by a macro. The normal input frame, tokenizer, EOF hooks, cycle
//! checks and source budgets remain responsible for executing the snapshot.
//! Input while a writer remains open is rejected: real TeX can expose only a
//! platform-dependent stdio-buffered prefix, which is not represented here.

use super::TexEngine;
use crate::{CompileError, InputSource, Origin};

impl TexEngine<'_> {
    pub(super) fn load_generated_input(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<InputSource>, CompileError> {
        if let Some(source) = self.staged_input_snapshot(name, origin)? {
            return Ok(Some(source));
        }
        // Match the native provider's extension rule. Output filenames without
        // an extension receive .tex; an explicit extension stays significant.
        if name
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|filename| !filename.contains('.'))
        {
            self.staged_input_snapshot(&format!("{name}.tex"), origin)
        } else {
            Ok(None)
        }
    }
}
