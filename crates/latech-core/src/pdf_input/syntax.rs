use super::{Budget, PdfResult};
use std::rc::Rc;

const MAX_NESTING: usize = 64;
const MAX_STRING_BYTES: usize = 1 << 20;
const MAX_NAME_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct SourceRef {
    pub number: u32,
    pub generation: u16,
}

type Bytes = Rc<[u8]>;
pub(super) type Entry<R> = (Bytes, Value<R>);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Dictionary<R>(Rc<[Entry<R>]>);

impl<R> Dictionary<R> {
    pub fn from_ordered(entries: Vec<Entry<R>>) -> Self {
        Self(entries.into())
    }

    pub fn get(&self, key: &[u8]) -> Option<&Value<R>> {
        self.0
            .binary_search_by(|(name, _)| (**name).cmp(key))
            .ok()
            .map(|index| &self.0[index].1)
    }

    pub fn entries(&self) -> &[Entry<R>] {
        &self.0
    }

    pub fn is_name(&self, key: &[u8], name: &[u8]) -> bool {
        matches!(self.get(key), Some(Value::Name(value)) if **value == *name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value<R = SourceRef> {
    Null,
    Bool(bool),
    Integer(i64),
    Real(Bytes),
    Name(Bytes),
    String(Bytes),
    Array(Rc<[Self]>),
    Dict(Dictionary<R>),
    Ref(R),
}

impl<R> Value<R> {
    pub fn integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    pub fn numeric(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Real(bytes) => std::str::from_utf8(bytes).ok()?.parse().ok(),
            _ => None,
        }
    }

    pub fn dictionary(&self) -> Option<&Dictionary<R>> {
        match self {
            Self::Dict(value) => Some(value),
            _ => None,
        }
    }

    pub fn optional(&self) -> Option<&Self> {
        (!matches!(self, Self::Null)).then_some(self)
    }
}

pub(super) struct Syntax<'a> {
    pub bytes: &'a [u8],
    pub offset: usize,
}

impl<'a> Syntax<'a> {
    pub fn new(bytes: &'a [u8], offset: usize) -> Self {
        Self { bytes, offset }
    }

    pub fn error(&self, description: impl std::fmt::Display) -> String {
        format!("{description} at byte {}", self.offset)
    }

    pub fn skip_space(&mut self) {
        while let Some(&next) = self.bytes.get(self.offset) {
            match next {
                b'%' => {
                    let remain = &self.bytes[self.offset..];
                    self.offset += remain
                        .iter()
                        .position(|byte| matches!(byte, b'\r' | b'\n'))
                        .unwrap_or(remain.len());
                }
                next if whitespace(next) => self.offset += 1,
                _ => break,
            }
        }
    }

    pub fn at_end(&mut self) -> bool {
        self.skip_space();
        self.offset == self.bytes.len()
    }

    pub fn atom(&mut self) -> &'a [u8] {
        self.skip_space();
        let start = self.offset;
        while self
            .bytes
            .get(self.offset)
            .is_some_and(|&byte| !separator(byte))
        {
            self.offset += 1;
        }
        &self.bytes[start..self.offset]
    }

    pub fn matches_keyword(&mut self, keyword: &[u8]) -> bool {
        self.skip_space();
        self.exact_keyword(keyword)
    }

    pub fn exact_keyword(&mut self, keyword: &[u8]) -> bool {
        let remain = &self.bytes[self.offset..];
        if remain.starts_with(keyword)
            && remain
                .get(keyword.len())
                .is_none_or(|&byte| separator(byte))
        {
            self.offset += keyword.len();
            return true;
        }
        false
    }

