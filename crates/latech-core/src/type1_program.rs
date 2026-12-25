//! Bounded Adobe Type 1 decryption and exact, unhinted cubic design geometry.

use super::{Kind, Token, Type1Encoding, Type1Font, delimiter, tokenize, whitespace};
use crate::font_outline::{
    Affine, GlyphContour, GlyphOutline, GlyphPoint, RasterGlyph, RasterOptions, prepare_outline,
    rasterize_edges,
};
use crate::glyph_raster::RasterBudget;
use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;

const MAX_ENTRIES: usize = 65_536;
const MAX_OPERATIONS: usize = 1_000_000;
const MAX_SEGMENTS: usize = 262_144;
const MAX_COORD: f64 = 16_777_216.0;

/// Exact Type 1 path commands in character coordinates, with y increasing up.
pub use crate::font_outline::CubicPathCommand as Type1PathCommand;

/// Unhinted geometry. FontMatrix has deliberately not been applied.
#[derive(Clone, Debug)]
pub struct Type1Outline {
    pub commands: Vec<Type1PathCommand>,
    pub sidebearing: [f64; 2],
    pub advance: [f64; 2],
    /// Control-point bounds, enclosing every cubic; empty outlines have zero bounds.
    pub bounds: [f64; 4],
    /// Zero fills; two strokes. Callers must not silently fill a stroked font.
    pub paint_type: u8,
}

impl Type1Outline {
    /// Exact SVG commands. The caller applies FontMatrix, flips y, and selects
    /// fill or stroke according to paint_type. No hinting is applied.
    pub fn svg_path(&self) -> String {
        let mut result = String::new();
        for command in &self.commands {
            match command {
                Type1PathCommand::Move(p) => {
                    let _ = write!(result, "M{} {}", p[0], p[1]);
                }
                Type1PathCommand::Line(p) => {
                    let _ = write!(result, "L{} {}", p[0], p[1]);
                }
                Type1PathCommand::Curve(a, b, c) => {
                    let _ = write!(
                        result,
                        "C{} {} {} {} {} {}",
                        a[0], a[1], b[0], b[1], c[0], c[1]
                    );
                }
                Type1PathCommand::Close => result.push('Z'),
            }
        }
        result
    }
}

/// An index into one decrypted private section. Charstrings stay encrypted
/// until a glyph needs them, so a program costs one buffer however many glyphs
/// it defines. Parsing follows the restricted font organization in Adobe
/// Type 1 chapter 10, not arbitrary executable PostScript.
#[derive(Clone, Debug)]
pub struct Type1Program {
    /// The eexec section after its four random bytes.
    private: Vec<u8>,
    glyphs: GlyphTable,
    subrs: Vec<Option<Entry>>,
    layout: Layout,
    len_iv: i32,
    matrix: [f64; 6],
    encoding: Type1Encoding,
    paint_type: u8,
}

/// Byte offsets into the private section. A definition runs from its name or
/// `dup` to the next token, enclosing the payload.
#[derive(Clone, Copy, Debug)]
struct Entry {
    start: u32,
    data: u32,
    data_end: u32,
    end: u32,
}

impl Entry {
    fn payload(self) -> Range<usize> {
        self.data as usize..self.data_end as usize
    }
}

/// The parts of the private section that a subset rewrites.
#[derive(Clone, Debug, Default)]
struct Layout {
    lead: [u8; 4],
    unique_id: Option<Range<usize>>,
    subrs: Option<Section>,
    glyphs: Section,
    /// The binary read operator of the first subroutine.
    read: Range<usize>,
    /// The end of `closefile`.
    end: usize,
}

#[derive(Clone, Debug, Default)]
struct Section {
    count: Range<usize>,
    entries: Range<usize>,
}

/// Definitions in program order, found by name through open addressing.
#[derive(Clone, Debug, Default)]
struct GlyphTable {
    entries: Vec<Glyph>,
    slots: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    name_end: u32,
    entry: Entry,
}

impl Glyph {
    /// The name after its slash.
    fn name(self, private: &[u8]) -> &[u8] {
        &private[self.entry.start as usize + 1..self.name_end as usize]
    }
}

