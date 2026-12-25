//! Math and font requests. The full engine also handles PDF and source jobs.

use std::rc::Rc;

use latech_core::{
    CompileError, ControlNames, Font, FontOutlineFormat, JobClock, Lexer, MathOptions, MemoryFiles,
    Origin, OwnedFont, RasterMathOptions, RasterOptions, SourceMap, SourceRun, TokenKind,
    compile_with_provider, render_math, render_math_raster, render_math_raster_with_font,
    render_math_with_font,
};

use latech_json::Number;

use super::*;
use crate::lines::Lines;

/// Uploads, formats and fonts that outlive a request.
#[derive(Default)]
pub(super) struct Retained {
    pub(super) source_input: Option<source_pdf::SourceInput>,
    pub(super) source_format: Option<source_pdf::StoredFormat>,
    // Keep identifiers across reset so stale handles are never reused.
    pub(super) last_source_format_id: u32,
    font_input: Vec<u8>,
    font_ready: bool,
    fonts: Vec<StoredFont>,
    preamble: MacroPreamble,
    // The last issued identifier survives reset, so stale handles are never reused.
    last_font_id: u32,
}

impl Retained {
    pub(super) fn discard_uploads(&mut self) {
        self.source_input = None;
        self.font_input = Vec::new();
        self.font_ready = false;
    }

    /// Release everything except the last issued identifiers.
    pub(super) fn reset(&self) -> Self {
        latech_core::retain_compressed_streams(0);
        Self {
            last_font_id: self.last_font_id,
            last_source_format_id: self.last_source_format_id,
            ..Self::default()
        }
    }
}

/// Answer any request except a plain analyze.
pub(super) fn run(
    state: &mut State,
    object: &Object,
    operation: &str,
    upload: Option<source_pdf::SourceInput>,
    compact: Option<&mut CompactResponse>,
) -> u32 {
    if !cfg!(feature = "engine")
        && !matches!(operation, "renderMath" | "rasterizeMath" | "rasterizeGlyph")
    {
        save_output(
            state,
            failure(
                "operation",
                format!("The math module does not support operation {operation:?}"),
            )
            .into_value(),
        );
        return 0;
    }
    if cfg!(feature = "engine") && operation == "loadSourceFormat" {
        return source_pdf::load_format(state, object, upload);
    }
    if upload
        .as_ref()
        .is_some_and(|upload| upload.kind == source_pdf::UploadKind::LargeFormat)
    {
        save_output(
            state,
            failure(
                "protocol",
                "A large format upload requires loadSourceFormat",
            )
            .into_value(),
        );
        return 0;
    }
    let bytes = upload.as_ref().map(|upload| upload.bytes.as_slice());
    let mut compact = compact.filter(|c| match c.abi {
        CompactAbi::Analysis | CompactAbi::AnalysisV2 { .. } => false,
        CompactAbi::Pdf | CompactAbi::PdfV2(_) => operation == "compilePdf",
        CompactAbi::Math | CompactAbi::MathV2 => {
            matches!(operation, "renderMath" | "rasterizeMath")
        }
        CompactAbi::Source => operation == "compilePdf",
        CompactAbi::SourceJob => matches!(operation, "compileSourcePdf" | "compileSourceDvi"),
    });
    let binary_limit = if cfg!(feature = "engine") && operation == "makeSourceFormat" {
        source_pdf::MAX_FORMAT_INPUT
    } else {
        MAX_OUTPUT
    };
    let response = dispatch(object, operation, state, bytes, compact.as_deref_mut());
    respond(state, response, binary_limit, compact.as_deref())
}

/// Sends repeated places and texts of messages in successful source jobs once.
/// `messageTables` then holds them, and each list has flat rows of indices.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_source_job_v1() -> u32 {
    super::execute(Some(&mut CompactResponse {
        abi: CompactAbi::SourceJob,
        ..CompactResponse::default()
    }))
}

const MAX_MACROS: usize = 1_024;
pub(super) const MAX_FILES: usize = 1_024;
const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;
const MAX_FONTS: usize = 8;

struct StoredFont {
    id: u32,
    font: OwnedFont,
}

pub(super) fn integer(value: &Value) -> Option<i64> {
    value
        .as_number()
        .filter(|number| number.as_str() != "-0")
        .and_then(Number::as_i64)
}

fn float(value: f32) -> JsonResult<Value> {
    Number::from_f64(f64::from(value)).map(Value::Number)
}

/// Returns the number of initial source-map names shared by math results.
/// Pass zero for a full response. Passing the returned count back to this
/// instance omits that prefix on success. Zero means no prefix was omitted.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_math_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Math, known_names)
}

/// Like math_v1. A numeric svg or mathml field is the byte length of that
/// UTF-8 text at the end of the binary buffer, svg first. Large texts stay
/// JSON strings.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_math_v2(known_names: usize) -> usize {
    execute_compact(CompactAbi::MathV2, known_names)
}

const TEXT_DISPLAY: u32 = 1;
const TEXT_SVG: u32 = 2;
const TEXT_MATHML: u32 = 4;
const TEXT_FAILED: u32 = 0;
const TEXT_READY: u32 = 1;
const TEXT_UNSUPPORTED: u32 = 2;

