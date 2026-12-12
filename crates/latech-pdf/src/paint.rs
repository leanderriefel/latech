use crate::source::{FontBinding, FontProgram, PageBackend};
use crate::{
    DvipsBackend, MAX_DVIPS_RESOURCE_BYTES, SourceBackendResources, SourceExecution,
    SourceGlyphMapping, SourcePdfOptions, SourceRenderData,
};
use latech_core::{
    BinaryInputSource, InputProvider, Origin, SourceMap, TexFontSnapshot, TexFontSource,
    TexOutputMode, Tfm, Type1Encoding, Type1Font, glyph_name_to_unicode_strict,
    glyph_name_to_unicode_zapf_strict, parse_type1_encoding,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

mod ams;
pub(crate) mod bitmap;
mod computer_modern;
mod font_map;
pub(crate) mod pk;
pub(crate) mod virtual_fonts;

/// A paint resource that can be resolved through an explicitly indexed tree.
#[derive(Clone, Copy)]
pub enum IndexedPdfResource<'a> {
    PdftexMap,
    DvipsMap,
    VirtualFont(&'a str),
    FontMetric(&'a str),
    FontProgram(&'a str),
    BitmapFont(&'a str),
    Encoding(&'a str),
    DvipsHeader(&'a str),
}

impl<'a> IndexedPdfResource<'a> {
    pub fn filename(self) -> &'a str {
        match self {
            Self::PdftexMap => "pdftex.map",
            Self::DvipsMap => "psfonts.map",
            Self::VirtualFont(name)
            | Self::FontMetric(name)
            | Self::FontProgram(name)
            | Self::BitmapFont(name)
            | Self::Encoding(name)
            | Self::DvipsHeader(name) => name,
        }
    }
}

#[derive(Clone, Copy)]
pub enum PdfResource<'a> {
    Explicit(&'a str),
    /// Downloads from a caller-selected map preserve its ordinary path lookup.
    LocalOrIndexed(IndexedPdfResource<'a>),
    Indexed(IndexedPdfResource<'a>),
}

impl<'a> PdfResource<'a> {
    pub fn filename(self) -> &'a str {
        match self {
            Self::Explicit(path) => path,
            Self::LocalOrIndexed(resource) | Self::Indexed(resource) => resource.filename(),
        }
    }
}

#[derive(Clone, Default)]
pub enum SourceBackend {
    #[default]
    Native,
    Dvips {
        headers: BTreeMap<String, String>,
        eps: BTreeMap<String, String>,
    },
}

#[derive(Clone, Default)]
pub struct SourcePaintOptions {
    pub font_map: BTreeMap<String, String>,
    pub encodings: BTreeMap<String, String>,
    pub unicode_map: BTreeMap<String, String>,
    pub dvips_maps: Vec<String>,
    pub backend: SourceBackend,
    pub paper: SourcePdfOptions,
}

pub struct SourcePaint {
    pub pdf: Vec<u8>,
    pub mapped_fonts: usize,
    /// Width and height of the first physical MediaBox, in PDF points.
    pub first_page_size_bp: [f64; 2],
}

pub enum SourcePaintError {
    Font(String),
    Pdf {
        message: String,
        origin: Option<Origin>,
    },
}

/// Bind exactly the used font instances, then paint the executed pages. The
/// loader resolves and records resources under the caller's own file policy.
/// A byte limit is supplied for PostScript resources in addition to the host's limits.
/// The job map holds the final generated files from document execution.
pub fn paint_source<Files: InputProvider>(
    job: &mut SourceExecution,
    data: &SourceRenderData,
    options: &SourcePaintOptions,
    files: &mut Files,
    mut load: impl FnMut(
        &mut Files,
        &mut SourceMap,
        PdfResource<'_>,
        Option<usize>,
    ) -> Result<Option<BinaryInputSource>, String>,
) -> Result<SourcePaint, SourcePaintError> {
    if job.pages.pages().is_empty() {
        return Err(SourcePaintError::Pdf {
            message: "source execution produced no shipped pages".into(),
            origin: None,
        });
    }
    if let Some((mode, origin)) = job.output_mode {
        let message = match (mode, &options.backend) {
            (TexOutputMode::Dvi, SourceBackend::Native) => {
                Some("nonpositive \\pdfoutput requires the dvips backend")
            }
            (TexOutputMode::Pdf, SourceBackend::Dvips { .. }) => {
                Some("positive \\pdfoutput requires the native PDF backend")
            }
            _ => None,
        };
        if let Some(message) = message {
            return Err(SourcePaintError::Pdf {
                message: message.into(),
                origin: Some(origin),
            });
        }
    }
    let (fonts, packets) = paint_fonts(data, options, &job.pages.settings, |resource| {
        load(files, &mut job.map, resource, None)
    })
    .map_err(SourcePaintError::Font)?;
    let borrowed: Vec<_> = fonts
        .iter()
        .map(|(&id, font)| FontBinding {
            id,
            program: match &font.program {
                FontProgram::Type1(face) => FontProgram::Type1(face),
                FontProgram::Bitmap(face) => FontProgram::Bitmap(face),
            },
            glyphs: &font.glyphs,
        })
        .collect();
    let (rendered, origin) = match &options.backend {
        SourceBackend::Native => {
            let mut origin = None;
            let rendered = job.pages.paint_with_specials(
                &borrowed,
                options.paper,
                PageBackend::Native(&fonts, &mut origin),
                &packets,
            );
            (rendered, origin)
        }
        SourceBackend::Dvips { headers, eps } => {
            let mut backend = DvipsBackend::with_attachment_inputs(
                NamedPostScript {
                    headers,
                    eps,
                    files,
                    map: &mut job.map,
                    read: |files: &mut Files, map: &mut SourceMap, resource: PdfResource<'_>| {
                        let loaded = load(files, map, resource, Some(MAX_DVIPS_RESOURCE_BYTES))?;
                        let resource = require_resource(resource, loaded)?;
                        if resource.data.len() > MAX_DVIPS_RESOURCE_BYTES {
                            return Err("PostScript resource exceeds 4 MiB".into());
                        }
                        Ok(resource.data.to_vec())
                    },
                },
                job.pages.attachment_inputs.clone(),
            );
            let rendered = job.pages.paint_with_specials(
                &borrowed,
                options.paper,
                PageBackend::Specials(&mut backend),
                &packets,
            );
            (rendered, backend.failure_origin())
        }
    };
    let painted = rendered.map_err(|message| SourcePaintError::Pdf { message, origin })?;
    for (origin, message) in painted.warnings.notices {
        job.map
            .warnings
            .push(job.map.error(origin, message.as_ref()));
    }
    Ok(SourcePaint {
        pdf: painted.pdf,
        mapped_fonts: fonts.len(),
        first_page_size_bp: painted.first_page_size_bp,
    })
}

struct NamedPostScript<'a, Files, Load> {
    headers: &'a BTreeMap<String, String>,
    eps: &'a BTreeMap<String, String>,
    files: &'a mut Files,
    map: &'a mut SourceMap,
    read: Load,
}

impl<Files, Load> SourceBackendResources for NamedPostScript<'_, Files, Load>
where
    Files: InputProvider,
    Load: FnMut(&mut Files, &mut SourceMap, PdfResource<'_>) -> Result<Vec<u8>, String>,
{
    fn header(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let resource = self.headers.get(name).map_or(
            PdfResource::Indexed(IndexedPdfResource::DvipsHeader(name)),
            |path| PdfResource::Explicit(path),
        );
        (self.read)(self.files, self.map, resource)
    }

    fn eps(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let path = self
            .eps
            .get(name)
            .ok_or("no explicit named EPS resource capability")?;
        (self.read)(self.files, self.map, PdfResource::Explicit(path))
    }

    fn generated_postscript(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<Rc<str>>, String> {
        if self.eps.contains_key(name) {
            return Ok(None);
        }
        let main = self
            .map
            .main_source()
            .ok_or("job source map has no main input")?;
        let Some(path) = self.files.managed_output_path(&main.path, name)? else {
            return Ok(None);
        };
        let index = self
            .map
            .generated_files
            .iter()
            .position(|file| self.files.same_output_identity(&file.path, &path))
            .ok_or("managed output was not generated by this job")?;
        if self.map.generated_files[index].text.len() > MAX_DVIPS_RESOURCE_BYTES {
            return Err("generated output exceeds 4 MiB".into());
        }
        Ok(Some(self.map.snapshot_generated_file(index, origin)))
    }
}

#[derive(Default)]
pub(super) enum ToUnicode {
    #[default]
    Automatic,
    Disabled,
    Mappings(Rc<BTreeMap<String, String>>),
}

impl ToUnicode {
    fn lookup(
        &self,
        tfm: &str,
        name: &str,
        fallback: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<String>, String> {
        let Self::Mappings(map) = self else {
            return Ok(None);
        };
        // pdfTeX drops variant suffixes and splits compound names before
        // consulting either table. A TFM-specific entry wins per component.
        let base = name.split_once('.').map_or(name, |(base, _)| base);
        let mut text = String::new();
        let mut mapped = false;
        for part in base.split('_') {
            let fallback_text;
            let value = if let Some(value) = map
                .get(&format!("tfm:{tfm}/{part}"))
                .or_else(|| map.get(part))
            {
                mapped = true;
                value
            } else if part == base {
                return Ok(None);
            } else {
                fallback_text = fallback(part).ok_or_else(|| {
                    format!(
                        "font {tfm:?}, glyph {name:?}: Unicode mapping is unavailable for {part:?}"
                    )
                })?;
                &fallback_text
            };
            // A single table entry can be much larger than a PDF destination.
            if value.len() > 1024 - text.len() {
                return Err("Unicode map sequence exceeds 1024 UTF-8 bytes".into());
            }
            text.push_str(value);
        }
        Ok(mapped.then_some(text))
    }
}

enum UnicodeMapSource {
    None,
    Builtin,
    Explicit,
}

pub(crate) struct PaintFont {
    pub(crate) width_group: u16,
    pub(crate) metrics: Tfm,
    pdftex_unicode: bool,
    unicode_map: UnicodeMapSource,
    pub(crate) no_builtin_to_unicode: bool,
    mapped_slots: BTreeSet<char>,
    program: FontProgram<Rc<Type1Font>, bitmap::BitmapFont>,
    glyphs: BTreeMap<char, SourceGlyphMapping>,
}

fn latin_ligature(name: &str) -> bool {
    matches!(name, "ff" | "fi" | "fl" | "ffi" | "ffl")
}

// pdfTeX's glyphtounicode.tex also expands direct slots and replaces
// Adobe's private-use dotless j with the Unicode letter.
fn pdftex_text(name: &str) -> Option<&str> {
    match name {
        "SS" | "Germandbls" => Some("SS"),
        "cwm" | "compwordmark" => Some("\u{200C}"),
        "dotlessj" => Some("ȷ"),
        "dblbracketleft" => Some("⟦"),
        "dblbracketright" => Some("⟧"),
        "interrobang" => Some("‽"),
        "zerooldstyle" => Some("0"),
        "oneoldstyle" => Some("1"),
        "twooldstyle" => Some("2"),
        "threeoldstyle" => Some("3"),
        "fouroldstyle" => Some("4"),
        "fiveoldstyle" => Some("5"),
        "sixoldstyle" => Some("6"),
        "sevenoldstyle" => Some("7"),
        "eightoldstyle" => Some("8"),
        "nineoldstyle" => Some("9"),
        "centoldstyle" => Some("¢"),
        "dollaroldstyle" => Some("$"),
        _ if latin_ligature(name) => Some(name),
        _ => None,
    }
}

impl PaintFont {
    pub(crate) fn emit_to_unicode(&self, no_builtin: bool) -> bool {
        match self.unicode_map {
            UnicodeMapSource::None => false,
            UnicodeMapSource::Builtin => !no_builtin,
            UnicodeMapSource::Explicit => true,
        }
    }

    pub(crate) fn use_ligature_mapping(
        &self,
        character: char,
        name: &str,
        components: &str,
    ) -> bool {
        if components.is_empty() {
            return false;
        }
        if self.mapped_slots.contains(&character) {
            return true;
        }
        if !self.pdftex_unicode {
            return false;
        }
        match name {
            "endash" | "hyphen" => components == "--",
            "emdash" => components == "---",
            "quotedblleft" => components == "‘‘",
            "quotedblright" => components == "’’",
            "quotedblbase" => components == ",,",
            "guillemotleft" => components == "<<",
            "guillemotright" => components == ">>",
            "exclamdown" => components == "!‘",
            "questiondown" => components == "?‘",
            _ => latin_ligature(name) && components == name,
        }
    }
}

// Implicit companions must be simple filenames, never source-controlled paths.
fn font_basename(font: &TexFontSnapshot) -> Option<&str> {
    let name = font.name.strip_suffix(".tfm").unwrap_or(&font.name);
    (!name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'_' | b'.')))
    .then_some(name)
}

fn binding<'a>(map: &'a BTreeMap<String, String>, font: &TexFontSnapshot) -> Option<&'a str> {
    map.get(&format!("@{}", font.id))
        .or_else(|| match &font.source {
            TexFontSource::Metric { path, .. } => map.get(path),
            _ => None,
        })
        .or_else(|| map.get(&font.name))
        .map(String::as_str)
}

fn require_resource(
    resource: PdfResource<'_>,
    loaded: Option<BinaryInputSource>,
) -> Result<BinaryInputSource, String> {
    loaded.ok_or_else(|| match resource {
        PdfResource::Explicit(path) => format!("resource {path:?} was not found"),
        PdfResource::Indexed(IndexedPdfResource::DvipsHeader(name)) => {
            format!(
                "no explicit PostScript resource capability or indexed dvips header for {name:?}"
            )
        }
        PdfResource::Indexed(resource) => {
            format!(
                "resource {:?} was not found in supplied TeX trees",
                resource.filename()
            )
        }
        PdfResource::LocalOrIndexed(resource) => format!(
            "resource {:?} was not found in local roots or supplied TeX trees",
            resource.filename()
        ),
    })
}

fn paint_fonts(
    data: &SourceRenderData,
    options: &SourcePaintOptions,
    settings: &crate::PdfSettings,
    mut load: impl FnMut(PdfResource<'_>) -> Result<Option<BinaryInputSource>, String>,
) -> Result<(BTreeMap<u16, PaintFont>, virtual_fonts::Packets), String> {
    let unicode = match options.backend {
        SourceBackend::Native => &settings.to_unicode,
        SourceBackend::Dvips { .. } => &ToUnicode::Automatic,
    };
    let mut maps = font_map::FontMaps::default();
    for path in &options.dvips_maps {
        let resource = PdfResource::Explicit(path);
        maps.add(require_resource(resource, load(resource)?)?)?;
    }
    let aggregate = match options.backend {
        SourceBackend::Native => IndexedPdfResource::PdftexMap,
        SourceBackend::Dvips { .. } => IndexedPdfResource::DvipsMap,
    };
    let indexed = if data
        .fonts
        .values()
        .any(|font| binding(&options.font_map, font).is_none() && !maps.contains(&font.name))
    {
        font_map::FontMaps::indexed(load(PdfResource::Indexed(aggregate))?)?
    } else {
        font_map::FontMaps::default()
    };
    let (packets, physical) = virtual_fonts::prepare(data, options, &maps, &indexed, &mut load)?;
    let roots = &data.fonts;
    let data = physical.as_ref().unwrap_or(data);
    let mut programs = BTreeMap::<String, Rc<Type1Font>>::new();
    let mut fonts = BTreeMap::new();
    let mut width_groups = BTreeMap::new();
    let mut bitmaps = bitmap::Fonts::default();
    for (&id, needed) in &data.needed {
        let snapshot = &data.fonts[&id];
        let TexFontSource::Metric { path, metrics } = &snapshot.source else {
            return Err(format!(
                "source PDF font {id} ({:?}) requires supported TFM metrics",
                snapshot.name
            ));
        };
        let explicit = binding(&options.font_map, snapshot);
        let mapped = if explicit.is_some() {
            None
        } else if let Some(entry) = maps.select(&snapshot.name)? {
            Some(entry)
        } else {
            indexed.select(&snapshot.name)?
        };
        if mapped.is_none() && explicit.is_none_or(bitmap::is_pk_path) {
            if matches!(options.backend, SourceBackend::Native) {
                if let Some(font) = bitmaps.bind(
                    snapshot,
                    metrics,
                    needed,
                    options,
                    settings.pk_resolution,
                    &mut load,
                )? {
                    fonts.insert(id, font);
                    continue;
                }
            } else if explicit.is_some() {
                return Err("PK bitmap fonts require the native PDF backend".into());
            }
        }
        let resource = explicit
            .map(PdfResource::Explicit)
            .or_else(|| {
                mapped
                    .as_ref()
                    .map(|entry| entry.download(IndexedPdfResource::FontProgram(entry.program)))
            })
            .ok_or_else(|| {
                format!(
                    "source font {id} ({:?}) has metrics but no explicit visual program binding or matching indexed {} record",
                    snapshot.name,
                    aggregate.filename()
                )
            })?;
        let bytes = load(resource)
            .and_then(|loaded| require_resource(resource, loaded))
            .map_err(|error| match &mapped {
                Some(entry) => entry.error(error),
                None => error,
            })?;
        let font = if let Some(font) = programs.get(&bytes.path) {
            Rc::clone(font)
        } else {
            let font = Rc::new(
                Type1Font::parse_pfb(&bytes.data)
                    .map_err(|error| format!("{:?}: {error}", resource.filename()))?,
            );
            programs.insert(bytes.path, Rc::clone(&font));
            font
        };
        if let Some(entry) = &mapped {
            entry.verify_font_name(font.postscript_name())?;
        }
        let encoding_override = binding(&options.encodings, snapshot);
        let encoding = if let Some(path) = encoding_override {
            let resource = PdfResource::Explicit(path);
            let bytes = require_resource(resource, load(resource)?)?;
            let text = std::str::from_utf8(&bytes.data).map_err(|error| error.to_string())?;
            parse_type1_encoding(text).map_err(|error| format!("{path:?}: {error}"))?
        } else if let Some((entry, vector)) = mapped
            .as_ref()
            .and_then(|entry| Some((entry, entry.encoding.as_ref()?)))
        {
            let resource = entry.download(IndexedPdfResource::Encoding(vector.file));
            let bytes = load(resource)
                .and_then(|loaded| require_resource(resource, loaded))
                .map_err(|error| entry.error(error))?;
            let text = std::str::from_utf8(&bytes.data).map_err(|error| error.to_string())?;
            entry.parse_encoding(text)?
        } else {
            font.encoding().clone()
        };
        if let Type1Encoding::Unknown(reason) = &encoding {
            return Err(format!(
                "font {:?} needs an explicit supported encoding: {reason}",
                snapshot.name
            ));
        }
        let overrides = if let Some(path) = binding(&options.unicode_map, snapshot) {
            let resource = PdfResource::Explicit(path);
            let bytes = require_resource(resource, load(resource)?)?;
            unicode_overrides(&bytes.data)?
        } else {
            BTreeMap::new()
        };
        let pdftex_unicode = mapped.is_some() && matches!(options.backend, SourceBackend::Native);
        // The picture environment constructs lines, arrowheads and circles from
        // physical pieces. Their /aNN names are not Zapf Dingbats characters.
        let picture = matches!(options.backend, SourceBackend::Native)
            && matches!(
                font.postscript_name(),
                "LCIRCLE10" | "LCIRCLEW10" | "LINE10" | "LINEW10"
            );
        let fallback = |name: &str| {
            if picture {
                Some(String::new())
            } else if pdftex_unicode && let Some(text) = pdftex_text(name) {
                Some(text.to_owned())
            } else if font.postscript_name() == "ZapfDingbats" {
                glyph_name_to_unicode_zapf_strict(name)
            } else {
                ams::lookup(font.postscript_name(), name)
                    .or_else(|| glyph_name_to_unicode_strict(name))
                    .or_else(|| computer_modern::lookup(font.postscript_name(), name))
            }
        };
        let mut glyphs = BTreeMap::new();
        let mut mapped_slots = BTreeSet::new();
        for &(character, _) in needed {
            if glyphs.contains_key(&character) {
                continue;
            }
            let code = u8::try_from(character as u32)
                .map_err(|_| "TFM source characters must be font-local bytes")?;
            let name = encoding
                .glyph_name(code)
                .filter(|&name| name != ".notdef")
                .ok_or_else(|| {
                    format!("font {:?} has no glyph for TeX slot {code}", snapshot.name)
                })?;
            let mapped = match overrides.get(name) {
                Some(text) => Some(text.clone()),
                None => unicode.lookup(&snapshot.name, name, fallback)?,
            };
            let unicode = if let Some(text) = mapped {
                mapped_slots.insert(character);
                text
            } else {
                fallback(name).ok_or_else(|| {
                    format!(
                        "font {:?}, glyph {name:?}: Unicode mapping is unavailable",
                        snapshot.name
                    )
                })?
            };
            glyphs.insert(
                character,
                SourceGlyphMapping {
                    glyph_name: name.to_owned(),
                    unicode,
                },
            );
        }
        if encoding.glyph_name(32) == Some("space") && metrics.glyph(32).is_some() {
            glyphs.entry(' ').or_insert_with(|| SourceGlyphMapping {
                glyph_name: "space".into(),
                unicode: " ".into(),
            });
        }
        // A PFB may serve unrelated TFMs and reencodings. Only instances
        // resolving the same TeX name and map can share pdfTeX widths.
        let identity = (
            &snapshot.name,
            path,
            Rc::as_ptr(&font),
            explicit,
            encoding_override,
        );
        let width_group = *width_groups.entry(identity).or_insert(id);
        fonts.insert(
            id,
            PaintFont {
                width_group,
                pdftex_unicode,
                unicode_map: if !overrides.is_empty() {
                    UnicodeMapSource::Explicit
                } else if matches!(unicode, ToUnicode::Disabled) {
                    UnicodeMapSource::None
                } else {
                    UnicodeMapSource::Builtin
                },
                no_builtin_to_unicode: matches!(options.backend, SourceBackend::Native)
                    && settings.no_builtin_to_unicode.contains(&id)
                    && roots.contains_key(&id),
                mapped_slots,
                metrics: metrics.clone(),
                program: FontProgram::Type1(font),
                glyphs,
            },
        );
    }
    Ok((fonts, packets))
}

fn unicode_overrides(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let mut values = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, codes) = line
            .split_once(';')
            .ok_or_else(|| format!("Unicode map line {} requires glyph;HEX HEX", index + 1))?;
        let name = name.trim();
        if name.is_empty() || name.len() > 1024 || values.len() == 65_536 {
            return Err("Unicode map name or entry limit exceeded".into());
        }
        let mut value = String::new();
        for code in codes.split_whitespace() {
            let scalar = u32::from_str_radix(code, 16).map_err(|error| error.to_string())?;
            value.push(char::from_u32(scalar).ok_or("Unicode map contains an invalid scalar")?);
            if value.len() > 1024 {
                return Err("Unicode map sequence exceeds 1024 UTF-8 bytes".into());
            }
        }
        if value.is_empty() || values.insert(name.to_owned(), value).is_some() {
            return Err("Unicode map requires nonempty text and unique glyph names".into());
        }
    }
    Ok(values)
}