impl GlyphTable {
    fn slot(&self, private: &[u8], name: &[u8]) -> Result<usize, usize> {
        let mask = self.slots.len() - 1;
        let hash = name.iter().fold(0x811c_9dc5_u32, |hash, &byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        let mut slot = (hash ^ (hash >> 15)) as usize & mask;
        loop {
            match self.slots[slot] {
                0 => return Err(slot),
                index if self.entries[index as usize - 1].name(private) == name => {
                    return Ok(index as usize - 1);
                }
                _ => slot = (slot + 1) & mask,
            }
        }
    }

    /// Returns whether the name was new.
    fn insert(&mut self, private: &[u8], glyph: Glyph) -> bool {
        if (self.entries.len() + 1) * 2 > self.slots.len() {
            self.slots = vec![0; (self.slots.len() * 2).max(256)];
            for index in 0..self.entries.len() {
                let slot = self.slot(private, self.entries[index].name(private));
                self.slots[slot.unwrap_or_else(|vacant| vacant)] = index as u32 + 1;
            }
        }
        let Err(slot) = self.slot(private, glyph.name(private)) else {
            return false;
        };
        self.entries.push(glyph);
        self.slots[slot] = self.entries.len() as u32;
        true
    }

    fn find(&self, private: &[u8], name: &str) -> Option<usize> {
        if self.entries.is_empty() {
            return None;
        }
        self.slot(private, name.as_bytes()).ok()
    }
}

/// The definitions executed for a set of glyphs, including composite parts.
#[derive(Clone, Debug)]
pub struct Type1Usage {
    glyphs: Vec<bool>,
    subrs: Vec<bool>,
}

/// A program restricted to selected glyphs, laid out like `program_bytes`.
/// Its trailer is empty, which PDF permits.
#[derive(Clone, Debug)]
pub struct Type1Subset {
    pub bytes: Vec<u8>,
    pub clear_len: usize,
    /// `ABCDEF+Name`, as in the rewritten program.
    pub postscript_name: String,
}

const MUL: u16 = 52845;
const ADD: u16 = 22719;

/// Append the ciphertext of these bytes, continuing from the given state.
fn encrypt(output: &mut Vec<u8>, bytes: &[u8], mut state: u16) -> u16 {
    output.extend(bytes.iter().map(|&byte| {
        let cipher = byte ^ (state >> 8) as u8;
        state = state
            .wrapping_add(u16::from(cipher))
            .wrapping_mul(MUL)
            .wrapping_add(ADD);
        cipher
    }));
    state
}

fn decrypt(bytes: &[u8], seed: u16, skip: usize) -> Result<Vec<u8>, String> {
    let mut result = Vec::new();
    decrypt_into(bytes, seed, skip, &mut result)?;
    Ok(result)
}

fn decrypt_into(bytes: &[u8], seed: u16, skip: usize, result: &mut Vec<u8>) -> Result<(), String> {
    let (prefix, payload) = bytes
        .split_at_checked(skip)
        .ok_or("truncated Type 1 encrypted prefix")?;
    result
        .try_reserve_exact(payload.len())
        .map_err(|_| "unable to allocate decrypted Type 1 program")?;
    let mut state = seed;
    for &byte in prefix {
        state = state
            .wrapping_add(u16::from(byte))
            .wrapping_mul(MUL)
            .wrapping_add(ADD);
    }
    let (pairs, tail) = payload.as_chunks::<2>();
    for &[a, b] in pairs {
        let start = state.wrapping_add(u16::from(a));
        let next = start.wrapping_mul(MUL).wrapping_add(ADD);
        // Expand the second update so the next pair need not wait for both multiplies.
        let offset = ADD
            .wrapping_add(u16::from(b))
            .wrapping_mul(MUL)
            .wrapping_add(ADD);
        let mask = (state >> 8) | (next & 0xff00);
        result.extend_from_slice(&(u16::from_le_bytes([a, b]) ^ mask).to_le_bytes());
        state = start
            .wrapping_mul(MUL.wrapping_mul(MUL))
            .wrapping_add(offset);
    }
    if let [last] = tail {
        result.push(last ^ (state >> 8) as u8);
    }
    Ok(())
}

/// Streaming scanner: binary RD blocks never enter the PostScript tokenizer.
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    tokens: usize,
    /// The operator of the latest binary block.
    last_read: Range<usize>,
}
impl<'a> Reader<'a> {
    fn charge_token(&mut self) -> Result<(), String> {
        self.tokens += 1;
        if self.tokens > 262_144 {
            return Err("Type 1 private dictionary token limit exceeded".into());
        }
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Token<'a>>, String> {
        loop {
            while self.bytes.get(self.pos).is_some_and(|b| whitespace(*b)) {
                self.pos += 1;
            }
            if self.bytes.get(self.pos) != Some(&b'%') {
                break;
            }
            while self
                .bytes
                .get(self.pos)
                .is_some_and(|b| !matches!(b, b'\n' | b'\r'))
            {
                self.pos += 1;
            }
        }
        let Some(&first) = self.bytes.get(self.pos) else {
            return Ok(None);
        };
        self.charge_token()?;
        let start = self.pos;
        self.pos += 1;
        // Composite objects are returned whole, preventing names in procedures,
        // arrays, strings or literal dictionaries from becoming declarations.
        let kind = if matches!(first, b'{' | b'[' | b'(' | b'<') {
            let mut stack = vec![first];
            if first == b'<' && self.bytes.get(self.pos) == Some(&b'<') {
                self.pos += 1;
            }
            let mut string_depth = usize::from(first == b'(');
            while !stack.is_empty() {
                let b = *self
                    .bytes
                    .get(self.pos)
                    .ok_or("unterminated Type 1 private object")?;
                self.pos += 1;
                if string_depth > 0 {
                    if b == b'\\' {
                        self.pos += 1;
                        if self.pos > self.bytes.len() {
                            return Err("truncated Type 1 string escape".into());
                        }
                    } else if b == b'(' {
                        string_depth += 1;
                    } else if b == b')' {
                        string_depth -= 1;
                        if string_depth == 0 {
                            stack.pop();
                        }
                    }
                } else if b == b'%' {
                    while self
                        .bytes
                        .get(self.pos)
                        .is_some_and(|b| !matches!(b, b'\n' | b'\r'))
                    {
                        self.pos += 1;
                    }
                } else if b == b'(' {
                    stack.push(b);
                    string_depth = 1;
                } else if matches!(b, b'{' | b'[' | b'<') {
                    stack.push(b);
                    if b == b'<' && self.bytes.get(self.pos) == Some(&b'<') {
                        self.pos += 1;
                    }
                } else if matches!(b, b'}' | b']' | b'>') {
                    let open = match b {
                        b'}' => b'{',
                        b']' => b'[',
                        _ => b'<',
                    };
                    if stack.pop() != Some(open) {
                        return Err("unmatched Type 1 private object delimiter".into());
                    }
                    if b == b'>' && self.bytes.get(self.pos) == Some(&b'>') {
                        self.pos += 1;
                    }
                }
                if stack.len() > 64 || string_depth > 64 {
                    return Err("Type 1 private nesting limit exceeded".into());
                }
            }
            // Validate the entire lexical object with the common metadata lexer.
            tokenize(&self.bytes[start..self.pos])?;
            Kind::String
        } else if first == b'/' {
            while self.bytes.get(self.pos).is_some_and(|b| !delimiter(*b)) {
                self.pos += 1;
            }
            Kind::Name
        } else {
            if matches!(first, b'}' | b']' | b')' | b'>') {
                return Err("unexpected Type 1 private delimiter".into());
            }
            while self.bytes.get(self.pos).is_some_and(|b| !delimiter(*b)) {
                self.pos += 1;
            }
            Kind::Word
        };
        if self.pos - start > 65_535 {
            return Err("Type 1 private token exceeds 65535 bytes".into());
        }
        Ok(Some(Token {
            kind,
            bytes: &self.bytes[start..self.pos],
        }))
    }
    fn required(&mut self) -> Result<Token<'a>, String> {
        self.next()?
            .ok_or_else(|| "truncated Type 1 private dictionary".into())
    }
    fn word(&mut self, expected: &[u8]) -> Result<(), String> {
        if !self.required()?.word(expected) {
            return Err(format!(
                "unsupported Type 1 private syntax: expected {}",
                String::from_utf8_lossy(expected)
            ));
        }
        Ok(())
    }
    fn integer(&mut self) -> Result<i32, String> {
        let token = self.required()?;
        if token.kind != Kind::Word {
            return Err("Type 1 private integer required".into());
        }
        // Unsigned literals up to nine digits cannot overflow i32.
        if token.bytes.len() <= 9 && token.bytes[0].is_ascii_digit() {
            let mut n = 0;
            for &byte in token.bytes {
                let digit = byte.wrapping_sub(b'0');
                if digit > 9 {
                    return Err("Type 1 private literal integer required".into());
                }
                n = n * 10 + i32::from(digit);
            }
            return Ok(n);
        }
        std::str::from_utf8(token.bytes)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| "Type 1 private literal integer required".into())
    }
    fn located_integer(&mut self) -> Result<(i32, Range<usize>), String> {
        let value = self.integer()?;
        let start = self.bytes[..self.pos]
            .iter()
            .rposition(|&byte| delimiter(byte))
            .map_or(0, |at| at + 1);
        Ok((value, start..self.pos))
    }
    /// Locate a charstring that is long enough to hold its random prefix.
    fn binary(&mut self, length: i32, len_iv: i32, rd: &[Vec<u8>]) -> Result<Range<usize>, String> {
        let length = usize::try_from(length)
            .ok()
            .filter(|n| *n <= 65_535)
            .ok_or("Type 1 charstring length outside 0..65535")?;
        let token = self.required()?;
        if !rd.iter().any(|name| token.word(name)) {
            return Err("unsupported Type 1 binary read procedure".into());
        }
        self.last_read = self.pos - token.bytes.len()..self.pos;
        if !self.bytes.get(self.pos).is_some_and(|b| whitespace(*b)) {
            return Err("missing Type 1 RD delimiter".into());
        }
        // PostScript treats CRLF as one end-of-line character. Other leading
        // binary whitespace belongs to the payload and must not be skipped.
        let cr = self.bytes[self.pos] == b'\r';
        self.pos += 1;
        if cr && self.bytes.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
        }
        let end = self
            .pos
            .checked_add(length)
            .ok_or("Type 1 binary range overflow")?;
        let start = self.pos;
        if end > self.bytes.len() {
            return Err("truncated Type 1 binary charstring".into());
        }
        if length < usize::try_from(len_iv).unwrap_or(0) {
            return Err("truncated Type 1 encrypted prefix".into());
        }
        self.pos = end;
        Ok(start..end)
    }

    fn finish_assignment(
        &mut self,
        token: Token<'_>,
        aliases: &[Vec<u8>],
        operation: &[u8],
    ) -> Result<(), String> {
        if token.word(b"readonly") || token.word(b"noaccess") {
            return self.word(operation);
        }
        if aliases.iter().any(|name| token.word(name)) {
            return Ok(());
        }
        Err("unsupported Type 1 dictionary/array assignment procedure".into())
    }

    fn procedure_definition(&mut self, operation: &[u8]) -> Result<(), String> {
        for _ in 0..5 {
            let next = self.required()?;
            if next.word(operation) {
                return Ok(());
            }
            if !next.word(b"bind")
                && !next.word(b"executeonly")
                && !next.word(b"readonly")
                && !next.word(b"noaccess")
            {
                break;
            }
        }
        Err("unsupported Type 1 binary procedure definition".into())
    }
}

