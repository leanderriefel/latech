//! Bounded, synchronous WASM bridge over the native shared engine.
//!
//! The host writes only into the initialized allocation returned by `input_ptr`.
//! `execute` reads the owned buffer, never a pointer or length supplied by a caller.
//! Input/output pointers remain valid until `input_begin` or `reset`; copy output
//! before starting another request. Do not mutate memory while executing Rust.
//! The optional font upload has a separate initialized buffer. Font mutations
//! also invalidate output; stop writing upload bytes before `font_commit`.
//! The source format extension takes a separate, one-request byte bundle after
//! `input_begin`. Reacquire memory views after both allocations and before copying.
//!
//! The only unsafe-code lint exceptions are the individual export-name attributes.
//! There are no unsafe blocks, external imports, filesystem calls, or network calls.

#![deny(unsafe_code)]
// The smaller modules share the wire formats and use only parts of them.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]

use std::cell::RefCell;

use latech_core::{Diagnostic, LineIndex, LintPolicy, Node, Severity, Span, math_commands, parse};
use latech_json::{JsonError, JsonErrorKind, Limits, Object, OutputLimit, Value};

#[cfg(any(feature = "engine", not(feature = "math")))]
mod analysis;
#[cfg(feature = "math")]
mod engine;
mod lines;
#[cfg(feature = "math")]
mod messages;
#[cfg(feature = "math")]
mod source_pdf;
mod wire_number;

const MAX_INPUT: usize = 1_048_576;
const MAX_OUTPUT: usize = 33_554_432;