    pub fn unsigned(&mut self, field: &str) -> PdfResult<u64> {
        let bytes = self.atom();
        if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
            return Err(self.error(format_args!("expected {field}")));
        }
        decimal(bytes).ok_or_else(|| self.error(format_args!("{field} out of range")))
    }

    pub fn value(&mut self, budget: &mut Budget) -> PdfResult<Value> {
        self.nested(budget, 0)
    }

    fn nested(&mut self, budget: &mut Budget, depth: usize) -> PdfResult<Value> {
        if depth == MAX_NESTING {
            return Err(self.error("PDF object nesting limit exceeded"));
        }
        budget.retain(size_of::<Value>())?;
        self.skip_space();
        match self.bytes.get(self.offset) {
            Some(b'/') => Ok(Value::Name(self.name(budget)?)),
            Some(b'(') => Ok(Value::String(self.literal_string(budget)?)),
            Some(b'<') if self.bytes.get(self.offset + 1) == Some(&b'<') => {
                self.offset += 2;
                let entries = self.dictionary_entries(budget, depth, b">>")?;
                Ok(Value::Dict(entries))
            }
            Some(b'<') => Ok(Value::String(self.hex_string(budget)?)),
            Some(b'[') => {
                self.offset += 1;
                let mut values = Vec::new();
                loop {
                    self.skip_space();
                    if self.bytes.get(self.offset) == Some(&b']') {
                        self.offset += 1;
                        return Ok(Value::Array(values.into()));
                    }
                    values.push(self.nested(budget, depth + 1)?);
                }
            }
            _ => match self.atom() {
                b"null" => Ok(Value::Null),
                b"true" => Ok(Value::Bool(true)),
                b"false" => Ok(Value::Bool(false)),
                number => self.number_or_reference(number, budget),
            },
        }
    }

    pub fn attribute_entries(&mut self, budget: &mut Budget) -> PdfResult<Dictionary<SourceRef>> {
        self.dictionary_entries(budget, 0, b"")
    }

    pub(super) fn attribute_entries_ordered(
        &mut self,
        budget: &mut Budget,
    ) -> PdfResult<Vec<Entry<SourceRef>>> {
        self.dictionary_entry_values(budget, 0, b"")
    }

    fn dictionary_entries(
        &mut self,
        budget: &mut Budget,
        depth: usize,
        terminator: &[u8],
    ) -> PdfResult<Dictionary<SourceRef>> {
        let mut entries = self.dictionary_entry_values(budget, depth, terminator)?;
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(self.error("duplicate PDF dictionary key"));
        }
        Ok(Dictionary::from_ordered(entries))
    }

    fn dictionary_entry_values(
        &mut self,
        budget: &mut Budget,
        depth: usize,
        terminator: &[u8],
    ) -> PdfResult<Vec<Entry<SourceRef>>> {
        let mut entries = Vec::<Entry<SourceRef>>::new();
        loop {
            self.skip_space();
            if if terminator.is_empty() {
                self.offset == self.bytes.len()
            } else {
                self.bytes[self.offset..].starts_with(terminator)
            } {
                self.offset += terminator.len();
                break;
            }
            budget.retain(size_of::<Bytes>())?;
            entries.push((self.name(budget)?, self.nested(budget, depth + 1)?));
        }
        Ok(entries)
    }

    fn number_or_reference(&mut self, bytes: &[u8], budget: &mut Budget) -> PdfResult<Value> {
        let (negative, unsigned) = match bytes {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            _ => (false, bytes),
        };
        let digits = unsigned.iter().filter(|byte| byte.is_ascii_digit()).count();
        let real = match unsigned.len() - digits {
            0 => false,
            1 => unsigned.contains(&b'.'),
            _ => return Err(self.error("expected a PDF value")),
        };
        if digits == 0 || digits + usize::from(real) != unsigned.len() {
            return Err(self.error("expected a PDF value"));
        }
        if bytes.len() > 128 {
            return Err(self.error("PDF number exceeds 128 bytes"));
        }
        if real {
            budget.retain(bytes.len())?;
            return Ok(Value::Real(Rc::from(bytes)));
        }
        let integer = decimal(unsigned)
            .and_then(|magnitude| {
                if negative {
                    0_i64.checked_sub_unsigned(magnitude)
                } else {
                    i64::try_from(magnitude).ok()
                }
            })
            .ok_or_else(|| self.error("PDF integer out of range"))?;
        let cursor = self.offset;
        self.skip_space();
        if !self.bytes.get(self.offset).is_some_and(u8::is_ascii_digit) {
            self.offset = cursor;
            return Ok(Value::Integer(integer));
        }
        let generation = self.atom();
        if generation.iter().all(u8::is_ascii_digit) && self.matches_keyword(b"R") {
            let number = u32::try_from(integer)
                .ok()
                .filter(|&value| value != 0 && unsigned.len() == bytes.len())
                .ok_or_else(|| self.error("PDF reference object number out of range"))?;
            let generation = decimal(generation)
                .and_then(|value| u16::try_from(value).ok())
                .ok_or_else(|| self.error("PDF reference generation out of range"))?;
            return Ok(Value::Ref(SourceRef { number, generation }));
        }
        self.offset = cursor;
        Ok(Value::Integer(integer))
    }

    fn name(&mut self, budget: &mut Budget) -> PdfResult<Bytes> {
        if self.bytes.get(self.offset) != Some(&b'/') {
            return Err(self.error("expected a PDF dictionary name"));
        }
        self.offset += 1;
        let rest = &self.bytes[self.offset..];
        let length = rest
            .iter()
            .position(|&byte| separator(byte) || byte == b'#')
            .unwrap_or(rest.len());
        // Escapes and failing limits take the byte-at-a-time path below.
        if rest.get(length) != Some(&b'#') && length <= MAX_NAME_BYTES && budget.can_retain(length)
        {
            budget.retain(length)?;
            self.offset += length;
            return Ok(Rc::from(&rest[..length]));
        }
        let mut bytes = Vec::new();
        while let Some(&next) = self.bytes.get(self.offset) {
            if separator(next) {
                break;
            }
            self.offset += 1;
            let byte = if next == b'#' {
                let digits = self.bytes.get(self.offset..self.offset + 2);
                let Some([high, low]) = digits.and_then(|digits| digits.first_chunk::<2>()) else {
                    return Err(self.error("truncated PDF name escape"));
                };
                let pair = hex(*high).zip(hex(*low));
                let Some(decoded) = pair.map(|(high, low)| high * 16 + low).filter(|&b| b != 0)
                else {
                    return Err(self.error("invalid PDF name escape"));
                };
                self.offset += 2;
                decoded
            } else {
                next
            };
            if bytes.len() == MAX_NAME_BYTES {
                return Err(self.error("PDF name exceeds 4096 bytes"));
            }
            budget.retain(1)?;
            bytes.push(byte);
        }
        Ok(bytes.into())
    }

    fn literal_string(&mut self, budget: &mut Budget) -> PdfResult<Bytes> {
        self.offset += 1;
        let mut bytes = Vec::new();
        let mut nesting = 1;
        while let Some(&next) = self.bytes.get(self.offset) {
            self.offset += 1;
            let byte = match next {
                b'(' => {
                    nesting += 1;
                    if nesting > MAX_NESTING {
                        return Err(self.error("PDF literal string nesting limit exceeded"));
                    }
                    next
                }
                b')' => {
                    nesting -= 1;
                    if nesting == 0 {
                        return Ok(bytes.into());
                    }
                    next
                }
                b'\r' => {
                    self.skip_lf();
                    b'\n'
                }
                b'\\' => {
                    let escaped = *self
                        .bytes
                        .get(self.offset)
                        .ok_or_else(|| self.error("truncated PDF literal string escape"))?;
                    self.offset += 1;
                    match escaped {
                        b'\n' => continue,
                        b'\r' => {
                            self.skip_lf();
                            continue;
                        }
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'b' => 8,
                        b'f' => 12,
                        digit @ b'0'..=b'7' => self.octal(digit),
                        _ => escaped,
                    }
                }
                _ => next,
            };
            self.push_string_byte(&mut bytes, byte, budget)?;
        }
        Err(self.error("unterminated PDF literal string"))
    }

    fn skip_lf(&mut self) {
        if self.bytes.get(self.offset) == Some(&b'\n') {
            self.offset += 1;
        }
    }

    fn octal(&mut self, first: u8) -> u8 {
        let mut value = first - b'0';
        for _ in 0..2 {
            match self.bytes.get(self.offset) {
                Some(byte @ b'0'..=b'7') => {
                    self.offset += 1;
                    value = value.wrapping_mul(8).wrapping_add(byte - b'0');
                }
                _ => break,
            }
        }
        value
    }

    fn hex_string(&mut self, budget: &mut Budget) -> PdfResult<Bytes> {
        self.offset += 1;
        let mut bytes = Vec::new();
        let mut high = None;
        while let Some(&next) = self.bytes.get(self.offset) {
            self.offset += 1;
            if whitespace(next) {
                continue;
            }
            if next == b'>' {
                if let Some(high) = high {
                    self.push_string_byte(&mut bytes, high * 16, budget)?;
                }
                return Ok(bytes.into());
            }
            let low =
                hex(next).ok_or_else(|| self.error("invalid PDF hexadecimal string digit"))?;
            if let Some(high) = high.take() {
                self.push_string_byte(&mut bytes, high * 16 + low, budget)?;
            } else {
                high = Some(low);
            }
        }
        Err(self.error("unterminated PDF hexadecimal string"))
    }

    fn push_string_byte(
        &self,
        bytes: &mut Vec<u8>,
        byte: u8,
        budget: &mut Budget,
    ) -> PdfResult<()> {
        if bytes.len() == MAX_STRING_BYTES {
            return Err(self.error("PDF string exceeds 1 MiB"));
        }
        budget.retain(1)?;
        bytes.push(byte);
        Ok(())
    }
}

fn decimal(digits: &[u8]) -> Option<u64> {
    digits.iter().try_fold(0_u64, |value, &digit| {
        value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
    })
}

pub(super) fn whitespace(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

pub(super) fn separator(byte: u8) -> bool {
    whitespace(byte)
        || matches!(
            byte,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
