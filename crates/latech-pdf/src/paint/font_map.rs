//! dvips map records from supplied files or the indexed TeX Live aggregate.
//! The map grammar is documented in the dvips manual, section 6.4. Index all
//! TFM names, but validate unsupported semantics only when a record is selected.

use super::{IndexedPdfResource, PdfResource};
use latech_core::{BinaryInputSource, Type1Encoding, parse_type1_encoding};
use std::{io::BufRead as _, rc::Rc};

const MAX_FILES: usize = 16;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 262_144;
const MAX_LINE_BYTES: usize = 65_535;
const MAX_NAME_BYTES: usize = 1024;

/// One indexed line. Offsets fit because a file is limited to 16 MiB.
#[derive(Clone, Copy)]
struct Record {
    file: u32,
    line: u32,
    start: u32,
    end: u32,
    /// The font name, which can follow downloads and quoted code.
    name: (u32, u32),
    /// The next record with the same name, plus one.
    duplicate: u32,
}

#[derive(Clone, Copy, Default)]
enum MapSource {
    #[default]
    Explicit,
    Indexed,
}

#[derive(Default)]
pub(super) struct FontMaps {
    source: MapSource,
    files: Vec<BinaryInputSource>,
    entries: Vec<Record>,
    /// Open-addressed positions in `entries`, plus one. Zero is empty.
    slots: Vec<u32>,
    records: usize,
    bytes: usize,
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Name(&'a [u8]),
    Code(&'a [u8]),
    Download { encoding: bool, file: &'a [u8] },
}

/// A quote delimits literal PostScript code, not a quoted filename. dvips also
/// accepts the end of the physical line as the end of a quoted code field.
fn tokens(mut line: &[u8]) -> impl Iterator<Item = Token<'_>> {
    // The original reader treats NUL as end-of-input. A selected record with
    // an embedded NUL is rejected below, without indexing names beyond it.
    line = &line[..line.iter().position(|&b| b == 0).unwrap_or(line.len())];
    std::iter::from_fn(move || {
        line = trim_map_space(line);
        let first = *line.first()?;
        if first == b'"' {
            line = &line[1..];
            let end = line.iter().position(|&b| b == b'"').unwrap_or(line.len());
            let token = Token::Code(&line[..end]);
            line = &line[(end + usize::from(end < line.len()))..];
            return Some(token);
        }
        let mut encoding = false;
        let download = first == b'<';
        if download {
            line = &line[1..];
            if matches!(line.first(), Some(b'<' | b'[')) {
                encoding = line[0] == b'[';
                line = &line[1..];
            }
            line = trim_map_space(line);
        }
        let word = map_word(line);
        line = &line[word.len()..];
        Some(if download {
            Token::Download {
                encoding,
                file: word,
            }
        } else {
            Token::Name(word)
        })
    })
}

fn map_word(line: &[u8]) -> &[u8] {
    let end = line.iter().position(|&b| b <= b' ').unwrap_or(line.len());
    &line[..end]
}

fn first_name(line: &[u8]) -> Option<&[u8]> {
    if !matches!(line.first(), Some(b'<' | b'"')) {
        return Some(map_word(line));
    }
    tokens(line).find_map(|token| match token {
        Token::Name(name) => Some(name),
        _ => None,
    })
}

fn trim_map_space(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b > b' ').unwrap_or(bytes.len());
    &bytes[start..]
}

fn trim_postscript_space(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !matches!(b, 0 | 9 | 10 | 12 | 13 | 32))
        .unwrap_or(bytes.len());
    &bytes[start..]
}

impl FontMaps {
    pub fn indexed(source: Option<BinaryInputSource>) -> Result<Self, String> {
        let mut maps = Self {
            source: MapSource::Indexed,
            ..Self::default()
        };
        if let Some(source) = source {
            maps.add(source)?;
        }
        Ok(maps)
    }

