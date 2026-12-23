//! Type 1 PFB containers and their clear-text font dictionary.
//!
//! The encrypted program is retained byte for byte for PDF FontFile embedding.
//! Character outlines are decoded separately, on demand, by `decode_program`.
//! Metadata follows Adobe Type 1 chapter 10's restricted parsing conventions;
//! executable metadata expressions are reported rather than evaluated or guessed.

const MAX_PROGRAM_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLEAR_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRAILER_BYTES: usize = 4 * 1024 * 1024;
const MAX_SEGMENTS: usize = 65_536;
const MAX_TOKENS: usize = 262_144;
const MAX_TOKEN_BYTES: usize = 65_535;
const MAX_NESTING: usize = 64;

#[path = "type1_program.rs"]
mod program;
pub use program::{Type1Outline, Type1PathCommand, Type1Program, Type1Subset, Type1Usage};

/// The encoding declared by the font program, before any PDF reencoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type1Encoding {
    Standard,
    /// Exactly 256 font-local byte codes. An explicitly initialized unassigned
    /// code contains `.notdef`, rather than an inferred Unicode character.
    Custom(Box<[String; 256]>),
    /// Valid PostScript outside the supported encoding construction grammar.
    Unknown(String),
}

impl Type1Encoding {
    /// Resolve the font's declared byte encoding. Unknown constructions remain
    /// unresolved; no Unicode or alternate face is inferred from the byte.
    pub fn glyph_name(&self, code: u8) -> Option<&str> {
        match self {
            Self::Standard => Some(program::standard_name(code).unwrap_or(".notdef")),
            Self::Custom(names) => Some(&names[usize::from(code)]),
            Self::Unknown(_) => None,
        }
    }

    /// Return a declared custom-encoding name. `Standard` is deliberately kept
    /// distinct; this accessor does not substitute another encoding for it.
    pub fn custom_glyph_name(&self, code: u8) -> Option<&str> {
        match self {
            Self::Custom(names) => Some(&names[usize::from(code)]),
            Self::Standard | Self::Unknown(_) => None,
        }
    }
}

/// An owned Type 1 program without its PFB segment headers.
///
/// Parsing validates the container, clear-text lexical structure and required
/// dictionary metadata. Encrypted PostScript and charstring validity remain the
/// responsibility of a Type 1 interpreter; parsing is not a rasterizer check.
#[derive(Clone, Debug)]
pub struct Type1Font {
    program: Vec<u8>,
    clear_len: usize,
    encrypted_len: usize,
    trailer_len: usize,
    postscript_name: String,
    font_bbox: [f64; 4],
    font_matrix: [f64; 6],
    encoding: Type1Encoding,
    paint_type: u8,
    italic_angle: Option<f64>,
    is_fixed_pitch: Option<bool>,
    rewrites: Rewrites,
}

/// Clear-text ranges that a subset replaces or removes.
#[derive(Clone, Debug, Default)]
struct Rewrites {
    /// The literal font name after its slash.
    name: std::ops::Range<usize>,
    unique_id: Option<std::ops::Range<usize>>,
    /// Each `dup code /name put` of a custom encoding.
    encoding: Vec<(u8, std::ops::Range<usize>)>,
}