impl Type1Program {
    pub(super) fn decode(font: &Type1Font) -> Result<Self, String> {
        let mut bytes = decrypt(
            &font.program[font.clear_len..font.clear_len + font.encrypted_len],
            55665,
            0,
        )?;
        let mut layout = Layout::default();
        layout
            .lead
            .copy_from_slice(bytes.get(..4).ok_or("truncated Type 1 encrypted prefix")?);
        bytes.drain(..4);
        let mut r = Reader {
            bytes: &bytes,
            pos: 0,
            tokens: 0,
            last_read: 0..0,
        };
        let mut subrs = None;
        let mut glyphs = None;
        let mut len_iv = 4;
        let mut private = false;
        let mut closed = false;
        let mut rd = Vec::<Vec<u8>>::new();
        let mut nd = vec![b"def".to_vec()];
        let mut np = vec![b"put".to_vec()];
        let mut userdict = false;
        while let Some(token) = r.next()? {
            // Some PFBs (including Bitstream Charter) install the binary
            // helpers in userdict before opening /Private. The name must
            // immediately follow userdict and the assignment must end in put.
            let user_assignment = userdict;
            userdict = !private && token.word(b"userdict");
            if token.word(b"closefile") {
                closed = true;
                layout.end = r.pos;
                break;
            }
            if token.word(b"hires") || (private && token.word(b"FontDirectory")) {
                return Err("synthetic or hybrid Type 1 programs are unsupported".into());
            }
            if token.kind != Kind::Name {
                continue;
            }
            match token.bytes {
                b"/Private" => {
                    if private {
                        return Err("multiple Type 1 Private dictionaries are unsupported".into());
                    }
                    private = true;
                }
                b"/lenIV" if private => {
                    if subrs.is_some() || glyphs.is_some() {
                        return Err("Type 1 lenIV must precede binary entries".into());
                    }
                    len_iv = r.integer()?;
                    if !(-1..=255).contains(&len_iv) {
                        return Err("Type 1 lenIV outside -1..255".into());
                    }
                    r.word(b"def")?;
                }
                b"/Subrs" if private => {
                    if subrs.is_some() || glyphs.is_some() {
                        return Err("duplicate or reordered Type 1 Subrs array".into());
                    }
                    let (count, count_range) = r.located_integer()?;
                    let count = usize::try_from(count)
                        .ok()
                        .filter(|n| *n <= MAX_ENTRIES)
                        .ok_or("Type 1 Subrs count limit exceeded")?;
                    r.word(b"array")?;
                    let mut entries = vec![None; count];
                    let mut first = None;
                    let mut end;
                    loop {
                        let next = r.required()?;
                        let start = r.pos - next.bytes.len();
                        end = start;
                        if !next.word(b"dup") {
                            r.finish_assignment(next, &nd, b"def")?;
                            break;
                        }
                        let index = usize::try_from(r.integer()?)
                            .ok()
                            .filter(|n| *n < count)
                            .ok_or("Type 1 Subrs index outside array")?;
                        let length = r.integer()?;
                        let data = r.binary(length, len_iv, &rd)?;
                        if entries[index].is_some() {
                            return Err("duplicate Type 1 Subrs definition".into());
                        }
                        if first.is_none() {
                            first = Some(start);
                            layout.read = r.last_read.clone();
                        }
                        let finish = r.required()?;
                        r.finish_assignment(finish, &np, b"put")?;
                        entries[index] = Some(Entry {
                            start: start as u32,
                            data: data.start as u32,
                            data_end: data.end as u32,
                            end: r.pos as u32,
                        });
                    }
                    layout.subrs = Some(Section {
                        count: count_range,
                        entries: first.unwrap_or(end)..end,
                    });
                    subrs = Some(entries);
                }
                b"/CharStrings" if private => {
                    if glyphs.is_some() {
                        return Err("duplicate Type 1 CharStrings dictionary".into());
                    }
                    let (capacity, count_range) = r.located_integer()?;
                    let capacity = usize::try_from(capacity)
                        .ok()
                        .filter(|n| *n <= MAX_ENTRIES)
                        .ok_or("Type 1 CharStrings count limit exceeded")?;
                    r.word(b"dict")?;
                    let next = r.required()?;
                    if next.word(b"dup") {
                        r.word(b"begin")?;
                    } else if !next.word(b"begin") {
                        return Err("unsupported Type 1 CharStrings dictionary construction".into());
                    }
                    let mut entries = GlyphTable::default();
                    let mut first = None;
                    let mut end;
                    loop {
                        let name = r.required()?;
                        let start = r.pos - name.bytes.len();
                        end = start;
                        if name.word(b"end") {
                            break;
                        }
                        if name.kind != Kind::Name || name.bytes.len() < 2 || !name.bytes.is_ascii()
                        {
                            return Err("literal Type 1 glyph name required".into());
                        }
                        first.get_or_insert(start);
                        let name_end = r.pos as u32;
                        let length = r.integer()?;
                        let data = r.binary(length, len_iv, &rd)?;
                        let finish = r.required()?;
                        r.finish_assignment(finish, &nd, b"def")?;
                        let entry = Entry {
                            start: start as u32,
                            data: data.start as u32,
                            data_end: data.end as u32,
                            end: r.pos as u32,
                        };
                        if !entries.insert(&bytes, Glyph { name_end, entry }) {
                            return Err("duplicate Type 1 glyph definition".into());
                        }
                        if entries.entries.len() > capacity {
                            return Err(
                                "Type 1 CharStrings count exceeds declared dictionary capacity"
                                    .into(),
                            );
                        }
                    }
                    layout.glyphs = Section {
                        count: count_range,
                        entries: first.unwrap_or(end)..end,
                    };
                    glyphs = Some(entries);
                }
                _ if private || user_assignment => {
                    let operation: &[u8] = if private { b"def" } else { b"put" };
                    // Recognize binary I/O aliases by procedure contents, not by
                    // a guessed conventional name. Custom executable readers fail.
                    let checkpoint = r.pos;
                    let look = r.required()?;
                    if token.bytes == b"/UniqueID" && private {
                        // `/UniqueID number def` is a definition a subset must drop.
                        let start = checkpoint - token.bytes.len();
                        let after = r.pos;
                        if look.bytes.iter().all(u8::is_ascii_digit) && r.required()?.word(b"def") {
                            layout.unique_id = Some(start..r.pos);
                        }
                        r.pos = after;
                    }
                    if look.kind == Kind::String && look.bytes.starts_with(b"{") {
                        let body = tokenize(&look.bytes[1..look.bytes.len() - 1])?;
                        let words = body.iter().map(|t| t.bytes).collect::<Vec<_>>();
                        if words
                            == [
                                b"string".as_slice(),
                                b"currentfile",
                                b"exch",
                                b"readstring",
                                b"pop",
                            ]
                        {
                            r.procedure_definition(operation)?;
                            rd.push(token.bytes[1..].to_vec());
                        } else if words == [b"noaccess".as_slice(), b"def"]
                            || words == [b"def".as_slice()]
                        {
                            r.procedure_definition(operation)?;
                            nd.push(token.bytes[1..].to_vec());
                        } else if words == [b"noaccess".as_slice(), b"put"]
                            || words == [b"put".as_slice()]
                        {
                            r.procedure_definition(operation)?;
                            np.push(token.bytes[1..].to_vec());
                        }
                    } else if look.kind == Kind::String {
                        // This composite cannot be a declaration. Charge the second
                        // read as before without scanning and validating it again.
                        r.charge_token()?;
                    } else {
                        r.pos = checkpoint;
                    }
                }
                _ => {}
            }
        }
        if !closed {
            return Err("missing Type 1 encrypted closefile".into());
        }
        let glyphs = glyphs.ok_or("missing Type 1 CharStrings dictionary")?;
        if glyphs.find(&bytes, ".notdef").is_none() {
            return Err("Type 1 CharStrings lacks .notdef".into());
        }
        Ok(Self {
            glyphs,
            subrs: subrs.unwrap_or_default(),
            layout,
            len_iv,
            private: bytes,
            matrix: font.font_matrix,
            encoding: font.encoding.clone(),
            paint_type: font.paint_type,
        })
    }