    pub fn add(&mut self, source: BinaryInputSource) -> Result<(), String> {
        if self.files.iter().any(|old| old.path == source.path) {
            return Ok(());
        }
        if self.files.len() == MAX_FILES
            || source.data.len() > MAX_BYTES
            || source.data.len() > MAX_TOTAL_BYTES.saturating_sub(self.bytes)
        {
            return Err("dvips maps exceed 16 files, 16 MiB per file, or 64 MiB total".into());
        }
        let file = self.files.len();
        let data = Rc::clone(&source.data);
        self.bytes += data.len();
        self.files.push(source);
        // TeX Live aggregate records average about 64 bytes. Bound the
        // initial reservation even for a map consisting entirely of comments.
        self.reserve((data.len() / 64).min(4096));
        let mut start = 0;
        let mut number = 0;
        while start < data.len() {
            number += 1;
            let mut rest = &data[start..];
            let length = rest.skip_until(b'\n').expect("in-memory map");
            let raw = &data[start..start + length];
            let line = raw.strip_suffix(b"\n").unwrap_or(raw);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line
                .first()
                .is_some_and(|&byte| byte > b' ' && !b"*#;%".contains(&byte))
                && let Some(key) = first_name(line)
            {
                self.records += 1;
                if self.records > MAX_RECORDS {
                    return Err("dvips map record budget of 262144 exceeded".into());
                }
                let name = key.as_ptr() as usize - data.as_ptr() as usize;
                self.insert(Record {
                    file: file as u32,
                    line: number,
                    start: start as u32,
                    end: (start + line.len()) as u32,
                    name: (name as u32, (name + key.len()) as u32),
                    duplicate: 0,
                });
            }
            start += length;
        }
        Ok(())
    }

    fn name(&self, record: &Record) -> &[u8] {
        &self.files[record.file as usize].data[record.name.0 as usize..record.name.1 as usize]
    }

    /// Keep at least half of the slots empty.
    fn reserve(&mut self, additional: usize) {
        self.entries.reserve(additional);
        let size = ((self.entries.len() + additional) * 2)
            .next_power_of_two()
            .max(16);
        if size <= self.slots.len() {
            return;
        }
        self.slots = vec![0; size];
        for index in 0..self.entries.len() {
            let slot = self.slot(self.name(&self.entries[index]));
            // A duplicate stays reachable only through the first record.
            if self.slots[slot] == 0 {
                self.slots[slot] = index as u32 + 1;
            }
        }
    }

    /// The slot holding this name, or the empty slot where it belongs.
    fn slot(&self, name: &[u8]) -> usize {
        let mut hash = name.len() as u64;
        for chunk in name.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash = (hash.rotate_left(5) ^ u64::from_le_bytes(word))
                .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        let mask = self.slots.len() - 1;
        let mut slot = (hash >> 32) as usize & mask;
        while let Some(index) = self.slots[slot].checked_sub(1) {
            if self.name(&self.entries[index as usize]) == name {
                break;
            }
            slot = (slot + 1) & mask;
        }
        slot
    }

    fn insert(&mut self, record: Record) {
        if (self.entries.len() + 1) * 2 > self.slots.len() {
            self.reserve(self.entries.len() + 1);
        }
        let slot = self.slot(self.name(&record));
        self.entries.push(record);
        let added = self.entries.len() as u32;
        if let Some(first) = self.slots[slot].checked_sub(1) {
            let duplicate = &mut self.entries[first as usize].duplicate;
            if *duplicate == 0 {
                *duplicate = added;
            }
        } else {
            self.slots[slot] = added;
        }
    }

    fn find(&self, name: &str) -> Option<&Record> {
        if self.slots.is_empty() {
            return None;
        }
        let index = self.slots[self.slot(name.as_bytes())].checked_sub(1)?;
        Some(&self.entries[index as usize])
    }

