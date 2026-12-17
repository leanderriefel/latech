//! Native font identities and TeX font metrics. A TFM never substitutes a visual face.

use super::boxes::{FontGlyph, GlyphComponents, KernKind};
use super::diagnostics::IntegerRangeError;
use super::dimensions::{Flex, Glue};
use super::format::CaptureProfile;
use super::format_io::{Decoder, Encoder, Result as FormatResult, SharedKind};
use super::{
    CatCode, Key, Meaning, Primitive, SavedKey, SavedValue, TexEngine, TexToken, TexTokenKind,
};
use crate::{BUNDLED_FONT, BinarySource, CompileError, Font, Origin, ScaledTfm, Tfm};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
};

use super::diagnostics::{ErrorRecovery, FontMetricError};

mod microtype;
use microtype::Microtype;
pub(super) use microtype::{FontCode, PDFTEX_FONT_COMMANDS};

const UNITY: i64 = 65536;
const MAX_FONT_SIZE: i64 = (1 << 27) - 1;
const FONT_SIZE_ERROR: &str = "font size must be positive and below 2048pt";
const MAX_FONTS: usize = 1024;
// expl3 implements integer arrays through genuine font parameters, including
// 65,536-entry regex tables. Keep both a per-font and a whole-job storage bound.
const MAX_PARAMETERS: usize = 2_097_152;
const MAX_PARAMETER_SLOTS: usize = 4_194_304;

#[derive(Clone, Copy)]
enum FontSize {
    At(i64),
    Scaled(i64),
}

impl FontSize {
    fn resolve(self, design: i64) -> i64 {
        match self {
            Self::At(size) => size,
            Self::Scaled(scale) => ((i128::from(design) * i128::from(scale)) / 1000) as i64,
        }
    }

    fn diagnostic_suffix(self) -> String {
        match self {
            Self::At(size) => format!(" at {}pt", super::dimensions::print_scaled(size)),
            Self::Scaled(1000) => String::new(),
            Self::Scaled(scale) => format!(" scaled {scale}"),
        }
    }
}

enum FontFaceLoad {
    Loaded(usize),
    Unavailable {
        reason: FontMetricError,
        recovery: ErrorRecovery,
    },
}

fn font_name_without_extension(name: &str) -> &str {
    let start = name.rfind(['/', '\\']).map_or(0, |separator| separator + 1);
    name[start..]
        .rsplit_once('.')
        .map_or(name, |(stem, _)| &name[..start + stem.len()])
}

/// Immutable visual-resource identity for a source font. A metric table is not
/// a paintable face; a driver must explicitly bind it to a compatible program.
#[derive(Clone, Debug)]
pub enum TexFontSource {
    Null,
    Metric {
        path: String,
        metrics: Tfm,
    },
    TrueType {
        path: Option<String>,
        data: Rc<[u8]>,
    },
}

/// A retained source font instance. Its ID is the ID in shipped display lists.
#[derive(Clone, Debug)]
pub struct TexFontSnapshot {
    pub id: u16,
    pub name: String,
    pub identifier: String,
    pub size_sp: i64,
    pub design_size_sp: i64,
    pub source: TexFontSource,
}

/// TeX's three independent sixteen-entry math-family font tables.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum MathFontSize {
    Text,
    Script,
    ScriptScript,
}

pub(super) enum FontReference {
    Id(u16),
    Family(MathFontSize, Origin),
}

impl MathFontSize {
    pub(super) fn primitive_name(self) -> &'static str {
        match self {
            Self::Text => "textfont",
            Self::Script => "scriptfont",
            Self::ScriptScript => "scriptscriptfont",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Font,
    MathFamily(MathFontSize),
    Fontdimen,
    Fontname,
    Fontcharwd,
    Fontcharht,
    Fontchardp,
    Fontcharic,
    Hyphenchar,
    Skewchar,
    Code(FontCode),
    PdfFontExpand,
}
impl Command {
    pub(super) fn assignment(self) -> bool {
        // Unlike the code tables, \pdffontexpand does not accept a prefix
        // or consume a pending \afterassignment token.
        matches!(
            self,
            Self::Font
                | Self::MathFamily(_)
                | Self::Fontdimen
                | Self::Hyphenchar
                | Self::Skewchar
                | Self::Code(_)
        )
    }
    pub(super) fn expandable(self) -> bool {
        self == Self::Fontname
    }
    pub(super) fn internal_integer(self) -> bool {
        matches!(self, Self::Hyphenchar | Self::Skewchar | Self::Code(_))
    }
}

#[derive(Clone)]
enum Face {
    Null,
    Tfm(Tfm),
    Resident {
        data: Rc<[u8]>,
        bundled: Option<Rc<Font<'static>>>,
        glyphs: RefCell<HashMap<char, [f64; 4]>>,
        units: u16,
        x_height: Option<i16>,
        space: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FontExpansion {
    pub(super) stretch: i64,
    pub(super) shrink: i64,
    pub(super) step: i64,
}

#[derive(Clone)]
struct Instance {
    face: usize,
    name: String,
    identifier: String,
    size: i64,
    design_size: i64,
    parameters: Rc<Vec<i64>>,
    scaled: Option<Rc<ScaledTfm>>,
    hyphenchar: i64,
    skewchar: i64,
    microtype: Microtype,
    frontend: bool,
}
#[derive(Clone)]
pub(super) struct State {
    faces: Vec<Face>,
    face_paths: Vec<Option<String>>,
    fonts: Vec<Instance>,
    parameter_slots: usize,
    face_ids: HashMap<String, usize>,
    font_ids: HashMap<(usize, i64, bool, String), u16>,
    pub(super) current: u16,
    math_families: [[u16; 16]; 3],
    resident: Option<usize>,
    pub(super) initialized: bool,
    output: VecDeque<(u16, bool)>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            faces: vec![Face::Null],
            face_paths: vec![None],
            fonts: vec![Instance {
                face: 0,
                name: "nullfont".into(),
                identifier: "nullfont".into(),
                size: 0,
                design_size: 0,
                parameters: Rc::new(vec![0; 7]),
                scaled: None,
                hyphenchar: 45,
                skewchar: -1,
                microtype: Microtype::default(),
                frontend: false,
            }],
            parameter_slots: 7,
            face_ids: HashMap::new(),
            font_ids: HashMap::new(),
            current: 0,
            math_families: [[0; 16]; 3],
            resident: None,
            initialized: false,
            output: VecDeque::new(),
        }
    }
}

impl State {
    pub(super) fn encode_format(&self, e: &mut Encoder) -> FormatResult<()> {
        if !self.output.is_empty() {
            return Err("cannot encode a format with unconsumed native font output".into());
        }
        if self.faces.len() != self.face_paths.len() {
            return Err("font faces do not match their retained paths".into());
        }
        e.usize(self.faces.len())?;
        for (face, path) in self.faces.iter().zip(&self.face_paths) {
            e.bool(path.is_some())?;
            if let Some(path) = path {
                e.string(path)?;
            }
            match face {
                Face::Null => e.u8(0)?,
                Face::Tfm(tfm) => {
                    e.u8(1)?;
                    tfm.encode_format(e)?;
                }
                Face::Resident { data, bundled, .. } => {
                    e.u8(2)?;
                    e.bool(bundled.is_some())?;
                    if e.shared(SharedKind::Bytes, Rc::as_ptr(data) as *const () as usize)? {
                        e.bytes(data)?;
                    }
                }
            }
        }
        e.usize(self.fonts.len())?;
        for font in &self.fonts {
            e.usize(font.face)?;
            e.string(&font.name)?;
            e.string(&font.identifier)?;
            e.i64(font.size)?;
            e.i64(font.design_size)?;
            e.usize(font.parameters.len())?;
            for &value in font.parameters.iter() {
                e.i64(value)?;
            }
            e.i64(font.hyphenchar)?;
            e.i64(font.skewchar)?;
            e.bool(font.frontend)?;
        }
        e.usize(self.parameter_slots)?;
        let mut faces: Vec<_> = self.face_ids.iter().collect();
        faces.sort_unstable_by(|&(left, _), &(right, _)| left.cmp(right));
        e.usize(faces.len())?;
        for (name, &id) in faces {
            e.string(name)?;
            e.usize(id)?;
        }
        let mut fonts: Vec<_> = self.font_ids.iter().collect();
        fonts.sort_unstable_by(|&(left, _), &(right, _)| left.cmp(right));
        e.usize(fonts.len())?;
        for ((face, size, frontend, identity), &id) in fonts {
            e.usize(*face)?;
            e.i64(*size)?;
            e.bool(*frontend)?;
            e.string(identity)?;
            e.u16(id)?;
        }
        e.u16(self.current)?;
        for family in &self.math_families {
            for &font in family {
                e.u16(font)?;
            }
        }
        e.bool(self.resident.is_some())?;
        if let Some(resident) = self.resident {
            e.usize(resident)?;
        }
        e.bool(self.initialized)
    }