/// Render TeX source from the input buffer without a JSON request. The first
/// `macro_bytes` are a JSON object of macros, or empty. `font` is a loaded
/// handle or zero. Flags are 1 for display mode, 2 for SVG and 4 for MathML.
///
/// Returns 1 with the SVG in the output buffer and the MathML in the binary
/// buffer, 0 with error JSON in the output buffer, or 2 when the caller must
/// repeat the request through the JSON interface.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_render_math_text(font: u32, flags: u32, macro_bytes: usize) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = &mut *state;
        state.output.clear();
        state.binary.clear();
        if !state.ready {
            save_output(
                state,
                failure("protocol", "Call latech_input_begin before render").into_value(),
            );
            return TEXT_FAILED;
        }
        state.ready = false;
        if state.engine.source_input.take().is_some() {
            return TEXT_UNSUPPORTED;
        }
        let cached = &mut state.engine.preamble;
        match render_text(
            &state.input,
            macro_bytes,
            font,
            flags,
            &state.engine.fonts,
            cached,
        ) {
            Ok(Some(MathText { svg, mathml })) => {
                state.output = svg;
                state.binary = mathml;
                TEXT_READY
            }
            Ok(None) => TEXT_UNSUPPORTED,
            Err(error) => {
                save_output(state, error.into_value());
                TEXT_FAILED
            }
        }
    })
}

/// The macros of the last text request and their definitions, since pages render
/// many expressions with the same ones.
#[derive(Default)]
struct MacroPreamble {
    request: String,
    definitions: String,
}

struct MathText {
    svg: Vec<u8>,
    mathml: Vec<u8>,
}

/// None asks for the JSON interface, which owns every limit and request error.
fn render_text(
    input: &[u8],
    macro_bytes: usize,
    font: u32,
    flags: u32,
    fonts: &[StoredFont],
    cached: &mut MacroPreamble,
) -> Result<Option<MathText>, BridgeError> {
    let Some((macros, source)) = input.split_at_checked(macro_bytes) else {
        return Ok(None);
    };
    let (Ok(macros), Ok(source)) = (std::str::from_utf8(macros), std::str::from_utf8(source))
    else {
        return Ok(None);
    };
    if !macros.is_empty() && cached.request != macros {
        let Ok(parsed) = parse_request(macros) else {
            return Ok(None);
        };
        let (definitions, _) = macro_preamble(Some(&parsed), false)?;
        *cached = MacroPreamble {
            request: macros.to_owned(),
            definitions,
        };
    }
    let preamble = if macros.is_empty() {
        ""
    } else {
        cached.definitions.as_str()
    };
    let input_offset = preamble.len();
    if input_offset + source.len() > MAX_INPUT {
        return Ok(None);
    }
    let joined;
    let source = if preamble.is_empty() {
        source
    } else {
        joined = [preamble, source].concat();
        &joined
    };
    let font = match font {
        0 => None,
        id => match fonts.iter().find(|font| font.id == id) {
            Some(stored) => Some(
                stored
                    .font
                    .font()
                    .map_err(|message| failure("font", message))?,
            ),
            None => return Ok(None),
        },
    };
    let options = MathOptions {
        display_mode: flags & TEXT_DISPLAY != 0,
    };
    let output = match font.as_ref() {
        Some(font) => render_math_with_font(source, options, font),
        None => render_math(source, options),
    }
    .map_err(|error| compile_error(source, error, input_offset))?;
    if !small_response(&output) {
        return Ok(None);
    }
    let text = |wanted: u32, text: String| {
        if flags & wanted != 0 {
            text.into_bytes()
        } else {
            Vec::new()
        }
    };
    Ok(Some(MathText {
        svg: text(TEXT_SVG, output.svg),
        mathml: text(TEXT_MATHML, output.mathml),
    }))
}

/// Whether the JSON response certainly fits its output limit. Escaping writes
/// at most six bytes for one, and an expansion record needs under 1 KiB while
/// the only source is the short main one.
fn small_response(output: &latech_core::MathOutput) -> bool {
    const TEXT: usize = 1024 * 1024;
    let map = &output.source_map;
    [output.width, output.height, output.depth]
        .iter()
        .all(|size| size.is_finite())
        && output.svg.len() + output.mathml.len() <= 2 * TEXT
        && map.sources.len() == 1
        && map.sources[0].path.len() <= 64
        && map.binary_sources.is_empty()
        && map.generated_files.is_empty()
        && map.warnings.is_empty()
        && map.recovered_errors.is_empty()
        && map.log_messages.is_empty()
        && map.expansions.len() <= 8 * 1024
        && map.names.len() <= 64 * 1024
        && new_name_bytes(&map.names) <= TEXT
}

fn new_name_bytes(names: &ControlNames) -> usize {
    let bootstrap = latech_core::bootstrap_names();
    let known = if names.starts_with(&bootstrap) {
        bootstrap.len()
    } else {
        0
    };
    names.iter().skip(known).map(String::len).sum()
}

/// Encodes successful analyze nodes, tokens and compilePdf expansion traces as
/// tuples. Returns the verified bootstrap name count for compilePdf. Pass that
/// count back on the same instance to omit the prefix. Errors stay in full.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_source_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Source, known_names)
}

/// Like source_v1 for compilePdf, with source tuples and flat expansion rows for origins in the
/// main source. The two origins carry expansion ID and span, followed by name.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_pdf_v1(known_names: usize) -> usize {
    execute_compact(CompactAbi::Pdf, known_names)
}

