//! Run INITEX inside the current virtual project. A successful dump returns
//! portable native bytes and leaves no decoded format in the instance.

use super::{
    MAX_FORMAT_INPUT, MAX_SOURCE_INPUT, ProjectFiles, Upload, code_limits, code_limits_name,
    interaction_mode, path_field, source_error, token_budget, virtual_path,
};
use crate::{
    BridgeError, Object, Value, bool_field, engine::map_json_with_expansions, failure,
    known_fields, record, string,
};
use latech_core::{TexEngine, TexInputMode};

const MAX_CAPTURE_TOKENS: usize = 512_000_000;

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_capture_abi_version() -> u32 {
    1
}

#[cfg(feature = "engine")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_capture_interaction_abi_version() -> u32 {
    1
}

fn parse_mode(options: &Object, compat: bool) -> Result<TexInputMode, BridgeError> {
    match options.get("inputMode").map(Value::as_str) {
        Some(Some("unicode")) if compat => Err(failure(
            "options",
            "pdftexCompat conflicts with unicode input",
        )),
        Some(Some("classic-bytes")) => Ok(TexInputMode::ClassicBytes),
        None if compat => Ok(TexInputMode::ClassicBytes),
        None | Some(Some("unicode")) => Ok(TexInputMode::Unicode),
        _ => Err(failure(
            "options",
            "inputMode must be unicode or classic-bytes",
        )),
    }
}

#[inline(never)]
pub(crate) fn capture(options: &Object, bytes: &[u8]) -> Result<(Value, Vec<u8>), BridgeError> {
    known_fields(
        options,
        &[
            "operation",
            "source",
            "path",
            "files",
            "binaryFiles",
            "searchRoots",
            "maxTokens",
            "clock",
            "managedOutputs",
            "inputMode",
            "pdftexCompat",
            "outputPath",
            "codeLimits",
            "interaction",
        ],
    )?;
    let compat = bool_field(options, "pdftexCompat", false)?;
    let mode = parse_mode(options, compat)?;
    let limits = code_limits(options)?;
    let interaction = interaction_mode(options)?;
    let budget = token_budget(options, MAX_CAPTURE_TOKENS)?;
    let path = virtual_path(match options.get("path") {
        Some(value) => path_field(value, "path")?,
        None => "init.tex",
    })?;
    let output = match options.get("outputPath") {
        Some(value) => virtual_path(path_field(value, "outputPath")?)?,
        None => virtual_path(
            &std::path::Path::new(&path)
                .with_extension("ltf")
                .to_string_lossy(),
        )?,
    };
    let mut upload = Upload {
        bytes,
        remaining: MAX_SOURCE_INPUT,
    };
    let (mut files, source) = ProjectFiles::new(options, &mut upload, &path, &output, mode)?;
    let mut engine = TexEngine::initialization_with_source(source, mode, &mut files)
        .map_err(|error| failure("compile", error.message))?;
    let invalid = |message| failure("options", message);
    if let Some(limits) = limits {
        engine.set_code_limits(limits).map_err(invalid)?;
    }
    let applied_limits = engine.code_limits();
    if compat {
        engine.enable_pdftex_compatibility().map_err(invalid)?;
    }
    engine.enable_format_capture().map_err(invalid)?;
    if let Some(mode) = interaction {
        engine.enable_error_recovery(mode).map_err(invalid)?;
    }
    if let Some(tokens) = budget {
        engine.set_execution_token_budget(tokens).map_err(invalid)?;
    }
    let format = engine
        .run_format_initialization()
        .and_then(|()| engine.capture_format())
        .map_err(|error| source_error(error, &mut engine.take_source_map()))?;
    let diagnostics = engine.diagnostic_count();
    let mut map = engine.into_source_map();
    files
        .validate_outputs(&map)
        .map_err(|error| source_error(error, &mut map))?;
    let bytes = format
        .to_bytes_with_limit(MAX_FORMAT_INPUT)
        .map_err(|error| failure("format", error))?;
    let token_count = format.initialization_token_count();
    drop(format);
    let result = record([
        ("path", Value::String(output)),
        (
            "inputMode",
            string(match mode {
                TexInputMode::Unicode => "unicode",
                TexInputMode::ClassicBytes => "classic-bytes",
            })?,
        ),
        ("codeLimits", string(code_limits_name(applied_limits))?),
        ("tokenCount", token_count.into()),
        ("diagnostics", diagnostics.into()),
        (
            "sourceMap",
            Value::Object(map_json_with_expansions(&map, false)?),
        ),
    ])?;
    Ok((
        record([("ok", Value::Bool(true)), ("result", result)])?,
        bytes,
    ))
}