    fn location(&self, record: &Record) -> String {
        format!("{}:{}", self.files[record.file as usize].path, record.line)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub fn select(&self, name: &str) -> Result<Option<MapBinding<'_>>, String> {
        let Some(indexed) = self.find(name) else {
            return Ok(None);
        };
        if let Some(other) = indexed.duplicate.checked_sub(1) {
            return Err(format!(
                "ambiguous dvips map entry {name:?}: {} and {}",
                self.location(indexed),
                self.location(&self.entries[other as usize])
            ));
        }
        let source = &self.files[indexed.file as usize];
        let line = &source.data[indexed.start as usize..indexed.end as usize];
        let context = self.location(indexed);
        parse(line, &context, self.source)
            .map(Some)
            .map_err(|error| format!("dvips map {context} ({name:?}): {error}"))
    }
}

pub(super) struct MapEncoding<'a> {
    pub file: &'a str,
    name: &'a str,
}

pub(super) struct MapBinding<'a> {
    pub program: &'a str,
    pub encoding: Option<MapEncoding<'a>>,
    postscript_name: &'a str,
    context: String,
    source: MapSource,
}

fn word(bytes: &[u8]) -> Result<&str, String> {
    if bytes.is_empty() || bytes.len() > MAX_NAME_BYTES || bytes.iter().any(|&b| b <= b' ') {
        return Err("map name/filename must be nonempty and within 1024 bytes".into());
    }
    std::str::from_utf8(bytes).map_err(|_| "selected map names/filenames must be UTF-8".into())
}

fn executable_name(name: &str) -> bool {
    if name.bytes().any(|b| b"()<>[]{}/%".contains(&b)) || name == "ReEncodeFont" {
        return false;
    }
    // Numeric tokens never perform dictionary lookup, even if a literal name
    // with that spelling was used to define an encoding vector.
    if let Some((base, _)) = name.split_once('#')
        && !base.is_empty()
        && base.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let bytes = name.as_bytes();
    let mut i = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut digits = 0;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
        digits += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return true;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        i += usize::from(matches!(bytes.get(i), Some(b'+' | b'-')));
        let exponent = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == exponent {
            return true;
        }
    }
    i != bytes.len()
}

fn parse<'a>(line: &'a [u8], context: &str, source: MapSource) -> Result<MapBinding<'a>, String> {
    if line.len() > MAX_LINE_BYTES || line.contains(&0) {
        return Err("selected map line exceeds 65535 bytes or contains NUL".into());
    }
    let mut names = Vec::new();
    let mut program = None;
    let mut vector = None;
    let mut code = Vec::new();
    for token in tokens(line) {
        match token {
            Token::Name(name) => names.push(word(name)?),
            Token::Code(text) => {
                for part in text
                    .split(|&b| matches!(b, 0 | 9 | 10 | 12 | 13 | 32))
                    .filter(|part| !part.is_empty())
                {
                    code.push(word(part)?);
                }
            }
            Token::Download { encoding, file } => {
                let file = word(file)?;
                if encoding || file.ends_with(".enc") {
                    if vector.replace(file).is_some() {
                        return Err("multiple encoding downloads are unsupported".into());
                    }
                } else if file.ends_with(".pfb") || file.ends_with(".PFB") {
                    if program.replace(file).is_some() {
                        return Err("multiple font program downloads are unsupported".into());
                    }
                } else {
                    return Err(format!(
                        "unsupported download {file:?}; only PFB fonts and literal encoding vectors are supported"
                    ));
                }
            }
        }
    }
    if names.is_empty() || names.len() > 2 {
        return Err("expected a TFM name and optional PostScript font name; extra names/options are unsupported".into());
    }
    let postscript_name = names.get(1).copied().unwrap_or(names[0]);
    if postscript_name.bytes().any(|b| b"()<>[]{}/%".contains(&b)) {
        return Err("unsupported PostScript font name".into());
    }
    let encoding = match (code.as_slice(), vector) {
        ([], None) => None,
        ([name, "ReEncodeFont"], Some(file)) if executable_name(name) => Some(MapEncoding { file, name }),
        _ => return Err("only an exact vector-name ReEncodeFont operation with one downloaded vector is supported; transforms and other PostScript code are unsupported".into()),
    };
    Ok(MapBinding {
        program: program.ok_or(
            "selected map has no downloadable PFB; printer-resident fonts are unsupported",
        )?,
        encoding,
        postscript_name,
        context: context.to_owned(),
        source,
    })
}

