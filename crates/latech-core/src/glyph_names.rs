//! Adobe glyph-name text recovery and literal PostScript encoding vectors.
//!
//! Glyph names describe font-local outlines; this module recovers only the
//! Unicode semantics that the Adobe Glyph List explicitly assigns to a name.
//! It never substitutes an outline, normalizes text, or guesses a missing name.

use crate::Type1Encoding;

mod data {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/adobe-glyph-list/mapping.rs"
    ));
}

const MAX_GLYPH_NAME_BYTES: usize = 1024;
const MAX_COMPONENTS: usize = 256;
const MAX_UNICODE_BYTES: usize = 4096;
const MAX_ENCODING_BYTES: usize = 1024 * 1024;

/// Recover Unicode using Adobe Glyph List Specification 2.9, section 2.
///
/// The first period and everything after it are ignored. Underscore-separated
/// components are mapped independently; as prescribed by AGL, an unknown
/// component contributes an empty string. For example, `unknown_A` maps to `A`.
/// `None` means that the complete result is empty or a resource limit was hit.
/// Use [`glyph_name_to_unicode_strict`] when partial text recovery is unsuitable.
///
/// `uni` names contain independent BMP scalars, not UTF-16 surrogate pairs.
/// Hexadecimal digits must be uppercase. Zapf Dingbats names require the
/// explicit font-context function [`glyph_name_to_unicode_zapf`].
pub fn glyph_name_to_unicode(name: &str) -> Option<String> {
    map_name(name, false, false)
}

/// Recover Unicode only if every component has a nonempty AGL mapping.
///
/// This keeps the AGL suffix, scalar and table rules, but rejects any unknown,
/// empty or invalid component rather than losing part of the logical text.
pub fn glyph_name_to_unicode_strict(name: &str) -> Option<String> {
    map_name(name, false, true)
}

/// Apply AGL's Zapf Dingbats font-context rule before ordinary AGL lookup.
///
/// Only use this for a font whose PostScript FontName is `ZapfDingbats`.
/// Unknown components contribute an empty string, as in the ordinary AGL API.
pub fn glyph_name_to_unicode_zapf(name: &str) -> Option<String> {
    map_name(name, true, false)
}

/// Zapf Dingbats font-context mapping with no partially recovered components.
pub fn glyph_name_to_unicode_zapf_strict(name: &str) -> Option<String> {
    map_name(name, true, true)
}

fn map_name(name: &str, zapf: bool, strict: bool) -> Option<String> {
    if let [letter] = name.as_bytes()
        && letter.is_ascii_alphabetic()
    {
        return Some(name.to_owned());
    }
    if name.len() > MAX_GLYPH_NAME_BYTES {
        return None;
    }
    let base = name.split_once('.').map_or(name, |(base, _)| base);
    let mut text = String::with_capacity(base.len().min(64));
    for (index, component) in base.split('_').enumerate() {
        if index == MAX_COMPONENTS {
            return None;
        }
        if !append_component(&mut text, component, zapf) && strict {
            return None;
        }
        if text.len() > MAX_UNICODE_BYTES {
            return None;
        }
    }
    (!text.is_empty()).then_some(text)
}

fn lookup(table: &'static [(&str, &str)], name: &str) -> Option<&'static str> {
    table
        .binary_search_by(|entry| entry.0.cmp(name))
        .ok()
        .map(|index| table[index].1)
}

fn agl_name(name: &str) -> Option<&'static str> {
    const STARTS: [usize; 257] = {
        let mut starts = [0; 257];
        let mut index = 0;
        let mut byte = 0;
        while byte <= 256 {
            while index < data::AGL.len() && (data::AGL[index].0.as_bytes()[0] as usize) < byte {
                index += 1;
            }
            starts[byte] = index;
            byte += 1;
        }
        starts
    };
    let byte = usize::from(*name.as_bytes().first()?);
    lookup(&data::AGL[STARTS[byte]..STARTS[byte + 1]], name)
}

fn append_component(text: &mut String, component: &str, zapf: bool) -> bool {
    if let Some(mapped) = zapf
        .then(|| lookup(data::ZAPF_DINGBATS, component))
        .flatten()
        .or_else(|| agl_name(component))
    {
        text.push_str(mapped);
        return true;
    }
    if let Some(hex) = component.strip_prefix("uni") {
        if hex.is_empty() || hex.len() % 4 != 0 || !uppercase_hex(hex.as_bytes()) {
            return false;
        }
        let start = text.len();
        for group in hex.as_bytes().chunks_exact(4) {
            let Some(scalar) = char::from_u32(hex_value(group)) else {
                // A bad group invalidates the whole component, including its
                // earlier groups. It is never interpreted as a surrogate pair.
                text.truncate(start);
                return false;
            };
            text.push(scalar);
        }
        return true;
    }
    if let Some(hex) = component.strip_prefix('u') {
        if !(4..=6).contains(&hex.len()) || !uppercase_hex(hex.as_bytes()) {
            return false;
        }
        if let Some(scalar) = char::from_u32(hex_value(hex.as_bytes())) {
            text.push(scalar);
            return true;
        }
    }
    false
}