    /// Glyph names in byte order.
    pub fn glyph_names(&self) -> impl ExactSizeIterator<Item = &str> {
        let mut names = self
            .glyphs
            .entries
            .iter()
            .map(|glyph| {
                std::str::from_utf8(glyph.name(&self.private)).expect("checked ASCII glyph name")
            })
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.into_iter()
    }
    pub fn font_matrix(&self) -> [f64; 6] {
        self.matrix
    }
    pub fn encoding(&self) -> &Type1Encoding {
        &self.encoding
    }

    /// Decode one named glyph. Missing names are errors, never implicit .notdef.
    /// Hint and flex grid fitting is deferred; exact design curves are returned.
    pub fn outline(&self, name: &str) -> Result<Type1Outline, String> {
        let mut budget = MAX_OPERATIONS;
        self.outline_inner(name, &mut Vec::new(), &mut budget, None)
    }

    /// An empty selection for `outline_used` and `subset`.
    pub fn usage(&self) -> Type1Usage {
        Type1Usage {
            glyphs: vec![false; self.glyphs.entries.len()],
            subrs: vec![false; self.subrs.len()],
        }
    }

    /// Decode one glyph and record every definition it executes.
    pub fn outline_used(&self, name: &str, usage: &mut Type1Usage) -> Result<Type1Outline, String> {
        let mut budget = MAX_OPERATIONS;
        self.outline_inner(name, &mut Vec::new(), &mut budget, Some(usage))
    }

