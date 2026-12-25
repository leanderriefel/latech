//! Source jobs use the native format codec, TeX executor, and PDF or DVI
//! writer with a per-request virtual project. The JSON request describes
//! ranges in an owned upload as objects with `offset` and `byteLength` fields.
//! Format and binary resources use ranges. Source text can also be inline.
//! A loadSourceFormat request can retain one decoded format for later jobs.
//! Those jobs send its positive identifier in place of the format range.
//! No request can look up an operating-system file or publish a local path.

use std::{collections::BTreeMap, rc::Rc};

use latech_core::{
    BinarySource, CompileError, InputJournal, InputProvider, MAX_TOKEN_BUDGET, MemoryFiles, Origin,
    SourceMap, TexCodeLimits, TexFormat, TexInputMode, TexInteractionMode,
    retain_compressed_streams,
};
use latech_pdf::{
    IndexedPdfResource, PdfResource, SourceBackend, SourceExecution, SourcePaint, SourcePaintError,
    SourcePaintOptions, SourcePdfOptions, SourceRenderData, execute_source, paint_source,
};

use latech_json::Number;

use crate::engine::{
    FormatLines, RangeIndexes, integer, map_json_with_indexes, origin_json,
    project_error_with_expansions,
};
use crate::{
    BridgeError, CompactResponse, Object, STATE, State, Value, array, failure, known_fields,
    record, save_output, string,
};

const MAX_SOURCE_INPUT: usize = 64 * 1024 * 1024;
/// Raw and compressed streams of recent jobs on a retained format.
const MAX_RETAINED_STREAMS: usize = 16 * 1024 * 1024;
pub(super) const MAX_FORMAT_INPUT: usize = 96 * 1024 * 1024;
const MAX_FORMAT_DECODE_ALLOCATION: usize = 128 * 1024 * 1024;
const MAX_SOURCE_TOKENS: usize = 160_000_000;
const MAX_SEARCH_ROOTS: usize = 64;
const MAX_DVIPS_MAPS: usize = 16;
const MAX_RESOURCE_BINDINGS: usize = 256;
const MAX_MANAGED_OUTPUTS: usize = 256;

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_dvi_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_format_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_max_source_input_len() -> u32 {
    MAX_SOURCE_INPUT as u32
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_mode_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_code_limits_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_biber_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_interaction_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_dvips_maps_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_format_upload_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_max_source_format_input_len() -> u32 {
    MAX_FORMAT_INPUT as u32
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UploadKind {
    Job,
    LargeFormat,
}

pub(super) struct SourceInput {
    pub(super) kind: UploadKind,
    pub(super) bytes: Vec<u8>,
}

/// Allocate the initialized byte bundle for the pending JSON request. A failed
/// allocation cancels the request. Execute, reset, another request or another
/// upload ends the lifetime of the returned memory view.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_begin(length: u32) -> u32 {
    begin_upload(length as usize, UploadKind::Job)
}

/// Stage a large format separately from any job sources or resources.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_format_input_begin(length: u32) -> u32 {
    begin_upload(length as usize, UploadKind::LargeFormat)
}

fn begin_upload(length: usize, kind: UploadKind) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.engine.source_input = None;
        state.output.clear();
        state.binary.clear();
        let mut bytes = Vec::new();
        let error = if !state.ready {
            failure(
                "protocol",
                "Call latech_input_begin before source input begin",
            )
        } else if kind == UploadKind::Job && length > MAX_SOURCE_INPUT {
            failure("inputLimit", "Source upload exceeds the 64 MiB limit")
        } else if kind == UploadKind::LargeFormat && length > MAX_FORMAT_INPUT {
            failure(
                "inputLimit",
                "Retained format exceeds the 96 MiB upload limit",
            )
        } else if kind == UploadKind::LargeFormat && length <= MAX_SOURCE_INPUT {
            failure("protocol", "Use the job upload for formats up to 64 MiB")
        } else if kind == UploadKind::LargeFormat && state.engine.source_format.is_some() {
            failure("formatLimit", "Only one source format can be retained")
        } else if bytes.try_reserve_exact(length).is_err() {
            failure("allocation", "Could not allocate the source upload buffer")
        } else {
            bytes.resize(length, 0);
            state.engine.source_input = Some(SourceInput { kind, bytes });
            return 1;
        };
        state.ready = false;
        save_output(&mut state, error.into_value());
        0
    })
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_ptr() -> usize {
    STATE.with(|state| {
        state
            .borrow()
            .engine
            .source_input
            .as_ref()
            .map_or(0, |upload| upload.bytes.as_ptr() as usize)
    })
}