impl Type1Font {
    /// Parse Adobe Technical Note 5040's segmented IBM PC binary format.
    /// Repeated segments of each phase are legal. A return to encrypted data
    /// after the ASCII trailer, missing EOF, or trailing bytes is an error.
    pub fn parse_pfb(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_PROGRAM_BYTES {
            return Err("Type 1 PFB exceeds the 64 MiB input budget".into());
        }
        let mut program = Vec::new();
        program
            .try_reserve(data.len())
            .map_err(|_| "unable to allocate Type 1 font program")?;
        let mut lengths = [0usize; 3];
        let mut phase = 0usize;
        let mut pos = 0usize;
        let mut segments = 0usize;
        let mut ended = false;
        while pos < data.len() {
            segments += 1;
            if segments > MAX_SEGMENTS {
                return Err("Type 1 PFB exceeds the segment budget".into());
            }
            let header = data
                .get(pos..pos + 2)
                .ok_or("truncated Type 1 PFB segment marker")?;
            if header[0] != 0x80 {
                return Err(format!("invalid Type 1 PFB segment marker at byte {pos}"));
            }
            pos += 2;
            if header[1] == 3 {
                if pos != data.len() {
                    return Err("bytes follow the Type 1 PFB EOF marker".into());
                }
                ended = true;
                break;
            }
            let next_phase = match (phase, header[1]) {
                (0, 1) => 0,
                (0 | 1, 2) if lengths[0] != 0 => 1,
                (1 | 2, 1) => 2,
                (_, 1 | 2) => {
                    return Err("invalid Type 1 PFB clear/encrypted/trailer phase order".into());
                }
                (_, kind) => return Err(format!("unknown Type 1 PFB segment type {kind}")),
            };
            let bytes = data
                .get(pos..pos + 4)
                .ok_or("truncated Type 1 PFB segment length")?;
            let length = u32::from_le_bytes(bytes.try_into().unwrap()) as usize;
            pos += 4;
            let end = pos
                .checked_add(length)
                .ok_or("Type 1 PFB segment length overflow")?;
            let payload = data
                .get(pos..end)
                .ok_or("truncated Type 1 PFB segment payload")?;
            if header[1] == 1 && !payload.is_ascii() {
                return Err("non-ASCII byte in a Type 1 PFB ASCII segment".into());
            }
            phase = next_phase;
            lengths[phase] = lengths[phase]
                .checked_add(length)
                .ok_or("Type 1 PFB phase length overflow")?;
            if lengths[0] > MAX_CLEAR_BYTES || lengths[2] > MAX_TRAILER_BYTES {
                return Err("Type 1 PFB clear-text or trailer exceeds the 4 MiB budget".into());
            }
            program.extend_from_slice(payload);
            pos = end;
        }
        if !ended {
            return Err("missing Type 1 PFB EOF marker".into());
        }
        if lengths[0] == 0 || lengths[1] < 4 || lengths[2] == 0 {
            return Err(
                "Type 1 PFB requires clear text, encrypted data and an ASCII trailer".into(),
            );
        }
        let metadata = Metadata::parse(&program[..lengths[0]])?;
        validate_trailer(&program[lengths[0] + lengths[1]..])?;
        Ok(Self {
            program,
            clear_len: lengths[0],
            encrypted_len: lengths[1],
            trailer_len: lengths[2],
            postscript_name: metadata.name.ok_or("missing Type 1 /FontName")?,
            font_bbox: metadata.bbox.ok_or("missing Type 1 /FontBBox")?,
            font_matrix: metadata.matrix.ok_or("missing Type 1 /FontMatrix")?,
            encoding: metadata
                .encoding
                .unwrap_or_else(|| Type1Encoding::Unknown("missing /Encoding declaration".into())),
            paint_type: metadata.paint_type.ok_or("missing Type 1 /PaintType")?,
            italic_angle: metadata.italic_angle,
            is_fixed_pitch: metadata.is_fixed_pitch,
            rewrites: metadata.rewrites,
        })
    }

    /// Write the clear text under a new name, declaring codes only for kept glyphs.
    fn write_subset_clear(
        &self,
        postscript_name: &str,
        output: &mut Vec<u8>,
        kept: impl Fn(&str) -> bool,
    ) {
        let clear = &self.program[..self.clear_len];
        let removed = self
            .rewrites
            .encoding
            .iter()
            .filter(|(code, _)| {
                self.encoding
                    .custom_glyph_name(*code)
                    .is_none_or(|name| !kept(name))
            })
            .map(|(_, range)| (range.clone(), ""))
            .chain(
                self.rewrites
                    .unique_id
                    .iter()
                    .map(|range| (range.clone(), "")),
            );
        let mut edits = removed.collect::<Vec<_>>();
        edits.push((self.rewrites.name.clone(), postscript_name));
        edits.sort_unstable_by_key(|(range, _)| range.start);
        let mut from = 0;
        for (range, text) in edits {
            output.extend_from_slice(&clear[from..range.start]);
            output.extend_from_slice(text.as_bytes());
            from = range.end;
            // A removed line also gives up its line ending.
            if text.is_empty() && output.last().is_none_or(|&byte| whitespace(byte)) {
                from += clear[from..]
                    .iter()
                    .take_while(|&&byte| whitespace(byte))
                    .count();
            }
        }
        output.extend_from_slice(&clear[from..]);
    }