/// Like pdf_v1. A numeric expansion repeats the preceding main-source
/// expansion with the same call width and a new call start byte.
#[cfg(feature = "engine")]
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
    if super::execute(Some(&mut response)) == 1 {
        response.shared
    } else {
        0
    }
}

/// Optional binary-font extension to ABI 1. Existing JSON requests are unchanged.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_compile_pdf_font_abi_version() -> u32 {
    1
}

/// Upload binary compilePdf inputs outside the JSON request.
#[cfg(feature = "engine")]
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
        state.engine.source_input = None;
        state.output.clear();
        state.binary.clear();
        state.engine.font_input = Vec::new();
        state.engine.font_ready = false;
        let stored_bytes: usize = state
            .engine
            .fonts
            .iter()
            .map(|font| font.font.data().len())
            .sum();
        let error =
            if state.engine.fonts.len() >= MAX_FONTS || state.engine.last_font_id == u32::MAX {
                Some(failure("fontLimit", "Loaded font handle limit exceeded"))
            } else if length as usize > MAX_FONT_BYTES - stored_bytes {
                Some(failure(
                    "fontLimit",
                    "Loaded fonts exceed the 16 MiB byte limit",
                ))
            } else if state
                .engine
                .font_input
                .try_reserve_exact(length as usize)
                .is_err()
            {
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
        state.engine.font_input.resize(length as usize, 0);
        state.engine.font_ready = true;
        1
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_input_ptr() -> usize {
    STATE.with(|state| state.borrow().engine.font_input.as_ptr() as usize)
}

/// Scalar alternative to writing the initialized font upload buffer directly.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_font_input_byte(index: u32, byte: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if !state.engine.font_ready || byte > 255 {
            return 0;
        }
        let Some(target) = state.engine.font_input.get_mut(index as usize) else {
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
        if !state.engine.font_ready {
            save_output(
                &mut state,
                failure("protocol", "Call latech_font_begin before font commit").into_value(),
            );
            return 0;
        }
        state.engine.font_ready = false;
        let bytes = std::mem::take(&mut state.engine.font_input);
        let response: Result<(u32, OwnedFont, Value), BridgeError> = (|| {
            let owned = OwnedFont::parse(bytes).map_err(|message| failure("font", message))?;
            let font = owned.font().map_err(|message| failure("font", message))?;
            let id = state.engine.last_font_id + 1;
            let response = record([
                ("ok", Value::Bool(true)),
                (
                    "result",
                    record([
                        ("id", id.into()),
                        ("byteLength", font.data().len().into()),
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
            state
                .engine
                .fonts
                .try_reserve(1)
                .map_err(|_| allocation_error())?;
            drop(font);
            Ok((id, owned, response))
        })();
        match response {
            Ok((id, font, response)) => {
                // Publish only after successful JSON serialization. An allocation
                // or output failure must not retain an unreachable font handle.
                if save_output(&mut state, Ok(response)) {
                    state.engine.fonts.push(StoredFont { id, font });
                    state.engine.last_font_id = id;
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
        if let Some(index) = state.engine.fonts.iter().position(|font| font.id == id) {
            state.engine.fonts.swap_remove(index);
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
    stored
        .font
        .font()
        .map(Some)
        .map_err(|message| failure("font", message))
}

fn dispatch(
    object: &Object,
    operation: &str,
    state: &State,
    source_input: Option<&[u8]>,
    compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    if cfg!(feature = "engine") && operation == "makeSourceFormat" {
        if state.engine.source_format.is_some() {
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
    if cfg!(feature = "engine")
        && let Some(target) = target
    {
        let bytes = source_input.ok_or_else(|| {
            failure(
                "protocol",
                "Call latech_source_input_begin before compiling a source job",
            )
        })?;
        return source_pdf::compile(
            object,
            bytes,
            state.engine.source_format.as_ref(),
            target,
            compact,
        );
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
    let fonts = &state.engine.fonts;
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
        }
        "rasterizeMath" => {
            known_fields(object, &["operation", "source", "options"])?;
            raster_request(source, object.get("options"), fonts, compact)
        }
        "compilePdf" if cfg!(feature = "engine") => {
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
        _ => Err(failure(
            "operation",
            format!("Unsupported operation {operation:?}"),
        )),
    }
}

fn location_json(map: &SourceMap, span: Span) -> JsonResult<Object> {
    let mut value = fields([("span", span_json(span)?)])?;
    if let Some((file, local)) = map.locate(span) {
        value.insert("path".into(), string(&file.path)?)?;
        value.insert("localSpan".into(), span_json(local)?)?;
    }
    Ok(value)
}

pub(super) fn origin_json(map: &SourceMap, origin: Origin) -> JsonResult<Value> {
    let mut value = location_json(map, origin.span)?;
    value.insert("expansion".into(), origin.expansion.into())?;
    Ok(Value::Object(value))
}

/// Line starts of format sources, by their start address. These never change.
pub(super) type FormatLines = std::cell::RefCell<std::collections::BTreeMap<usize, Rc<Vec<u32>>>>;

// Within one response, file offsets distinguish separate reads of the same
// path. Reuse the UTF-16 index for warnings, log messages and error notes.
#[derive(Default)]
pub(super) struct RangeIndexes<'a> {
    files: std::collections::BTreeMap<usize, Lines<'a>>,
    retained: usize,
    format: Option<&'a FormatLines>,
}

impl<'a> RangeIndexes<'a> {
    pub fn with_format(format: Option<&'a FormatLines>) -> Self {
        Self {
            format,
            ..Self::default()
        }
    }

    /// The UTF-16 range of a span with a location. It is `Some(None)` if the
    /// text cannot give the positions.
    pub fn range(&mut self, map: &'a SourceMap, span: Span) -> Option<Option<[(u32, u32); 2]>> {
        const MAX_RETAINED: usize = 4 * 1024 * 1024;

        let (file, local) = map.locate_display(span)?;
        let key = file.span.start;
        if let Some(index) = self.files.get_mut(&key) {
            return Some(index.range(local));
        }
        let format = self
            .format
            .filter(|_| map.main_source().is_some_and(|main| key < main.span.start));
        let saved = format.and_then(|lines| lines.borrow().get(&key).cloned());
        let mut index = match &saved {
            Some(starts) => Lines::with_starts(&file.text, Rc::clone(starts)),
            None => Lines::new(&file.text),
        };
        let range = index.range(local);
        let bytes = index.storage_bytes();
        if bytes <= MAX_RETAINED - self.retained {
            self.retained += bytes;
            if let (Some(lines), None) = (format, saved) {
                let mut lines = lines.borrow_mut();
                let total: usize = lines.values().map(|starts| starts.capacity() * 4).sum();
                if total + bytes <= MAX_RETAINED {
                    lines.insert(key, Rc::clone(index.starts()));
                }
            }
            self.files.insert(key, index);
        }
        Some(range)
    }

    fn location(&mut self, map: &'a SourceMap, span: Span) -> JsonResult<Object> {
        let mut value = location_json(map, span)?;
        if let Some(range) = self.range(map, span) {
            value.insert("range".into(), range_json(range)?)?;
        }
        Ok(value)
    }
}

pub(super) fn map_json_with_expansions(
    map: &SourceMap,
    include_expansions: bool,
) -> JsonResult<Object> {
    map_json_with_indexes(map, include_expansions, &mut RangeIndexes::default(), None)
}

pub(super) fn map_json_with_indexes<'a>(
    map: &'a SourceMap,
    include_expansions: bool,
    indexes: &mut RangeIndexes<'a>,
    mut compact: Option<&mut CompactResponse>,
) -> JsonResult<Object> {
    let mut packed = None;
    if let Some(response) = compact.take_if(|c| matches!(c.abi, CompactAbi::SourceJob)) {
        packed = messages::pack(map, indexes, response)?;
    }
    let packed_tables = packed
        .as_mut()
        .map(|packed| std::mem::take(&mut packed.tables));
    let [packed_warnings, packed_errors, packed_log] = match packed {
        Some(packed) => [
            Some(packed.warnings),
            Some(packed.recovered_errors),
            Some(packed.log_messages),
        ],
        None => [None, None, None],
    };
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
    let mut value = fields([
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
            match packed_warnings {
                Some(rows) => rows,
                None => array(
                    map.warnings
                        .iter()
                        .map(|warning| execution_message_json(map, warning, indexes)),
                )?,
            },
        ),
        (
            "recoveredErrors",
            match packed_errors {
                Some(rows) => rows,
                None => array(
                    map.recovered_errors
                        .iter()
                        .map(|error| execution_message_json(map, &error.diagnostic, indexes)),
                )?,
            },
        ),
        (
            "logMessages",
            match packed_log {
                Some(rows) => rows,
                None => array(
                    map.log_messages
                        .iter()
                        .map(|message| execution_message_json(map, &message.diagnostic, indexes)),
                )?,
            },
        ),
    ])?;
    if let Some(tables) = packed_tables {
        value.insert("messageTables".into(), tables)?;
    }
    Ok(value)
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

fn range_json(range: Option<[(u32, u32); 2]>) -> JsonResult<Value> {
    let Some(points) = range else {
        return Ok(Value::Null);
    };
    let [start, end] =
        points.map(|(line, unit)| record([("line", line.into()), ("character", unit.into())]));
    record([("start", start?), ("end", end?)])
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
                    ("range", range_json(lines.range(error.span))?),
                    ("inputOffset", input_offset.into()),
                    (
                        "notes",
                        array(error.notes.iter().map(|note| {
                            record([
                                ("span", span_json(note.span)?),
                                ("range", range_json(lines.range(note.span))?),
                                ("message", string(&note.message)?),
                            ])
                        }))?,
                    ),
                ])?,
            ),
        ])
    })())
}

/// Returns the definitions as TeX source and, with `described`, their ranges.
fn macro_preamble(
    macros: Option<&Value>,
    described: bool,
) -> Result<(String, Vec<Value>), BridgeError> {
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
        if described {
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
        }
        if preamble.len() > MAX_INPUT {
            return Err(failure(
                "inputLimit",
                "Macro preamble exceeds the 1 MiB source limit",
            ));
        }
    }
    Ok((preamble, definitions))
}

