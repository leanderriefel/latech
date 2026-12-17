//! Dependency-free, owned JSON values and a bounded UTF-8 wire codec.
//!
//! The syntax follows RFC 8259. Strings contain Unicode scalar values: invalid
//! UTF-8, unescaped controls, and unpaired UTF-16 surrogate escapes are rejected.
//! The last rule is an explicit interoperability restriction on the escape
//! grammar discussed in RFC 8259 section 8.2. A leading BOM is rejected.
//!
//! Number text is preserved, including large integers, exponents, and negative
//! zero. Integer accessors accept only integer *lexemes* and check their range;
//! they never convert through floating point. `as_f64` is explicitly approximate
//! and returns `None` on overflow to infinity. Object names are compared after
//! unescaping, with the last occurrence winning. Objects iterate in name order.
//! Duplicate fields still consume all parsing limits before consolidation.
//!
//! Parsing bounds input bytes, container nesting, value/name nodes, aggregate
//! decoded string bytes, fields/elements per container, and requested backing
//! storage. Limits are checked before the corresponding allocations. Storage
//! accounting conservatively accumulates every requested buffer capacity during
//! growth, without refunding replaced buffers or discarded duplicate members.
//! It does not measure allocator
//! metadata, allocator rounding, the caller's input, stack space, or process
//! RSS. Allocator refusal is reported where Rust's fallible reservation API
//! permits it. Serialization first measures the complete output under its
//! limits without allocating, then reserves once. These bounds apply to the
//! codec, not to caller-owned strings/vectors or general-purpose AST builders.
//!
//! Both codec operations enforce a hard container nesting ceiling of 128 even
//! when callers configure limits. This keeps their recursive traversal and the
//! destruction of parsed values bounded. Programmatically built ASTs remain
//! the caller's responsibility; in particular, building arbitrarily deep owned
//! trees can exceed Rust's recursive clone/drop stack budget.

use std::fmt::{self, Write};
use std::mem::size_of;

/// The implementation's hard ceiling for nested arrays and objects.
pub const MAX_DEPTH: usize = 128;

/// Limits for one parse operation. All byte counts are bytes, not characters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub max_input_bytes: usize,
    /// A root scalar has depth zero; a root array or object has depth one.
    pub max_depth: usize,
    /// Each value and each object name counts as one node, including duplicates.
    pub max_nodes: usize,
    /// Aggregate decoded UTF-8 bytes of object names and string values.
    pub max_string_bytes: usize,
    /// Maximum fields in each object, before duplicate consolidation.
    pub max_object_members: usize,
    pub max_array_elements: usize,
    /// Requested backing storage, with conservative buffer growth accounting.
    pub max_allocation_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 16 * 1024 * 1024,
            max_depth: MAX_DEPTH,
            max_nodes: 262_144,
            max_string_bytes: 16 * 1024 * 1024,
            max_object_members: 65_536,
            max_array_elements: 262_144,
            max_allocation_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Limits checked before serialization allocates its output buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutputLimit {
    pub max_bytes: usize,
    pub max_depth: usize,
    /// Values and object names count exactly as for [`Limits::max_nodes`].
    pub max_nodes: usize,
}

