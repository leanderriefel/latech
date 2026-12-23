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

use std::cell::RefCell;

use latech_core::{
    CompileError, ControlNames, Diagnostic, Font, FontOutlineFormat, JobClock, Lexer, LineIndex,
    LintPolicy, MathOptions, MemoryFiles, NodeKind, Origin, RasterMathOptions, RasterOptions,
    Severity, SourceMap, SourceRun, Span, TokenKind, compile_with_provider, math_commands, parse,
    render_math, render_math_raster, render_math_raster_with_font, render_math_with_font,
};
use latech_json::{JsonError, JsonErrorKind, Limits, Number, Object, OutputLimit, Value};
use lines::Lines;

mod analysis;
mod lines;
mod source_pdf;
mod wire_number;

const MAX_INPUT: usize = 1_048_576;
const MAX_OUTPUT: usize = 33_554_432;
const MAX_MACROS: usize = 1_024;
const MAX_FILES: usize = 1_024;
const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;
const MAX_FONTS: usize = 8;

struct StoredFont {
    id: u32,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct State {
    input: Vec<u8>,
    ready: bool,
    output: Vec<u8>,
    binary: Vec<u8>,
    analyzer: analysis::Analyzer,
    source_input: Option<source_pdf::SourceInput>,
    source_format: Option<source_pdf::StoredFormat>,
    // Keep identifiers across reset so stale handles are never reused.
    last_source_format_id: u32,
    font_input: Vec<u8>,
    font_ready: bool,
    fonts: Vec<StoredFont>,
    // The last issued identifier survives reset, so stale handles are never reused.
    last_font_id: u32,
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

fn float(value: f32) -> JsonResult<Value> {
    Number::from_f64(f64::from(value)).map(Value::Number)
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

fn integer(value: &Value) -> Option<i64> {
    value
        .as_number()
        .filter(|number| number.as_str() != "-0")
        .and_then(Number::as_i64)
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
    state.source_input = None;
    state.input.clear();
    state.output.clear();
    // The next result always moves in its own vector. Let format reloads
    // reuse the old allocation before uploading and decoding the snapshot.
    state.binary = Vec::new();
    state.font_input = Vec::new();
    state.font_ready = false;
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

/// Returns the number of initial source-map names shared by math results.
/// Pass zero for a full response. Passing the returned count back to this
/// instance omits that prefix on success. Zero means no prefix was omitted.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_math_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Math, known_names)
}

/// Encodes successful analyze nodes, tokens and compilePdf expansion traces as
/// tuples. Returns the verified bootstrap name count for compilePdf. Pass that
/// count back on the same instance to omit the prefix. Errors stay in full.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_source_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Source, known_names)
}

/// For analyze, return node and optional token labels in JSON and little-endian
/// u32 rows in the binary buffer. The node count precedes rows of label, span,
/// parent (u32::MAX for none), token range, child count and child IDs. Token
/// rows contain a label and span. Named environment labels pair kind and name.
/// Symbols and diagnostics use tuples. Other requests use the full JSON ABI.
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
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_analysis_v2(known_commands: usize) -> u32 {
    execute(Some(&mut CompactResponse {
        abi: CompactAbi::AnalysisV2 { known_commands },
        ..Default::default()
    }))
}

/// Like source_v1 for compilePdf, with source tuples and flat expansion rows for origins in the
/// main source. The two origins carry expansion ID and span, followed by name.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_pdf_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Pdf, known_names)
}

/// Like pdf_v1. A numeric expansion repeats the preceding main-source
/// expansion with the same call width and a new call start byte.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_pdf_v2(known_names: usize) -> usize {
    execute_compact(CompactAbi::PdfV2(None), known_names)
}

fn execute_compact(abi: CompactAbi, known_names: usize) -> usize {
    let mut response = CompactResponse {
        abi,
        known_names,
        ..CompactResponse::default()
    };
    if execute(Some(&mut response)) == 1 {
        response.shared
    } else {
        0
    }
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
        let source_input = state.source_input.take();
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
        if operation == "loadSourceFormat" {
            return source_pdf::load_format(&mut state, object, source_input);
        }
        if source_input
            .as_ref()
            .is_some_and(|upload| upload.kind == source_pdf::UploadKind::LargeFormat)
        {
            save_output(
                &mut state,
                failure(
                    "protocol",
                    "A large format upload requires loadSourceFormat",
                )
                .into_value(),
            );
            return 0;
        }
        let bytes = source_input.as_ref().map(|upload| upload.bytes.as_slice());
        let mut compact = compact.filter(|c| match c.abi {
            CompactAbi::Analysis | CompactAbi::AnalysisV2 { .. } => operation == "analyze",
            CompactAbi::Pdf | CompactAbi::PdfV2(_) => operation == "compilePdf",
            CompactAbi::Math => matches!(operation, "renderMath" | "rasterizeMath"),
            CompactAbi::Source => matches!(operation, "compilePdf" | "analyze"),
        });
        let response = match dispatch(object, operation, &state, bytes, compact.as_deref_mut()) {
            Ok((response, binary)) => {
                state.binary = binary;
                Ok(response)
            }
            Err(error) => error.into_value(),
        };
        let binary_limit = if operation == "makeSourceFormat" {
            source_pdf::MAX_FORMAT_INPUT
        } else {
            MAX_OUTPUT
        };
        u32::from(save_output_with_limits(
            &mut state,
            response,
            binary_limit,
            compact.as_deref(),
        ))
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
        let last_font_id = state.last_font_id;
        *state = State {
            last_font_id,
            last_source_format_id: state.last_source_format_id,
            ..State::default()
        };
    });
}

/// Optional binary-font extension to ABI 1. Existing JSON requests are unchanged.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_abi_version() -> u32 {
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_compile_pdf_font_abi_version() -> u32 {
    1
}

/// Upload binary compilePdf inputs outside the JSON request.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_compile_pdf_source_abi_version() -> u32 {
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_max_font_bytes() -> u32 {
    MAX_FONT_BYTES as u32
}

/// Start one initialized binary upload. Pending uploads and request/results are
/// invalidated, while previously loaded fonts survive failures. Stored fonts and
/// this upload together may contain at most 16 MiB, with at most eight handles.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_begin(length: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.input.clear();
        state.ready = false;
        state.source_input = None;
        state.output.clear();
        state.binary.clear();
        state.font_input = Vec::new();
        state.font_ready = false;
        let stored_bytes: usize = state.fonts.iter().map(|font| font.bytes.len()).sum();
        let error = if state.fonts.len() >= MAX_FONTS || state.last_font_id == u32::MAX {
            Some(failure("fontLimit", "Loaded font handle limit exceeded"))
        } else if length as usize > MAX_FONT_BYTES - stored_bytes {
            Some(failure(
                "fontLimit",
                "Loaded fonts exceed the 16 MiB byte limit",
            ))
        } else if state.font_input.try_reserve_exact(length as usize).is_err() {
            Some(failure(
                "allocation",
                "Could not allocate font upload buffer",
            ))
        } else {
            None
        };
        if let Some(error) = error {
            save_output(&mut state, error.into_value());
            return 0;
        }
        state.font_input.resize(length as usize, 0);
        state.font_ready = true;
        1
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_input_ptr() -> usize {
    STATE.with(|state| state.borrow().font_input.as_ptr() as usize)
}

/// Scalar alternative to writing the initialized font upload buffer directly.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_input_byte(index: u32, byte: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if !state.font_ready || byte > 255 {
            return 0;
        }
        let Some(target) = state.font_input.get_mut(index as usize) else {
            return 0;
        };
        *target = byte as u8;
        1
    })
}

/// Validate and retain one immutable supplied font. On success, the JSON result
/// includes its nonzero handle and metadata. No caller pointer is accepted.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_commit() -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.output.clear();
        state.binary.clear();
        if !state.font_ready {
            save_output(
                &mut state,
                failure("protocol", "Call latech_font_begin before font commit").into_value(),
            );
            return 0;
        }
        state.font_ready = false;
        let bytes = std::mem::take(&mut state.font_input);
        let response: Result<(u32, Value), BridgeError> = (|| {
            let font = Font::parse(&bytes).map_err(|message| failure("font", message))?;
            let id = state.last_font_id + 1;
            let response = record([
                ("ok", Value::Bool(true)),
                (
                    "result",
                    record([
                        ("id", id.into()),
                        ("byteLength", bytes.len().into()),
                        ("postscriptName", string(font.postscript_name())?),
                        ("glyphCount", font.glyph_count().into()),
                        ("unitsPerEm", font.units_per_em().into()),
                        (
                            "outlineFormat",
                            string(match font.outline_format() {
                                FontOutlineFormat::TrueType => "truetype",
                                FontOutlineFormat::Cff1 => "cff1",
                            })?,
                        ),
                    ])?,
                ),
            ])?;
            state.fonts.try_reserve(1).map_err(|_| allocation_error())?;
            Ok((id, response))
        })();
        match response {
            Ok((id, response)) => {
                // Publish only after successful JSON serialization. An allocation
                // or output failure must not retain an unreachable font handle.
                if save_output(&mut state, Ok(response)) {
                    state.fonts.push(StoredFont { id, bytes });
                    state.last_font_id = id;
                    1
                } else {
                    0
                }
            }
            Err(error) => {
                save_output(&mut state, error.into_value());
                0
            }
        }
    })
}

/// Release a loaded handle. Unknown/stale handles return explicit error JSON.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_release(id: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.output.clear();
        state.binary.clear();
        if let Some(index) = state.fonts.iter().position(|font| font.id == id) {
            state.fonts.swap_remove(index);
            u32::from(save_output(
                &mut state,
                record([("ok", Value::Bool(true)), ("result", Value::Null)]),
            ))
        } else {
            save_output(
                &mut state,
                failure("fontHandle", "Unknown or released font handle").into_value(),
            );
            0
        }
    })
}

fn supplied_font<'a>(
    value: Option<&Value>,
    fonts: &'a [StoredFont],
) -> Result<Option<Font<'a>>, BridgeError> {
    let Some(value) = value else { return Ok(None) };
    let id = integer(value)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id != 0)
        .ok_or_else(|| failure("fontHandle", "font must be a positive integer handle"))?;
    let stored = fonts
        .iter()
        .find(|font| font.id == id)
        .ok_or_else(|| failure("fontHandle", "Unknown or released font handle"))?;
    // Font borrows immutable bytes only for this request. Parsing is repeated,
    // but no font upload/copy or per-glyph parse occurs within an expression.
    Font::parse(&stored.bytes)
        .map(Some)
        .map_err(|message| failure("font", message))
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

