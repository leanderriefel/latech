use super::TexEngine;
use super::parameters::{PDF_MINOR_VERSION, PDF_OUTPUT};
use crate::{CompileError, Origin, PdfVersion};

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
    pdf_header: Option<PdfHeader>,
}

#[derive(Clone, Copy)]
struct PdfHeader {
    // An unassigned register leaves the legacy writer's version selection in force.
    version: Option<PdfVersion>,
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

    /// Return the exact version selected when the job started writing PDF output.
    pub fn fixed_pdf_version(&self) -> Option<PdfVersion> {
        self.output_lock.as_ref()?.pdf_header?.version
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
        self.fix_output_mode(true, origin)
    }

    pub(super) fn fix_shipout_mode(&mut self, origin: Origin) -> Result<(), CompileError> {
        let writes_pdf_header = self.counts.get(&PDF_OUTPUT).is_none_or(|value| *value > 0);
        self.fix_output_mode(writes_pdf_header, origin)
    }

    pub(super) fn finish_pdf_output(&self, origin: Origin) -> Result<(), CompileError> {
        if !self.shipped_pages().is_empty()
            && let Some(header) = self.output_lock.as_ref().and_then(|lock| lock.pdf_header)
        {
            self.check_pdf_version(header, origin)?;
        }
        Ok(())
    }

    fn fix_output_mode(
        &mut self,
        writes_pdf_header: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let selected = self.counts.get(&PDF_OUTPUT).copied();
        if let Some(lock) = &self.output_lock
            && lock.selected.unwrap_or_default() != selected.unwrap_or_default()
        {
            return Err(self.source_map.error(
                origin,
                "\\pdfoutput can only be changed before anything is written to the output",
            ));
        }
        let previous_header = self.output_lock.as_ref().and_then(|lock| lock.pdf_header);
        let pdf_header = if !writes_pdf_header {
            previous_header
        } else if let Some(header) = previous_header {
            self.check_pdf_version(header, origin)?;
            Some(header)
        } else {
            let version = if let Some(&minor) = self.counts.get(&PDF_MINOR_VERSION) {
                let version = PdfVersion::from_pdf1_minor(minor)
                    .filter(|version| *version >= PdfVersion::V1_4)
                    .ok_or_else(|| self.source_map.error(
                        origin,
                        format!("unsupported \\pdfminorversion {minor}. Native output supports PDF 1.4 through 1.7"),
                    ))?;
                Some(version)
            } else {
                None
            };
            Some(PdfHeader { version })
        };
        self.output_lock
            .get_or_insert(OutputLock {
                selected,
                origin,
                pdf_header: None,
            })
            .pdf_header = pdf_header;
        Ok(())
    }

    fn check_pdf_version(&self, header: PdfHeader, origin: Origin) -> Result<(), CompileError> {
        let unchanged = match header.version {
            Some(version) => {
                PdfVersion::from_pdf1_minor(self.count_value(PDF_MINOR_VERSION)) == Some(version)
            }
            None => !self.counts.contains_key(&PDF_MINOR_VERSION),
        };
        if !unchanged {
            return Err(self.source_map.error(
                origin,
                "PDF version cannot be changed after data is written to the PDF file",
            ));
        }
        Ok(())
    }
}
