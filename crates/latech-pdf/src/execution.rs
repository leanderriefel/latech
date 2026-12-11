//! Host-independent source execution. Providers supply inputs; callers own file
//! publication, visual font bindings and backend selection.
use crate::SourcePdfPages;
use crate::pdfmark::structure::AttachmentInputs;
use latech_core::{
    CatCode, CompileError, Origin, ParagraphStatistics, ProjectError, ShippedItem, SourceMap,
    TexEngine, TexFontSnapshot, TexOutputMode, TexTokenKind,
};
use std::collections::{BTreeMap, BTreeSet};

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
    pub needed: BTreeMap<u16, BTreeSet<char>>,
}

impl SourceExecution {
    /// Validate semantic display lists and retain the engine's exact used font
    /// instances. The engine's source map has already moved into this result.
    pub fn prepare_render_data(
        &mut self,
        engine: &TexEngine<'_>,
    ) -> Result<SourceRenderData, CompileError> {
        let mut needed = BTreeMap::<u16, BTreeSet<char>>::new();
        for page_index in 0..self.pages.pages().len() {
            let items = self
                .pages
                .display_list(page_index)
                .map_err(|error| self.map.error(error.origin, error.message))?;
            for item in items.iter() {
                if let ShippedItem::Glyph {
                    font,
                    character,
                    components,
                    ..
                } = item
                {
                    let chars = needed.entry(*font).or_default();
                    chars.insert(*character);
                    if let Some(parts) = components {
                        chars.extend(parts.iter().map(|part| part.character));
                    }
                }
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
                    format!("source PDF execution left unsupported document output: {description}"),
                ));
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            let mut pages = SourcePdfPages::new(engine.take_shipped_pages());
            pages.settings = crate::PdfSettings {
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