    pub(super) fn decode_format(
        d: &mut Decoder<'_>,
        capture: CaptureProfile,
    ) -> FormatResult<Self> {
        let count = d.count(MAX_FONTS, 2)?;
        if count == 0 {
            return d.fail("font state has no null face");
        }
        let mut faces = d.vector(count)?;
        let mut face_paths = d.vector(count)?;
        let mut tfms = Vec::new();
        let mut bytes = Vec::new();
        for index in 0..count {
            let path = if d.bool()? { Some(d.string()?) } else { None };
            let face = match d.u8()? {
                0 if index == 0 && path.is_none() => Face::Null,
                1 if index != 0 && path.is_some() => Face::Tfm(Tfm::decode_format(d, &mut tfms)?),
                2 if index != 0 => {
                    let bundled = d.bool()?;
                    let data = decode_format_bytes(d, &mut bytes)?;
                    if bundled && (!data.is_empty() || path.is_some()) {
                        return d.fail("invalid bundled resident font");
                    }
                    let raw = if bundled { BUNDLED_FONT } else { &data };
                    claim_format_font(d, raw)?;
                    let (bundled, units, x_height, space) = if bundled {
                        let parsed = Font::parse(BUNDLED_FONT)?;
                        let units = parsed.units_per_em();
                        let x_height = parsed.x_height();
                        let space = parsed.glyph(' ').map_or(0, |glyph| glyph.advance);
                        (Some(Rc::new(parsed)), units, x_height, space)
                    } else {
                        let parsed = Font::parse(&data)?;
                        (
                            None,
                            parsed.units_per_em(),
                            parsed.x_height(),
                            parsed.glyph(' ').map_or(0, |glyph| glyph.advance),
                        )
                    };
                    // Glyph bounds are derived lazily from these revalidated
                    // bytes; no cached floating-point measurements are trusted.
                    Face::Resident {
                        data,
                        bundled,
                        glyphs: RefCell::new(HashMap::new()),
                        units,
                        x_height,
                        space,
                    }
                }
                _ => return d.fail("invalid font face or retained path"),
            };
            faces.push(face);
            face_paths.push(path);
        }
        let count = d.count(MAX_FONTS, 65)?;
        if count == 0 {
            return d.fail("font state has no null font");
        }
        d.set_font_count(count);
        let mut fonts = d.vector(count)?;
        let mut parameter_slots = 0_usize;
        for index in 0..count {
            let face = d.usize()?;
            let face_value = faces.get(face).ok_or("invalid font face index")?;
            let name = d.string()?;
            let identifier = d.string()?;
            let size = d.i64()?;
            let design_size = d.i64()?;
            let expected_design = match face_value {
                Face::Null => 0,
                Face::Tfm(tfm) => tfm.design_size_sp(),
                Face::Resident { .. } => 10 * UNITY,
            };
            if index == 0 && capture == CaptureProfile::Profile2 && identifier != "nullfont" {
                return d.fail("profile 2 snapshot has an invalid null font identifier");
            }
            if design_size != expected_design
                || (index == 0
                    && (face != 0 || size != 0 || name != "nullfont" || identifier.is_empty()))
                || (index != 0 && (face == 0 || !(1..=MAX_FONT_SIZE).contains(&size)))
            {
                return d.fail("invalid font size, design size, or null font");
            }
            let parameter_count = d.count(MAX_PARAMETERS, 8)?;
            if parameter_count < 7
                || parameter_count > MAX_PARAMETER_SLOTS.saturating_sub(parameter_slots)
            {
                return d.fail("font parameter storage limit exceeded");
            }
            parameter_slots += parameter_count;
            let mut parameters = d.vector(parameter_count)?;
            for _ in 0..parameter_count {
                parameters.push(super::dimensions::decode_format_dimension(d)?);
            }
            let scaled = match face_value {
                Face::Tfm(tfm) => {
                    if parameter_count < tfm.parameters_fix().len() {
                        return d.fail("font instance is missing original TFM parameters");
                    }
                    let scaled = tfm.scaled_format(size, d)?;
                    Some(d.snapshot(scaled)?)
                }
                _ => None,
            };
            let hyphenchar = d.i64()?;
            let skewchar = d.i64()?;
            let frontend = d.bool()?;
            if index == 0 && frontend {
                return d.fail("null font cannot be a frontend font");
            }
            fonts.push(Instance {
                face,
                name,
                identifier,
                size,
                design_size,
                parameters: d.snapshot(parameters)?,
                scaled,
                hyphenchar,
                skewchar,
                microtype: Microtype::default(),
                frontend,
            });
        }
        if d.usize()? != parameter_slots {
            return d.fail("font parameter slot count does not match instances");
        }
        let count = d.count(super::format_io::MAX_COLLECTION, 16)?;
        let mut face_ids = format_map::<String, usize>(d, count)?;
        for _ in 0..count {
            let name = d.string()?;
            let face = d.usize()?;
            if face == 0 || face >= faces.len() {
                return d.fail("invalid cached face identity");
            }
            if face_ids.insert(name, face).is_some() {
                return d.fail("duplicate cached face identity");
            }
        }
        let count = d.count(MAX_FONTS, 27)?;
        let mut font_ids = format_map::<(usize, i64, bool, String), u16>(d, count)?;
        for _ in 0..count {
            let face = d.usize()?;
            let size = d.i64()?;
            let frontend = d.bool()?;
            let identity = d.string()?;
            let id = d.font_id()?;
            let value = &fonts[usize::from(id)];
            if id == 0 || value.face != face || value.size != size || value.frontend != frontend {
                return d.fail("cached font identity does not match its instance");
            }
            if font_ids
                .insert((face, size, frontend, identity), id)
                .is_some()
            {
                return d.fail("duplicate cached font identity");
            }
        }
        let current = d.font_id()?;
        let mut math_families = [[0; 16]; 3];
        for family in &mut math_families {
            for font in family {
                *font = d.font_id()?;
            }
        }
        let resident = if d.bool()? {
            let id = d.usize()?;
            if !matches!(faces.get(id), Some(Face::Resident { .. })) {
                return d.fail("invalid resident face index");
            }
            Some(id)
        } else {
            None
        };
        let initialized = d.bool()?;
        Ok(Self {
            faces,
            face_paths,
            fonts,
            parameter_slots,
            face_ids,
            font_ids,
            current,
            math_families,
            resident,
            initialized,
            output: VecDeque::new(),
        })
    }

    /// Jobs share immutable metrics and detach a font's parameter array on write.
    /// Resident glyph caches stay local to each job.
    pub(super) fn clone_for_format(&self) -> Self {
        // pdfTeX retains the font definitions at \dump but starts each
        // new job with default protrusion codes and expansion settings.
        let mut fonts = self.fonts.clone();
        for font in &mut fonts {
            font.microtype = Microtype::default();
        }
        Self {
            faces: self.faces.clone(),
            face_paths: self.face_paths.clone(),
            fonts,
            parameter_slots: self.parameter_slots,
            face_ids: self.face_ids.clone(),
            font_ids: self.font_ids.clone(),
            current: self.current,
            math_families: self.math_families,
            resident: self.resident,
            initialized: self.initialized,
            output: VecDeque::new(),
        }
    }

    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        (!self.output.is_empty())
            .then_some("cannot capture a format with unconsumed native font output")
    }
}

fn format_map<K: std::hash::Hash + Eq, V>(
    d: &mut Decoder<'_>,
    count: usize,
) -> FormatResult<HashMap<K, V>> {
    let buckets = if count == 0 {
        0
    } else {
        (count * 8)
            .div_ceil(7)
            .checked_next_power_of_two()
            .ok_or("font identity allocation overflow")?
            .max(4)
    };
    d.claim(
        buckets
            .checked_mul(std::mem::size_of::<(K, V)>() + 1)
            .and_then(|bytes| bytes.checked_add(16))
            .ok_or("font identity allocation overflow")?,
    )?;
    let mut values = HashMap::new();
    values
        .try_reserve(count)
        .map_err(|_| "could not allocate font identities")?;
    Ok(values)
}

