//! Source PDF requests use the native format codec, TeX executor, and PDF
//! writer with a per-request virtual project. The JSON request describes
//! ranges in an owned upload as objects with `offset` and `byteLength` fields.
//! Format and binary resources use ranges. Source text can also be inline.
//! No request can look up an operating-system file or publish a local path.

use std::{collections::BTreeMap, rc::Rc};

use latech_core::{
    BinarySource, CompileError, MAX_TOKEN_BUDGET, MemoryFiles, Origin, SourceMap, TexFontSnapshot,
    TexFontSource, TexFormat, TexInputMode, Type1Encoding, Type1Font, glyph_name_to_unicode_strict,
    glyph_name_to_unicode_zapf_strict, parse_type1_encoding,
};
use latech_pdf::{
    DvipsBackend, SourceExecution, SourceGlyphMapping, SourcePdfOptions, SourceRenderData,
    SourceType1Font, execute_source,
};

use crate::{
    BridgeError, MAX_FILES, Number, Object, STATE, Value, array, failure, integer, known_fields,
    map_json_with_expansions, origin_json, project_error_with_expansions, record, save_output,
    string,
};

const MAX_SOURCE_INPUT: usize = 64 * 1024 * 1024;
const MAX_SOURCE_TOKENS: usize = 32_000_000;
const MAX_SEARCH_ROOTS: usize = 64;
const MAX_HEADER_BYTES: usize = 4 * 1024 * 1024;

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_abi_version() -> u32 {
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_max_source_input_len() -> u32 {
    MAX_SOURCE_INPUT as u32
}

/// Allocate the initialized byte bundle for the pending JSON request. A failed
/// allocation cancels the request. Execute, reset, another request or another
/// upload ends the lifetime of the returned memory view.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_begin(length: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.source_input = None;
        state.output.clear();
        state.binary.clear();
        let mut bytes = Vec::new();
        let error = if !state.ready {
            failure(
                "protocol",
                "Call latech_input_begin before source input begin",
            )
        } else if length as usize > MAX_SOURCE_INPUT {
            failure("inputLimit", "Source upload exceeds the 64 MiB limit")
        } else if bytes.try_reserve_exact(length as usize).is_err() {
            failure("allocation", "Could not allocate the source upload buffer")
        } else {
            bytes.resize(length as usize, 0);
            state.source_input = Some(bytes);
            return 1;
        };
        state.ready = false;
        save_output(&mut state, error.into_value());
        0
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_ptr() -> usize {
    STATE.with(|state| {
        state
            .borrow()
            .source_input
            .as_ref()
            .map_or(0, |bytes| bytes.as_ptr() as usize)
    })
}

/// Scalar alternative to writing a linear-memory view.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_source_input_byte(index: u32, byte: u32) -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(target) = state
            .source_input
            .as_mut()
            .and_then(|bytes| bytes.get_mut(index as usize))
            && let Ok(byte) = u8::try_from(byte)
        {
            *target = byte;
            return 1;
        }
        0
    })
}

struct Upload<'a> {
    bytes: &'a [u8],
    remaining: usize,
}

impl<'a> Upload<'a> {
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

    fn file(&mut self, value: &Value, name: &str) -> Result<&'a [u8], BridgeError> {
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

mod files;
use files::ProjectFiles;

type ResourceMap<'a> = BTreeMap<&'a str, String>;

fn resource_map<'a>(options: &'a Object, name: &str) -> Result<ResourceMap<'a>, BridgeError> {
    let Some(bindings) = object_field(options, name)? else {
        return Ok(BTreeMap::new());
    };
    if bindings.len() > MAX_FILES {
        return Err(failure(
            "options",
            format!("{name} exceeds the 1024 binding limit"),
        ));
    }
    bindings
        .iter()
        .map(|(key, value)| Ok((key.as_str(), virtual_path(path_field(value, name)?)?)))
        .collect()
}

fn font_resource<'a>(map: &'a ResourceMap<'_>, font: &TexFontSnapshot) -> Option<&'a str> {
    map.get(format!("@{}", font.id).as_str())
        .or_else(|| match &font.source {
            TexFontSource::Metric { path, .. } => map.get(path.as_str()),
            _ => None,
        })
        .or_else(|| map.get(font.name.as_str()))
        .map(String::as_str)
}

struct PaintFont {
    id: u16,
    program: Rc<Type1Font>,
    glyphs: BTreeMap<char, SourceGlyphMapping>,
}