impl Default for OutputLimit {
    fn default() -> Self {
        Self {
            max_bytes: 64 * 1024 * 1024,
            max_depth: MAX_DEPTH,
            max_nodes: 262_144,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JsonErrorKind {
    UnexpectedEnd,
    UnexpectedToken,
    TrailingCharacters,
    InvalidUtf8,
    InvalidEscape,
    InvalidUnicodeEscape,
    UnpairedSurrogate,
    UnescapedControl,
    InvalidNumber,
    UnorderedKey,
    NonFiniteNumber,
    InputLimit,
    DepthLimit,
    NodeLimit,
    StringLimit,
    ObjectLimit,
    ArrayLimit,
    AllocationLimit,
    OutputLimit,
    AllocationFailed,
    InvalidLimit,
}

/// An allocation-free error. Parse and number-lexeme validation offsets are
/// zero-based UTF-8 byte offsets into their inputs. Other construction and
/// serialization errors have offset zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JsonError {
    pub kind: JsonErrorKind,
    pub offset: usize,
}

impl JsonError {
    const fn new(kind: JsonErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }

    /// Resource/configuration policy failures, as distinct from syntax errors.
    /// Unicode scalar restrictions are exposed by their own error kinds.
    pub fn is_limit(self) -> bool {
        matches!(
            self.kind,
            JsonErrorKind::InputLimit
                | JsonErrorKind::DepthLimit
                | JsonErrorKind::NodeLimit
                | JsonErrorKind::StringLimit
                | JsonErrorKind::ObjectLimit
                | JsonErrorKind::ArrayLimit
                | JsonErrorKind::AllocationLimit
                | JsonErrorKind::OutputLimit
                | JsonErrorKind::InvalidLimit
        )
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self.kind {
            JsonErrorKind::UnexpectedEnd => "unexpected end of JSON input",
            JsonErrorKind::UnexpectedToken => "unexpected JSON token",
            JsonErrorKind::TrailingCharacters => "characters after the JSON value",
            JsonErrorKind::InvalidUtf8 => "JSON input is not UTF-8",
            JsonErrorKind::InvalidEscape => "invalid JSON string escape",
            JsonErrorKind::InvalidUnicodeEscape => "invalid JSON Unicode escape",
            JsonErrorKind::UnpairedSurrogate => "unpaired JSON surrogate escape",
            JsonErrorKind::UnescapedControl => "unescaped JSON string control character",
            JsonErrorKind::UnorderedKey => "JSON object names must be in strictly increasing order",
            JsonErrorKind::InvalidNumber => "invalid JSON number",
            JsonErrorKind::NonFiniteNumber => "non-finite numbers are not JSON numbers",
            JsonErrorKind::InputLimit => "JSON input byte limit exceeded",
            JsonErrorKind::DepthLimit => "JSON nesting limit exceeded",
            JsonErrorKind::NodeLimit => "JSON node limit exceeded",
            JsonErrorKind::StringLimit => "JSON decoded string byte limit exceeded",
            JsonErrorKind::ObjectLimit => "JSON object field limit exceeded",
            JsonErrorKind::ArrayLimit => "JSON array element limit exceeded",
            JsonErrorKind::AllocationLimit => "JSON backing storage limit exceeded",
            JsonErrorKind::OutputLimit => "JSON output byte limit exceeded",
            JsonErrorKind::AllocationFailed => "could not allocate JSON backing storage",
            JsonErrorKind::InvalidLimit => "JSON depth limit exceeds implementation ceiling",
        };
        write!(out, "{message} at byte {}", self.offset)
    }
}

impl std::error::Error for JsonError {}

/// A validated, exact JSON number lexeme. Equality compares lexemes, not their
/// mathematical values: `1`, `1.0`, and `1e0` are distinct representations.
#[derive(Clone)]
pub struct Number(NumberRepr);

const INLINE_NUMBER_BYTES: usize = 15;

#[derive(Clone)]
enum NumberRepr {
    Inline {
        bytes: [u8; INLINE_NUMBER_BYTES],
        len: u8,
    },
    Heap(String),
}

#[inline(always)]
fn inline_number(bytes: &[u8]) -> [u8; INLINE_NUMBER_BYTES] {
    let mut out = [0u8; INLINE_NUMBER_BYTES];
    if bytes.len() >= 8 {
        let head: [u8; 8] = bytes[..8].try_into().unwrap();
        out[..8].copy_from_slice(&head);
        match &bytes[8..] {
            [] => {}
            [a] => out[8] = *a,
            [a, b] => {
                out[8] = *a;
                out[9] = *b;
            }
            [a, b, c] => {
                out[8] = *a;
                out[9] = *b;
                out[10] = *c;
            }
            [a, b, c, d] => {
                out[8] = *a;
                out[9] = *b;
                out[10] = *c;
                out[11] = *d;
            }
            [a, b, c, d, e] => {
                out[8] = *a;
                out[9] = *b;
                out[10] = *c;
                out[11] = *d;
                out[12] = *e;
            }
            [a, b, c, d, e, f] => {
                out[8] = *a;
                out[9] = *b;
                out[10] = *c;
                out[11] = *d;
                out[12] = *e;
                out[13] = *f;
            }
            [a, b, c, d, e, f, g] => {
                out[8] = *a;
                out[9] = *b;
                out[10] = *c;
                out[11] = *d;
                out[12] = *e;
                out[13] = *f;
                out[14] = *g;
            }
            _ => unreachable!("bounded inline number length"),
        }
    } else {
        match bytes {
            [] => {}
            [a] => out[0] = *a,
            [a, b] => {
                out[0] = *a;
                out[1] = *b;
            }
            [a, b, c] => {
                out[0] = *a;
                out[1] = *b;
                out[2] = *c;
            }
            [a, b, c, d] => {
                out[0] = *a;
                out[1] = *b;
                out[2] = *c;
                out[3] = *d;
            }
            [a, b, c, d, e] => {
                out[0] = *a;
                out[1] = *b;
                out[2] = *c;
                out[3] = *d;
                out[4] = *e;
            }
            [a, b, c, d, e, f] => {
                out[0] = *a;
                out[1] = *b;
                out[2] = *c;
                out[3] = *d;
                out[4] = *e;
                out[5] = *f;
            }
            [a, b, c, d, e, f, g] => {
                out[0] = *a;
                out[1] = *b;
                out[2] = *c;
                out[3] = *d;
                out[4] = *e;
                out[5] = *f;
                out[6] = *g;
            }
            _ => unreachable!("bounded inline number length"),
        }
    }
    out
}

impl Number {
    fn from_u32(mut value: u32) -> Self {
        let len = value.checked_ilog10().unwrap_or(0) as usize + 1;
        let mut bytes = [0; INLINE_NUMBER_BYTES];
        for digit in bytes[..len].iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            value /= 10;
        }
        Self(NumberRepr::Inline {
            bytes,
            len: len as u8,
        })
    }

    fn from_text(text: &str, offset: usize) -> Result<Self, JsonError> {
        let bytes = text.as_bytes();
        if bytes.len() <= INLINE_NUMBER_BYTES {
            Ok(Self(NumberRepr::Inline {
                bytes: inline_number(bytes),
                len: bytes.len() as u8,
            }))
        } else {
            Ok(Self(NumberRepr::Heap(copy_string(text, offset)?)))
        }
    }

    fn from_bounded_text(text: &str) -> Self {
        let bytes = text.as_bytes();
        if bytes.len() <= INLINE_NUMBER_BYTES {
            Self(NumberRepr::Inline {
                bytes: inline_number(bytes),
                len: bytes.len() as u8,
            })
        } else {
            Self(NumberRepr::Heap(text.to_owned()))
        }
    }

    fn as_bytes(&self) -> &[u8] {
        match &self.0 {
            NumberRepr::Inline { bytes, len } => &bytes[..usize::from(*len)],
            NumberRepr::Heap(text) => text.as_bytes(),
        }
    }

    /// Accepts exactly one number, with no surrounding whitespace.
    pub fn from_lexeme(text: &str) -> Result<Self, JsonError> {
        let end = number_end(text.as_bytes(), 0)?;
        if end != text.len() {
            return Err(JsonError::new(JsonErrorKind::InvalidNumber, end));
        }
        Self::from_text(text, 0)
    }

    /// Formats a finite binary64 value using Rust's round-trippable number
    /// formatting. Non-finite input is an explicit error, never JSON null.
    pub fn from_f64(value: f64) -> Result<Self, JsonError> {
        if !value.is_finite() {
            return Err(JsonError::new(JsonErrorKind::NonFiniteNumber, 0));
        }
        let mut text = NumberText::default();
        write!(text, "{value:?}").map_err(|_| JsonError::new(JsonErrorKind::InvalidNumber, 0))?;
        let text = std::str::from_utf8(&text.bytes[..text.len])
            .map_err(|_| JsonError::new(JsonErrorKind::InvalidNumber, 0))?;
        Self::from_lexeme(text)
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            NumberRepr::Inline { bytes, len } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).expect("validated number lexeme")
            }
            NumberRepr::Heap(text) => text,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_str().parse().ok()
    }

    /// A minus sign, including the lexeme `-0`, is rejected for unsigned access.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_str().parse().ok()
    }

    pub fn as_i32(&self) -> Option<i32> {
        self.as_i64().and_then(|value| i32::try_from(value).ok())
    }

    pub fn as_u32(&self) -> Option<u32> {
        self.as_u64().and_then(|value| u32::try_from(value).ok())
    }

    /// Approximate binary64 conversion; may round or underflow. Integral IDs
    /// should use the checked integer accessors instead.
    pub fn as_f64(&self) -> Option<f64> {
        self.as_str()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    }
}

