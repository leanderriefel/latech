//! Native pdfTeX graphics whatsits carry operands through ordinary TeX lists.
use super::boxes::BoxNode;
use super::format_io::{Decoder, Encoder};
use super::{Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};

const MAX_MATRIX_TOKENS: usize = 256;

/// The four linear coefficients of a PDF matrix, in PDF operand order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfTransform([f64; 4]);

impl PdfTransform {
    fn new(coefficients: [f64; 4]) -> Result<Self, MatrixError> {
        if coefficients
            .iter()
            .all(|value| value.abs() <= f64::from(f32::MAX))
        {
            Ok(Self(coefficients))
        } else {
            Err(MatrixError::Range)
        }
    }

    pub fn coefficients(self) -> [f64; 4] {
        self.0
    }
}

/// A positioned native PDF graphics-state operation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PdfGraphicsOperation {
    Save,
    SetMatrix(PdfTransform),
    Restore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Save,
    SetMatrix,
    Restore,
}

impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Save => "pdfsave",
            Self::SetMatrix => "pdfsetmatrix",
            Self::Restore => "pdfrestore",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum MatrixError {
    Syntax,
    Range,
}

impl MatrixError {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Syntax => "\\pdfsetmatrix requires four whitespace-separated PDF decimal numbers",
            Self::Range => "\\pdfsetmatrix coefficient exceeds the supported PDF real range",
        }
    }
}

// As in pdfTeX, scanning expands the operand now, but invalid numeric text
// only raises an error when this occurrence of the whatsit is shipped.
pub(crate) type PdfGraphicsOperand = Result<PdfGraphicsOperation, MatrixError>;

impl TexEngine<'_> {
    pub(super) fn register_pdf_graphics_primitives(&mut self) {
        for command in [Command::Save, Command::SetMatrix, Command::Restore] {
            let id = self.intern(command.name());
            let primitive = Primitive::PdfGraphics(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn execute_pdf_graphics(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.check_pdf_output(command.name(), origin)?;
        let operation = match command {
            Command::Save => Ok(PdfGraphicsOperation::Save),
            Command::SetMatrix => Err(MatrixError::Syntax),
            Command::Restore => Ok(PdfGraphicsOperation::Restore),
        };
        let node = BoxNode::PdfGraphics { operation, origin };
        self.retain_special_trace(origin, origin)?;
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)?;
        } else {
            self.append_box_node(node, origin)?;
        }

        if command == Command::SetMatrix {
            // Expansion such as \the\lastnodetype observes the linked whatsit.
            let tokens =
                self.scan_braced_whatsit_tokens(origin, "\\pdfsetmatrix", MAX_MATRIX_TOKENS)?;
            let tail = if self.in_source_math() {
                self.source_math_box_tail_mut()
            } else {
                self.current_list_tail_mut()
            };
            match tail {
                Some(BoxNode::PdfGraphics {
                    operation,
                    origin: saved,
                }) if *saved == origin && operation.is_err() => *operation = parse_matrix(&tokens),
                _ => {
                    return Err(self.source_map.error(
                        origin,
                        "\\pdfsetmatrix operand changed its construction list",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn parse_matrix(tokens: &[TexToken]) -> PdfGraphicsOperand {
    let mut text = [0; MAX_MATRIX_TOKENS];
    for (byte, token) in text.iter_mut().zip(tokens) {
        *byte = match token.kind {
            TexTokenKind::Character(ch, _) if ch.is_ascii() => ch as u8,
            TexTokenKind::Space => b' ',
            _ => return Err(MatrixError::Syntax),
        }
    }
    let text = std::str::from_utf8(&text[..tokens.len()]).expect("ASCII matrix text");
    let mut words = text.split_ascii_whitespace();
    let mut coefficients = [0.0; 4];
    for coefficient in &mut coefficients {
        let number = words.next().ok_or(MatrixError::Syntax)?;
        if !number
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.'))
        {
            return Err(MatrixError::Syntax);
        }
        *coefficient = number.parse().map_err(|_| MatrixError::Syntax)?;
    }
    if words.next().is_some() {
        return Err(MatrixError::Syntax);
    }
    PdfTransform::new(coefficients).map(PdfGraphicsOperation::SetMatrix)
}

pub(crate) fn encode(writer: &mut Encoder, operation: PdfGraphicsOperand) -> Result<(), String> {
    match operation {
        Ok(PdfGraphicsOperation::Save) => writer.u8(0),
        Ok(PdfGraphicsOperation::SetMatrix(matrix)) => {
            writer.u8(1)?;
            for coefficient in matrix.coefficients() {
                writer.u64(coefficient.to_bits())?;
            }
            Ok(())
        }
        Ok(PdfGraphicsOperation::Restore) => writer.u8(2),
        Err(MatrixError::Syntax) => writer.u8(3),
        Err(MatrixError::Range) => writer.u8(4),
    }
}

pub(crate) fn decode(reader: &mut Decoder<'_>) -> Result<PdfGraphicsOperand, String> {
    Ok(match reader.u8()? {
        0 => Ok(PdfGraphicsOperation::Save),
        1 => {
            let mut coefficients = [0.0; 4];
            for coefficient in &mut coefficients {
                *coefficient = f64::from_bits(reader.u64()?);
            }
            let Ok(matrix) = PdfTransform::new(coefficients) else {
                return reader.fail("invalid stored PDF transformation matrix");
            };
            Ok(PdfGraphicsOperation::SetMatrix(matrix))
        }
        2 => Ok(PdfGraphicsOperation::Restore),
        3 => Err(MatrixError::Syntax),
        4 => Err(MatrixError::Range),
        _ => return reader.fail("invalid PDF graphics operation"),
    })
}