    /// Rewrite the font with only the recorded glyphs and subroutines. Kept
    /// definitions are copied byte for byte, so their hinted shapes are unchanged.
    pub fn subset(&self, font: &Type1Font, usage: &Type1Usage) -> Type1Subset {
        let notdef = self.glyphs.find(&self.private, ".notdef");
        let kept = |index: usize| usage.glyphs[index] || Some(index) == notdef;
        let names = || {
            self.glyphs
                .entries
                .iter()
                .enumerate()
                .filter(|&(index, _)| kept(index))
                .map(|(_, glyph)| glyph.name(&self.private))
        };
        let postscript_name = format!(
            "{}+{}",
            subset_tag(font.postscript_name.as_bytes(), names()),
            font.postscript_name
        );

        let mut bytes = Vec::with_capacity(font.clear_len + 4096);
        font.write_subset_clear(&postscript_name, &mut bytes, |name| {
            self.glyphs.find(&self.private, name).is_some_and(kept)
        });
        let clear_len = bytes.len();

        let mut plain = Vec::with_capacity(16 * 1024);
        plain.extend_from_slice(&self.layout.lead);
        let mut from = 0;
        let mut copy_until = |plain: &mut Vec<u8>, end: usize, next: usize| {
            match &self.layout.unique_id {
                Some(id) if from <= id.start && id.end <= end => {
                    plain.extend_from_slice(&self.private[from..id.start]);
                    plain.extend_from_slice(&self.private[id.end..end]);
                }
                _ => plain.extend_from_slice(&self.private[from..end]),
            }
            from = next;
        };
        if let Some(section) = &self.layout.subrs {
            // Every interpreter may call the four standard subroutines, for
            // example 3 when it does not replace hints.
            let used = |index: usize| index < 4 || usage.subrs[index];
            let count = (0..self.subrs.len())
                .rev()
                .find(|&index| used(index) && self.subrs[index].is_some())
                .map_or(0, |last| last + 1);
            copy_until(&mut plain, section.count.start, section.count.end);
            let _ = write!(AsciiWriter(&mut plain), "{count}");
            copy_until(&mut plain, section.entries.start, section.entries.end);
            let unused = self.return_charstring();
            for (index, entry) in self.subrs[..count].iter().enumerate() {
                let Some(entry) = *entry else { continue };
                if used(index) {
                    plain
                        .extend_from_slice(&self.private[entry.start as usize..entry.end as usize]);
                } else {
                    // Readers can require a dense array, so keep the index.
                    let _ = write!(AsciiWriter(&mut plain), "dup {index} {} ", unused.len());
                    plain.extend_from_slice(&self.private[self.layout.read.clone()]);
                    plain.push(b' ');
                    plain.extend_from_slice(&unused);
                    plain.extend_from_slice(
                        &self.private[entry.data_end as usize..entry.end as usize],
                    );
                }
                plain.push(b'\n');
            }
        }
        let section = &self.layout.glyphs;
        copy_until(&mut plain, section.count.start, section.count.end);
        let _ = write!(AsciiWriter(&mut plain), "{}", names().count());
        copy_until(&mut plain, section.entries.start, section.entries.end);
        for (index, glyph) in self.glyphs.entries.iter().enumerate() {
            if kept(index) {
                let entry = glyph.entry;
                plain.extend_from_slice(&self.private[entry.start as usize..entry.end as usize]);
                plain.push(b'\n');
            }
        }
        copy_until(&mut plain, self.layout.end, self.layout.end);
        plain.push(b'\n');
        bytes.reserve_exact(plain.len());
        encrypt(&mut bytes, &plain, 55665);
        Type1Subset {
            bytes,
            clear_len,
            postscript_name,
        }
    }

    fn return_charstring(&self) -> Vec<u8> {
        const RETURN: u8 = 11;
        if self.len_iv < 0 {
            return vec![RETURN];
        }
        let mut result = Vec::new();
        let state = encrypt(&mut result, &vec![0; self.len_iv as usize], 4330);
        encrypt(&mut result, &[RETURN], state);
        result
    }

    /// Unhinted native coverage, with FontMatrix applied at pixels_per_em.
    /// Cubics are subdivided in pixel space with a <=0.05 pixel control-hull
    /// distance from each chord. PaintType 2 and vertical advances are explicit
    /// errors until the raster API can represent their complete semantics.
    pub fn rasterize(&self, name: &str, options: RasterOptions) -> Result<RasterGlyph, String> {
        if !options.pixels_per_em.is_finite() || !(0.25..=4096.0).contains(&options.pixels_per_em) {
            return Err("raster pixels per em must be finite and between 0.25 and 4096".into());
        }
        if !(1..=16).contains(&options.subpixel_rows) {
            return Err("raster subpixel rows must be between 1 and 16".into());
        }
        if self.paint_type != 0 {
            return Err("Type 1 stroked PaintType 2 rasterization is unsupported".into());
        }
        let outline = self.outline(name)?;
        let matrix = self.matrix;
        let scale = f64::from(options.pixels_per_em);
        let advance = [
            (matrix[0] * outline.advance[0] + matrix[2] * outline.advance[1]) * scale,
            (matrix[1] * outline.advance[0] + matrix[3] * outline.advance[1]) * scale,
        ];
        if advance[1] != 0.0 {
            return Err("Type 1 vertical raster advance is unsupported".into());
        }
        let transform = |p: [f64; 2]| -> Result<[f64; 2], String> {
            let p = [
                (matrix[0] * p[0] + matrix[2] * p[1] + matrix[4]) * scale,
                -(matrix[1] * p[0] + matrix[3] * p[1] + matrix[5]) * scale,
            ];
            check_point(p)?;
            Ok(p)
        };
        let mut contours = Vec::new();
        let mut points = Vec::new();
        let mut current = [0.0; 2];
        let mut point_budget = MAX_SEGMENTS;
        for command in outline.commands {
            match command {
                Type1PathCommand::Move(p) => {
                    if !points.is_empty() {
                        contours.push(GlyphContour {
                            points: std::mem::take(&mut points),
                        });
                    }
                    current = transform(p)?;
                    append_point(&mut points, current, &mut point_budget)?;
                }
                Type1PathCommand::Line(p) => {
                    current = transform(p)?;
                    append_point(&mut points, current, &mut point_budget)?;
                }
                Type1PathCommand::Curve(a, b, c) => {
                    let a = transform(a)?;
                    let b = transform(b)?;
                    let c = transform(c)?;
                    flatten_cubic(&mut points, [current, a, b, c], 0, &mut point_budget)?;
                    current = c;
                }
                Type1PathCommand::Close => {
                    if !points.is_empty() {
                        contours.push(GlyphContour {
                            points: std::mem::take(&mut points),
                        });
                    }
                }
            }
            if contours.len() > 16_384 {
                return Err("Type 1 raster contour limit exceeded".into());
            }
        }
        if !points.is_empty() {
            contours.push(GlyphContour { points });
        }
        let geometry = GlyphOutline::from_contours(contours, advance[0] as f32)?;
        let mut budget = RasterBudget::new(64_000_000);
        let mut edges = Vec::new();
        let bounds = prepare_outline(
            &geometry,
            Affine {
                xx: 1.0,
                xy: 0.0,
                yx: 0.0,
                yy: 1.0,
                dx: 0.0,
                dy: 0.0,
            },
            0.0,
            &mut budget,
            &mut edges,
        )?;
        if edges.is_empty() {
            return Ok(RasterGlyph {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance: advance[0] as f32,
                rgba: Vec::new(),
            });
        }
        let mut raster = rasterize_edges(&edges, bounds, options, &mut budget)?;
        raster.advance = advance[0] as f32;
        Ok(raster)
    }
    fn outline_inner<'a>(
        &self,
        name: &'a str,
        parents: &mut Vec<&'a str>,
        budget: &mut usize,
        mut usage: Option<&mut Type1Usage>,
    ) -> Result<Type1Outline, String> {
        if parents.len() >= 32 || parents.contains(&name) {
            return Err("cyclic or excessively nested Type 1 seac glyph".into());
        }
        let index = self
            .glyphs
            .find(&self.private, name)
            .ok_or_else(|| format!("missing Type 1 glyph {name}"))?;
        if let Some(usage) = &mut usage {
            usage.glyphs[index] = true;
        }
        let bytes = self.charstring(self.glyphs.entries[index].entry)?;
        let mut exec = Executor::new(self.paint_type, bytes.len());
        exec.run(
            self,
            &bytes,
            0,
            budget,
            &mut Operands::default(),
            usage.as_mut().map(|usage| &mut *usage.subrs),
        )?;
        if !exec.ended {
            return Err("Type 1 glyph lacks endchar or seac".into());
        }
        if let Some([asb, adx, ady, bchar, achar]) = exec.composite {
            if !exec.outline.commands.is_empty() {
                return Err("Type 1 seac after an existing path is unsupported".into());
            }
            let base = standard_name(integer(bchar, 255)? as u8)
                .ok_or("undefined Type 1 seac base StandardEncoding code")?;
            let accent = standard_name(integer(achar, 255)? as u8)
                .ok_or("undefined Type 1 seac accent StandardEncoding code")?;
            parents.push(name);
            let base = self.outline_inner(base, parents, budget, usage.as_deref_mut())?;
            let accent = self.outline_inner(accent, parents, budget, usage)?;
            parents.pop();
            exec.outline.commands = base.commands;
            let delta = [exec.outline.sidebearing[0] + adx - asb, ady];
            for command in accent.commands {
                exec.push(translate(command, delta))?;
            }
        }
        exec.outline.bounds = path_bounds(&exec.outline.commands);
        Ok(exec.outline)
    }

    fn charstring(&self, entry: Entry) -> Result<Cow<'_, [u8]>, String> {
        let data = &self.private[entry.payload()];
        if self.len_iv < 0 {
            Ok(Cow::Borrowed(data))
        } else {
            decrypt(data, 4330, self.len_iv as usize).map(Cow::Owned)
        }
    }
}

