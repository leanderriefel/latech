use latech_core::{PdfDeviceColor, PdfGraphicsOperation};
use std::io::Write;

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];

pub(super) struct PdfGraphicsState {
    matrix: Matrix,
    saved: Vec<SavedGraphics>,
}

struct SavedGraphics {
    matrix: Matrix,
    point: [f64; 2],
}

impl PdfGraphicsState {
    pub(super) fn new() -> Self {
        Self {
            matrix: IDENTITY,
            saved: Vec::new(),
        }
    }

    pub(super) fn write(
        &mut self,
        operation: PdfGraphicsOperation,
        (x, y): (f64, f64),
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        match operation {
            PdfGraphicsOperation::Color(color) => {
                if let Some(fill) = color.fill {
                    write_color(content, fill, false);
                }
                if let Some(stroke) = color.stroke {
                    write_color(content, stroke, true);
                }
            }
            PdfGraphicsOperation::Save => {
                self.saved
                    .try_reserve(1)
                    .map_err(|_| "could not allocate PDF graphics state")?;
                self.saved.push(SavedGraphics {
                    matrix: self.matrix,
                    point: [x, y],
                });
                content.extend_from_slice(b"q\n");
            }
            PdfGraphicsOperation::SetMatrix(matrix) => {
                let [a, b, c, d] = matrix.coefficients();
                // Native paint uses absolute PDF coordinates. Conjugate the
                // linear transform so its TeX reference point stays fixed.
                let e = (1. - a) * x - c * y;
                let f = (1. - d) * y - b * x;
                self.concatenate([a, b, c, d, e, f], content)?;
            }
            PdfGraphicsOperation::Restore => {
                let saved = self.saved.pop().ok_or("unmatched PDF graphics restore")?;
                self.matrix = saved.matrix;
                content.extend_from_slice(b"Q\n");
                if saved.point != [x, y] {
                    // pdfTeX's position tracker stays at the restore point
                    // when Q returns the PDF origin to the save point.
                    let [save_x, save_y] = saved.point;
                    self.concatenate([1., 0., 0., 1., save_x - x, save_y - y], content)?;
                }
            }
        }
        Ok(())
    }

    fn concatenate(&mut self, operand: Matrix, content: &mut Vec<u8>) -> Result<(), String> {
        let combined = concatenate(self.matrix, operand);
        if !operand
            .iter()
            .chain(&combined)
            .all(|value| value.abs() <= f64::from(f32::MAX))
        {
            return Err("PDF graphics transformation exceeds the supported PDF real range".into());
        }
        let [a, b, c, d, e, f] = operand;
        put!(content, "{a} {b} {c} {d} {e} {f} cm\n");
        self.matrix = combined;
        Ok(())
    }
}

fn write_color(content: &mut Vec<u8>, color: PdfDeviceColor, stroke: bool) {
    match color {
        PdfDeviceColor::Gray(g) => put!(content, "{g} {}\n", if stroke { "G" } else { "g" }),
        PdfDeviceColor::Rgb([r, g, b]) => put!(
            content,
            "{r} {g} {b} {}\n",
            if stroke { "RG" } else { "rg" }
        ),
        PdfDeviceColor::Cmyk([c, m, y, k]) => put!(
            content,
            "{c} {m} {y} {k} {}\n",
            if stroke { "K" } else { "k" }
        ),
    }
}

fn concatenate(outer: Matrix, inner: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = outer;
    let [g, h, i, j, k, l] = inner;
    [
        a * g + c * h,
        b * g + d * h,
        a * i + c * j,
        b * i + d * j,
        a * k + c * l + e,
        b * k + d * l + f,
    ]
}