struct BootstrapNames {
    names: ControlNames,
    json_bytes: usize,
}

impl BootstrapNames {
    fn new() -> Option<Self> {
        let names = latech_core::bootstrap_names();
        let (_, json_bytes) = string_array_charge(names.iter().map(String::as_str)).ok()?;
        Some(Self { names, json_bytes })
    }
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

fn text_value(text: String, binary: &mut Vec<u8>, compact: Option<&mut CompactResponse>) -> Value {
    match compact {
        Some(compact) => compact.detach(text, binary),
        None => Value::String(text),
    }
}

fn render_request(
    source: &str,
    options: Option<&Value>,
    fonts: &[StoredFont],
    mut compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    let empty = Object::new();
    let options = match options {
        None => &empty,
        Some(value) => value
            .as_object()
            .ok_or_else(|| failure("options", "options must be an object"))?,
    };
    known_fields(options, &["displayMode", "macros", "font"])?;
    let display_mode = bool_field(options, "displayMode", false)?;
    let (mut effective_source, definitions) = macro_preamble(options.get("macros"), true)?;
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
    let source_map = math_map_json(
        output.source_map,
        input_offset,
        definitions,
        compact.as_deref_mut(),
    )?;
    let mut binary = Vec::new();
    let svg = text_value(output.svg, &mut binary, compact.as_deref_mut());
    let mathml = text_value(output.mathml, &mut binary, compact);
    let value = record([
        ("ok", Value::Bool(true)),
        (
            "result",
            record([
                ("svg", svg),
                ("mathml", mathml),
                ("width", float(output.width)?),
                ("height", float(output.height)?),
                ("depth", float(output.depth)?),
                ("sourceMap", Value::Object(source_map)),
            ])?,
        ),
    ])?;
    Ok((value, binary))
}

fn raster_request(
    source: &str,
    options: Option<&Value>,
    fonts: &[StoredFont],
    mut compact: Option<&mut CompactResponse>,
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
    let (mut effective_source, definitions) = macro_preamble(options.get("macros"), true)?;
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
    let source_map = math_map_json(
        output.source_map,
        input_offset,
        definitions,
        compact.as_deref_mut(),
    )?;
    let mut binary = output.rgba;
    let mathml = text_value(output.mathml, &mut binary, compact);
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
                    ("mathml", mathml),
                    ("sourceMap", Value::Object(source_map)),
                ])?,
            ),
        ])?,
        binary,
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