// A bounded stack sink keeps floating-point formatting allocation-free until
// its complete, validated lexeme can be reserved through the fallible API.
struct NumberText {
    bytes: [u8; 48],
    len: usize,
}

impl Default for NumberText {
    fn default() -> Self {
        Self {
            bytes: [0; 48],
            len: 0,
        }
    }
}

impl Write for NumberText {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        let target = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        target.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for Number {}

impl fmt::Debug for Number {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_tuple("Number").field(&self.as_str()).finish()
    }
}

impl fmt::Display for Number {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}

#[derive(Clone)]
struct Member {
    name: String,
    value: Value,
    // Input offsets increase with source order. Builders use insertion order.
    order: usize,
}

impl PartialEq for Member {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.value == other.value
    }
}

impl Eq for Member {}

/// Sorted, unique object members. Lookups are logarithmic; parser duplicate
/// handling sorts once, avoiding quadratic scans of adversarial object names.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct Object {
    members: Vec<Member>,
}

impl Object {
    pub const fn new() -> Self {
        Self {
            members: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.index(name)
            .ok()
            .map(|index| &self.members[index].value)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.index(name)
            .ok()
            .map(|index| &mut self.members[index].value)
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.index(name).is_ok()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&String, &Value)> {
        self.members
            .iter()
            .map(|member| (&member.name, &member.value))
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &String> {
        self.members.iter().map(|member| &member.name)
    }

    /// Inserts or replaces one field. This builder has no codec byte budget;
    /// callers already own the supplied name and value. Reservation is fallible.
    pub fn insert(&mut self, name: String, value: Value) -> Result<Option<Value>, JsonError> {
        match self.index(&name) {
            Ok(index) => Ok(Some(std::mem::replace(
                &mut self.members[index].value,
                value,
            ))),
            Err(index) => {
                self.members
                    .try_reserve(1)
                    .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, 0))?;
                self.members.insert(
                    index,
                    Member {
                        name,
                        value,
                        order: 0,
                    },
                );
                Ok(None)
            }
        }
    }

    /// Collects fields, sorts once, and applies last-value-wins semantics.
    pub fn try_from_iter(
        fields: impl IntoIterator<Item = (String, Value)>,
    ) -> Result<Self, JsonError> {
        let mut object = Self::new();
        for (name, value) in fields {
            object
                .members
                .try_reserve(1)
                .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, 0))?;
            let order = object.members.len();
            object.members.push(Member { name, value, order });
        }
        object.consolidate();
        Ok(object)
    }

    pub fn into_members(self) -> impl ExactSizeIterator<Item = (String, Value)> {
        self.members
            .into_iter()
            .map(|member| (member.name, member.value))
    }

    fn index(&self, name: &str) -> Result<usize, usize> {
        self.members
            .binary_search_by(|member| member.name.as_str().cmp(name))
    }

    fn consolidate(&mut self) {
        self.members.sort_unstable_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| right.order.cmp(&left.order))
        });
        self.members
            .dedup_by(|later, earlier| later.name == earlier.name);
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_map().entries(self.iter()).finish()
    }
}

/// Owned JSON values. Checked getters never synthesize a missing null value.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