    /// Concatenated clear, encrypted and trailer bytes, with PFB headers removed.
    pub fn program_bytes(&self) -> &[u8] {
        &self.program
    }

    /// PDF FontFile's Length1, including the delimiter after `eexec`.
    pub fn clear_len(&self) -> usize {
        self.clear_len
    }

    /// PDF FontFile's Length2. Ciphertext is not decrypted or rewritten.
    pub fn encrypted_len(&self) -> usize {
        self.encrypted_len
    }

    /// PDF FontFile's Length3, including zero padding and `cleartomark`.
    pub fn trailer_len(&self) -> usize {
        self.trailer_len
    }

    pub fn postscript_name(&self) -> &str {
        &self.postscript_name
    }

    /// Bounding box in the program's character coordinates, before FontMatrix.
    pub fn font_bbox(&self) -> [f64; 4] {
        self.font_bbox
    }

    pub fn font_matrix(&self) -> [f64; 6] {
        self.font_matrix
    }

    pub fn encoding(&self) -> &Type1Encoding {
        &self.encoding
    }

    /// Type 1 PaintType: zero fills outlines; two strokes them.
    pub fn paint_type(&self) -> u8 {
        self.paint_type
    }

    /// Declared FontInfo value; absence is not replaced with a guess.
    pub fn italic_angle(&self) -> Option<f64> {
        self.italic_angle
    }

    pub fn is_fixed_pitch(&self) -> Option<bool> {
        self.is_fixed_pitch
    }

