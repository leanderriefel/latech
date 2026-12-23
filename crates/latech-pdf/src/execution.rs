//! Host-independent source execution. Providers supply inputs; callers own file
//! publication, visual font bindings and backend selection.
use crate::SourcePdfPages;
use crate::pdfmark::structure::AttachmentInputs;
use crate::source_objects::SourceObjects;
use latech_core::{
    CatCode, CompileError, GeneratedFile, Origin, ParagraphStatistics, ProjectError, ShippedForm,
    ShippedItem, SourceImage, SourceMap, TexEngine, TexFontSnapshot, TexOutputMode, TexTokenKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Compare consecutive TeX journals without keeping past engines, page
/// lists or source maps alive. Hosts decide how their file names compare.
pub struct SourcePasses {
    previous: Vec<GeneratedFile>,
    limit: usize,
}

impl SourcePasses {
    pub const MAX: usize = 16;

    pub fn new(limit: Option<usize>) -> Result<Self, &'static str> {
        let limit = limit.unwrap_or(6);
        if !(2..=Self::MAX).contains(&limit) {
            return Err("pass count must be an integer from 2 through 16");
        }
        Ok(Self {
            previous: Vec::new(),
            limit,
        })
    }

    /// Union this pass's writes with files carried from earlier passes. A
    /// rewrite replaces its carried entry with the latest bytes and origin;
    /// files not rewritten remain present, as they persist on disk in TeX.
    pub fn effective(
        &self,
        files: &[GeneratedFile],
        same_path: impl Fn(&str, &str) -> bool,
    ) -> Vec<GeneratedFile> {
        let mut effective = self.previous.clone();
        for file in files {
            if let Some(existing) = effective
                .iter_mut()
                .find(|old| same_path(&old.path, &file.path))
            {
                *existing = file.clone();
            } else {
                effective.push(file.clone());
            }
        }
        effective
    }

    /// Origins and file creation order can change as references resolve.
    /// Only the effective set of file paths and their exact contents affect reruns.
    pub fn stable(
        &self,
        number: usize,
        files: &[GeneratedFile],
        same_path: impl Fn(&str, &str) -> bool,
    ) -> Result<bool, String> {
        let changed = |file: &GeneratedFile, others: &[GeneratedFile]| {
            !others
                .iter()
                .any(|other| same_path(&file.path, &other.path) && file.text == other.text)
        };
        let difference = files
            .iter()
            .find(|f| changed(f, &self.previous))
            .or_else(|| {
                (self.previous.len() != files.len())
                    .then(|| self.previous.iter().find(|f| changed(f, files)))
                    .flatten()
            });
        let Some(file) = difference else {
            return Ok(true);
        };
        if number >= self.limit {
            return Err(format!(
                "auxiliary files did not stabilize after {number} passes (changed {})",
                file.path
            ));
        }
        Ok(false)
    }

    pub fn retain(&mut self, files: Vec<GeneratedFile>) {
        self.previous = files;
    }
}

/// A completed TeX source job with immutable semantic pages and exact provenance.
/// No font programs are loaded and no generated files or PDF are published.
pub struct SourceExecution {
    pub pages: SourcePdfPages,
    pub output_mode: Option<(TexOutputMode, Origin)>,
    pub map: SourceMap,
    pub diagnostics: usize,
    pub paragraphs: ParagraphStatistics,
}

/// The glyph/font identities needed by a source PDF renderer. Diagnostic-only
/// callers can omit this display-list traversal entirely.
pub struct SourceRenderData {
    pub fonts: BTreeMap<u16, TexFontSnapshot>,
    /// Painted slot and expansion. Virtual packets advance by expanded local widths.
    pub needed: BTreeMap<u16, BTreeSet<(char, i16)>>,
}

impl SourceExecution {
    /// Serialize a completed source job using the same engine that shipped its pages.
    /// Classic DVI references TFM fonts by name and requires no font programs.
    pub fn render_dvi(&self, engine: &TexEngine<'_>) -> Result<Vec<u8>, CompileError> {
        if let Some((TexOutputMode::Pdf, origin)) = self.output_mode {
            return Err(self.map.error(
                origin,
                "positive \\pdfoutput requires the native PDF backend",
            ));
        }
        let pages = self.pages.pages();
        if pages.is_empty() {
            return Err(self.map.error(
                self.map.main_origin(),
                "source execution produced no shipped pages",
            ));
        }
        if let Some(origin) = self.pages.settings.objects.first_object_origin() {
            return Err(self
                .map
                .error(origin, "classic DVI cannot encode PDF objects"));
        }
        if let Some(entries) = self.pages.settings.pages_attr.as_ref() {
            return Err(self.map.error(
                entries.origin().unwrap_or_else(|| self.map.main_origin()),
                "classic DVI cannot encode PDF page attributes or resources",
            ));
        }
        for page in pages {
            if let Some(entries) = page.pdf_attributes.as_ref().or(page.pdf_resources.as_ref()) {
                return Err(self.map.error(
                    entries.origin().unwrap_or(page.origin),
                    "classic DVI cannot encode PDF page attributes or resources",
                ));
            }
        }
        for (_, graphic) in engine.shipped_pdf_graphics() {
            if let SourceImage::Form(form) = graphic {
                return Err(self
                    .map
                    .error(form.origin, "classic DVI cannot encode shipped PDF forms"));
            }
        }
        latech_core::serialize_dvi(pages, |id| engine.font_snapshot(id))
            .map_err(|error| self.map.error(error.origin, error.message))
    }

