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
    BeginMarkedContentProperty(&'a [u8]),
    BeginMarkedContentOcDictionary(&'a str),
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
        mut apply: impl FnMut(PdfLiteralOp<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        const INVALID: &str = "unsupported or malformed \\pdfliteral drawing operator";
        let mut input = self.text.trim_ascii_start();
        let mut operands = [0.; 6];
        let mut count = 0;
        let mut dash = false;
        while !input.is_empty() {
            if count == 0 && !dash && input.starts_with('/') {
                if let Some((start, tail)) = marked_content(input)? {
                    match start {
                        MarkedStart::Plain => apply(PdfLiteralOp::BeginMarkedContent(None))?,
                        MarkedStart::Dictionary(id) => apply(PdfLiteralOp::BeginMarkedContent(id))?,
                        MarkedStart::Property(name) => {
                            apply(PdfLiteralOp::BeginMarkedContentProperty(name))?
                        }
                        MarkedStart::OcDictionary(dictionary) => {
                            apply(PdfLiteralOp::BeginMarkedContentOcDictionary(dictionary))?
                        }
                    }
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
                        return Err("invalid or excessive \\pdfliteral dash array".into());
                    }
                    nonzero |= value > 0.;
                }
                if !nonzero && !lengths.trim_ascii().is_empty() {
                    return Err("all-zero \\pdfliteral dash array".into());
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
                return Err(INVALID.into());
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
                ("Tr", 1) if (0. ..=7.).contains(&operands[0]) && operands[0].fract() == 0. => {
                    State
                }
                _ => return Err(INVALID.into()),
            };
            apply(op)?;
            count = 0;
            dash = false;
        }
        if count != 0 || dash {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

const INVALID_MARKED_CONTENT: &str = "invalid marked content in \\pdfliteral";
const MAX_MARKED_PROPERTY_DEPTH: usize = 8;
const MAX_MARKED_PROPERTY_ENTRIES: usize = 64;
const MAX_MARKED_ARRAY_ENTRIES: usize = 256;

// Accept direct property dictionaries such as tagged LaTeX's
// /Span <</ActualText<FEFF220E>>> BDC, OCG property-list resources such as
// /OC /ocA BDC, and direct OCG/OCMD dictionaries in /OC <<...>> BDC.
// Indirect references inside dictionaries remain outside this content-stream
// grammar.
enum MarkedStart<'a> {
    Plain,
    Dictionary(Option<u32>),
    Property(&'a [u8]),
    OcDictionary(&'a str),
}

fn marked_content(input: &str) -> Result<Option<(MarkedStart<'_>, &str)>, &'static str> {
    let Some(rest) = input.strip_prefix('/') else {
        return Ok(None);
    };
    let Some(offset) = rest
        .find(|ch: char| ch == '<' || ch == '/' || (ch.is_ascii() && is_pdf_whitespace(ch as u8)))
    else {
        return Ok(None);
    };
    let end = offset + 1;
    let tag = resource_name(&input[..end]);
    let tail = if input[end..].starts_with('/') {
        &input[end..]
    } else {
        skip_pdf_whitespace(&input[end..])
    };
    if let Some(dict) = tail.strip_prefix("<<") {
        let (id, after) = parse_marked_dictionary(dict, 0, true)?;
        let rest = skip_pdf_whitespace(after)
            .strip_prefix("BDC")
            .ok_or(INVALID_MARKED_CONTENT)?;
        validate_marked_tail(tag, rest)?;
        let start = if tag == Some(b"OC") {
            let consumed = 2 + dict.len() - after.len();
            MarkedStart::OcDictionary(&tail[..consumed])
        } else {
            MarkedStart::Dictionary(id)
        };
        return Ok(Some((start, skip_pdf_whitespace(rest))));
    }
    if let Some(after) = tail.strip_prefix("BMC") {
        validate_marked_tail(tag, after)?;
        return Ok(Some((MarkedStart::Plain, skip_pdf_whitespace(after))));
    }
    if tail.starts_with('/') {
        if tag != Some(b"OC") {
            return Err(INVALID_MARKED_CONTENT);
        }
        let Some(name) = tail.strip_prefix('/') else {
            unreachable!("tail starts with slash")
        };
        let end = name
            .find(|ch: char| {
                ch.is_ascii() && (is_pdf_whitespace(ch as u8) || is_pdf_delimiter(ch as u8))
            })
            .ok_or(INVALID_MARKED_CONTENT)?;
        let property = resource_name(&tail[..=end]).ok_or(INVALID_MARKED_CONTENT)?;
        let rest = skip_pdf_whitespace(&name[end..])
            .strip_prefix("BDC")
            .ok_or(INVALID_MARKED_CONTENT)?;
        if !rest.is_empty()
            && !rest
                .as_bytes()
                .first()
                .is_some_and(|byte| is_pdf_whitespace(*byte))
        {
            return Err(INVALID_MARKED_CONTENT);
        }
        return Ok(Some((
            MarkedStart::Property(property),
            skip_pdf_whitespace(rest),
        )));
    }
    Ok(None)
}

fn validate_marked_tail(tag: Option<&[u8]>, rest: &str) -> Result<(), &'static str> {
    if tag.is_none()
        || (!rest.is_empty()
            && !rest
                .as_bytes()
                .first()
                .is_some_and(|byte| is_pdf_whitespace(*byte)))
    {
        return Err(INVALID_MARKED_CONTENT);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkedValue<'a> {
    Unsigned(&'a str),
    String,
    Name,
    Other,
}

fn is_pdf_whitespace(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_pdf_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn skip_pdf_whitespace(mut input: &str) -> &str {
    while let Some(byte) = input.as_bytes().first()
        && is_pdf_whitespace(*byte)
    {
        input = &input[1..];
    }
    input
}

fn parse_pdf_name(input: &str) -> Result<(Vec<u8>, &str), &'static str> {
    let Some(rest) = input.strip_prefix('/') else {
        return Err(INVALID_MARKED_CONTENT);
    };
    let bytes = rest.as_bytes();
    let mut decoded = Vec::new();
    let mut end = 0;
    while end < bytes.len() {
        let byte = bytes[end];
        if is_pdf_whitespace(byte) || is_pdf_delimiter(byte) {
            break;
        }
        if byte == b'#' {
            let Some(&high) = bytes.get(end + 1) else {
                return Err(INVALID_MARKED_CONTENT);
            };
            let Some(&low) = bytes.get(end + 2) else {
                return Err(INVALID_MARKED_CONTENT);
            };
            let (Some(high), Some(low)) = (hex_value(high), hex_value(low)) else {
                return Err(INVALID_MARKED_CONTENT);
            };
            decoded.push((high << 4) | low);
            end += 3;
        } else {
            if !(0x21..=0x7e).contains(&byte) {
                return Err(INVALID_MARKED_CONTENT);
            }
            decoded.push(byte);
            end += 1;
        }
    }
    if decoded.is_empty() {
        return Err(INVALID_MARKED_CONTENT);
    }
    Ok((decoded, &rest[end..]))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_marked_dictionary(
    mut input: &str,
    depth: usize,
    properties: bool,
) -> Result<(Option<u32>, &str), &'static str> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    let mut mcid = None;
    loop {
        input = skip_pdf_whitespace(input);
        if let Some(rest) = input.strip_prefix(">>") {
            return Ok((mcid, rest));
        }
        if input.is_empty() || keys.len() >= MAX_MARKED_PROPERTY_ENTRIES {
            return Err(INVALID_MARKED_CONTENT);
        }
        let (key, rest) = parse_pdf_name(input)?;
        if keys.contains(&key) {
            return Err(INVALID_MARKED_CONTENT);
        }
        let (value, rest) = parse_marked_value(skip_pdf_whitespace(rest), depth)?;
        if properties {
            match key.as_slice() {
                b"MCID" => {
                    let MarkedValue::Unsigned(number) = value else {
                        return Err(INVALID_MARKED_CONTENT);
                    };
                    if number.len() > 10 {
                        return Err(INVALID_MARKED_CONTENT);
                    }
                    let id = number.parse::<i32>().map_err(|_| INVALID_MARKED_CONTENT)?;
                    mcid = Some(id as u32);
                }
                b"ActualText" | b"Alt" | b"E" | b"Lang" => {
                    if value != MarkedValue::String {
                        return Err(INVALID_MARKED_CONTENT);
                    }
                }
                b"Type" => {
                    if value != MarkedValue::Name {
                        return Err(INVALID_MARKED_CONTENT);
                    }
                }
                _ => {}
            }
        }
        keys.push(key);
        input = rest;
    }
}

fn parse_marked_value(input: &str, depth: usize) -> Result<(MarkedValue<'_>, &str), &'static str> {
    if let Some(rest) = input.strip_prefix("<<") {
        if depth >= MAX_MARKED_PROPERTY_DEPTH {
            return Err(INVALID_MARKED_CONTENT);
        }
        let (_, rest) = parse_marked_dictionary(rest, depth + 1, false)?;
        return Ok((MarkedValue::Other, rest));
    }
    if let Some(rest) = input.strip_prefix('[') {
        if depth >= MAX_MARKED_PROPERTY_DEPTH {
            return Err(INVALID_MARKED_CONTENT);
        }
        let mut rest = skip_pdf_whitespace(rest);
        let mut entries = 0;
        loop {
            if let Some(after) = rest.strip_prefix(']') {
                return Ok((MarkedValue::Other, after));
            }
            if rest.is_empty() || entries >= MAX_MARKED_ARRAY_ENTRIES {
                return Err(INVALID_MARKED_CONTENT);
            }
            let before = rest.len();
            let (_, after) = parse_marked_value(rest, depth + 1)?;
            if after.len() >= before {
                return Err(INVALID_MARKED_CONTENT);
            }
            rest = skip_pdf_whitespace(after);
            entries += 1;
        }
    }
    if input.starts_with('<') {
        return Ok((MarkedValue::String, skip_hex_string(input)?));
    }
    if input.starts_with('(') {
        return Ok((MarkedValue::String, skip_literal_string(input)?));
    }
    if input.starts_with('/') {
        let (_, rest) = parse_pdf_name(input)?;
        return Ok((MarkedValue::Name, rest));
    }
    let end = input
        .find(|ch: char| {
            ch.is_ascii() && (is_pdf_whitespace(ch as u8) || is_pdf_delimiter(ch as u8))
        })
        .unwrap_or(input.len());
    if end == 0 {
        return Err(INVALID_MARKED_CONTENT);
    }
    let word = &input[..end];
    let rest = &input[end..];
    if matches!(word, "true" | "false" | "null") {
        return Ok((MarkedValue::Other, rest));
    }
    if word.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok((MarkedValue::Unsigned(word), rest));
    }
    if is_pdf_number(word) {
        number(word).map_err(|_| INVALID_MARKED_CONTENT)?;
        return Ok((MarkedValue::Other, rest));
    }
    Err(INVALID_MARKED_CONTENT)
}

fn skip_hex_string(input: &str) -> Result<&str, &'static str> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'<') || bytes.get(1) == Some(&b'<') {
        return Err(INVALID_MARKED_CONTENT);
    }
    let mut index = 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'>' {
            return Ok(&input[index + 1..]);
        }
        if !byte.is_ascii_hexdigit() && !is_pdf_whitespace(byte) {
            return Err(INVALID_MARKED_CONTENT);
        }
        index += 1;
    }
    Err(INVALID_MARKED_CONTENT)
}

fn skip_literal_string(input: &str) -> Result<&str, &'static str> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'(') {
        return Err(INVALID_MARKED_CONTENT);
    }
    let mut depth = 1usize;
    let mut index = 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => {
                index += 1;
                if index >= bytes.len() {
                    return Err(INVALID_MARKED_CONTENT);
                }
                index += 1;
            }
            b'(' => {
                depth += 1;
                index += 1;
            }
            b')' => {
                depth -= 1;
                index += 1;
                if depth == 0 {
                    return Ok(&input[index..]);
                }
            }
            _ => index += 1,
        }
    }
    Err(INVALID_MARKED_CONTENT)
}

fn is_pdf_number(word: &str) -> bool {
    let bytes = word.as_bytes();
    let mut index = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut digits = 0usize;
    let mut point = false;
    while index < bytes.len() {
        match bytes[index] {
            b'0'..=b'9' => digits += 1,
            b'.' if !point => point = true,
            _ => return false,
        }
        index += 1;
    }
    digits > 0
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

#[cfg(test)]
mod tests {
    use super::*;

    fn marked_starts(text: &str) -> Result<Vec<Option<u32>>, String> {
        let literal = PdfLiteral {
            mode: PdfLiteralMode::Direct,
            text: text.into(),
        };
        let mut starts = Vec::new();
        let mut ends = 0;
        literal.visit(|op| {
            match op {
                PdfLiteralOp::BeginMarkedContent(id) => starts.push(id),
                PdfLiteralOp::EndMarkedContent => ends += 1,
                PdfLiteralOp::BeginMarkedContentProperty(_)
                | PdfLiteralOp::BeginMarkedContentOcDictionary(_) => starts.push(None),
                _ => {}
            }
            Ok(())
        })?;
        assert_eq!(
            starts.len(),
            ends,
            "unbalanced marked content: {}",
            literal.text
        );
        Ok(starts)
    }

    fn marked_properties(text: &str) -> Result<Vec<Vec<u8>>, String> {
        let literal = PdfLiteral {
            mode: PdfLiteralMode::Direct,
            text: text.into(),
        };
        let mut properties = Vec::new();
        literal.visit(|op| {
            if let PdfLiteralOp::BeginMarkedContentProperty(name) = op {
                properties.push(name.to_vec());
            }
            Ok(())
        })?;
        Ok(properties)
    }

    fn marked_oc_dictionaries(text: &str) -> Result<Vec<String>, String> {
        let literal = PdfLiteral {
            mode: PdfLiteralMode::Direct,
            text: text.into(),
        };
        let mut dictionaries = Vec::new();
        literal.visit(|op| {
            if let PdfLiteralOp::BeginMarkedContentOcDictionary(dictionary) = op {
                dictionaries.push(dictionary.to_string());
            }
            Ok(())
        })?;
        Ok(dictionaries)
    }

    #[test]
    fn marked_content_accepts_tagged_property_dictionaries() {
        assert_eq!(
            marked_starts("/Span <</ActualText<FEFF220E>>> BDC EMC").unwrap(),
            vec![None]
        );
        assert_eq!(
            marked_starts("/Artifact <</Type /Pagination>> BDC EMC").unwrap(),
            vec![None]
        );
        assert_eq!(marked_starts("/Span <<>> BDC EMC").unwrap(), vec![None]);
        assert_eq!(marked_starts("/Artifact BMC EMC").unwrap(), vec![None]);
        assert_eq!(
            marked_starts(
                "/P <</MCID 0>>BDC /Span <</Alt (tide) /ActualText <FEFF0054> \
                 /Lang (en-US) /E (expansion) /Type /Layout \
                 /Nested <</A [1 2.5 (x) /Name true false null]>> /MCID 4>> BDC EMC EMC"
            )
            .unwrap(),
            vec![Some(0), Some(4)]
        );
        assert_eq!(
            marked_starts("/Span <</MCID 7 /ActualText (a(b)c)>> BDC EMC").unwrap(),
            vec![Some(7)]
        );
        assert_eq!(
            marked_starts(
                "/Span <</A#63tualText () /Alt <> /E <FEFF> /L#61ng (en-US) \
                 /T#79pe /Layout /M#43ID 3>> BDC EMC"
            )
            .unwrap(),
            vec![Some(3)]
        );
        assert_eq!(
            marked_starts("/Span <</MCID 2147483647>> BDC EMC").unwrap(),
            vec![Some(2147483647)]
        );
        assert_eq!(
            marked_starts("/Span <</Nested <</Type (generic) /MCID -1>> /MCID 2>> BDC EMC")
                .unwrap(),
            vec![Some(2)]
        );
        assert_eq!(
            marked_starts("/Span\0<</MCID\0 5>>\0BDC\0EMC").unwrap(),
            vec![Some(5)]
        );
        assert_eq!(
            marked_starts("/Span <</ActualText <FEFF>>> BDC EMC").unwrap(),
            vec![None]
        );
    }

    #[test]
    fn marked_content_accepts_inline_oc_dictionaries() {
        assert_eq!(
            marked_oc_dictionaries(
                "/OC <</Type /OCG /Name (Layer A)>> BDC /OC<</Type/OCMD/P/AllOn/OCGs [<< /Type /OCG /Name (Nested) >>]>>BDC EMC EMC"
            )
            .unwrap(),
            vec![
                "<</Type /OCG /Name (Layer A)>>".to_string(),
                "<</Type/OCMD/P/AllOn/OCGs [<< /Type /OCG /Name (Nested) >>]>>".to_string(),
            ]
        );
        assert_eq!(
            marked_properties("/OC /ocA BDC EMC").unwrap(),
            vec![b"ocA".to_vec()]
        );
        assert_eq!(
            marked_properties("/OC /OC1  BDC\n/OC /Layer.2 BDC EMC EMC").unwrap(),
            vec![b"OC1".to_vec(), b"Layer.2".to_vec()]
        );
        assert_eq!(
            marked_properties("/OC /one BDC /Span <</MCID 0>> BDC EMC EMC").unwrap(),
            vec![b"one".to_vec()]
        );
        assert_eq!(
            marked_properties("/OC/rm@oc0 BDC EMC").unwrap(),
            vec![b"rm@oc0".to_vec()]
        );
    }

    #[test]
    fn malformed_marked_content_property_resources_are_rejected() {
        for text in [
            "/OC /ocA",
            "/OC /ocA X",
            "/OC /ocA BDCX",
            "/OC / BDC",
            "/Span /ocA BDC",
            "/OC /bad#name BDC",
            "/OC<</MCID 1>> /ocA BDC",
        ] {
            assert!(marked_properties(text).is_err(), "{text}");
        }
    }

    #[test]
    fn malformed_marked_content_property_dictionaries_are_rejected() {
        for text in [
            "/Span <</MCID -1>> BDC",
            "/Span <</MCID 1.5>> BDC",
            "/Span <</MCID +1>> BDC",
            "/Span <</MCID 2147483648>> BDC",
            "/Span <</MCID 1 /MCID 2>> BDC",
            "/Span <</ActualText (unterminated>> BDC",
            "/Span <</ActualText <FEFFG>>> BDC",
            "/Span <</ActualText <FEFF>> BDC",
            "/Span <</ActualText 12>> BDC",
            "/Span <</ActualText /Name>> BDC",
            "/Span <</Alt (text) /Type (Pagination)>> BDC",
            "/Span <</Type /Pagination /Type /Layout>> BDC",
            "/Span <</Actual#54ext (a) /ActualText (b)>> BDC",
            "/Span <</MCID>> BDC",
            "/Span <</MCID 1>> X",
            "/Span <</MCID 1>> BDCX",
            "/Span <</MCID 1>>",
            "/Span <</Custom 12 0 R>> BDC",
            "/Span <</Custom [1 2>> BDC",
            "/Span <</Custom 1.2.3>> BDC",
        ] {
            assert!(marked_starts(text).is_err(), "{text}");
        }
    }

    #[test]
    fn text_rendering_mode_is_a_bounded_state_operator() {
        let valid = PdfLiteral {
            mode: PdfLiteralMode::Page,
            text: "q 7 Tr -88888 -88888 99999 99999 re f 0 Tr Q".into(),
        };
        let mut states = 0;
        valid
            .visit(|op| {
                if matches!(op, PdfLiteralOp::State) {
                    states += 1;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(states, 2);

        for text in ["0 Tr", "7 Tr", "7 Tr 0 Tr Q"] {
            let valid = PdfLiteral {
                mode: PdfLiteralMode::Page,
                text: text.into(),
            };
            assert!(valid.visit(|_| Ok(())).is_ok(), "{text}");
        }
        for text in ["Tr", "7.5 Tr", "8 Tr", "-1 Tr", "0 1 Tr", "7 7 Tr"] {
            let invalid = PdfLiteral {
                mode: PdfLiteralMode::Page,
                text: text.into(),
            };
            assert!(invalid.visit(|_| Ok(())).is_err(), "{text}");
        }
    }
}