    /// Decrypt the restricted Type 1 Private/Subrs/CharStrings organization.
    /// Original embedding bytes remain unchanged. This does not execute general
    /// PostScript, synthetic/hybrid programs, or multiple-master blend programs.
    pub fn decode_program(&self) -> Result<Type1Program, String> {
        Type1Program::decode(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Name,
    ImmediateName,
    String,
    Open(u8),
    Close(u8),
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    bytes: &'a [u8],
}

impl Token<'_> {
    fn word(self, value: &[u8]) -> bool {
        self.kind == Kind::Word && self.bytes == value
    }
}

fn whitespace(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}

fn delimiter(byte: u8) -> bool {
    whitespace(byte)
        || matches!(
            byte,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

/// PostScript lexical boundaries, including nested/escaped literal strings,
/// comments, hexadecimal strings and ASCII85 strings. String contents are never
/// returned as name/operator tokens, even when they contain plausible metadata.
fn tokenize(data: &[u8]) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    tokens
        .try_reserve((data.len() / 4).min(MAX_TOKENS))
        .map_err(|_| "unable to allocate Type 1 clear-text tokens")?;
    let mut pos = 0usize;
    let mut nesting = Vec::new();
    while pos < data.len() {
        let start = pos;
        let byte = data[pos];
        pos += 1;
        if whitespace(byte) {
            continue;
        }
        if byte == b'%' {
            while pos < data.len() && !matches!(data[pos], b'\r' | b'\n') {
                pos += 1;
            }
            continue;
        }
        let kind = match byte {
            b'(' => {
                let mut depth = 1usize;
                while depth != 0 {
                    let next = *data.get(pos).ok_or("unterminated Type 1 literal string")?;
                    pos += 1;
                    match next {
                        b'\\' => {
                            let escaped = *data.get(pos).ok_or("truncated Type 1 string escape")?;
                            pos += 1;
                            if escaped == b'\r' && data.get(pos) == Some(&b'\n') {
                                pos += 1;
                            }
                        }
                        b'(' => {
                            depth += 1;
                            if depth > MAX_NESTING {
                                return Err(
                                    "Type 1 literal string nesting exceeds 64 levels".into()
                                );
                            }
                        }
                        b')' => depth -= 1,
                        _ => {}
                    }
                }
                Kind::String
            }
            b'<' if data.get(pos) == Some(&b'<') => {
                pos += 1;
                nesting.push(b'<');
                Kind::Open(b'<')
            }
            b'<' => {
                let ascii85 = data.get(pos) == Some(&b'~');
                if ascii85 {
                    pos += 1;
                }
                loop {
                    let next = *data
                        .get(pos)
                        .ok_or("unterminated Type 1 hex/ASCII85 string")?;
                    pos += 1;
                    if ascii85 {
                        if next == b'~' && data.get(pos) == Some(&b'>') {
                            pos += 1;
                            break;
                        }
                        if !whitespace(next) && !matches!(next, b'!'..=b'u' | b'z') {
                            return Err("invalid Type 1 ASCII85 string character".into());
                        }
                    } else if next == b'>' {
                        break;
                    } else if !whitespace(next) && !next.is_ascii_hexdigit() {
                        return Err("invalid Type 1 hexadecimal string character".into());
                    }
                }
                Kind::String
            }
            b'[' | b'{' => {
                nesting.push(byte);
                Kind::Open(byte)
            }
            b']' | b'}' | b'>' => {
                let expected = match byte {
                    b']' => b'[',
                    b'}' => b'{',
                    _ => {
                        if data.get(pos) != Some(&b'>') {
                            return Err("unmatched > in Type 1 clear text".into());
                        }
                        pos += 1;
                        b'<'
                    }
                };
                if nesting.pop() != Some(expected) {
                    return Err("unmatched composite delimiter in Type 1 clear text".into());
                }
                Kind::Close(expected)
            }
            b')' => return Err("unmatched ) in Type 1 clear text".into()),
            b'/' => {
                let immediate = data.get(pos) == Some(&b'/');
                if immediate {
                    pos += 1;
                }
                while pos < data.len() && !delimiter(data[pos]) {
                    pos += 1;
                }
                if immediate {
                    Kind::ImmediateName
                } else {
                    Kind::Name
                }
            }
            _ => {
                while pos < data.len() && !delimiter(data[pos]) {
                    pos += 1;
                }
                Kind::Word
            }
        };
        if nesting.len() > MAX_NESTING {
            return Err("Type 1 composite nesting exceeds 64 levels".into());
        }
        if pos - start > MAX_TOKEN_BYTES {
            return Err("Type 1 clear-text token exceeds 65535 bytes".into());
        }
        if tokens.len() == MAX_TOKENS {
            return Err("Type 1 clear text exceeds the token budget".into());
        }
        if tokens.len() == tokens.capacity() {
            tokens
                .try_reserve(1)
                .map_err(|_| "unable to allocate Type 1 clear-text tokens")?;
        }
        tokens.push(Token {
            kind,
            bytes: &data[start..pos],
        });
    }
    if !nesting.is_empty() {
        return Err("unterminated composite in Type 1 clear text".into());
    }
    Ok(tokens)
}

#[derive(Default)]
struct Metadata {
    name: Option<String>,
    bbox: Option<[f64; 4]>,
    matrix: Option<[f64; 6]>,
    encoding: Option<Type1Encoding>,
    paint_type: Option<u8>,
    italic_angle: Option<f64>,
    is_fixed_pitch: Option<bool>,
    rewrites: Rewrites,
}

impl Metadata {
    fn parse(clear: &[u8]) -> Result<Self, String> {
        if !clear.starts_with(b"%!") {
            return Err("Type 1 clear text must start with a PostScript %! header".into());
        }
        let tokens = tokenize(clear)?;
        if tokens.len() < 2
            || !tokens[tokens.len() - 2].word(b"currentfile")
            || !tokens[tokens.len() - 1].word(b"eexec")
            || !clear.last().is_some_and(|byte| whitespace(*byte))
        {
            return Err("Type 1 clear text must end with currentfile eexec and a delimiter".into());
        }
        let mut result = Self::default();
        // Tokens borrow from the clear text, so their addresses give their offsets.
        let offset = |bytes: &[u8]| bytes.as_ptr() as usize - clear.as_ptr() as usize;
        let mut composite_depth = 0usize;
        let mut dictionary_depth = 0usize;
        let mut font_info_begin = None;
        let mut font_info_depth = None;
        let mut font_type = None;
        let mut pos = 0usize;
        while pos < tokens.len() - 2 {
            let token = tokens[pos];
            pos += 1;
            match token.kind {
                Kind::Open(_) => {
                    composite_depth += 1;
                    continue;
                }
                Kind::Close(_) => {
                    composite_depth -= 1;
                    continue;
                }
                _ if composite_depth != 0 => continue,
                _ => {}
            }
            if token.word(b"begin") {
                dictionary_depth += 1;
                if dictionary_depth > MAX_NESTING {
                    return Err("Type 1 dictionary nesting exceeds 64 levels".into());
                }
                if font_info_begin == Some(pos - 1) {
                    font_info_depth = Some(dictionary_depth);
                }
                continue;
            }
            if token.word(b"end") {
                if font_info_depth == Some(dictionary_depth) {
                    font_info_depth = None;
                }
                dictionary_depth = dictionary_depth
                    .checked_sub(1)
                    .ok_or("unmatched end in Type 1 clear text")?;
                continue;
            }
            if token.word(b"eexec") {
                return Err("Type 1 clear text contains an earlier executable eexec".into());
            }
            if token.kind != Kind::Name {
                continue;
            }
            // FontInfo is a nested dictionary. Font-level fields inside it or
            // procedure/array data do not redefine the actual font dictionary.
            let font_level = dictionary_depth == 1;
            match token.bytes {
                b"/FontInfo" if font_level => {
                    // A computed FontInfo dictionary is left opaque. Only a
                    // directly constructed dictionary establishes this context.
                    if tokens.get(pos + 1).is_some_and(|token| token.word(b"dict")) {
                        let begin = if tokens.get(pos + 2).is_some_and(|token| token.word(b"dup")) {
                            pos + 3
                        } else {
                            pos + 2
                        };
                        if tokens.get(begin).is_some_and(|token| token.word(b"begin")) {
                            font_info_begin = Some(begin);
                        }
                    }
                }
                b"/FontName" if font_level => {
                    let value = take(&tokens, &mut pos)?;
                    let name = literal_name(value)?;
                    let start = offset(name.as_bytes());
                    result.rewrites.name = start..start + name.len();
                    let value = name.to_owned();
                    definition_end(&tokens, &mut pos)?;
                    set_once(&mut result.name, value, "FontName")?;
                }
                b"/FontBBox" if font_level => {
                    let bbox = numeric_array::<4>(&tokens, &mut pos)?;
                    definition_end(&tokens, &mut pos)?;
                    if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                        return Err("Type 1 FontBBox minimum exceeds maximum".into());
                    }
                    set_once(&mut result.bbox, bbox, "FontBBox")?;
                }
                b"/FontMatrix" if font_level => {
                    let matrix = numeric_array::<6>(&tokens, &mut pos)?;
                    definition_end(&tokens, &mut pos)?;
                    let determinant = matrix[0] * matrix[3] - matrix[1] * matrix[2];
                    if !determinant.is_finite() || determinant == 0.0 {
                        return Err("Type 1 FontMatrix is singular or exceeds numeric range".into());
                    }
                    set_once(&mut result.matrix, matrix, "FontMatrix")?;
                }
                b"/FontType" if font_level => {
                    let value = integer(take(&tokens, &mut pos)?)?;
                    definition_end(&tokens, &mut pos)?;
                    if value != 1 {
                        return Err(format!("expected Type 1 font; FontType is {value}"));
                    }
                    set_once(&mut font_type, value, "FontType")?;
                }
                b"/PaintType" if font_level => {
                    let value = integer(take(&tokens, &mut pos)?)?;
                    definition_end(&tokens, &mut pos)?;
                    if value != 0 && value != 2 {
                        return Err(format!("unsupported Type 1 PaintType {value}"));
                    }
                    set_once(&mut result.paint_type, value as u8, "PaintType")?;
                }
                b"/Encoding" if font_level => {
                    let start = pos;
                    let encoding = parse_encoding(&tokens, &mut pos)?;
                    if matches!(encoding, Type1Encoding::Custom(_)) {
                        // The parser accepted only complete assignments outside
                        // the initializer.
                        for entry in tokens[start..pos].windows(4) {
                            if entry[0].word(b"dup")
                                && entry[3].word(b"put")
                                && let Ok(code) = integer(entry[1])
                            {
                                result.rewrites.encoding.push((
                                    code as u8,
                                    offset(entry[0].bytes)..offset(entry[3].bytes) + 3,
                                ));
                            }
                        }
                    }
                    set_once(&mut result.encoding, encoding, "Encoding")?;
                }
                b"/UniqueID" if font_level => {
                    if let [value, end, ..] = tokens[pos..]
                        && value.bytes.iter().all(u8::is_ascii_digit)
                        && end.word(b"def")
                    {
                        result.rewrites.unique_id =
                            Some(offset(token.bytes)..offset(end.bytes) + 3);
                    }
                }
                b"/ItalicAngle" if font_info_depth == Some(dictionary_depth) => {
                    let value = number(take(&tokens, &mut pos)?)?;
                    definition_end(&tokens, &mut pos)?;
                    set_once(&mut result.italic_angle, value, "ItalicAngle")?;
                }
                b"/isFixedPitch" if font_info_depth == Some(dictionary_depth) => {
                    let token = take(&tokens, &mut pos)?;
                    let value = if token.word(b"true") {
                        true
                    } else if token.word(b"false") {
                        false
                    } else {
                        return Err("unsupported computed Type 1 isFixedPitch value".into());
                    };
                    definition_end(&tokens, &mut pos)?;
                    set_once(&mut result.is_fixed_pitch, value, "isFixedPitch")?;
                }
                _ => {}
            }
        }
        if dictionary_depth != 0 {
            return Err("unclosed Type 1 clear-text dictionary".into());
        }
        if font_type.is_none() {
            return Err("missing Type 1 /FontType".into());
        }
        Ok(result)
    }
}

fn take<'a>(tokens: &[Token<'a>], pos: &mut usize) -> Result<Token<'a>, String> {
    let token = tokens.get(*pos).ok_or("truncated Type 1 metadata value")?;
    *pos += 1;
    Ok(*token)
}

