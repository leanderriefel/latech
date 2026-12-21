//! TeX's scanner-status restrictions for outer macro meanings.
//!
//! Restriction belongs to the live raw-token scanner, rather than expansion:
//! even an unexpanded argument or skipped branch must reject an outer call.
//! Inspection and dont_expand operands explicitly suspend that restriction.

use super::{Key, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin, TraceNote};

#[derive(Clone, Copy)]
pub(super) enum ScannerStatus {
    Defining,
    DefiningMacro { owner: Key, preview_start: usize },
    Matching,
    MacroArgument(Key, ArgumentState),
    Skipping(super::streams::InputLineCheckpoint),
    Absorbing,
    Storing { interrupted: bool },
    Aligning,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ArgumentState {
    Scanning,
    ForcedNonLong,
    Forbidden,
    Interrupted,
}

#[derive(Clone, Copy)]
pub(super) enum Interruption {
    Outer(TexToken),
    FileEnd(Origin),
}

impl Interruption {
    pub(super) fn origin(self) -> Origin {
        match self {
            Self::Outer(token) => token.origin,
            Self::FileEnd(origin) => origin,
        }
    }
}

impl ScannerStatus {
    fn description(self) -> &'static str {
        match self {
            Self::Defining | Self::DefiningMacro { .. } => "a macro definition",
            Self::Matching | Self::MacroArgument(..) => "macro arguments",
            Self::Skipping(_) => "skipped conditional text",
            Self::Absorbing | Self::Storing { .. } => "a balanced token list",
            Self::Aligning => "an alignment preamble",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScannerContext {
    status: ScannerStatus,
    origin: Origin,
}

impl TexEngine<'_> {
    pub(super) fn scan_restricted<T>(
        &mut self,
        status: ScannerStatus,
        origin: Origin,
        scan: impl FnOnce(&mut Self) -> Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        let previous = self
            .scanner_context
            .replace(ScannerContext { status, origin });
        let result = scan(self);
        self.scanner_context = previous;
        result
    }

    pub(super) fn scan_normal<T>(
        &mut self,
        scan: impl FnOnce(&mut Self) -> Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        let previous = self.scanner_context.take();
        let result = scan(self);
        self.scanner_context = previous;
        result
    }

    /// The replacement part of def/edef remains a defining scan. Other
    /// balanced operands establish their own absorbing context before calling
    /// the shared list readers, including nested unexpanded conversions.
    pub(super) fn scan_balanced<T>(
        &mut self,
        origin: Origin,
        scan: impl FnOnce(&mut Self) -> Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        if self.scanner_context.is_some_and(|context| {
            matches!(
                context.status,
                ScannerStatus::Defining | ScannerStatus::DefiningMacro { .. }
            )
        }) {
            scan(self)
        } else {
            self.scan_restricted(ScannerStatus::Absorbing, origin, scan)
        }
    }

    /// string, meaning, ifx, ifdefined and noexpand deliberately accept outer
    /// meanings as operands, including inside an expanded definition.
    pub(super) fn next_raw_normal(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        let previous = self.scanner_context.take();
        let result = self.next_raw();
        self.scanner_context = previous;
        result
    }

    pub(super) fn take_text_interruption(&mut self) -> bool {
        if let Some(ScannerContext {
            status: ScannerStatus::Storing { interrupted },
            ..
        }) = &mut self.scanner_context
        {
            return std::mem::take(interrupted);
        }
        false
    }

    pub(super) fn take_forbidden_argument(&mut self) -> Option<Key> {
        let ScannerStatus::MacroArgument(key, state @ ArgumentState::Forbidden) =
            &mut self.scanner_context.as_mut()?.status
        else {
            return None;
        };
        *state = ArgumentState::Interrupted;
        Some(*key)
    }

    pub(super) fn argument_state(&self) -> ArgumentState {
        match self.scanner_context.map(|context| context.status) {
            Some(ScannerStatus::MacroArgument(_, state)) => state,
            _ => ArgumentState::Scanning,
        }
    }

    pub(super) fn force_nonlong_macro_call(&mut self) -> Option<Key> {
        let ScannerStatus::MacroArgument(key, state) = &mut self.scanner_context.as_mut()?.status
        else {
            return None;
        };
        *state = ArgumentState::ForcedNonLong;
        Some(*key)
    }

    pub(super) fn scanning_preamble(&self) -> bool {
        matches!(
            self.scanner_context,
            Some(ScannerContext {
                status: ScannerStatus::Aligning,
                ..
            })
        )
    }

    pub(super) fn is_recovery_control(&self, kind: TexTokenKind, name: &str) -> bool {
        self.raw_frozen && matches!(kind, TexTokenKind::Control(id) if self.name(id) == name)
    }

    #[inline]
    pub(super) fn recording_definition_preview(&self) -> bool {
        matches!(
            self.scanner_context,
            Some(ScannerContext {
                status: ScannerStatus::DefiningMacro { preview_start, .. },
                ..
            }) if self.definition_preview.len() - preview_start
                < super::diagnostics::RUNAWAY_PREVIEW_TOKENS
        )
    }

    pub(super) fn record_definition_token(&mut self, token: super::expansion::DisplayToken) {
        if let Some(ScannerContext {
            status: ScannerStatus::DefiningMacro { preview_start, .. },
            ..
        }) = self.scanner_context
            && self.definition_preview.len() - preview_start
                < super::diagnostics::RUNAWAY_PREVIEW_TOKENS
        {
            self.definition_preview.push(token);
        }
    }

    pub(super) fn is_outer_command(&self, token: TexToken) -> bool {
        let key = match token.kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(character) => Key::Active(character),
            _ => return false,
        };
        self.bindings.is_outer(key)
    }

