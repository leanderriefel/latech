//! Checked native format encoding. This is independent of TeX Live's `.fmt`
//! memory image and never reads process pointers or Rust object layouts.

use super::{
    BodyItem, CatCode, Key, Macro, Meaning, Origin, Primitive, SourceMap, Span, TexToken,
    TexTokenKind,
    runtime::{PDFTEX_EXTENSIONS, PDFTEX_IDENTITY, pdftex_primitives},
};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{BuildHasher, Hash},
    mem::size_of,
    rc::Rc,
};

mod opcodes;

pub(crate) type Result<T> = std::result::Result<T, String>;

/// A bounded on-disk input, separate from the decoded allocation budget.
pub const MAX_NATIVE_FORMAT_BYTES: usize = 256 * 1024 * 1024;
pub(super) const MAX_DECODE_ALLOCATION: usize = 512 * 1024 * 1024;
const MAX_SHARED_OBJECTS: usize = 2_000_000;
pub(crate) const MAX_COLLECTION: usize = 16_000_000;
// Even the widest validated TFM fix_word at the maximum font size is below
// 2^39 SP. Multiplying that by the existing two-million-node work allowance
// stays below this conservative storage envelope. Literal scanner limits are
// deliberately not used for saved internal values. In particular MIN cannot
// enter later sign/absolute-value operations through a hostile format file.
const MAX_STORED_INTEGER: i64 = 1 << 60;

/// Different Rust allocations with equal contents retain different graph IDs.
/// The tags are internal to this version's wire format, never pointer values.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(crate) enum SharedKind {
    Tokens,
    TokenKinds,
    Macro,
    Body,
    Text,
    SourceText,
    Box,
    BoxNodes,
    Glyphs,
    Bytes,
    Tfm,
    Shape,
    RegisterGlue,
}

pub(crate) struct Encoder {
    byte_limit: usize,
    bytes: Vec<u8>,
    objects: HashMap<(SharedKind, usize), u32>,
    object_counts: HashMap<SharedKind, u32>,
}