fn decode_format_bytes(
    d: &mut Decoder<'_>,
    pool: &mut Vec<Option<Rc<[u8]>>>,
) -> FormatResult<Rc<[u8]>> {
    let (id, new) = d.shared_header()?;
    if !new {
        return pool
            .get(id)
            .and_then(Option::as_ref)
            .cloned()
            .ok_or_else(|| "invalid, forward, or cyclic font byte reference".into());
    }
    if id != pool.len() {
        return d.fail("invalid font byte-object ID");
    }
    d.claim(std::mem::size_of::<Option<Rc<[u8]>>>())?;
    pool.try_reserve(1)
        .map_err(|_| "could not allocate font byte identities")?;
    pool.push(None);
    let bytes = d.bytes(super::format_io::MAX_NATIVE_FORMAT_BYTES)?;
    let mut retained = d.vector(bytes.len())?;
    retained.extend_from_slice(bytes);
    d.claim(bytes.len() + 2 * std::mem::size_of::<usize>())?;
    let retained: Rc<[u8]> = retained.into();
    pool[id] = Some(Rc::clone(&retained));
    Ok(retained)
}

fn claim_format_font(d: &mut Decoder<'_>, bytes: &[u8]) -> FormatResult<()> {
    // Font::parse owns advance/name caches and, for CFF, bounded index and
    // dictionary tables. Account conservatively before invoking that parser.
    let factor = if bytes.starts_with(b"OTTO") { 64 } else { 16 };
    d.claim(
        bytes
            .len()
            .checked_mul(factor)
            .and_then(|bytes| {
                bytes
                    .checked_add(std::mem::size_of::<Font<'_>>() + 2 * std::mem::size_of::<usize>())
            })
            .ok_or("resident font cache allocation overflow")?,
    )
}

impl TexEngine<'_> {
    /// Snapshot a used font without changing selection, parameters, or sources.
    /// Validated metric tables and loaded font bytes retain shared ownership.
    pub fn font_snapshot(&self, id: u16) -> Option<TexFontSnapshot> {
        let value = self.fonts.fonts.get(usize::from(id))?;
        let path = self.fonts.face_paths[value.face].clone();
        let source = match &self.fonts.faces[value.face] {
            Face::Null => TexFontSource::Null,
            Face::Tfm(metrics) => TexFontSource::Metric {
                path: path.expect("TFM input retains its resource path"),
                metrics: metrics.clone(),
            },
            Face::Resident { data, bundled, .. } => TexFontSource::TrueType {
                path,
                data: if bundled.is_some() {
                    Rc::from(BUNDLED_FONT)
                } else {
                    Rc::clone(data)
                },
            },
        };
        Some(TexFontSnapshot {
            id,
            name: value.name.clone(),
            identifier: value.identifier.clone(),
            size_sp: value.size,
            design_size_sp: value.design_size,
            source,
        })
    }

    pub(super) fn register_font_primitives(&mut self) {
        for (name, command) in [
            ("font", Command::Font),
            ("textfont", Command::MathFamily(MathFontSize::Text)),
            ("scriptfont", Command::MathFamily(MathFontSize::Script)),
            (
                "scriptscriptfont",
                Command::MathFamily(MathFontSize::ScriptScript),
            ),
            ("fontdimen", Command::Fontdimen),
            ("fontname", Command::Fontname),
            ("fontcharwd", Command::Fontcharwd),
            ("fontcharht", Command::Fontcharht),
            ("fontchardp", Command::Fontchardp),
            ("fontcharic", Command::Fontcharic),
            ("hyphenchar", Command::Hyphenchar),
            ("skewchar", Command::Skewchar),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Font(command)),
            );
        }
        let id = self.intern("nullfont");
        self.bindings.insert(Key::Control(id), Meaning::Font(0));
    }
    /// Configure the resident article/math face. This does not reinterpret TFM character codes.
    pub(crate) fn configure_resident_font(
        &mut self,
        font: &Font<'_>,
        size: i64,
    ) -> Result<(), CompileError> {
        if self.fonts.resident.is_some() {
            return Ok(());
        }
        let bundled = std::ptr::eq(font.data().as_ptr(), BUNDLED_FONT.as_ptr())
            && font.data().len() == BUNDLED_FONT.len();
        let face = self.fonts.faces.len();
        self.fonts.faces.push(Face::Resident {
            data: if bundled {
                Rc::from([])
            } else {
                Rc::from(font.data())
            },
            bundled: if bundled {
                Some(Rc::new(
                    Font::parse(BUNDLED_FONT)
                        .map_err(|e| self.source_map.error(self.font_origin(), e))?,
                ))
            } else {
                None
            },
            glyphs: RefCell::new(HashMap::new()),
            units: font.units_per_em(),
            x_height: font.x_height(),
            space: font.glyph(' ').map_or(0, |g| g.advance),
        });
        self.fonts.face_paths.push(None);
        self.fonts.resident = Some(face);
        self.fonts.face_ids.insert("latech-serif".into(), face);
        let id = self.font_instance(
            face,
            size,
            "latech-serif".into(),
            "latech-serif".into(),
            true,
            self.font_origin(),
        )?;
        self.fonts.current = id;
        self.fonts.initialized = true;
        self.sync_font_measurements();
        Ok(())
    }
    fn font_origin(&self) -> Origin {
        Origin {
            span: crate::Span {
                start: self.source_base + self.cursor,
                end: self.source_base + self.cursor,
            },
            expansion: None,
        }
    }
    fn font_instance(
        &mut self,
        face: usize,
        size: i64,
        name: String,
        identifier: String,
        frontend: bool,
        origin: Origin,
    ) -> Result<u16, CompileError> {
        if !(1..=MAX_FONT_SIZE).contains(&size) {
            return Err(self.source_map.error(origin, FONT_SIZE_ERROR));
        }
        let identity = font_name_without_extension(&name);
        let stem = identity.rsplit(['/', '\\']).next().unwrap_or(identity);
        let cache_key = (face, size, frontend, identity.to_owned());
        if let Some(id) = self.fonts.font_ids.get(&cache_key) {
            return Ok(*id);
        }
        let display_name = stem.to_owned();
        if self.fonts.fonts.len() >= MAX_FONTS {
            return Err(self
                .source_map
                .error(origin, "font instance limit of 1024 exceeded"));
        }
        let (parameters, scaled, design_size) = match &self.fonts.faces[face] {
            Face::Null => (vec![0; 7], None, 0),
            Face::Tfm(tfm) => {
                let scaled = tfm
                    .scaled(size)
                    .map_err(|e| self.source_map.error(origin, e))?;
                let count = tfm.parameters_fix().len().max(7);
                let params = (1..=count)
                    .map(|n| scaled.fontdimen(n).unwrap_or(0))
                    .collect();
                (params, Some(Rc::new(scaled)), tfm.design_size_sp())
            }
            Face::Resident {
                units,
                x_height,
                space,
                ..
            } => {
                let width = (size as f64 * f64::from(*space) / f64::from(*units)).round() as i64;
                let ex = x_height.map_or(0, |h| {
                    (size as f64 * f64::from(h) / f64::from(*units)).round() as i64
                });
                (
                    vec![0, width, width / 2, width / 3, ex, size, width / 3],
                    None,
                    10 * UNITY,
                )
            }
        };
        if parameters.len() > MAX_PARAMETER_SLOTS.saturating_sub(self.fonts.parameter_slots) {
            return Err(self
                .source_map
                .error(origin, "font parameter storage budget exceeded"));
        }
        self.fonts.parameter_slots += parameters.len();
        let id = self.fonts.fonts.len() as u16;
        self.fonts.fonts.push(Instance {
            face,
            name: display_name,
            identifier,
            size,
            design_size,
            parameters: Rc::new(parameters),
            scaled,
            hyphenchar: self.integer_parameters[3],
            skewchar: self.integer_parameters[4],
            microtype: Microtype::default(),
            frontend,
        });
        self.fonts.font_ids.insert(cache_key, id);
        Ok(id)
    }
    pub(super) fn font_meaning(&self, kind: TexTokenKind) -> Option<u16> {
        match kind {
            TexTokenKind::Font(id) => Some(id),
            TexTokenKind::Control(id) => match self.bindings.get(&Key::Control(id)) {
                Some(Meaning::Font(id)) => Some(*id),
                _ => None,
            },
            TexTokenKind::Active(c) => match self.bindings.get(&Key::Active(c)) {
                Some(Meaning::Font(id)) => Some(*id),
                _ => None,
            },
            _ => None,
        }
    }
    pub(super) fn read_font_identity(&mut self, origin: Origin) -> Result<u16, CompileError> {
        let reference = self.read_font_reference(origin)?;
        self.resolve_font_reference(reference)
    }

    pub(super) fn read_pdf_font_identity(
        &mut self,
        command: &str,
        origin: Origin,
    ) -> Result<u16, CompileError> {
        self.check_pdf_output(command, origin)?;
        let id = self.read_font_identity(origin)?;
        if id == 0 {
            return Err(self
                .source_map
                .error(origin, format!(r"\{command}: invalid font identifier")));
        }
        Ok(id)
    }

    pub(super) fn read_font_reference(
        &mut self,
        origin: Origin,
    ) -> Result<FontReference, CompileError> {
        let token = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "Missing font identifier"))?;
        if let Some(reference) = self.font_reference(token) {
            return Ok(reference);
        }
        let Some(recovery) = self.runtime.active_error_recovery() else {
            return Err(self
                .source_map
                .error(token.origin, "Missing font identifier"));
        };
        self.unread(token);
        self.diagnostic_frame = None;
        self.report_missing_font_identifier(recovery, token.origin)?;
        Ok(FontReference::Id(0))
    }

    /// The scan_font_ident cases are also internal font values for \the and
    /// \showthe. Family references scan an integer, never select a text font.
    pub(super) fn font_identity_value(
        &mut self,
        token: TexToken,
    ) -> Result<Option<u16>, CompileError> {
        self.font_reference(token)
            .map(|reference| self.resolve_font_reference(reference))
            .transpose()
    }

    fn font_reference(&self, token: TexToken) -> Option<FontReference> {
        if let Some(id) = self.font_meaning(token.kind) {
            return Some(FontReference::Id(id));
        }
        match self.primitive_meaning(token.kind) {
            Some(Primitive::Font(Command::Font)) => Some(FontReference::Id(self.fonts.current)),
            Some(Primitive::Font(Command::MathFamily(size))) => {
                Some(FontReference::Family(size, token.origin))
            }
            _ => None,
        }
    }

    fn resolve_font_reference(&mut self, reference: FontReference) -> Result<u16, CompileError> {
        match reference {
            FontReference::Id(id) => Ok(id),
            FontReference::Family(size, origin) => {
                let family = self.read_math_font_family(origin)?;
                Ok(self.source_math_family_font(family, size))
            }
        }
    }

    fn read_math_font_family(&mut self, origin: Origin) -> Result<u8, CompileError> {
        let value = self.scan_integer(origin, super::MissingNumber::Recover)?;
        self.checked_math_font_family(value, origin)
    }

    pub(super) fn checked_math_font_family(
        &mut self,
        value: i64,
        origin: Origin,
    ) -> Result<u8, CompileError> {
        if (0..16).contains(&value) {
            return Ok(value as u8);
        }
        self.recover_integer_range_error(IntegerRangeError::MathFontFamily(value), origin)?;
        Ok(0)
    }

    /// Fetch a source font ID for a validated four-bit family number.
    pub(super) fn source_math_family_font(&self, family: u8, size: MathFontSize) -> u16 {
        self.fonts.math_families[size as usize][usize::from(family)]
    }

    pub(super) fn restore_math_family_font(&mut self, family: u8, size: MathFontSize, id: u16) {
        self.fonts.math_families[size as usize][usize::from(family)] = id;
    }

    fn assign_math_family_font(
        &mut self,
        family: u8,
        size: MathFontSize,
        id: u16,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.assign_equivalent(
            SavedKey::MathFamilyFont(family, size),
            global,
            origin,
            id,
            |engine, &id| {
                let previous = engine.source_math_family_font(family, size);
                (
                    SavedValue::MathFamilyFont(family, size, previous),
                    previous != id,
                )
            },
            |engine, id| engine.restore_math_family_font(family, size, id),
        )
    }
    pub(super) fn select_font(
        &mut self,
        id: u16,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.set_current_font(id, global, origin)?;
        self.fonts.initialized = true;
        self.sync_font_measurements();
        if self.runtime.native_bootstrap && !self.in_box_builder() {
            self.fonts.output.push_back((id, global));
            self.queue_frontend_token("latech@fontoutput", origin)?;
        }
        Ok(())
    }
    pub(super) fn sync_font_measurements(&mut self) {
        let font = &self.fonts.fonts[usize::from(self.fonts.current)];
        self.measurements.em = font.parameters.get(5).copied().unwrap_or(0);
        self.measurements.ex = font.parameters.get(4).copied().unwrap_or(0);
        self.measurements.ex_known = !matches!(
            &self.fonts.faces[font.face],
            Face::Resident { x_height: None, .. }
        );
    }
    pub(super) fn resize_frontend_font(
        &mut self,
        size: i64,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if !self.fonts.fonts[usize::from(self.fonts.current)].frontend {
            return Ok(());
        }
        let Some(face) = self.fonts.resident else {
            return Ok(());
        };
        let id = self.font_instance(
            face,
            size,
            "latech-serif".into(),
            "latech-serif".into(),
            true,
            origin,
        )?;
        self.set_current_font(id, self.effective_global(false), origin)
    }
    fn set_current_font(
        &mut self,
        id: u16,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.assign_equivalent(
            SavedKey::Font,
            global,
            origin,
            id,
            |engine, &id| {
                let previous = engine.fonts.current;
                (SavedValue::Font(previous), previous != id)
            },
            |engine, id| engine.fonts.current = id,
        )
    }
    pub(crate) fn selected_font_size(&self) -> i64 {
        self.fonts.fonts[usize::from(self.fonts.current)].size
    }
    pub(crate) fn selected_font_identity(&self) -> u16 {
        self.fonts.current
    }
    pub(crate) fn take_font_output(&mut self) -> Option<(u16, bool)> {
        self.fonts.output.pop_front()
    }
    pub(crate) fn frontend_manages_font(&self) -> bool {
        self.fonts.fonts[usize::from(self.fonts.current)].frontend
    }
    pub(crate) fn validate_resident_paint(
        &self,
        font_id: u16,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let font = &self.fonts.fonts[usize::from(font_id)];
        if font.face == 0 {
            return Ok(false);
        }
        if Some(font.face) != self.fonts.resident {
            return Err(self.source_map.error(origin,format!("font {:?} has metrics, but its visual face is not available to the current PDF renderer",font.name)));
        }
        Ok(true)
    }
    pub(super) fn font_identifier(&self, id: u16) -> &str {
        &self.fonts.fonts[usize::from(id)].identifier
    }
    pub(super) fn source_font_name(&self, id: u16) -> &str {
        &self.fonts.fonts[usize::from(id)].name
    }
    pub(super) fn font_description(&self, id: u16) -> String {
        let font = &self.fonts.fonts[usize::from(id)];
        if font.size == font.design_size || id == 0 {
            font.name.clone()
        } else {
            format!(
                "{} at {}pt",
                font.name,
                super::dimensions::print_scaled(font.size)
            )
        }
    }
    fn scan_font_filename(&mut self, origin: Origin) -> Result<String, CompileError> {
        let first = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing font filename"))?;
        let braced = matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup));
        let quoted = matches!(first.kind, TexTokenKind::Character('"', CatCode::Other));
        if !braced && !quoted {
            self.unread(first);
        }
        let mut name = String::new();
        loop {
            let Some((token, _)) = self.next_expanded_token()? else {
                if braced || quoted {
                    return Err(self.source_map.error(origin, "unclosed font filename"));
                }
                break;
            };
            match token.kind {
                TexTokenKind::Character(_, CatCode::EndGroup) if braced => break,
                TexTokenKind::Character('"', CatCode::Other) if quoted => break,
                TexTokenKind::Space if !braced && !quoted => break,
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => name.push(c),
                TexTokenKind::Space => name.push(' '),
                _ if !braced && !quoted => {
                    self.unread(token);
                    break;
                }
                _ => {
                    return Err(self.source_map.error(
                        token.origin,
                        "font filename must expand to literal characters",
                    ));
                }
            }
            if name.len() > 4096 {
                return Err(self
                    .source_map
                    .error(origin, "font filename length exceeds 4096 bytes"));
            }
        }
        if name.is_empty() || name.contains('\0') {
            return Err(self
                .source_map
                .error(origin, "font filename must be nonempty and contain no NUL"));
        }
        self.host_filename(name, origin)
    }
    fn scan_font_size(&mut self, resident: bool, origin: Origin) -> Result<FontSize, CompileError> {
        if self.measurement_keyword("at", origin)? {
            let at = self.read_dimension(origin)?;
            if (1..=MAX_FONT_SIZE).contains(&at) {
                return Ok(FontSize::At(at));
            }
            if !resident && let Some(recovery) = self.runtime.active_error_recovery() {
                self.report_improper_font_at_size(at, recovery, origin)?;
                return Ok(FontSize::At(10 * UNITY));
            }
            return Err(self.source_map.error(origin, FONT_SIZE_ERROR));
        }
        let scale = if self.measurement_keyword("scaled", origin)? {
            self.scan_integer(origin, super::MissingNumber::Recover)?
        } else {
            1000
        };
        if (1..=32768).contains(&scale) {
            Ok(FontSize::Scaled(scale))
        } else {
            self.recover_integer_range_error(IntegerRangeError::FontScale(scale), origin)?;
            Ok(FontSize::Scaled(1000))
        }
    }

    fn load_font_face(
        &mut self,
        name: &str,
        resident: bool,
        size: FontSize,
        parent: usize,
        origin: Origin,
    ) -> Result<FontFaceLoad, CompileError> {
        let metric_recovery = if resident {
            None
        } else {
            self.runtime.active_error_recovery()
        };
        let known = self.fonts.face_ids.get(name).copied();
        let mut parsed = None;
        let id = if let Some(id) = known {
            id
        } else {
            let requested = if resident {
                name.to_owned()
            } else {
                format!("{}.tfm", font_name_without_extension(name))
            };
            let parent = self.source_map.sources[parent].path.clone();
            let provider = self.provider.as_mut().ok_or_else(|| {
                self.source_map
                    .error(origin, "font file loading requires an input provider")
            })?;
            let data = if let Some(recovery) = metric_recovery {
                let Some(data) = provider
                    .try_load_binary(&parent, &requested)
                    .map_err(|error| self.source_map.error(origin, error))?
                else {
                    return Ok(FontFaceLoad::Unavailable {
                        reason: FontMetricError::Missing,
                        recovery,
                    });
                };
                data
            } else {
                provider
                    .load_binary(&parent, &requested)
                    .map_err(|error| self.source_map.error(origin, error))?
            };

            if let Some(id) = self.fonts.face_ids.get(&data.path).copied() {
                id
            } else {
                if data.data.len() > super::MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
                    return Err(self
                        .source_map
                        .error(origin, "binary font input byte budget exceeded"));
                }
                if self.fonts.faces.len() >= MAX_FONTS {
                    return Err(self.source_map.error(origin, "font face limit exceeded"));
                }
                self.input_bytes += data.data.len();
                self.source_map.binary_sources.push(BinarySource {
                    path: data.path.clone(),
                    byte_len: data.data.len(),
                    loaded_from: origin,
                });
                let face = if resident {
                    let font = Font::parse(&data.data)
                        .map_err(|error| self.source_map.error(origin, error))?;
                    Face::Resident {
                        units: font.units_per_em(),
                        x_height: font.x_height(),
                        space: font.glyph(' ').map_or(0, |glyph| glyph.advance),
                        data: Rc::clone(&data.data),
                        bundled: None,
                        glyphs: RefCell::new(HashMap::new()),
                    }
                } else {
                    match Tfm::parse(&data.data) {
                        Ok(tfm) => Face::Tfm(tfm),
                        Err(error) => {
                            let Some(recovery) = metric_recovery else {
                                return Err(self.source_map.error(origin, error));
                            };
                            return Ok(FontFaceLoad::Unavailable {
                                reason: FontMetricError::Malformed,
                                recovery,
                            });
                        }
                    }
                };
                parsed = Some((data.path, face));
                self.fonts.faces.len()
            }
        };
        if let Some(recovery) = metric_recovery {
            let face = match &parsed {
                Some((_, face)) => face,
                None => &self.fonts.faces[id],
            };
            if let Face::Tfm(tfm) = face {
                let size = size.resolve(tfm.design_size_sp());
                if (1..=MAX_FONT_SIZE).contains(&size) && !tfm.zero_metrics_at_size(size) {
                    return Ok(FontFaceLoad::Unavailable {
                        reason: FontMetricError::Malformed,
                        recovery,
                    });
                }
            }
        }
        if let Some((path, face)) = parsed {
            self.fonts.faces.push(face);
            self.fonts.face_paths.push(Some(path.clone()));
            self.fonts.face_ids.insert(path, id);
        }
        if known.is_none() {
            self.fonts.face_ids.insert(name.to_owned(), id);
        }
        Ok(FontFaceLoad::Loaded(id))
    }
    pub(super) fn execute_font(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        match command {
            Command::MathFamily(size) => {
                let family = self.read_math_font_family(origin)?;
                self.consume_optional_equals()?;
                let id = self.read_font_identity(origin)?;
                self.assign_math_family_font(family, size, id, global, origin)
            }
            Command::Font => {
                let target = self.next_nonspace_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing font definition target")
                })?;
                let key = self.definition_key(target, "font definition")?;
                // TeX binds the target to nullfont while it scans the filename
                // and size, so recursive use cannot expand its old meaning.
                self.assign_meaning(key, Meaning::Font(0), global, origin)?;
                let identifier = match key {
                    Key::Control(id) if self.name(id).is_empty() => "FONT".into(),
                    Key::Control(id) => self.name(id).to_owned(),
                    Key::Active(c) => format!("FONT{c}"),
                };
                self.consume_optional_equals()?;
                let name = self.scan_filename(|engine| engine.scan_font_filename(origin))?;
                let parent = self.physical_source_index();
                let resident = name.to_ascii_lowercase().ends_with(".ttf");
                let size = self.scan_filename(|engine| engine.scan_font_size(resident, origin))?;
                let id = match self.load_font_face(&name, resident, size, parent, origin)? {
                    FontFaceLoad::Loaded(face) => {
                        let design = match &self.fonts.faces[face] {
                            Face::Tfm(tfm) => tfm.design_size_sp(),
                            _ => 10 * UNITY,
                        };
                        self.font_instance(
                            face,
                            size.resolve(design),
                            name,
                            identifier.clone(),
                            false,
                            origin,
                        )?
                    }
                    FontFaceLoad::Unavailable { reason, recovery } => {
                        let mut specification = String::new();
                        self.append_write_token(&mut specification, key.token(), false, false);
                        specification.push('=');
                        specification.push_str(font_name_without_extension(&name));
                        specification.push_str(&size.diagnostic_suffix());
                        self.report_font_metric_error(specification, reason, recovery, origin)?;
                        0
                    }
                };
                self.fonts.fonts[usize::from(id)].identifier = identifier;
                self.assign_meaning(key, Meaning::Font(id), global, origin)
            }
            Command::Fontdimen => {
                let number = self.scan_integer(origin, super::MissingNumber::Recover)?;
                let id = self.read_font_identity(origin)?;
                let parameter = self.checked_font_parameter(
                    id,
                    number,
                    origin,
                    "only the most recently loaded font can gain parameters",
                )?;
                self.consume_optional_equals()?;
                let value = self.read_dimension(origin)?;
                if let Some(slot) = parameter {
                    Rc::make_mut(&mut self.fonts.fonts[usize::from(id)].parameters)[slot] = value;
                    if self.fonts.current == id {
                        self.sync_font_measurements();
                    }
                }
                Ok(())
            }
            Command::Code(kind) => self.assign_font_code(kind, origin),
            Command::PdfFontExpand => self.set_font_expansion(origin),
            Command::Hyphenchar | Command::Skewchar => {
                let id = self.read_font_identity(origin)?;
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                let font = &mut self.fonts.fonts[usize::from(id)];
                if command == Command::Hyphenchar {
                    font.hyphenchar = value;
                } else {
                    font.skewchar = value;
                }
                Ok(())
            }
            Command::Fontname => Err(self.source_map.error(origin, "fontname is expandable")),
            Command::Fontcharwd
            | Command::Fontcharht
            | Command::Fontchardp
            | Command::Fontcharic => Err(self.source_map.error(
                origin,
                "font character dimension is a read-only internal value",
            )),
        }
    }
    pub(super) fn expand_fontname(&mut self, origin: Origin) -> Result<(), CompileError> {
        let id = self.read_font_identity(origin)?;
        let text = self.font_description(id);
        self.push_replay(
            self.input_mode
                .characters(&text)
                .map(|c| TexToken {
                    kind: if c == ' ' {
                        TexTokenKind::Space
                    } else {
                        TexTokenKind::Character(c, CatCode::Other)
                    },
                    origin,
                })
                .collect(),
            false,
            origin,
        )
    }
    pub(super) fn font_character_dimension(
        &mut self,
        id: u16,
        metric: super::indexed::FontMetric,
        index: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let code = self.font_character_code(index, origin)?;
        let dimensions = self
            .queried_font_metrics(id, origin)?
            .and_then(|metrics| metrics.character_dimensions(code))
            .unwrap_or([0; 4]);
        Ok(dimensions[metric as usize])
    }

    pub(super) fn font_parameter_value(
        &mut self,
        id: u16,
        number: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let parameter = self.checked_font_parameter(
            id,
            number,
            origin,
            "font does not have the requested parameter",
        )?;
        Ok(parameter.map_or(0, |slot| self.fonts.fonts[usize::from(id)].parameters[slot]))
    }

    fn checked_font_parameter(
        &mut self,
        id: u16,
        number: i64,
        origin: Origin,
        unavailable: &'static str,
    ) -> Result<Option<usize>, CompileError> {
        let index = usize::try_from(number).unwrap_or(0);
        let needs_extension = index > self.source_font_parameter_count(id);
        let cannot_extend = needs_extension && usize::from(id) + 1 != self.fonts.fonts.len();
        if (index == 0 || cannot_extend)
            && let Some(recovery) = self.runtime.active_error_recovery()
        {
            self.report_font_parameter_error(id, recovery, origin)?;
            return Ok(None);
        }
        if !(1..=MAX_PARAMETERS).contains(&index) {
            return Err(self.source_map.error(
                origin,
                format!("font parameter index must be 1..{MAX_PARAMETERS}"),
            ));
        }
        if cannot_extend {
            return Err(self.source_map.error(origin, unavailable));
        }
        if needs_extension {
            self.grow_font_parameters(id, index, origin)?;
        }
        Ok(Some(index - 1))
    }

    /// These e-TeX primitives use scan_font_ident then scan_char_num: font
    /// aliases/family values do not select a font, and character codes are
    /// strictly font-local bytes, including when a font has no such slot.
    fn font_character_code(&mut self, value: i64, origin: Origin) -> Result<u8, CompileError> {
        match u8::try_from(value) {
            Ok(code) => Ok(code),
            Err(_) if self.runtime.active_error_recovery().is_some() => {
                self.recover_integer_range_error(IntegerRangeError::Character(value), origin)?;
                Ok(0)
            }
            Err(_) => Err(self.source_map.error(
                origin,
                format!("Bad character code ({value}): font character code must be 0..255"),
            )),
        }
    }

    fn queried_font_metrics(
        &self,
        id: u16,
        origin: Origin,
    ) -> Result<Option<&ScaledTfm>, CompileError> {
        let font = &self.fonts.fonts[usize::from(id)];
        if matches!(self.fonts.faces[font.face], Face::Null) {
            Ok(None)
        } else {
            font.scaled.as_deref().map(Some).ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "e-TeX font character queries require a TFM source font or nullfont; resident-font queries are unsupported",
                )
            })
        }
    }

    pub(super) fn font_character_condition(
        &mut self,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let id = self.read_font_identity(origin)?;
        let index = self.scan_integer(origin, super::MissingNumber::Recover)?;
        let code = self.font_character_code(index, origin)?;
        Ok(self
            .queried_font_metrics(id, origin)?
            .is_some_and(|metrics| metrics.glyph(code).is_some()))
    }

    /// Current mutable font dimensions; unlike immutable TFM parameters these
    /// include subsequent \fontdimen assignments and parameter extensions.
    pub(super) fn source_font_parameter_count(&self, id: u16) -> usize {
        self.fonts.fonts[usize::from(id)].parameters.len()
    }

    /// A source math layout must require actual TFM metrics explicitly.
    pub(super) fn source_font_is_tfm(&self, id: u16) -> bool {
        self.fonts
            .fonts
            .get(usize::from(id))
            .is_some_and(|font| font.scaled.is_some())
    }

    /// Font dimensions use TeX's one-based indexing (for example, quad is 6).
    pub(super) fn source_font_parameter(&self, id: u16, index: usize) -> Option<i64> {
        let index = index.checked_sub(1)?;
        self.fonts.fonts[usize::from(id)]
            .parameters
            .get(index)
            .copied()
    }

    fn grow_font_parameters(
        &mut self,
        id: u16,
        index: usize,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let params = &mut self.fonts.fonts[usize::from(id)].parameters;
        let added = index - params.len();
        if added > MAX_PARAMETER_SLOTS.saturating_sub(self.fonts.parameter_slots) {
            return Err(self
                .source_map
                .error(origin, "font parameter storage budget exceeded"));
        }
        let params = Rc::make_mut(params);
        params.try_reserve(added).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate font parameter storage")
        })?;
        params.resize(index, 0);
        self.fonts.parameter_slots += added;
        Ok(())
    }
    pub(super) fn expand_font_value(&mut self, token: TexToken) -> Result<bool, CompileError> {
        let id = self.font_identity_value(token)?;
        if let Some(id) = id {
            self.push_replay(
                vec![TexToken {
                    kind: TexTokenKind::Font(id),
                    origin: token.origin,
                }],
                false,
                token.origin,
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub(super) fn box_font_space(&self) -> Glue {
        let params = &self.fonts.fonts[usize::from(self.fonts.current)].parameters;
        Glue {
            width: params.get(1).copied().unwrap_or(0),
            stretch: Flex {
                amount: params.get(2).copied().unwrap_or(0),
                order: 0,
            },
            shrink: Flex {
                amount: params.get(3).copied().unwrap_or(0),
                order: 0,
            },
        }
    }
    pub(super) fn box_font_extra_space(&self) -> i64 {
        self.fonts.fonts[usize::from(self.fonts.current)]
            .parameters
            .get(6)
            .copied()
            .unwrap_or(0)
    }
    pub(super) fn box_font_glyph(
        &mut self,
        character: char,
        origin: Origin,
    ) -> Result<Option<FontGlyph>, CompileError> {
        let id = self.fonts.current;
        let (status, size, metrics) = {
            let font = &self.fonts.fonts[usize::from(id)];
            match &self.fonts.faces[font.face] {
                Face::Null => (0, 0, None),
                Face::Tfm(_) => {
                    let code = u8::try_from(character as u32).map_err(|_| {
                        self.source_map.error(
                            origin,
                            "TFM character codes are font-local bytes, not Unicode scalars",
                        )
                    })?;
                    match font.scaled.as_ref().expect("TFM instance").glyph(code) {
                        Some(glyph) => (1, font.size, Some(glyph)),
                        None => (2, font.size, None),
                    }
                }
                Face::Resident { .. } => (4, 0, None),
            }
        };
        match status {
            1 => {
                let glyph = metrics.expect("TFM glyph metrics");
                Ok(Some(FontGlyph {
                    font: id,
                    expansion: 0,
                    character,
                    width: glyph.width_sp,
                    height: glyph.height_sp,
                    depth: glyph.depth_sp,
                    italic: glyph.italic_sp,
                    size,
                    origin,
                    components: GlyphComponents::None,
                    left_boundary_hit: false,
                    right_boundary_hit: false,
                }))
            }
            4 => self.font_glyph(id, character, origin).map(Some),
            _ => {
                self.report_missing_character(id, character, origin)?;
                Ok(None)
            }
        }
    }
    pub(crate) fn font_character_present(
        &mut self,
        id: u16,
        character: char,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let font = &self.fonts.fonts[usize::from(id)];
        let present = match &self.fonts.faces[font.face] {
            Face::Null => false,
            Face::Tfm(_) => {
                let code = u8::try_from(character as u32).map_err(|_| {
                    self.source_map.error(
                        origin,
                        "TFM character codes are font-local bytes, not Unicode scalars",
                    )
                })?;
                font.scaled.as_ref().expect("TFM instance").has_glyph(code)
            }
            Face::Resident { .. } => true,
        };
        if !present {
            self.report_missing_character(id, character, origin)?;
        }
        Ok(present)
    }
    pub(super) fn source_font_hyphen_char(&self, id: u16) -> i64 {
        self.fonts
            .fonts
            .get(usize::from(id))
            .map_or(-1, |font| font.hyphenchar)
    }

    pub(super) fn source_font_skew_char(&self, id: u16) -> i64 {
        self.fonts
            .fonts
            .get(usize::from(id))
            .map_or(-1, |font| font.skewchar)
    }

    pub(super) fn source_font_boundary_char(&self, id: u16) -> Option<u8> {
        self.fonts
            .fonts
            .get(usize::from(id))?
            .scaled
            .as_ref()?
            .tfm()
            .boundary_char()
    }

    pub(super) fn source_font_has_left_boundary(&self, id: u16) -> bool {
        self.fonts
            .fonts
            .get(usize::from(id))
            .and_then(|font| font.scaled.as_ref())
            .is_some_and(|font| font.tfm().boundary_program().is_some())
    }

    pub(super) fn source_font_reconstitution_pair(
        &self,
        id: u16,
        left: u16,
        right: u16,
        budget: &mut usize,
        origin: Origin,
        budget_error: &'static str,
    ) -> Result<Option<(crate::TfmLigKernStep, i64)>, CompileError> {
        if *budget == 0 {
            return Err(self.source_map.error(origin, budget_error));
        }
        let Some(font) = self
            .fonts
            .fonts
            .get(usize::from(id))
            .and_then(|font| font.scaled.as_ref())
        else {
            return Ok(None);
        };
        self.reconstitution_pair_tfm(font, left, right, budget, origin, budget_error)
    }

    #[allow(clippy::too_many_arguments)]
    fn reconstitution_pair_tfm(
        &self,
        font: &ScaledTfm,
        left: u16,
        right: u16,
        budget: &mut usize,
        origin: Origin,
        budget_error: &'static str,
    ) -> Result<Option<(crate::TfmLigKernStep, i64)>, CompileError> {
        let tfm = font.tfm();
        let start = if left == 256 {
            tfm.boundary_program()
        } else {
            u8::try_from(left)
                .ok()
                .and_then(|code| font.lig_kern_start_tag(code))
        };
        let (Some(start), Ok(right)) = (start, u8::try_from(right)) else {
            return Ok(None);
        };
        let mut index = usize::from(start);
        let mut initial = left != 256;
        let lig_kern = tfm.lig_kern();
        loop {
            if *budget == 0 {
                return Err(self.source_map.error(origin, budget_error));
            }
            *budget -= 1;
            let Some(&step) = lig_kern.get(index) else {
                return Ok(None);
            };
            if initial && step.skip > 128 {
                initial = false;
                index = usize::from(step.op) * 256 + usize::from(step.remainder);
                continue;
            }
            initial = false;
            if step.skip <= 128 && step.next_char == right {
                let kern = if step.op >= 128 {
                    font.kern_sp(usize::from(step.op - 128) * 256 + usize::from(step.remainder))
                        .expect("validated font kern reference")
                } else {
                    0
                };
                return Ok(Some((step, kern)));
            }
            let Some(next) = step.next_step(index) else {
                return Ok(None);
            };
            index = next;
        }
    }

    pub(super) fn source_font_has_character(&self, id: u16, character: char) -> bool {
        let Some(font) = self.fonts.fonts.get(usize::from(id)) else {
            return false;
        };
        match &self.fonts.faces[font.face] {
            Face::Null => false,
            Face::Tfm(_) => u8::try_from(character as u32)
                .ok()
                .is_some_and(|code| font.scaled.as_ref().expect("TFM instance").has_glyph(code)),
            Face::Resident { data, bundled, .. } => {
                if let Some(face) = bundled {
                    face.glyph(character).is_some()
                } else {
                    Font::parse(data)
                        .ok()
                        .is_some_and(|face| face.glyph(character).is_some())
                }
            }
        }
    }

    pub(super) fn source_font_hyphen_glyph(
        &mut self,
        id: u16,
        origin: Origin,
        missing: impl FnOnce(&mut Self, u16, char, Origin) -> Result<(), CompileError>,
    ) -> Result<Option<FontGlyph>, CompileError> {
        let Ok(code) = u8::try_from(self.source_font_hyphen_char(id)) else {
            return Ok(None);
        };
        let character = char::from(code);
        if !self.source_font_has_character(id, character) {
            missing(self, id, character, origin)?;
            return Ok(None);
        }
        self.font_glyph(id, character, origin).map(Some)
    }
}

// Ligatures keep a forest of consumed source components while the
// machine is running. Flattening after every instruction would copy a
// growing prefix quadratically for a perfectly finite a+a -> a chain.
// The final surviving ligatures alone materialize their component lists.
enum ComponentKind {
    Source(usize),
    Join(usize, usize),
}
struct Components {
    kind: ComponentKind,
    first: Origin,
    start: usize,
    end: usize,
    uniform_expansion: bool,
    last: usize,
}
impl Components {
    fn origin(&self, sources: &crate::SourceMap) -> Origin {
        let mut origin = self.first;
        if self.uniform_expansion {
            let span = crate::Span {
                start: self.start,
                end: self.end,
            };
            // A word can continue through an input-file boundary.
            // Retain its first physical origin rather than inventing
            // a range spanning two immutable source snapshots.
            if sources.locate(span).is_some() {
                origin.span = span;
            }
        }
        origin
    }
}
enum Slot {
    Boundary,
    Glyph {
        value: FontGlyph,
        components: Option<usize>,
        ligature: bool,
        /// An inserted right ligature is still on TeX's lig_stack.
        pending: bool,
    },
    Kern(i64, Origin),
    Disc(Origin),
}

#[derive(Default)]
pub(super) struct WordScratch {
    components: Vec<Components>,
    slots: Vec<Slot>,
    pending: Vec<usize>,
    originals: Vec<FontGlyph>,
    pub(super) output: Vec<super::boxes::BoxNode>,
}

impl Clone for WordScratch {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl WordScratch {
    pub(super) fn clear(&mut self) {
        use super::boxes::clear_word_buffer;
        clear_word_buffer(&mut self.components);
        clear_word_buffer(&mut self.slots);
        clear_word_buffer(&mut self.pending);
        clear_word_buffer(&mut self.originals);
        clear_word_buffer(&mut self.output);
    }
}

impl TexEngine<'_> {
    pub(super) fn box_shape_word(
        &self,
        word: &mut Vec<FontGlyph>,
        scratch: &mut WordScratch,
        left_boundary: bool,
        right_boundary: bool,
    ) -> Result<(), CompileError> {
        use super::boxes::BoxNode;
        use crate::TfmLigKernOperation;
        let Some(first) = word.first() else {
            return Ok(());
        };
        let WordScratch {
            components,
            slots,
            pending,
            originals,
            output,
        } = scratch;
        let font = &self.fonts.fonts[usize::from(first.font)];
        let automatic_disc = self.in_source_paragraph();
        let hyphen = u8::try_from(font.hyphenchar).ok().map(char::from);
        let Some(tfm) = &font.scaled else {
            for glyph in word.drain(..) {
                let origin = glyph.origin;
                let disc = automatic_disc && Some(glyph.character) == hyphen;
                output.try_reserve(1 + usize::from(disc)).map_err(|_| {
                    self.source_map
                        .error(origin, "could not allocate shaped word")
                })?;
                output.push(BoxNode::Glyph(glyph));
                if disc {
                    output.push(BoxNode::Discretionary {
                        pre: Rc::from([]),
                        post: Rc::from([]),
                        replace: Rc::from([]),
                        origin,
                    });
                }
            }
            return Ok(());
        };
        components.try_reserve(word.len()).map_err(|_| {
            self.source_map.error(
                first.origin,
                "could not allocate ligature source components",
            )
        })?;
        slots.try_reserve(word.len() + 2).map_err(|_| {
            self.source_map
                .error(first.origin, "could not allocate font ligature slots")
        })?;
        if left_boundary {
            slots.push(Slot::Boundary);
        }
        for (source, glyph) in word.iter().enumerate() {
            let parts = glyph.ligature_components();
            let originals = parts.unwrap_or(std::slice::from_ref(glyph));
            let root = originals.first().map(|first| {
                let index = components.len();
                components.push(Components {
                    kind: ComponentKind::Source(source),
                    first: first.origin,
                    start: originals
                        .iter()
                        .map(|part| part.origin.span.start)
                        .min()
                        .unwrap(),
                    end: originals
                        .iter()
                        .map(|part| part.origin.span.end)
                        .max()
                        .unwrap(),
                    uniform_expansion: originals
                        .iter()
                        .all(|part| part.origin.expansion == first.origin.expansion),
                    last: source,
                });
                index
            });
            slots.push(Slot::Glyph {
                value: glyph.clone(),
                components: root,
                ligature: parts.is_some(),
                pending: false,
            });
        }
        if right_boundary {
            slots.push(Slot::Boundary);
        }
        // This is TeX's wrapup operation: use the last consumed source
        // character before the finished ligature is packed, then append the
        // empty discretionary after that glyph and before any font kern.
        let wrapup = |slots: &mut Vec<Slot>,
                      components: &[Components],
                      index: usize,
                      left_hit: &mut bool,
                      right_hit: &mut bool|
         -> Result<usize, CompileError> {
            let stack_nonempty = matches!(
                slots.get(index + 1),
                Some(Slot::Glyph { pending: true, .. })
            );
            if let Some(Slot::Glyph {
                value,
                ligature: true,
                ..
            }) = slots.get_mut(index)
            {
                value.left_boundary_hit |= *left_hit;
                *left_hit = false;
                if !stack_nonempty {
                    value.right_boundary_hit |= *right_hit;
                    *right_hit = false;
                }
            }
            if !automatic_disc {
                return Ok(0);
            }
            let consumed = match slots.get(index) {
                Some(Slot::Glyph {
                    components: Some(root),
                    ..
                }) => {
                    let glyph = &word[components[*root].last];
                    glyph
                        .ligature_components()
                        .map_or(Some(glyph), |parts| parts.last())
                }
                _ => None,
            };
            let Some(consumed) = consumed.filter(|glyph| Some(glyph.character) == hyphen) else {
                return Ok(0);
            };
            let origin = consumed.origin;
            if matches!(slots.get(index + 1), Some(Slot::Disc(_))) {
                return Ok(0);
            }
            if slots.len() >= 131_072 {
                return Err(self
                    .source_map
                    .error(origin, "font ligature machine node limit exceeded"));
            }
            slots.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate automatic discretionary")
            })?;
            slots.insert(index + 1, Slot::Disc(origin));
            Ok(1)
        };
        let mut cursor = 0_usize;
        let mut work = 0_usize;
        let mut instruction_budget = 2_000_000usize;
        let mut left_hit = false;
        let mut right_hit = false;
        while cursor + 1 < slots.len() {
            work += 1;
            if work > 262_144 || slots.len() > 131_072 {
                return Err(self
                    .source_map
                    .error(first.origin, "font ligature machine work limit exceeded"));
            }
            let code = |slot: &Slot| match slot {
                Slot::Glyph { value, .. } => Some(value.character as u8),
                _ => None,
            };
            if matches!(slots[cursor], Slot::Kern(..) | Slot::Disc(_))
                || matches!(slots[cursor + 1], Slot::Kern(..) | Slot::Disc(_))
            {
                cursor += 1;
                continue;
            }
            // A real missing right glyph never enters main_control's pair
            // program. An implicit boundary is allowed to use a missing code.
            let right = match &slots[cursor + 1] {
                Slot::Boundary => tfm.tfm().boundary_char(),
                slot => code(slot).filter(|&code| tfm.has_glyph(code)),
            };
            let instruction = if let Some(right) = right {
                self.reconstitution_pair_tfm(
                    tfm,
                    code(&slots[cursor]).map_or(256, u16::from),
                    u16::from(right),
                    &mut instruction_budget,
                    first.origin,
                    "font ligature machine instruction-work limit exceeded",
                )?
                .map(|(step, _)| step)
            } else {
                None
            };
            match instruction.map(|step| step.operation()) {
                Some(TfmLigKernOperation::Kern { index }) => {
                    let amount = tfm
                        .kern_sp(usize::from(index))
                        .expect("validated kern reference");
                    let origin = match &slots[cursor] {
                        Slot::Glyph { value, .. } => value.origin,
                        _ => first.origin,
                    };
                    let inserted =
                        wrapup(slots, components, cursor, &mut left_hit, &mut right_hit)?;
                    slots.try_reserve(1).map_err(|_| {
                        self.source_map
                            .error(origin, "could not allocate font ligature slots")
                    })?;
                    slots.insert(cursor + 1 + inserted, Slot::Kern(amount, origin));
                    cursor += 2 + inserted;
                }
                Some(TfmLigKernOperation::Ligature {
                    code,
                    keep_left,
                    keep_right,
                    pass_over,
                }) => {
                    if matches!(slots[cursor], Slot::Boundary) {
                        left_hit = true;
                    }
                    if matches!(slots[cursor + 1], Slot::Boundary) {
                        right_hit = true;
                    }
                    let root = |index, retained| {
                        if retained {
                            None
                        } else {
                            match &slots[index] {
                                Slot::Glyph { components, .. } => *components,
                                _ => None,
                            }
                        }
                    };
                    let root = match (root(cursor, keep_left), root(cursor + 1, keep_right)) {
                        (None, other) | (other, None) => other,
                        (Some(left), Some(right)) => {
                            let left_parts = &components[left];
                            let right_parts = &components[right];
                            let joined = Components {
                                kind: ComponentKind::Join(left, right),
                                first: left_parts.first,
                                start: left_parts.start.min(right_parts.start),
                                end: left_parts.end.max(right_parts.end),
                                uniform_expansion: left_parts.uniform_expansion
                                    && right_parts.uniform_expansion
                                    && left_parts.first.expansion == right_parts.first.expansion,
                                last: right_parts.last,
                            };
                            let index = components.len();
                            components.try_reserve(1).map_err(|_| {
                                self.source_map.error(
                                    first.origin,
                                    "could not allocate ligature source components",
                                )
                            })?;
                            components.push(joined);
                            Some(index)
                        }
                    };
                    let origin = root.map_or(first.origin, |index| {
                        components[index].origin(&self.source_map)
                    });
                    let glyph = Slot::Glyph {
                        value: self.font_glyph(first.font, char::from(code), origin)?,
                        components: root,
                        ligature: true,
                        pending: keep_left,
                    };
                    if !keep_right {
                        slots.remove(cursor + 1);
                    }
                    if keep_left {
                        slots.try_reserve(1).map_err(|_| {
                            self.source_map
                                .error(origin, "could not allocate font ligature slots")
                        })?;
                        slots.insert(cursor + 1, glyph);
                    } else {
                        slots[cursor] = glyph;
                    }
                    for _ in 0..pass_over {
                        if cursor >= slots.len() {
                            break;
                        }
                        let inserted =
                            wrapup(slots, components, cursor, &mut left_hit, &mut right_hit)?;
                        cursor += 1 + inserted;
                    }
                }
                _ => {
                    let inserted =
                        wrapup(slots, components, cursor, &mut left_hit, &mut right_hit)?;
                    cursor += 1 + inserted;
                }
            }
        }
        if cursor < slots.len() {
            wrapup(slots, components, cursor, &mut left_hit, &mut right_hit)?;
        }
        output.try_reserve(slots.len()).map_err(|_| {
            self.source_map
                .error(first.origin, "could not allocate shaped word")
        })?;
        for slot in slots.drain(..) {
            output.push(match slot {
                Slot::Glyph {
                    mut value,
                    components: root,
                    ligature,
                    ..
                } => {
                    if ligature {
                        let allocation = |_| {
                            self.source_map.error(
                                first.origin,
                                "could not allocate ligature source components",
                            )
                        };
                        if let Some(root) = root {
                            pending.try_reserve(1).map_err(allocation)?;
                            pending.push(root);
                        }
                        while let Some(index) = pending.pop() {
                            match components[index].kind {
                                ComponentKind::Source(source) => {
                                    let glyph = &word[source];
                                    let parts = glyph
                                        .ligature_components()
                                        .unwrap_or(std::slice::from_ref(glyph));
                                    originals.try_reserve(parts.len()).map_err(allocation)?;
                                    originals.extend_from_slice(parts);
                                }
                                ComponentKind::Join(left, right) => {
                                    pending.try_reserve(2).map_err(allocation)?;
                                    pending.push(right);
                                    pending.push(left);
                                }
                            }
                        }
                        value.components = GlyphComponents::Ligature(originals.drain(..).collect());
                    }
                    BoxNode::Glyph(value)
                }
                Slot::Kern(width, origin) => BoxNode::Kern {
                    width,
                    kind: KernKind::Normal,
                    origin,
                },
                Slot::Disc(origin) => BoxNode::Discretionary {
                    pre: Rc::from([]),
                    post: Rc::from([]),
                    replace: Rc::from([]),
                    origin,
                },
                Slot::Boundary => continue,
            });
        }
        Ok(())
    }

    pub(super) fn font_glyph(
        &self,
        id: u16,
        character: char,
        origin: Origin,
    ) -> Result<FontGlyph, CompileError> {
        let font = &self.fonts.fonts[usize::from(id)];
        let values = match &self.fonts.faces[font.face] {
            Face::Null => [0; 4],
            Face::Tfm(_) => {
                let code = u8::try_from(character as u32).map_err(|_| {
                    self.source_map.error(
                        origin,
                        "TFM character codes are font-local bytes, not Unicode scalars",
                    )
                })?;
                let glyph = font
                    .scaled
                    .as_ref()
                    .expect("TFM instance")
                    .glyph(code)
                    .ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            format!("font {:?} has no character code {code}", font.name),
                        )
                    })?;
                [
                    glyph.width_sp,
                    glyph.height_sp,
                    glyph.depth_sp,
                    glyph.italic_sp,
                ]
            }
            Face::Resident {
                data,
                bundled,
                glyphs,
                units,
                ..
            } => {
                let cached = glyphs.borrow().get(&character).copied();
                let raw = if let Some(raw) = cached {
                    raw
                } else {
                    let parsed;
                    let face = if let Some(face) = bundled {
                        face.as_ref()
                    } else {
                        parsed = Font::parse(data).map_err(|e| self.source_map.error(origin, e))?;
                        &parsed
                    };
                    let glyph = face.glyph(character).ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            format!("resident face has no glyph U+{:04X}", character as u32),
                        )
                    })?;
                    let outline = face
                        .outline(glyph.id)
                        .map_err(|e| self.source_map.error(origin, e))?;
                    let bounds = outline.ink_bounds().unwrap_or([0.0; 4]);
                    let raw = [
                        f64::from(glyph.advance),
                        f64::from(bounds[3].max(0.0)),
                        f64::from((-bounds[1]).max(0.0)),
                        0.0,
                    ];
                    glyphs.borrow_mut().insert(character, raw);
                    raw
                };
                raw.map(|value| (value * font.size as f64 / f64::from(*units)).round() as i64)
            }
        };
        Ok(FontGlyph {
            font: id,
            expansion: 0,
            character,
            width: values[0],
            height: values[1],
            depth: values[2],
            italic: values[3],
            size: font.size,
            origin,
            components: GlyphComponents::None,
            left_boundary_hit: false,
            right_boundary_hit: false,
        })
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.fonts.iter().all(|f| f.microtype.checkpoint_ready())
    }
}
