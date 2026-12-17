//! A literal contains drawing operators, never arbitrary PDF object syntax.
use super::{
    Decoder, Encoder, PdfGraphicsOperand, PdfGraphicsOperation, TexEngine, TexToken, TexTokenKind,
};
use crate::pdf_objects::LiteralResource;
use crate::tex::outer::ScannerStatus;
use crate::tex::streams::OutputExpansion;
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
    BeginMarkedContent(Option<u32>),
    EndMarkedContent,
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
        let deferred = self.measurement_keyword("shipout", origin)?;
        let mode = if self.measurement_keyword("direct", origin)? {
            PdfLiteralMode::Direct
        } else if self.measurement_keyword("page", origin)? {
            PdfLiteralMode::Page
        } else {
            PdfLiteralMode::Positioned
        };
        let operand = if deferred {
            let tokens = self.scan_restricted(ScannerStatus::Absorbing, origin, |engine| {
                engine.scan_braced_whatsit_opening(origin, "\\pdfliteral")?;
                engine.collect_raw_whatsit_tokens(origin, "\\pdfliteral text")
            })?;
            for token in tokens.iter() {
                self.retain_special_trace(token.origin, origin)?;
            }
            PdfGraphicsOperand::ShipoutLiteral { mode, tokens }
        } else {
            let tokens =
                self.scan_braced_whatsit_tokens(origin, "\\pdfliteral", MAX_WHATSIT_TOKENS)?;
            let literal = self.literal_from_tokens(mode, &tokens, origin)?;
            PdfGraphicsOperand::Direct(Ok(PdfGraphicsOperation::Literal(literal)))
        };
        self.seal_pdf_graphics(origin, operand)
    }

    pub(in crate::tex) fn expand_shipout_literal(
        &mut self,
        mode: PdfLiteralMode,
        tokens: &[TexToken],
        origin: Origin,
    ) -> Result<PdfLiteral, CompileError> {
        let tokens = self.expand_output_tokens(
            OutputExpansion::Whatsit(tokens, "\\pdfliteral shipout expansion"),
            origin,
        )?;
        self.literal_from_tokens(mode, &tokens, origin)
    }

    fn literal_from_tokens(
        &self,
        mode: PdfLiteralMode,
        tokens: &[TexToken],
        origin: Origin,
    ) -> Result<PdfLiteral, CompileError> {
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
        Ok(PdfLiteral {
            mode,
            text: text.into(),
        })
    }
}