fn paint_fonts(
    files: &mut ProjectFiles,
    map: &mut SourceMap,
    data: &SourceRenderData,
    font_map: &ResourceMap<'_>,
    encodings: &ResourceMap<'_>,
) -> Result<Vec<PaintFont>, String> {
    let mut programs = BTreeMap::new();
    let mut fonts = Vec::new();
    for (&id, needed) in &data.needed {
        let font = &data.fonts[&id];
        if !matches!(font.source, TexFontSource::Metric { .. }) {
            return Err(format!(
                "Source font {id} ({:?}) requires a TFM/Type1 binding",
                font.name
            ));
        }
        let path = font_resource(font_map, font).ok_or_else(|| {
            format!(
                "Source font {id} ({:?}) has no explicit fontMap binding",
                font.name
            )
        })?;
        let program = match programs.get(path) {
            Some(program) => Rc::clone(program),
            None => {
                let bytes = files.read_resource(map, path, MAX_SOURCE_INPUT)?;
                let program = Rc::new(
                    Type1Font::parse_pfb(&bytes).map_err(|error| format!("{path:?}: {error}"))?,
                );
                programs.insert(path, Rc::clone(&program));
                program
            }
        };
        let override_encoding = font_resource(encodings, font)
            .map(|path| {
                let bytes = files.read_resource(map, path, MAX_SOURCE_INPUT)?;
                let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                parse_type1_encoding(text).map_err(|error| format!("{path:?}: {error}"))
            })
            .transpose()?;
        let encoding = override_encoding
            .as_ref()
            .unwrap_or_else(|| program.encoding());
        if let Type1Encoding::Unknown(reason) = encoding {
            return Err(format!(
                "Source font {:?} needs an explicit encoding: {reason}",
                font.name
            ));
        }
        let mut glyphs = BTreeMap::new();
        for &character in needed {
            let code = u8::try_from(character as u32)
                .map_err(|_| "TFM source characters must be font-local bytes")?;
            let name = encoding
                .glyph_name(code)
                .filter(|&name| name != ".notdef")
                .ok_or_else(|| {
                    format!(
                        "Source font {:?} has no glyph for TeX slot {code}",
                        font.name
                    )
                })?;
            let unicode = if program.postscript_name() == "ZapfDingbats" {
                glyph_name_to_unicode_zapf_strict(name)
            } else {
                glyph_name_to_unicode_strict(name)
            }
            .ok_or_else(|| {
                format!(
                    "Source font {:?}, glyph {name:?}: Unicode mapping is unavailable",
                    font.name
                )
            })?;
            glyphs.insert(
                character,
                SourceGlyphMapping {
                    glyph_name: name.to_owned(),
                    unicode,
                },
            );
        }
        fonts.push(PaintFont {
            id,
            program,
            glyphs,
        });
    }
    Ok(fonts)
}

fn source_error(error: CompileError, map: &mut SourceMap) -> BridgeError {
    map.generated_files.clear();
    project_error_with_expansions(error, map, false)
}