/// Scalar alternative to writing a linear-memory view.
#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_byte(index: u32, byte: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(target) = state
            .engine
            .source_input
            .as_mut()
            .and_then(|upload| upload.bytes.get_mut(index as usize))
            && let Ok(byte) = u8::try_from(byte)
        {
            *target = byte;
            return 1;
        }
        0
    })
}

pub(super) struct Upload<'a> {
    bytes: &'a [u8],
    remaining: usize,
}

impl<'a> Upload<'a> {
    pub(super) fn job(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            remaining: MAX_SOURCE_INPUT,
        }
    }

    fn range(&mut self, descriptor: &Object, name: &str) -> Result<&'a [u8], BridgeError> {
        let field = |key| {
            descriptor
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|number| usize::try_from(number).ok())
                .ok_or_else(|| failure("options", format!("{name}.{key} must be a byte count")))
        };
        let offset = field("offset")?;
        let length = field("byteLength")?;
        let bytes = offset
            .checked_add(length)
            .and_then(|end| self.bytes.get(offset..end))
            .ok_or_else(|| {
                failure(
                    "files",
                    format!("{name} range is outside the source upload"),
                )
            })?;
        // Repeated descriptors can refer to the same input but cannot inflate
        // allocated virtual files beyond the aggregate byte budget.
        self.remaining = self.remaining.checked_sub(length).ok_or_else(|| {
            failure(
                "inputLimit",
                "Referenced source bytes exceed the 64 MiB limit",
            )
        })?;
        Ok(bytes)
    }

    pub(super) fn file(&mut self, value: &Value, name: &str) -> Result<&'a [u8], BridgeError> {
        let descriptor = value.as_object().ok_or_else(|| {
            failure(
                "options",
                format!("{name} must describe an uploaded byte range"),
            )
        })?;
        known_fields(descriptor, &["offset", "byteLength"])?;
        self.range(descriptor, name)
    }

    fn text<'v>(&mut self, value: &'v Value, name: &str) -> Result<&'v str, BridgeError>
    where
        'a: 'v,
    {
        if let Some(text) = value.as_str() {
            self.remaining = self.remaining.checked_sub(text.len()).ok_or_else(|| {
                failure(
                    "inputLimit",
                    "Referenced source bytes exceed the 64 MiB limit",
                )
            })?;
            return Ok(text);
        }
        std::str::from_utf8(self.file(value, name)?)
            .map_err(|error| failure("utf8", format!("{name}: {error}")))
    }
}

fn object_field<'a>(options: &'a Object, name: &str) -> Result<Option<&'a Object>, BridgeError> {
    options
        .get(name)
        .map(|value| {
            value
                .as_object()
                .ok_or_else(|| failure("options", format!("{name} must be an object")))
        })
        .transpose()
}

fn path_field<'a>(value: &'a Value, name: &str) -> Result<&'a str, BridgeError> {
    value
        .as_str()
        .ok_or_else(|| failure("options", format!("{name} must be a virtual path string")))
}

fn virtual_path(path: &str) -> Result<String, BridgeError> {
    MemoryFiles::normalize_path(path).map_err(|message| failure("files", message))
}

pub(super) struct StoredFormat {
    id: u32,
    path: String,
    byte_len: usize,
    upload_kind: UploadKind,
    format: Rc<TexFormat>,
    /// The end of the last preamble that ran on this format.
    preamble: std::cell::RefCell<Option<warm::Captured>>,
    lines: FormatLines,
}

