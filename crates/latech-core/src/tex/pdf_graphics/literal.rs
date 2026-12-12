//! A literal contains drawing operators, never arbitrary PDF object syntax.
use super::{Decoder, Encoder, PdfGraphicsOperand, PdfGraphicsOperation, TexEngine, TexTokenKind};
use crate::pdf_objects::LiteralResource;
use crate::tex::token_lists::MAX_WHATSIT_TOKENS;
use crate::{CompileError, Origin};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfLiteralMode {
    Positioned,
    Direct,
    Page,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PdfLiteral {
    mode: PdfLiteralMode,
    text: Rc<str>,
}

/// State changes a PDF painter must account for before emitting the literal.
#[derive(Clone, Copy, Debug)]
pub enum PdfLiteralOp<'a> {
    Resource(LiteralResource<'a>),
    Save,
    Restore,
    Matrix([f64; 6]),
    State,
    Move,
    Draw,
    Clip,
    Paint,
}

impl TexEngine<'_> {
    pub(super) fn execute_literal(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.append_pdf_graphics(PdfGraphicsOperand::Scanning, origin)?;
        let mode = if self.measurement_keyword("direct", origin)? {
            PdfLiteralMode::Direct
        } else if self.measurement_keyword("page", origin)? {
            PdfLiteralMode::Page
        } else {
            PdfLiteralMode::Positioned
        };
        let tokens = self.scan_braced_whatsit_tokens(origin, "\\pdfliteral", MAX_WHATSIT_TOKENS)?;
        let mut text = String::new();
        text.try_reserve(tokens.len()).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate PDF literal")
        })?;
        for token in tokens {
            text.push(match token.kind {
                TexTokenKind::Character(ch, _) if ch.is_ascii() => ch,
                TexTokenKind::Space => ' ',
                _ => {
                    return Err(self
                        .source_map
                        .error(token.origin, "unsupported \\pdfliteral token"));
                }
            });
        }
        let literal = PdfLiteral {
            mode,
            text: text.into(),
        };
        self.seal_pdf_graphics(
            origin,
            PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::Literal(literal))),
        )
    }
}