fn uppercase_hex(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(byte))
}

fn hex_value(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |value, byte| {
        (value << 4)
            | u32::from(if byte.is_ascii_digit() {
                byte - b'0'
            } else {
                byte - b'A' + 10
            })
    })
}

/// Parse a literal PostScript `.enc` vector containing exactly 256 names.
///
/// The supported grammar is `/VectorName [ /glyph ... ] [readonly] def`, with
/// PostScript white space and `%` comments between tokens. The optional
/// `readonly` is an operator, not literal square brackets. Computed arrays,
/// immediately evaluated `//names`, procedures and additional executable code
/// are explicitly unsupported; this function does not execute PostScript.
///
/// A `#` in a PostScript name is an ordinary character. PDF's `#xx` name escaping
/// is deliberately not applied. Empty literal names are preserved as valid
/// PostScript names. Input is limited to 1 MiB and each name to 1024 bytes.
pub fn parse_type1_encoding(source: &str) -> Result<Type1Encoding, String> {
    if source.len() > MAX_ENCODING_BYTES {
        return Err("PostScript encoding exceeds the 1 MiB input budget".into());
    }
    let mut parser = EncodingParser { source, offset: 0 };
    parser.literal_name()?;
    parser.symbol(b'[')?;
    let mut names = Box::new(std::array::from_fn(|_| String::new()));
    for (index, name) in names.iter_mut().enumerate() {
        parser.skip();
        if parser.byte() == Some(b']') {
            return Err(format!(
                "PostScript encoding has {index} entries; exactly 256 are required"
            ));
        }
        *name = parser.literal_name()?.to_owned();
    }
    parser.skip();
    if parser.byte() == Some(b'/') {
        return Err("PostScript encoding has more than 256 entries".into());
    }
    parser.symbol(b']')?;
    let operator = parser.word()?;
    if operator == "readonly" {
        if parser.word()? != "def" {
            return Err("unsupported PostScript encoding: expected def after readonly".into());
        }
    } else if operator != "def" {
        return Err("unsupported PostScript encoding: expected def after literal array".into());
    }
    parser.skip();
    if parser.offset != source.len() {
        return Err(format!(
            "unsupported PostScript encoding: executable content follows def at byte {}",
            parser.offset
        ));
    }
    Ok(Type1Encoding::Custom(names))
}

struct EncodingParser<'a> {
    source: &'a str,
    offset: usize,
}

impl<'a> EncodingParser<'a> {
    fn byte(&self) -> Option<u8> {
        self.source.as_bytes().get(self.offset).copied()
    }

    fn skip(&mut self) {
        loop {
            match self.byte() {
                Some(byte) if postscript_space(byte) => self.offset += 1,
                Some(b'%') => {
                    self.offset += 1;
                    while !matches!(self.byte(), None | Some(b'\n' | b'\r' | 12)) {
                        self.offset += 1;
                    }
                }
                _ => return,
            }
        }
    }

    fn symbol(&mut self, expected: u8) -> Result<(), String> {
        self.skip();
        if self.byte() != Some(expected) {
            return Err(format!(
                "unsupported PostScript encoding: expected {} at byte {}",
                char::from(expected),
                self.offset
            ));
        }
        self.offset += 1;
        Ok(())
    }

    fn literal_name(&mut self) -> Result<&'a str, String> {
        self.symbol(b'/')?;
        if self.byte() == Some(b'/') {
            return Err(format!(
                "unsupported PostScript encoding: immediately evaluated name at byte {}",
                self.offset - 1
            ));
        }
        self.regular()
    }

    fn word(&mut self) -> Result<&'a str, String> {
        self.skip();
        let start = self.offset;
        let word = self.regular()?;
        if word.is_empty() {
            return Err(format!(
                "unsupported PostScript encoding: expected operator at byte {start}"
            ));
        }
        Ok(word)
    }

    fn regular(&mut self) -> Result<&'a str, String> {
        let start = self.offset;
        while let Some(byte) = self.byte() {
            if postscript_space(byte) || b"()<>[]{}/%".contains(&byte) {
                break;
            }
            self.offset += 1;
            if self.offset - start > MAX_GLYPH_NAME_BYTES {
                return Err("PostScript encoding name exceeds the 1024-byte budget".into());
            }
        }
        // Token boundaries are ASCII delimiters; a UTF-8 character cannot be
        // split by one. Name bytes are preserved without PDF-style decoding.
        Ok(&self.source[start..self.offset])
    }
}

fn postscript_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}