impl Value {
    pub fn object(fields: impl IntoIterator<Item = (String, Value)>) -> Result<Self, JsonError> {
        Object::try_from_iter(fields).map(Self::Object)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<&Number> {
        match self {
            Self::Number(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_number().and_then(Number::as_i64)
    }

    pub fn as_u64(&self) -> Option<u64> {
        self.as_number().and_then(Number::as_u64)
    }

    pub fn as_i32(&self) -> Option<i32> {
        self.as_number().and_then(Number::as_i32)
    }

    pub fn as_u32(&self) -> Option<u32> {
        self.as_number().and_then(Number::as_u32)
    }

    pub fn as_f64(&self) -> Option<f64> {
        self.as_number().and_then(Number::as_f64)
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.as_object().and_then(|object| object.get(name))
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.as_object_mut().and_then(|object| object.get_mut(name))
    }

    pub fn get_index(&self, index: usize) -> Option<&Value> {
        self.as_array().and_then(|array| array.get(index))
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Number> for Value {
    fn from(value: Number) -> Self {
        Self::Number(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Self::Array(value)
    }
}

impl From<Object> for Value {
    fn from(value: Object) -> Self {
        Self::Object(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

macro_rules! integer_conversions {
    ($($ty:ty),* $(,)?) => {$(
        impl From<$ty> for Number {
            fn from(value: $ty) -> Self {
                if value as u128 <= u128::from(u32::MAX) {
                    return Self::from_u32(value as u32);
                }
                let mut text = NumberText::default();
                write!(text, "{value}").expect("bounded integer formatting");
                let text = std::str::from_utf8(&text.bytes[..text.len])
                    .expect("integer formatting is ASCII");
                Self::from_bounded_text(text)
            }
        }
        impl From<$ty> for Value {
            fn from(value: $ty) -> Self {
                Self::Number(Number::from(value))
            }
        }
    )*};
}

integer_conversions!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

fn copy_string(text: &str, offset: usize) -> Result<String, JsonError> {
    let mut result = String::new();
    result
        .try_reserve_exact(text.len())
        .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, offset))?;
    result.push_str(text);
    Ok(result)
}

struct AllocationBudget {
    used: usize,
    limit: usize,
}

impl AllocationBudget {
    fn check_add(&self, bytes: usize, offset: usize) -> Result<usize, JsonError> {
        self.used
            .checked_add(bytes)
            .filter(|total| *total <= self.limit)
            .ok_or_else(|| JsonError::new(JsonErrorKind::AllocationLimit, offset))
    }

    fn charge(&mut self, bytes: usize, offset: usize) -> Result<(), JsonError> {
        self.used = self.check_add(bytes, offset)?;
        Ok(())
    }

    fn reserve_slot<T>(
        &mut self,
        vector: &mut Vec<T>,
        max_items: usize,
        offset: usize,
    ) -> Result<(), JsonError> {
        if vector.len() < vector.capacity() {
            return Ok(());
        }
        let needed = vector
            .len()
            .checked_add(1)
            .ok_or_else(|| JsonError::new(JsonErrorKind::AllocationLimit, offset))?;
        let capacity = vector
            .capacity()
            .saturating_mul(2)
            .max(4)
            .min(max_items)
            .max(needed);
        let bytes = capacity
            .checked_mul(size_of::<T>())
            .ok_or_else(|| JsonError::new(JsonErrorKind::AllocationLimit, offset))?;
        // Counting each full request (never refunding the previous buffer)
        // bounds growth without assuming that the allocator grows in place or
        // that try_reserve_exact returns precisely the requested capacity.
        self.charge(bytes, offset)?;
        vector
            .try_reserve_exact(capacity - vector.len())
            .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, offset))?;
        Ok(())
    }
}

/// Parses exactly one UTF-8 JSON value and consumes all allowed whitespace.
pub fn parse(input: &[u8], limits: Limits) -> Result<Value, JsonError> {
    if limits.max_depth > MAX_DEPTH {
        return Err(JsonError::new(JsonErrorKind::InvalidLimit, 0));
    }
    if input.len() > limits.max_input_bytes {
        return Err(JsonError::new(
            JsonErrorKind::InputLimit,
            limits.max_input_bytes,
        ));
    }
    let input = std::str::from_utf8(input)
        .map_err(|error| JsonError::new(JsonErrorKind::InvalidUtf8, error.valid_up_to()))?;
    let mut parser = Parser {
        input,
        cursor: 0,
        nodes: 0,
        string_bytes: 0,
        allocation: AllocationBudget {
            used: 0,
            limit: limits.max_allocation_bytes,
        },
        limits,
    };
    parser.whitespace();
    let result = parser.value(0)?;
    parser.whitespace();
    if parser.cursor != input.len() {
        return Err(JsonError::new(
            JsonErrorKind::TrailingCharacters,
            parser.cursor,
        ));
    }
    Ok(result)
}

struct Parser<'a> {
    input: &'a str,
    cursor: usize,
    nodes: usize,
    string_bytes: usize,
    allocation: AllocationBudget,
    limits: Limits,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.cursor).copied()
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.cursor += 1;
        }
    }

    fn node(&mut self) -> Result<(), JsonError> {
        if self.nodes >= self.limits.max_nodes {
            return Err(JsonError::new(JsonErrorKind::NodeLimit, self.cursor));
        }
        self.nodes += 1;
        Ok(())
    }

    fn depth(&self, depth: usize) -> Result<(), JsonError> {
        if depth > self.limits.max_depth {
            return Err(JsonError::new(JsonErrorKind::DepthLimit, self.cursor));
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.node()?;
        match self.peek() {
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(depth + 1),
            Some(b'{') => self.object(depth + 1),
            Some(b'-' | b'0'..=b'9') => self.number(),
            None => Err(JsonError::new(JsonErrorKind::UnexpectedEnd, self.cursor)),
            _ => Err(JsonError::new(JsonErrorKind::UnexpectedToken, self.cursor)),
        }
    }

    #[inline(always)]
    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.cursor;
        let input = self.input.as_bytes();
        let end = number_end(input, start)?;
        self.cursor = end;
        let bytes = &input[start..end];
        self.allocation.charge(bytes.len(), start)?;
        let number = if bytes.len() <= INLINE_NUMBER_BYTES {
            Number(NumberRepr::Inline {
                bytes: inline_number(bytes),
                len: bytes.len() as u8,
            })
        } else {
            let text = &self.input[start..end];
            Number(NumberRepr::Heap(copy_string(text, start)?))
        };
        Ok(Value::Number(number))
    }

    fn literal(&mut self, text: &[u8]) -> Result<(), JsonError> {
        for &expected in text {
            match self.peek() {
                Some(actual) if actual == expected => self.cursor += 1,
                None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, self.cursor)),
                _ => return Err(JsonError::new(JsonErrorKind::UnexpectedToken, self.cursor)),
            }
        }
        Ok(())
    }

    fn string(&mut self) -> Result<String, JsonError> {
        let start = self.cursor;
        let input = self.input;
        let bytes = input.as_bytes();
        let remaining = self.limits.max_string_bytes - self.string_bytes;
        let mut decoded = 0usize;
        let mut cursor = start + 1;
        let mut raw_start = cursor;
        let mut escaped = false;
        let end;
        loop {
            cursor = scan_plain(bytes, cursor);
            match bytes.get(cursor) {
                Some(b'"') => {
                    add_decoded(&mut decoded, cursor - raw_start, remaining, start)?;
                    end = cursor + 1;
                    break;
                }
                Some(b'\\') => {
                    add_decoded(&mut decoded, cursor - raw_start, remaining, start)?;
                    let (value, next) = escape(bytes, cursor)?;
                    add_decoded(&mut decoded, value.len_utf8(), remaining, start)?;
                    cursor = next;
                    raw_start = cursor;
                    escaped = true;
                }
                Some(0..=0x1f) => {
                    return Err(JsonError::new(JsonErrorKind::UnescapedControl, cursor));
                }
                Some(_) => unreachable!("scan_plain stops at string delimiters or controls"),
                None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, cursor)),
            }
        }
        self.allocation.charge(decoded, start)?;
        let mut result = String::new();
        result
            .try_reserve_exact(decoded)
            .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, start))?;
        if escaped {
            let mut cursor = start + 1;
            let mut raw_start = cursor;
            loop {
                cursor = scan_plain(bytes, cursor);
                match bytes.get(cursor) {
                    Some(b'"') => {
                        result.push_str(&input[raw_start..cursor]);
                        break;
                    }
                    Some(b'\\') => {
                        result.push_str(&input[raw_start..cursor]);
                        let (value, next) = escape(bytes, cursor)?;
                        result.push(value);
                        cursor = next;
                        raw_start = cursor;
                    }
                    _ => unreachable!("validated string"),
                }
            }
        } else {
            result.push_str(&input[start + 1..end - 1]);
        }
        self.string_bytes += decoded;
        self.cursor = end;
        Ok(result)
    }

    fn array(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.depth(depth)?;
        self.cursor += 1;
        self.whitespace();
        let mut values = Vec::new();
        if self.peek() == Some(b']') {
            self.cursor += 1;
            return Ok(Value::Array(values));
        }
        loop {
            if values.len() >= self.limits.max_array_elements {
                return Err(JsonError::new(JsonErrorKind::ArrayLimit, self.cursor));
            }
            self.allocation.reserve_slot(
                &mut values,
                self.limits.max_array_elements.min(self.limits.max_nodes),
                self.cursor,
            )?;
            match self.peek() {
                Some(b'-' | b'0'..=b'9') => {
                    self.node()?;
                    values.push(self.number()?);
                }
                Some(b'"') => {
                    self.node()?;
                    values.push(Value::String(self.string()?));
                }
                _ => values.push(self.value(depth)?),
            }
            self.whitespace();
            match self.peek() {
                Some(b']') => {
                    self.cursor += 1;
                    return Ok(Value::Array(values));
                }
                Some(b',') => {
                    self.cursor += 1;
                    self.whitespace();
                }
                None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, self.cursor)),
                _ => return Err(JsonError::new(JsonErrorKind::UnexpectedToken, self.cursor)),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.depth(depth)?;
        self.cursor += 1;
        self.whitespace();
        let mut object = Object::new();
        if self.peek() == Some(b'}') {
            self.cursor += 1;
            return Ok(Value::Object(object));
        }
        loop {
            if object.members.len() >= self.limits.max_object_members {
                return Err(JsonError::new(JsonErrorKind::ObjectLimit, self.cursor));
            }
            if self.peek() != Some(b'"') {
                let kind = if self.peek().is_none() {
                    JsonErrorKind::UnexpectedEnd
                } else {
                    JsonErrorKind::UnexpectedToken
                };
                return Err(JsonError::new(kind, self.cursor));
            }
            self.node()?;
            self.allocation.reserve_slot(
                &mut object.members,
                self.limits.max_object_members.min(self.limits.max_nodes),
                self.cursor,
            )?;
            let order = self.cursor;
            let name = self.string()?;
            self.whitespace();
            match self.peek() {
                Some(b':') => self.cursor += 1,
                None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, self.cursor)),
                _ => return Err(JsonError::new(JsonErrorKind::UnexpectedToken, self.cursor)),
            }
            self.whitespace();
            let value = self.value(depth)?;
            object.members.push(Member { name, value, order });
            self.whitespace();
            match self.peek() {
                Some(b'}') => {
                    self.cursor += 1;
                    object.consolidate();
                    return Ok(Value::Object(object));
                }
                Some(b',') => {
                    self.cursor += 1;
                    self.whitespace();
                }
                None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, self.cursor)),
                _ => return Err(JsonError::new(JsonErrorKind::UnexpectedToken, self.cursor)),
            }
        }
    }
}