#[derive(Default)]
struct State {
    input: Vec<u8>,
    ready: bool,
    output: Vec<u8>,
    binary: Vec<u8>,
    #[cfg(any(feature = "engine", not(feature = "math")))]
    analyzer: analysis::Analyzer,
    #[cfg(feature = "math")]
    engine: engine::Retained,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

type JsonResult<T> = Result<T, JsonError>;

enum BridgeError {
    Response(Value),
    Encoding(JsonError),
}

impl From<JsonError> for BridgeError {
    fn from(value: JsonError) -> Self {
        Self::Encoding(value)
    }
}

impl BridgeError {
    fn into_value(self) -> JsonResult<Value> {
        match self {
            Self::Response(value) => Ok(value),
            Self::Encoding(error) => Err(error),
        }
    }
}

fn allocation_error() -> JsonError {
    JsonError {
        kind: JsonErrorKind::AllocationFailed,
        offset: 0,
    }
}

fn owned_string(text: &str) -> JsonResult<String> {
    let mut value = String::new();
    value
        .try_reserve_exact(text.len())
        .map_err(|_| allocation_error())?;
    value.push_str(text);
    Ok(value)
}

fn string(text: &str) -> JsonResult<Value> {
    owned_string(text).map(Value::String)
}

fn fields<const N: usize>(members: [(&str, Value); N]) -> JsonResult<Object> {
    let mut object = Object::new();
    for (name, value) in members {
        object.insert(owned_string(name)?, value)?;
    }
    Ok(object)
}

fn record<const N: usize>(members: [(&str, Value); N]) -> JsonResult<Value> {
    fields(members).map(Value::Object)
}

fn array(items: impl IntoIterator<Item = JsonResult<Value>>) -> JsonResult<Value> {
    let mut values = Vec::new();
    for value in items {
        let value = value?;
        values.try_reserve(1).map_err(|_| allocation_error())?;
        values.push(value);
    }
    Ok(Value::Array(values))
}

fn failure(code: &str, message: impl Into<String>) -> BridgeError {
    let value = (|| {
        record([
            ("ok", Value::Bool(false)),
            (
                "error",
                record([
                    ("code", string(code)?),
                    ("message", Value::String(message.into())),
                    ("notes", Value::Array(Vec::new())),
                ])?,
            ),
        ])
    })();
    match value {
        Ok(value) => BridgeError::Response(value),
        Err(error) => BridgeError::Encoding(error),
    }
}

const SERIALIZATION_ERROR: &[u8] = br#"{"ok":false,"error":{"code":"serialization","message":"Could not serialize engine output","notes":[]}}"#;
const OUTPUT_LIMIT_ERROR: &[u8] = br#"{"ok":false,"error":{"code":"outputLimit","message":"Output exceeds the 32 MiB bridge limit","notes":[]}}"#;

fn fixed_error(state: &mut State, bytes: &[u8]) -> bool {
    state.binary.clear();
    state.output.clear();
    if state.output.try_reserve_exact(bytes.len()).is_ok() {
        state.output.extend_from_slice(bytes);
    }
    false
}

fn save_output(state: &mut State, value: JsonResult<Value>) -> bool {
    save_output_with_limits(state, value, MAX_OUTPUT, None)
}

fn response_limit(limit: usize, compact: Option<&CompactResponse>) -> OutputLimit {
    OutputLimit {
        max_bytes: limit.saturating_sub(compact.map_or(0, |c| c.omitted_bytes)),
        max_nodes: limit.saturating_sub(compact.map_or(0, |c| c.omitted_nodes)),
        ..OutputLimit::default()
    }
}

fn save_output_with_limits(
    state: &mut State,
    value: JsonResult<Value>,
    binary_limit: usize,
    compact: Option<&CompactResponse>,
) -> bool {
    let value = match value {
        Ok(value) => value,
        Err(error) if error.kind == JsonErrorKind::OutputLimit => {
            return fixed_error(state, OUTPUT_LIMIT_ERROR);
        }
        Err(_) => return fixed_error(state, SERIALIZATION_ERROR),
    };
    if state.binary.len() > binary_limit {
        return fixed_error(state, OUTPUT_LIMIT_ERROR);
    }
    let ok = value.get("ok").and_then(Value::as_bool) == Some(true);
    match latech_json::serialize(&value, response_limit(MAX_OUTPUT, compact)) {
        Ok(bytes) => {
            // Detached texts count as the JSON strings they replace. Count their
            // escapes only when the most possible would pass the limit.
            if let Some(compact) = compact.filter(|compact| compact.detached != 0) {
                let text = &state.binary[state.binary.len() - compact.detached..];
                let used = compact.omitted_bytes + bytes.len();
                if used + 5 * text.len() > MAX_OUTPUT && used + json_escape_bytes(text) > MAX_OUTPUT
                {
                    return fixed_error(state, OUTPUT_LIMIT_ERROR);
                }
            }
            state.output = bytes;
            ok
        }
        Err(error) if error.kind == JsonErrorKind::OutputLimit => {
            fixed_error(state, OUTPUT_LIMIT_ERROR)
        }
        Err(_) => fixed_error(state, SERIALIZATION_ERROR),
    }
}

fn parse_request(input: &str) -> Result<Value, BridgeError> {
    let value = latech_json::parse(
        input.as_bytes(),
        Limits {
            max_input_bytes: MAX_INPUT,
            // The preceding codec decremented its 128-container recursion counter
            // before testing it, admitting at most 127 nested containers.
            max_depth: 127,
            max_nodes: MAX_INPUT,
            max_string_bytes: MAX_INPUT,
            max_object_members: MAX_INPUT,
            max_array_elements: MAX_INPUT,
            max_allocation_bytes: 128 * MAX_INPUT,
        },
    )
    .map_err(|error| failure("json", error.to_string()))?;
    // The bridge has always rejected overflowing binary64 numbers, including
    // in duplicate members discarded by the last-value-wins object policy.
    // Parsing first establishes valid syntax; this pass only visits original
    // number lexemes outside strings, without constructing another JSON tree.
    let bytes = input.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor] == b'"' {
            cursor += 1;
            while cursor < bytes.len() {
                match bytes[cursor] {
                    b'\\' => cursor += 2,
                    b'"' => {
                        cursor += 1;
                        break;
                    }
                    _ => cursor += 1,
                }
            }
        } else if bytes[cursor] == b'-' || bytes[cursor].is_ascii_digit() {
            let start = cursor;
            cursor += 1;
            while cursor < bytes.len()
                && matches!(
                    bytes[cursor],
                    b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                )
            {
                cursor += 1;
            }
            if input
                .get(start..cursor)
                .and_then(wire_number::parse_validated)
                .is_none_or(|number| !number.is_finite())
            {
                return Err(failure(
                    "json",
                    format!("number out of range at byte {start}"),
                ));
            }
        } else {
            cursor += 1;
        }
    }
    Ok(value)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_abi_version() -> u32 {
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_max_input_len() -> u32 {
    MAX_INPUT as u32
}

/// Drop the previous request, any pending upload and its response.
fn begin_request(state: &mut State) {
    state.ready = false;
    state.input.clear();
    state.output.clear();
    // The next result always moves in its own vector. Let format reloads
    // reuse the old allocation before uploading and decoding the snapshot.
    state.binary = Vec::new();
    #[cfg(feature = "math")]
    state.engine.discard_uploads();
    #[cfg(any(feature = "engine", not(feature = "math")))]
    state.analyzer.release_large();
}

/// Allocate a zero-initialized request of exactly `length` bytes. Returns 1 on
/// success or 0 with error JSON available through the output exports.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_input_begin(length: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        begin_request(&mut state);
        if length as usize > MAX_INPUT {
            save_output(
                &mut state,
                failure("inputLimit", "Request exceeds the 1 MiB bridge limit").into_value(),
            );
            return 0;
        }
        if state.input.try_reserve_exact(length as usize).is_err() {
            save_output(
                &mut state,
                failure("allocation", "Could not allocate request buffer").into_value(),
            );
            return 0;
        }
        state.input.resize(length as usize, 0);
        state.ready = true;
        1
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_input_ptr() -> usize {
    STATE.with(|state| state.borrow().input.as_ptr() as usize)
}

/// Scalar fallback for hosts that do not expose direct linear-memory views.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_input_byte(index: u32, byte: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if !state.ready || byte > 255 {
            return 0;
        }
        let Some(target) = state.input.get_mut(index as usize) else {
            return 0;
        };
        *target = byte as u8;
        1
    })
}

