//! pdfTeX font-resource state. Character inclusions belong to the job and the
//! first use of a PDF font clears the obsolete `\pdfmovechars` warning value.

use super::parameters::PDF_MOVE_CHARS;
use super::{TexEngine, TexOutputMode};
use crate::{CompileError, Origin};
use std::collections::{BTreeMap, BTreeSet};

impl TexEngine<'_> {
    /// Take the job-local glyph inclusions marked by `\pdfincludechars`.
    /// Each entry carries the font size captured with its marked characters.
    pub fn take_pdf_included_chars(&mut self) -> BTreeMap<u16, (i64, BTreeSet<char>)> {
        std::mem::take(&mut self.images.pdf_font_inclusions)
    }

    pub(super) fn execute_pdf_include_chars(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.check_pdf_output("pdfincludechars", origin)?;
        let id = self.read_font_identity(origin)?;
        if id == 0 {
            return Err(self
                .source_map
                .error(origin, r"\pdfincludechars: invalid font identifier"));
        }
        self.mark_pdf_font_used(Some(id), origin)?;
        let bytes = self.pdf_text(origin, r"\pdfincludechars")?;
        let mut chars = BTreeSet::new();
        for byte in bytes {
            let character = char::from(byte);
            if self.source_font_has_character(id, character) {
                chars.insert(character);
            }
        }
        if !chars.is_empty() {
            let size = self.font_snapshot(id).map_or(0, |font| font.size_sp);
            self.images
                .pdf_font_inclusions
                .entry(id)
                .or_insert((size, BTreeSet::new()))
                .1
                .extend(chars);
        }
        Ok(())
    }

    /// Record the first PDF use of a font or of the fallback space face. If
    /// `\pdfmovechars` is positive, emit pdfTeX's one-shot warning and clear
    /// the current value without another group save entry.
    pub(super) fn mark_pdf_font_used(
        &mut self,
        font: Option<u16>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _))) {
            return Ok(());
        }
        let first = match font {
            Some(id) => self.images.pdf_used_fonts.insert(id),
            None => {
                let first = !self.images.pdf_used_space_font;
                self.images.pdf_used_space_font = true;
                first
            }
        };
        if first && self.count_value(PDF_MOVE_CHARS) > 0 {
            self.queue_execution_warning(origin, r"Primitive \pdfmovechars is obsolete.".into())?;
            self.counts.insert(PDF_MOVE_CHARS, 0);
        }
        Ok(())
    }
}