impl MapBinding<'_> {
    pub fn download<'a>(&self, resource: IndexedPdfResource<'a>) -> PdfResource<'a> {
        match self.source {
            MapSource::Explicit => PdfResource::LocalOrIndexed(resource),
            MapSource::Indexed => PdfResource::Indexed(resource),
        }
    }

    pub fn error(&self, error: impl std::fmt::Display) -> String {
        format!("dvips map {}: {error}", self.context)
    }

    pub fn verify_font_name(&self, actual: &str) -> Result<(), String> {
        if actual != self.postscript_name {
            return Err(format!(
                "dvips map {}: expected /FontName {:?}, program defines {actual:?}",
                self.context, self.postscript_name
            ));
        }
        Ok(())
    }

    pub fn parse_encoding(&self, source: &str) -> Result<Type1Encoding, String> {
        // Full validation uses the existing bounded PostScript vector parser.
        let encoding = parse_type1_encoding(source)
            .map_err(|error| format!("dvips map {}: {error}", self.context))?;
        let expected = self.encoding.as_ref().ok_or("map has no encoding vector")?;
        let mut bytes = source.as_bytes();
        loop {
            bytes = trim_postscript_space(bytes);
            if bytes.first() != Some(&b'%') {
                break;
            }
            let end = bytes
                .iter()
                .position(|&b| matches!(b, b'\n' | b'\r' | 12))
                .unwrap_or(bytes.len());
            bytes = &bytes[end..];
        }
        // The successful vector parse establishes a leading literal name and
        // valid UTF-8 token boundaries. PostScript '#' is not PDF name escaping.
        bytes = &bytes[1..];
        let end = bytes
            .iter()
            .position(|&b| matches!(b, 0 | 9 | 10 | 12 | 13 | 32) || b"()<>[]{}/%".contains(&b))
            .unwrap_or(bytes.len());
        if &bytes[..end] != expected.name.as_bytes() {
            return Err(format!(
                "dvips map {}: encoding vector does not declare {:?}",
                self.context, expected.name
            ));
        }
        Ok(encoding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(bytes: &[u8]) -> BinaryInputSource {
        BinaryInputSource {
            path: "fonts.map".into(),
            data: bytes.into(),
        }
    }

    #[test]
    fn map_selection_preserves_line_numbers_and_token_boundaries() {
        let map = FontMaps::indexed(Some(source(
            b"% comment\r\n<first.pfb first First\r\nsecond\tSecond <second.pfb\n\
              \"ignored\" first First <other.pfb\nwrong\0name <bad.pfb\n\xff <invalid.pfb\n",
        )))
        .unwrap();
        assert_eq!(map.select("second").unwrap().unwrap().program, "second.pfb");
        assert_eq!(
            map.select("first").err().unwrap(),
            "ambiguous dvips map entry \"first\": fonts.map:2 and fonts.map:4"
        );
        assert!(!map.contains("name"));
        assert!(
            map.select("wrong")
                .err()
                .unwrap()
                .contains("fonts.map:5 (\"wrong\")")
        );
    }

    #[test]
    fn unused_duplicate_records_still_count_toward_the_limit() {
        let bytes = b"unused\n".repeat(MAX_RECORDS + 1);
        assert!(
            FontMaps::indexed(Some(source(&bytes)))
                .err()
                .unwrap()
                .contains("record budget")
        );
    }
}