#[inline(always)]
fn number_end(input: &[u8], start: usize) -> Result<usize, JsonError> {
    let mut cursor = start;
    if input.get(cursor) == Some(&b'-') {
        cursor += 1;
    }
    match input.get(cursor) {
        Some(b'0') => {
            cursor += 1;
            if matches!(input.get(cursor), Some(b'0'..=b'9')) {
                return Err(JsonError::new(JsonErrorKind::InvalidNumber, cursor));
            }
        }
        Some(b'1'..=b'9') => {
            cursor = skip_digits(input, cursor + 1);
        }
        _ => return Err(JsonError::new(JsonErrorKind::InvalidNumber, cursor)),
    }
    if input.get(cursor) == Some(&b'.') {
        cursor = required_digits(input, cursor + 1)?;
    }
    if matches!(input.get(cursor), Some(b'e' | b'E')) {
        cursor += 1;
        if matches!(input.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        cursor = required_digits(input, cursor)?;
    }
    Ok(cursor)
}

#[inline]
fn skip_digits(input: &[u8], start: usize) -> usize {
    let mut cursor = start;
    if let Some(tail) = input.get(start..) {
        for &byte in tail {
            if !byte.is_ascii_digit() {
                break;
            }
            cursor += 1;
        }
    }
    cursor
}

fn required_digits(input: &[u8], cursor: usize) -> Result<usize, JsonError> {
    match input.get(cursor) {
        Some(b'0'..=b'9') => Ok(skip_digits(input, cursor + 1)),
        _ => Err(JsonError::new(JsonErrorKind::InvalidNumber, cursor)),
    }
}

// Finds the next quote, backslash, or control byte without touching every byte
// separately. Raw runs end on valid UTF-8 boundaries because the delimiters are
// ASCII and the parser validated the whole input.
#[inline]
fn scan_plain(bytes: &[u8], start: usize) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const LOW: u64 = 0x0101_0101_0101_0101;
    const QUOTE: u64 = 0x2222_2222_2222_2222;
    const BACKSLASH: u64 = 0x5c5c_5c5c_5c5c_5c5c;
    let mut cursor = start;
    let len = bytes.len();
    while len - cursor >= 8 {
        let word = u64::from_le_bytes(bytes[cursor..cursor + 8].try_into().unwrap());
        let below_control = !(word | HIGH).wrapping_sub(0x2020_2020_2020_2020) & !word & HIGH;
        let quote = word ^ QUOTE;
        let quote = quote.wrapping_sub(LOW) & !quote & HIGH;
        let slash = word ^ BACKSLASH;
        let slash = slash.wrapping_sub(LOW) & !slash & HIGH;
        let mask = below_control | quote | slash;
        if mask != 0 {
            return cursor + (mask.trailing_zeros() as usize >> 3);
        }
        cursor += 8;
    }
    while cursor < len {
        let byte = bytes[cursor];
        if byte == b'"' || byte == b'\\' || byte < 0x20 {
            break;
        }
        cursor += 1;
    }
    cursor
}

#[inline]
fn add_decoded(
    decoded: &mut usize,
    length: usize,
    remaining: usize,
    start: usize,
) -> Result<(), JsonError> {
    *decoded = decoded
        .checked_add(length)
        .filter(|total| *total <= remaining)
        .ok_or_else(|| JsonError::new(JsonErrorKind::StringLimit, start))?;
    Ok(())
}

fn escape(input: &[u8], start: usize) -> Result<(char, usize), JsonError> {
    let cursor = start + 1;
    let value = match input.get(cursor) {
        Some(b'"') => '"',
        Some(b'\\') => '\\',
        Some(b'/') => '/',
        Some(b'b') => '\u{8}',
        Some(b'f') => '\u{c}',
        Some(b'n') => '\n',
        Some(b'r') => '\r',
        Some(b't') => '\t',
        Some(b'u') => {
            let high = hex_quad(input, cursor + 1)?;
            let mut end = cursor + 5;
            let scalar = match high {
                0xd800..=0xdbff => {
                    if input.get(end..end + 2) != Some(b"\\u") {
                        return Err(JsonError::new(JsonErrorKind::UnpairedSurrogate, start));
                    }
                    let low = hex_quad(input, end + 2)?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(JsonError::new(JsonErrorKind::UnpairedSurrogate, end));
                    }
                    end += 6;
                    0x1_0000 + (u32::from(high) - 0xd800) * 0x400 + u32::from(low) - 0xdc00
                }
                0xdc00..=0xdfff => {
                    return Err(JsonError::new(JsonErrorKind::UnpairedSurrogate, start));
                }
                _ => u32::from(high),
            };
            let value = char::from_u32(scalar)
                .ok_or_else(|| JsonError::new(JsonErrorKind::InvalidUnicodeEscape, start))?;
            return Ok((value, end));
        }
        None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, cursor)),
        _ => return Err(JsonError::new(JsonErrorKind::InvalidEscape, cursor)),
    };
    Ok((value, cursor + 1))
}