struct AsciiWriter<'a>(&'a mut Vec<u8>);

impl Write for AsciiWriter<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

/// Six letters that depend only on the font and its kept glyphs.
fn subset_tag<'a>(font: &'a [u8], names: impl Iterator<Item = &'a [u8]>) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for part in std::iter::once(font).chain(names) {
        for &byte in part.iter().chain(b"/") {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    hash ^= hash >> 32;
    (0..6)
        .map(|_| {
            let letter = char::from(b'A' + (hash % 26) as u8);
            hash /= 26;
            letter
        })
        .collect()
}

fn append_point(
    points: &mut Vec<GlyphPoint>,
    p: [f64; 2],
    budget: &mut usize,
) -> Result<(), String> {
    *budget = budget
        .checked_sub(1)
        .ok_or("Type 1 raster point limit exceeded")?;
    let x = p[0] as f32;
    let y = p[1] as f32;
    if (f64::from(x) - p[0]).abs() > 0.005 || (f64::from(y) - p[1]).abs() > 0.005 {
        return Err("Type 1 raster coordinate precision exceeds the flattening tolerance".into());
    }
    points.push(GlyphPoint {
        x,
        y,
        on_curve: true,
    });
    Ok(())
}

fn flatten_cubic(
    points: &mut Vec<GlyphPoint>,
    p: [[f64; 2]; 4],
    depth: usize,
    budget: &mut usize,
) -> Result<(), String> {
    // Each Bezier lies within its control hull. Requiring both controls to be
    // within 0.05 pixels of the finite chord bounds the curve-to-chord error,
    // including reversals and coincident endpoints that a line-only test misses.
    let distance = |q: [f64; 2]| {
        let d = [p[3][0] - p[0][0], p[3][1] - p[0][1]];
        let length = d[0] * d[0] + d[1] * d[1];
        let t = if length == 0.0 {
            0.0
        } else {
            ((q[0] - p[0][0]) * d[0] + (q[1] - p[0][1]) * d[1]) / length
        }
        .clamp(0.0, 1.0);
        let dx = q[0] - p[0][0] - t * d[0];
        let dy = q[1] - p[0][1] - t * d[1];
        dx * dx + dy * dy
    };
    if distance(p[1]) <= 0.0025 && distance(p[2]) <= 0.0025 {
        return append_point(points, p[3], budget);
    }
    if depth >= 24 {
        return Err("Type 1 cubic subdivision limit exceeded".into());
    }
    let mid = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let a = mid(p[0], p[1]);
    let b = mid(p[1], p[2]);
    let c = mid(p[2], p[3]);
    let d = mid(a, b);
    let e = mid(b, c);
    let f = mid(d, e);
    flatten_cubic(points, [p[0], a, d, f], depth + 1, budget)?;
    flatten_cubic(points, [f, e, c, p[3]], depth + 1, budget)
}

fn integer(value: f64, max: usize) -> Result<usize, String> {
    let n = value as usize;
    if n > max || n as f64 != value {
        return Err("Type 1 charstring integer operand out of range".into());
    }
    Ok(n)
}

fn translate(command: Type1PathCommand, delta: [f64; 2]) -> Type1PathCommand {
    let p = |p: [f64; 2]| [p[0] + delta[0], p[1] + delta[1]];
    match command {
        Type1PathCommand::Move(a) => Type1PathCommand::Move(p(a)),
        Type1PathCommand::Line(a) => Type1PathCommand::Line(p(a)),
        Type1PathCommand::Curve(a, b, c) => Type1PathCommand::Curve(p(a), p(b), p(c)),
        Type1PathCommand::Close => Type1PathCommand::Close,
    }
}

fn path_bounds(commands: &[Type1PathCommand]) -> [f64; 4] {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut point = |p: [f64; 2]| {
        bounds[0] = bounds[0].min(p[0]);
        bounds[1] = bounds[1].min(p[1]);
        bounds[2] = bounds[2].max(p[0]);
        bounds[3] = bounds[3].max(p[1]);
    };
    for command in commands {
        match command {
            Type1PathCommand::Move(p) | Type1PathCommand::Line(p) => point(*p),
            Type1PathCommand::Curve(a, b, c) => {
                point(*a);
                point(*b);
                point(*c);
            }
            Type1PathCommand::Close => {}
        }
    }
    if bounds[0].is_finite() {
        bounds
    } else {
        [0.0; 4]
    }
}

#[derive(Default)]
struct Operands {
    values: [f64; 24],
    len: usize,
}