fn dispatch(
    object: &Object,
    operation: &str,
    state: &State,
    source_input: Option<&[u8]>,
    compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    if operation == "makeSourceFormat" {
        if state.source_format.is_some() {
            return Err(failure(
                "formatLimit",
                "Release the retained format before capturing another",
            ));
        }
        let bytes = source_input.ok_or_else(|| {
            failure(
                "protocol",
                "Call latech_source_input_begin before capturing a format",
            )
        })?;
        return source_pdf::capture(object, bytes);
    }
    let target = match operation {
        "compileSourcePdf" => Some(source_pdf::Target::Pdf),
        "compileSourceDvi" => Some(source_pdf::Target::Dvi),
        _ => None,
    };
    if let Some(target) = target {
        let bytes = source_input.ok_or_else(|| {
            failure(
                "protocol",
                "Call latech_source_input_begin before compiling a source job",
            )
        })?;
        return source_pdf::compile(object, bytes, state.source_format.as_ref(), target);
    }
    if source_input.is_some() && operation != "compilePdf" {
        return Err(failure(
            "protocol",
            "Source input requires a source job, compilePdf or format request",
        ));
    }
    let source = object
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| failure("request", "source must be a string"))?;
    let fonts = &state.fonts;
    match operation {
        "rasterizeGlyph" => {
            known_fields(
                object,
                &[
                    "operation",
                    "source",
                    "pixelsPerEm",
                    "color",
                    "subpixelRows",
                    "font",
                ],
            )?;
            let mut chars = source.chars();
            let c = chars.next().ok_or_else(|| {
                failure("options", "Glyph source must contain one Unicode scalar")
            })?;
            if chars.next().is_some() {
                return Err(failure(
                    "options",
                    "Glyph source must contain one Unicode scalar",
                ));
            }
            let mut options = RasterOptions::default();
            if let Some(value) = object.get("pixelsPerEm") {
                options.pixels_per_em = wire_number::as_f64(value)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| failure("options", "pixelsPerEm must be a finite number"))?
                    as f32;
            }
            if let Some(value) = object.get("subpixelRows") {
                options.subpixel_rows = value
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or_else(|| {
                        failure("options", "subpixelRows must be an integer in 1..16")
                    })?;
            }
            if let Some(value) = object.get("color") {
                let color = value
                    .as_array()
                    .filter(|v| v.len() == 4)
                    .ok_or_else(|| failure("options", "color must contain four byte channels"))?;
                for (output, input) in options.color.iter_mut().zip(color) {
                    *output = input
                        .as_u64()
                        .and_then(|v| u8::try_from(v).ok())
                        .ok_or_else(|| {
                            failure("options", "color channels must be integers in 0..255")
                        })?;
                }
            }
            let supplied = supplied_font(object.get("font"), fonts)?;
            let font = match supplied.as_ref() {
                Some(font) => font,
                None => Font::bundled().map_err(|message| failure("font", message))?,
            };
            let glyph = font
                .glyph(c)
                .ok_or_else(|| failure("font", "Font has no glyph for the character"))?;
            let image = font
                .rasterize(glyph.id, options)
                .map_err(|message| failure("raster", message))?;
            Ok((
                record([
                    ("ok", Value::Bool(true)),
                    (
                        "result",
                        record([
                            ("width", image.width.into()),
                            ("height", image.height.into()),
                            ("left", image.left.into()),
                            ("top", image.top.into()),
                            ("advance", float(image.advance)?),
                        ])?,
                    ),
                ])?,
                image.rgba,
            ))
        }
        "renderMath" => {
            known_fields(object, &["operation", "source", "options"])?;
            render_request(source, object.get("options"), fonts, compact)
                .map(|value| (value, Vec::new()))
        }
        "rasterizeMath" => {
            known_fields(object, &["operation", "source", "options"])?;
            raster_request(source, object.get("options"), fonts, compact)
        }
        "compilePdf" => {
            known_fields(
                object,
                &[
                    "operation",
                    "source",
                    "path",
                    "files",
                    "binaryFiles",
                    "clock",
                    "includeLayout",
                    "font",
                ],
            )?;
            compile_request(source, object, fonts, compact, source_input)
        }
        "analyze" => {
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
        _ => Err(failure(
            "operation",
            format!("Unsupported operation {operation:?}"),
        )),
    }
}

fn span_json(span: Span) -> JsonResult<Value> {
    record([("start", span.start.into()), ("end", span.end.into())])
}

fn location_json(map: &SourceMap, span: Span) -> JsonResult<Object> {
    let mut value = fields([("span", span_json(span)?)])?;
    if let Some((file, local)) = map.locate(span) {
        value.insert("path".into(), string(&file.path)?)?;
        value.insert("localSpan".into(), span_json(local)?)?;
    }
    Ok(value)
}

fn origin_json(map: &SourceMap, origin: Origin) -> JsonResult<Value> {
    let mut value = location_json(map, origin.span)?;
    value.insert("expansion".into(), origin.expansion.into())?;
    Ok(Value::Object(value))
}

// Within one response, file offsets distinguish separate reads of the same
// path. Reuse the UTF-16 index for warnings, log messages and error notes.
#[derive(Default)]
struct RangeIndexes<'a> {
    files: std::collections::BTreeMap<usize, Lines<'a>>,
    retained: usize,
}

impl<'a> RangeIndexes<'a> {
    fn location(&mut self, map: &'a SourceMap, span: Span) -> JsonResult<Object> {
        const MAX_RETAINED: usize = 4 * 1024 * 1024;

        let mut value = location_json(map, span)?;
        if let Some((file, local)) = map.locate_display(span) {
            let key = file.span.start;
            let range = if let Some(index) = self.files.get_mut(&key) {
                range_json(index, local)?
            } else {
                let mut index = Lines::new(&file.text);
                let range = range_json(&mut index, local)?;
                let bytes = index.storage_bytes();
                if bytes <= MAX_RETAINED - self.retained {
                    self.retained += bytes;
                    self.files.insert(key, index);
                }
                range
            };
            value.insert("range".into(), range)?;
        }
        Ok(value)
    }
}

fn map_json_with_expansions(map: &SourceMap, include_expansions: bool) -> JsonResult<Object> {
    map_json_with_indexes(map, include_expansions, &mut RangeIndexes::default(), None)
}

fn map_json_with_indexes<'a>(
    map: &'a SourceMap,
    include_expansions: bool,
    indexes: &mut RangeIndexes<'a>,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<Object> {
    let name_offset = if let Some(response) = compact.as_deref_mut() {
        response.abbreviate(&map.names);
        response.omitted_count()
    } else {
        0
    };
    let origin = |point: Origin| {
        if include_expansions {
            origin_json(map, point)
        } else {
            origin_json(
                map,
                Origin {
                    expansion: None,
                    ..point
                },
            )
        }
    };
    fields([
        (
            "names",
            if include_expansions {
                array(map.names.iter().skip(name_offset).map(|name| string(name)))?
            } else {
                Value::Array(Vec::new())
            },
        ),
        ("mainSource", map.main_source.into()),
        ("binaryMain", map.binary_main.into()),
        (
            "sources",
            array(map.sources.iter().enumerate().map(|(index, file)| {
                let role = if map.pseudo_sources.binary_search(&index).is_ok() {
                    "pseudo"
                } else if map.stream_sources.contains(&index) {
                    "stream"
                } else if map.generated_sources.contains(&index) {
                    "generated"
                } else {
                    "executed"
                };
                let mut pdf = compact
                    .as_deref_mut()
                    .filter(|c| matches!(c.abi, CompactAbi::Pdf | CompactAbi::PdfV2(_)));
                let included = match (file.included_from, pdf.as_deref_mut()) {
                    (Some(point), Some(response)) => response.origin(map, point)?,
                    (Some(point), None) => origin(point)?,
                    (None, _) => Value::Null,
                };
                wire_record(
                    pdf,
                    [
                        ("path", WireField::Value(string(&file.path)?)),
                        ("span", WireField::Span(file.span)),
                        ("role", WireField::Value(string(role)?)),
                        (
                            "managed",
                            WireField::Value(map.managed_sources.contains(&index).into()),
                        ),
                        ("includedFrom", WireField::Value(included)),
                    ],
                )
            }))?,
        ),
        (
            "binarySources",
            array(map.binary_sources.iter().enumerate().map(|(index, file)| {
                record([
                    ("path", string(&file.path)?),
                    ("byteLength", file.byte_len.into()),
                    ("loadedFrom", origin(file.loaded_from)?),
                    ("metadataOnly", map.metadata_sources.contains(&index).into()),
                    ("managed", map.is_managed_binary_source(index).into()),
                ])
            }))?,
        ),
        (
            "generatedFiles",
            array(map.generated_files.iter().map(|file| {
                record([
                    ("path", string(&file.path)?),
                    ("text", string(&file.text)?),
                    ("origin", origin(file.origin)?),
                ])
            }))?,
        ),
        (
            "expansions",
            if include_expansions {
                array(map.expansions.iter().map(|trace| {
                    if let Some(response) = compact.as_deref_mut()
                        && matches!(
                            response.abi,
                            CompactAbi::Source | CompactAbi::Pdf | CompactAbi::PdfV2(_)
                        )
                    {
                        return response.expansion(map, trace);
                    }
                    record([
                        ("call", origin_json(map, trace.call)?),
                        ("definition", origin_json(map, trace.definition)?),
                        ("name", trace.name.into()),
                    ])
                }))?
            } else {
                Value::Array(Vec::new())
            },
        ),
        (
            "warnings",
            array(
                map.warnings
                    .iter()
                    .map(|warning| execution_message_json(map, warning, indexes)),
            )?,
        ),
        (
            "recoveredErrors",
            array(
                map.recovered_errors
                    .iter()
                    .map(|error| execution_message_json(map, &error.diagnostic, indexes)),
            )?,
        ),
        (
            "logMessages",
            array(
                map.log_messages
                    .iter()
                    .map(|message| execution_message_json(map, &message.diagnostic, indexes)),
            )?,
        ),
    ])
}

fn execution_message_json<'a>(
    map: &'a SourceMap,
    message: &CompileError,
    indexes: &mut RangeIndexes<'a>,
) -> JsonResult<Value> {
    let mut value = indexes.location(map, message.span)?;
    value.insert("message".into(), string(&message.message)?)?;
    value.insert(
        "notes".into(),
        array(message.notes.iter().map(|note| {
            let mut value = indexes.location(map, note.span)?;
            value.insert("message".into(), string(&note.message)?)?;
            Ok(Value::Object(value))
        }))?,
    )?;
    Ok(Value::Object(value))
}