/// Execute one UTF-8 JSON request. Returns 1 for success, 0 for an explicit error.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute() -> u32 {
    execute(None)
}

/// For analyze, return node and optional token labels in JSON and little-endian
/// u32 rows in the binary buffer. The node count precedes rows of label, span,
/// parent (u32::MAX for none), token range, child count and child IDs. Token
/// rows contain a label and span. Named environment labels pair kind and name.
/// Symbols and diagnostics use tuples. Other requests use the full JSON ABI.
#[cfg(any(feature = "engine", not(feature = "math")))]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_analysis_v1() -> u32 {
    execute(Some(&mut CompactResponse {
        abi: CompactAbi::Analysis,
        ..Default::default()
    }))
}

/// Extends analysis_v1 with a binary suffix of diagnostic locations, symbol
/// rows and the symbol count. Each location is a byte span and two UTF-16
/// positions (line, character). Symbols add kind/name indices, scope, target
/// and level. Missing ranges and targets use u32::MAX. Pass the previous
/// mathCommands length on this instance to receive an empty array in its place.
#[cfg(any(feature = "engine", not(feature = "math")))]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_analysis_v2(known_commands: usize) -> u32 {
    execute(Some(&mut CompactResponse {
        abi: CompactAbi::AnalysisV2 { known_commands },
        ..Default::default()
    }))
}