impl Operands {
    fn push_pair(&mut self, a: u8, b: u8) -> bool {
        if self.len + 2 > self.values.len() {
            return false;
        }
        self.values[self.len] = f64::from(i32::from(a) - 139);
        self.values[self.len + 1] = f64::from(i32::from(b) - 139);
        self.len += 2;
        true
    }

    fn push(&mut self, value: f64) -> Result<(), String> {
        if self.len >= self.values.len() {
            return Err("Type 1 operand stack exceeds 24 entries".into());
        }
        self.values[self.len] = value;
        self.len += 1;
        Ok(())
    }

    fn args<const N: usize>(&mut self) -> Result<[f64; N], String> {
        if self.len != N {
            return Err(format!(
                "Type 1 charstring requires {N} operands, found {}",
                self.len
            ));
        }
        self.len = 0;
        Ok(*self.values.first_chunk().unwrap())
    }

    fn take_last(&mut self, count: usize) -> Result<&[f64], String> {
        let end = self.len;
        self.len = end
            .checked_sub(count)
            .ok_or("Type 1 callothersubr operand underflow")?;
        Ok(&self.values[self.len..end])
    }

    fn pop(&mut self) -> Result<f64, String> {
        self.len = self
            .len
            .checked_sub(1)
            .ok_or("Type 1 charstring operand stack underflow")?;
        Ok(self.values[self.len])
    }
}

struct Executor {
    outline: Type1Outline,
    results: Vec<f64>,
    current: [f64; 2],
    width: bool,
    path: bool,
    ended: bool,
    composite: Option<[f64; 5]>,
    flex: Option<Vec<[f64; 2]>>,
}
impl Executor {
    fn new(paint_type: u8, program_len: usize) -> Self {
        // Keep small, width-only glyphs allocation-free for paths. Longer
        // charstrings typically encode several operands per path command.
        let capacity = if program_len < 16 {
            0
        } else {
            (program_len / 4).min(32)
        };
        Self {
            outline: Type1Outline {
                commands: Vec::with_capacity(capacity),
                sidebearing: [0.0; 2],
                advance: [0.0; 2],
                bounds: [0.0; 4],
                paint_type,
            },
            results: Vec::new(),
            current: [0.0; 2],
            width: false,
            path: false,
            ended: false,
            composite: None,
            flex: None,
        }
    }
    #[inline]
    fn push(&mut self, command: Type1PathCommand) -> Result<(), String> {
        if self.outline.commands.len() >= MAX_SEGMENTS {
            return Err("Type 1 outline segment limit exceeded".into());
        }
        match &command {
            Type1PathCommand::Move(p) | Type1PathCommand::Line(p) => check_point(*p)?,
            Type1PathCommand::Curve(a, b, c) => {
                check_point(*a)?;
                check_point(*b)?;
                check_point(*c)?;
            }
            Type1PathCommand::Close => {}
        }
        self.outline.commands.push(command);
        Ok(())
    }
    fn moveto(&mut self, delta: [f64; 2]) -> Result<(), String> {
        self.current = [self.current[0] + delta[0], self.current[1] + delta[1]];
        check_point(self.current)?;
        if self.flex.is_none() {
            self.push(Type1PathCommand::Move(self.current))?;
            self.path = true;
        }
        Ok(())
    }
    fn line(&mut self, delta: [f64; 2]) -> Result<(), String> {
        if !self.path || self.flex.is_some() {
            return Err("Type 1 line without moveto or during flex".into());
        }
        self.current = [self.current[0] + delta[0], self.current[1] + delta[1]];
        self.push(Type1PathCommand::Line(self.current))
    }
    fn curve(&mut self, args: [f64; 6]) -> Result<(), String> {
        if !self.path || self.flex.is_some() {
            return Err("Type 1 curve without moveto or during flex".into());
        }
        let a = [self.current[0] + args[0], self.current[1] + args[1]];
        let b = [a[0] + args[2], a[1] + args[3]];
        let c = [b[0] + args[4], b[1] + args[5]];
        self.push(Type1PathCommand::Curve(a, b, c))?;
        self.current = c;
        Ok(())
    }
    fn run(
        &mut self,
        font: &Type1Program,
        bytes: &[u8],
        depth: usize,
        budget: &mut usize,
        stack: &mut Operands,
        mut used: Option<&mut [bool]>,
    ) -> Result<(), String> {
        if depth >= 32 {
            return Err("Type 1 subroutine nesting limit exceeded".into());
        }
        let mut pos = 0;
        while let Some(&byte) = bytes.get(pos) {
            *budget = budget
                .checked_sub(1)
                .ok_or("Type 1 charstring execution budget exceeded")?;
            pos += 1;
            if byte >= 32 {
                // Keep the scalar path at either limit to preserve error order.
                if byte <= 246
                    && *budget > 0
                    && let Some(&next @ 32..=246) = bytes.get(pos)
                    && stack.push_pair(byte, next)
                {
                    *budget -= 1;
                    pos += 1;
                    continue;
                }
                let value = match byte {
                    32..=246 => f64::from(i32::from(byte) - 139),
                    247..=254 => {
                        let next = *bytes.get(pos).ok_or("truncated Type 1 charstring number")?;
                        pos += 1;
                        let n = (i32::from((byte - 247) & 3) * 256) + i32::from(next) + 108;
                        f64::from(if byte <= 250 { n } else { -n })
                    }
                    255 => {
                        let value = bytes
                            .get(pos..pos + 4)
                            .ok_or("truncated Type 1 32-bit number")?;
                        pos += 4;
                        f64::from(i32::from_be_bytes(value.try_into().unwrap()))
                    }
                    _ => unreachable!(),
                };
                stack.push(value)?;
                continue;
            }
            let op = if byte == 12 {
                let b = *bytes.get(pos).ok_or("truncated Type 1 escaped command")?;
                pos += 1;
                256 + u16::from(b)
            } else {
                u16::from(byte)
            };
            if !self.width && !matches!(op, 10 | 13 | 268 | 263) {
                return Err("Type 1 glyph must begin with hsbw or sbw".into());
            }
            match op {
                13 | 263 => {
                    if self.width {
                        return Err("duplicate Type 1 sidebearing/width command".into());
                    }
                    let (sb, aw) = if op == 13 {
                        let [sb, w] = stack.args()?;
                        ([sb, 0.0], [w, 0.0])
                    } else {
                        let [x, y, w, h] = stack.args()?;
                        ([x, y], [w, h])
                    };
                    check_point(sb)?;
                    check_point(aw)?;
                    self.outline.sidebearing = sb;
                    self.outline.advance = aw;
                    self.current = sb;
                    self.width = true;
                }
                1 | 3 => {
                    let _: [f64; 2] = stack.args()?;
                }
                257 | 258 => {
                    let _: [f64; 6] = stack.args()?;
                }
                256 => {
                    let _: [f64; 0] = stack.args()?;
                }
                4 => {
                    let [y] = stack.args()?;
                    self.moveto([0.0, y])?;
                }
                21 => {
                    let p = stack.args()?;
                    self.moveto(p)?;
                }
                22 => {
                    let [x] = stack.args()?;
                    self.moveto([x, 0.0])?;
                }
                5 => {
                    let p = stack.args()?;
                    self.line(p)?;
                }
                6 | 7 => {
                    let [d] = stack.args()?;
                    self.line(if op == 6 { [d, 0.0] } else { [0.0, d] })?;
                }
                8 => {
                    let p = stack.args()?;
                    self.curve(p)?;
                }
                30 | 31 => {
                    let [a, b, c, d] = stack.args()?;
                    self.curve(if op == 30 {
                        [0.0, a, b, c, d, 0.0]
                    } else {
                        [a, 0.0, b, c, 0.0, d]
                    })?;
                }
                9 => {
                    let _: [f64; 0] = stack.args()?;
                    if !self.path || self.flex.is_some() {
                        return Err("Type 1 closepath without an active path".into());
                    }
                    self.push(Type1PathCommand::Close)?;
                    self.path = false;
                }
                10 => {
                    let index = integer(stack.pop()?, font.subrs.len().saturating_sub(1))?;
                    let code = font
                        .subrs
                        .get(index)
                        .copied()
                        .flatten()
                        .ok_or("missing Type 1 subroutine")?;
                    if let Some(used) = &mut used {
                        used[index] = true;
                    }
                    let code = font.charstring(code)?;
                    self.run(font, &code, depth + 1, budget, stack, used.as_deref_mut())?;
                    if self.ended {
                        return Ok(());
                    }
                }
                11 => {
                    if depth == 0 {
                        return Err("Type 1 return outside subroutine".into());
                    }
                    return Ok(());
                }
                14 => {
                    let _: [f64; 0] = stack.args()?;
                    if self.flex.is_some() {
                        return Err("unfinished Type 1 flex sequence".into());
                    }
                    self.ended = true;
                    return Ok(());
                }
                262 => {
                    self.composite = Some(stack.args()?);
                    self.ended = true;
                    return Ok(());
                }
                268 => {
                    let divisor = stack.pop()?;
                    let numerator = stack.pop()?;
                    let value = numerator / divisor;
                    if !value.is_finite() {
                        return Err("invalid Type 1 div result".into());
                    }
                    stack.push(value)?;
                }
                272 => {
                    let id = integer(stack.pop()?, u16::MAX as usize)?;
                    let count = integer(stack.pop()?, 24)?;
                    let args = stack.take_last(count)?;
                    self.results.clear();
                    match id {
                        1 if count == 0 => {
                            if self.flex.is_some() || !self.path {
                                return Err("invalid Type 1 flex start".into());
                            }
                            self.flex = Some(Vec::with_capacity(7));
                        }
                        2 if count == 0 => {
                            let flex =
                                self.flex.as_mut().ok_or("Type 1 flex point outside flex")?;
                            if flex.len() >= 7 {
                                return Err("too many Type 1 flex points".into());
                            }
                            flex.push(self.current);
                        }
                        0 if count == 3 => {
                            let flex = self.flex.take().ok_or("Type 1 flex end outside flex")?;
                            if flex.len() != 7 {
                                return Err("Type 1 flex requires seven points".into());
                            }
                            self.push(Type1PathCommand::Curve(flex[1], flex[2], flex[3]))?;
                            self.push(Type1PathCommand::Curve(flex[4], flex[5], flex[6]))?;
                            self.current = flex[6];
                            self.results.extend([args[2], args[1]]);
                        }
                        3 if count == 1 => self.results.push(args[0]),
                        _ => {
                            return Err(format!(
                                "unsupported Type 1 OtherSubrs {id} with {count} operands"
                            ));
                        }
                    }
                }
                273 => {
                    let value = self
                        .results
                        .pop()
                        .ok_or("Type 1 pop without an OtherSubrs result")?;
                    stack.push(value)?;
                }
                289 => {
                    let p = stack.args()?;
                    check_point(p)?;
                    self.current = p;
                }
                _ => return Err(format!("unsupported Type 1 charstring command {op}")),
            }
        }
        Err(if depth > 0 {
            "Type 1 subroutine lacks return"
        } else {
            "Type 1 glyph lacks endchar or seac"
        }
        .into())
    }
}