#[cfg(test)]
impl StoredFormat {
    pub(super) fn forget_preamble(&self) {
        self.preamble.take();
    }
}

fn uploaded_format<'a>(
    options: &Object,
    upload: &mut Upload<'a>,
) -> Result<(String, &'a [u8]), BridgeError> {
    let descriptor = object_field(options, "format")?.ok_or_else(|| {
        failure(
            "options",
            "format must describe an uploaded native snapshot",
        )
    })?;
    known_fields(descriptor, &["path", "offset", "byteLength"])?;
    let path = descriptor
        .get("path")
        .ok_or_else(|| failure("options", "format.path is required"))
        .and_then(|value| path_field(value, "format.path"))
        .and_then(virtual_path)?;
    Ok((path, upload.range(descriptor, "format")?))
}

fn decode_format(
    path: &str,
    bytes: &[u8],
    upload_kind: UploadKind,
) -> Result<Rc<TexFormat>, BridgeError> {
    let decoded = match upload_kind {
        UploadKind::Job => TexFormat::from_bytes(bytes),
        UploadKind::LargeFormat => {
            TexFormat::from_bytes_with_allocation_limit(bytes, MAX_FORMAT_DECODE_ALLOCATION)
        }
    };
    decoded
        .map(Rc::new)
        .map_err(|message| failure("format", format!("{path:?}: {message}")))
}

pub(super) fn load_format(state: &mut State, options: &Object, input: Option<SourceInput>) -> u32 {
    let parsed = (|| {
        known_fields(options, &["operation", "format"])?;
        let input = input.ok_or_else(|| {
            failure(
                "protocol",
                "Call latech_source_input_begin before loading a source format",
            )
        })?;
        let id = state
            .engine
            .last_source_format_id
            .checked_add(1)
            .filter(|_| state.engine.source_format.is_none())
            .ok_or_else(|| failure("formatLimit", "Only one source format can be retained"))?;
        let mut upload = Upload {
            bytes: &input.bytes,
            remaining: match input.kind {
                UploadKind::Job => MAX_SOURCE_INPUT,
                UploadKind::LargeFormat => MAX_FORMAT_INPUT,
            },
        };
        let (path, data) = uploaded_format(options, &mut upload)?;
        let byte_len = data.len();
        if input.kind == UploadKind::LargeFormat && byte_len != input.bytes.len() {
            return Err(failure(
                "protocol",
                "A retained format must occupy the entire format upload",
            ));
        }
        let format = decode_format(&path, data, input.kind)?;
        let upload_kind = input.kind;
        drop(input);
        let response = record([
            ("ok", Value::Bool(true)),
            ("result", record([("id", id.into())])?),
        ])?;
        Ok::<_, BridgeError>((
            StoredFormat {
                id,
                path,
                byte_len,
                upload_kind,
                format,
                preamble: Default::default(),
                lines: Default::default(),
            },
            response,
        ))
    })();
    match parsed {
        Ok((stored, response)) => {
            if save_output(state, Ok(response)) {
                state.engine.last_source_format_id = stored.id;
                state.engine.source_format = Some(stored);
                retain_compressed_streams(MAX_RETAINED_STREAMS);
                return 1;
            }
        }
        Err(error) => {
            save_output(state, error.into_value());
        }
    }
    0
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_format_release(id: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.output.clear();
        state.binary.clear();
        if state
            .engine
            .source_format
            .as_ref()
            .is_some_and(|format| format.id == id)
        {
            state.engine.source_format = None;
            retain_compressed_streams(0);
            u32::from(save_output(
                &mut state,
                record([("ok", Value::Bool(true)), ("result", Value::Null)]),
            ))
        } else {
            save_output(
                &mut state,
                failure("formatHandle", "Unknown or released source format handle").into_value(),
            );
            0
        }
    })
}