impl PdfLiteralMode {
    pub(in crate::tex) fn suffix(self) -> &'static str {
        match self {
            Self::Positioned => "",
            Self::Page => " page",
            Self::Direct => " direct",
        }
    }

    pub(super) fn encode(self, writer: &mut Encoder) -> Result<(), String> {
        writer.u8(match self {
            Self::Positioned => 0,
            Self::Direct => 1,
            Self::Page => 2,
        })
    }

    pub(super) fn decode(reader: &mut Decoder<'_>) -> Result<Self, String> {
        match reader.u8()? {
            0 => Ok(Self::Positioned),
            1 => Ok(Self::Direct),
            2 => Ok(Self::Page),
            _ => reader.fail("invalid saved PDF literal mode"),
        }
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
        self.mode.encode(writer)?;
        writer.string(&self.text)
    }

    pub(super) fn decode(reader: &mut Decoder<'_>) -> Result<Self, String> {
        let mode = PdfLiteralMode::decode(reader)?;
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
                if let Some((id, tail)) = marked_content(input)? {
                    apply(PdfLiteralOp::BeginMarkedContent(id))?;
                    input = tail;
                } else {
                    apply(PdfLiteralOp::Resource(named_operator(&mut input)?))?;
                }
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
                .bytes()
                .position(|b| b.is_ascii_whitespace() || b == b'[')
                .unwrap_or(input.len());
            let word = &input[..end];
            input = input[end..].trim_ascii_start();
            if matches!(
                word.as_bytes().first(),
                Some(b'+' | b'-' | b'.' | b'0'..=b'9')
            ) {
                *operands.get_mut(count).ok_or(INVALID)? = number(word)?;
                count += 1;
                continue;
            }
            if dash != (word == "d") {
                return Err(INVALID);
            }
            use PdfLiteralOp::*;
            let op = match (word, count) {
                ("EMC", 0) => EndMarkedContent,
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

// Accept inline MCIDs, never an arbitrary dictionary or indirect reference.
type MarkedStart<'a> = (Option<u32>, &'a str);
fn marked_content(input: &str) -> Result<Option<MarkedStart<'_>>, &'static str> {
    const INVALID: &str = "invalid marked content in \\pdfliteral";
    let Some(end) = input.find(|ch: char| ch == '<' || ch.is_ascii_whitespace()) else {
        return Ok(None);
    };
    let tail = input[end..].trim_ascii_start();
    let (id, rest) = if let Some(dict) = tail.strip_prefix("<<") {
        let (body, after) = dict.split_once(">>").ok_or(INVALID)?;
        let mut words = body.split_ascii_whitespace();
        if words.next() != Some("/MCID") {
            return Err(INVALID);
        }
        let number = words.next().ok_or(INVALID)?;
        if number.len() > 10
            || !number.bytes().all(|b| b.is_ascii_digit())
            || words.next().is_some()
        {
            return Err(INVALID);
        }
        let id = number.parse::<i32>().map_err(|_| INVALID)?;
        (
            Some(id as u32),
            after
                .trim_ascii_start()
                .strip_prefix("BDC")
                .ok_or(INVALID)?,
        )
    } else if let Some(after) = tail.strip_prefix("BMC") {
        (None, after)
    } else {
        return Ok(None);
    };
    if resource_name(&input[..end]).is_none()
        || (!rest.is_empty() && !rest.starts_with(|ch: char| ch.is_ascii_whitespace()))
    {
        return Err(INVALID);
    }
    Ok(Some((id, rest.trim_ascii_start())))
}

pub(super) fn resource_name(word: &str) -> Option<&[u8]> {
    let name = word.strip_prefix('/')?;
    if name.is_empty()
        || name.len() > 127
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'@' | b'.' | b'_' | b'+' | b'-'))
    {
        return None;
    }
    Some(name.as_bytes())
}

fn named_operator<'a>(input: &mut &'a str) -> Result<LiteralResource<'a>, &'static str> {
    const INVALID: &str = "unsupported or malformed \\pdfliteral resource operator";
    let mut next = || {
        let text = *input;
        let (word, rest) = text.split_at(
            text.find(|ch: char| ch.is_ascii_whitespace())
                .unwrap_or(text.len()),
        );
        *input = rest.trim_ascii_start();
        word
    };
    let first = resource_name(next()).ok_or(INVALID)?;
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
                    break resource_name(word).ok_or(INVALID)?;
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
    // Up to 15 digits, both the integer significand and the power of ten
    // are exact in f64. Only the division rounds, just as in decimal parsing.
    if word.len() <= 15 {
        let (negative, digits) = match word.as_bytes() {
            [b'-', tail @ ..] => (true, tail),
            [b'+', tail @ ..] => (false, tail),
            digits => (false, digits),
        };
        let mut significand = 0u64;
        let mut point = None;
        for (i, &byte) in digits.iter().enumerate() {
            match byte {
                b'0'..=b'9' => significand = significand * 10 + u64::from(byte - b'0'),
                b'.' if point.is_none() => point = Some(i),
                _ => return Err(INVALID),
            }
        }
        if digits.is_empty() || digits == b"." {
            return Err(INVALID);
        }
        let mut value = significand as f64;
        if let Some(i) = point {
            value /= 10u64.pow((digits.len() - i - 1) as u32) as f64;
        }
        return Ok(if negative { -value } else { value });
    }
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