fn set_once<T>(slot: &mut Option<T>, value: T, name: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "duplicate Type 1 /{name} declaration is unsupported"
        ));
    }
    *slot = Some(value);
    Ok(())
}

fn literal_name(token: Token<'_>) -> Result<&str, String> {
    if token.kind != Kind::Name || token.bytes.len() <= 1 {
        return Err("expected a literal PostScript name in Type 1 metadata".into());
    }
    // ASCII was established for the complete clear-text phase before lexing.
    Ok(std::str::from_utf8(&token.bytes[1..]).unwrap())
}

fn number(token: Token<'_>) -> Result<f64, String> {
    if token.kind != Kind::Word {
        return Err("expected a literal number in Type 1 metadata".into());
    }
    let text = std::str::from_utf8(token.bytes).unwrap();
    let value = if let Some((radix, digits)) = text.split_once('#') {
        let radix = radix
            .parse::<u32>()
            .ok()
            .filter(|value| (2..=36).contains(value))
            .ok_or("invalid PostScript radix in Type 1 number")?;
        i64::from_str_radix(digits, radix)
            .map_err(|_| "invalid PostScript radix number in Type 1 metadata")? as f64
    } else {
        if text.is_empty()
            || !text.bytes().all(|byte| {
                byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.' | b'e' | b'E')
            })
        {
            return Err("unsupported computed or nonnumeric Type 1 metadata".into());
        }
        text.parse::<f64>()
            .map_err(|_| "invalid Type 1 metadata number")?
    };
    if !value.is_finite() {
        return Err("non-finite Type 1 metadata number".into());
    }
    Ok(value)
}