fn range_json(lines: &mut Lines<'_>, span: Span) -> JsonResult<Value> {
    let Some(points) = lines.range(span) else {
        return Ok(Value::Null);
    };
    let [start, end] =
        points.map(|(line, unit)| record([("line", line.into()), ("character", unit.into())]));
    record([("start", start?), ("end", end?)])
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

fn response_error(value: JsonResult<Value>) -> BridgeError {
    match value {
        Ok(value) => BridgeError::Response(value),
        Err(error) => BridgeError::Encoding(error),
    }
}

fn compile_error(source: &str, error: CompileError, input_offset: usize) -> BridgeError {
    let mut lines = Lines::new(source);
    response_error((|| {
        record([
            ("ok", Value::Bool(false)),
            (
                "error",
                record([
                    ("code", string("compile")?),
                    ("message", Value::String(error.message)),
                    ("span", span_json(error.span)?),
                    ("range", range_json(&mut lines, error.span)?),
                    ("inputOffset", input_offset.into()),
                    (
                        "notes",
                        array(error.notes.iter().map(|note| {
                            record([
                                ("span", span_json(note.span)?),
                                ("range", range_json(&mut lines, note.span)?),
                                ("message", string(&note.message)?),
                            ])
                        }))?,
                    ),
                ])?,
            ),
        ])
    })())
}

fn macro_preamble(macros: Option<&Value>) -> Result<(String, Vec<Value>), BridgeError> {
    let Some(macros) = macros else {
        return Ok((String::new(), Vec::new()));
    };
    let macros = macros.as_object().ok_or_else(|| {
        failure(
            "options",
            "macros must be an object of TeX string definitions",
        )
    })?;
    if macros.len() > MAX_MACROS {
        return Err(failure(
            "options",
            "macros exceeds the 1024 definition limit",
        ));
    }
    let mut preamble = String::new();
    let mut definitions = Vec::new();
    for (name, value) in macros.iter() {
        let name_body = name
            .strip_prefix('\\')
            .ok_or_else(|| failure("options", "Macro names must begin with a backslash"))?;
        if name_body.is_empty()
            || !(name_body.chars().all(|ch| ch.is_ascii_alphabetic())
                || (name_body.chars().count() == 1
                    && !name_body
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_ascii_alphabetic())))
        {
            return Err(failure("options", format!("Invalid macro name {name:?}")));
        }
        let body = value
            .as_str()
            .ok_or_else(|| failure("options", format!("Macro {name:?} must be a TeX string")))?;
        let mut arity = 0;
        let mut depth = 0usize;
        let mut trailing_comment = false;
        let mut tokens = Lexer::new(body).peekable();
        while let Some(token) = tokens.next() {
            match token.kind {
                TokenKind::OpenBrace => depth += 1,
                TokenKind::CloseBrace => {
                    depth = depth.checked_sub(1).ok_or_else(|| {
                        failure(
                            "options",
                            format!("Macro {name:?} has an unmatched closing brace"),
                        )
                    })?;
                }
                TokenKind::Parameter => {
                    if tokens.peek().is_some_and(|next| {
                        next.kind == TokenKind::Parameter && next.span.start == token.span.end
                    }) {
                        tokens.next();
                    } else if let Some(next) = body.as_bytes().get(token.span.end)
                        && (b'1'..=b'9').contains(next)
                    {
                        arity = arity.max(*next - b'0');
                    }
                }
                TokenKind::Comment => trailing_comment = token.span.end == body.len(),
                _ => {}
            }
        }
        if depth != 0 {
            return Err(failure(
                "options",
                format!("Macro {name:?} has an unmatched opening brace"),
            ));
        }
        let start = preamble.len();
        preamble.push_str("\\def");
        preamble.push_str(name);
        for parameter in 1..=arity {
            preamble.push('#');
            preamble.push(char::from(b'0' + parameter));
        }
        preamble.push('{');
        let body_start = preamble.len();
        preamble.push_str(body);
        let body_end = preamble.len();
        if trailing_comment {
            preamble.push('\n');
        }
        preamble.push_str("}\n");
        definitions.try_reserve(1).map_err(|_| allocation_error())?;
        definitions.push(record([
            ("name", string(name)?),
            (
                "span",
                record([("start", start.into()), ("end", preamble.len().into())])?,
            ),
            (
                "body",
                record([("start", body_start.into()), ("end", body_end.into())])?,
            ),
        ])?);
        if preamble.len() > MAX_INPUT {
            return Err(failure(
                "inputLimit",
                "Macro preamble exceeds the 1 MiB source limit",
            ));
        }
    }
    Ok((preamble, definitions))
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

struct BootstrapNames {
    names: ControlNames,
    json_bytes: usize,
}

impl BootstrapNames {
    fn new() -> Option<Self> {
        let names = latech_core::TexEngine::new("").into_source_map().names;
        let (_, json_bytes) = string_array_charge(names.iter().map(String::as_str)).ok()?;
        Some(Self { names, json_bytes })
    }
}

#[derive(Default)]
enum CompactAbi {
    #[default]
    Math,
    Source,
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

impl CompactResponse {
    fn expansion(
        &mut self,
        map: &SourceMap,
        trace: latech_core::ExpansionTrace,
    ) -> JsonResult<Value> {
        if matches!(self.abi, CompactAbi::Pdf | CompactAbi::PdfV2(_))
            && let Some(main) = map.sources.get(map.main_source)
            && [trace.call, trace.definition].iter().all(|point| {
                map.locate(point.span)
                    .is_some_and(|(file, local)| std::ptr::eq(file, main) && local == point.span)
            })
        {
            let path_bytes = match self.main_path_bytes {
                Some(n) => n,
                None => {
                    let n = json_string_bytes(&main.path)?;
                    self.main_path_bytes = Some(n);
                    n
                }
            };
            return self.main_expansion(trace, path_bytes);
        }
        if let CompactAbi::PdfV2(previous) = &mut self.abi {
            *previous = None;
        }
        let call = self.origin(map, trace.call)?;
        let definition = self.origin(map, trace.definition)?;
        wire_record(
            Some(self),
            [
                ("call", WireField::Value(call)),
                ("definition", WireField::Value(definition)),
                ("name", WireField::Value(trace.name.into())),
            ],
        )
    }

    fn main_expansion(
        &mut self,
        trace: latech_core::ExpansionTrace,
        path_bytes: usize,
    ) -> JsonResult<Value> {
        let call = trace.call;
        let definition = trace.definition;
        let origin = |span: Span| {
            r#"{"expansion":,"localSpan":,"path":,"span":{"end":,"start":}}"#.len() - ",,".len()
                + path_bytes
                + span_bytes(span.start, span.end)
        };
        self.omitted_bytes += r#"{"call":,"definition":,"name":}"#.len() - "[,,]".len()
            + origin(call.span)
            + origin(definition.span);
        if self.omitted_bytes > MAX_OUTPUT {
            return Err(JsonError {
                kind: JsonErrorKind::OutputLimit,
                offset: 0,
            });
        }
        let origin_nodes = 1 + 4 * 2 + 2 * SPAN_MEMBERS;
        self.omitted_nodes += 3 + 2 * (origin_nodes - 3);
        if let CompactAbi::PdfV2(previous) = &mut self.abi
            && let Some(last) = previous.replace(trace)
            && last.name == trace.name
            && last.definition == definition
            && last.call.expansion == call.expansion
            && last.call.span.end - last.call.span.start == call.span.end - call.span.start
        {
            let digits = |n: u32| decimal_digits(n as usize);
            self.omitted_bytes += "[,,,,,,]".len()
                + call.expansion.map_or("null".len(), digits)
                + decimal_digits(call.span.end)
                + definition.expansion.map_or("null".len(), digits)
                + decimal_digits(definition.span.start)
                + decimal_digits(definition.span.end)
                + digits(trace.name);
            self.omitted_nodes += 7;
            return Ok(call.span.start.into());
        }
        array([
            Ok(call.expansion.into()),
            Ok(call.span.start.into()),
            Ok(call.span.end.into()),
            Ok(definition.expansion.into()),
            Ok(definition.span.start.into()),
            Ok(definition.span.end.into()),
            Ok(trace.name.into()),
        ])
    }

    fn origin(&mut self, map: &SourceMap, point: Origin) -> JsonResult<Value> {
        let (path, local) = match map.locate(point.span) {
            Some((file, local)) => (
                WireField::Value(string(&file.path)?),
                WireField::Span(local),
            ),
            None => (WireField::Absent, WireField::Absent),
        };
        wire_record(
            Some(self),
            [
                ("expansion", WireField::Value(point.expansion.into())),
                ("span", WireField::Span(point.span)),
                ("path", path),
                ("localSpan", local),
            ],
        )
    }

    fn omitted_count(&self) -> usize {
        if self.known_names == self.shared {
            self.shared
        } else {
            0
        }
    }

    fn abbreviate(&mut self, names: &ControlNames) {
        thread_local! {
            static PREFIX: Option<BootstrapNames> = BootstrapNames::new();
        }
        PREFIX.with(|prefix| {
            if let Some(prefix) = prefix
                && names.starts_with(&prefix.names)
            {
                self.shared = prefix.names.len();
                if self.omitted_count() != 0 {
                    // Keep the full JSON limit, including the comma before the first new name.
                    self.omitted_nodes += self.shared;
                    self.omitted_bytes +=
                        prefix.json_bytes + usize::from(names.len() > self.shared);
                }
            }
        });
    }
}

fn math_map_json(
    map: SourceMap,
    input_offset: usize,
    definitions: Vec<Value>,
    compact: Option<&mut CompactResponse>,
) -> JsonResult<Object> {
    let mut source_map = map_json_with_indexes(&map, true, &mut RangeIndexes::default(), compact)?;
    source_map.insert("inputOffset".into(), input_offset.into())?;
    source_map.insert("macroDefinitions".into(), Value::Array(definitions))?;
    Ok(source_map)
}

fn render_request(
    source: &str,
    options: Option<&Value>,
    fonts: &[StoredFont],
    compact: Option<&mut CompactResponse>,
) -> Result<Value, BridgeError> {
    let empty = Object::new();
    let options = match options {
        None => &empty,
        Some(value) => value
            .as_object()
            .ok_or_else(|| failure("options", "options must be an object"))?,
    };
    known_fields(options, &["displayMode", "macros", "font"])?;
    let display_mode = bool_field(options, "displayMode", false)?;
    let (mut effective_source, definitions) = macro_preamble(options.get("macros"))?;
    let input_offset = effective_source.len();
    if input_offset + source.len() > MAX_INPUT {
        return Err(failure(
            "inputLimit",
            "Source with macros exceeds the 1 MiB source limit",
        ));
    }
    effective_source.push_str(source);
    let font = supplied_font(options.get("font"), fonts)?;
    let options = MathOptions { display_mode };
    let output = match font.as_ref() {
        Some(font) => render_math_with_font(&effective_source, options, font),
        None => render_math(&effective_source, options),
    }
    .map_err(|error| compile_error(&effective_source, error, input_offset))?;
    let source_map = math_map_json(output.source_map, input_offset, definitions, compact)?;
    Ok(record([
        ("ok", Value::Bool(true)),
        (
            "result",
            record([
                ("svg", Value::String(output.svg)),
                ("mathml", Value::String(output.mathml)),
                ("width", float(output.width)?),
                ("height", float(output.height)?),
                ("depth", float(output.depth)?),
                ("sourceMap", Value::Object(source_map)),
            ])?,
        ),
    ])?)
}

fn raster_request(
    source: &str,
    options: Option<&Value>,
    fonts: &[StoredFont],
    compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    let empty = Object::new();
    let options = match options {
        None => &empty,
        Some(value) => value
            .as_object()
            .ok_or_else(|| failure("options", "options must be an object"))?,
    };
    known_fields(
        options,
        &[
            "displayMode",
            "macros",
            "pixelsPerEm",
            "color",
            "subpixelRows",
            "font",
        ],
    )?;
    let display_mode = bool_field(options, "displayMode", false)?;
    let mut raster = RasterMathOptions {
        display_mode,
        ..RasterMathOptions::default()
    };
    if let Some(value) = options.get("pixelsPerEm") {
        raster.pixels_per_em = wire_number::as_f64(value)
            .filter(|v| v.is_finite())
            .ok_or_else(|| failure("options", "pixelsPerEm must be a finite number"))?
            as f32;
    }
    if let Some(value) = options.get("subpixelRows") {
        raster.subpixel_rows = value
            .as_u64()
            .and_then(|v| u8::try_from(v).ok())
            .ok_or_else(|| failure("options", "subpixelRows must be an integer in 1..16"))?;
    }
    if let Some(value) = options.get("color") {
        let color = value
            .as_array()
            .filter(|v| v.len() == 4)
            .ok_or_else(|| failure("options", "color must contain four byte channels"))?;
        for (output, input) in raster.color.iter_mut().zip(color) {
            *output = input
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| failure("options", "color channels must be integers in 0..255"))?;
        }
    }
    let (mut effective_source, definitions) = macro_preamble(options.get("macros"))?;
    let input_offset = effective_source.len();
    if input_offset + source.len() > MAX_INPUT {
        return Err(failure(
            "inputLimit",
            "Source with macros exceeds the 1 MiB source limit",
        ));
    }
    effective_source.push_str(source);
    let font = supplied_font(options.get("font"), fonts)?;
    let output = match font.as_ref() {
        Some(font) => render_math_raster_with_font(&effective_source, raster, font),
        None => render_math_raster(&effective_source, raster),
    }
    .map_err(|error| compile_error(&effective_source, error, input_offset))?;
    let source_map = math_map_json(output.source_map, input_offset, definitions, compact)?;
    Ok((
        record([
            ("ok", Value::Bool(true)),
            (
                "result",
                record([
                    ("width", output.width.into()),
                    ("height", output.height.into()),
                    ("baseline", float(output.baseline)?),
                    ("originX", float(output.origin_x)?),
                    ("logicalWidth", float(output.logical_width)?),
                    ("logicalHeight", float(output.logical_height)?),
                    ("logicalDepth", float(output.logical_depth)?),
                    ("mathml", Value::String(output.mathml)),
                    ("sourceMap", Value::Object(source_map)),
                ])?,
            ),
        ])?,
        output.rgba,
    ))
}

fn source_run_json(map: &SourceMap, run: &SourceRun) -> JsonResult<Value> {
    record([
        ("output", span_json(run.output)?),
        ("origin", origin_json(map, run.origin)?),
        ("linear", run.linear.into()),
    ])
}

fn project_error(error: CompileError, map: &SourceMap) -> BridgeError {
    project_error_with_expansions(error, map, true)
}

fn project_error_with_expansions(
    error: CompileError,
    map: &SourceMap,
    include_expansions: bool,
) -> BridgeError {
    response_error((|| {
        let mut indexes = RangeIndexes::default();
        let mut value = indexes.location(map, error.span)?;
        value.insert("code".into(), string("compile")?)?;
        value.insert("message".into(), Value::String(error.message))?;
        value.insert(
            "notes".into(),
            array(error.notes.iter().map(|note| {
                let mut value = indexes.location(map, note.span)?;
                value.insert("message".into(), string(&note.message)?)?;
                Ok(Value::Object(value))
            }))?,
        )?;
        value.insert(
            "sourceMap".into(),
            Value::Object(map_json_with_indexes(
                map,
                include_expansions,
                &mut indexes,
                None,
            )?),
        )?;
        record([("ok", Value::Bool(false)), ("error", Value::Object(value))])
    })())
}

fn job_clock(options: &Object) -> Result<Option<JobClock>, BridgeError> {
    let Some(clock) = options.get("clock") else {
        return Ok(None);
    };
    let clock = clock
        .as_object()
        .ok_or_else(|| failure("options", "clock must be an object"))?;
    known_fields(
        clock,
        &["year", "month", "day", "time", "second", "utcOffsetMinutes"],
    )?;
    let field = |name: &str| {
        clock
            .get(name)
            .and_then(integer)
            .ok_or_else(|| failure("options", format!("clock.{name} must be an integer")))
    };
    let civil = JobClock::new(
        field("year")?,
        field("month")?,
        field("day")?,
        field("time")?,
    )
    .map_err(|message| failure("options", message))?;
    let clock = if clock.contains_key("second") || clock.contains_key("utcOffsetMinutes") {
        civil
            .with_seconds_and_offset(field("second")?, field("utcOffsetMinutes")?)
            .map_err(|message| failure("options", message))?
    } else {
        civil
    };
    Ok(Some(clock))
}

fn compile_request(
    source: &str,
    options: &Object,
    fonts: &[StoredFont],
    compact: Option<&mut CompactResponse>,
    binary_upload: Option<&[u8]>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    let include_layout = bool_field(options, "includeLayout", false)?;
    let path = MemoryFiles::normalize_path(match options.get("path") {
        None => "main.tex",
        Some(Value::String(path)) => path,
        Some(_) => return Err(failure("options", "path must be a string")),
    })
    .map_err(|error| failure("files", error))?;
    let mut files = MemoryFiles::new();
    if let Some(clock) = job_clock(options)? {
        files.set_job_clock(clock);
    }
    let mut file_count = 0;
    if let Some(file_values) = options.get("files") {
        let file_values = file_values
            .as_object()
            .ok_or_else(|| failure("options", "files must be an object of UTF-8 file contents"))?;
        if file_values.len() > MAX_FILES {
            return Err(failure("options", "files exceeds the 1024 file limit"));
        }
        file_count = file_values.len();
        for (name, value) in file_values.iter() {
            let text = value
                .as_str()
                .ok_or_else(|| failure("options", format!("File {name:?} must be a string")))?;
            files
                .insert(name, text)
                .map_err(|error| failure("files", error))?;
        }
    }
    if let Some(file_values) = options.get("binaryFiles") {
        let file_values = if binary_upload.is_some() {
            file_values
                .as_object()
                .ok_or_else(|| failure("options", "binaryFiles must be an object of byte ranges"))?
        } else {
            file_values
                .as_object()
                .ok_or_else(|| failure("options", "binaryFiles must be an object of byte arrays"))?
        };
        if file_values.len() > MAX_FILES - file_count {
            return Err(failure(
                "options",
                "files and binaryFiles exceed the combined 1024 file limit",
            ));
        }
        if let Some(bytes) = binary_upload {
            let mut input = source_pdf::Upload::job(bytes);
            for (name, value) in file_values.iter() {
                let data = input.file(value, name)?;
                files
                    .insert_binary(name, data)
                    .map_err(|error| failure("files", error))?;
            }
        } else {
            let mut remaining = MAX_INPUT;
            for (name, value) in file_values.iter() {
                let values = value.as_array().ok_or_else(|| {
                    failure(
                        "options",
                        format!("Binary file {name:?} must be a byte array"),
                    )
                })?;
                if values.len() > remaining {
                    return Err(failure(
                        "inputLimit",
                        "Binary files exceed the 1 MiB decoded input limit",
                    ));
                }
                remaining -= values.len();
                let mut data = Vec::new();
                data.try_reserve_exact(values.len())
                    .map_err(|_| allocation_error())?;
                for value in values {
                    let byte = value
                        .as_u64()
                        .and_then(|value| u8::try_from(value).ok())
                        .ok_or_else(|| {
                            failure(
                                "options",
                                format!(
                                    "Binary file {name:?} must contain integer bytes in 0..255"
                                ),
                            )
                        })?;
                    data.push(byte);
                }
                files
                    .insert_binary(name, data)
                    .map_err(|error| failure("files", error))?;
            }
        }
    }
    files
        .insert(&path, source)
        .map_err(|error| failure("files", error))?;
    let supplied = supplied_font(options.get("font"), fonts)?;
    let font = match supplied.as_ref() {
        Some(font) => font,
        None => Font::bundled().map_err(|message| failure("font", message))?,
    };
    let document = compile_with_provider(source, &path, font, &mut files)
        .map_err(|failure| project_error(failure.error, &failure.source_map))?;
    for file in &document.source_map.generated_files {
        if document
            .source_map
            .sources
            .iter()
            .enumerate()
            .any(|(index, source)| {
                source.path == file.path
                    && !document.source_map.stream_sources.contains(&index)
                    && !document.source_map.generated_sources.contains(&index)
            })
            || document
                .source_map
                .binary_sources
                .iter()
                .any(|source| source.path == file.path)
        {
            return Err(project_error(
                document.source_map.error(
                    file.origin,
                    "generated output path refers to an input dependency",
                ),
                &document.source_map,
            ));
        }
    }
    let binary = latech_pdf::render(&document, font).map_err(|error| failure("pdf", error))?;
    let mut result = fields([
        ("pageCount", document.pages.len().into()),
        ("pageWidth", float(document.page_width)?),
        ("pageHeight", float(document.page_height)?),
        ("fontSize", float(document.font_size)?),
        (
            "sourceMap",
            Value::Object(map_json_with_indexes(
                &document.source_map,
                true,
                &mut RangeIndexes::default(),
                compact,
            )?),
        ),
    ])?;
    if include_layout {
        result.insert(
            "pages".into(),
            array(document.pages.iter().map(|page| {
                record([
                    (
                        "lines",
                        array(page.lines.iter().map(|line| {
                            record([
                                ("x", float(line.x)?),
                                ("y", float(line.y)?),
                                ("text", string(&line.text)?),
                                ("height", float(line.height)?),
                                ("depth", float(line.depth)?),
                                ("extraSpace", float(line.extra_space)?),
                                ("positioned", line.positioned.into()),
                                (
                                    "sources",
                                    array(
                                        line.sources
                                            .iter()
                                            .map(|run| source_run_json(&document.source_map, run)),
                                    )?,
                                ),
                                (
                                    "runs",
                                    array(line.runs.iter().map(|run| {
                                        let mut positioned = painted_fields(
                                            [
                                                ("range", span_json(run.range)?),
                                                ("x", float(run.x)?),
                                                ("y", float(run.y)?),
                                                ("size", float(run.size)?),
                                                ("bold", run.bold.into()),
                                                ("italic", run.italic.into()),
                                                ("xScale", float(run.x_scale)?),
                                                ("yScale", float(run.y_scale)?),
                                            ],
                                            run.color,
                                        )?;
                                        if let Some(id) = run.glyph_id
                                            && line.text[run.range.start..run.range.end]
                                                .chars()
                                                .next()
                                                .and_then(|character| font.glyph(character))
                                                .is_none_or(|glyph| glyph.id != id)
                                        {
                                            positioned
                                                .insert("glyphId".into(), u32::from(id).into())?;
                                        }
                                        Ok(Value::Object(positioned))
                                    }))?,
                                ),
                                ("rules", array(line.rules.iter().map(rule_json))?),
                            ])
                        }))?,
                    ),
                    ("rules", array(page.rules.iter().map(rule_json))?),
                ])
            }))?,
        )?;
    }
    Ok((
        record([("ok", Value::Bool(true)), ("result", Value::Object(result))])?,
        binary,
    ))
}

fn rule_json(rule: &latech_core::Rule) -> JsonResult<Value> {
    painted_fields(
        [
            ("x", float(rule.x)?),
            ("y", float(rule.y)?),
            ("width", float(rule.width)?),
            ("height", float(rule.height)?),
        ],
        rule.color,
    )
    .map(Value::Object)
}

fn painted_fields<const N: usize>(
    entries: [(&str, Value); N],
    color: Option<latech_core::RgbColor>,
) -> JsonResult<Object> {
    let mut object = fields(entries)?;
    if let Some(color) = color {
        object.insert(
            "color".into(),
            array(
                color
                    .channels()
                    .map(|channel| Ok(u32::from(channel).into())),
            )?,
        )?;
    }
    Ok(object)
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

    fn node(&mut self, kind: &NodeKind, charge: &mut CompactResponse) -> JsonResult<usize> {
        let slot = match kind {
            NodeKind::Environment { name } => {
                charge.omitted_bytes += r#","name":"#.len() - "[,]".len();
                return self.insert(array([string("Environment"), string(name)])?);
            }
            kind => analysis::node_label(kind) as usize,
        };
        self.kind(slot, kind, charge)
    }
}

fn packed_syntax(
    tree: &latech_core::SyntaxTree,
    include_tokens: bool,
    charge: &mut CompactResponse,
) -> JsonResult<(Value, Option<Value>, Vec<u8>)> {
    let children = tree
        .nodes
        .iter()
        .map(|node| node.children.len())
        .sum::<usize>();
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
    for node in &tree.nodes {
        let kind = nodes.node(&node.kind, charge)?;
        word(kind);
        word(node.span.start);
        word(node.span.end);
        word(node.parent.unwrap_or(usize::MAX));
        word(node.token_range.start);
        word(node.token_range.end);
        word(node.children.len());
        charge.omitted_bytes += r#"{"children":[],"kind":,"parent":,"span":,"tokenRange":}"#.len()
            + span_bytes(node.span.start, node.span.end)
            + node.parent.map_or("null".len(), decimal_digits)
            + span_bytes(node.token_range.start, node.token_range.end)
            + node.children.len().saturating_sub(1);
        charge.omitted_nodes += 2 * 5 + 2 * SPAN_MEMBERS + node.children.len();
        for &child in &node.children {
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
    let nodes = array(tree.nodes.iter().map(|node| {
        let (kind, name) = match &node.kind {
            NodeKind::Environment { name } => ("Environment".into(), Some(name.as_str())),
            NodeKind::Token(kind) => (format!("Token({kind:?})"), None),
            kind => (format!("{kind:?}"), None),
        };
        let children = array(node.children.iter().map(|child| Ok((*child).into())))?;
        wire_record(
            compact.as_deref_mut(),
            [
                ("kind", WireField::Value(Value::String(kind))),
                ("span", WireField::Span(node.span)),
                ("parent", WireField::Value(node.parent.into())),
                ("children", WireField::Value(children)),
                (
                    "tokenRange",
                    WireField::Span(Span {
                        start: node.token_range.start,
                        end: node.token_range.end,
                    }),
                ),
                (
                    "name",
                    match name {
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
        word(symbols.insert(Value::String(symbol.name))?);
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

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_INIT: &str = r"\catcode123=1 \catcode125=2 \dump";
    const BIBER_BCF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">tiny</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1">
      <bcf:sortitem order="1">title</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>"#;
    const BIBER_BIB: &str = r#"@book{tiny,
  author = {Ada Lovelace},
  title = {Notes on the Analytical Engine},
  year = {1843}
}
"#;

    fn biber_source(bcf: &str) -> String {
        let mut lines = vec![r"\immediate\openout1=main.bcf".to_owned()];
        for line in bcf.lines() {
            lines.push(format!(r"\immediate\write1{{{line}}}"));
        }
        lines.extend(
            [
                r"\immediate\closeout1",
                r"\openin3=main.aux",
                r"\ifeof3",
                r"\immediate\openout3=main.aux",
                r"\immediate\write3{seen}",
                r"\immediate\closeout3",
                r"\else",
                r"\closein3",
                r"\openin2=main.bbl",
                r"\ifeof2",
                r"\errmessage{missing staged BBL}",
                r"\else",
                r"\closein2",
                r"\fi",
                r"\fi",
                r"\shipout\vbox{\hrule width 20pt height 2pt}",
                r"\end",
            ]
            .map(str::to_owned),
        );
        lines.join("\n")
    }

    fn abi_call(request: Value, upload: Vec<u8>) -> (bool, Value, Vec<u8>) {
        let json =
            String::from_utf8(latech_json::serialize(&request, OutputLimit::default()).unwrap())
                .unwrap();
        assert!(json.len() <= MAX_INPUT);
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.input = json.into_bytes();
            state.ready = true;
            state.source_input = Some(source_pdf::SourceInput {
                kind: source_pdf::UploadKind::Job,
                bytes: upload,
            });
            state.output.clear();
            state.binary.clear();
        });
        let ok = execute(None) == 1;
        let (output, binary) = STATE.with(|state| {
            let state = state.borrow();
            (state.output.clone(), state.binary.clone())
        });
        let text = String::from_utf8(output).unwrap();
        let value = match parse_request(&text) {
            Ok(value) => value,
            Err(_) => panic!("bridge response was not valid JSON"),
        };
        (ok, value, binary)
    }

    fn at<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
        path.iter()
            .fold(value, |value, key| value.get(key).unwrap())
    }

    #[test]
    fn source_biber_passes_stage_virtual_bibliography() {
        let (ok, _, format_bytes) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("makeSourceFormat").unwrap()),
                    ("source", string(MINIMAL_INIT).unwrap()),
                    ("path", string("init.tex").unwrap()),
                    ("outputPath", string("kernel.ltf").unwrap()),
                ])
                .unwrap(),
            ),
            Vec::new(),
        );
        assert!(ok);
        assert!(!format_bytes.is_empty());
        let (ok, loaded, _) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("loadSourceFormat").unwrap()),
                    (
                        "format",
                        record([
                            ("path", string("kernel.ltf").unwrap()),
                            ("offset", 0u32.into()),
                            ("byteLength", (format_bytes.len() as u32).into()),
                        ])
                        .unwrap(),
                    ),
                ])
                .unwrap(),
            ),
            format_bytes,
        );
        assert!(ok);
        let id = at(&loaded, &["result", "id"]).as_u64().unwrap();
        let source = biber_source(BIBER_BCF);
        let request = fields([
            ("operation", string("compileSourcePdf").unwrap()),
            ("format", id.into()),
            ("source", string(&source).unwrap()),
            ("path", string("main.tex").unwrap()),
            (
                "files",
                record([("refs.bib", string(BIBER_BIB).unwrap())]).unwrap(),
            ),
            ("biber", Value::Bool(true)),
        ])
        .unwrap();
        let (ok, response, pdf) = abi_call(Value::Object(request), Vec::new());
        assert!(ok);
        assert_eq!(pdf.get(..5), Some(&b"%PDF-"[..]));
        assert_eq!(at(&response, &["result", "pageCount"]).as_u64(), Some(1));
        assert_eq!(at(&response, &["result", "passCount"]).as_u64(), Some(2));
        let bbl = at(&response, &["result", "bibliography", "bbl", "text"])
            .as_str()
            .unwrap();
        assert!(bbl.contains(r"\entry{tiny}{book}{}{}"));
        assert!(bbl.contains(r"\field{title}{Notes on the Analytical Engine}"));
        let blg = at(&response, &["result", "bibliography", "blg", "text"])
            .as_str()
            .unwrap();
        assert!(blg.contains("Reading 'main.bcf'"));
        assert!(blg.contains("Found BibTeX data source 'refs.bib'"));

        let conflict = Value::Object(
            fields([
                ("operation", string("compileSourcePdf").unwrap()),
                ("format", id.into()),
                (
                    "source",
                    string(r"\shipout\vbox{\hrule width 20pt height 2pt}\end").unwrap(),
                ),
                ("path", string("main.tex").unwrap()),
                ("bibtex", Value::Bool(true)),
                ("biber", Value::Bool(true)),
            ])
            .unwrap(),
        );
        let (ok, response, _) = abi_call(conflict, Vec::new());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("bibtex and biber are mutually exclusive")
        );
    }

    #[test]
    fn source_interaction_recovers_recoverable_errors() {
        const RECOVERED: &str =
            r"\errmessage{recovered source error}\shipout\vbox{\hrule width 20pt height 2pt}\end";
        let (ok, _, format_bytes) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("makeSourceFormat").unwrap()),
                    ("source", string(MINIMAL_INIT).unwrap()),
                    ("path", string("init.tex").unwrap()),
                    ("outputPath", string("kernel.ltf").unwrap()),
                ])
                .unwrap(),
            ),
            Vec::new(),
        );
        assert!(ok);
        assert_eq!(source_pdf::latech_source_interaction_abi_version(), 1);
        let request = |operation: &str, interaction: Option<&str>, rerun: bool| {
            let mut fields = fields([
                ("operation", string(operation).unwrap()),
                (
                    "format",
                    record([
                        ("path", string("kernel.ltf").unwrap()),
                        ("offset", 0u32.into()),
                        ("byteLength", (format_bytes.len() as u32).into()),
                    ])
                    .unwrap(),
                ),
                ("source", string(RECOVERED).unwrap()),
                ("path", string("main.tex").unwrap()),
            ])
            .unwrap();
            if let Some(mode) = interaction {
                fields
                    .insert("interaction".into(), string(mode).unwrap())
                    .unwrap();
            }
            if rerun {
                fields.insert("rerun".into(), Value::Bool(true)).unwrap();
            }
            Value::Object(fields)
        };

        let (ok, response, _) = abi_call(
            request("compileSourcePdf", None, false),
            format_bytes.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("compile"));
        assert!(
            at(&response, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("TeX error: recovered source error")
        );

        let (ok, response, pdf) = abi_call(
            request("compileSourcePdf", Some("nonstopmode"), false),
            format_bytes.clone(),
        );
        assert!(ok);
        assert_eq!(pdf.get(..5), Some(&b"%PDF-"[..]));
        assert_eq!(at(&response, &["result", "pageCount"]).as_u64(), Some(1));
        let diagnostics = at(&response, &["result", "diagnostics"]).as_u64().unwrap();
        assert!(diagnostics >= 1);
        let recovered = at(&response, &["result", "sourceMap", "recoveredErrors"])
            .as_array()
            .unwrap();
        assert_eq!(recovered.len(), diagnostics as usize);
        assert_eq!(
            recovered[0].get("path").and_then(Value::as_str),
            Some("main.tex")
        );
        assert!(
            recovered[0]
                .get("message")
                .and_then(Value::as_str)
                .unwrap()
                .contains("recovered source error")
        );

        let (ok, response, scroll_pdf) = abi_call(
            request("compileSourcePdf", Some("scrollmode"), false),
            format_bytes.clone(),
        );
        assert!(ok);
        assert_eq!(scroll_pdf, pdf);
        assert_eq!(
            at(&response, &["result", "diagnostics"]).as_u64(),
            Some(diagnostics)
        );

        let (ok, response, dvi) = abi_call(
            request("compileSourceDvi", Some("nonstopmode"), false),
            format_bytes.clone(),
        );
        assert!(ok);
        assert_eq!(dvi.get(..2), Some(&[247, 2][..]));
        assert_eq!(at(&response, &["result", "pageCount"]).as_u64(), Some(1));
        assert_eq!(
            at(&response, &["result", "diagnostics"]).as_u64(),
            Some(diagnostics)
        );

        let (ok, response, _) = abi_call(
            request("compileSourcePdf", Some("nonstopmode"), true),
            format_bytes.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("compile"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("Pass 1 reported TeX errors")
        );

        let (ok, response, _) = abi_call(
            request("compileSourcePdf", Some("batchmode"), false),
            format_bytes,
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("interaction must be nonstopmode or scrollmode")
        );
    }

    #[test]
    fn source_capture_interaction_recovers_initialization_errors() {
        const RECOVERED_INIT: &str =
            r"\catcode123=1 \catcode125=2 \errmessage{recovered initialization error}\dump";
        let request = |interaction: Option<&str>| {
            let mut request = fields([
                ("operation", string("makeSourceFormat").unwrap()),
                ("source", string(RECOVERED_INIT).unwrap()),
                ("path", string("init.tex").unwrap()),
                ("outputPath", string("kernel.ltf").unwrap()),
            ])
            .unwrap();
            if let Some(mode) = interaction {
                request
                    .insert("interaction".into(), string(mode).unwrap())
                    .unwrap();
            }
            Value::Object(request)
        };

        assert_eq!(
            source_pdf::latech_source_capture_interaction_abi_version(),
            1
        );
        let (ok, response, _) = abi_call(request(None), Vec::new());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("compile"));
        assert!(
            at(&response, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("TeX error: recovered initialization error")
        );

        let (ok, response, nonstop) = abi_call(request(Some("nonstopmode")), Vec::new());
        assert!(ok);
        assert!(!nonstop.is_empty());
        assert_eq!(at(&response, &["result", "diagnostics"]).as_u64(), Some(1));
        let recovered = at(&response, &["result", "sourceMap", "recoveredErrors"])
            .as_array()
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(
            recovered[0].get("path").and_then(Value::as_str),
            Some("init.tex")
        );
        assert!(
            recovered[0]
                .get("message")
                .and_then(Value::as_str)
                .unwrap()
                .contains("recovered initialization error")
        );

        let (ok, response, scroll) = abi_call(request(Some("scrollmode")), Vec::new());
        assert!(ok);
        assert!(!scroll.is_empty());
        assert_eq!(at(&response, &["result", "diagnostics"]).as_u64(), Some(1));

        let minimal = Value::Object(
            fields([
                ("operation", string("makeSourceFormat").unwrap()),
                ("source", string(MINIMAL_INIT).unwrap()),
                ("path", string("init.tex").unwrap()),
                ("outputPath", string("kernel.ltf").unwrap()),
            ])
            .unwrap(),
        );
        let (ok, response, _) = abi_call(minimal, Vec::new());
        assert!(ok);
        assert_eq!(at(&response, &["result", "diagnostics"]).as_u64(), Some(0));

        let (ok, response, _) = abi_call(request(Some("batchmode")), Vec::new());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("interaction must be nonstopmode or scrollmode")
        );
    }

    #[test]
    fn source_input_mode_asserts_saved_mode() {
        const SHIPOUT: &str = r"\shipout\vbox{\hrule width 20pt height 2pt}\end";
        assert_eq!(source_pdf::latech_source_input_mode_abi_version(), 1);
        let capture = |input_mode: Option<&str>| {
            let mut request = fields([
                ("operation", string("makeSourceFormat").unwrap()),
                ("source", string(MINIMAL_INIT).unwrap()),
                ("path", string("init.tex").unwrap()),
                ("outputPath", string("kernel.ltf").unwrap()),
            ])
            .unwrap();
            if let Some(mode) = input_mode {
                request
                    .insert("inputMode".into(), string(mode).unwrap())
                    .unwrap();
            }
            let (ok, response, bytes) = abi_call(Value::Object(request), Vec::new());
            assert!(ok);
            assert_eq!(
                at(&response, &["result", "inputMode"]).as_str(),
                Some(input_mode.unwrap_or("unicode"))
            );
            assert!(!bytes.is_empty());
            bytes
        };
        let unicode = capture(None);
        let classic = capture(Some("classic-bytes"));
        let compile_request = |operation: &str, format: &[u8], input_mode: Option<Value>| {
            let mut request = fields([
                ("operation", string(operation).unwrap()),
                ("path", string("main.tex").unwrap()),
                ("source", string(SHIPOUT).unwrap()),
                (
                    "format",
                    record([
                        ("path", string("kernel.ltf").unwrap()),
                        ("offset", 0u32.into()),
                        ("byteLength", (format.len() as u32).into()),
                    ])
                    .unwrap(),
                ),
            ])
            .unwrap();
            if let Some(mode) = input_mode {
                request.insert("inputMode".into(), mode).unwrap();
            }
            Value::Object(request)
        };

        let (ok, _, unicode_pdf) = abi_call(
            compile_request("compileSourcePdf", &unicode, None),
            unicode.clone(),
        );
        assert!(ok);
        assert_eq!(unicode_pdf.get(..5), Some(&b"%PDF-"[..]));
        let (ok, _, matched_pdf) = abi_call(
            compile_request(
                "compileSourcePdf",
                &unicode,
                Some(string("unicode").unwrap()),
            ),
            unicode.clone(),
        );
        assert!(ok);
        assert_eq!(matched_pdf, unicode_pdf);
        let (ok, response, _) = abi_call(
            compile_request(
                "compileSourcePdf",
                &unicode,
                Some(string("classic-bytes").unwrap()),
            ),
            unicode.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("inputMode conflicts with the native format's saved input mode")
        );

        let (ok, _, unicode_dvi) = abi_call(
            compile_request("compileSourceDvi", &unicode, None),
            unicode.clone(),
        );
        assert!(ok);
        assert_eq!(unicode_dvi.get(..2), Some(&[0xf7, 0x02][..]));
        let (ok, _, matched_dvi) = abi_call(
            compile_request(
                "compileSourceDvi",
                &unicode,
                Some(string("unicode").unwrap()),
            ),
            unicode.clone(),
        );
        assert!(ok);
        assert_eq!(matched_dvi, unicode_dvi);
        let (ok, response, _) = abi_call(
            compile_request(
                "compileSourceDvi",
                &unicode,
                Some(string("classic-bytes").unwrap()),
            ),
            unicode.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("inputMode conflicts with the native format's saved input mode")
        );

        let (ok, _, classic_pdf) = abi_call(
            compile_request("compileSourcePdf", &classic, None),
            classic.clone(),
        );
        assert!(ok);
        let (ok, _, classic_matched) = abi_call(
            compile_request(
                "compileSourcePdf",
                &classic,
                Some(string("classic-bytes").unwrap()),
            ),
            classic.clone(),
        );
        assert!(ok);
        assert_eq!(classic_matched, classic_pdf);
        let (ok, response, _) = abi_call(
            compile_request(
                "compileSourcePdf",
                &classic,
                Some(string("unicode").unwrap()),
            ),
            classic.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("inputMode conflicts with the native format's saved input mode")
        );
        let (ok, _, classic_dvi) = abi_call(
            compile_request("compileSourceDvi", &classic, None),
            classic.clone(),
        );
        assert!(ok);
        let (ok, _, classic_dvi_matched) = abi_call(
            compile_request(
                "compileSourceDvi",
                &classic,
                Some(string("classic-bytes").unwrap()),
            ),
            classic.clone(),
        );
        assert!(ok);
        assert_eq!(classic_dvi_matched, classic_dvi);
        let (ok, response, _) = abi_call(
            compile_request(
                "compileSourceDvi",
                &classic,
                Some(string("unicode").unwrap()),
            ),
            classic.clone(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("inputMode conflicts with the native format's saved input mode")
        );

        for invalid in [
            string("utf8").unwrap(),
            string("").unwrap(),
            Value::Bool(true),
            1u32.into(),
            Value::Null,
        ] {
            let (ok, response, _) = abi_call(
                compile_request("compileSourcePdf", &unicode, Some(invalid)),
                unicode.clone(),
            );
            assert!(!ok);
            assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
            assert_eq!(
                at(&response, &["error", "message"]).as_str(),
                Some("inputMode must be unicode or classic-bytes")
            );
        }
    }

    #[test]
    fn source_dvips_maps_select_virtual_resources() {
        const CMR10: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");
        const MAP: &str = "test CMR10 <fonts/type1/cmr10.pfb\n";
        const JOB: &str = r"\font\f=test \f\shipout\hbox{A}\end";
        const PFB_PATH: &str = "fonts/type1/cmr10.pfb";

        let (ok, _, format_bytes) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("makeSourceFormat").unwrap()),
                    ("source", string(MINIMAL_INIT).unwrap()),
                    ("path", string("init.tex").unwrap()),
                    ("outputPath", string("kernel.ltf").unwrap()),
                ])
                .unwrap(),
            ),
            Vec::new(),
        );
        assert!(ok);
        let (ok, loaded, _) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("loadSourceFormat").unwrap()),
                    (
                        "format",
                        record([
                            ("path", string("kernel.ltf").unwrap()),
                            ("offset", 0u32.into()),
                            ("byteLength", (format_bytes.len() as u32).into()),
                        ])
                        .unwrap(),
                    ),
                ])
                .unwrap(),
            ),
            format_bytes,
        );
        assert!(ok);
        let format_id = at(&loaded, &["result", "id"]).as_u64().unwrap();

        let mut tfm = Vec::new();
        for word in [14u16, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 0] {
            tfm.extend_from_slice(&word.to_be_bytes());
        }
        for word in [0u32, 10 << 20, 1 << 24, 0, 1 << 19, 0, 0, 0] {
            tfm.extend_from_slice(&word.to_be_bytes());
        }
        let mut upload = tfm.clone();
        let pfb_offset = upload.len();
        upload.extend_from_slice(CMR10);
        let range = |offset: usize, byte_len: usize| {
            record([
                ("offset", (offset as u32).into()),
                ("byteLength", (byte_len as u32).into()),
            ])
            .unwrap()
        };
        let binary_files = record([
            ("test.tfm", range(0, tfm.len())),
            (PFB_PATH, range(pfb_offset, CMR10.len())),
        ])
        .unwrap();
        let map_bytes_offset = upload.len();
        upload.extend_from_slice(MAP.as_bytes());
        let binary_map_files = record([
            ("test.tfm", range(0, tfm.len())),
            (PFB_PATH, range(pfb_offset, CMR10.len())),
            ("fonts/test.map", range(map_bytes_offset, MAP.len())),
        ])
        .unwrap();
        let map_files = record([("fonts/test.map", string(MAP).unwrap())]).unwrap();
        let request = |maps: Option<Value>,
                       files: &Value,
                       binary_files: &Value,
                       extra: Vec<(&str, Value)>| {
            let mut request = fields([
                ("operation", string("compileSourcePdf").unwrap()),
                ("format", format_id.into()),
                ("source", string(JOB).unwrap()),
                ("path", string("main.tex").unwrap()),
                ("files", files.clone()),
                ("binaryFiles", binary_files.clone()),
            ])
            .unwrap();
            if let Some(maps) = maps {
                request.insert("dvipsMaps".into(), maps).unwrap();
            }
            for (key, value) in extra {
                request.insert(key.into(), value).unwrap();
            }
            Value::Object(request)
        };
        let map_path = || Value::Array(vec![string("fonts/test.map").unwrap()]);

        assert_eq!(source_pdf::latech_source_dvips_maps_abi_version(), 1);
        let (ok, response, _) = abi_call(
            request(None, &map_files, &binary_files, Vec::new()),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("font"));
        assert!(
            at(&response, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("no explicit visual program binding")
        );

        let (ok, _, selected) = abi_call(
            request(Some(map_path()), &map_files, &binary_files, Vec::new()),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(ok);
        assert_eq!(selected.get(..5), Some(&b"%PDF-"[..]));
        let (ok, _, explicit) = abi_call(
            request(
                None,
                &record([("unused.txt", string("x").unwrap())]).unwrap(),
                &binary_files,
                vec![(
                    "fontMap",
                    record([("test", string(PFB_PATH).unwrap())]).unwrap(),
                )],
            ),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(ok);
        assert_eq!(selected, explicit);

        let (ok, _, canonical) = abi_call(
            request(
                Some(Value::Array(vec![
                    string("./fonts/../fonts/test.map").unwrap(),
                ])),
                &map_files,
                &binary_files,
                Vec::new(),
            ),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(ok);
        assert_eq!(selected, canonical);

        let (ok, _, binary_map) = abi_call(
            request(
                Some(map_path()),
                &Value::Object(Object::new()),
                &binary_map_files,
                Vec::new(),
            ),
            upload.clone(),
        );
        assert!(ok);
        assert_eq!(selected, binary_map);

        let (ok, response, _) = abi_call(
            request(
                Some(Value::Array(vec![string("../test.map").unwrap()])),
                &map_files,
                &binary_files,
                Vec::new(),
            ),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("files"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("input path escapes the virtual project root")
        );

        let too_many = Value::Array(vec![string("fonts/test.map").unwrap(); 17]);
        let (ok, response, _) = abi_call(
            request(Some(too_many), &map_files, &binary_files, Vec::new()),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("dvipsMaps must be an array of at most 16 paths")
        );
        let too_many_ok = Value::Array(vec![string("fonts/test.map").unwrap(); 16]);
        let (ok, _, sixteen) = abi_call(
            request(Some(too_many_ok), &map_files, &binary_files, Vec::new()),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(ok);
        assert_eq!(selected, sixteen);

        let wrong_type = request(
            Some(string("fonts/test.map").unwrap()),
            &map_files,
            &binary_files,
            Vec::new(),
        );
        let (ok, response, _) = abi_call(wrong_type, upload[..map_bytes_offset].to_vec());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("dvipsMaps must be an array of at most 16 paths")
        );
        let non_string = request(
            Some(Value::Array(vec![1u32.into()])),
            &map_files,
            &binary_files,
            Vec::new(),
        );
        let (ok, response, _) = abi_call(non_string, upload[..map_bytes_offset].to_vec());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("dvipsMaps must be a virtual path string")
        );

        let missing = record([("fonts/other.map", string(MAP).unwrap())]).unwrap();
        let missing_request = request(Some(map_path()), &missing, &binary_files, Vec::new());
        let (ok, response, _) = abi_call(missing_request, upload[..map_bytes_offset].to_vec());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("font"));
        assert!(
            at(&response, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("fonts/test.map")
        );

        let malformed =
            record([("fonts/test.map", string("test CMR10 <other.ttf\n").unwrap())]).unwrap();
        let malformed_request = request(Some(map_path()), &malformed, &binary_files, Vec::new());
        let (ok, response, _) = abi_call(malformed_request, upload[..map_bytes_offset].to_vec());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("font"));
        assert!(
            at(&response, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("only PFB fonts and literal encoding vectors are supported")
        );

        let dvi_with_option = fields([
            ("operation", string("compileSourceDvi").unwrap()),
            ("format", format_id.into()),
            ("source", string(JOB).unwrap()),
            ("path", string("main.tex").unwrap()),
            ("files", map_files),
            ("binaryFiles", binary_files),
            ("dvipsMaps", map_path()),
        ])
        .unwrap();
        let (ok, response, _) = abi_call(
            Value::Object(dvi_with_option),
            upload[..map_bytes_offset].to_vec(),
        );
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("Unsupported field \"dvipsMaps\"")
        );
    }

    #[test]
    fn source_resource_maps_validate_binding_names_and_limit() {
        const SHIPOUT: &str = r"\shipout\vbox{\hrule width 20pt height 2pt}\end";
        const DVIPS_SHIPOUT: &str = r"\pdfoutput=0 \shipout\vbox{\hrule width 20pt height 2pt}\end";
        const MINIMAL_PRO: &str = "/TeXDict 300 dict def TeXDict begin\n\
/@start { pop pop pop pop pop pop } def\n\
/bop { pop pop } def\n\
/eop { showpage } def\n\
/a { pop pop } def\n\
/v { pop pop pop pop } def\n\
/p {} def\n\
end\n";
        let (ok, _, format_bytes) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("makeSourceFormat").unwrap()),
                    ("source", string(MINIMAL_INIT).unwrap()),
                    ("path", string("init.tex").unwrap()),
                    ("outputPath", string("kernel.ltf").unwrap()),
                ])
                .unwrap(),
            ),
            Vec::new(),
        );
        assert!(ok);
        let (ok, loaded, _) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("loadSourceFormat").unwrap()),
                    (
                        "format",
                        record([
                            ("path", string("kernel.ltf").unwrap()),
                            ("offset", 0u32.into()),
                            ("byteLength", (format_bytes.len() as u32).into()),
                        ])
                        .unwrap(),
                    ),
                ])
                .unwrap(),
            ),
            format_bytes,
        );
        assert!(ok);
        let format_id = at(&loaded, &["result", "id"]).as_u64().unwrap();
        let bindings = |count: usize| {
            let mut map = Object::new();
            for index in 0..count {
                let _ = map
                    .insert(
                        format!("binding{index}"),
                        string("fonts/unused.pfb").unwrap(),
                    )
                    .unwrap();
            }
            Value::Object(map)
        };
        let request = |name: &str, value: Value| {
            let dvips = matches!(name, "psHeaders" | "eps");
            let mut request = fields([
                ("operation", string("compileSourcePdf").unwrap()),
                ("format", format_id.into()),
                (
                    "source",
                    string(if dvips { DVIPS_SHIPOUT } else { SHIPOUT }).unwrap(),
                ),
                ("path", string("main.tex").unwrap()),
            ])
            .unwrap();
            if dvips {
                request
                    .insert("backend".into(), string("dvips").unwrap())
                    .unwrap();
                request
                    .insert(
                        "files".into(),
                        record([("dvips/tex.pro", string(MINIMAL_PRO).unwrap())]).unwrap(),
                    )
                    .unwrap();
            }
            if name == "eps" {
                request
                    .insert(
                        "psHeaders".into(),
                        record([("tex.pro", string("dvips/tex.pro").unwrap())]).unwrap(),
                    )
                    .unwrap();
            }
            request.insert(name.into(), value).unwrap();
            Value::Object(request)
        };
        for name in ["fontMap", "encodings", "unicodeMap", "psHeaders", "eps"] {
            let accepted = if name == "psHeaders" {
                let mut map = Object::new();
                let _ = map
                    .insert("tex.pro".into(), string("dvips/tex.pro").unwrap())
                    .unwrap();
                for index in 0..255 {
                    let _ = map
                        .insert(
                            format!("binding{index}"),
                            string("fonts/unused.pfb").unwrap(),
                        )
                        .unwrap();
                }
                Value::Object(map)
            } else {
                bindings(256)
            };
            let (ok, response, pdf) = abi_call(request(name, accepted), Vec::new());
            assert!(
                ok,
                "{name} should accept 256 bindings: {}",
                String::from_utf8(
                    latech_json::serialize(&response, OutputLimit::default()).unwrap()
                )
                .unwrap()
            );
            assert_eq!(pdf.get(..5), Some(&b"%PDF-"[..]));
            let (ok, response, _) = abi_call(request(name, bindings(257)), Vec::new());
            assert!(!ok);
            assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
            let limit = format!("{name} exceeds the 256 binding limit");
            assert_eq!(
                at(&response, &["error", "message"]).as_str(),
                Some(limit.as_str())
            );
            let empty = record([("", string("fonts/unused.pfb").unwrap())]).unwrap();
            let (ok, response, _) = abi_call(request(name, empty), Vec::new());
            assert!(!ok);
            assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
            let nonempty = format!("{name} binding names must be nonempty");
            assert_eq!(
                at(&response, &["error", "message"]).as_str(),
                Some(nonempty.as_str())
            );
        }
    }

    #[test]
    fn source_managed_outputs_validate_limit() {
        const SHIPOUT: &str = r"\shipout\vbox{\hrule width 20pt height 2pt}\end";
        const WRITE_AUX: &str = r"\immediate\openout1=main.aux\immediate\write1{managed}\immediate\closeout1\shipout\vbox{\hrule width 20pt height 2pt}\end";
        let outputs = |count: usize| {
            Value::Array(
                (0..count)
                    .map(|index| string(&format!("out{index}.aux")).unwrap())
                    .collect(),
            )
        };
        let capture_request = |outputs: Option<Value>| {
            let mut request = fields([
                ("operation", string("makeSourceFormat").unwrap()),
                ("source", string(MINIMAL_INIT).unwrap()),
                ("path", string("init.tex").unwrap()),
                ("outputPath", string("kernel-check.ltf").unwrap()),
            ])
            .unwrap();
            if let Some(outputs) = outputs {
                request.insert("managedOutputs".into(), outputs).unwrap();
            }
            Value::Object(request)
        };
        let (ok, _response, bytes) = abi_call(capture_request(Some(outputs(256))), Vec::new());
        assert!(ok, "makeSourceFormat should accept 256 managed outputs");
        assert!(!bytes.is_empty());
        let (ok, response, _) = abi_call(capture_request(Some(outputs(257))), Vec::new());
        assert!(!ok);
        assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
        assert_eq!(
            at(&response, &["error", "message"]).as_str(),
            Some("managedOutputs must be an array of at most 256 paths")
        );
        let (ok, _, format_bytes) = abi_call(capture_request(None), Vec::new());
        assert!(ok);
        let (ok, loaded, _) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("loadSourceFormat").unwrap()),
                    (
                        "format",
                        record([
                            ("path", string("kernel.ltf").unwrap()),
                            ("offset", 0u32.into()),
                            ("byteLength", (format_bytes.len() as u32).into()),
                        ])
                        .unwrap(),
                    ),
                ])
                .unwrap(),
            ),
            format_bytes,
        );
        assert!(ok);
        let format_id = at(&loaded, &["result", "id"]).as_u64().unwrap();
        let request =
            |operation: &str, source: &str, outputs: Option<Value>, files: Option<Value>| {
                let mut request = fields([
                    ("operation", string(operation).unwrap()),
                    ("source", string(source).unwrap()),
                    ("path", string("main.tex").unwrap()),
                    ("format", format_id.into()),
                ])
                .unwrap();
                if let Some(outputs) = outputs {
                    request.insert("managedOutputs".into(), outputs).unwrap();
                }
                if let Some(files) = files {
                    request.insert("files".into(), files).unwrap();
                }
                Value::Object(request)
            };
        for (operation, prefix) in [
            ("compileSourcePdf", b"%PDF-".as_slice()),
            ("compileSourceDvi", &[0xf7, 0x02]),
        ] {
            let (ok, _response, bytes) = abi_call(
                request(operation, SHIPOUT, Some(outputs(256)), None),
                Vec::new(),
            );
            assert!(ok, "{operation} should accept 256 managed outputs");
            assert_eq!(bytes.get(..prefix.len()), Some(prefix));
            let (ok, response, _) = abi_call(
                request(operation, SHIPOUT, Some(outputs(257)), None),
                Vec::new(),
            );
            assert!(!ok);
            assert_eq!(at(&response, &["error", "code"]).as_str(), Some("options"));
            assert_eq!(
                at(&response, &["error", "message"]).as_str(),
                Some("managedOutputs must be an array of at most 256 paths")
            );
        }
        let old = record([("main.aux", string("old").unwrap())]).unwrap();
        let (ok, rejected, _) = abi_call(
            request("compileSourcePdf", WRITE_AUX, None, Some(old.clone())),
            Vec::new(),
        );
        assert!(!ok);
        assert!(
            at(&rejected, &["error", "message"])
                .as_str()
                .unwrap()
                .contains("Generated output \"main.aux\" refers to an input dependency")
        );
        let single = Value::Array(vec![string("main.aux").unwrap()]);
        let mut all = vec![string("main.aux").unwrap()];
        for index in 0..255 {
            all.push(string(&format!("extra{index}.aux")).unwrap());
        }
        let (ok, _, single_pdf) = abi_call(
            request(
                "compileSourcePdf",
                WRITE_AUX,
                Some(single),
                Some(old.clone()),
            ),
            Vec::new(),
        );
        assert!(ok);
        let (ok, _, all_pdf) = abi_call(
            request(
                "compileSourcePdf",
                WRITE_AUX,
                Some(Value::Array(all)),
                Some(old),
            ),
            Vec::new(),
        );
        assert!(ok);
        assert_eq!(all_pdf, single_pdf);
    }

    fn assert_same_charge(full: &Value, compact: &Value, response: &CompactResponse) {
        fn nodes(value: &Value) -> usize {
            1 + match value {
                Value::Array(values) => values.iter().map(nodes).sum::<usize>(),
                Value::Object(object) => object.iter().map(|(_, value)| 1 + nodes(value)).sum(),
                _ => 0,
            }
        }
        let bytes = |value| {
            latech_json::serialize(value, OutputLimit::default())
                .unwrap()
                .len()
        };
        assert!(bytes(compact) < bytes(full));
        assert_eq!(bytes(compact) + response.omitted_bytes, bytes(full));
        assert_eq!(nodes(compact) + response.omitted_nodes, nodes(full));
        for (value, mode) in [(full, None), (compact, Some(response))] {
            let at_limit = response_limit(bytes(full), mode);
            latech_json::serialize(value, at_limit).unwrap();
            let below = response_limit(bytes(full) - 1, mode);
            assert_eq!(
                latech_json::serialize(value, below).unwrap_err().kind,
                JsonErrorKind::OutputLimit
            );
        }
    }

    #[test]
    fn compact_analysis_charges_full_syntax_ranges_and_optional_tokens() {
        for source in [
            "",
            "\\begin{aé}😀\\label{a}\\cite{b}\\end{aé}\\ref{x}\r\n{",
            "\\begin{x}a b c\\end{x}\\begin{x}a b c\\end{x}",
            &"\\section{ABC} Text $x_i^2$ \\ref{a}% comment\n".repeat(24),
            &format!("%{}\n\\label{{x}}\\ref{{x}}}}", "a".repeat(9_997)),
        ] {
            for tokens in [false, true] {
                let full = analyze_request(source, tokens, LintPolicy::default(), None).unwrap();
                for abi in [
                    CompactAbi::Source,
                    CompactAbi::Analysis,
                    CompactAbi::AnalysisV2 { known_commands: 0 },
                    CompactAbi::AnalysisV2 { known_commands: 1 },
                    CompactAbi::AnalysisV2 {
                        known_commands: math_commands().count(),
                    },
                ] {
                    let mut response = CompactResponse {
                        abi,
                        ..Default::default()
                    };
                    let compact =
                        analyze_request(source, tokens, LintPolicy::default(), Some(&mut response))
                            .unwrap();
                    assert_same_charge(&full.0, &compact.0, &response);
                    let commands = |value: &Value| {
                        value
                            .get("result")
                            .unwrap()
                            .get("mathCommands")
                            .unwrap()
                            .as_array()
                            .unwrap()
                            .len()
                    };
                    if let CompactAbi::AnalysisV2 { known_commands } = response.abi {
                        let count = commands(&full.0);
                        assert_eq!(
                            commands(&compact.0),
                            if count == known_commands { 0 } else { count }
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn source_tuples_charge_expansion_origins_with_and_without_name_reuse() {
        let source = r"\documentclass{article}\begin{document}\def\sample{abc}\sample\sample\sample\end{document}";
        let options = fields([("path", string("é-\"main\".tex").unwrap())]).unwrap();
        let compile = |compact: Option<&mut CompactResponse>| {
            compile_request(source, &options, &[], compact, None)
                .ok()
                .unwrap()
                .0
        };
        let full = compile(None);
        for abi in [CompactAbi::Source, CompactAbi::Pdf, CompactAbi::PdfV2(None)] {
            let mut response = CompactResponse {
                abi,
                ..Default::default()
            };
            assert_same_charge(&full, &compile(Some(&mut response)), &response);
            assert!(response.shared > 0);
            let mut reused = CompactResponse {
                abi: response.abi,
                known_names: response.shared,
                ..Default::default()
            };
            assert_same_charge(&full, &compile(Some(&mut reused)), &reused);
            assert!(reused.omitted_bytes > response.omitted_bytes);
        }

        let map = SourceMap::default();
        let point = Origin {
            span: Span { start: 5, end: 9 },
            expansion: None,
        };
        let mut unlocated = CompactResponse::default();
        assert_same_charge(
            &origin_json(&map, point).unwrap(),
            &unlocated.origin(&map, point).unwrap(),
            &unlocated,
        );
    }

    #[test]
    fn compact_math_map_charges_full_bytes_and_nodes_with_and_without_suffix() {
        let bootstrap = latech_core::TexEngine::new("").into_source_map().names;
        for extra in [0, 1, 150] {
            let mut names = bootstrap.clone();
            for id in 0..extra {
                names.push(format!("é\"{id}"));
            }
            let mut math = CompactResponse {
                known_names: bootstrap.len(),
                ..Default::default()
            };
            math.abbreviate(&names);
            let name_bytes = |skip| {
                let array = array(names.iter().skip(skip).map(|name| string(name))).unwrap();
                latech_json::serialize(&array, OutputLimit::default())
                    .unwrap()
                    .len()
            };
            assert_eq!(math.omitted_count(), bootstrap.len());
            assert_eq!(
                name_bytes(math.omitted_count()) + math.omitted_bytes,
                name_bytes(0)
            );
            assert_eq!(names.len() - math.omitted_count(), extra);
        }
    }

    #[test]
    fn different_name_in_a_complete_or_partial_page_keeps_the_full_map() {
        let bootstrap = latech_core::TexEngine::new("").into_source_map().names;
        for changed in [0, bootstrap.len() - 1] {
            let mut names = ControlNames::default();
            for (id, name) in bootstrap.iter().enumerate() {
                names.push(if id == changed {
                    format!("{name}!")
                } else {
                    name.clone()
                });
            }
            let mut math = CompactResponse {
                known_names: bootstrap.len(),
                ..Default::default()
            };
            math.abbreviate(&names);
            assert_eq!(
                (math.shared, math.omitted_count(), math.omitted_bytes),
                (0, 0, 0)
            );
        }
    }
}