fn execute(compact: Option<&mut CompactResponse>) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.binary.clear();
        if !state.ready {
            save_output(
                &mut state,
                failure("protocol", "Call latech_input_begin before execute").into_value(),
            );
            return 0;
        }
        state.ready = false;
        #[cfg(feature = "math")]
        let upload = state.engine.source_input.take();
        let request = match std::str::from_utf8(&state.input) {
            Ok(input) => match parse_request(input) {
                Ok(value) => value,
                Err(error) => {
                    save_output(&mut state, error.into_value());
                    return 0;
                }
            },
            Err(error) => {
                save_output(&mut state, failure("utf8", error.to_string()).into_value());
                return 0;
            }
        };
        let Some(object) = request.as_object() else {
            save_output(
                &mut state,
                failure("request", "Request must be an object").into_value(),
            );
            return 0;
        };
        let Some(operation) = object.get("operation").and_then(Value::as_str) else {
            save_output(
                &mut state,
                failure("request", "operation must be a string").into_value(),
            );
            return 0;
        };
        #[cfg(feature = "math")]
        if !cfg!(feature = "engine") || operation != "analyze" || upload.is_some() {
            return engine::run(&mut state, object, operation, upload, compact);
        }
        let mut compact = compact.filter(|c| {
            matches!(
                c.abi,
                CompactAbi::Analysis | CompactAbi::AnalysisV2 { .. } | CompactAbi::Source
            )
        });
        let response = if operation == "analyze" {
            analyze_json(object, compact.as_deref_mut())
        } else {
            Err(failure(
                "operation",
                format!("This module only supports analyze, not {operation:?}"),
            ))
        };
        respond(&mut state, response, MAX_OUTPUT, compact.as_deref())
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_output_ptr() -> usize {
    STATE.with(|state| state.borrow().output.as_ptr() as usize)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_output_len() -> u32 {
    STATE.with(|state| state.borrow().output.len() as u32)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_binary_ptr() -> usize {
    STATE.with(|state| state.borrow().binary.as_ptr() as usize)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_binary_len() -> u32 {
    STATE.with(|state| state.borrow().binary.len() as u32)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_output_byte(index: u32) -> i32 {
    STATE.with(|state| {
        state
            .borrow()
            .output
            .get(index as usize)
            .map_or(-1, |byte| i32::from(*byte))
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_reset() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        *state = State {
            #[cfg(feature = "math")]
            engine: state.engine.reset(),
            ..State::default()
        };
    });
}

fn known_fields(object: &Object, fields: &[&str]) -> Result<(), BridgeError> {
    for key in object.keys() {
        if !fields.contains(&key.as_str()) {
            return Err(failure("options", format!("Unsupported field {key:?}")));
        }
    }
    Ok(())
}

fn bool_field(object: &Object, field: &str, default: bool) -> Result<bool, BridgeError> {
    match object.get(field) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(failure("options", format!("{field} must be a boolean"))),
    }
}

fn span_json(span: Span) -> JsonResult<Value> {
    record([("start", span.start.into()), ("end", span.end.into())])
}

fn wire_range(
    index: &LineIndex<'_>,
    span: Span,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<Value> {
    let (Some(start), Some(end)) = (index.position(span.start), index.position(span.end)) else {
        return Ok(Value::Null);
    };
    let mut position = |point: latech_core::Position| {
        wire_record(
            compact.as_deref_mut(),
            [
                ("line", WireField::Value(point.line.into())),
                ("character", WireField::Value(point.character.into())),
            ],
        )
    };
    let start = position(start)?;
    let end = position(end)?;
    wire_record(
        compact,
        [
            ("start", WireField::Value(start)),
            ("end", WireField::Value(end)),
        ],
    )
}

fn json_string_bytes(item: &str) -> JsonResult<usize> {
    if item.bytes().any(|b| matches!(b, 0..=31 | b'"' | b'\\')) {
        Ok(latech_json::serialize(&string(item)?, OutputLimit::default())?.len())
    } else {
        Ok(item.len() + 2)
    }
}

fn string_array_charge<'a>(items: impl Iterator<Item = &'a str>) -> JsonResult<(usize, usize)> {
    let mut count = 0;
    let mut bytes = 0;
    for item in items {
        bytes += usize::from(count != 0);
        bytes += json_string_bytes(item)?;
        count += 1;
    }
    Ok((count, bytes))
}

#[derive(Default)]
enum CompactAbi {
    #[default]
    Math,
    MathV2,
    Source,
    SourceJob,
    Pdf,
    PdfV2(Option<latech_core::ExpansionTrace>),
    Analysis,
    AnalysisV2 {
        known_commands: usize,
    },
}

#[derive(Default)]
struct CompactResponse {
    abi: CompactAbi,
    known_names: usize,
    shared: usize,
    omitted_bytes: usize,
    omitted_nodes: usize,
    main_path_bytes: Option<usize>,
    /// Bytes of text at the end of the binary buffer in place of JSON strings.
    detached: usize,
}

#[cfg(feature = "math")]
impl CompactResponse {
    /// Move a text that comes last in the response to the binary buffer. Its
    /// length replaces the string.
    fn detach(&mut self, text: String, binary: &mut Vec<u8>) -> Value {
        const MAX_DETACHED: usize = 1024 * 1024;
        if !matches!(self.abi, CompactAbi::MathV2)
            || text.len() > MAX_DETACHED
            || binary.len() + text.len() > MAX_OUTPUT
            || binary.try_reserve(text.len()).is_err()
        {
            return Value::String(text);
        }
        self.detached += text.len();
        self.omitted_bytes += text.len() + "\"\"".len() - decimal_digits(text.len());
        binary.extend_from_slice(text.as_bytes());
        text.len().into()
    }
}

/// Bytes that escaping adds to a text in a JSON string.
fn json_escape_bytes(text: &[u8]) -> usize {
    let escaped = |byte: &u8| match byte {
        b'"' | b'\\' | 8 | 9 | 10 | 12 | 13 => 1,
        0..=31 => 5,
        _ => 0,
    };
    text.iter().map(escaped).sum()
}

enum WireField {
    Value(Value),
    Span(Span),
    Absent,
}

fn wire_record<const N: usize>(
    compact: Option<&mut CompactResponse>,
    fields: [(&str, WireField); N],
) -> JsonResult<Value> {
    let Some(compact) = compact else {
        let mut object = Object::new();
        for (key, field) in fields {
            let value = match field {
                WireField::Value(value) => value,
                WireField::Span(span) => span_json(span)?,
                WireField::Absent => continue,
            };
            object.insert(owned_string(key)?, value)?;
        }
        return Ok(Value::Object(object));
    };
    let spans = fields
        .iter()
        .filter(|(_, field)| matches!(field, WireField::Span(_)))
        .count();
    let mut tuple = Vec::new();
    tuple
        .try_reserve_exact(N + spans)
        .map_err(|_| allocation_error())?;
    for (key, field) in fields {
        match field {
            WireField::Value(value) => tuple.push(value),
            WireField::Span(span) => {
                tuple.push(span.start.into());
                tuple.push(span.end.into());
                // The separator between offsets stays. Charge the object and both keys.
                compact.omitted_bytes += r#"{"start":0,"end":0}"#.len() - "0,0".len();
                compact.omitted_nodes += 3;
            }
            WireField::Absent => continue,
        }
        compact.omitted_bytes += key.len() + 3;
        compact.omitted_nodes += 1;
    }
    Ok(Value::Array(tuple))
}

const SPAN_MEMBERS: usize = 4;

fn decimal_digits(n: usize) -> usize {
    if n < 10_000 {
        1 + usize::from(n >= 10) + usize::from(n >= 100) + usize::from(n >= 1_000)
    } else {
        n.ilog10() as usize + 1
    }
}

fn span_bytes(start: usize, end: usize) -> usize {
    r#"{"end":,"start":}"#.len() + decimal_digits(start) + decimal_digits(end)
}

fn analyze_json(
    object: &Object,
    compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    let source = object
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| failure("request", "source must be a string"))?;
    known_fields(object, &["operation", "source", "includeTokens", "lint"])?;
    let mut lint = LintPolicy::default();
    if let Some(value) = object.get("lint") {
        let rules = value
            .as_object()
            .ok_or_else(|| failure("options", "lint must be an object"))?;
        for (code, level) in rules.iter() {
            let level = level
                .as_str()
                .ok_or_else(|| failure("options", "lint level must be a string"))?;
            lint.set(code, level)
                .map_err(|error| failure("options", error))?;
        }
    }
    analyze_request(
        source,
        bool_field(object, "includeTokens", false)?,
        lint,
        compact,
    )
    .map_err(BridgeError::from)
}

fn respond(
    state: &mut State,
    response: Result<(Value, Vec<u8>), BridgeError>,
    binary_limit: usize,
    compact: Option<&CompactResponse>,
) -> u32 {
    let response = match response {
        Ok((response, binary)) => {
            state.binary = binary;
            Ok(response)
        }
        Err(error) => error.into_value(),
    };
    u32::from(save_output_with_limits(
        state,
        response,
        binary_limit,
        compact,
    ))
}

fn diagnostic_json(
    index: &LineIndex<'_>,
    diagnostic: &Diagnostic,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<Value> {
    let range = wire_range(index, diagnostic.span, compact.as_deref_mut())?;
    let severity = match diagnostic.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    wire_record(
        compact,
        [
            ("span", WireField::Span(diagnostic.span)),
            ("range", WireField::Value(range)),
            ("severity", WireField::Value(string(severity)?)),
            ("code", WireField::Value(string(diagnostic.code)?)),
            ("message", WireField::Value(string(&diagnostic.message)?)),
        ],
    )
}

#[derive(Default)]
struct SyntaxLabels {
    kinds: Vec<Option<(usize, usize)>>,
    labels: Vec<Value>,
}

impl SyntaxLabels {
    fn insert(&mut self, label: Value) -> JsonResult<usize> {
        let id = self.labels.len();
        self.labels.try_reserve(1).map_err(|_| allocation_error())?;
        self.labels.push(label);
        Ok(id)
    }

    fn kind(
        &mut self,
        slot: usize,
        kind: &impl std::fmt::Debug,
        charge: &mut CompactResponse,
    ) -> JsonResult<usize> {
        if let Some(Some((id, len))) = self.kinds.get(slot) {
            charge.omitted_bytes += len + 3;
            charge.omitted_nodes += 1;
            return Ok(*id);
        }
        let label = format!("{kind:?}");
        if self.kinds.len() <= slot {
            self.kinds
                .try_reserve(slot + 1 - self.kinds.len())
                .map_err(|_| allocation_error())?;
            self.kinds.resize(slot + 1, None);
        }
        self.kinds[slot] = Some((self.labels.len(), label.len()));
        self.insert(Value::String(label))
    }

    fn node(
        &mut self,
        tree: &latech_core::SyntaxTree,
        node: &Node,
        charge: &mut CompactResponse,
    ) -> JsonResult<usize> {
        if let Some(name) = tree.environment(node) {
            charge.omitted_bytes += r#","name":"#.len() - "[,]".len();
            return self.insert(array([string("Environment"), string(name)])?);
        }
        self.kind(node.label() as usize, &node.kind(), charge)
    }
}

fn packed_syntax(
    tree: &latech_core::SyntaxTree,
    include_tokens: bool,
    charge: &mut CompactResponse,
) -> JsonResult<(Value, Option<Value>, Vec<u8>)> {
    let children = tree.nodes.len() - 1;
    let token_words = if include_tokens {
        3 * tree.tokens.len()
    } else {
        0
    };
    let metadata_words = if matches!(charge.abi, CompactAbi::AnalysisV2 { .. }) {
        6 * tree.diagnostics.len() + 11 * tree.symbols.len() + 1
    } else {
        0
    };
    let bytes = 4 * (1 + tree.nodes.len() * 7 + children + token_words + metadata_words);
    if bytes > MAX_OUTPUT {
        return Err(JsonError {
            kind: JsonErrorKind::OutputLimit,
            offset: 0,
        });
    }
    let mut binary = Vec::new();
    binary
        .try_reserve_exact(bytes)
        .map_err(|_| allocation_error())?;
    let mut word = |n: usize| binary.extend_from_slice(&(n as u32).to_le_bytes());
    let mut nodes = SyntaxLabels::default();
    word(tree.nodes.len());
    for (id, node) in tree.nodes.iter().enumerate() {
        let (span, tokens) = (node.span(), node.token_range());
        let children = tree.children(id);
        let child_count = children.clone().count();
        word(nodes.node(tree, node, charge)?);
        word(span.start);
        word(span.end);
        word(node.parent().unwrap_or(usize::MAX));
        word(tokens.start);
        word(tokens.end);
        word(child_count);
        charge.omitted_bytes += r#"{"children":[],"kind":,"parent":,"span":,"tokenRange":}"#.len()
            + span_bytes(span.start, span.end)
            + node.parent().map_or("null".len(), decimal_digits)
            + span_bytes(tokens.start, tokens.end)
            + child_count.saturating_sub(1);
        charge.omitted_nodes += 2 * 5 + 2 * SPAN_MEMBERS + child_count;
        for child in children {
            word(child);
            charge.omitted_bytes += decimal_digits(child);
        }
    }
    let tokens = if include_tokens {
        let mut tokens = SyntaxLabels::default();
        for token in &tree.tokens {
            word(tokens.kind(token.kind as usize, &token.kind, charge)?);
            word(token.span.start);
            word(token.span.end);
            charge.omitted_bytes +=
                r#"{"kind":,"span":}"#.len() + span_bytes(token.span.start, token.span.end);
            charge.omitted_nodes += 2 * 2 + SPAN_MEMBERS;
        }
        Some(Value::Array(tokens.labels))
    } else {
        None
    };
    Ok((Value::Array(nodes.labels), tokens, binary))
}

#[inline(never)]
fn syntax_json(
    tree: &latech_core::SyntaxTree,
    include_tokens: bool,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<(Value, Option<Value>)> {
    let nodes = array(tree.nodes.iter().enumerate().map(|(id, node)| {
        let kind = format!("{:?}", node.kind());
        let tokens = node.token_range();
        let children = array(tree.children(id).map(|child| Ok(child.into())))?;
        wire_record(
            compact.as_deref_mut(),
            [
                ("kind", WireField::Value(Value::String(kind))),
                ("span", WireField::Span(node.span())),
                ("parent", WireField::Value(node.parent().into())),
                ("children", WireField::Value(children)),
                (
                    "tokenRange",
                    WireField::Span(Span {
                        start: tokens.start,
                        end: tokens.end,
                    }),
                ),
                (
                    "name",
                    match tree.environment(node) {
                        Some(name) => WireField::Value(string(name)?),
                        None => WireField::Absent,
                    },
                ),
            ],
        )
    }))?;
    let tokens = if include_tokens {
        Some(array(tree.tokens.iter().map(|token| {
            let kind = Value::String(format!("{:?}", token.kind));
            wire_record(
                compact.as_deref_mut(),
                [
                    ("kind", WireField::Value(kind)),
                    ("span", WireField::Span(token.span)),
                ],
            )
        }))?)
    } else {
        None
    };
    Ok((nodes, tokens))
}

fn analysis_commands(response: &mut CompactResponse, known: usize) -> JsonResult<Value> {
    if known != 0 {
        thread_local! {
            static COMMANDS: Option<(usize, usize)> = string_array_charge(math_commands()).ok();
        }
        if let Some((count, bytes)) = COMMANDS.with(|commands| *commands)
            && known == count
        {
            response.omitted_bytes += bytes;
            response.omitted_nodes += count;
            return Ok(Value::Array(Vec::new()));
        }
    }
    array(math_commands().map(string))
}

fn packed_location(
    index: &LineIndex<'_>,
    span: Span,
    word: &mut impl FnMut(usize),
    charge: &mut CompactResponse,
) {
    word(span.start);
    word(span.end);
    charge.omitted_bytes += span_bytes(span.start, span.end);
    charge.omitted_nodes += 1 + SPAN_MEMBERS;
    if let (Some(start), Some(end)) = (index.position(span.start), index.position(span.end)) {
        charge.omitted_bytes += r#"{"end":,"start":}"#.len();
        charge.omitted_nodes += 1 + 2;
        for point in [start, end] {
            word(point.line as usize);
            word(point.character as usize);
            charge.omitted_bytes += r#"{"character":,"line":}"#.len()
                + decimal_digits(point.line as usize)
                + decimal_digits(point.character as usize);
            charge.omitted_nodes += 1 + 2 * 2;
        }
    } else {
        for _ in 0..4 {
            word(usize::MAX);
        }
        charge.omitted_bytes += "null".len();
        charge.omitted_nodes += 1;
    }
}

fn packed_metadata(
    tree: latech_core::SyntaxTree,
    source: &str,
    charge: &mut CompactResponse,
    binary: &mut Vec<u8>,
) -> JsonResult<(Value, Value)> {
    let mut word = |n: usize| binary.extend_from_slice(&(n as u32).to_le_bytes());
    if tree.diagnostics.is_empty() && tree.symbols.is_empty() {
        word(0);
        return Ok((Value::Array(Vec::new()), Value::Array(Vec::new())));
    }
    let index = LineIndex::new(source);
    let diagnostics = array(tree.diagnostics.into_iter().map(|diagnostic| {
        packed_location(&index, diagnostic.span, &mut word, charge);
        charge.omitted_bytes +=
            r#"{"code":,"message":,"range":,"severity":,"span":}"#.len() - "[,,]".len();
        charge.omitted_nodes += 5;
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        array([
            string(severity),
            string(diagnostic.code),
            Ok(Value::String(diagnostic.message)),
        ])
    }))?;
    let mut symbols = SyntaxLabels::default();
    let symbol_count = tree.symbols.len();
    for symbol in tree.symbols {
        packed_location(&index, symbol.span, &mut word, charge);
        word(symbols.kind(symbol.kind as usize, &symbol.kind, charge)?);
        word(symbols.insert(string(&symbol.name)?)?);
        word(symbol.scope);
        word(symbol.target.unwrap_or(usize::MAX));
        word(symbol.level as usize);
        charge.omitted_bytes +=
            r#"{"kind":,"level":,"name":,"range":,"scope":,"span":,"target":}"#.len() - ",".len()
                + decimal_digits(symbol.scope)
                + symbol.target.map_or("null".len(), decimal_digits)
                + decimal_digits(symbol.level as usize);
        charge.omitted_nodes += 1 + 7 + 3;
    }
    word(symbol_count);
    Ok((diagnostics, Value::Array(symbols.labels)))
}

fn analyze_request(
    source: &str,
    include_tokens: bool,
    lint: LintPolicy,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<(Value, Vec<u8>)> {
    let mut tree = parse(source);
    lint.apply(&mut tree.diagnostics);
    let (nodes, tokens, mut binary) = if let Some(response) = compact.as_deref_mut()
        && matches!(
            response.abi,
            CompactAbi::Analysis | CompactAbi::AnalysisV2 { .. }
        ) {
        packed_syntax(&tree, include_tokens, response)?
    } else {
        let (nodes, tokens) = syntax_json(&tree, include_tokens, compact.as_deref_mut())?;
        (nodes, tokens, Vec::new())
    };
    let root = tree.root;
    let (commands, diagnostics, symbols) = if let Some(response) = compact.as_deref_mut()
        && let CompactAbi::AnalysisV2 { known_commands } = response.abi
    {
        let commands = analysis_commands(response, known_commands)?;
        let (diagnostics, symbols) = packed_metadata(tree, source, response, &mut binary)?;
        (commands, diagnostics, symbols)
    } else {
        let index = LineIndex::new(source);
        let mut packed = compact.filter(|c| matches!(c.abi, CompactAbi::Analysis));
        let diagnostics = array(
            tree.diagnostics
                .iter()
                .map(|diagnostic| diagnostic_json(&index, diagnostic, packed.as_deref_mut())),
        )?;
        let symbols = array(tree.symbols.iter().map(|symbol| {
            let range = wire_range(&index, symbol.span, packed.as_deref_mut())?;
            wire_record(
                packed.as_deref_mut(),
                [
                    (
                        "kind",
                        WireField::Value(Value::String(format!("{:?}", symbol.kind))),
                    ),
                    ("name", WireField::Value(string(&symbol.name)?)),
                    ("span", WireField::Span(symbol.span)),
                    ("range", WireField::Value(range)),
                    ("scope", WireField::Value(symbol.scope.into())),
                    ("target", WireField::Value(symbol.target.into())),
                    ("level", WireField::Value(symbol.level.into())),
                ],
            )
        }))?;
        (array(math_commands().map(string))?, diagnostics, symbols)
    };
    let mut result = fields([
        ("mode", string("raw-source")?),
        ("root", root.into()),
        ("mathCommands", commands),
        ("nodes", nodes),
        ("diagnostics", diagnostics),
        ("symbols", symbols),
    ])?;
    if let Some(tokens) = tokens {
        result.insert("tokens".into(), tokens)?;
    }
    Ok((
        record([("ok", Value::Bool(true)), ("result", Value::Object(result))])?,
        binary,
    ))
}