fn hex_quad(input: &[u8], start: usize) -> Result<u16, JsonError> {
    let mut value = 0u16;
    for cursor in start..start + 4 {
        let digit = match input.get(cursor) {
            Some(byte @ b'0'..=b'9') => byte - b'0',
            Some(byte @ b'a'..=b'f') => byte - b'a' + 10,
            Some(byte @ b'A'..=b'F') => byte - b'A' + 10,
            None => return Err(JsonError::new(JsonErrorKind::UnexpectedEnd, cursor)),
            _ => return Err(JsonError::new(JsonErrorKind::InvalidUnicodeEscape, cursor)),
        };
        value = value * 16 + u16::from(digit);
    }
    Ok(value)
}

/// Serializes compact UTF-8 JSON with deterministic object name ordering.
/// It validates depth/nodes/output size in a first pass before reserving once.
pub fn serialize(value: &Value, limit: OutputLimit) -> Result<Vec<u8>, JsonError> {
    serialize_bounded(value, limit)
}

/// Borrowed output for structured data that need not become an owned JSON tree.
/// Object keys must be unique and in the same sorted order as [`Object`].
#[derive(Clone, Copy)]
pub enum View<'a> {
    Value(&'a Value),
    Bool(bool),
    String(&'a str),
    U32(u32),
    U32Array(&'a [u32]),
    Array(&'a [Self]),
    Object(&'a [(&'a str, Self)]),
}

impl View<'_> {
    pub fn serialize(self, limit: OutputLimit) -> Result<Vec<u8>, JsonError> {
        serialize_bounded(self, limit)
    }
}

trait Emit: Copy {
    fn emit(self, depth: usize, sink: &mut impl Sink) -> Result<(), JsonError>;
}

impl Emit for &Value {
    fn emit(self, depth: usize, sink: &mut impl Sink) -> Result<(), JsonError> {
        emit_value(self, depth, sink)
    }
}

fn serialize_bounded(value: impl Emit, limit: OutputLimit) -> Result<Vec<u8>, JsonError> {
    if limit.max_depth > MAX_DEPTH {
        return Err(JsonError::new(JsonErrorKind::InvalidLimit, 0));
    }
    let mut measure = Measure {
        bytes: 0,
        nodes: 0,
        limit,
    };
    value.emit(0, &mut measure)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(measure.bytes)
        .map_err(|_| JsonError::new(JsonErrorKind::AllocationFailed, 0))?;
    let mut sink = Output { bytes: &mut output };
    value.emit(0, &mut sink)?;
    Ok(output)
}

impl Emit for View<'_> {
    fn emit(self, depth: usize, sink: &mut impl Sink) -> Result<(), JsonError> {
        if !matches!(self, Self::Value(_)) {
            sink.node()?;
        }
        match self {
            Self::Value(value) => emit_value(value, depth, sink),
            Self::Bool(true) => sink.bytes(b"true"),
            Self::Bool(false) => sink.bytes(b"false"),
            Self::String(value) => sink.string(value),
            Self::U32(value) => sink.u32_value(value),
            Self::U32Array(values) => {
                sink.depth(depth + 1)?;
                sink.byte(b'[')?;
                sink.u32_items(values)?;
                sink.byte(b']')
            }
            Self::Array(values) => {
                sink.depth(depth + 1)?;
                sink.byte(b'[')?;
                for (i, value) in values.iter().enumerate() {
                    if i != 0 {
                        sink.byte(b',')?;
                    }
                    value.emit(depth + 1, sink)?;
                }
                sink.byte(b']')
            }
            Self::Object(fields) => {
                sink.depth(depth + 1)?;
                sink.byte(b'{')?;
                for (i, &(key, value)) in fields.iter().enumerate() {
                    if i != 0 {
                        sink.check_key_order(fields[i - 1].0, key)?;
                        sink.byte(b',')?;
                    }
                    sink.node()?;
                    sink.string(key)?;
                    sink.byte(b':')?;
                    value.emit(depth + 1, sink)?;
                }
                sink.byte(b'}')
            }
        }
    }
}

const DIGIT_PAIRS: &[u8; 200] = b"0001020304050607080910111213141516171819\
2021222324252627282930313233343536373839\
4041424344454647484950515253545556575859\
6061626364656667686970717273747576777879\
8081828384858687888990919293949596979899";

#[inline]
fn u32_decimal_len(value: u32) -> usize {
    if value < 10 {
        1
    } else if value < 100 {
        2
    } else if value < 1_000 {
        3
    } else if value < 10_000 {
        4
    } else if value < 100_000 {
        5
    } else if value < 1_000_000 {
        6
    } else if value < 10_000_000 {
        7
    } else if value < 100_000_000 {
        8
    } else if value < 1_000_000_000 {
        9
    } else {
        10
    }
}

#[inline]
fn push_u32(out: &mut Vec<u8>, mut value: u32) {
    if value < 10 {
        out.push(b'0' + value as u8);
        return;
    }
    if value < 100 {
        let pair = (value as usize) * 2;
        out.extend_from_slice(&DIGIT_PAIRS[pair..pair + 2]);
        return;
    }
    if value < 10_000 {
        if value < 1_000 {
            let hi = (value / 100) as u8;
            let lo = ((value % 100) as usize) * 2;
            out.extend_from_slice(&[b'0' + hi, DIGIT_PAIRS[lo], DIGIT_PAIRS[lo + 1]]);
        } else {
            let hi = ((value / 100) as usize) * 2;
            let lo = ((value % 100) as usize) * 2;
            out.extend_from_slice(&[
                DIGIT_PAIRS[hi],
                DIGIT_PAIRS[hi + 1],
                DIGIT_PAIRS[lo],
                DIGIT_PAIRS[lo + 1],
            ]);
        }
        return;
    }
    let mut buf = [0u8; 10];
    let mut cursor = 10;
    while value >= 100 {
        let pair = ((value % 100) as usize) * 2;
        value /= 100;
        cursor -= 2;
        buf[cursor] = DIGIT_PAIRS[pair];
        buf[cursor + 1] = DIGIT_PAIRS[pair + 1];
    }
    if value >= 10 {
        let pair = (value as usize) * 2;
        cursor -= 2;
        buf[cursor] = DIGIT_PAIRS[pair];
        buf[cursor + 1] = DIGIT_PAIRS[pair + 1];
    } else {
        cursor -= 1;
        buf[cursor] = b'0' + value as u8;
    }
    out.extend_from_slice(&buf[cursor..]);
}