enum FormatReference<'a> {
    Uploaded(String, &'a [u8]),
    Retained(&'a StoredFormat),
}

impl FormatReference<'_> {
    fn identity(&self) -> (&str, usize) {
        match self {
            Self::Uploaded(path, bytes) => (path, bytes.len()),
            Self::Retained(stored) => (&stored.path, stored.byte_len),
        }
    }

    fn decode(&self) -> Result<Rc<TexFormat>, BridgeError> {
        match self {
            Self::Uploaded(path, bytes) => decode_format(path, bytes, UploadKind::Job),
            Self::Retained(stored) => Ok(Rc::clone(&stored.format)),
        }
    }
}

mod capture;
pub(super) use capture::capture;
#[cfg(all(test, feature = "engine"))]
pub(super) use capture::latech_source_capture_interaction_abi_version;
mod files;
mod passes;
pub(crate) mod warm;
use files::ProjectFiles;
use passes::Passes;
use warm::{JobKey, Preamble};

fn resource_map(options: &Object, name: &str) -> Result<BTreeMap<String, String>, BridgeError> {
    let Some(bindings) = object_field(options, name)? else {
        return Ok(BTreeMap::new());
    };
    if bindings.len() > MAX_RESOURCE_BINDINGS {
        return Err(failure(
            "options",
            format!("{name} exceeds the {MAX_RESOURCE_BINDINGS} binding limit"),
        ));
    }
    bindings
        .iter()
        .map(|(key, value)| {
            if key.is_empty() {
                return Err(failure(
                    "options",
                    format!("{name} binding names must be nonempty"),
                ));
            }
            Ok((key.clone(), virtual_path(path_field(value, name)?)?))
        })
        .collect()
}

fn virtual_path_list(
    options: &Object,
    name: &str,
    limit: usize,
) -> Result<Vec<String>, BridgeError> {
    let Some(values) = options.get(name) else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .filter(|values| values.len() <= limit)
        .ok_or_else(|| {
            failure(
                "options",
                format!("{name} must be an array of at most {limit} paths"),
            )
        })?;
    values
        .iter()
        .map(|value| virtual_path(path_field(value, name)?))
        .collect()
}

fn source_error(mut error: CompileError, map: &mut SourceMap) -> BridgeError {
    map.release_reserve().error(&mut error);
    map.generated_files.clear();
    project_error_with_expansions(error, map, false)
}

pub(super) fn code_limits(options: &Object) -> Result<Option<TexCodeLimits>, BridgeError> {
    options
        .get("codeLimits")
        .map(|value| match value.as_str() {
            Some("native") => Ok(TexCodeLimits::Native),
            Some("tex82") => Ok(TexCodeLimits::Tex82),
            Some("etex") => Ok(TexCodeLimits::Etex),
            _ => Err(failure(
                "options",
                "codeLimits must be native, tex82 or etex",
            )),
        })
        .transpose()
}

fn interaction_mode(options: &Object) -> Result<Option<TexInteractionMode>, BridgeError> {
    options
        .get("interaction")
        .map(|value| match value.as_str() {
            Some("nonstopmode") => Ok(TexInteractionMode::Nonstop),
            Some("scrollmode") => Ok(TexInteractionMode::Scroll),
            _ => Err(failure(
                "options",
                "interaction must be nonstopmode or scrollmode",
            )),
        })
        .transpose()
}

fn input_mode_assertion(options: &Object) -> Result<Option<TexInputMode>, BridgeError> {
    options
        .get("inputMode")
        .map(|value| match value.as_str() {
            Some("unicode") => Ok(TexInputMode::Unicode),
            Some("classic-bytes") => Ok(TexInputMode::ClassicBytes),
            _ => Err(failure(
                "options",
                "inputMode must be unicode or classic-bytes",
            )),
        })
        .transpose()
}

pub(super) fn code_limits_name(limits: TexCodeLimits) -> &'static str {
    match limits {
        TexCodeLimits::Native => "native",
        TexCodeLimits::Tex82 => "tex82",
        TexCodeLimits::Etex => "etex",
    }
}

fn token_budget(options: &Object, maximum: usize) -> Result<Option<usize>, BridgeError> {
    options
        .get("maxTokens")
        .map(|value| {
            value
                .as_u64()
                .and_then(|count| usize::try_from(count).ok())
                .filter(|count| (1..=maximum).contains(count))
                .ok_or_else(|| {
                    failure(
                        "options",
                        format!("maxTokens must be an integer in 1..{maximum}"),
                    )
                })
        })
        .transpose()
}

