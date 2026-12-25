//! pdfTeX stores glyph definitions globally, even before selecting an output
//! mode. Font writers consult the completed table when the job ends.

use super::format_io::{Decoder, Encoder};
use super::parameters::PDF_GEN_TO_UNICODE;
use super::{MAX_INPUT_BYTES, Primitive, TexEngine, runtime::Command};
use crate::{CompileError, Origin};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const TAG: &[u8; 4] = b"G2U1";
// Include B-tree node overhead and spare slots in the retained byte budget.
const ENTRY_BYTES: usize = 3 * size_of::<(String, String)>();

#[derive(Clone, Default)]
pub(super) struct Mappings {
    entries: Rc<BTreeMap<String, String>>,
    bytes: usize,
}

impl TexEngine<'_> {
    /// The final setting applies to every font in the job. Without an explicit
    /// assignment the renderer can retain its default text extraction policy.
    pub fn pdf_gen_to_unicode(&self) -> Option<i64> {
        self.counts.get(&PDF_GEN_TO_UNICODE).copied()
    }

    /// Keys preserve spelling, including font-specific `tfm:<name>/<glyph>` keys.
    pub fn pdf_glyph_to_unicode(&self) -> Rc<BTreeMap<String, String>> {
        Rc::clone(&self.pdf_glyphs.entries)
    }

    /// Unlike glyph definitions, font exclusions apply only to the current job.
    pub fn take_pdf_no_builtin_to_unicode(&mut self) -> BTreeSet<u16> {
        std::mem::take(&mut self.pdf_no_builtin_to_unicode)
    }

    pub(super) fn execute_pdf_no_builtin_to_unicode(
        &mut self,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let id = self.read_pdf_font_identity("pdfnobuiltintounicode", origin)?;
        self.pdf_no_builtin_to_unicode.insert(id);
        Ok(())
    }

    pub(super) fn execute_pdf_glyph_to_unicode(
        &mut self,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let name = self.glyph_argument(origin)?;
        let value = self.glyph_argument(origin)?;
        let hex = value.trim_matches(' ');
        if name.is_empty()
            || name == ".notdef"
            || hex.is_empty()
            || !hex
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F' | b' '))
        {
            return self.queue_execution_warning(
                origin,
                format!("ToUnicode: invalid parameter(s): `{name}' => `{hex}'"),
            );
        }
        let text = if hex.contains(' ') {
            // Multiple pieces are concatenated as a UTF-16BE hex string.
            decode_units(hex)
        } else {
            // A single number denotes a Unicode scalar, including non-BMP values.
            let Ok(code @ 0..=0x10ffff) = u32::from_str_radix(hex, 16) else {
                // A syntactically valid but out-of-range replacement clears the old entry.
                self.pdf_glyphs.remove(&name);
                return self.queue_execution_warning(
                    origin,
                    format!("ToUnicode: value out of range [0,10FFFF]: {hex}"),
                );
            };
            char::from_u32(code).map(String::from)
        };
        let Some(text) = text else {
            return self.queue_execution_warning(
                origin,
                format!("ToUnicode: malformed UTF-16 mapping for `{name}': `{hex}'"),
            );
        };
        self.pdf_glyphs
            .insert(name, text)
            .map_err(|detail| self.source_map.error(origin, detail))
    }

    fn glyph_argument(&mut self, origin: Origin) -> Result<String, CompileError> {
        let bytes = self.pdf_text(origin, r"\pdfglyphtounicode")?;
        Ok(bytes
            .into_iter()
            .take_while(|&b| b != 0)
            .map(char::from)
            .collect())
    }
}

fn decode_units(hex: &str) -> Option<String> {
    let digits = hex.replace(' ', "");
    if !digits.len().is_multiple_of(4) {
        return None;
    }
    let units = digits.as_bytes().chunks_exact(4).map(|chunk| {
        let group = std::str::from_utf8(chunk).expect("ASCII hex");
        u16::from_str_radix(group, 16).expect("four hex digits")
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

impl Mappings {
    fn remove(&mut self, name: &str) {
        if let Some(old) = Rc::make_mut(&mut self.entries).remove(name) {
            self.bytes -= ENTRY_BYTES + name.len() + old.len();
        }
    }

    fn insert(&mut self, name: String, text: String) -> Result<(), &'static str> {
        self.remove(&name);
        let bytes = ENTRY_BYTES + name.len() + text.len();
        if bytes > MAX_INPUT_BYTES - self.bytes {
            return Err("ToUnicode glyph table exceeds 16 MiB");
        }
        self.bytes += bytes;
        Rc::make_mut(&mut self.entries).insert(name, text);
        Ok(())
    }

    // Earlier native formats have neither the optional labels nor the trailer.
    fn registered(labels: &[(Primitive, u32)]) -> bool {
        labels
            .iter()
            .any(|&(p, _)| p == Primitive::Runtime(Command::PdfGlyphToUnicode))
    }

    pub(super) fn encode_format(
        &self,
        base: Option<&Self>,
        writer: &mut Encoder,
        labels: &[(Primitive, u32)],
    ) -> Result<(), String> {
        if Self::registered(labels) {
            writer.raw(TAG)?;
            if let Some(base) = base {
                let same = Rc::ptr_eq(&self.entries, &base.entries);
                writer.bool(same)?;
                if same {
                    return Ok(());
                }
            }
            writer.usize(self.entries.len())?;
            for (name, text) in self.entries.iter() {
                writer.string(name)?;
                writer.string(text)?;
            }
        }
        Ok(())
    }

    pub(super) fn decode_format(
        reader: &mut Decoder<'_>,
        labels: &[(Primitive, u32)],
    ) -> Result<Self, String> {
        let mut mappings = Self::default();
        if !Self::registered(labels) {
            return Ok(mappings);
        }
        if reader.raw(TAG.len())? != TAG {
            return reader.fail("invalid ToUnicode glyph table tag");
        }
        let count = reader.count(MAX_INPUT_BYTES / ENTRY_BYTES, 18)?;
        reader.claim(count * ENTRY_BYTES)?;
        for _ in 0..count {
            let name = reader.string()?;
            let text = reader.string()?;
            if name.is_empty()
                || name == ".notdef"
                || name.chars().any(|c| c == '\0' || c > '\u{ff}')
                || text.is_empty()
                || mappings
                    .entries
                    .last_key_value()
                    .is_some_and(|(previous, _)| previous >= &name)
            {
                return reader.fail("invalid or unordered ToUnicode glyph mapping");
            }
            mappings.insert(name, text)?;
        }
        Ok(mappings)
    }
}