fn check_point(point: [f64; 2]) -> Result<(), String> {
    if !(point[0].abs() <= MAX_COORD && point[1].abs() <= MAX_COORD) {
        Err("Type 1 coordinate limit exceeded".into())
    } else {
        Ok(())
    }
}

pub(super) fn standard_name(code: u8) -> Option<&'static str> {
    const ASCII: &str = "space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore quoteleft a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde";
    if (32..=126).contains(&code) {
        return ASCII.split_ascii_whitespace().nth(usize::from(code - 32));
    }
    Some(match code {
        161 => "exclamdown",
        162 => "cent",
        163 => "sterling",
        164 => "fraction",
        165 => "yen",
        166 => "florin",
        167 => "section",
        168 => "currency",
        169 => "quotesingle",
        170 => "quotedblleft",
        171 => "guillemotleft",
        172 => "guilsinglleft",
        173 => "guilsinglright",
        174 => "fi",
        175 => "fl",
        177 => "endash",
        178 => "dagger",
        179 => "daggerdbl",
        180 => "periodcentered",
        182 => "paragraph",
        183 => "bullet",
        184 => "quotesinglbase",
        185 => "quotedblbase",
        186 => "quotedblright",
        187 => "guillemotright",
        188 => "ellipsis",
        189 => "perthousand",
        191 => "questiondown",
        193 => "grave",
        194 => "acute",
        195 => "circumflex",
        196 => "tilde",
        197 => "macron",
        198 => "breve",
        199 => "dotaccent",
        200 => "dieresis",
        202 => "ring",
        203 => "cedilla",
        205 => "hungarumlaut",
        206 => "ogonek",
        207 => "caron",
        208 => "emdash",
        225 => "AE",
        227 => "ordfeminine",
        232 => "Lslash",
        233 => "Oslash",
        234 => "OE",
        235 => "ordmasculine",
        241 => "ae",
        245 => "dotlessi",
        248 => "lslash",
        249 => "oslash",
        250 => "oe",
        251 => "germandbls",
        _ => return None,
    })
}