pub(super) fn project_error_with_expansions(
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

pub(super) fn job_clock(options: &Object) -> Result<Option<JobClock>, BridgeError> {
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

#[cfg(all(test, feature = "engine"))]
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
        abi_call_with(request, upload, None)
    }

    fn abi_call_with(
        request: Value,
        upload: Vec<u8>,
        compact: Option<&mut CompactResponse>,
    ) -> (bool, Value, Vec<u8>) {
        let json =
            String::from_utf8(latech_json::serialize(&request, OutputLimit::default()).unwrap())
                .unwrap();
        assert!(json.len() <= MAX_INPUT);
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.input = json.into_bytes();
            state.ready = true;
            state.engine.source_input = Some(source_pdf::SourceInput {
                kind: source_pdf::UploadKind::Job,
                bytes: upload,
            });
            state.output.clear();
            state.binary.clear();
        });
        let ok = execute(compact) == 1;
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
    fn packed_job_messages_charge_the_full_response() {
        let nodes = |value: &Value| {
            fn count(value: &Value) -> usize {
                1 + match value {
                    Value::Array(values) => values.iter().map(count).sum(),
                    Value::Object(object) => object.iter().map(|(_, v)| 1 + count(v)).sum(),
                    _ => 0,
                }
            }
            count(value)
        };
        let record = |members| Value::Object(fields::<3>(members).unwrap());
        let init = r"\catcode123=1 \catcode125=2 \catcode35=6 \dump";
        let (ok, _, format_bytes) = abi_call(
            Value::Object(
                fields([
                    ("operation", string("makeSourceFormat").unwrap()),
                    ("source", string(init).unwrap()),
                ])
                .unwrap(),
            ),
            Vec::new(),
        );
        assert!(ok);
        let deep = r#"\def\one#1{\message{Warning: "é😀" #1}\immediate\write-1{log #1}}\def\two{\one{x}\one{y}}"#;
        for (source, packs) in [
            ("\\shipout\\vbox{\\hrule}\\end".to_owned(), false),
            (
                format!("{deep}\né😀\\two \\two\r\n\\two\\shipout\\vbox{{\\hrule}}\\end"),
                true,
            ),
        ] {
            let request = Value::Object(
                fields([
                    ("operation", string("compileSourcePdf").unwrap()),
                    ("source", string(&source).unwrap()),
                    (
                        "format",
                        record([
                            ("path", string("kernel.ltf").unwrap()),
                            ("offset", 0u32.into()),
                            ("byteLength", (format_bytes.len() as u32).into()),
                        ]),
                    ),
                ])
                .unwrap(),
            );
            let (ok, full, pdf) = abi_call(request.clone(), format_bytes.clone());
            assert!(ok, "{full:?}");
            let mut compact = CompactResponse {
                abi: CompactAbi::SourceJob,
                ..CompactResponse::default()
            };
            let (ok, packed, packed_pdf) =
                abi_call_with(request, format_bytes.clone(), Some(&mut compact));
            assert!(ok);
            assert!(pdf == packed_pdf);
            let tables = at(&packed, &["result", "sourceMap"]).get("messageTables");
            assert_eq!(tables.is_some(), packs);
            assert_eq!(compact.omitted_bytes != 0, packs);
            let bytes = |value: &Value| {
                latech_json::serialize(value, OutputLimit::default())
                    .unwrap()
                    .len()
            };
            assert_eq!(bytes(&packed) + compact.omitted_bytes, bytes(&full));
            assert_eq!(nodes(&packed) + compact.omitted_nodes, nodes(&full));
        }
    }

    #[test]
    fn edited_documents_continue_after_their_preamble() {
        const DEFS: &str = concat!(
            "\\def\\begin#1{\\def\\env{#1}}\\def\\page#1{\\message{page #1}",
            "\\shipout\\vbox{\\hrule width #1pt height 2pt}}\n",
            "\\def\\broken{\\undefinedcommand}\\newlinechar=10 \\count1=3 ",
        );
        const PREAMBLE: &str = "% notes\n\\input defs \\count2=7\n\\immediate\\openout3=main.toc\n";
        let (ok, _, format_bytes) = abi_call(
            record([
                ("operation", string("makeSourceFormat").unwrap()),
                (
                    "source",
                    string(r"\catcode123=1 \catcode125=2 \catcode35=6 \dump").unwrap(),
                ),
            ])
            .unwrap(),
            Vec::new(),
        );
        assert!(ok);
        let length = format_bytes.len() as u32;
        let format = record([
            ("path", string("kernel.ltf").unwrap()),
            ("offset", 0u32.into()),
            ("byteLength", length.into()),
        ]);
        let (ok, loaded, _) = abi_call(
            record([
                ("operation", string("loadSourceFormat").unwrap()),
                ("format", format.unwrap()),
            ])
            .unwrap(),
            format_bytes,
        );
        assert!(ok);
        let id = at(&loaded, &["result", "id"]).as_u64().unwrap();
        let job = |source: &str, defs: &str, chapter: &str, more: &[(&str, Value)]| {
            let mut request = fields([
                ("operation", string("compileSourcePdf").unwrap()),
                ("source", string(source).unwrap()),
                ("format", id.into()),
                (
                    "files",
                    record([
                        ("defs.tex", string(defs).unwrap()),
                        ("chapter.tex", string(chapter).unwrap()),
                    ])
                    .unwrap(),
                ),
            ])
            .unwrap();
            for (name, value) in more {
                request.insert((*name).into(), value.clone()).unwrap();
            }
            let (ok, response, binary) = abi_call(Value::Object(request), Vec::new());
            let response = latech_json::serialize(&response, OutputLimit::default()).unwrap();
            (ok, String::from_utf8(response).unwrap(), binary)
        };
        let forget = || {
            STATE.with(|state| {
                let state = state.borrow();
                state
                    .engine
                    .source_format
                    .as_ref()
                    .unwrap()
                    .forget_preamble();
            });
        };
        let resumed = || source_pdf::warm::RESUMED.take().len();
        let document = |body: &str| format!("{PREAMBLE}\\begin{{document}}\n{body}");
        let first = document("\\page{20}\\input chapter \\end\n");
        let chapter = "\\page{\\number\\count2}";
        let long = format!("\\page{{30}}%{}\n\\input chapter \\end", "x".repeat(50_000));
        let huge = format!(
            "\\page{{30}}%{}\n\\input chapter \\end",
            "x".repeat(200_000)
        );
        let rerun = ("rerun", Value::Bool(true));
        let writes = concat!(
            "\\immediate\\write3{line}\\immediate\\closeout3 \\input chapter ",
            "\\immediate\\openout4=other.aux \\immediate\\write4{again}\\immediate\\closeout4 \\end",
        );
        let new_defs = DEFS.replace("2pt", "3pt");
        type Case<'a> = (String, &'a str, &'a str, Vec<(&'a str, Value)>, usize);
        let cases: Vec<Case<'_>> = vec![
            (first.clone(), DEFS, chapter, vec![], 1),
            (document("\\end"), DEFS, chapter, vec![], 1),
            (document("\\page{1}\\end"), DEFS, chapter, vec![], 1),
            (
                document("\\page{25}\\page{26}\\input chapter \\end"),
                DEFS,
                chapter,
                vec![],
                1,
            ),
            (document(&long), DEFS, chapter, vec![], 1),
            (document(&huge), DEFS, chapter, vec![], 0),
            (document("\u{e9}\\end"), DEFS, chapter, vec![], 1),
            // Errors in the document, in a chapter and inside a preamble macro.
            (
                document("\\page{1}\n\n\\broken\\end"),
                DEFS,
                chapter,
                vec![],
                1,
            ),
            (
                document("\\input chapter"),
                DEFS,
                "\\page{4}\n \\broken",
                vec![],
                1,
            ),
            (document("\\page{4}\\undefined"), DEFS, chapter, vec![], 1),
            // Only the preamble's own requests matter.
            (first.clone(), DEFS, "\\page{9}\\page{8}", vec![], 1),
            (first.clone(), &new_defs, chapter, vec![], 0),
            (
                first.replace("count2=7", "count2=8"),
                DEFS,
                chapter,
                vec![],
                0,
            ),
            (first.replace("% notes", "% note"), DEFS, chapter, vec![], 0),
            (
                // The preamble ends before this line is read.
                first.replace("{document}\n", "{document}\\page{3}\n"),
                DEFS,
                chapter,
                vec![],
                1,
            ),
            (
                first.replace("\\begin{document}", "\\page{3}"),
                DEFS,
                chapter,
                vec![],
                1,
            ),
            (
                first.clone(),
                DEFS,
                chapter,
                vec![("path", string("other.tex").unwrap())],
                0,
            ),
            (
                first.clone(),
                DEFS,
                chapter,
                vec![("maxTokens", 100_000u32.into())],
                0,
            ),
            (
                first.clone(),
                DEFS,
                chapter,
                vec![("interaction", string("nonstopmode").unwrap())],
                0,
            ),
            (document(writes), DEFS, chapter, vec![], 1),
            (document(writes), DEFS, chapter, vec![rerun], 2),
        ];
        let mut fresh = Vec::new();
        for (source, defs, chapter, options, continues) in &cases {
            forget();
            resumed();
            let cold = job(source, defs, chapter, options);
            let cold_resumes = continues.saturating_sub(1);
            assert_eq!(resumed(), cold_resumes, "{source:.200}");
            forget();
            assert!(job(&first, DEFS, "\\page{1}", &[]).0);
            resumed();
            let warm = job(source, defs, chapter, options);
            assert_eq!(resumed(), *continues, "{source:.200}");
            assert!(
                warm == cold,
                "{source:.200}\n{:.3000}\n{:.3000}",
                warm.1,
                cold.1
            );
            fresh.push(cold);
        }
        let clock = |minute: u32| {
            [(
                "clock",
                record([
                    ("year", 2026u32.into()),
                    ("month", 12u32.into()),
                    ("day", 25u32.into()),
                    ("time", minute.into()),
                ])
                .unwrap(),
            )]
        };
        let timed = document(r"\page{\number\time}\message{\pdfcreationdate}\end");
        let observed = format!(r"\edef\old{{\the\time}}{timed}");
        for (source, hits) in [(&timed, 1), (&observed, 0)] {
            forget();
            let cold = job(source, DEFS, chapter, &clock(42));
            assert!(cold.0, "{}", cold.1);
            forget();
            assert!(job(source, DEFS, chapter, &clock(41)).0);
            resumed();
            let warm = job(source, DEFS, chapter, &clock(42));
            assert_eq!(resumed(), hits);
            assert_eq!(warm, cold);
        }

        // Edits in any order end where a fresh job does, also after errors.
        forget();
        for ((source, defs, chapter, options, _), cold) in cases.iter().zip(&fresh).rev() {
            assert!(
                job(source, defs, chapter, options) == *cold,
                "{source:.200}"
            );
        }

        // Edit paragraphs at random. A job may continue in the document.
        const PARAGRAPHS: [&str; 16] = [
            "\\page{#}",
            "\\advance\\count1 by # \\page{\\number\\count1}",
            "\\input chapter ",
            "\\immediate\\write3{line # \\number\\count1}",
            "\\write3{shipped # \\number\\count1}\\page{#}",
            "\\setbox1\\vbox{\\hrule height #pt}",
            "\\shipout\\copy1",
            "\\def\\word{word #}",
            "\\message{\\word}",
            "{\\count1=# \\def\\word{local}\n\n\\page{\\number\\count1}\n\n}\\message{\\word}",
            "\\hrule height #pt\n\n\\vfill\\penalty-10000",
            "\\ifnum\\count1>#\n\n\\message{more}\n\n\\else\\message{less}\\fi",
            "\\setbox1\\vbox{\\hrule height 1pt\n\n\\vskip #pt}",
            "\\catcode`\\!=13 \\def!{\\message{bang #}}",
            "\\catcode`\\!=12 \\message{!}% comment #",
            "\\openin5=other.aux \\ifeof5 \\else\\read5 to\\word \\fi\\closein5 \\immediate\\openout4=other.aux \\immediate\\write4{#}\\immediate\\closeout4 ",
        ];
        const OPENING: &str = concat!(
            "\\begin{document}\n\\openin5=main.toc \\def\\word{none}",
            "\\ifeof5 \\else\\read5 to\\word \\fi\\closein5 \\message{\\word}\\page{1}",
        );
        let mut seed = 7u32;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below
        };
        let mut paragraphs: Vec<String> = (0..24)
            .map(|at| PARAGRAPHS[at % PARAGRAPHS.len()].replace('#', &format!("{}", at + 3)))
            .collect();
        let mut chapter = 5;
        let mut count = 7;
        let mut at = 0;
        let edits: Vec<_> = (0..160)
            .map(|step| {
                // Stay in one paragraph for a while, as an author does.
                if step % 4 == 0 {
                    at = random(paragraphs.len());
                }
                // An error lasts for one job.
                for paragraph in &mut paragraphs {
                    *paragraph = paragraph.replace(" \\broken", "");
                }
                match random(12) {
                    0 => paragraphs.insert(at, "\\page{6}".into()),
                    1 if paragraphs.len() > 12 => {
                        paragraphs.remove(at);
                        at = at.min(paragraphs.len() - 1);
                    }
                    2 => chapter += 1,
                    6 => count += 1,
                    3 => paragraphs[at].push_str(" \\broken"),
                    4 | 5 => {}
                    _ => {
                        paragraphs[at] = PARAGRAPHS[random(PARAGRAPHS.len())]
                            .replace('#', &format!("{}", random(40) + 1));
                    }
                }
                let blank = if step % 3 == 0 { "\n \n" } else { "\n\n" };
                let source = format!(
                    "{}{OPENING}\n\n{}\n\n\\immediate\\closeout3 \\end\n",
                    PREAMBLE.replace("=7", &format!("={count}")),
                    paragraphs.join(blank).replace("\n \n", "\r\n\r\n"),
                );
                (source, format!("\\page{{{chapter}}}"))
            })
            .collect();
        let empty = [];
        let rerun = [("rerun", Value::Bool(true))];
        for (options, begins) in [(&empty[..], true), (&rerun[..], true), (&rerun, false)] {
            // A job without the usual begin also has places to continue.
            let edits: Vec<_> = edits
                .iter()
                .map(|(source, chapter)| {
                    let begin = if begins {
                        "\\begin{document}"
                    } else {
                        "\\def\\env{none}"
                    };
                    (source.replace("\\begin{document}", begin), chapter)
                })
                .collect();
            let cold = edits.iter().map(|(source, chapter)| {
                forget();
                job(source, DEFS, chapter, options)
            });
            let cold: Vec<_> = cold.collect();
            forget();
            resumed();
            let mut in_body = 0;
            for ((source, chapter), cold) in edits.iter().zip(&cold) {
                let warm = job(source, DEFS, chapter, options);
                assert!(
                    warm == *cold,
                    "{source}\n{:.3000}\n{:.3000}",
                    warm.1,
                    cold.1
                );
                let body = PREAMBLE.len() + OPENING.len();
                in_body += source_pdf::warm::RESUMED
                    .take()
                    .into_iter()
                    .filter(|offset| *offset > body)
                    .count();
            }
            let successful = cold.iter().filter(|job| job.0).count();
            assert!(in_body > 60, "{in_body}");
            assert!(successful > 40, "{successful} {:.900}", cold[0].1);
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
    fn math_call(input: &str, call: impl Fn() -> usize) -> (usize, Vec<u8>, Vec<u8>) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.input = input.as_bytes().to_vec();
            state.ready = true;
        });
        let status = call();
        STATE.with(|state| {
            let state = state.borrow();
            (status, state.output.clone(), state.binary.clone())
        })
    }

    fn json_text(value: &Value) -> String {
        String::from_utf8(latech_json::serialize(value, OutputLimit::default()).unwrap()).unwrap()
    }

    #[test]
    fn math_text_and_detached_math_match_the_json_response() {
        let macros = r#"{"\\R":"\\mathbb{R}","\\half":"\\frac{1}{2}#1"}"#;
        for (macros, source) in [
            ("", r"\frac{\alpha_1}{x^2}+\text{café}"),
            (macros, r"\half{x}\in\R"),
            (macros, r"\half{x}+\missing"),
            ("", r"\frac{1"),
            (r#"{"half":"x"}"#, "x"),
        ] {
            let mut request = format!(
                r#"{{"operation":"renderMath","source":{}"#,
                json_text(&string(source).unwrap())
            );
            request += r#","options":{"displayMode":true"#;
            if !macros.is_empty() {
                request += &format!(r#","macros":{macros}"#);
            }
            request += "}}";
            let (full, json, _) = math_call(&request, || latech_execute() as usize);
            let flags = TEXT_DISPLAY | TEXT_SVG | TEXT_MATHML;
            let (status, output, binary) = math_call(&format!("{macros}{source}"), || {
                latech_render_math_text(0, flags, macros.len()) as usize
            });
            assert_eq!(status, full, "{source}");
            let (_, detached, texts) = math_call(&request, || latech_execute_math_v2(0));
            if full == 0 {
                assert_eq!(output, json);
                assert_eq!(detached, json);
                continue;
            }
            let svg = String::from_utf8(output).unwrap();
            let mathml = String::from_utf8(binary).unwrap();
            assert_eq!(texts, format!("{svg}{mathml}").as_bytes());
            let mut restored = String::from_utf8(detached).unwrap();
            for (name, text) in [("svg", &svg), ("mathml", &mathml)] {
                let quoted = json_text(&string(text).unwrap());
                restored = restored.replace(
                    &format!(r#""{name}":{}"#, text.len()),
                    &format!(r#""{name}":{quoted}"#),
                );
            }
            assert_eq!(restored.as_bytes(), json);
        }
    }

    #[test]
    fn math_text_leaves_unusual_requests_to_json() {
        for (macro_bytes, font) in [(9, 0), (1, 0), (0, 7)] {
            let (status, ..) = math_call("x", || {
                latech_render_math_text(font, TEXT_SVG, macro_bytes) as usize
            });
            assert_eq!(status, TEXT_UNSUPPORTED as usize);
        }
    }

    #[test]
    fn detached_text_keeps_the_json_output_limit() {
        let text = "\"\\\n\u{8}\u{c}\r\t\u{1}\u{1f}\u{7f}é/".repeat(1000);
        let quoted = json_text(&string(&text).unwrap()).len();
        assert_eq!(json_escape_bytes(text.as_bytes()) + text.len() + 2, quoted);
        let envelope = r#"{"ok":true,"text":}"#.len();
        for (extra, fits) in [(0, true), (1, false)] {
            let mut compact = CompactResponse {
                abi: CompactAbi::MathV2,
                omitted_bytes: MAX_OUTPUT - envelope - quoted + extra,
                ..Default::default()
            };
            let mut state = State::default();
            let value = compact.detach(text.clone(), &mut state.binary);
            let value = record([("ok", Value::Bool(true)), ("text", value)]);
            let saved = save_output_with_limits(&mut state, value, MAX_OUTPUT, Some(&compact));
            assert_eq!(saved, fits);
            assert_eq!(state.output == OUTPUT_LIMIT_ERROR, !fits);
        }
    }
}
