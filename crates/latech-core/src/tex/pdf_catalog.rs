use super::{TexEngine, parameters::PDF_OUTPUT, token_lists::MAX_WHATSIT_TOKENS};
use crate::pdf_catalog::{OpenAction, PdfCatalog, StartView};
use crate::{CompileError, Origin, PdfInfo};

impl TexEngine<'_> {
    /// Catalog entries belong to this job and can arrive after the last shipout.
    pub fn take_pdf_catalog(&mut self) -> Option<Box<PdfCatalog>> {
        self.pdf_catalog.take()
    }

    pub fn take_pdf_info(&mut self) -> Option<Box<PdfInfo>> {
        self.pdf_info.take()
    }

    pub(super) fn execute_pdf_map_file(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.check_pdf_output("pdfmapfile", origin)?;
        let text = self.pdf_text(origin, r"\pdfmapfile")?;
        // The native PDF backend already indexes pdftex.map. Additional
        // explicit maps use the documented --dvips-map host option.
        if text != b"pdftex.map" {
            let name = String::from_utf8_lossy(&text);
            let name: String = name.chars().take(80).collect();
            return Err(self.source_map.error(
                origin,
                format!(r"\pdfmapfile{{{name}}} is unsupported; supply --dvips-map for additional map files"),
            ));
        }
        Ok(())
    }

    pub(super) fn execute_pdf_trailer_id(&mut self, origin: Origin) -> Result<(), CompileError> {
        let text = self.pdf_text(origin, r"\pdftrailerid")?;
        if self
            .counts
            .get(&PDF_OUTPUT)
            .is_some_and(|value| *value <= 0)
        {
            return self.queue_execution_warning(
                origin,
                r"\pdftrailerid not allowed in DVI mode (\pdfoutput <= 0), ignoring it".into(),
            );
        }
        let current_len = self.pdf_trailer_seed.as_ref().map_or(0, Vec::len);
        let new_len = current_len
            .checked_add(text.len())
            .filter(|&len| len <= super::pdf_output::MAX_PDF_TRAILER_SEED_BYTES)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, r"\pdftrailerid seed exceeds the 1 MiB limit")
            })?;
        let mut seed = self.pdf_trailer_seed.take().unwrap_or_default();
        if seed.try_reserve_exact(new_len - seed.len()).is_err() {
            self.pdf_trailer_seed = Some(seed);
            return Err(self
                .source_map
                .error(origin, r"\pdftrailerid could not allocate seed storage"));
        }
        seed.extend_from_slice(&text);
        self.pdf_trailer_seed = Some(seed);
        Ok(())
    }

    pub(super) fn execute_pdf_info(&mut self, origin: Origin) -> Result<(), CompileError> {
        let text = self.pdf_text(origin, r"\pdfinfo")?;
        if self
            .counts
            .get(&PDF_OUTPUT)
            .is_some_and(|value| *value <= 0)
        {
            return self.queue_execution_warning(
                origin,
                r"\pdfinfo not allowed in DVI mode (\pdfoutput <= 0), ignoring it".into(),
            );
        }
        self.pdf_info
            .get_or_insert_with(Default::default)
            .append(&text, &mut self.pdf_input_budget)
            .map_err(|detail| {
                self.source_map
                    .error(origin, format!(r"\pdfinfo: {detail}"))
            })
    }

    pub(super) fn execute_pdf_catalog(&mut self, origin: Origin) -> Result<(), CompileError> {
        let dvi = self
            .counts
            .get(&PDF_OUTPUT)
            .is_some_and(|value| *value <= 0);
        let text = self.pdf_text(origin, r"\pdfcatalog")?;
        let action = if self.measurement_keyword("openaction", origin)? {
            if self
                .pdf_catalog
                .as_ref()
                .is_some_and(|catalog| catalog.open_action.is_some())
            {
                return Err(self
                    .source_map
                    .error(origin, r"duplicate \pdfcatalog openaction"));
            }
            Some(self.scan_open_action(origin)?)
        } else {
            None
        };
        if dvi {
            return self.queue_execution_warning(
                origin,
                r"\pdfcatalog not allowed in DVI mode (\pdfoutput <= 0), ignoring it".into(),
            );
        }
        if action.is_some() {
            // pdfTeX writes an action object immediately, unlike catalog attributes.
            self.start_pdf_output(origin)?;
        }
        let catalog = self.pdf_catalog.get_or_insert_with(Default::default);
        catalog
            .append(&text, origin, &mut self.pdf_input_budget)
            .map_err(|detail| {
                self.source_map
                    .error(origin, format!(r"\pdfcatalog: {detail}"))
            })?;
        if let Some(action) = action
            && catalog.open_action.replace(action).is_some()
        {
            return Err(self
                .source_map
                .error(origin, r"duplicate \pdfcatalog openaction"));
        }
        if catalog.open_action.is_some() && catalog.open_action_origin.is_none() {
            catalog.open_action_origin = Some(origin);
        }
        if let Some(metadata) = catalog.metadata {
            self.retain_special_trace(metadata.origin, origin)?;
        }
        Ok(())
    }

    pub(super) fn pdf_text(
        &mut self,
        origin: Origin,
        argument: &str,
    ) -> Result<Vec<u8>, CompileError> {
        let tokens = self.scan_braced_whatsit_tokens(origin, argument, MAX_WHATSIT_TOKENS)?;
        self.whatsit_bytes(&tokens, origin)
    }

    fn scan_open_action(&mut self, origin: Origin) -> Result<OpenAction, CompileError> {
        if self.measurement_keyword("goto", origin)? {
            if self.measurement_keyword("page", origin)? {
                let page = self.read_integer(origin)?;
                let index = usize::try_from(page)
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            r"\pdfcatalog openaction requires a positive page number",
                        )
                    })?;
                let text = self.pdf_text(origin, "PDF opening view")?;
                let view =
                    StartView::parse(&text, &mut self.pdf_input_budget).map_err(|detail| {
                        self.source_map
                            .error(origin, format!(r"\pdfcatalog openaction: {detail}"))
                    })?;
                return Ok(OpenAction::Page { index, view });
            }
            if self.measurement_keyword("name", origin)? {
                let text = self.pdf_text(origin, "PDF opening destination name")?;
                return crate::pdf_input::destination_name(&text, &mut self.pdf_input_budget)
                    .map(OpenAction::Named)
                    .map_err(|detail| {
                        self.source_map
                            .error(origin, format!(r"\pdfcatalog openaction: {detail}"))
                    });
            }
            if self.measurement_keyword("num", origin)? {
                let number = self.scan_pdf_destination_number(origin, i32::MAX as u32)?;
                if self.counts.get(&PDF_OUTPUT).is_none_or(|value| *value > 0) {
                    self.page
                        .pdf_links
                        .reference_numeric(number, origin)
                        .map_err(|detail| self.source_map.error(origin, detail))?;
                }
                return Ok(OpenAction::Numeric(number));
            }
        }
        Err(self.source_map.error(
            origin,
            r"unsupported \pdfcatalog openaction, expected goto page, goto name or goto num",
        ))
    }
}
