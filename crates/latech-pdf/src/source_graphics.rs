use crate::source_objects::{Dictionaries, NumberedObjects};
use latech_core::pdf_objects::{LiteralResource, validate_inline_oc_dictionary_version};
use latech_core::{PdfDeviceColor, PdfGraphicsOperation, PdfLiteralMode, PdfLiteralOp, PdfVersion};
use std::fmt;
use std::io::Write;

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];

pub(super) struct PdfGraphicsState<'a> {
    objects: &'a NumberedObjects<'a>,
    entries: &'a Dictionaries<'a>,
    matrix: Matrix,
    saved: Vec<SavedGraphics>,
    // Native paint uses absolute coordinates. pdfTeX literals retain the
    // last position even while native rules temporarily use the page origin.
    position: [f64; 2],
    origin: [f64; 2],
    path: Path,
    required_version: Option<PdfVersion>,
}

#[derive(Default, PartialEq)]
enum Path {
    #[default]
    Empty,
    Open,
    Clip,
}

struct SavedGraphics {
    matrix: Matrix,
    origin: [f64; 2],
    point: [f64; 2],
}

impl<'a> PdfGraphicsState<'a> {
    pub(super) fn new(objects: &'a NumberedObjects<'a>, entries: &'a Dictionaries<'a>) -> Self {
        Self {
            objects,
            entries,
            matrix: IDENTITY,
            saved: Vec::new(),
            position: [0.; 2],
            origin: [0.; 2],
            path: Path::Empty,
            required_version: None,
        }
    }

    fn move_origin(&mut self, to: [f64; 2], content: &mut Vec<u8>) -> Result<(), String> {
        if self.origin != to {
            self.check_path_end()?;
            let [x, y] = self.origin;
            self.concatenate([1., 0., 0., 1., to[0] - x, to[1] - y], content)?;
            self.origin = to;
        }
        Ok(())
    }

    pub(super) fn check_path_end(&self) -> Result<(), &'static str> {
        if self.path != Path::Empty {
            return Err("unfinished path in \\pdfliteral");
        }
        Ok(())
    }

    pub(super) fn native_paint(&mut self, text: bool, content: &mut Vec<u8>) -> Result<(), String> {
        self.check_path_end()?;
        if text {
            self.position = [0.; 2];
        }
        self.move_origin([0.; 2], content)
    }

    fn save(&mut self, point: [f64; 2]) -> Result<(), &'static str> {
        self.saved
            .try_reserve(1)
            .map_err(|_| "could not allocate PDF graphics state")?;
        self.saved.push(SavedGraphics {
            matrix: self.matrix,
            origin: self.origin,
            point,
        });
        Ok(())
    }

    fn require_version(&mut self, version: Option<PdfVersion>) {
        if let Some(version) = version {
            self.required_version = Some(
                self.required_version
                    .map_or(version, |current| current.max(version)),
            );
        }
    }

    pub(super) fn required_version(&self) -> Option<PdfVersion> {
        self.required_version
    }

    fn literal_op(&mut self, op: PdfLiteralOp<'_>) -> Result<(), String> {
        use PdfLiteralOp::*;
        match op {
            Paint => self.path = Path::Empty,
            Move if self.path != Path::Clip => self.path = Path::Open,
            Draw if self.path == Path::Open => {}
            Clip if self.path == Path::Open => self.path = Path::Clip,
            Move | Draw | Clip => return Err("invalid path in \\pdfliteral".into()),
            _ if self.path != Path::Empty => {
                return Err("unfinished path in \\pdfliteral".into());
            }
            Save => self.save(self.origin)?,
            Restore => {
                // Q restores the PDF matrix. pdfTeX's logical origin still
                // tracks the position at which it emitted the literal.
                let saved = self.saved.pop().ok_or("unmatched Q in \\pdfliteral")?;
                self.matrix = saved.matrix;
            }
            Matrix(operand) => self.update_matrix(operand)?,
            Resource(resource) => {
                let version = self.objects.check_literal(self.entries, resource)?;
                self.require_version(version);
            }
            BeginMarkedContentProperty(name) => {
                let version = self
                    .objects
                    .check_literal(self.entries, LiteralResource::Properties(name))?;
                self.require_version(version);
            }
            BeginMarkedContentOcDictionary(dictionary) => {
                let version = validate_inline_oc_dictionary_version(dictionary.as_bytes())?;
                self.require_version(version);
            }
            State | BeginMarkedContent(_) | EndMarkedContent => {}
        }
        Ok(())
    }

    pub(super) fn origin(&self) -> [f64; 2] {
        self.origin
    }

    pub(super) fn write(
        &mut self,
        operation: &PdfGraphicsOperation,
        (x, y): (f64, f64),
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        if !matches!(operation, PdfGraphicsOperation::Literal(_)) {
            self.check_path_end()?;
            if !matches!(operation, PdfGraphicsOperation::Color(_)) {
                self.position = [x, y];
            }
        }
        match operation {
            PdfGraphicsOperation::InterwordSpace(_) | PdfGraphicsOperation::FakeSpace => {
                return Err("PDF text operation reached the graphics writer".into());
            }
            PdfGraphicsOperation::Literal(literal) => {
                if literal.mode() == PdfLiteralMode::Positioned {
                    self.position = [x, y];
                }
                // Page and direct both preserve the current origin. The
                // native writer already closed its text object before entry.
                self.move_origin(self.position, content)?;
                literal.visit(|op| self.literal_op(op))?;
                content.extend_from_slice(literal.text().as_bytes());
                content.push(b'\n');
            }
            PdfGraphicsOperation::Color(color) => {
                for name in color.graphics_states() {
                    let version = self
                        .objects
                        .check_literal(self.entries, LiteralResource::ExtGState(name))?;
                    self.require_version(version);
                    content.push(b'/');
                    content.extend_from_slice(name);
                    content.extend_from_slice(b" gs\n");
                }
                if let Some(fill) = color.fill {
                    write_color(content, fill, false);
                }
                if let Some(stroke) = color.stroke {
                    write_color(content, stroke, true);
                }
            }
            PdfGraphicsOperation::Save => {
                self.save([x, y])?;
                content.extend_from_slice(b"q\n");
            }
            PdfGraphicsOperation::SetMatrix(matrix) => {
                let [a, b, c, d] = matrix.coefficients();
                // Folding the pivot into the linear transform loses precision
                // when PDF readers compose nested rotations and scales.
                self.move_origin([x, y], content)?;
                self.concatenate([a, b, c, d, 0., 0.], content)?;
            }
            PdfGraphicsOperation::Restore => {
                let saved = self.saved.pop().ok_or("unmatched PDF graphics restore")?;
                self.matrix = saved.matrix;
                self.origin = saved.origin;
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

    fn update_matrix(&mut self, operand: Matrix) -> Result<(), &'static str> {
        let combined = concatenate(self.matrix, operand);
        if !operand
            .iter()
            .chain(&combined)
            .all(|value| value.abs() <= f64::from(f32::MAX))
        {
            return Err("PDF graphics transformation exceeds the supported PDF real range");
        }
        self.matrix = combined;
        Ok(())
    }

    fn concatenate(&mut self, operand: Matrix, content: &mut Vec<u8>) -> Result<(), String> {
        self.update_matrix(operand)?;
        let [a, b, c, d, e, f] = operand.map(Decimal);
        put!(content, "{a} {b} {c} {d} {e} {f} cm\n");
        Ok(())
    }
}

// At these magnitudes neighboring four-place decimals are farther apart
// than one ulp. A round trip therefore identifies the shortest spelling
// once trailing zeros are removed, even after subtracting a matrix origin.
pub(super) struct Decimal<T>(pub(super) T);

impl fmt::Display for Decimal<f64> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0.abs();
        let units = (value * 10_000. + 0.5) as u32;
        if value == f64::from(units) / 10_000. {
            write_decimal(out, units, self.0.is_sign_negative())
        } else {
            self.0.fmt(out)
        }
    }
}