fn paper_options(options: &Object) -> Result<SourcePdfOptions, BridgeError> {
    let mut paper = SourcePdfOptions::default();
    if let Some(value) = object_field(options, "paper")? {
        known_fields(value, &["widthSp", "heightSp", "offsetXSp", "offsetYSp"])?;
        let dimension = |name: &str| {
            value
                .get(name)
                .map(|value| {
                    integer(value).ok_or_else(|| {
                        failure(
                            "options",
                            format!("paper.{name} must be an integer in scaled points"),
                        )
                    })
                })
                .transpose()
        };
        paper.page_width_sp = dimension("widthSp")?;
        paper.page_height_sp = dimension("heightSp")?;
        paper.offset_x_sp = dimension("offsetXSp")?.unwrap_or(paper.offset_x_sp);
        paper.offset_y_sp = dimension("offsetYSp")?.unwrap_or(paper.offset_y_sp);
    }
    Ok(paper)
}

pub(super) enum Target {
    Pdf,
    Dvi,
}

#[inline(never)]
pub(super) fn compile(
    options: &Object,
    bytes: &[u8],
    stored: Option<&StoredFormat>,
    target: Target,
    compact: Option<&mut CompactResponse>,
) -> Result<(Value, Vec<u8>), BridgeError> {
    let mut fields = vec![
        "operation",
        "source",
        "path",
        "format",
        "files",
        "binaryFiles",
        "searchRoots",
        "managedOutputs",
        "rerun",
        "maxPasses",
        "bibtex",
        "biber",
        "maxTokens",
        "clock",
        "codeLimits",
        "inputMode",
        "interaction",
    ];
    if matches!(target, Target::Pdf) {
        fields.extend([
            "fontMap",
            "encodings",
            "unicodeMap",
            "backend",
            "psHeaders",
            "eps",
            "dvipsMaps",
            "paper",
        ]);
    }
    known_fields(options, &fields)?;
    let path = virtual_path(match options.get("path") {
        Some(value) => path_field(value, "path")?,
        None => "main.tex",
    })?;
    let mut input = Upload {
        bytes,
        remaining: MAX_SOURCE_INPUT,
    };
    let requested = if let Some(id) = options.get("format").and_then(Value::as_u64) {
        let stored = stored
            .filter(|format| u64::from(format.id) == id)
            .ok_or_else(|| failure("formatHandle", "Unknown or released source format handle"))?;
        if stored.upload_kind == UploadKind::Job {
            input.remaining = input
                .remaining
                .checked_sub(stored.byte_len)
                .ok_or_else(|| failure("inputLimit", "Format exceeds the 64 MiB job limit"))?;
        }
        if bytes.len() > input.remaining {
            return Err(failure(
                "inputLimit",
                "Format and source upload exceed the 64 MiB job limit",
            ));
        }
        FormatReference::Retained(stored)
    } else {
        if stored.is_some_and(|format| format.upload_kind == UploadKind::LargeFormat) {
            return Err(failure(
                "formatLimit",
                "Release the large retained format before compiling an inline format",
            ));
        }
        let (path, data) = uploaded_format(options, &mut input)?;
        FormatReference::Uploaded(path, data)
    };
    let (format_path, format_byte_len) = requested.identity();
    let max_tokens = token_budget(options, MAX_SOURCE_TOKENS)?.unwrap_or(MAX_TOKEN_BUDGET);
    let requested_code_limits = code_limits(options)?;
    let requested_input_mode = input_mode_assertion(options)?;
    let interaction = interaction_mode(options)?;
    let paint = match target {
        Target::Pdf => Some(paint_options(options)?),
        Target::Dvi => None,
    };
    let format = requested.decode()?;
    if requested_code_limits.is_some_and(|limits| limits != format.code_limits()) {
        return Err(failure(
            "options",
            "codeLimits conflicts with the native format's saved code limits",
        ));
    }
    if requested_input_mode.is_some_and(|mode| mode != format.input_mode()) {
        return Err(failure(
            "options",
            "inputMode conflicts with the native format's saved input mode",
        ));
    }
    let (mut files, source) =
        ProjectFiles::new(options, &mut input, &path, format_path, format.input_mode())?;
    let mut passes = Passes::new(options, &path, &mut files)?;
    let input_mode = match format.input_mode() {
        TexInputMode::Unicode => "unicode",
        TexInputMode::ClassicBytes => "classic-bytes",
    };
    let mut preamble = Preamble::new(
        match &requested {
            FormatReference::Retained(stored) => Some(&stored.preamble),
            FormatReference::Uploaded(..) => None,
        },
        JobKey {
            max_tokens,
            recovers: interaction.is_some(),
        },
        &source,
        passes.is_some(),
    );
    let format_lines = match &requested {
        FormatReference::Retained(stored) => Some(&stored.lines),
        FormatReference::Uploaded(..) => None,
    };
    let mut next_pass = None;
    let mut number = 0;
    let (mut job, binary, page_size) = loop {
        number += 1;
        let provider = next_pass.as_mut().unwrap_or(&mut files);
        let journal = InputJournal::default();
        let mut recording;
        let start = preamble.start(&source, provider, &format);
        let input: &mut dyn InputProvider = if start.captures() {
            recording = journal.record(provider);
            &mut recording
        } else {
            provider
        };
        let mut engine = match start.resume(&source, input) {
            Ok(engine) => engine,
            Err(input) => {
                let mut engine = format
                    .start_job_with_source(source.clone(), input)
                    .map_err(|error| {
                        project_error_with_expansions(error, format.source_map(), false)
                    })?;
                engine
                    .set_execution_token_budget(max_tokens)
                    .map_err(|message| failure("compile", message))?;
                if start.captures() {
                    engine.watch_startup_date();
                }
                if let Some(mode) = interaction {
                    engine
                        .enable_error_recovery(mode)
                        .map_err(|message| failure("compile", message))?;
                }
                engine
                    .enable_source_typesetting()
                    .map_err(|error| source_error(error, &mut engine.take_source_map()))?;
                engine
            }
        };
        start.capture(&mut engine, &journal, source.text.len());
        let mut job = execute_source(&mut engine)
            .map_err(|mut err| source_error(err.error, &mut err.source_map))?;
        if let Some(state) = &mut passes {
            if job.diagnostics != 0 {
                return Err(failure(
                    "compile",
                    format!("Pass {number} reported TeX errors"),
                ));
            }
            let effective = state.effective(&job.map.generated_files);
            job.map.generated_files = effective;
            if !state.stable(number, &job.map)? {
                drop(engine);
                provider
                    .validate_outputs(&job.map)
                    .map_err(|error| source_error(error, &mut job.map))?;
                next_pass = Some(state.advance(&files, &mut job.map)?);
                continue;
            }
        }
        if job.pages.pages().is_empty() {
            let code = match target {
                Target::Pdf => "pdf",
                Target::Dvi => "dvi",
            };
            return Err(failure(code, "Source execution produced no shipped pages"));
        }
        job.map.binary_sources.push(BinarySource {
            path: format_path.to_owned(),
            byte_len: format_byte_len,
            loaded_from: job.map.main_origin(),
        });
        if let Some(paint) = paint {
            let data = job
                .prepare_render_data(&engine)
                .map_err(|error| source_error(error, &mut job.map))?;
            drop(engine);
            drop(format);
            let painted = paint_pdf(&mut job, &data, &paint, provider)?;
            break (job, painted.pdf, Some(painted.first_page_size_bp));
        }
        let dvi = job
            .render_dvi(&engine)
            .map_err(|error| source_error(error, &mut job.map))?;
        drop(format);
        break (job, dvi, None);
    };
    let provider = next_pass.as_mut().unwrap_or(&mut files);
    provider
        .validate_outputs(&job.map)
        .map_err(|error| source_error(error, &mut job.map))?;

    let shift = job.map.release_reserve();
    let pages = job.pages.pages();
    let mut result = crate::fields([
        ("pageCount", pages.len().into()),
        ("inputMode", string(input_mode)?),
        ("diagnostics", job.diagnostics.into()),
        (
            "pages",
            array(pages.iter().map(|page| {
                let mut span = page.origin.span;
                shift.span(&mut span);
                record([
                    ("widthSp", page.width_sp.into()),
                    ("heightSp", page.height_sp.into()),
                    ("depthSp", page.depth_sp.into()),
                    ("hOffsetSp", page.hoffset_sp.into()),
                    ("vOffsetSp", page.voffset_sp.into()),
                    ("nodeCount", page.node_count().into()),
                    (
                        "origin",
                        origin_json(
                            &job.map,
                            Origin {
                                expansion: None,
                                span,
                            },
                        )?,
                    ),
                ])
            }))?,
        ),
        (
            "sourceMap",
            Value::Object(map_json_with_indexes(
                &job.map,
                false,
                &mut RangeIndexes::with_format(format_lines),
                compact,
            )?),
        ),
    ])?;
    if let Some([width, height]) = page_size {
        result.insert("pageWidth".into(), Value::Number(Number::from_f64(width)?))?;
        result.insert(
            "pageHeight".into(),
            Value::Number(Number::from_f64(height)?),
        )?;
    }
    if let Some(state) = passes {
        state.finish(number, provider, &job.map, &mut result)?;
    }
    Ok((
        record([("ok", Value::Bool(true)), ("result", Value::Object(result))])?,
        binary,
    ))
}