fn paint(
    files: &mut ProjectFiles,
    job: &mut SourceExecution,
    fonts: &[SourceType1Font<'_>],
    paper: SourcePdfOptions,
    headers: Option<&ResourceMap<'_>>,
) -> Result<Vec<u8>, BridgeError> {
    let Some(headers) = headers else {
        return job
            .pages
            .render(fonts, paper)
            .map_err(|error| failure("pdf", error));
    };
    let (rendered, origin) = {
        let map = &mut job.map;
        let mut backend = DvipsBackend::new(|name: &str| {
            let path = headers
                .get(name)
                .ok_or_else(|| format!("No explicit psHeaders binding for {name:?}"))?;
            files
                .read_resource(map, path, MAX_HEADER_BYTES)
                .map(|bytes| bytes.to_vec())
        });
        let result = job.pages.render_with_specials(fonts, paper, &mut backend);
        (result, backend.failure_origin())
    };
    rendered.map_err(|message| match origin {
        Some(origin) => source_error(job.map.error(origin, message), &mut job.map),
        None => failure("pdf", message),
    })
}

fn paper_options(options: &Object) -> Result<SourcePdfOptions, BridgeError> {
    let mut paper = SourcePdfOptions::default();
    if let Some(value) = object_field(options, "paper")? {
        known_fields(value, &["widthSp", "heightSp", "offsetXSp", "offsetYSp"])?;
        for (name, field) in [
            ("widthSp", &mut paper.page_width_sp),
            ("heightSp", &mut paper.page_height_sp),
            ("offsetXSp", &mut paper.offset_x_sp),
            ("offsetYSp", &mut paper.offset_y_sp),
        ] {
            if let Some(value) = value.get(name) {
                *field = integer(value).ok_or_else(|| {
                    failure(
                        "options",
                        format!("paper.{name} must be an integer in scaled points"),
                    )
                })?;
            }
        }
    }
    Ok(paper)
}

pub(super) fn compile(options: &Object, bytes: &[u8]) -> Result<(Value, Vec<u8>), BridgeError> {
    known_fields(
        options,
        &[
            "operation",
            "source",
            "path",
            "format",
            "files",
            "binaryFiles",
            "searchRoots",
            "fontMap",
            "encodings",
            "backend",
            "psHeaders",
            "managedOutputs",
            "maxTokens",
            "clock",
            "paper",
        ],
    )?;
    let path = virtual_path(match options.get("path") {
        Some(value) => path_field(value, "path")?,
        None => "main.tex",
    })?;
    let mut input = Upload {
        bytes,
        remaining: MAX_SOURCE_INPUT,
    };
    let descriptor = object_field(options, "format")?.ok_or_else(|| {
        failure(
            "options",
            "format must describe an uploaded native snapshot",
        )
    })?;
    known_fields(descriptor, &["path", "offset", "byteLength"])?;
    let format_path = descriptor
        .get("path")
        .ok_or_else(|| failure("options", "format.path is required"))
        .and_then(|value| path_field(value, "format.path"))
        .and_then(virtual_path)?;
    let format_bytes = input.range(descriptor, "format")?;
    let source = options.get("source").ok_or_else(|| {
        failure(
            "request",
            "source must be text or describe an uploaded byte range",
        )
    })?;
    let source = input.text(source, &path)?;
    let mut files = ProjectFiles::new(options, &mut input, &path, source, &format_path)?;
    let max_tokens = match options.get("maxTokens") {
        Some(value) => value
            .as_u64()
            .and_then(|count| usize::try_from(count).ok())
            .filter(|count| (1..=MAX_SOURCE_TOKENS).contains(count))
            .ok_or_else(|| failure("options", "maxTokens must be an integer in 1..32000000"))?,
        None => MAX_TOKEN_BUDGET,
    };
    let paper = paper_options(options)?;
    let font_map = resource_map(options, "fontMap")?;
    let encodings = resource_map(options, "encodings")?;
    let ps_headers = resource_map(options, "psHeaders")?;
    let backend_error = || failure("options", "backend must be native or dvips");
    let backend = options
        .get("backend")
        .map(|value| value.as_str().ok_or_else(backend_error))
        .transpose()?
        .unwrap_or("native");
    let headers = match backend {
        "dvips" => Some(&ps_headers),
        "native" if options.get("psHeaders").is_none() => None,
        "native" => return Err(failure("options", "psHeaders requires the dvips backend")),
        _ => return Err(backend_error()),
    };
    let format = TexFormat::from_bytes(format_bytes)
        .map_err(|message| failure("format", format!("{format_path:?}: {message}")))?;
    let input_mode = match format.input_mode() {
        TexInputMode::Unicode => "unicode",
        TexInputMode::ClassicBytes => "classic-bytes",
    };
    let (mut job, data) = {
        let mut engine = format
            .start_job_with_provider(source, &path, &mut files)
            .map_err(|error| project_error_with_expansions(error, format.source_map(), false))?;
        drop(format);
        engine
            .set_execution_token_budget(max_tokens)
            .map_err(|message| failure("compile", message))?;
        engine
            .enable_source_typesetting()
            .map_err(|error| source_error(error, &mut engine.take_source_map()))?;
        let mut job = execute_source(&mut engine)
            .map_err(|mut err| source_error(err.error, &mut err.source_map))?;
        if job.pages.pages().is_empty() {
            return Err(failure("pdf", "Source execution produced no shipped pages"));
        }
        let data = job
            .prepare_render_data(&engine)
            .map_err(|error| source_error(error, &mut job.map))?;
        (job, data)
    };
    job.map.binary_sources.push(BinarySource {
        path: format_path,
        byte_len: format_bytes.len(),
        loaded_from: job.map.main_origin(),
    });
    let bound = paint_fonts(&mut files, &mut job.map, &data, &font_map, &encodings)
        .map_err(|message| failure("font", message))?;
    let fonts: Vec<_> = bound
        .iter()
        .map(|font| SourceType1Font {
            id: font.id,
            font: &font.program,
            glyphs: &font.glyphs,
        })
        .collect();
    let pdf = paint(&mut files, &mut job, &fonts, paper, headers)?;
    files
        .validate_outputs(&job.map)
        .map_err(|error| source_error(error, &mut job.map))?;

    let sp_to_bp = 7200.0 / (7227.0 * 65_536.0);
    let dimension = |sp: i64| Number::from_f64(sp as f64 * sp_to_bp).map(Value::Number);
    let pages = job.pages.pages();
    let result = record([
        ("pageCount", pages.len().into()),
        ("pageWidth", dimension(paper.page_width_sp)?),
        ("pageHeight", dimension(paper.page_height_sp)?),
        ("inputMode", string(input_mode)?),
        ("diagnostics", job.diagnostics.into()),
        (
            "pages",
            array(pages.iter().map(|page| {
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
                                ..page.origin
                            },
                        )?,
                    ),
                ])
            }))?,
        ),
        (
            "sourceMap",
            Value::Object(map_json_with_expansions(&job.map, false)?),
        ),
    ])?;
    Ok((
        record([("ok", Value::Bool(true)), ("result", result)])?,
        pdf,
    ))
}