impl fmt::Display for Decimal<f32> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0.abs();
        let units = (value * 10_000. + 0.5) as u32;
        if value <= 1. && value == units as f32 / 10_000. {
            write_decimal(out, units, self.0.is_sign_negative())
        } else {
            self.0.fmt(out)
        }
    }
}

fn write_decimal(out: &mut fmt::Formatter<'_>, units: u32, negative: bool) -> fmt::Result {
    let mut buffer = *b"00000000.0000";
    let mut end = 8;
    let mut fraction = units % 10_000;
    if fraction != 0 {
        for i in (9..13).rev() {
            buffer[i] = b'0' + (fraction % 10) as u8;
            fraction /= 10;
        }
        end = 13;
        while buffer[end - 1] == b'0' {
            end -= 1;
        }
    }
    let mut start = 8;
    let mut integer = units / 10_000;
    loop {
        start -= 1;
        buffer[start] = b'0' + (integer % 10) as u8;
        integer /= 10;
        if integer == 0 {
            break;
        }
    }
    if negative {
        start -= 1;
        buffer[start] = b'-';
    }
    out.write_str(std::str::from_utf8(&buffer[start..end]).expect("ASCII decimal"))
}

fn write_color(content: &mut Vec<u8>, color: PdfDeviceColor, stroke: bool) {
    match color {
        PdfDeviceColor::Gray(g) => put!(
            content,
            "{} {}\n",
            Decimal(g),
            if stroke { "G" } else { "g" }
        ),
        PdfDeviceColor::Rgb(rgb) => {
            let [r, g, b] = rgb.map(Decimal);
            put!(
                content,
                "{r} {g} {b} {}\n",
                if stroke { "RG" } else { "rg" }
            )
        }
        PdfDeviceColor::Cmyk(cmyk) => {
            let [c, m, y, k] = cmyk.map(Decimal);
            put!(
                content,
                "{c} {m} {y} {k} {}\n",
                if stroke { "K" } else { "k" }
            )
        }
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

#[cfg(test)]
mod tests {
    use super::Decimal;

    #[test]
    fn decimal_operands_match_rust_including_adjacent_values_and_signed_zero() {
        for units in 0..=10_000 {
            let channel = units as f32 / 10_000.;
            for value in [channel, -channel, channel.next_up(), channel.next_down()] {
                assert_eq!(Decimal(value).to_string(), value.to_string());
            }
        }
        let mut units = u32::MAX;
        for _ in 0..10_000 {
            let coordinate = f64::from(units) / 10_000.;
            for value in [
                coordinate,
                -coordinate,
                coordinate.next_up(),
                coordinate.next_down(),
            ] {
                assert_eq!(Decimal(value).to_string(), value.to_string());
            }
            units = units.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        }
        for value in [0., -0., 0.3 - 0.1, 0.00001, 1e6, f64::from(f32::MAX)] {
            assert_eq!(Decimal(value).to_string(), value.to_string());
        }
    }
}
