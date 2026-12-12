//! Native pdfTeX graphics whatsits carry operands through ordinary TeX lists.
use super::boxes::BoxNode;
use super::format_io::{Decoder, Encoder};
use super::token_lists::MAX_WHATSIT_TOKENS;
use super::{Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

pub(super) mod color;
mod literal;
pub use color::{PdfColor, PdfDeviceColor};
pub use literal::{PdfLiteral, PdfLiteralMode, PdfLiteralOp};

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
#[derive(Clone, Debug, PartialEq)]
pub enum PdfGraphicsOperation {
    Save,
    SetMatrix(PdfTransform),
    Restore,
    Color(PdfColor),
    Literal(PdfLiteral),
    InterwordSpace(bool),
    FakeSpace,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Save,
    SetMatrix,
    Restore,
    ColorStack,
    Literal,
    InterwordSpace(bool),
    FakeSpace,
}

impl Command {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Save => "pdfsave",
            Self::SetMatrix => "pdfsetmatrix",
            Self::Restore => "pdfrestore",
            Self::ColorStack => "pdfcolorstack",
            Self::Literal => "pdfliteral",
            Self::InterwordSpace(true) => "pdfinterwordspaceon",
            Self::InterwordSpace(false) => "pdfinterwordspaceoff",
            Self::FakeSpace => "pdffakespace",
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
#[derive(Clone, Debug)]
pub(crate) enum PdfGraphicsOperand {
    Scanning,
    Direct(Result<PdfGraphicsOperation, MatrixError>),
    Color(color::Node),
    ShipoutLiteral {
        mode: PdfLiteralMode,
        tokens: Rc<[TexToken]>,
    },
}

impl TexEngine<'_> {
    pub(super) fn register_pdf_graphics_primitives(&mut self) {
        for command in [
            Command::Save,
            Command::SetMatrix,
            Command::Restore,
            Command::ColorStack,
            Command::Literal,
            Command::InterwordSpace(true),
            Command::InterwordSpace(false),
            Command::FakeSpace,
        ] {
            let id = self.intern(command.name());
            let primitive = Primitive::PdfGraphics(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
        let id = self.intern("pdfcolorstackinit");
        let primitive = Primitive::Utility(super::utilities::Command::ColorStackInit);
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(primitive));
        self.primitive_labels.push((primitive, id));
    }

    pub(super) fn execute_pdf_graphics(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.check_pdf_output(command.name(), origin)?;
        let operation = match command {
            Command::Save => PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::Save)),
            Command::SetMatrix => PdfGraphicsOperand::Scanning,
            Command::Restore => PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::Restore)),
            Command::InterwordSpace(enabled) => {
                PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::InterwordSpace(enabled)))
            }
            Command::FakeSpace => PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::FakeSpace)),
            Command::Literal => return self.execute_literal(origin),
            Command::ColorStack => return self.execute_color_stack(origin),
        };
        self.append_pdf_graphics(operation, origin)?;
        if command == Command::SetMatrix {
            // Expansion such as \the\lastnodetype observes the linked whatsit.
            let tokens =
                self.scan_braced_whatsit_tokens(origin, "\\pdfsetmatrix", MAX_MATRIX_TOKENS)?;
            self.seal_pdf_graphics(origin, PdfGraphicsOperand::Direct(parse_matrix(&tokens)))?;
        }
        Ok(())
    }

    fn append_pdf_graphics(
        &mut self,
        operation: PdfGraphicsOperand,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let node = BoxNode::PdfGraphics { operation, origin };
        self.retain_special_trace(origin, origin)?;
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)?;
        } else {
            self.append_box_node(node, origin)?;
        }

        Ok(())
    }

    fn seal_pdf_graphics(
        &mut self,
        origin: Origin,
        operation: PdfGraphicsOperand,
    ) -> Result<(), CompileError> {
        let tail = if self.in_source_math() {
            self.source_math_box_tail_mut()
        } else {
            self.current_list_tail_mut()
        };
        match tail {
            Some(BoxNode::PdfGraphics {
                operation: saved,
                origin: at,
            }) if *at == origin && matches!(saved, PdfGraphicsOperand::Scanning) => {
                *saved = operation;
                Ok(())
            }
            _ => Err(self
                .source_map
                .error(origin, "PDF graphics operand changed its construction list")),
        }
    }
}

fn parse_matrix(tokens: &[TexToken]) -> Result<PdfGraphicsOperation, MatrixError> {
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

pub(crate) fn encode(writer: &mut Encoder, operation: &PdfGraphicsOperand) -> Result<(), String> {
    let direct = match operation {
        PdfGraphicsOperand::Scanning => {
            return Err("unfinished PDF graphics operand in saved box".into());
        }
        PdfGraphicsOperand::Color(node) => return node.encode(writer),
        PdfGraphicsOperand::ShipoutLiteral { mode, tokens } => {
            if tokens.len() > MAX_WHATSIT_TOKENS {
                return Err("saved PDF literal exceeds token limit".into());
            }
            writer.u8(7)?;
            mode.encode(writer)?;
            return writer.tokens(tokens);
        }
        PdfGraphicsOperand::Direct(direct) => direct,
    };
    match direct {
        Ok(PdfGraphicsOperation::Save) => writer.u8(0),
        Ok(PdfGraphicsOperation::SetMatrix(matrix)) => {
            writer.u8(1)?;
            for coefficient in matrix.coefficients() {
                writer.u64(coefficient.to_bits())?;
            }
            Ok(())
        }
        Ok(PdfGraphicsOperation::Restore) => writer.u8(2),
        Ok(PdfGraphicsOperation::Literal(literal)) => literal.encode(writer),
        Ok(PdfGraphicsOperation::InterwordSpace(true)) => writer.u8(8),
        Ok(PdfGraphicsOperation::InterwordSpace(false)) => writer.u8(9),
        Ok(PdfGraphicsOperation::FakeSpace) => writer.u8(10),
        Ok(PdfGraphicsOperation::Color(_)) => Err("unexpected resolved color in saved box".into()),
        Err(MatrixError::Syntax) => writer.u8(3),
        Err(MatrixError::Range) => writer.u8(4),
    }
}

pub(crate) fn decode(reader: &mut Decoder<'_>) -> Result<PdfGraphicsOperand, String> {
    Ok(PdfGraphicsOperand::Direct(match reader.u8()? {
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
        5 => return color::Node::decode(reader).map(PdfGraphicsOperand::Color),
        6 => Ok(PdfGraphicsOperation::Literal(PdfLiteral::decode(reader)?)),
        7 => {
            let mode = PdfLiteralMode::decode(reader)?;
            let tokens = reader.tokens()?;
            if tokens.len() > MAX_WHATSIT_TOKENS {
                return reader.fail("saved PDF literal exceeds token limit");
            }
            return Ok(PdfGraphicsOperand::ShipoutLiteral { mode, tokens });
        }
        8 => Ok(PdfGraphicsOperation::InterwordSpace(true)),
        9 => Ok(PdfGraphicsOperation::InterwordSpace(false)),
        10 => Ok(PdfGraphicsOperation::FakeSpace),
        _ => return reader.fail("invalid PDF graphics operation"),
    }))
}
