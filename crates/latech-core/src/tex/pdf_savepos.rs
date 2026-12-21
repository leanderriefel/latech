//! pdfTeX saved positions. The whatsit travels through ordinary TeX lists and
//! records coordinates only when its page or form is assembled.
use super::boxes::BoxNode;
use super::dimensions::DEFAULT_PDF_ORIGIN_SP;
use super::{TexEngine, TexOutputMode};
use crate::{CompileError, Origin};

/// pdfTeX's DVI shipout origin offset, one inch in scaled points.
const DVI_ORIGIN_SP: i64 = 4_736_286;
/// Native fallback A4 paper height when a legacy page has no pdfTeX dimensions.
const A4_PAGE_HEIGHT_SP: i64 = 55_380_990;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    SavePos,
}

impl Command {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::SavePos => "pdfsavepos",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct State {
    last: [i64; 2],
}

impl State {
    pub(super) const fn position(self) -> [i64; 2] {
        self.last
    }

    pub(super) fn record(&mut self, position: [i64; 2]) {
        self.last = position;
    }
}

/// Shipped page frame inputs captured before list traversal.
pub(super) struct PageFrame {
    pub height: i64,
    pub depth: i64,
    pub hoffset: i64,
    pub voffset: i64,
    pub pdf_origins: [Option<i64>; 2],
    pub page_dimensions: Option<[i64; 2]>,
    pub origin: Origin,
}

/// Coordinate frame of one shipped page or PDF form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Surface {
    x_offset: i64,
    y_offset: i64,
    height: i64,
}

impl Surface {
    pub(super) fn form(height: i64, depth: i64, origin: Origin) -> Result<Self, CompileError> {
        let height = height
            .checked_add(depth)
            .ok_or_else(|| surface_error(origin))?;
        Ok(Self {
            x_offset: 0,
            y_offset: 0,
            height,
        })
    }

    pub(super) fn position(self, [x, y]: [i64; 2]) -> Option<[i64; 2]> {
        let x = self.x_offset.checked_add(x)?;
        let y = self.height.checked_sub(self.y_offset)?.checked_sub(y)?;
        Some([x, y])
    }
}

fn surface_error(origin: Origin) -> CompileError {
    CompileError {
        span: origin.span,
        message: "PDF saved position overflow".into(),
        notes: Vec::new(),
    }
}

impl TexEngine<'_> {
    pub(super) fn execute_pdf_savepos(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::SavePos => {
                let node = BoxNode::PdfSavePos { origin };
                if self.in_source_math() {
                    self.append_source_math_passthrough(node, origin)
                } else {
                    self.append_box_node(node, origin)
                }
            }
        }
    }

    /// Resolve the absolute media frame captured by this shipout. A zero
    /// paper axis follows pdfTeX's extent plus twice the effective offset.
    pub(super) fn pdf_save_surface(&self, frame: PageFrame) -> Result<Surface, CompileError> {
        let PageFrame {
            height,
            depth,
            hoffset,
            voffset,
            pdf_origins,
            page_dimensions,
            origin,
        } = frame;
        let dvi = matches!(self.fixed_output_mode(), Some((TexOutputMode::Dvi, _)));
        let overflow = || surface_error(origin);
        let (x_offset, y_offset) = if dvi {
            (
                DVI_ORIGIN_SP.checked_add(hoffset).ok_or_else(overflow)?,
                DVI_ORIGIN_SP.checked_add(voffset).ok_or_else(overflow)?,
            )
        } else {
            (
                pdf_origins[0]
                    .unwrap_or(DEFAULT_PDF_ORIGIN_SP)
                    .checked_add(hoffset)
                    .ok_or_else(overflow)?,
                pdf_origins[1]
                    .unwrap_or(DEFAULT_PDF_ORIGIN_SP)
                    .checked_add(voffset)
                    .ok_or_else(overflow)?,
            )
        };
        let extent = height.checked_add(depth).ok_or_else(overflow)?;
        let automatic_height = || {
            extent
                .checked_add(y_offset.checked_mul(2).ok_or_else(overflow)?)
                .ok_or_else(overflow)
        };
        let page_height = match page_dimensions {
            Some([_, height]) if height != 0 => height,
            Some(_) => automatic_height()?,
            None if dvi => automatic_height()?,
            None => A4_PAGE_HEIGHT_SP,
        };
        Ok(Surface {
            x_offset,
            y_offset,
            height: page_height,
        })
    }

    pub(super) fn record_pdf_savepos(
        &mut self,
        surface: Surface,
        point: [i64; 2],
        origin: Origin,
    ) -> Result<(), CompileError> {
        let position = surface
            .position(point)
            .ok_or_else(|| surface_error(origin))?;
        self.pdf_save_pos.record(position);
        Ok(())
    }
}