fn paint_options(options: &Object) -> Result<SourcePaintOptions, BridgeError> {
    let mut paint = SourcePaintOptions {
        paper: paper_options(options)?,
        font_map: resource_map(options, "fontMap")?,
        encodings: resource_map(options, "encodings")?,
        unicode_map: resource_map(options, "unicodeMap")?,
        dvips_maps: virtual_path_list(options, "dvipsMaps", MAX_DVIPS_MAPS)?,
        ..SourcePaintOptions::default()
    };
    let headers = resource_map(options, "psHeaders")?;
    let eps = resource_map(options, "eps")?;
    let backend_error = || failure("options", "backend must be native or dvips");
    let backend = options
        .get("backend")
        .map(|value| value.as_str().ok_or_else(backend_error))
        .transpose()?
        .unwrap_or("native");
    paint.backend = match backend {
        "dvips" => SourceBackend::Dvips { headers, eps },
        "native" => {
            if let Some(name) = ["psHeaders", "eps"]
                .into_iter()
                .find(|name| options.get(name).is_some())
            {
                return Err(failure(
                    "options",
                    format!("{name} requires the dvips backend"),
                ));
            }
            SourceBackend::Native
        }
        _ => return Err(backend_error()),
    };
    Ok(paint)
}

fn paint_pdf(
    job: &mut SourceExecution,
    data: &SourceRenderData,
    paint: &SourcePaintOptions,
    provider: &mut ProjectFiles,
) -> Result<SourcePaint, BridgeError> {
    paint_source(
        job,
        data,
        paint,
        provider,
        |files, map, resource, limit| match resource {
            PdfResource::Indexed(_) => Ok(None),
            PdfResource::LocalOrIndexed(
                IndexedPdfResource::VirtualFont(name)
                | IndexedPdfResource::BitmapFont(name)
                | IndexedPdfResource::FontMetric(name),
            ) => files.local_font_resource(map, name),
            _ => files
                .read_resource(map, resource.filename(), limit.unwrap_or(MAX_SOURCE_INPUT))
                .map(Some),
        },
    )
    .map_err(|error| match error {
        SourcePaintError::Font(message) => failure("font", message),
        SourcePaintError::Pdf {
            message,
            origin: Some(origin),
        } => source_error(job.map.error(origin, message), &mut job.map),
        SourcePaintError::Pdf {
            message,
            origin: None,
        } => failure("pdf", message),
    })
}
