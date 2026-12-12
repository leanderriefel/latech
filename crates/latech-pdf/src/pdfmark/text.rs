pub(crate) struct PdfTextString {
    bytes: Box<[u8]>,
    text: Box<str>,
}

impl PdfTextString {
    pub(crate) fn new(bytes: &[u8], field: &str) -> Result<Self, String> {
        let text = decode_text_string(bytes, field)?;
        Ok(Self {
            bytes: bytes.into(),
            text: text.into_boxed_str(),
        })
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn write(&self, out: &mut Vec<u8>) {
        let bytes = self.as_bytes();
        if bytes.starts_with(b"\xEF\xBB\xBF") {
            // UTF-16BE preserves the text in PDF 1.7 as well as PDF 2.0.
            let mut utf16 = b"\xFE\xFF".to_vec();
            utf16.extend(self.as_str().encode_utf16().flat_map(u16::to_be_bytes));
            super::string(out, &utf16);
        } else {
            super::string(out, bytes);
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }
}

pub(super) fn decode_text_string(bytes: &[u8], field: &str) -> Result<String, String> {
    if let Some(utf8) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return std::str::from_utf8(utf8)
            .map(str::to_owned)
            .map_err(|_| format!("{field} contains invalid UTF-8"));
    }
    if let Some(utf16) = bytes.strip_prefix(b"\xFE\xFF") {
        let (words, tail) = utf16.as_chunks::<2>();
        if !tail.is_empty() {
            return Err(format!("{field} contains an incomplete UTF-16BE code unit"));
        }
        return char::decode_utf16(words.iter().copied().map(u16::from_be_bytes))
            .collect::<Result<String, _>>()
            .map_err(|_| format!("{field} contains invalid UTF-16BE"));
    }
    let mut text = String::with_capacity(bytes.len() * 3);
    for &byte in bytes {
        text.push(pdf_doc_char(byte).ok_or_else(|| {
            format!("{field} contains undefined PDFDocEncoding byte {byte:#04X}")
        })?);
    }
    Ok(text)
}

fn pdf_doc_char(byte: u8) -> Option<char> {
    // ISO 32000-2 Table D.3 defines the differences from Latin-1.
    const ACCENTS: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const SYMBOLS: [char; 31] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž',
    ];
    Some(match byte {
        0x18..=0x1F => ACCENTS[usize::from(byte - 0x18)],
        0x80..=0x9E => SYMBOLS[usize::from(byte - 0x80)],
        0xA0 => '€',
        0x00..=0x08 | 0x0B..=0x0C | 0x0E..=0x17 | 0x7F | 0x9F | 0xAD => return None,
        _ => char::from(byte),
    })
}