impl Encoder {
    pub(crate) fn with_byte_limit(limit: usize) -> Self {
        Self {
            byte_limit: limit.min(MAX_NATIVE_FORMAT_BYTES),
            bytes: Vec::new(),
            objects: HashMap::new(),
            object_counts: HashMap::new(),
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }

    pub(crate) fn raw(&mut self, value: &[u8]) -> Result<()> {
        if value.len() > self.byte_limit.saturating_sub(self.bytes.len()) {
            return Err(if self.byte_limit == MAX_NATIVE_FORMAT_BYTES {
                "native format exceeds 256 MiB".into()
            } else {
                format!("native format exceeds {} bytes", self.byte_limit)
            });
        }
        self.bytes
            .try_reserve(value.len())
            .map_err(|_| "could not allocate native format")?;
        self.bytes.extend_from_slice(value);
        Ok(())
    }
    pub(crate) fn u8(&mut self, value: u8) -> Result<()> {
        self.raw(&[value])
    }
    pub(crate) fn u16(&mut self, value: u16) -> Result<()> {
        self.raw(&value.to_le_bytes())
    }
    pub(crate) fn u32(&mut self, value: u32) -> Result<()> {
        self.raw(&value.to_le_bytes())
    }
    pub(crate) fn u64(&mut self, value: u64) -> Result<()> {
        self.raw(&value.to_le_bytes())
    }
    pub(crate) fn i64(&mut self, value: i64) -> Result<()> {
        if !(-MAX_STORED_INTEGER..=MAX_STORED_INTEGER).contains(&value) {
            return Err("native format integer exceeds the supported storage envelope".into());
        }
        self.raw(&value.to_le_bytes())
    }
    pub(crate) fn usize(&mut self, value: usize) -> Result<()> {
        self.u64(value as u64)
    }
    pub(crate) fn bool(&mut self, value: bool) -> Result<()> {
        self.u8(u8::from(value))
    }
    pub(crate) fn char(&mut self, value: char) -> Result<()> {
        self.u32(value as u32)
    }
    pub(crate) fn bytes(&mut self, value: &[u8]) -> Result<()> {
        self.usize(value.len())?;
        self.raw(value)
    }
    pub(crate) fn string(&mut self, value: &str) -> Result<()> {
        self.bytes(value.as_bytes())
    }
    pub(crate) fn origin(&mut self, value: Origin) -> Result<()> {
        self.usize(value.span.start)?;
        self.usize(value.span.end)?;
        self.u32(value.expansion.unwrap_or(u32::MAX))
    }

    /// Emit one identity reference. New objects must be encoded immediately.
    /// Decoders reserve their slot before children and reject references to an
    /// unfinished slot, making even a hostile cyclic graph fail closed.
    pub(crate) fn shared(&mut self, kind: SharedKind, identity: usize) -> Result<bool> {
        if let Some(&id) = self.objects.get(&(kind, identity)) {
            self.u32(id << 1)?;
            return Ok(false);
        }
        if self.objects.len() >= MAX_SHARED_OBJECTS {
            return Err("native format shared-object limit exceeded".into());
        }
        let id = self.object_counts.get(&kind).copied().unwrap_or(0);
        self.objects
            .try_reserve(1)
            .map_err(|_| "could not allocate format identities")?;
        self.object_counts
            .try_reserve(1)
            .map_err(|_| "could not allocate format identity counts")?;
        self.objects.insert((kind, identity), id);
        self.object_counts.insert(kind, id + 1);
        self.u32((id << 1) | 1)?;
        Ok(true)
    }

    pub(crate) fn token_kind(&mut self, value: TexTokenKind) -> Result<()> {
        match value {
            TexTokenKind::Character(ch, code) => {
                self.u8(0)?;
                self.char(ch)?;
                self.u8(code as u8)
            }
            TexTokenKind::Space => self.u8(1),
            TexTokenKind::Control(id) => {
                self.u8(2)?;
                self.u32(id)
            }
            TexTokenKind::Active(ch) => {
                self.u8(3)?;
                self.char(ch)
            }
            TexTokenKind::Font(id) => {
                self.u8(4)?;
                self.u16(id)
            }
            TexTokenKind::MathCharacter(code) => {
                self.u8(5)?;
                self.u16(code)
            }
        }
    }
    pub(crate) fn token(&mut self, value: TexToken) -> Result<()> {
        self.token_kind(value.kind)?;
        self.origin(value.origin)
    }
    pub(crate) fn tokens(&mut self, value: &Rc<[TexToken]>) -> Result<()> {
        if self.shared(SharedKind::Tokens, Rc::as_ptr(value) as *const () as usize)? {
            self.usize(value.len())?;
            for &token in value.iter() {
                self.token(token)?;
            }
        }
        Ok(())
    }

    pub(super) fn key(&mut self, value: Key) -> Result<()> {
        match value {
            Key::Control(id) => {
                self.u8(0)?;
                self.u32(id)
            }
            Key::Active(ch) => {
                self.u8(1)?;
                self.char(ch)
            }
        }
    }

    pub(super) fn primitive(&mut self, value: Primitive) -> Result<()> {
        let id =
            opcodes::opcode(value).ok_or("native format contains an unregistered primitive")?;
        self.u32(id)
    }

    pub(super) fn meaning(&mut self, value: &Meaning) -> Result<()> {
        match value {
            Meaning::MathCharacter(code) => {
                self.u8(0)?;
                self.u16(*code)
            }
            Meaning::Font(id) => {
                self.u8(1)?;
                self.u16(*id)
            }
            Meaning::Primitive(value) => {
                self.u8(2)?;
                self.primitive(*value)
            }
            Meaning::Macro(value) => {
                self.u8(3)?;
                self.macro_definition(value)
            }
            Meaning::Token(value) => {
                self.u8(4)?;
                self.token_kind(*value)
            }
            Meaning::CountRegister(id) => {
                self.u8(5)?;
                self.u16(*id)
            }
            Meaning::CharacterCode(code) => {
                self.u8(6)?;
                self.u32(*code)
            }
            Meaning::TokenRegister(id) => {
                self.u8(7)?;
                self.u16(*id)
            }
            Meaning::MeasurementRegister(kind, id) => {
                self.u8(8)?;
                self.u8(match kind {
                    super::dimensions::RegisterKind::Dimen => 0,
                    super::dimensions::RegisterKind::Skip => 1,
                    super::dimensions::RegisterKind::Muskip => 2,
                })?;
                self.u16(*id)
            }
            Meaning::Undefined => self.u8(9),
        }
    }

    fn token_kinds(&mut self, value: &Rc<[TexTokenKind]>) -> Result<()> {
        if self.shared(
            SharedKind::TokenKinds,
            Rc::as_ptr(value) as *const () as usize,
        )? {
            self.usize(value.len())?;
            for &token in value.iter() {
                self.token_kind(token)?;
            }
        }
        Ok(())
    }

    fn body(&mut self, value: &Rc<[BodyItem]>) -> Result<()> {
        if self.shared(SharedKind::Body, Rc::as_ptr(value) as *const () as usize)? {
            self.usize(value.len())?;
            for item in value.iter() {
                match item {
                    BodyItem::Token(token) => {
                        self.u8(0)?;
                        self.token(*token)?;
                    }
                    BodyItem::Parameter(parameter) => {
                        self.u8(1)?;
                        self.u8(*parameter)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn macro_definition(&mut self, value: &Rc<Macro>) -> Result<()> {
        if self.shared(SharedKind::Macro, Rc::as_ptr(value) as usize)? {
            self.bool(value.protected)?;
            self.bool(value.outer)?;
            for &ch in &value.parameter_chars {
                self.char(ch)?;
            }
            self.u8(value.params)?;
            self.u16(value.used_parameters)?;
            self.bool(value.optional_default.is_some())?;
            if let Some(tokens) = &value.optional_default {
                self.tokens(tokens)?;
            }
            self.token_kinds(&value.prefix)?;
            self.usize(value.delimiters.len())?;
            for delimiter in &value.delimiters {
                self.token_kinds(delimiter)?;
            }
            self.bool(value.long)?;
            self.body(&value.body)?;
            self.origin(value.definition)?;
        }
        Ok(())
    }

    pub(super) fn text(&mut self, value: &Rc<str>) -> Result<()> {
        if self.shared(SharedKind::Text, Rc::as_ptr(value) as *const () as usize)? {
            self.string(value)?;
        }
        Ok(())
    }

    pub(super) fn source_text(&mut self, value: &crate::SourceText) -> Result<()> {
        self.bool(!value.is_utf8())?;
        if let Some(identity) = value.raw_identity() {
            if self.shared(SharedKind::SourceText, identity)? {
                self.bytes(value.as_bytes())?;
            }
            Ok(())
        } else {
            self.text(value.display_text())
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum OpcodeOrder {
    Durable,
    LegacyV4,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrimitiveUse {
    Absent,
    Referenced,
    Labelled,
}

pub(crate) struct Decoder<'a> {
    opcode_order: OpcodeOrder,
    code_limits: super::TexCodeLimits,
    primitives: [PrimitiveUse; opcodes::CATALOGUE.len()],
    bytes: &'a [u8],
    cursor: usize,
    allocation: usize,
    allocation_limit: usize,
    shared_objects: usize,
    pub(crate) source_map: SourceMap,
    pub(super) replacement: Option<(Span, usize)>,
    recent_sources: Cell<[Span; 2]>,
    font_count: usize,
    tokens: Vec<Option<Rc<[TexToken]>>>,
    token_kinds: Vec<Option<Rc<[TexTokenKind]>>>,
    bodies: Vec<Option<Rc<[BodyItem]>>>,
    body_scratch: Vec<BodyItem>,
    macros: Vec<Option<Rc<Macro>>>,
    texts: Vec<Option<Rc<str>>>,
    source_texts: Vec<Option<crate::SourceText>>,
}

impl<'a> Decoder<'a> {
    pub(super) fn new(bytes: &'a [u8], opcode_order: OpcodeOrder) -> Self {
        const UNCACHED: Span = Span {
            start: usize::MAX,
            end: 0,
        };
        Self {
            opcode_order,
            code_limits: super::TexCodeLimits::Native,
            primitives: [PrimitiveUse::Absent; opcodes::CATALOGUE.len()],
            bytes,
            cursor: 0,
            allocation: 0,
            allocation_limit: MAX_DECODE_ALLOCATION,
            shared_objects: 0,
            source_map: SourceMap::default(),
            replacement: None,
            recent_sources: Cell::new([UNCACHED; 2]),
            font_count: 0,
            tokens: Vec::new(),
            token_kinds: Vec::new(),
            bodies: Vec::new(),
            body_scratch: Vec::new(),
            macros: Vec::new(),
            texts: Vec::new(),
            source_texts: Vec::new(),
        }
    }
    pub(super) fn set_code_limits(&mut self, limits: super::TexCodeLimits) {
        self.code_limits = limits;
    }
    pub(super) fn code_limits(&self) -> super::TexCodeLimits {
        self.code_limits
    }
    pub(super) fn with_allocation_limit(mut self, bytes: usize) -> Self {
        self.allocation_limit = bytes.min(MAX_DECODE_ALLOCATION);
        self
    }
    pub(crate) fn finish(&self) -> Result<()> {
        if self.cursor != self.bytes.len() {
            return self.fail("trailing native format bytes");
        }
        Ok(())
    }
    #[cold]
    pub(crate) fn fail<T>(&self, message: &str) -> Result<T> {
        Err(format!("native format at byte {}: {message}", self.cursor))
    }
    #[cold]
    fn short_read<T>(&self, count: usize) -> Result<T> {
        if self.cursor.checked_add(count).is_none() {
            return Err("native format byte offset overflow".into());
        }
        self.fail("truncated data")
    }
    #[inline(always)]
    pub(crate) fn raw(&mut self, count: usize) -> Result<&'a [u8]> {
        let Some(value) = self.bytes[self.cursor..].get(..count) else {
            return self.short_read(count);
        };
        self.cursor += count;
        Ok(value)
    }
    #[inline(always)]
    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(self.raw(1)?[0])
    }
    #[inline]
    pub(crate) fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(
            self.raw(2)?.try_into().expect("fixed length"),
        ))
    }
    #[inline(always)]
    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.raw(4)?.try_into().expect("fixed length"),
        ))
    }
    #[inline]
    pub(crate) fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.raw(8)?.try_into().expect("fixed length"),
        ))
    }
    #[inline]
    pub(crate) fn i64(&mut self) -> Result<i64> {
        let value = i64::from_le_bytes(self.raw(8)?.try_into().expect("fixed length"));
        if !(-MAX_STORED_INTEGER..=MAX_STORED_INTEGER).contains(&value) {
            return self.fail("integer exceeds the supported storage envelope");
        }
        Ok(value)
    }
    #[inline]
    pub(crate) fn usize(&mut self) -> Result<usize> {
        Self::address(self.u64()?)
    }
    #[inline]
    fn address(value: u64) -> Result<usize> {
        usize::try_from(value).map_err(|_| "native format integer exceeds address space".into())
    }
    #[inline]
    pub(crate) fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => self.fail("invalid boolean"),
        }
    }
    #[inline(always)]
    pub(crate) fn char(&mut self) -> Result<char> {
        char::from_u32(self.u32()?)
            .ok_or_else(|| "native format contains an invalid Unicode scalar".into())
    }
    // A numeric character code can be narrower than a source text scalar.
    #[inline]
    pub(super) fn character_code(&mut self) -> Result<char> {
        let value = self.char()?;
        if self.code_limits.byte_character_codes() && value > '\u{ff}' {
            return self.fail("character code exceeds the saved format limit");
        }
        Ok(value)
    }
    #[inline(always)]
    pub(crate) fn count(&mut self, max: usize, minimum_encoded_size: usize) -> Result<usize> {
        let count = self.usize()?;
        if count > max || count > self.remaining() / minimum_encoded_size.max(1) {
            return self.fail("invalid or excessive collection length");
        }
        Ok(count)
    }
    #[inline]
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.cursor
    }
    #[inline]
    pub(crate) fn claim(&mut self, bytes: usize) -> Result<()> {
        self.allocation = self
            .allocation
            .checked_add(bytes)
            .ok_or("native format allocation overflow")?;
        if self.allocation > self.allocation_limit {
            if self.allocation_limit == MAX_DECODE_ALLOCATION {
                return self.fail("decoded allocation budget exceeds 512 MiB");
            }
            return self.fail(&format!(
                "decoded allocation budget exceeds {} bytes",
                self.allocation_limit
            ));
        }
        Ok(())
    }
    pub(crate) fn snapshot<T>(&mut self, value: T) -> Result<Rc<T>> {
        self.claim(size_of::<T>() + 2 * size_of::<usize>())?;
        Ok(Rc::new(value))
    }
    pub(crate) fn vector<T>(&mut self, count: usize) -> Result<Vec<T>> {
        self.reserve_vector(Vec::new(), count)
    }
    fn reserve_vector<T>(&mut self, mut value: Vec<T>, count: usize) -> Result<Vec<T>> {
        self.claim(
            count
                .checked_mul(size_of::<T>().max(1))
                .ok_or("native format vector allocation overflow")?,
        )?;
        value.clear();
        value
            .try_reserve_exact(count)
            .map_err(|_| "could not allocate decoded native format vector")?;
        Ok(value)
    }
    pub(crate) fn map<K: Eq + Hash, V, S: BuildHasher + Default>(
        &mut self,
        count: usize,
    ) -> Result<HashMap<K, V, S>> {
        let entry = size_of::<K>()
            .checked_add(size_of::<V>())
            .and_then(|n| n.checked_add(2 * size_of::<usize>()))
            .ok_or("native format map allocation overflow")?;
        self.claim(
            count
                .checked_add(if count == 0 { 0 } else { 3 })
                .and_then(|count| count.checked_mul(entry))
                .and_then(|n| n.checked_mul(2))
                .ok_or("native format map allocation overflow")?,
        )?;
        let mut map = HashMap::default();
        map.try_reserve(count)
            .map_err(|_| "could not allocate native format map")?;
        Ok(map)
    }
    pub(crate) fn bytes(&mut self, max: usize) -> Result<&'a [u8]> {
        let count = self.count(max, 1)?;
        self.raw(count)
    }
    #[inline(always)]
    pub(super) fn string_slice(&mut self) -> Result<&'a str> {
        let bytes = self.bytes(MAX_NATIVE_FORMAT_BYTES)?;
        std::str::from_utf8(bytes).map_err(|_| "native format contains invalid UTF-8".into())
    }
    pub(crate) fn string(&mut self) -> Result<String> {
        let value = self.string_slice()?;
        self.claim(value.len())?;
        let mut string = String::new();
        string
            .try_reserve_exact(value.len())
            .map_err(|_| "could not allocate native format string")?;
        string.push_str(value);
        Ok(string)
    }
    #[inline(always)]
    pub(crate) fn raw_origin(&mut self) -> Result<Origin> {
        let (start, end, id) = if let Some(bytes) = self.bytes[self.cursor..].first_chunk::<20>() {
            let start = u64::from_le_bytes(bytes[..8].try_into().expect("fixed length"));
            let end = u64::from_le_bytes(bytes[8..16].try_into().expect("fixed length"));
            let id = u32::from_le_bytes(bytes[16..].try_into().expect("fixed length"));
            self.cursor += bytes.len();
            (Self::address(start)?, Self::address(end)?, id)
        } else {
            // Preserve the first incomplete field's offset on truncated input.
            self.partial_origin()?
        };
        Ok(Origin {
            span: self.relocate(Span { start, end })?,
            expansion: (id != u32::MAX).then_some(id),
        })
    }
    #[cold]
    fn partial_origin(&mut self) -> Result<(usize, usize, u32)> {
        Ok((self.usize()?, self.usize()?, self.u32()?))
    }

    #[inline(always)]
    pub(super) fn relocate(&self, span: Span) -> Result<Span> {
        let Some((old, new_end)) = self.replacement else {
            return Ok(span);
        };
        if span.start > old.end {
            let shift = |offset: usize| {
                offset
                    .checked_sub(old.end)
                    .and_then(|n| new_end.checked_add(n))
                    .ok_or("invalid checkpoint address")
            };
            Ok(Span {
                start: shift(span.start)?,
                end: shift(span.end)?,
            })
        } else if span.end > old.start {
            self.fail("origin outside the captured prefix")
        } else {
            Ok(span)
        }
    }

    #[inline(always)]
    pub(crate) fn validate_origin(&self, value: Origin) -> Result<()> {
        if value
            .expansion
            .is_some_and(|id| id as usize >= self.source_map.expansions.len())
            || !self.valid_source_span(value.span)
        {
            return self.fail("invalid source origin");
        }
        Ok(())
    }
    #[inline(always)]
    pub(crate) fn valid_source_span(&self, span: Span) -> bool {
        if span.start > span.end {
            return false;
        }
        let contains = |source: Span| source.start <= span.start && span.end <= source.end;
        // Expansion traces alternate between call and definition sources.
        let [first, second] = self.recent_sources.get();
        if contains(first) || contains(second) {
            return true;
        }
        self.find_source_span(span)
    }

    #[cold]
    fn find_source_span(&self, span: Span) -> bool {
        let sources = &self.source_map.sources;
        let Some(index) = sources
            .partition_point(|source| source.span.start <= span.start)
            .checked_sub(1)
            .filter(|&index| span.end <= sources[index].span.end)
        else {
            return false;
        };
        let found = sources[index].span;
        self.recent_sources
            .set([found, self.recent_sources.get()[0]]);
        true
    }
    #[inline(always)]
    pub(crate) fn origin(&mut self) -> Result<Origin> {
        let value = self.raw_origin()?;
        self.validate_origin(value)?;
        Ok(value)
    }
    #[inline(always)]
    pub(crate) fn name_id(&mut self) -> Result<u32> {
        let value = self.u32()?;
        if value as usize >= self.source_map.names.len() {
            return self.fail("invalid control-sequence ID");
        }
        Ok(value)
    }
    pub(crate) fn set_font_count(&mut self, count: usize) {
        self.font_count = count;
    }
    pub(crate) fn font_id(&mut self) -> Result<u16> {
        let value = self.u16()?;
        if value as usize >= self.font_count {
            return self.fail("invalid font ID");
        }
        Ok(value)
    }
    pub(crate) fn shared_header(&mut self) -> Result<(usize, bool)> {
        let value = self.u32()?;
        let new = value & 1 != 0;
        if new {
            self.shared_objects += 1;
            if self.shared_objects > MAX_SHARED_OBJECTS {
                return self.fail("shared-object limit exceeded");
            }
            // Cover the Rc control block plus a fat-pointer pool entry and
            // geometric pool spare capacity, including zero-length objects.
            self.claim(64)?;
        }
        Ok(((value >> 1) as usize, new))
    }
    #[inline(always)]
    pub(crate) fn token_kind(&mut self) -> Result<TexTokenKind> {
        Ok(match self.u8()? {
            0 => {
                let ch = self.char()?;
                let code = CatCode::from_number(u32::from(self.u8()?))
                    .ok_or("native format contains an invalid category code")?;
                TexTokenKind::Character(ch, code)
            }
            1 => TexTokenKind::Space,
            2 => TexTokenKind::Control(self.name_id()?),
            3 => TexTokenKind::Active(self.character_code()?),
            4 => TexTokenKind::Font(self.font_id()?),
            5 => {
                let value = self.u16()?;
                if value > 0x7fff {
                    return self.fail("invalid math character");
                }
                TexTokenKind::MathCharacter(value)
            }
            _ => return self.fail("invalid token kind"),
        })
    }
    #[inline(always)]
    pub(crate) fn token(&mut self) -> Result<TexToken> {
        Ok(TexToken {
            kind: self.token_kind()?,
            origin: self.origin()?,
        })
    }
    pub(crate) fn tokens(&mut self) -> Result<Rc<[TexToken]>> {
        let (id, new) = self.shared_header()?;
        if !new {
            return self
                .tokens
                .get(id)
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| "native format has a forward or cyclic token reference".into());
        }
        if id != self.tokens.len() {
            return self.fail("invalid token-object ID");
        }
        self.tokens
            .try_reserve(1)
            .map_err(|_| "could not allocate format token identities")?;
        self.tokens.push(None);
        let count = self.count(MAX_COLLECTION, 21)?;
        let mut tokens = self.vector(count)?;
        for _ in 0..count {
            tokens.push(self.token()?);
        }
        self.claim(
            count
                .checked_mul(size_of::<TexToken>())
                .ok_or("native format token allocation overflow")?,
        )?;
        let tokens: Rc<[TexToken]> = tokens.into();
        self.tokens[id] = Some(Rc::clone(&tokens));
        Ok(tokens)
    }

    pub(super) fn key(&mut self) -> Result<Key> {
        match self.u8()? {
            0 => Ok(Key::Control(self.name_id()?)),
            1 => Ok(Key::Active(self.character_code()?)),
            _ => self.fail("invalid meaning key"),
        }
    }

    fn primitive_index(&mut self) -> Result<usize> {
        let wire = self.u32()?;
        let id = match self.opcode_order {
            OpcodeOrder::Durable => Some(wire),
            OpcodeOrder::LegacyV4 => opcodes::legacy_v4_opcode(wire),
        };
        id.map(|id| id as usize)
            .filter(|&index| index < opcodes::CATALOGUE.len())
            .ok_or_else(|| "native format contains an unknown primitive opcode".into())
    }

    pub(super) fn primitive_label(&mut self) -> Result<(Primitive, u32)> {
        let index = self.primitive_index()?;
        let primitive = opcodes::CATALOGUE[index].1;
        if matches!(
            primitive,
            super::alignments::END_TEMPLATE | super::alignments::ENDV
        ) {
            return self.fail("frozen alignment template has a public primitive label");
        }
        let name = self.name_id()?;
        if let Some((canonical, _)) = pdftex_primitives().find(|&(_, item)| item == primitive)
            && (self.source_map.names[name as usize] != canonical
                || self.primitives[index] == PrimitiveUse::Labelled)
        {
            return self.fail("invalid pdfTeX compatibility label");
        }
        self.primitives[index] = PrimitiveUse::Labelled;
        Ok((primitive, name))
    }

    // Saved contexts can reference primitives before the label table. Ordinary
    // and active aliases follow it. Validate their union once all are decoded.
    pub(super) fn validate_primitive_labels(&self, mode: super::TexInputMode) -> Result<()> {
        let mut identity = 0;
        let mut extensions = [0; PDFTEX_EXTENSIONS.len()];
        for &(opcode, primitive) in opcodes::CATALOGUE {
            let usage = self.primitives[opcode as usize];
            if (opcode <= opcodes::LAST_REQUIRED_OPCODE || usage == PrimitiveUse::Referenced)
                && usage != PrimitiveUse::Labelled
                && !matches!(
                    primitive,
                    Primitive::NoexpandRelax
                        | super::alignments::END_TEMPLATE
                        | super::alignments::ENDV
                )
            {
                return self.fail("primitive has no registered diagnostic label");
            }
            if usage == PrimitiveUse::Labelled {
                if PDFTEX_IDENTITY.iter().any(|&(_, item)| item == primitive) {
                    identity += 1;
                }
                for (count, group) in extensions.iter_mut().zip(PDFTEX_EXTENSIONS) {
                    if group.iter().any(|&(_, item)| item == primitive) {
                        *count += 1;
                    }
                }
            }
        }
        // Each extension group is absent from captures made before its introduction.
        if (identity != 0 || extensions.iter().any(|&count| count != 0))
            && (identity != PDFTEX_IDENTITY.len()
                || mode != super::TexInputMode::ClassicBytes
                || extensions
                    .into_iter()
                    .zip(PDFTEX_EXTENSIONS)
                    .any(|(count, group)| count != 0 && count != group.len()))
        {
            return self.fail("inconsistent pdfTeX compatibility metadata");
        }
        Ok(())
    }

    pub(super) fn meaning(&mut self) -> Result<Meaning> {
        Ok(match self.u8()? {
            0 => {
                let value = self.u16()?;
                if value > 0x7fff {
                    return self.fail("invalid math-character meaning");
                }
                Meaning::MathCharacter(value)
            }
            1 => Meaning::Font(self.font_id()?),
            2 => {
                let index = self.primitive_index()?;
                if self.primitives[index] == PrimitiveUse::Absent {
                    self.primitives[index] = PrimitiveUse::Referenced;
                }
                Meaning::Primitive(opcodes::CATALOGUE[index].1)
            }
            3 => Meaning::Macro(self.macro_definition()?),
            4 => Meaning::Token(self.token_kind()?),
            5 => Meaning::CountRegister(self.register_id()?),
            6 => {
                let value = self.u32()?;
                if char::from_u32(value).is_none()
                    || (self.code_limits.byte_character_codes() && value > 255)
                {
                    return self.fail("invalid character-code meaning");
                }
                Meaning::CharacterCode(value)
            }
            7 => Meaning::TokenRegister(self.register_id()?),
            8 => {
                let kind = match self.u8()? {
                    0 => super::dimensions::RegisterKind::Dimen,
                    1 => super::dimensions::RegisterKind::Skip,
                    2 => super::dimensions::RegisterKind::Muskip,
                    _ => return self.fail("invalid measurement-register kind"),
                };
                Meaning::MeasurementRegister(kind, self.register_id()?)
            }
            9 => Meaning::Undefined,
            _ => return self.fail("invalid meaning tag"),
        })
    }

    #[inline]
    fn register_id(&mut self) -> Result<u16> {
        let value = self.u16()?;
        if value > self.code_limits.max_register_index() {
            return self.fail("invalid user register ID");
        }
        Ok(value)
    }

    fn token_kinds(&mut self) -> Result<Rc<[TexTokenKind]>> {
        let (id, new) = self.shared_header()?;
        if !new {
            return shared_get(&self.token_kinds, id);
        }
        shared_start(&mut self.token_kinds, id)?;
        let count = self.count(MAX_COLLECTION, 1)?;
        let mut tokens = self.vector(count)?;
        for _ in 0..count {
            tokens.push(self.token_kind()?);
        }
        self.claim(
            count
                .checked_mul(size_of::<TexTokenKind>())
                .ok_or("native format token allocation overflow")?,
        )?;
        let tokens: Rc<[TexTokenKind]> = tokens.into();
        self.token_kinds[id] = Some(Rc::clone(&tokens));
        Ok(tokens)
    }

    fn body(&mut self) -> Result<(Rc<[BodyItem]>, u16)> {
        let (id, new) = self.shared_header()?;
        if !new {
            let body = shared_get(&self.bodies, id)?;
            let usage = Macro::parameter_usage(&body);
            return Ok((body, usage));
        }
        shared_start(&mut self.bodies, id)?;
        let count = self.count(MAX_COLLECTION, 2)?;
        let scratch = std::mem::take(&mut self.body_scratch);
        let mut body = self.reserve_vector(scratch, count)?;
        let mut usage = 0;
        for _ in 0..count {
            body.push(match self.u8()? {
                0 => BodyItem::Token(self.token()?),
                1 => {
                    let parameter = self.u8()?;
                    if parameter >= 9 {
                        return self.fail("invalid macro body parameter");
                    }
                    usage |= 1 << parameter;
                    BodyItem::Parameter(parameter)
                }
                _ => return self.fail("invalid macro body tag"),
            });
        }
        self.claim(
            count
                .checked_mul(size_of::<BodyItem>())
                .ok_or("native format body allocation overflow")?,
        )?;
        let result = Rc::from(body.as_slice());
        // Charge every body in full, but only retain scratch for small macros.
        if body.capacity() <= 1024 {
            self.body_scratch = body;
        }
        self.bodies[id] = Some(Rc::clone(&result));
        Ok((result, usage))
    }

    fn macro_definition(&mut self) -> Result<Rc<Macro>> {
        let (id, new) = self.shared_header()?;
        if !new {
            return shared_get(&self.macros, id);
        }
        shared_start(&mut self.macros, id)?;
        self.claim(size_of::<Macro>() + 16)?;
        let protected = self.bool()?;
        let outer = self.bool()?;
        let mut parameter_chars = ['#'; 9];
        for ch in &mut parameter_chars {
            *ch = self.char()?;
        }
        let params = self.u8()?;
        if params > 9 {
            return self.fail("invalid macro parameter count");
        }
        let used_parameters = self.u16()?;
        let optional_default = if self.bool()? {
            Some(self.tokens()?)
        } else {
            None
        };
        if params == 0 && optional_default.is_some() {
            return self.fail("optional default without a macro parameter");
        }
        let prefix = self.token_kinds()?;
        let count = self.count(9, 4)?;
        if count != usize::from(params) {
            return self.fail("macro delimiter count differs from parameter count");
        }
        let mut delimiters = self.vector(count)?;
        for _ in 0..count {
            delimiters.push(self.token_kinds()?);
        }
        let long = self.bool()?;
        let (body, usage) = self.body()?;
        if used_parameters != usage || usage >> params != 0 {
            return self.fail("inconsistent macro body parameter usage");
        }
        let definition = self.origin()?;
        let value = Rc::new(Macro {
            protected,
            outer,
            parameter_chars,
            params,
            used_parameters,
            optional_default,
            prefix,
            delimiters,
            long,
            body,
            definition,
        });
        self.macros[id] = Some(Rc::clone(&value));
        Ok(value)
    }

    fn text(&mut self, original: Option<&Rc<str>>) -> Result<Rc<str>> {
        let (id, new) = self.shared_header()?;
        if !new {
            return shared_get(&self.texts, id);
        }
        shared_start(&mut self.texts, id)?;
        let bytes = self.bytes(super::MAX_INPUT_BYTES)?;
        // Distinct wire IDs must stay distinct when this checkpoint is saved again.
        let text = if let Some(text) = original
            && Rc::strong_count(text) == 1
            && text.as_bytes() == bytes
        {
            self.claim(bytes.len() + 16)?;
            Rc::clone(text)
        } else {
            let value =
                std::str::from_utf8(bytes).map_err(|_| "native format source is not UTF-8")?;
            self.claim(value.len() + 16)?;
            Rc::from(value)
        };
        self.texts[id] = Some(Rc::clone(&text));
        Ok(text)
    }

    pub(super) fn source_text(&mut self, original: Option<&Rc<str>>) -> Result<crate::SourceText> {
        if !self.bool()? {
            return Ok(crate::SourceText::utf8(self.text(original)?));
        }
        let (id, new) = self.shared_header()?;
        if !new {
            return self
                .source_texts
                .get(id)
                .and_then(Option::as_ref)
                .cloned()
                .ok_or_else(|| "invalid raw source identity".into());
        }
        if id != self.source_texts.len() {
            return self.fail("unordered raw source identity");
        }
        self.claim(size_of::<crate::SourceText>() + 16)?;
        self.source_texts
            .try_reserve(1)
            .map_err(|_| "could not allocate raw source identities")?;
        self.source_texts.push(None);
        let bytes = self.bytes(super::MAX_INPUT_BYTES)?;
        self.claim(
            crate::SourceText::storage_bound(bytes.len())
                .ok_or("raw source display allocation overflow")?,
        )?;
        let mut data = self.vector(bytes.len())?;
        data.extend_from_slice(bytes);
        let source = crate::SourceText::from_bytes(data)?;
        if source.is_utf8() {
            return self.fail("noncanonical raw source snapshot");
        }
        self.source_texts[id] = Some(source.clone());
        Ok(source)
    }
}

fn shared_get<T: ?Sized>(pool: &[Option<Rc<T>>], id: usize) -> Result<Rc<T>> {
    pool.get(id)
        .and_then(Option::as_ref)
        .cloned()
        .ok_or_else(|| "native format has a forward or cyclic object reference".into())
}

fn shared_start<T: ?Sized>(pool: &mut Vec<Option<Rc<T>>>, id: usize) -> Result<()> {
    if id != pool.len() {
        return Err("native format has a nonsequential object ID".into());
    }
    pool.try_reserve(1)
        .map_err(|_| "could not allocate native format identity table")?;
    pool.push(None);
    Ok(())
}