trait Sink {
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), JsonError>;
    fn byte(&mut self, byte: u8) -> Result<(), JsonError>;
    fn u32_value(&mut self, value: u32) -> Result<(), JsonError>;
    fn string(&mut self, value: &str) -> Result<(), JsonError>;
    fn check_key_order(&self, previous: &str, current: &str) -> Result<(), JsonError>;
    fn number_item(&mut self, bytes: &[u8], comma: bool) -> Result<(), JsonError>;
    fn u32_items(&mut self, values: &[u32]) -> Result<(), JsonError>;
    fn node(&mut self) -> Result<(), JsonError>;
    fn depth(&self, depth: usize) -> Result<(), JsonError>;
}

struct Measure {
    bytes: usize,
    nodes: usize,
    limit: OutputLimit,
}

impl Measure {
    #[inline]
    fn add_bytes(&mut self, count: usize) -> Result<(), JsonError> {
        self.bytes = self
            .bytes
            .checked_add(count)
            .filter(|total| *total <= self.limit.max_bytes)
            .ok_or_else(|| JsonError::new(JsonErrorKind::OutputLimit, 0))?;
        Ok(())
    }
}

impl Sink for Measure {
    #[inline]
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), JsonError> {
        self.add_bytes(bytes.len())
    }

    #[inline]
    fn byte(&mut self, _byte: u8) -> Result<(), JsonError> {
        self.add_bytes(1)
    }

    #[inline]
    fn u32_value(&mut self, value: u32) -> Result<(), JsonError> {
        self.add_bytes(u32_decimal_len(value))
    }

    #[inline]
    fn string(&mut self, value: &str) -> Result<(), JsonError> {
        let bytes = value.as_bytes();
        let plain = scan_plain(bytes, 0);
        if plain == bytes.len() {
            return bytes
                .len()
                .checked_add(2)
                .ok_or_else(|| JsonError::new(JsonErrorKind::OutputLimit, 0))
                .and_then(|total| self.add_bytes(total));
        }
        emit_string_from(bytes, plain, self)
    }

    #[inline]
    fn check_key_order(&self, previous: &str, current: &str) -> Result<(), JsonError> {
        if previous >= current {
            return Err(JsonError::new(JsonErrorKind::UnorderedKey, 0));
        }
        Ok(())
    }

    #[inline(always)]
    fn number_item(&mut self, bytes: &[u8], comma: bool) -> Result<(), JsonError> {
        if comma {
            self.byte(b',')?;
        }
        self.node()?;
        self.bytes(bytes)
    }

    fn u32_items(&mut self, values: &[u32]) -> Result<(), JsonError> {
        // With room for ten digits and a comma per item, only the exact byte
        // count remains. At either boundary preserve the first failing limit.
        if values.len() <= self.limit.max_nodes - self.nodes
            && values.len() <= (self.limit.max_bytes - self.bytes) / 11
        {
            self.nodes += values.len();
            self.bytes += values.len().saturating_sub(1);
            for &n in values {
                self.bytes += if n < 10 { 1 } else { n.ilog10() as usize + 1 };
            }
        } else {
            for (i, &n) in values.iter().enumerate() {
                self.number_item(Number::from(n).as_bytes(), i != 0)?;
            }
        }
        Ok(())
    }

    #[inline]
    fn node(&mut self) -> Result<(), JsonError> {
        if self.nodes >= self.limit.max_nodes {
            return Err(JsonError::new(JsonErrorKind::NodeLimit, 0));
        }
        self.nodes += 1;
        Ok(())
    }

    #[inline]
    fn depth(&self, depth: usize) -> Result<(), JsonError> {
        if depth > self.limit.max_depth {
            return Err(JsonError::new(JsonErrorKind::DepthLimit, 0));
        }
        Ok(())
    }
}

struct Output<'a> {
    bytes: &'a mut Vec<u8>,
}