fn integer(token: Token<'_>) -> Result<i64, String> {
    if token.kind == Kind::Word
        && let Ok(value) = std::str::from_utf8(token.bytes).unwrap().parse::<u8>()
    {
        return Ok(i64::from(value));
    }
    let value = number(token)?;
    if value.fract() != 0.0 || value.abs() > i32::MAX as f64 {
        return Err("Type 1 metadata integer outside the supported 32-bit range".into());
    }
    Ok(value as i64)
}

fn numeric_array<const N: usize>(
    tokens: &[Token<'_>],
    pos: &mut usize,
) -> Result<[f64; N], String> {
    let start = take(tokens, pos)?;
    if !matches!(start.kind, Kind::Open(b'[' | b'{')) {
        return Err("unsupported computed Type 1 numeric array".into());
    }
    let mut values = [0.0; N];
    for value in &mut values {
        *value = number(take(tokens, pos)?)?;
    }
    if take(tokens, pos)?.kind != Kind::Close(start.bytes[0]) {
        return Err(format!("Type 1 numeric array must have exactly {N} values"));
    }
    Ok(values)
}

fn definition_end(tokens: &[Token<'_>], pos: &mut usize) -> Result<(), String> {
    let mut token = take(tokens, pos)?;
    if token.word(b"readonly") || token.word(b"noaccess") {
        token = take(tokens, pos)?;
    }
    if !token.word(b"def") {
        return Err("unsupported computed or indirect Type 1 metadata definition".into());
    }
    Ok(())
}

fn parse_encoding(tokens: &[Token<'_>], pos: &mut usize) -> Result<Type1Encoding, String> {
    let start = *pos;
    // Find this declaration's top-level def without mistaking the standard
    // initialization procedure's nested .notdef name for an assignment.
    let mut depth = 0usize;
    let mut end = None;
    for (offset, token) in tokens[start..].iter().enumerate() {
        match token.kind {
            Kind::Open(_) => depth += 1,
            Kind::Close(_) => depth -= 1,
            _ if depth == 0 && token.word(b"def") => {
                end = Some(start + offset + 1);
                break;
            }
            _ => {}
        }
    }
    let end = end.ok_or("unterminated Type 1 Encoding definition")?;
    let definition = &tokens[start..end];
    *pos = end;
    if definition
        .first()
        .is_some_and(|token| token.word(b"StandardEncoding"))
    {
        let mut cursor = 1usize;
        if definition_end(definition, &mut cursor).is_ok() && cursor == definition.len() {
            return Ok(Type1Encoding::Standard);
        }
    }
    let unknown = || {
        Type1Encoding::Unknown(
            "encoding uses executable construction outside the supported literal array grammar"
                .into(),
        )
    };
    let mut cursor = 0usize;
    let mut names = [".notdef"; 256];
    if definition
        .first()
        .is_some_and(|token| token.kind == Kind::Open(b'['))
    {
        cursor += 1;
        for name in &mut names {
            let Some(token) = definition.get(cursor) else {
                return Ok(unknown());
            };
            if token.kind != Kind::Name {
                return Ok(unknown());
            }
            *name = literal_name(*token)?;
            cursor += 1;
        }
        if definition.get(cursor).map(|token| token.kind) != Some(Kind::Close(b'[')) {
            return Ok(unknown());
        }
        cursor += 1;
    } else {
        // This exact loop initializes every entry. Arbitrary loops or a bare
        // uninitialized `256 array` cannot safely imply .notdef for other codes.
        const INITIALIZER: [&[u8]; 13] = [
            b"256",
            b"array",
            b"0",
            b"1",
            b"255",
            b"{",
            b"1",
            b"index",
            b"exch",
            b"/.notdef",
            b"put",
            b"}",
            b"for",
        ];
        let pattern = &INITIALIZER;
        if definition.len() < pattern.len()
            || !definition
                .iter()
                .zip(pattern)
                .all(|(token, bytes)| token.bytes == *bytes)
        {
            return Ok(unknown());
        }
        cursor += pattern.len();
    }
    while definition
        .get(cursor)
        .is_some_and(|token| token.word(b"dup"))
    {
        cursor += 1;
        let index = integer(take(definition, &mut cursor)?)?;
        if !(0..256).contains(&index) {
            return Err("Type 1 Encoding index outside 0..255".into());
        }
        let name_token = take(definition, &mut cursor)?;
        if name_token.kind != Kind::Name {
            return Ok(unknown());
        }
        let name = literal_name(name_token)?;
        if !take(definition, &mut cursor)?.word(b"put") {
            return Ok(unknown());
        }
        names[index as usize] = name;
    }
    let mut tail = cursor;
    if definition_end(definition, &mut tail).is_err() || tail != definition.len() {
        return Ok(unknown());
    }
    Ok(Type1Encoding::Custom(Box::new(names.map(str::to_owned))))
}

fn validate_trailer(trailer: &[u8]) -> Result<(), String> {
    let mut pos = 0usize;
    while let Some(byte) = trailer.get(pos) {
        if *byte != b'0' && !whitespace(*byte) {
            break;
        }
        pos += 1;
    }
    // Real Type 1 programs predate the 512-zero padding recommendation and can
    // contain shorter runs while still ending in a valid cleartomark trailer.
    let tokens = tokenize(&trailer[pos..])?;
    if !tokens
        .first()
        .is_some_and(|token| token.word(b"cleartomark"))
    {
        return Err("Type 1 PFB trailer is missing cleartomark".into());
    }
    // Keep restore wrappers and other real trailer code verbatim. The lexer
    // checks its structure, but does not claim to execute or validate PostScript.
    Ok(())
}