impl PdfLiteral {
    pub fn mode(&self) -> PdfLiteralMode {
        self.mode
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn encode(&self, writer: &mut Encoder) -> Result<(), String> {
        writer.u8(6)?;
        writer.u8(match self.mode {
            PdfLiteralMode::Positioned => 0,
            PdfLiteralMode::Direct => 1,
            PdfLiteralMode::Page => 2,
        })?;
        writer.string(&self.text)
    }

    pub(super) fn decode(reader: &mut Decoder<'_>) -> Result<Self, String> {
        let mode = match reader.u8()? {
            0 => PdfLiteralMode::Positioned,
            1 => PdfLiteralMode::Direct,
            2 => PdfLiteralMode::Page,
            _ => return reader.fail("invalid saved PDF literal mode"),
        };
        let bytes = reader.bytes(MAX_WHATSIT_TOKENS)?;
        if !bytes.is_ascii() {
            return reader.fail("non-ASCII saved PDF literal");
        }
        reader.claim(bytes.len() + 2 * size_of::<usize>())?;
        Ok(Self {
            mode,
            text: std::str::from_utf8(bytes).expect("ASCII literal").into(),
        })
    }

    /// Check the complete grammar, including arities, before writing any bytes.
    pub fn visit(
        &self,
        mut apply: impl FnMut(PdfLiteralOp<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        const INVALID: &str = "unsupported or malformed \\pdfliteral drawing operator";
        let mut input = self.text.trim_ascii_start();
        let mut operands = [0.; 6];
        let mut count = 0;
        let mut dash = false;
        while !input.is_empty() {
            if count == 0 && !dash && input.starts_with('/') {
                let resource = named_operator(&mut input)?;
                apply(PdfLiteralOp::Resource(resource))?;
                continue;
            }
            if count == 0
                && !dash
                && let Some(array) = input.strip_prefix('[')
            {
                let (lengths, tail) = array.split_once(']').ok_or(INVALID)?;
                let mut nonzero = false;
                for (i, length) in lengths.split_ascii_whitespace().enumerate() {
                    let value = number(length)?;
                    if value < 0. || i >= 256 {
                        return Err("invalid or excessive \\pdfliteral dash array");
                    }
                    nonzero |= value > 0.;
                }
                if !nonzero && !lengths.trim_ascii().is_empty() {
                    return Err("all-zero \\pdfliteral dash array");
                }
                dash = true;
                input = tail.trim_ascii_start();
                continue;
            }
            let end = input
                .find(|ch: char| ch.is_ascii_whitespace() || ch == '[')
                .unwrap_or(input.len());
            let word = &input[..end];
            input = input[end..].trim_ascii_start();
            if word.starts_with(['+', '-', '.'])
                || word.as_bytes().first().is_some_and(u8::is_ascii_digit)
            {
                *operands.get_mut(count).ok_or(INVALID)? = number(word)?;
                count += 1;
                continue;
            }
            if dash != (word == "d") {
                return Err(INVALID);
            }
            use PdfLiteralOp::*;
            let op = match (word, count) {
                ("q", 0) => Save,
                ("Q", 0) => Restore,
                ("cm", 6) => Matrix(operands),
                ("m", 2) | ("re", 4) => Move,
                ("l", 2) | ("c", 6) | ("v" | "y", 4) | ("h", 0) => Draw,
                ("W" | "W*", 0) => Clip,
                ("S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n", 0) => Paint,
                ("g" | "G", 1) | ("rg" | "RG", 3) | ("k" | "K", 4) => State,
                ("w", 1) if operands[0] >= 0. => State,
                ("d", 1) => State,
                ("M", 1) if operands[0] >= 1. => State,
                ("J" | "j", 1) if matches!(operands[0], 0. | 1. | 2.) => State,
                _ => return Err(INVALID),
            };
            apply(op)?;
            count = 0;
            dash = false;
        }
        if count != 0 || dash {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn named_operator<'a>(input: &mut &'a str) -> Result<LiteralResource<'a>, &'static str> {
    const INVALID: &str = "unsupported or malformed \\pdfliteral resource operator";
    fn name(word: &str) -> Result<&[u8], &'static str> {
        let name = word.strip_prefix('/').ok_or(INVALID)?;
        if name.is_empty()
            || name.len() > 127
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'@' | b'.' | b'_' | b'+' | b'-'))
        {
            return Err(INVALID);
        }
        Ok(name.as_bytes())
    }
    let mut next = || {
        let text = *input;
        let (word, rest) = text.split_at(
            text.find(|ch: char| ch.is_ascii_whitespace())
                .unwrap_or(text.len()),
        );
        *input = rest.trim_ascii_start();
        word
    };
    let first = name(next())?;
    match next() {
        "gs" => Ok(LiteralResource::ExtGState(first)),
        "sh" => Ok(LiteralResource::Shading(first)),
        // Keep the pattern selection and its color operands together. No
        // implicit color space needs to leak across boxes or graphics saves.
        operator @ ("cs" | "CS") => {
            let mut components = 0;
            let pattern = loop {
                let word = next();
                if word.starts_with('/') {
                    break name(word)?;
                }
                if components == 4 || !(0.0..=1.0).contains(&number(word)?) {
                    return Err(INVALID);
                }
                components += 1;
            };
            if !matches!((operator, next()), ("cs", "scn") | ("CS", "SCN")) {
                return Err(INVALID);
            }
            Ok(LiteralResource::Pattern {
                space: first,
                components,
                pattern,
            })
        }
        _ => Err(INVALID),
    }
}

fn number(word: &str) -> Result<f64, &'static str> {
    const INVALID: &str = "invalid or out-of-range \\pdfliteral number";
    if word.len() > 64
        || !word
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.'))
    {
        return Err(INVALID);
    }
    let value = word.parse::<f64>().map_err(|_| INVALID)?;
    if value.abs() > f64::from(f32::MAX) {
        return Err(INVALID);
    }
    Ok(value)
}