impl Sink for Output<'_> {
    #[inline]
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), JsonError> {
        // The measure pass already proved the exact total fits max_bytes and
        // the reserved capacity, and both passes traverse the same immutable value.
        match bytes {
            [] => {}
            [a] => self.bytes.extend_from_slice(&[*a]),
            [a, b] => self.bytes.extend_from_slice(&[*a, *b]),
            [a, b, c] => self.bytes.extend_from_slice(&[*a, *b, *c]),
            [a, b, c, d] => self.bytes.extend_from_slice(&[*a, *b, *c, *d]),
            [a, b, c, d, e] => self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e]),
            [a, b, c, d, e, f] => self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e, *f]),
            [a, b, c, d, e, f, g] => self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e, *f, *g]),
            [a, b, c, d, e, f, g, h] => self
                .bytes
                .extend_from_slice(&[*a, *b, *c, *d, *e, *f, *g, *h]),
            _ => self.bytes.extend_from_slice(bytes),
        }
        Ok(())
    }

    #[inline]
    fn byte(&mut self, byte: u8) -> Result<(), JsonError> {
        self.bytes.push(byte);
        Ok(())
    }

    #[inline]
    fn u32_value(&mut self, value: u32) -> Result<(), JsonError> {
        push_u32(self.bytes, value);
        Ok(())
    }

    #[inline]
    fn string(&mut self, value: &str) -> Result<(), JsonError> {
        let bytes = value.as_bytes();
        let plain = scan_plain(bytes, 0);
        if plain == bytes.len() {
            self.bytes.push(b'"');
            self.bytes.extend_from_slice(bytes);
            self.bytes.push(b'"');
            return Ok(());
        }
        emit_string_from(bytes, plain, self)
    }

    #[inline]
    fn check_key_order(&self, _previous: &str, _current: &str) -> Result<(), JsonError> {
        Ok(())
    }

    #[inline(always)]
    fn number_item(&mut self, bytes: &[u8], comma: bool) -> Result<(), JsonError> {
        if comma {
            match bytes {
                [a] => self.bytes.extend_from_slice(&[b',', *a]),
                [a, b] => self.bytes.extend_from_slice(&[b',', *a, *b]),
                [a, b, c] => self.bytes.extend_from_slice(&[b',', *a, *b, *c]),
                [a, b, c, d] => self.bytes.extend_from_slice(&[b',', *a, *b, *c, *d]),
                [a, b, c, d, e] => self.bytes.extend_from_slice(&[b',', *a, *b, *c, *d, *e]),
                [a, b, c, d, e, f] => self
                    .bytes
                    .extend_from_slice(&[b',', *a, *b, *c, *d, *e, *f]),
                [a, b, c, d, e, f, g] => self
                    .bytes
                    .extend_from_slice(&[b',', *a, *b, *c, *d, *e, *f, *g]),
                [a, b, c, d, e, f, g, h] => self
                    .bytes
                    .extend_from_slice(&[b',', *a, *b, *c, *d, *e, *f, *g, *h]),
                _ => {
                    self.bytes.push(b',');
                    self.bytes.extend_from_slice(bytes);
                }
            }
        } else {
            match bytes {
                [a] => self.bytes.extend_from_slice(&[*a]),
                [a, b] => self.bytes.extend_from_slice(&[*a, *b]),
                [a, b, c] => self.bytes.extend_from_slice(&[*a, *b, *c]),
                [a, b, c, d] => self.bytes.extend_from_slice(&[*a, *b, *c, *d]),
                [a, b, c, d, e] => self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e]),
                [a, b, c, d, e, f] => self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e, *f]),
                [a, b, c, d, e, f, g] => {
                    self.bytes.extend_from_slice(&[*a, *b, *c, *d, *e, *f, *g])
                }
                [a, b, c, d, e, f, g, h] => self
                    .bytes
                    .extend_from_slice(&[*a, *b, *c, *d, *e, *f, *g, *h]),
                _ => self.bytes.extend_from_slice(bytes),
            }
        }
        Ok(())
    }

    fn u32_items(&mut self, values: &[u32]) -> Result<(), JsonError> {
        if let Some((&first, mut rest)) = values.split_first() {
            self.bytes(Number::from(first).as_bytes())?;
            while let Some((&n, tail)) = rest.split_first() {
                // Batch four comma-digit pairs in one write. Check every digit
                // together so a larger number can fall back one item at a time.
                if let [a, b, c, d, after @ ..] = rest
                    && (*a < 10) & (*b < 10) & (*c < 10) & (*d < 10)
                {
                    self.bytes.extend_from_slice(&[
                        b',',
                        b'0' + *a as u8,
                        b',',
                        b'0' + *b as u8,
                        b',',
                        b'0' + *c as u8,
                        b',',
                        b'0' + *d as u8,
                    ]);
                    rest = after;
                    continue;
                }
                rest = tail;
                if n < 10 {
                    self.bytes.extend_from_slice(&[b',', b'0' + n as u8]);
                } else if n < 100 {
                    self.bytes.extend_from_slice(&[
                        b',',
                        b'0' + (n / 10) as u8,
                        b'0' + (n % 10) as u8,
                    ]);
                } else {
                    self.number_item(Number::from(n).as_bytes(), true)?;
                }
            }
        }
        Ok(())
    }

    #[inline]
    fn node(&mut self) -> Result<(), JsonError> {
        Ok(())
    }

    #[inline]
    fn depth(&self, _depth: usize) -> Result<(), JsonError> {
        Ok(())
    }
}

// Both passes use the same writer, so escaping and structural byte counts
// cannot diverge between measuring and serializing an immutable value.
fn emit_value(value: &Value, depth: usize, sink: &mut impl Sink) -> Result<(), JsonError> {
    sink.node()?;
    match value {
        Value::Null => sink.bytes(b"null"),
        Value::Bool(true) => sink.bytes(b"true"),
        Value::Bool(false) => sink.bytes(b"false"),
        Value::Number(value) => sink.bytes(value.as_bytes()),
        Value::String(value) => sink.string(value),
        Value::Array(values) => {
            sink.depth(depth + 1)?;
            sink.byte(b'[')?;
            for (index, value) in values.iter().enumerate() {
                match value {
                    Value::Number(value) => {
                        sink.number_item(value.as_bytes(), index != 0)?;
                    }
                    _ => {
                        if index != 0 {
                            sink.byte(b',')?;
                        }
                        match value {
                            Value::String(value) => {
                                sink.node()?;
                                sink.string(value)?;
                            }
                            _ => emit_value(value, depth + 1, sink)?,
                        }
                    }
                }
            }
            sink.byte(b']')
        }
        Value::Object(object) => {
            sink.depth(depth + 1)?;
            sink.byte(b'{')?;
            for (index, (name, value)) in object.iter().enumerate() {
                if index != 0 {
                    sink.byte(b',')?;
                }
                sink.node()?;
                sink.string(name)?;
                sink.byte(b':')?;
                emit_value(value, depth + 1, sink)?;
            }
            sink.byte(b'}')
        }
    }
}

fn emit_string_from(
    bytes: &[u8],
    first_escape: usize,
    sink: &mut impl Sink,
) -> Result<(), JsonError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    sink.byte(b'"')?;
    let mut start = 0;
    let mut cursor = first_escape;
    loop {
        let byte = bytes[cursor];
        if start != cursor {
            sink.bytes(&bytes[start..cursor])?;
        }
        match byte {
            b'"' => sink.bytes(b"\\\"")?,
            b'\\' => sink.bytes(b"\\\\")?,
            b'\n' => sink.bytes(b"\\n")?,
            b'\r' => sink.bytes(b"\\r")?,
            b'\t' => sink.bytes(b"\\t")?,
            0x08 => sink.bytes(b"\\b")?,
            0x0c => sink.bytes(b"\\f")?,
            _ => sink.bytes(&[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 15)],
            ])?,
        }
        start = cursor + 1;
        cursor = scan_plain(bytes, start);
        if cursor == bytes.len() {
            break;
        }
    }
    if start != bytes.len() {
        sink.bytes(&bytes[start..])?;
    }
    sink.byte(b'"')
}
