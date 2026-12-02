use super::TexEngine;
use super::parameters::PDF_OUTPUT;
use crate::{CompileError, Origin};

/// Output explicitly selected by the source or its format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TexOutputMode {
    Dvi,
    Pdf,
}

pub(super) struct OutputLock {
    // An unset register reads as zero while retaining the legacy host choice.
    selected: Option<i64>,
    origin: Origin,
    pdf_header_written: bool,
}

impl TexEngine<'_> {
    /// Return the explicit output mode and the operation that fixed it.
    /// With no selection, the caller's configured renderer can handle legacy source.
    pub fn fixed_output_mode(&self) -> Option<(TexOutputMode, Origin)> {
        let lock = self.output_lock.as_ref()?;
        let mode = if lock.selected? > 0 {
            TexOutputMode::Pdf
        } else {
            TexOutputMode::Dvi
        };
        Some((mode, lock.origin))
    }

    pub(super) fn check_pdf_output(
        &self,
        command: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self
            .counts
            .get(&PDF_OUTPUT)
            .is_some_and(|value| *value <= 0)
        {
            return Err(self.source_map.error(
                origin,
                format!("\\{command} is unavailable in DVI mode (\\pdfoutput <= 0)"),
            ));
        }
        Ok(())
    }

    pub(super) fn start_pdf_output(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self
            .output_lock
            .as_ref()
            .is_some_and(|lock| lock.pdf_header_written)
        {
            return Ok(());
        }
        self.fix_output_mode(true, origin)
    }

    pub(super) fn fix_shipout_mode(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.fix_output_mode(self.count_value(PDF_OUTPUT) > 0, origin)
    }

    fn fix_output_mode(
        &mut self,
        writes_pdf_header: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let selected = self.counts.get(&PDF_OUTPUT).copied();
        if let Some(lock) = &mut self.output_lock {
            if lock.selected.unwrap_or_default() != selected.unwrap_or_default() {
                return Err(self.source_map.error(
                    origin,
                    "\\pdfoutput can only be changed before anything is written to the output",
                ));
            }
            lock.pdf_header_written |= writes_pdf_header;
        } else {
            self.output_lock = Some(OutputLock {
                selected,
                origin,
                pdf_header_written: writes_pdf_header,
            });
        }
        Ok(())
    }
}