    /// Validate semantic display lists and retain the engine's exact used font
    /// instances. The engine's source map has already moved into this result.
    pub fn prepare_render_data(
        &mut self,
        engine: &TexEngine<'_>,
    ) -> Result<SourceRenderData, CompileError> {
        fn collect(
            items: &[ShippedItem],
            needed: &mut BTreeMap<u16, BTreeSet<(char, i16)>>,
            seen: &mut BTreeSet<*const ShippedForm>,
            recent: &mut [Option<(u16, i16)>; 256],
        ) {
            for item in items {
                if let ShippedItem::Glyph {
                    font,
                    character,
                    expansion,
                    components,
                    ..
                } = item
                {
                    // Text repeats the same few glyphs. The latest font and
                    // expansion of each slot are already in the set.
                    if components.is_none()
                        && let Some(recent) = recent.get_mut(*character as usize)
                        && recent.replace((*font, *expansion)) == Some((*font, *expansion))
                    {
                        continue;
                    }
                    let chars = needed.entry(*font).or_default();
                    chars.insert((*character, *expansion));
                    if let Some(parts) = components {
                        // Components only supply logical text. No expanded packet is needed.
                        chars.extend(parts.iter().map(|part| (part.character, 0)));
                    }
                } else if let ShippedItem::Image {
                    image: SourceImage::Form(form),
                    ..
                } = item
                    && seen.insert(Rc::as_ptr(form))
                {
                    collect(form.items(), needed, seen, recent);
                }
            }
        }
        let mut needed = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut recent = [None; 256];
        for page_index in 0..self.pages.pages().len() {
            let items = self
                .pages
                .display_list(page_index)
                .map_err(|error| self.map.error(error.origin, error.message))?;
            collect(&items, &mut needed, &mut seen, &mut recent);
        }
        for image in self.pages.settings.objects.graphics.values() {
            if let SourceImage::Form(form) = image
                && seen.insert(Rc::as_ptr(form))
            {
                collect(form.items(), &mut needed, &mut seen, &mut recent);
            }
        }
        for (&id, (_, chars)) in &self.pages.settings.objects.included_chars {
            if chars.is_empty() {
                continue;
            }
            let entry = needed.entry(id).or_default();
            for &character in chars {
                entry.insert((character, 0));
            }
        }
        let mut fonts = BTreeMap::new();
        for &id in needed.keys() {
            let font = engine.font_snapshot(id).ok_or_else(|| {
                self.map.error(
                    self.map.main_origin(),
                    format!("shipout references unknown font ID {id}"),
                )
            })?;
            fonts.insert(id, font);
        }
        // Virtual font packets can reuse any ID outside the set of shipped fonts.
        self.pages
            .settings
            .objects
            .font_attributes
            .retain(|id, _| fonts.contains_key(id));
        self.pages.attachment_inputs = AttachmentInputs::new(engine.checksummed_file_inputs());
        Ok(SourceRenderData { fonts, needed })
    }
}

/// Execute through the end of a prepared source-typesetting job. Unsupported
/// residual document tokens remain errors, rather than successful raw scanning.
/// This consumes the engine's source map on both success and failure.
pub fn execute_source(engine: &mut TexEngine<'_>) -> Result<SourceExecution, ProjectError> {
    let result = (|| {
        while let Some(token) = engine.next()? {
            let allowed = matches!(
                token.kind,
                TexTokenKind::Space
                    | TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
            ) || engine.is_paragraph_end_primitive(token.kind);
            if !allowed {
                let description = match token.kind {
                    TexTokenKind::Control(id) => format!("control sequence \\{}", engine.name(id)),
                    kind => format!("{kind:?}"),
                };
                return Err(engine.source_map().error(
                    token.origin,
                    format!("source execution left unsupported document output: {description}"),
                ));
            }
        }
        let pages_attr = engine.parse_pdf_pages_attr()?;
        let catalog = engine.take_pdf_catalog();
        let objects = SourceObjects::take(engine, catalog.as_deref(), pages_attr.as_ref())?;
        Ok((objects, catalog, pages_attr))
    })();
    match result {
        Ok((objects, catalog, pages_attr)) => {
            let mut pages = SourcePdfPages::new(engine.take_shipped_pages());
            pages.settings = crate::PdfSettings {
                catalog,
                pages_attr,
                info: engine.take_pdf_info(),
                trailer_id: engine.pdf_trailer_id(),
                suppress_ptex_info: engine.pdf_suppress_ptex_info(),
                outlines: engine.take_pdf_outlines(),
                objects,
                no_builtin_to_unicode: engine.take_pdf_no_builtin_to_unicode(),
                to_unicode: match (engine.pdf_gen_to_unicode(), engine.pdf_glyph_to_unicode()) {
                    (None, map) if map.is_empty() => crate::paint::ToUnicode::Automatic,
                    (Some(n), map) if n > 0 && !map.is_empty() => {
                        crate::paint::ToUnicode::Mappings(map)
                    }
                    _ => crate::paint::ToUnicode::Disabled,
                },
                pk_resolution: engine.fixed_pdf_pk_resolution(),
                version: engine.fixed_pdf_version(),
                object_compression: engine.fixed_pdf_object_compression(),
                final_compression: engine.pdf_stream_compression(),
            };
            Ok(SourceExecution {
                pages,
                output_mode: engine.fixed_output_mode(),
                diagnostics: engine.diagnostic_count(),
                paragraphs: engine.paragraph_statistics(),
                map: engine.take_source_map(),
            })
        }
        Err(error) => Err(ProjectError {
            error,
            source_map: Box::new(engine.take_source_map()),
        }),
    }
}