    #[inline(always)]
    pub(super) fn check_outer_validity(
        &mut self,
        token: &mut TexToken,
    ) -> Result<(), Box<CompileError>> {
        let Some(context) = &self.scanner_context else {
            return Ok(());
        };
        // The dont_expand marker changes an outer call into temporary relax.
        // Its saved token identity still denotes the original outer macro.
        // Frozen copied lists likewise enter scan_toks without get_next.
        if self.raw_noexpand || self.raw_frozen || !self.is_outer_command(*token) {
            return Ok(());
        }
        token.kind = self.handle_forbidden_outer(*token, *context)?;
        Ok(())
    }

    #[cold]
    fn handle_forbidden_outer(
        &mut self,
        token: TexToken,
        context: ScannerContext,
    ) -> Result<TexTokenKind, Box<CompileError>> {
        // Skipped conditionals report the canonical Incomplete diagnostic in
        // both strict and recovering jobs. Recovery inserts the missing \fi.
        if let ScannerStatus::Skipping(start) = context.status {
            self.recover_incomplete_conditional(Interruption::Outer(token), start)?;
            return Ok(TexTokenKind::Space);
        }
        if self.runtime.active_error_recovery().is_some() {
            match context.status {
                ScannerStatus::Aligning => {
                    self.interrupt_alignment_preamble(token)?;
                    return Ok(TexTokenKind::Space);
                }
                ScannerStatus::DefiningMacro {
                    owner,
                    preview_start,
                } => {
                    self.recover_interrupted_definition(
                        owner,
                        Interruption::Outer(token),
                        preview_start,
                    )?;
                    return Ok(TexTokenKind::Space);
                }
                ScannerStatus::MacroArgument(key, _) => {
                    self.scanner_context = Some(ScannerContext {
                        status: ScannerStatus::MacroArgument(key, ArgumentState::Forbidden),
                        ..context
                    });
                    return Ok(token.kind);
                }
                _ => {}
            }
        }
        // The register scanner owns the partially collected list shown by
        // runaway(). Let it back up the outer token and finish one group.
        if matches!(context.status, ScannerStatus::Storing { .. })
            && self.runtime.active_error_recovery().is_some()
        {
            self.scanner_context = Some(ScannerContext {
                status: ScannerStatus::Storing { interrupted: true },
                ..context
            });
            return Ok(token.kind);
        }
        let context_name = context.status.description();
        let mut error = self.source_map.error(
            token.origin,
            format!(
                "forbidden outer control sequence {} while scanning {context_name}",
                self.converted_token(token.kind, false, false),
            ),
        );
        error.notes.push(TraceNote {
            span: context.origin.span,
            message: format!("scanning {context_name} started here"),
        });
        Err(error.into())
    }

    /// After everyeof, recovery tokens belong to the resumed parent input.
    /// Keep the interrupted file's end as the diagnostic's source location.
    pub(super) fn check_scanner_file_end(
        &mut self,
        closed_end: Option<usize>,
    ) -> Result<(), CompileError> {
        let Some(context) = self.scanner_context else {
            return Ok(());
        };
        let end = closed_end.unwrap_or(self.source_base + self.source_limit);
        let origin = Origin {
            span: crate::Span { start: end, end },
            expansion: None,
        };
        // A file ending inside skipped conditional text reports Incomplete in
        // both strict and recovering jobs. Recovery inserts \fi and resumes
        // the parent input or finishes the main job.
        if let ScannerStatus::Skipping(start) = context.status {
            return self.recover_incomplete_conditional(Interruption::FileEnd(origin), start);
        }
        if closed_end.is_some() && self.runtime.active_error_recovery().is_some() {
            let interruption = Interruption::FileEnd(origin);
            if let ScannerStatus::DefiningMacro {
                owner,
                preview_start,
            } = context.status
            {
                return self.recover_interrupted_definition(owner, interruption, preview_start);
            }
        }
        let context_name = context.status.description();
        let mut error = self
            .source_map
            .error(origin, format!("file ended while scanning {context_name}"));
        error.notes.push(TraceNote {
            span: context.origin.span,
            message: format!("scanning {context_name} started here"),
        });
        Err(error)
    }
}
