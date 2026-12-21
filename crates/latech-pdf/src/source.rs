//! PDF painting of executed TeX shipouts. Font selection and Unicode semantics
//! are explicit caller inputs; source character slots are never Unicode guesses.

use super::{HEX, MAX_PAGE_POINTS, Pdf, PdfSettings, hex_u16, pdf_name, push_fixed, push_pdf_name};
use crate::paint::PaintFont;
use crate::paint::bitmap::BitmapFont;
use crate::paint::virtual_fonts::{FontWarnings, Packets};
use crate::pdfmark::{MarkWriter, PdfMark, SourcePdfMarks, structure::AttachmentInputs};
use crate::raster::RasterImages;
use crate::source_graphics::{Decimal, PdfGraphicsState};
use crate::source_images::{FormImports, PageImages};
use crate::source_objects::{Dictionaries, NumberedObjects};
use latech_core::pdf_objects::PdfEntries;
use latech_core::{
    DEFAULT_PDF_ORIGIN_SP, Magnification, Origin, PdfGraphicsOperation, PdfInterwordSpaces,
    PdfLiteralMode, PdfLiteralOp, PdfObjectCompression, PdfStreamCompression, ScaledTfm,
    ShippedForm, ShippedGlyphComponent, ShippedItem, ShippedLayoutError, ShippedPage, SourceImage,
    Type1Font, Type1Program,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Write;
use std::rc::Rc;

mod bitmap;
mod color;
mod links;
use color::NativeColors;

const SP_TO_BP: f64 = 7200.0 / (7227.0 * 65_536.0);
const MAX_ITEMS: usize = 2_000_000;
const MAX_FONTS: usize = 65_536;
const MAX_CONTENT: usize = 256 * 1024 * 1024;
const MAX_FONT_BYTES: usize = 256 * 1024 * 1024;
const MAX_MAPPING_BYTES: usize = 16 * 1024 * 1024;
const MAX_UNICODE_UNITS: usize = 256;
const MAX_RETAINED_DISPLAY_BYTES: usize = 16 * 1024 * 1024;
const MAX_RETAINED_CONTENT_BYTES: usize = 1024 * 1024;

/// Immutable shipouts with reusable display lists for font discovery and PDF painting.
///
/// Lists are built lazily, retaining at most 16 MiB of vector storage, including
/// cache slots and all glyph-component capacities. Shared special payloads are
/// already owned by the shipouts and are not charged again. Pages that do not fit
/// are traversed on demand without retaining or cloning their lists. This trades
/// bounded live memory for fewer traversals and allocations across passes.
pub struct SourcePdfPages {
    pages: Vec<ShippedPage>,
    cache: DisplayLists,
    pub(super) settings: PdfSettings,
    pub(crate) attachment_inputs: AttachmentInputs,
}

impl SourcePdfPages {
    pub fn new(pages: Vec<ShippedPage>) -> Self {
        Self {
            pages,
            cache: DisplayLists::default(),
            settings: PdfSettings::default(),
            attachment_inputs: AttachmentInputs::default(),
        }
    }

    pub fn pages(&self) -> &[ShippedPage] {
        &self.pages
    }

    /// Obtain the original positioned items, preserving component ownership and origins.
    /// Panics if `page_index` is outside `pages()`.
    pub fn display_list(
        &mut self,
        page_index: usize,
    ) -> Result<Cow<'_, [ShippedItem]>, ShippedLayoutError> {
        self.cache.items(&self.pages, page_index)
    }

    /// Paint with the same validation and unsupported-special policy as `render_source`.
    pub fn render(
        &mut self,
        fonts: &[SourceType1Font<'_>],
        options: SourcePdfOptions,
    ) -> Result<Vec<u8>, String> {
        self.render_with_specials(fonts, options, &mut NativeSpecials::default())
    }

    /// Paint with an explicit document, page and special interpreter.
    pub fn render_with_specials(
        &mut self,
        fonts: &[SourceType1Font<'_>],
        options: SourcePdfOptions,
        special_handler: &mut dyn SourceSpecialHandler,
    ) -> Result<Vec<u8>, String> {
        self.paint_with_specials(
            &type1_bindings(fonts),
            options,
            PageBackend::Specials(special_handler),
            &Packets::default(),
        )
        .map(|painted| painted.pdf)
    }

    pub(crate) fn paint_with_specials(
        &mut self,
        fonts: &[FontBinding<'_>],
        options: SourcePdfOptions,
        backend: PageBackend<'_>,
        packets: &Packets,
    ) -> Result<PaintedSourcePages, String> {
        render_cached(
            &self.pages,
            &mut self.cache,
            &self.settings,
            fonts,
            options,
            backend,
            packets,
        )
    }
}

#[derive(Default)]
struct DisplayLists {
    slots: Vec<Option<Vec<ShippedItem>>>,
    retained_bytes: usize,
}

impl DisplayLists {
    fn items(
        &mut self,
        pages: &[ShippedPage],
        page_index: usize,
    ) -> Result<Cow<'_, [ShippedItem]>, ShippedLayoutError> {
        if self.slots.get(page_index).is_some_and(Option::is_some) {
            return Ok(Cow::Borrowed(self.slots[page_index].as_deref().unwrap()));
        }
        // Preserve the caller's traversal/error timing. Optional retention happens
        // only after a complete successful walk, never as another validation pass.
        let items = pages[page_index].display_list()?;
        if let Some(bytes) = display_list_bytes(&items)
            && self.reserve_slots(pages.len(), bytes)
        {
            self.retained_bytes += bytes;
            self.slots[page_index] = Some(items);
            return Ok(Cow::Borrowed(self.slots[page_index].as_deref().unwrap()));
        }
        Ok(Cow::Owned(items))
    }

    fn reserve_slots(&mut self, page_count: usize, item_bytes: usize) -> bool {
        let available = MAX_RETAINED_DISPLAY_BYTES - self.retained_bytes;
        if item_bytes > available {
            return false;
        }
        if self.slots.is_empty() {
            let slot_size = size_of::<Option<Vec<ShippedItem>>>();
            if page_count > (available - item_bytes) / slot_size {
                return false;
            }
            let mut slots = Vec::new();
            if slots.try_reserve_exact(page_count).is_err() {
                return false;
            }
            let Some(bytes) = slots.capacity().checked_mul(slot_size) else {
                return false;
            };
            if bytes > available - item_bytes {
                return false;
            }
            slots.resize_with(page_count, || None);
            self.slots = slots;
            self.retained_bytes += bytes;
        }
        true
    }
}

fn display_list_bytes(items: &Vec<ShippedItem>) -> Option<usize> {
    let mut bytes = items.capacity().checked_mul(size_of::<ShippedItem>())?;
    for item in items {
        if let ShippedItem::Glyph {
            components: Some(parts),
            ..
        } = item
        {
            bytes = bytes.checked_add(
                parts
                    .capacity()
                    .checked_mul(size_of::<ShippedGlyphComponent>())?,
            )?;
        }
    }
    Some(bytes)
}

/// One font-local TeX slot's actual Type 1 name and logical Unicode text.
/// Ligatures may map to several Unicode scalars. Empty or guessed mappings are
/// not accepted. The caller is responsible for the mapping's provenance.
#[derive(Clone, Debug)]
pub struct SourceGlyphMapping {
    pub glyph_name: String,
    pub unicode: String,
}

/// An explicit font-ID binding. The original PFB program is embedded without
/// rewriting its encrypted bytes. Only used mappings are decoded and embedded.
/// PaintType 2 and zero vertical FontMatrix scale require a separate outline
/// painting backend and are rejected rather than delegated to viewer fallback.
pub struct SourceType1Font<'a> {
    pub id: u16,
    pub font: &'a Type1Font,
    pub glyphs: &'a BTreeMap<char, SourceGlyphMapping>,
}

pub(crate) enum FontProgram<Outline, Bitmap> {
    Type1(Outline),
    Bitmap(Bitmap),
}

pub(crate) struct FontBinding<'a> {
    pub id: u16,
    pub program: FontProgram<&'a Type1Font, &'a BitmapFont>,
    pub glyphs: &'a BTreeMap<char, SourceGlyphMapping>,
}

fn type1_bindings<'a>(fonts: &[SourceType1Font<'a>]) -> Vec<FontBinding<'a>> {
    fonts
        .iter()
        .map(|font| FontBinding {
            id: font.id,
            program: FontProgram::Type1(font.font),
            glyphs: font.glyphs,
        })
        .collect()
}

/// Physical paper and logical driver offsets, in TeX scaled points (72.27 pt per inch).
/// Display-list coordinates start at the box's top-left corner. Native output adds
/// the page's TeX offsets to its PDF origin before scaling.
#[derive(Clone, Copy, Debug)]
pub struct SourcePdfOptions {
    /// Explicit width override. An omitted native width follows the source
    /// page parameters when a shipout has them, or defaults to A4.
    pub page_width_sp: Option<i64>,
    /// Explicit height override, with the same fallback policy as width.
    pub page_height_sp: Option<i64>,
    /// Fallback horizontal origin. An assigned native PDF origin takes precedence.
    pub offset_x_sp: i64,
    /// Fallback vertical origin, measured from the top of the paper.
    pub offset_y_sp: i64,
}

impl Default for SourcePdfOptions {
    fn default() -> Self {
        Self {
            page_width_sp: None,
            page_height_sp: None,
            offset_x_sp: DEFAULT_PDF_ORIGIN_SP,
            offset_y_sp: DEFAULT_PDF_ORIGIN_SP,
        }
    }
}

impl SourcePdfOptions {
    /// Paper size for pages with configured geometry. Omitted axes are A4.
    pub fn configured_size_sp(self) -> [i64; 2] {
        [
            self.page_width_sp.unwrap_or(39_158_276),
            self.page_height_sp.unwrap_or(55_380_990),
        ]
    }
}

/// A special at its shipout position. PDF positions are in big points, from the
/// bottom-left of the selected paper. Payload bytes have not been interpreted.
pub struct SourceSpecial<'a> {
    pub payload: &'a [u8],
    pub page_index: usize,
    pub x_bp: f64,
    pub y_bp: f64,
    pub origin: Origin,
}

/// Validated page geometry available to an explicitly selected paint backend.
#[derive(Clone, Copy)]
pub struct SourcePaintPage {
    pub page_index: usize,
    pub width_bp: f64,
    pub height_bp: f64,
}

/// One explicitly bound glyph. `pdf` paints it at the validated PDF position;
/// `advance_bp` is its actual embedded program width, independent of TeX's TFM.
pub struct SourcePaintGlyph<'a> {
    pub character: char,
    pub x_bp: f64,
    pub y_bp: f64,
    pub advance_bp: f64,
    pub advance_y_bp: f64,
    pub pdf: &'a [u8],
    pub origin: Origin,
}

pub struct SourcePaintRule<'a> {
    pub x_bp: f64,
    pub y_bp: f64,
    pub width_bp: f64,
    pub height_bp: f64,
    pub pdf: &'a [u8],
    pub origin: Origin,
}

/// One native image placement in PDF big points, from the bottom-left.
pub struct SourcePaintImage<'a> {
    pub x_bp: f64,
    pub y_bp: f64,
    pub width_bp: f64,
    pub height_bp: f64,
    pub pdf: &'a [u8],
    pub origin: Origin,
}

/// An explicit backend extension. A successful call means that this handler has
/// implemented the entire special. It may append PDF graphics operators in the
/// current page's coordinate space, outside any text object. It must preserve
/// balanced graphics/text/marked-content state and must not write PDF objects.
/// The default native handler rejects unsupported specials.
pub trait SourceSpecialHandler {
    /// Resolve document-wide paper from shipped data before computing page
    /// coordinates or loading document resources.
    fn resolve_document_paper(
        &mut self,
        _pages: &[ShippedPage],
        options: SourcePdfOptions,
    ) -> Result<SourcePdfOptions, String> {
        Ok(options)
    }
    /// Use the pdfTeX paper parameters captured on each page. Drivers
    /// with their own paper policy can select configured paper instead.
    fn use_pdf_page_dimensions(&self) -> bool {
        true
    }
    fn configure_document(&mut self, _options: SourcePdfOptions) -> Result<(), String> {
        Ok(())
    }
    /// Start a fresh document. Default hooks preserve existing handler behavior.
    fn begin_document(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Visit specials in page/display-list order before preparing PDF objects.
    /// Use this for document-wide resources that must precede every page.
    fn preflight(&mut self, _special: SourceSpecial<'_>) -> Result<(), String> {
        Ok(())
    }
    /// Native PDF matrix operations require one consistent page graphics state.
    /// A handler that emits independent objects such as annotations cannot use it.
    fn preflight_pdf_graphics(&mut self, _origin: Origin) -> Result<(), String> {
        Err("pdfTeX graphics transforms require the native PDF backend".into())
    }
    fn end_preflight(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn begin_page(&mut self, _page: SourcePaintPage, _content: &mut Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    #[doc(hidden)]
    fn begin_page_with_paper(
        &mut self,
        page: SourcePaintPage,
        _paper_width_bp: f64,
        _paper_height_bp: f64,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        self.begin_page(page, content)
    }
    fn paint_glyph(
        &mut self,
        glyph: SourcePaintGlyph<'_>,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        content.extend_from_slice(glyph.pdf);
        Ok(())
    }
    fn paint_rule(
        &mut self,
        rule: SourcePaintRule<'_>,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        content.extend_from_slice(rule.pdf);
        Ok(())
    }
    fn paint_image(
        &mut self,
        image: SourcePaintImage<'_>,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        content.extend_from_slice(image.pdf);
        Ok(())
    }
    fn end_page(&mut self, _page: SourcePaintPage, _content: &mut Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    fn end_document(&mut self) -> Result<(), String> {
        Ok(())
    }
    #[doc(hidden)]
    fn take_pdf_marks(&mut self) -> SourcePdfMarks {
        SourcePdfMarks::default()
    }
    fn render(&mut self, special: SourceSpecial<'_>, content: &mut Vec<u8>) -> Result<(), String>;
}

/// Serialize executed pages with explicit Type 1 bindings. Empty specials and
/// valid dvips paper declarations paint nothing. Other specials require a handler.
pub fn render_source(
    pages: &[ShippedPage],
    fonts: &[SourceType1Font<'_>],
    options: SourcePdfOptions,
) -> Result<Vec<u8>, String> {
    render_source_with_specials(pages, fonts, options, &mut NativeSpecials::default())
}

#[derive(Default)]
struct NativeSpecials {
    first_paper: Option<Origin>,
    colors: NativeColors,
}

fn unsupported_special(special: &SourceSpecial<'_>, reason: Option<&str>) -> String {
    let preview = special
        .payload
        .iter()
        .take(80)
        .flat_map(|byte| std::ascii::escape_default(*byte))
        .map(char::from)
        .collect::<String>();
    match reason {
        Some(reason) => format!(
            "unsupported source-page special on page {}: {preview}: {reason}",
            special.page_index + 1
        ),
        None => format!(
            "unsupported source-page special on page {}: {preview}",
            special.page_index + 1
        ),
    }
}

impl SourceSpecialHandler for NativeSpecials {
    fn begin_document(&mut self) -> Result<(), String> {
        self.first_paper = None;
        self.colors = NativeColors::default();
        Ok(())
    }

    fn preflight(&mut self, special: SourceSpecial<'_>) -> Result<(), String> {
        self.colors
            .visit(special.page_index)
            .map_err(|reason| unsupported_special(&special, Some(&reason)))?;
        self.colors
            .preflight(special.payload)
            .map_err(|reason| unsupported_special(&special, Some(&reason)))
    }

    fn end_preflight(&mut self) -> Result<(), String> {
        self.colors.finish()
    }

    fn preflight_pdf_graphics(&mut self, _origin: Origin) -> Result<(), String> {
        Ok(())
    }

    fn begin_page(&mut self, page: SourcePaintPage, content: &mut Vec<u8>) -> Result<(), String> {
        self.begin_page_with_paper(page, page.width_bp, page.height_bp, content)
    }

    fn begin_page_with_paper(
        &mut self,
        page: SourcePaintPage,
        paper_width_bp: f64,
        paper_height_bp: f64,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        self.colors
            .paint_page(page.page_index, paper_width_bp, paper_height_bp, content)
    }

    fn render(&mut self, special: SourceSpecial<'_>, content: &mut Vec<u8>) -> Result<(), String> {
        if special.payload.is_empty() {
            return Ok(());
        }
        if self
            .colors
            .render(special.payload, content)
            .map_err(|reason| unsupported_special(&special, Some(&reason)))?
        {
            return Ok(());
        }
        if let Some(size) = crate::dvips::paper_size(special.payload) {
            size?;
            self.first_paper.get_or_insert(special.origin);
            return Ok(());
        }
        Err(unsupported_special(&special, None))
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct GlyphKey<'a> {
    name: &'a str,
    unicode: Cow<'a, str>,
    tex_slot: Option<u8>,
}

impl GlyphKey<'static> {
    fn space() -> Self {
        Self {
            name: "space",
            unicode: Cow::Borrowed(" "),
            tex_slot: Some(32),
        }
    }
}

struct FontGroup<'a> {
    first: u16,
    size_sp: i64,
    attributes: Option<&'a PdfEntries>,
}

fn register_font_group<'a>(
    id: u16,
    size_sp: i64,
    group_key: u16,
    settings: &'a PdfSettings,
    groups: &mut BTreeMap<u16, FontGroup<'a>>,
    conflicts: &mut Vec<(Origin, Rc<str>)>,
) {
    let group = groups.entry(group_key).or_insert(FontGroup {
        first: id,
        size_sp,
        attributes: None,
    });
    if let Some(attrs) = settings.objects.font_attributes.get(&id)
        && !group.attributes.get_or_insert(attrs).same_fields(attrs)
        && let Some(origin) = attrs.origin()
    {
        let message =
            format!(r"\pdffontattr: conflicting attributes for font {id}, keeping the first set");
        conflicts.push((origin, Rc::<str>::from(message)));
    }
}

struct PreparedFont<'a> {
    attributes: Option<&'a PdfEntries>,
    source_codes: bool,
    space: Option<EncodedSpace>,
    keys: Vec<GlyphKey<'a>>,
    lookup: BTreeMap<GlyphKey<'a>, usize>,
    banks: Vec<(u32, Option<u32>)>,
    program: FontProgram<PreparedType1<'a>, bitmap::PreparedBitmap<'a>>,
}

#[derive(Clone, Copy)]
struct EncodedSpace {
    index: usize,
    width: i64,
}

struct PreparedType1<'a> {
    face: &'a Type1Font,
    widths: Vec<f64>,
    vertical_advances: Vec<f64>,
    bbox: [f64; 4],
    cap_height: Option<f64>,
    file_id: u32,
    descriptor_id: u32,
    stream: Option<ProgramStream<'a>>,
}

enum ProgramStream<'a> {
    Raw(&'a [u8]),
    Compressed(Vec<u8>),
}

impl ProgramStream<'_> {
    fn compress(&mut self, compression: PdfStreamCompression) -> bool {
        if let Self::Raw(bytes) = self
            && let Ok(Some(encoded)) = compression.encode(bytes)
        {
            *self = Self::Compressed(encoded);
            return true;
        }
        false
    }
}

impl PreparedFont<'_> {
    fn advance(&self, index: usize, size: f64) -> [f64; 2] {
        match &self.program {
            FontProgram::Type1(face) => [
                face.widths[index] * size / 1000.,
                face.vertical_advances[index] * size / 1000.,
            ],
            FontProgram::Bitmap(face) => [face.advance(index) * size, 0.],
        }
    }

    fn code(&self, index: usize) -> usize {
        if self.source_codes {
            usize::from(self.keys[index].tex_slot.expect("checked source CMap slot"))
        } else {
            index % 256
        }
    }
}

struct CachedProgram<'a> {
    program: Type1Program,
    widths: BTreeMap<&'a str, [f64; 2]>,
    bbox: [f64; 4],
    cap_height: Option<f64>,
    file_id: u32,
    descriptor_id: u32,
}

/// Serialize executed pages with an explicitly supplied special interpreter.
/// Glyphs are absolutely positioned, preserving TeX's TFM advance/kern/glue
/// results independently of PDF font metrics. Font /Widths still describe the
/// actual embedded program, as required by PDF, rather than forged TFM widths.
pub fn render_source_with_specials(
    pages: &[ShippedPage],
    fonts: &[SourceType1Font<'_>],
    options: SourcePdfOptions,
    special_handler: &mut dyn SourceSpecialHandler,
) -> Result<Vec<u8>, String> {
    render_cached(
        pages,
        &mut DisplayLists::default(),
        &PdfSettings::default(),
        &type1_bindings(fonts),
        options,
        PageBackend::Specials(special_handler),
        &Packets::default(),
    )
    .map(|painted| painted.pdf)
}

pub(crate) enum PageBackend<'a> {
    Native(&'a BTreeMap<u16, PaintFont>, &'a mut Option<Origin>),
    Specials(&'a mut dyn SourceSpecialHandler),
}

pub(crate) struct PaintedSourcePages {
    pub warnings: FontWarnings,
    pub pdf: Vec<u8>,
    pub first_page_size_bp: [f64; 2],
}

// A Form has its own local coordinates and resource dictionary. The page that
// first uses it supplies PDF precision, never its offsets or paper dimensions.
#[derive(Clone)]
enum Surface {
    Page(usize),
    Form {
        first_page: usize,
        form: Rc<ShippedForm>,
    },
}

impl Surface {
    fn page_index(&self) -> usize {
        match self {
            Self::Page(index) => *index,
            Self::Form { first_page, .. } => *first_page,
        }
    }

    fn contents<'a>(
        &'a self,
        cache: &'a mut DisplayLists,
        pages: &[ShippedPage],
    ) -> Result<Cow<'a, [ShippedItem]>, String> {
        match self {
            Self::Page(index) => cache
                .items(pages, *index)
                .map_err(|error| error.to_string()),
            Self::Form { form, .. } => Ok(Cow::Borrowed(form.items())),
        }
    }

    fn interword_spaces<'a>(&'a self, pages: &'a [ShippedPage]) -> &'a PdfInterwordSpaces {
        match self {
            Self::Page(index) => &pages[*index].interword_spaces,
            Self::Form { form, .. } => &form.interword_spaces,
        }
    }

    fn geometry(&self, pages: &[Geometry]) -> Geometry {
        let parent = &pages[self.page_index()];
        match self {
            Self::Page(_) => *parent,
            Self::Form { form, .. } => Self::form_geometry(parent, form),
        }
    }

    fn form_geometry(page: &Geometry, form: &ShippedForm) -> Geometry {
        Geometry {
            width: page.length(form.width_sp),
            height: page.length(form.height_sp),
            x_offset: 0,
            y_offset: 0,
            sp_to_bp: page.sp_to_bp,
            digits: page.digits,
        }
    }
}

fn render_cached(
    pages: &[ShippedPage],
    cache: &mut DisplayLists,
    settings: &PdfSettings,
    fonts: &[FontBinding<'_>],
    options: SourcePdfOptions,
    backend: PageBackend<'_>,
    packets: &Packets,
) -> Result<PaintedSourcePages, String> {
    let mut native_specials = NativeSpecials::default();
    let mut fallback_origin = None;
    let (native, special_handler, failure_origin) = match backend {
        PageBackend::Native(fonts, origin) => (
            Some(fonts),
            &mut native_specials as &mut dyn SourceSpecialHandler,
            origin,
        ),
        PageBackend::Specials(handler) => (None, handler, &mut fallback_origin),
    };
    Geometry::new(
        options.configured_size_sp().map(|sp| sp as f64 * SP_TO_BP),
        options.offset_x_sp,
        options.offset_y_sp,
        SP_TO_BP,
        None,
    )?;
    if pages.is_empty() {
        return Err("source PDF requires at least one shipped page".into());
    }
    if pages.len() > 10_000 {
        return Err("source PDF exceeds the 10000-page limit".into());
    }
    if fonts.len() > MAX_FONTS {
        return Err("source PDF exceeds the font binding limit".into());
    }
    let options = special_handler.resolve_document_paper(pages, options)?;
    let use_pdf_page_dimensions = special_handler.use_pdf_page_dimensions();
    if !use_pdf_page_dimensions && settings.pages_attr.is_some() {
        return Err("pdfTeX page attributes require the native PDF backend".into());
    }
    if !use_pdf_page_dimensions && !settings.objects.is_empty() {
        return Err("pdfTeX objects require the native PDF backend".into());
    }
    let page_geometry = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            Geometry::for_page(options, page, use_pdf_page_dimensions)
                .map_err(|error| format!("source PDF page {}: {error}", index + 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let first_page_rect = page_geometry.first().map(|geometry| {
        [
            0.0,
            0.0,
            geometry.paper(geometry.width).value(),
            geometry.paper(geometry.height).value(),
        ]
    });
    let mut bindings = BTreeMap::new();
    for font in fonts {
        if bindings.insert(font.id, font).is_some() {
            return Err(format!("duplicate source PDF font binding {}", font.id));
        }
    }
    let mut used: BTreeMap<u16, BTreeSet<GlyphKey<'_>>> = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let group_id = |id: u16| native.map_or(id, |fonts| fonts[&id].width_group);
    let mut cmap_groups = BTreeSet::new();
    for (&id, attrs) in &settings.objects.font_attributes {
        if attrs.contains(b"ToUnicode") && native.is_none_or(|fonts| fonts.contains_key(&id)) {
            cmap_groups.insert(group_id(id));
        }
    }
    let tex_slot = |id, character: char, grouped| {
        if grouped
            || matches!(bindings[&id].program, FontProgram::Bitmap(_))
            || !cmap_groups.is_empty() && cmap_groups.contains(&group_id(id))
        {
            u8::try_from(character).ok()
        } else {
            None
        }
    };
    let mut conflicts = Vec::new();
    let mut rasters = RasterImages::default();
    let mut forms = FormImports::default();
    let mut next_id = 3u32;
    special_handler.configure_document(options)?;
    special_handler.begin_document()?;
    let mut warnings = FontWarnings::default();
    let mut remaining_source_items = MAX_ITEMS;
    let mut item_count = 0usize;
    let mut mapping_bytes = 0usize;
    let mut surfaces = (0..pages.len()).map(Surface::Page).collect::<Vec<_>>();
    let mut seen_forms = BTreeSet::new();
    // A resource dictionary can use an XObject without a display-list image.
    for image in settings.objects.graphics.values() {
        match image {
            SourceImage::Raster(raster)
            | SourceImage::RasterWithInterpolation { image: raster, .. } => rasters.register(
                raster,
                image.raster_interpolation(),
                &mut next_id,
                settings.final_compression,
            )?,
            SourceImage::Pdf(page) => forms.register(page),
            SourceImage::Form(form) => {
                if seen_forms.insert(Rc::as_ptr(form)) {
                    special_handler.preflight_pdf_graphics(form.origin)?;
                    surfaces.push(Surface::Form {
                        first_page: 0,
                        form: Rc::clone(form),
                    });
                }
            }
        }
    }
    // A byte slot without ligature components or virtual text has a fixed
    // mapping for this font. Remember only the most recent font per slot.
    let mut collected_slots = [None; 256];
    let mut needs_space_font = false;
    let mut next_surface = 0;
    while let Some(surface) = surfaces.get(next_surface).cloned() {
        next_surface += 1;
        needs_space_font |= surface.interword_spaces(pages).initially_enabled;
        let page_index = surface.page_index();
        let geometry = surface.geometry(&page_geometry);
        let items = surface.contents(cache, pages)?;
        remaining_source_items = remaining_source_items
            .checked_sub(items.len())
            .ok_or("source PDF exceeds the 2000000-item limit")?;
        let mut cursor = packets.cursor(&items, &bindings, Some(&mut warnings));
        while let Some((item, logical)) = cursor.next()? {
            item_count += 1;
            if item_count > MAX_ITEMS {
                return Err("source PDF exceeds the 2000000-item limit".into());
            }
            if let ShippedItem::PdfGraphics {
                operation, origin, ..
            } = item
            {
                special_handler.preflight_pdf_graphics(*origin)?;
                needs_space_font |= matches!(
                    operation,
                    PdfGraphicsOperation::FakeSpace | PdfGraphicsOperation::InterwordSpace(true)
                );
            }
            if let ShippedItem::Special {
                payload,
                x_sp,
                y_sp,
                origin,
            } = item
            {
                let (x_bp, y_bp) = geometry.position(*x_sp, *y_sp)?;
                special_handler.preflight(SourceSpecial {
                    payload,
                    page_index,
                    x_bp,
                    y_bp,
                    origin: *origin,
                })?;
            }
            if let ShippedItem::Glyph {
                font,
                character,
                components,
                size_sp,
                ..
            } = item
            {
                let binding = bindings.get(font).ok_or_else(|| {
                    format!(
                        "no explicit PDF font binding for source font {font} on page {}",
                        page_index + 1
                    )
                })?;
                let slot = tex_slot(
                    *font,
                    *character,
                    native.is_some() && geometry.digits.is_some(),
                );
                if let Some(slot) = slot
                    && components.is_none()
                    && logical.is_none()
                    && collected_slots[usize::from(slot)].replace(*font) == Some(*font)
                {
                    continue;
                }
                let keys = used.entry(*font).or_default();
                if keys.is_empty() {
                    // Sizes of the same physical font share the first width table
                    // and the first nonempty set of font dictionary attributes.
                    register_font_group(
                        *font,
                        *size_sp,
                        group_id(*font),
                        settings,
                        &mut groups,
                        &mut conflicts,
                    );
                }
                let key = glyph_key(
                    binding,
                    *character,
                    components.as_deref(),
                    logical,
                    native,
                    slot,
                )?;
                if !keys.contains(&key) {
                    mapping_bytes = mapping_bytes
                        .checked_add(key.name.len())
                        .and_then(|bytes| bytes.checked_add(key.unicode.len()))
                        .ok_or("source PDF font mapping size overflow")?;
                    if mapping_bytes > MAX_MAPPING_BYTES {
                        return Err("source PDF font mappings exceed 16 MiB".into());
                    }
                    keys.insert(key);
                }
            } else if let ShippedItem::Image { image, origin, .. } = item {
                match image {
                    SourceImage::Raster(raster)
                    | SourceImage::RasterWithInterpolation { image: raster, .. } => rasters
                        .register(
                            raster,
                            image.raster_interpolation(),
                            &mut next_id,
                            pages[page_index].pdf_stream_compression,
                        )?,
                    SourceImage::Pdf(page) => forms.register(page),
                    SourceImage::Form(form) => {
                        if seen_forms.insert(Rc::as_ptr(form)) {
                            special_handler.preflight_pdf_graphics(*origin)?;
                            surfaces.push(Surface::Form {
                                first_page: page_index,
                                form: Rc::clone(form),
                            });
                        }
                    }
                }
            }
        }
    }

    let included_grouped =
        native.is_some() && pages.iter().any(|page| page.pdf_decimal_digits().is_some());
    for (&id, (size_sp, chars)) in &settings.objects.included_chars {
        if chars.is_empty() {
            continue;
        }
        if !bindings.contains_key(&id) {
            return Err(format!(
                "no explicit PDF font binding for included source font {id}"
            ));
        }
        if used.get(&id).is_none_or(|keys| keys.is_empty()) {
            register_font_group(
                id,
                *size_sp,
                group_id(id),
                settings,
                &mut groups,
                &mut conflicts,
            );
        }
        let binding = bindings[&id];
        let keys = used.entry(id).or_default();
        for &character in chars {
            let slot = tex_slot(id, character, included_grouped);
            let key = glyph_key(binding, character, None, None, native, slot)?;
            if !keys.contains(&key) {
                mapping_bytes = mapping_bytes
                    .checked_add(key.name.len())
                    .and_then(|bytes| bytes.checked_add(key.unicode.len()))
                    .ok_or("source PDF font mapping size overflow")?;
                if mapping_bytes > MAX_MAPPING_BYTES {
                    return Err("source PDF font mappings exceed 16 MiB".into());
                }
                keys.insert(key);
            }
        }
    }

    warnings.notices.extend(conflicts);
    special_handler.end_preflight()?;
    let forms = forms.allocate(&mut next_id)?;
    // Assign all objects before writing them; each 256-code bank gets its own
    // Encoding/ToUnicode while sharing the complete original font program.
    let mut prepared = BTreeMap::new();
    let mut font_bytes = 0usize;
    let mut programs = BTreeMap::new();
    let mut decoded = decode_programs(used.keys().map(|&id| (id, bindings[&id])));
    for (id, mut keys) in used {
        let binding = bindings[&id];
        let group = &groups[&group_id(id)];
        let attributes = group.attributes;
        let external_cmap = attributes.is_some_and(|fields| fields.contains(b"ToUnicode"));
        let source_codes = external_cmap || matches!(binding.program, FontProgram::Bitmap(_));
        let space_width = if needs_space_font
            && !source_codes
            && binding
                .glyphs
                .get(&' ')
                .is_some_and(|glyph| glyph.glyph_name == "space" && glyph.unicode == " ")
            && let Some(glyph) = native.and_then(|fonts| fonts[&id].metrics.glyph(32))
        {
            let key = GlyphKey::space();
            let bytes = key.name.len() + key.unicode.len();
            if keys.insert(key) {
                mapping_bytes = mapping_bytes.saturating_add(bytes);
                if mapping_bytes > MAX_MAPPING_BYTES {
                    return Err("source PDF font mappings exceed 16 MiB".into());
                }
            }
            Some(scaled_ratio(i64::from(glyph.width_fix), 1 << 20, 1000).0)
        } else {
            None
        };
        let mut keys = keys.into_iter().collect::<Vec<_>>();
        let lookup = if source_codes {
            if keys.iter().any(|key| key.tex_slot.is_none()) {
                return Err(
                    "a source /ToUnicode CMap requires byte-sized TeX character slots".into(),
                );
            }
            // Different ligature histories may refer to a single physical code.
            keys.sort_unstable_by_key(|key| key.tex_slot);
            let mut lookup = BTreeMap::new();
            for (index, group) in keys.chunk_by(|a, b| a.tex_slot == b.tex_slot).enumerate() {
                lookup.extend(group.iter().cloned().map(|key| (key, index)));
            }
            keys.dedup_by_key(|key| key.tex_slot);
            lookup
        } else {
            keys.iter()
                .cloned()
                .enumerate()
                .map(|(index, key)| (key, index))
                .collect()
        };
        let program = match binding.program {
            FontProgram::Type1(face) => FontProgram::Type1(prepare_type1(
                id,
                face,
                &keys,
                &mut programs,
                decoded.remove(&id),
                &mut next_id,
                &mut font_bytes,
            )?),
            FontProgram::Bitmap(face) => {
                let metrics = native.ok_or("PK fonts require native metrics")?[&id]
                    .metrics
                    .scaled(group.size_sp)?;
                FontProgram::Bitmap(bitmap::prepare(
                    face,
                    &metrics,
                    &keys,
                    pages[0].pdf_decimal_digits().unwrap_or(3),
                    &mut next_id,
                    &mut font_bytes,
                )?)
            }
        };
        let mut banks = Vec::new();
        let emit_to_unicode = !external_cmap
            && native.is_none_or(|fonts| {
                fonts[&id].emit_to_unicode(fonts[&group.first].no_builtin_to_unicode)
            });
        for _ in keys.chunks(256) {
            if let Some(fields) = attributes {
                mapping_bytes = mapping_bytes.saturating_add(fields.encoded_size_bound());
                if mapping_bytes > MAX_MAPPING_BYTES {
                    return Err("source PDF font mappings and attributes exceed 16 MiB".into());
                }
            }
            let font_id = allocate_id(&mut next_id)?;
            let unicode_id = emit_to_unicode
                .then(|| allocate_id(&mut next_id))
                .transpose()?;
            banks.push((font_id, unicode_id));
        }
        prepared.insert(
            id,
            PreparedFont {
                attributes,
                source_codes,
                space: space_width.map(|width| EncodedSpace {
                    index: lookup[&GlyphKey::space()],
                    width,
                }),
                keys,
                lookup,
                program,
                banks,
            },
        );
    }
    let space_font = if needs_space_font {
        Some([
            allocate_id(&mut next_id)?,
            allocate_id(&mut next_id)?,
            allocate_id(&mut next_id)?,
        ])
    } else {
        None
    };
    let mut page_objects = Vec::with_capacity(pages.len());
    for _ in pages {
        page_objects.push((allocate_id(&mut next_id)?, allocate_id(&mut next_id)?));
    }
    // The writer is sequential. Assign form IDs in discovery order after
    // pages so both page-to-form and nested references can point forward.
    let mut form_ids = BTreeMap::new();
    for surface in &surfaces[pages.len()..] {
        if let Surface::Form { form, .. } = surface {
            form_ids.insert(Rc::as_ptr(form), allocate_id(&mut next_id)?);
        }
    }
    let mut objects =
        settings
            .objects
            .allocate(&mut next_id, &page_objects, |image| match image {
                SourceImage::Form(form) => form_ids
                    .get(&Rc::as_ptr(form))
                    .copied()
                    .ok_or_else(|| "missing PDF form resource".into()),
                SourceImage::Raster(raster)
                | SourceImage::RasterWithInterpolation { image: raster, .. } => {
                    Ok(rasters.resource(raster, image.raster_interpolation())?.id)
                }
                SourceImage::Pdf(page) => Ok(forms.resource(page)?.id),
            })?;
    let mut reserved_links = std::mem::take(&mut objects.reserved_links);
    let mut pdf = Pdf::new(settings);
    pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    let mut tree = Vec::new();
    put!(tree, "<< /Type /Pages /Count {} /Kids [", pages.len());
    for (page, _) in &page_objects {
        put!(tree, " {page} 0 R");
    }
    tree.extend_from_slice(b" ]");
    objects
        .append(&mut tree, settings.pages_attr.as_ref())
        .inspect_err(|_| {
            if let Some(origin) = settings.pages_attr.as_ref().and_then(PdfEntries::origin) {
                *failure_origin = Some(origin);
            }
        })?;
    tree.extend_from_slice(b" >>\n");
    pdf.object(2, &tree);
    rasters.write(&mut pdf)?;
    forms.write(&mut pdf, settings.objects.pdftex_compatibility())?;
    compress_programs(&mut prepared, pdf.final_compression);
    for (id, font) in &mut prepared {
        let metrics = if matches!(font.program, FontProgram::Type1(_))
            && let Some(fonts) = native
            && font.keys.iter().any(|key| key.tex_slot.is_some())
        {
            let instance = &fonts[id];
            Some(
                instance
                    .metrics
                    .scaled(groups[&instance.width_group].size_sp)?,
            )
        } else {
            None
        };
        embed_font(&mut pdf, font, metrics.as_ref(), &objects)?;
    }
    if let Some(ids) = space_font {
        embed_space_font(&mut pdf, ids)?;
    }
    let space_font_id = || space_font.map(|ids| ids[0]).ok_or("missing PDF space font");
    let mut content_bytes = 0usize;
    let mut content = Vec::new();
    let mut native_pdf = Vec::new();
    let mut painted_slots = [None; 256];
    let mut text_metrics = [None; 64];
    let mut text_font = None;
    let mut text_prefix = Vec::new();
    let mut text_baseline = None;
    let mut text_baseline_pdf = Vec::new();
    let mut marks = None;
    if !settings.outlines.is_empty() {
        if !use_pdf_page_dimensions {
            return Err("pdfTeX outlines require the native PDF backend".into());
        }
        marks
            .get_or_insert_with(MarkWriter::default)
            .add_outlines(&settings.outlines);
    }
    for surface in &surfaces {
        let page_index = surface.page_index();
        let geometry = surface.geometry(&page_geometry);
        let items = surface.contents(cache, pages)?;
        let mut resources = BTreeSet::new();
        let mut page_images = PageImages::default();
        content.clear();
        let paint_page = SourcePaintPage {
            page_index,
            width_bp: geometry.width,
            height_bp: geometry.height,
        };
        let entries = match surface {
            Surface::Page(index) => Dictionaries::page(&pages[*index]),
            Surface::Form { form, .. } => Dictionaries::form(form),
        };
        let mut graphics = PdfGraphicsState::new(&objects, &entries);
        let mut text_run = TextRun::default();
        let spaces = surface.interword_spaces(pages);
        let mut interword_enabled = spaces.initially_enabled;
        let precision = geometry
            .digits
            .filter(|_| native.is_some())
            .map(TextPrecision::new);
        let grouped = precision.is_some();
        let is_page = matches!(surface, Surface::Page(_));
        if is_page {
            special_handler.begin_page_with_paper(
                paint_page,
                geometry.paper(geometry.width).value(),
                geometry.paper(geometry.height).value(),
                &mut content,
            )?;
        }
        let mag = pages[page_index].magnification();
        if is_page && geometry.digits.is_some() && mag != Magnification::NORMAL {
            // pdfTeX rounds content coordinates before magnifying the page.
            let scale = f64::from(mag.per_thousand()) / 1000.;
            put!(content, "{scale} 0 0 {scale} 0 0 cm\n");
        }
        let mut cursor = packets.cursor(&items, &bindings, None);
        while let Some((item, logical)) = cursor.next()? {
            // Restarting a native text run here would round the next glyph's position again.
            if native.is_some()
                && matches!(item, ShippedItem::Special { payload, .. } if payload.is_empty())
            {
                continue;
            }
            match item {
                ShippedItem::Glyph { .. }
                | ShippedItem::Language { .. }
                | ShippedItem::MathBoundary { .. } => {}
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::InterwordSpace(enabled),
                    ..
                } => {
                    interword_enabled = *enabled;
                    continue;
                }
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::FakeSpace,
                    ..
                } => {}
                // These operators interrupt TJ without changing either text matrix.
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::Color(_),
                    ..
                } if grouped || interword_enabled => text_run.end_string(&mut content),
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::Literal(literal),
                    ..
                } if space_font.is_some()
                    && literal.mode() == PdfLiteralMode::Direct
                    && literal
                        .visit(|op| match op {
                            PdfLiteralOp::BeginMarkedContent(_)
                            | PdfLiteralOp::BeginMarkedContentProperty(_)
                            | PdfLiteralOp::BeginMarkedContentOcDictionary(_)
                            | PdfLiteralOp::EndMarkedContent
                            | PdfLiteralOp::State => Ok(()),
                            _ => Err("literal interrupts the text object".to_string()),
                        })
                        .is_ok() =>
                {
                    text_run.end_string(&mut content)
                }
                _ => text_run.finish(&mut content),
            }
            match item {
                ShippedItem::Glyph { .. }
                | ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::FakeSpace,
                    ..
                } => graphics.native_paint(true, &mut content)?,
                ShippedItem::Image { .. } => graphics.check_path_end()?,
                ShippedItem::Rule { .. } | ShippedItem::Special { .. } => {
                    graphics.native_paint(false, &mut content)?
                }
                _ => {}
            }
            match item {
                ShippedItem::Glyph {
                    font,
                    character,
                    x_sp,
                    baseline_sp,
                    size_sp,
                    advance_sp,
                    expansion,
                    components,
                    origin,
                } => {
                    let face = &prepared[font];
                    let slot = tex_slot(*font, *character, grouped);
                    let ordinary = slot.filter(|_| components.is_none() && logical.is_none());
                    let (index, suppress_text) = if let Some((id, glyph)) =
                        ordinary.and_then(|slot| painted_slots[usize::from(slot)])
                        && id == *font
                    {
                        glyph
                    } else {
                        let key = glyph_key(
                            bindings[font],
                            *character,
                            components.as_deref(),
                            logical,
                            native,
                            slot,
                        )?;
                        let suppress_text = key.unicode.is_empty()
                            && !matches!(face.program, FontProgram::Bitmap(_));
                        let glyph = (face.lookup[&key], suppress_text);
                        if let Some(slot) = ordinary {
                            painted_slots[usize::from(slot)] = Some((*font, glyph));
                        }
                        glyph
                    };
                    let (bank, code) = (index / 256, face.code(index));
                    let font_id = face.banks[bank].0;
                    if text_run
                        .string
                        .as_ref()
                        .is_none_or(|s| s.font_id != font_id)
                    {
                        resources.insert(font_id);
                    }
                    let size = geometry.length(*size_sp);
                    if !size.is_finite() || size <= 0.0 || size > f64::from(MAX_PAGE_POINTS) {
                        return Err(format!(
                            "invalid source font size on page {}",
                            page_index + 1
                        ));
                    }
                    let (x, y) = geometry.position(*x_sp, *baseline_sp)?;
                    let minimum_space = if interword_enabled {
                        spaces
                            .minimum_sp
                            .get(font)
                            .or_else(|| packets.local_spaces.get(font))
                            .copied()
                    } else {
                        None
                    };
                    if let Some(precision) = precision {
                        // A slot predicts reuse, but only identical dimensions and
                        // expansion can share the rounded text-space advance.
                        let entry = &mut text_metrics[code % 64];
                        let key = (*size_sp, *advance_sp, *expansion);
                        let mut metrics = match *entry {
                            Some((previous, metrics)) if previous == key => metrics,
                            _ => {
                                let metrics = TextMetrics::new(*size_sp, *advance_sp, *expansion)?;
                                *entry = Some((key, metrics));
                                metrics
                            }
                        };
                        if let FontProgram::Bitmap(bitmap) = &face.program {
                            metrics.advance_sp =
                                expanded_distance(bitmap.advance_sp(index), *expansion);
                        }
                        let (movement, insert_space) = text_run.native_position(
                            geometry.x_offset + *x_sp,
                            (y / geometry.sp_to_bp).round() as i64,
                            metrics,
                            precision,
                            minimum_space,
                            face.space,
                        );
                        if insert_space {
                            if let Some(space) = face.space {
                                let id = face.banks[space.index / 256].0;
                                resources.insert(id);
                                text_run.show(
                                    &mut content,
                                    id,
                                    false,
                                    TextMove::Adjust(0),
                                    face.code(space.index),
                                );
                            } else {
                                let id = space_font_id()?;
                                resources.insert(id);
                                text_run.end_string(&mut content);
                                put!(content, "/F{id} 9.9626 Tf ( ) Tj\n");
                            }
                        }
                        text_run.show(&mut content, font_id, suppress_text, movement, code);
                    } else {
                        if let Some([end, baseline]) = text_run.previous_end
                            && *baseline_sp == baseline
                            && is_word_gap(*x_sp - end, minimum_space)
                        {
                            let id = space_font_id()?;
                            resources.insert(id);
                            geometry.standalone_space(&mut content, id, end, baseline)?;
                        }
                        text_run.previous_end = Some([*x_sp + *advance_sp, *baseline_sp]);
                        let (anchor, shift) = match geometry.digits {
                            Some(digits) => text_run.standalone_position(
                                geometry.x_offset + *x_sp,
                                *baseline_sp,
                                TextMetrics::new(*size_sp, *advance_sp, *expansion)?,
                                digits,
                            ),
                            None => (PdfNumber::Host(x), 0),
                        };
                        // A retained ligature insertion can paint without owning
                        // source text. ActualText prevents glyph-name fallback from
                        // inventing another logical character during extraction.
                        native_pdf.clear();
                        if suppress_text {
                            native_pdf.extend_from_slice(b"/Span << /ActualText () >> BDC\n");
                        }
                        // Reuse only exact command fragments within this render.
                        // Position validation and the backend callback still run for
                        // every glyph; signed zero keeps its original PDF spelling.
                        let scale = horizontal_scale(*expansion);
                        let font = (font_id, size.to_bits(), *expansion);
                        if text_font != Some(font) {
                            text_prefix.clear();
                            put!(
                                text_prefix,
                                "BT /F{font_id} {} Tf {scale} 0 0 1 ",
                                geometry.size(size)
                            );
                            text_font = Some(font);
                        }
                        if text_baseline != Some(y.to_bits()) {
                            text_baseline_pdf.clear();
                            put!(text_baseline_pdf, "{}", geometry.coordinate(y));
                            text_baseline = Some(y.to_bits());
                        }
                        native_pdf.extend_from_slice(&text_prefix);
                        put!(native_pdf, "{anchor} ");
                        native_pdf.extend_from_slice(&text_baseline_pdf);
                        if shift == 0 {
                            put!(native_pdf, " Tm <{code:02X}> Tj ET\n");
                        } else {
                            put!(
                                native_pdf,
                                " Tm [{} <{code:02X}>] TJ ET\n",
                                -(shift as f64) / 10.
                            );
                        }
                        if suppress_text {
                            native_pdf.extend_from_slice(b"EMC\n");
                        }
                        let [dx, dy] = face.advance(index, size);
                        special_handler.paint_glyph(
                            SourcePaintGlyph {
                                character: *character,
                                x_bp: x,
                                y_bp: y,
                                advance_bp: dx * scale,
                                advance_y_bp: dy,
                                pdf: &native_pdf,
                                origin: *origin,
                            },
                            &mut content,
                        )?;
                    }
                }
                ShippedItem::Rule {
                    x_sp,
                    y_sp,
                    width_sp,
                    height_sp,
                    origin,
                } => {
                    let bottom = y_sp
                        .checked_add(*height_sp)
                        .ok_or("source rule coordinate overflow")?;
                    let (x, y) = geometry.position(*x_sp, bottom)?;
                    let width = geometry.length(*width_sp);
                    let height = geometry.length(*height_sp);
                    if width <= 0.0
                        || height <= 0.0
                        || width > f64::from(MAX_PAGE_POINTS) * 2.0
                        || height > f64::from(MAX_PAGE_POINTS) * 2.0
                    {
                        return Err("invalid source rule dimensions".into());
                    }
                    native_pdf.clear();
                    geometry.write_rule(&mut native_pdf, [x, y], [*width_sp, *height_sp]);
                    special_handler.paint_rule(
                        SourcePaintRule {
                            x_bp: x,
                            y_bp: y,
                            width_bp: width,
                            height_bp: height,
                            pdf: &native_pdf,
                            origin: *origin,
                        },
                        &mut content,
                    )?;
                }
                ShippedItem::Image {
                    image,
                    x_sp,
                    y_sp,
                    width_sp,
                    height_sp,
                    origin,
                } => {
                    let bottom = y_sp
                        .checked_add(*height_sp)
                        .ok_or("source image coordinate overflow")?;
                    let (x, y) = geometry.position(*x_sp, bottom)?;
                    let width = geometry.length(*width_sp);
                    let height = geometry.length(*height_sp);
                    if ((width <= 0.0 || height <= 0.0) && !matches!(image, SourceImage::Form(_)))
                        || width.abs() > f64::from(MAX_PAGE_POINTS) * 2.0
                        || height.abs() > f64::from(MAX_PAGE_POINTS) * 2.0
                    {
                        return Err("invalid source image dimensions".into());
                    }
                    native_pdf.clear();
                    let [origin_x, origin_y] = graphics.origin();
                    match image {
                        SourceImage::Form(form) => {
                            let id = *form_ids
                                .get(&Rc::as_ptr(form))
                                .ok_or("missing PDF form resource")?;
                            page_images.paint_form(
                                id,
                                geometry.coordinate(x).relative_to(origin_x),
                                geometry.coordinate(y).relative_to(origin_y),
                                &mut native_pdf,
                            );
                        }
                        SourceImage::Raster(raster)
                        | SourceImage::RasterWithInterpolation { image: raster, .. } => page_images
                            .paint(
                                rasters.resource(raster, image.raster_interpolation())?,
                                [
                                    geometry.size(width),
                                    geometry.size(height),
                                    geometry.coordinate(x).relative_to(origin_x),
                                    geometry.coordinate(y).relative_to(origin_y),
                                ],
                                &mut native_pdf,
                            ),
                        SourceImage::Pdf(page) => {
                            let [a, _, _, d, tx, ty] =
                                page.geometry().placement([x, y], [width, height]);
                            if geometry.digits.is_some()
                                && [tx, ty].iter().any(|offset| {
                                    (offset / geometry.sp_to_bp).abs() > f64::from(i32::MAX)
                                })
                            {
                                return Err(
                                    "included PDF placement exceeds the scaled-point range".into(),
                                );
                            }
                            let [w, h] = page.geometry().natural_sp();
                            page_images.paint(
                                forms.resource(page)?,
                                [
                                    geometry.form_scale(a, *width_sp, w),
                                    geometry.form_scale(d, *height_sp, h),
                                    geometry.coordinate(tx).relative_to(origin_x),
                                    geometry.coordinate(ty).relative_to(origin_y),
                                ],
                                &mut native_pdf,
                            )
                        }
                    };
                    special_handler.paint_image(
                        SourcePaintImage {
                            x_bp: x,
                            y_bp: y,
                            width_bp: width,
                            height_bp: height,
                            pdf: &native_pdf,
                            origin: *origin,
                        },
                        &mut content,
                    )?;
                }
                ShippedItem::Language { .. } | ShippedItem::MathBoundary { .. } => {}
                ShippedItem::PdfGraphics {
                    operation: PdfGraphicsOperation::FakeSpace,
                    x_sp,
                    y_sp,
                    ..
                } => {
                    let id = space_font_id()?;
                    resources.insert(id);
                    if let Some(precision) = precision {
                        let (_, y) = geometry.position(*x_sp, *y_sp)?;
                        let (movement, _) = text_run.native_position(
                            geometry.x_offset + *x_sp,
                            (y / geometry.sp_to_bp).round() as i64,
                            TextMetrics::new(SPACE_SIZE_SP, SPACE_ADVANCE_SP, 0)?,
                            precision,
                            None,
                            None,
                        );
                        text_run.show(&mut content, id, false, movement, 32);
                        text_run.end_string(&mut content);
                    } else {
                        geometry.standalone_space(&mut content, id, *x_sp, *y_sp)?;
                        text_run.previous_end = Some([*x_sp + SPACE_ADVANCE_SP, *y_sp]);
                    }
                }
                ShippedItem::PdfGraphics {
                    operation,
                    x_sp,
                    y_sp,
                    origin,
                } => {
                    let (x, y) = geometry.position(*x_sp, *y_sp)?;
                    let point = (
                        geometry.coordinate(x).value(),
                        geometry.coordinate(y).value(),
                    );
                    graphics
                        .write(operation, point, &mut content)
                        .inspect_err(|_| {
                            *failure_origin = Some(*origin);
                        })?;
                }
                ShippedItem::Special {
                    payload,
                    x_sp,
                    y_sp,
                    origin,
                } => {
                    let (x_bp, y_bp) = geometry.position(*x_sp, *y_sp)?;
                    special_handler.render(
                        SourceSpecial {
                            payload,
                            page_index,
                            x_bp,
                            y_bp,
                            origin: *origin,
                        },
                        &mut content,
                    )?;
                }
            }
            if content.len() > MAX_CONTENT {
                return Err("source PDF page content exceeds 256 MiB".into());
            }
        }
        text_run.finish(&mut content);
        graphics.native_paint(false, &mut content)?;
        if let Some(version) = graphics.required_version() {
            pdf.require_version(version, "PDF optional content /VE")?;
        }
        if is_page {
            special_handler.end_page(paint_page, &mut content)?;
        }
        if content.len() > MAX_CONTENT {
            return Err("source PDF page content exceeds 256 MiB".into());
        }
        let (mut page_marks, properties_id) = if is_page {
            let mut page_marks = special_handler.take_pdf_marks();
            let properties_id = if page_marks.properties.is_empty() {
                None
            } else {
                let id = allocate_id(&mut next_id)?;
                let entries = std::mem::take(&mut page_marks.properties);
                page_marks
                    .marks
                    .push(PdfMark::PageProperties { id, entries });
                Some(id)
            };
            (page_marks, properties_id)
        } else {
            (SourcePdfMarks::default(), None)
        };
        let mut body = Vec::new();
        content_bytes = content_bytes
            .checked_add(content.len())
            .ok_or("source PDF content size overflow")?;
        if content_bytes > MAX_CONTENT {
            return Err("source PDF content exceeds 256 MiB".into());
        }
        match surface {
            Surface::Page(_) => put!(
                body,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}]",
                geometry.paper(geometry.width),
                geometry.paper(geometry.height)
            ),
            Surface::Form { .. } => put!(
                body,
                " /Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {} {}] /Matrix [1 0 0 1 0 0]",
                geometry.coordinate(geometry.width),
                geometry.coordinate(geometry.height)
            ),
        }
        let mut at_source = |dictionary| {
            *failure_origin = Some(entries.origin_for(dictionary));
        };
        if !use_pdf_page_dimensions && (entries.resources.is_some() || entries.attributes.is_some())
        {
            return Err("pdfTeX dictionaries require the native PDF backend".into());
        }
        entries
            .check_attributes()
            .inspect_err(|_| at_source(entries.attributes))?;
        entries
            .check_resources(!resources.is_empty(), &page_images)
            .inspect_err(|_| at_source(entries.resources))?;
        objects
            .append(&mut body, entries.attributes)
            .inspect_err(|_| at_source(entries.attributes))?;
        body.extend_from_slice(b" /Resources <<");
        if !resources.is_empty() {
            body.extend_from_slice(b" /Font <<");
            for id in resources {
                put!(body, " /F{id} {id} 0 R");
            }
            body.extend_from_slice(b" >>");
        }
        page_images.write_resources(&mut body);
        objects
            .append(&mut body, entries.resources)
            .inspect_err(|_| at_source(entries.resources))?;
        if let Some(properties_id) = properties_id {
            put!(body, " /Properties {properties_id} 0 R");
        }
        body.extend_from_slice(b" >>");
        if let Surface::Form { form, .. } = surface {
            let id = form_ids[&Rc::as_ptr(form)];
            pdf.generated_stream(id, &content, None, &body, form.pdf_stream_compression)?;
            continue;
        }
        let (page_id, content_id) = page_objects[page_index];
        put!(body, " /Contents {content_id} 0 R");
        page_images.write_group(&mut body);
        let links = pages[page_index].pdf_marks();
        if !links.is_empty() {
            if !use_pdf_page_dimensions {
                return Err("pdfTeX links require the native PDF backend".into());
            }
            links::append(
                &mut page_marks,
                links,
                &geometry,
                page_index,
                &mut reserved_links,
            )?;
        }
        entries
            .check_page_marks(&page_images, &page_marks)
            .inspect_err(|_| at_source(entries.attributes))?;
        if !page_marks.is_empty() {
            marks.get_or_insert_with(MarkWriter::default).collect(
                page_marks,
                &mut next_id,
                Some((page_index, &mut body)),
            )?;
        }
        body.extend_from_slice(b" >>\n");
        let compression = pages[page_index].pdf_stream_compression;
        pdf.write_object(page_id, &body, PdfObjectCompression::Native, compression);
        pdf.generated_stream(content_id, &content, None, b"", compression)?;
        // Avoid retaining an unusually large page while painting later pages.
        if content.capacity() > MAX_RETAINED_CONTENT_BYTES {
            content = Vec::new();
        }
    }
    special_handler.end_document()?;
    if !reserved_links.is_empty() {
        return Err("unresolved PDF link annotation reference".into());
    }
    objects.write(&mut pdf)?;
    let last_marks = special_handler.take_pdf_marks();
    if !last_marks.is_empty() {
        marks
            .get_or_insert_with(MarkWriter::default)
            .collect(last_marks, &mut next_id, None)?;
    }
    let pdf = if marks.is_some() || settings.catalog.is_some() || settings.info.is_some() {
        marks.unwrap_or_default().finish(
            pdf,
            &page_objects,
            &mut next_id,
            settings,
            first_page_rect,
            &objects,
        )
    } else {
        pdf.finish()
    }?;
    if let Some(origin) = native_specials.first_paper {
        warnings.notices.push((
            origin,
            "Native PDF uses its own page dimensions and ignores dvips papersize specials".into(),
        ));
    }
    Ok(PaintedSourcePages {
        warnings,
        pdf,
        first_page_size_bp: [page_geometry[0].width, page_geometry[0].height]
            .map(|size| page_geometry[0].paper(size).value()),
    })
}

pub(super) fn allocate_id(next: &mut u32) -> Result<u32, String> {
    let result = *next;
    *next = next
        .checked_add(1)
        .ok_or("source PDF object numbering overflow")?;
    Ok(result)
}

fn glyph_key<'a>(
    font: &'a FontBinding<'_>,
    character: char,
    components: Option<&[ShippedGlyphComponent]>,
    logical: Option<String>,
    native: Option<&BTreeMap<u16, PaintFont>>,
    tex_slot: Option<u8>,
) -> Result<GlyphKey<'a>, String> {
    let mapping = font.glyphs.get(&character).ok_or_else(|| {
        format!(
            "source font {} has no explicit glyph/Unicode mapping for slot U+{:04X}",
            font.id, character as u32
        )
    })?;
    if mapping.glyph_name.is_empty() || mapping.glyph_name == ".notdef" {
        return Err(format!(
            "source font {} slot U+{:04X} maps to a missing glyph",
            font.id, character as u32
        ));
    }
    let ligature = |text: String| {
        // A virtual packet has already divided its text among physical glyphs.
        // Match only the components this glyph owns, never an empty insertion.
        if native.is_some_and(|fonts| {
            fonts[&font.id].use_ligature_mapping(character, &mapping.glyph_name, &text)
        }) {
            Cow::Borrowed(mapping.unicode.as_str())
        } else {
            Cow::Owned(text)
        }
    };
    let unicode = if matches!(font.program, FontProgram::Bitmap(_)) {
        // A PK slot has no intrinsic character name or component encoding.
        Cow::Borrowed(mapping.unicode.as_str())
    } else if let Some(text) = logical {
        ligature(text)
    } else if let Some(parts) = components {
        let mut text = String::new();
        let mut units = 0usize;
        for component in parts {
            let part = font.glyphs.get(&component.character).ok_or_else(|| {
                format!(
                    "source font {} lacks Unicode for ligature component U+{:04X}",
                    font.id, component.character as u32
                )
            })?;
            let count = unicode_units(&part.unicode).ok_or_else(|| {
                format!("source font {} needs 1..256 UTF-16 units of explicit ligature-component Unicode", font.id)
            })?;
            units += count;
            if units > MAX_UNICODE_UNITS {
                return Err("source PDF logical glyph text exceeds 256 UTF-16 units".into());
            }
            text.push_str(&part.unicode);
        }
        ligature(text)
    } else {
        // Internally resolved picture-font pieces carry no text. Preserve
        // the nonempty contract for arbitrary caller-supplied font maps.
        if !(native.is_some() && mapping.unicode.is_empty())
            && unicode_units(&mapping.unicode).is_none()
        {
            return Err(format!(
                "source font {} glyph /{} needs 1..256 UTF-16 units of explicit Unicode",
                font.id, mapping.glyph_name
            ));
        }
        // Bindings remain immutable throughout rendering. Ordinary glyphs can
        // borrow their explicit mappings during both collection and painting.
        Cow::Borrowed(mapping.unicode.as_str())
    };
    if unicode.encode_utf16().count() > MAX_UNICODE_UNITS {
        return Err(format!(
            "source font {} glyph /{} needs 1..256 UTF-16 units of explicit Unicode",
            font.id, mapping.glyph_name
        ));
    }
    if mapping.glyph_name.len() > 65_535 {
        return Err("source PDF glyph name exceeds 65535 bytes".into());
    }
    Ok(GlyphKey {
        name: &mapping.glyph_name,
        unicode,
        tex_slot,
    })
}

fn unicode_units(text: &str) -> Option<usize> {
    // Check before cloning caller strings or appending a ligature component.
    // Four UTF-8 bytes per UTF-16 unit is a conservative allocation bound.
    if text.is_empty() || text.len() > MAX_UNICODE_UNITS * 4 {
        return None;
    }
    let count = text.encode_utf16().take(MAX_UNICODE_UNITS + 1).count();
    (count <= MAX_UNICODE_UNITS).then_some(count)
}

fn decode_programs<'a>(
    fonts: impl ExactSizeIterator<Item = (u16, &'a FontBinding<'a>)>,
) -> BTreeMap<u16, Result<Type1Program, String>> {
    const MIN_FACES: usize = 8;
    const MAX_LOOKAHEAD: usize = 64;

    let mut decoded = BTreeMap::new();
    if fonts.len() < MIN_FACES || cfg!(target_family = "wasm") {
        return decoded;
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    if workers == 1 {
        return decoded;
    }

    // Stop before bitmap fonts because their byte charge depends on the selected glyphs.
    let mut seen = BTreeSet::new();
    let mut jobs = Vec::new();
    let mut remaining = MAX_FONT_BYTES.min(4 * 1024 * 1024);
    for (id, binding) in fonts {
        let FontProgram::Type1(face) = binding.program else {
            break;
        };
        if !seen.insert(std::ptr::from_ref(face)) {
            continue;
        }
        let Some(left) = remaining.checked_sub(face.program_bytes().len()) else {
            break;
        };
        if face.paint_type() != 0 || jobs.len() == MAX_LOOKAHEAD {
            break;
        }
        remaining = left;
        jobs.push((id, face));
    }
    if jobs.len() < MIN_FACES {
        return decoded;
    }

    // Only prepare_type1 can report a decode error in font order. It also
    // decodes any missing results if the OS declines a thread.
    std::thread::scope(|scope| {
        let mut chunks = jobs.chunks(jobs.len().div_ceil(workers));
        let local = chunks.next().unwrap();
        let mut handles = Vec::new();
        for chunk in chunks {
            if let Ok(handle) = std::thread::Builder::new().spawn_scoped(scope, move || {
                chunk
                    .iter()
                    .map(|&(id, face)| (id, face.decode_program()))
                    .collect::<Vec<_>>()
            }) {
                handles.push(handle);
            }
        }
        decoded.extend(local.iter().map(|&(id, face)| (id, face.decode_program())));
        for handle in handles {
            decoded.extend(handle.join().expect("Type 1 decoder panicked"));
        }
    });
    decoded
}

fn prepare_type1<'a, 'key>(
    id: u16,
    face: &'a Type1Font,
    keys: &[GlyphKey<'key>],
    programs: &mut BTreeMap<usize, CachedProgram<'key>>,
    decoded: Option<Result<Type1Program, String>>,
    next_id: &mut u32,
    font_bytes: &mut usize,
) -> Result<PreparedType1<'a>, String> {
    let matrix = face.font_matrix();
    // Identity is the immutable font object, never its PostScript name.
    // One PFB can serve many TeX sizes and reencodings without decrypting
    // or embedding its program repeatedly. Equal separate objects remain
    // valid separate resources; callers may intern their font objects.
    let identity = std::ptr::from_ref(face) as usize;
    let write_program = !programs.contains_key(&identity);
    if write_program {
        *font_bytes = font_bytes
            .checked_add(face.program_bytes().len())
            .ok_or("source PDF embedded font size overflow")?;
        if *font_bytes > MAX_FONT_BYTES {
            return Err("source PDF embedded font programs exceed 256 MiB".into());
        }
        if face.paint_type() != 0 {
            return Err(format!(
                "Type 1 PaintType {} font {} requires a stroke backend",
                face.paint_type(),
                face.postscript_name()
            ));
        }
        let program = decoded
            .unwrap_or_else(|| face.decode_program())
            .map_err(|error| format!("source font {id} ({}): {error}", face.postscript_name()))?;
        if matrix.iter().any(|value| !value.is_finite())
            || matrix[0] * matrix[3] - matrix[1] * matrix[2] == 0.0
        {
            return Err(format!("source font {id} has an invalid FontMatrix"));
        }
        if matrix[3] == 0.0 {
            return Err(format!(
                "source font {id} has unsupported zero vertical FontMatrix scale; a native outline PDF backend is required"
            ));
        }
        let bbox = transformed_bbox(face.font_bbox(), matrix)?;
        // A cap-height bound is optional for symbolic fonts. Observe /H's
        // enclosing control bounds; never substitute an unrelated glyph.
        let cap_height = program.outline("H").ok().and_then(|outline| {
            transformed_bbox(outline.bounds, matrix)
                .ok()
                .map(|bounds| bounds[3])
        });
        programs.insert(
            identity,
            CachedProgram {
                program,
                widths: BTreeMap::new(),
                bbox,
                cap_height,
                file_id: allocate_id(next_id)?,
                descriptor_id: allocate_id(next_id)?,
            },
        );
    }
    let cached = programs.get_mut(&identity).expect("inserted font identity");
    let mut widths = Vec::with_capacity(keys.len());
    let mut vertical_advances = Vec::with_capacity(keys.len());
    for key in keys {
        let width = if let Some(width) = cached.widths.get(key.name) {
            *width
        } else {
            let glyph = cached
                .program
                .outline(key.name)
                .map_err(|error| format!("source font {id} glyph /{}: {error}", key.name))?;
            let width = [
                (matrix[0] * glyph.advance[0] + matrix[2] * glyph.advance[1]) * 1000.0,
                (matrix[1] * glyph.advance[0] + matrix[3] * glyph.advance[1]) * 1000.0,
            ];
            if width
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 1_000_000_000.0)
            {
                return Err(format!(
                    "source font {id} glyph /{} has invalid width",
                    key.name
                ));
            }
            cached.widths.insert(key.name, width);
            width
        };
        widths.push(width[0]);
        vertical_advances.push(width[1]);
    }
    Ok(PreparedType1 {
        face,
        widths,
        vertical_advances,
        bbox: cached.bbox,
        cap_height: cached.cap_height,
        file_id: cached.file_id,
        descriptor_id: cached.descriptor_id,
        stream: write_program.then(|| ProgramStream::Raw(face.program_bytes())),
    })
}

fn transformed_bbox(bbox: [f64; 4], matrix: [f64; 6]) -> Result<[f64; 4], String> {
    let mut result = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for x in [bbox[0], bbox[2]] {
        for y in [bbox[1], bbox[3]] {
            let p = [
                (matrix[0] * x + matrix[2] * y + matrix[4]) * 1000.0,
                (matrix[1] * x + matrix[3] * y + matrix[5]) * 1000.0,
            ];
            if p.iter()
                .any(|value| !value.is_finite() || value.abs() > 1_000_000_000.0)
            {
                return Err("Type 1 transformed FontBBox exceeds PDF geometry limits".into());
            }
            result[0] = result[0].min(p[0]);
            result[1] = result[1].min(p[1]);
            result[2] = result[2].max(p[0]);
            result[3] = result[3].max(p[1]);
        }
    }
    Ok(result)
}

fn compress_programs(
    fonts: &mut BTreeMap<u16, PreparedFont<'_>>,
    compression: PdfStreamCompression,
) {
    const MIN_STREAMS: usize = 8;
    const MIN_BYTES: usize = 256 * 1024;
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    const MAX_STREAMS: usize = 64;

    if cfg!(target_family = "wasm") || fonts.len() < MIN_STREAMS {
        return;
    }
    let mut jobs = Vec::new();
    let mut bytes = 0;
    for font in fonts.values_mut() {
        let FontProgram::Type1(program) = &mut font.program else {
            continue;
        };
        let Some(stream) = &mut program.stream else {
            continue;
        };
        let len = program.face.program_bytes().len();
        if len > MAX_BYTES - bytes || jobs.len() == MAX_STREAMS {
            break;
        }
        bytes += len;
        jobs.push(stream);
    }
    if jobs.len() < MIN_STREAMS || bytes < MIN_BYTES {
        return;
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    #[cfg(test)]
    let workers = font_tests::WORKERS.get().unwrap_or(workers);
    if workers == 1 || !jobs[0].compress(compression) {
        return;
    }
    let encode = |chunk: &mut [&mut ProgramStream<'_>]| {
        for stream in chunk {
            stream.compress(compression);
        }
    };
    std::thread::scope(|scope| {
        let chunk_size = (jobs.len() - 1).div_ceil(workers);
        let mut chunks = jobs[1..].chunks_mut(chunk_size);
        let local = chunks.next().unwrap();
        for chunk in chunks {
            #[cfg(test)]
            if let Some(n) = font_tests::REFUSED.get() {
                font_tests::REFUSED.set(Some(n + 1));
                continue;
            }
            // Unstarted chunks stay raw. The ordered writer handles them inline.
            let _ = std::thread::Builder::new().spawn_scoped(scope, move || encode(chunk));
        }
        encode(local);
    });
}

fn embed_font(
    pdf: &mut Pdf,
    font: &mut PreparedFont<'_>,
    metrics: Option<&ScaledTfm>,
    objects: &NumberedObjects<'_>,
) -> Result<(), String> {
    let entries = match &mut font.program {
        FontProgram::Type1(face) => embed_type1(pdf, face, metrics)?,
        FontProgram::Bitmap(bitmap) => bitmap.write(pdf, font.attributes)?,
    };
    for (bank, ((font_id, unicode_id), keys)) in
        font.banks.iter().zip(font.keys.chunks(256)).enumerate()
    {
        let mut body = Vec::with_capacity(192 + keys.len() * 12);
        let start = bank * 256;
        let first = font.code(start);
        let last = font.code(start + keys.len() - 1);
        put!(
            body,
            "<< /Type /Font {entries} /FirstChar {first} /LastChar {last} /Widths ["
        );
        let mut next = first;
        for (index, key) in keys.iter().enumerate() {
            let code = font.code(start + index);
            for _ in next..code {
                body.extend_from_slice(b" 0");
            }
            next = code + 1;
            if let FontProgram::Bitmap(bitmap) = &font.program {
                put!(body, " {}", bitmap.width(index));
            } else if let (Some(metrics), Some(slot)) = (metrics, key.tex_slot) {
                let glyph = metrics.glyph(slot).ok_or("missing source font width")?;
                let width = TextMetrics::new(metrics.size_sp(), glyph.width_sp, 0)?.width;
                put!(body, " {}", Decimal(width as f64 / 10.));
            } else if let FontProgram::Type1(face) = &font.program {
                body.push(b' ');
                push_fixed::<8>(&mut body, face.widths[start + index]);
            }
        }
        body.extend_from_slice(b" ]");
        if let FontProgram::Type1(face) = &font.program {
            put!(body, " /FontDescriptor {} 0 R", face.descriptor_id);
        }
        put!(body, " /Encoding << /Type /Encoding /Differences [{first}");
        next = first;
        for (index, key) in keys.iter().enumerate() {
            let code = font.code(start + index);
            if code != next {
                put!(body, " {code}");
            }
            body.extend_from_slice(b" /");
            push_pdf_name(&mut body, key.name.as_bytes());
            next = code + 1;
        }
        body.extend_from_slice(b" ] >>");
        objects.append(&mut body, font.attributes)?;
        if let Some(unicode_id) = unicode_id {
            put!(body, " /ToUnicode {unicode_id} 0 R");
        }
        body.extend_from_slice(b" >>\n");
        pdf.object(*font_id, &body);
        if let Some(unicode_id) = unicode_id {
            pdf.generated_stream(
                *unicode_id,
                &unicode_cmap(keys, font.source_codes),
                None,
                b"",
                pdf.final_compression,
            )?;
        }
    }
    Ok(())
}

// pdfTeX's space face is fixed at 10 pt, independent of the surrounding font.
// A single unpainted Type 3 glyph needs no external font file or map entry.
const SPACE_SIZE_SP: i64 = 10 * 65_536;
const SPACE_ADVANCE_SP: i64 = SPACE_SIZE_SP * 333 / 1000;

fn embed_space_font(pdf: &mut Pdf, [id, glyph, cmap]: [u32; 3]) -> Result<(), String> {
    let font = format!(
        "<< /Type /Font /Subtype /Type3 /Name /LatechSpace /FontBBox [0 0 333 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 32 /LastChar 32 /Widths [333] \
         /Encoding << /Type /Encoding /Differences [32 /space] >> /Resources << >> \
         /CharProcs << /space {glyph} 0 R >> /ToUnicode {cmap} 0 R >>\n"
    );
    pdf.object(id, font.as_bytes());
    pdf.generated_stream(
        glyph,
        b"333 0 0 0 333 1000 d1\n",
        None,
        b"",
        pdf.final_compression,
    )?;
    pdf.generated_stream(
        cmap,
        &unicode_cmap(&[GlyphKey::space()], true),
        None,
        b"",
        pdf.final_compression,
    )
}

fn embed_type1(
    pdf: &mut Pdf,
    font: &mut PreparedType1<'_>,
    metrics: Option<&ScaledTfm>,
) -> Result<String, String> {
    let face = font.face;
    let name = pdf_name(face.postscript_name());
    if let Some(stream) = font.stream.take() {
        let mut entries = Vec::new();
        put!(
            entries,
            " /Length2 {} /Length3 {}",
            face.encrypted_len(),
            face.trailer_len()
        );
        let length1 = Some(face.clear_len());
        match stream {
            ProgramStream::Raw(bytes) => {
                pdf.generated_stream(
                    font.file_id,
                    bytes,
                    length1,
                    &entries,
                    pdf.final_compression,
                )?;
            }
            ProgramStream::Compressed(encoded) => {
                pdf.compressed_stream(font.file_id, &encoded, length1, &entries);
            }
        }
        let italic = face.italic_angle().unwrap_or(0.0);
        if !italic.is_finite() {
            return Err("Type 1 font has nonfinite ItalicAngle".into());
        }
        // Explicit reencoding may include symbols outside Adobe Standard Latin.
        let flags =
            4 | u32::from(face.is_fixed_pitch() == Some(true)) | if italic != 0.0 { 64 } else { 0 };
        let mut descriptor = Vec::with_capacity(256);
        put!(
            descriptor,
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox ["
        );
        for (index, value) in font.bbox.into_iter().enumerate() {
            if index != 0 {
                descriptor.push(b' ');
            }
            push_fixed::<8>(&mut descriptor, value);
        }
        descriptor.extend_from_slice(b"] /ItalicAngle ");
        push_fixed::<8>(&mut descriptor, italic);
        let cap_height = if let Some(metrics) = metrics {
            // pdfTeX samples physical TFM slots even for symbol fonts. The
            // full FontBBox can span several lines for extensible delimiters.
            let (_, font_sp) = TextMetrics::size(metrics.size_sp())?;
            let units = |sp| scaled_ratio(sp, font_sp, 1000).0;
            let height = |slot| units(metrics.glyph(slot).map_or(0, |g| g.height_sp));
            let depth = units(metrics.glyph(b'y').map_or(0, |g| g.depth_sp));
            put!(
                descriptor,
                " /Ascent {} /Descent {} /XHeight {}",
                height(b'h'),
                -depth.max(0),
                units(metrics.fontdimen(5).unwrap_or(0))
            );
            Some(height(b'H') as f64)
        } else {
            descriptor.extend_from_slice(b" /Ascent ");
            push_fixed::<8>(&mut descriptor, font.bbox[3]);
            descriptor.extend_from_slice(b" /Descent ");
            push_fixed::<8>(&mut descriptor, font.bbox[1]);
            font.cap_height
        };
        put!(descriptor, " /StemV 0 /FontFile {} 0 R", font.file_id);
        if let Some(height) = cap_height {
            descriptor.extend_from_slice(b" /CapHeight ");
            push_fixed::<8>(&mut descriptor, height);
        }
        descriptor.extend_from_slice(b" >>\n");
        pdf.object(font.descriptor_id, &descriptor);
    }
    Ok(format!("/Subtype /Type1 /BaseFont /{name}"))
}

fn unicode_cmap(keys: &[GlyphKey<'_>], source_codes: bool) -> Vec<u8> {
    let header = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /LatechSourceUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n";
    let mut out = Vec::with_capacity(header.len() + 96 + 12 * keys.len());
    out.extend_from_slice(header);
    for (chunk, entries) in keys.chunks(100).enumerate() {
        let count = entries.iter().filter(|key| !key.unicode.is_empty()).count();
        if count == 0 {
            continue;
        }
        put!(out, "{count} beginbfchar\n");
        for (index, key) in entries.iter().enumerate() {
            // Empty ownership is represented by an ActualText marked-content
            // sequence at paint time, never an invalid empty CMap destination.
            if key.unicode.is_empty() {
                continue;
            }
            let code = if source_codes {
                usize::from(key.tex_slot.expect("checked source CMap slot"))
            } else {
                chunk * 100 + index
            };
            out.extend_from_slice(&[b'<', HEX[code >> 4], HEX[code & 15], b'>', b' ', b'<']);
            for unit in key.unicode.encode_utf16() {
                hex_u16(&mut out, unit);
            }
            out.extend_from_slice(b">\n");
        }
        out.extend_from_slice(b"endbfchar\n");
    }
    out.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

fn page_dimension(parameter: i64, extent: i64, offset: i64) -> Result<i64, String> {
    if parameter != 0 {
        return Ok(parameter);
    }
    offset
        .checked_mul(2)
        .and_then(|margin| extent.checked_add(margin))
        .ok_or_else(|| "source PDF automatic paper size overflow".into())
}

const HUNDRED_BP: i64 = 6_578_176;

// pdftex.web divide_scaled rounds ties away from zero and retains the
// represented distance in scaled points for the next text adjustment.
#[inline]
fn scaled_ratio(value: i64, divisor: i64, scale: i64) -> (i64, i64) {
    // TeX dimensions fit in a signed word. Two such factors leave room
    // for the rounding bias in i64. Keep wide arithmetic for larger offsets.
    if [value, divisor, scale]
        .iter()
        .all(|&n| i32::try_from(n).is_ok())
    {
        let numerator = value * scale;
        if numerator.abs() < (divisor + 1) / 2 {
            return (0, 0);
        }
        let rounded = (numerator + numerator.signum() * (divisor / 2)) / divisor;
        let residual = numerator - rounded * divisor;
        return (rounded, value - residual / scale);
    }
    let numerator = i128::from(value) * i128::from(scale);
    let denominator = i128::from(divisor);
    let rounded = (numerator + numerator.signum() * (denominator / 2)) / denominator;
    let residual = numerator - rounded * denominator;
    (
        rounded as i64,
        value - (residual / i128::from(scale)) as i64,
    )
}

fn horizontal_scale(expansion: i16) -> f64 {
    f64::from(1000 + i32::from(expansion)) / 1000.
}

pub(crate) fn expanded_distance(distance: i64, expansion: i16) -> i64 {
    if expansion == 0 {
        return distance;
    }
    scaled_ratio(distance, 1000, 1000 + i64::from(expansion)).0
}

// Both glyph widths and TJ adjustments are in unexpanded text space. pdfTeX
// rounds the inverse transform, the em fraction and the scaled distance in turn.
fn text_distance(distance: i64, font_sp: i64, units: i64, expansion: i16) -> (i64, i64) {
    if expansion == 0 {
        return scaled_ratio(distance, font_sp, units);
    }
    let natural = scaled_ratio(distance, 1000 + i64::from(expansion), 1000).0;
    let em = scaled_ratio(natural, font_sp, units).0;
    let represented = scaled_ratio(em, units, font_sp).0;
    (em, expanded_distance(represented, expansion))
}

// /Widths uses the first painted size. TJ corrections always use the current
// size. Both round advances to ten-thousandths of an em.
#[derive(Clone, Copy)]
struct TextMetrics {
    font_size: i64,
    font_sp: i64,
    width: i64,
    advance_sp: i64,
    expansion: i16,
}

impl TextMetrics {
    fn size(size: i64) -> Result<(i64, i64), String> {
        let (font_size, font_sp) = scaled_ratio(size, HUNDRED_BP, 1_000_000);
        if font_size == 0 || font_sp <= 0 {
            return Err("PDF font size rounds to zero at four decimal places".into());
        }
        Ok((font_size, font_sp))
    }

    fn new(size: i64, advance: i64, expansion: i16) -> Result<Self, String> {
        if expansion <= -1000 {
            return Err("invalid horizontal font expansion".into());
        }
        let (font_size, font_sp) = Self::size(size)?;
        let (width, advance_sp) = text_distance(advance, font_sp, 10_000, expansion);
        Ok(Self {
            font_size,
            font_sp,
            width,
            advance_sp,
            expansion,
        })
    }
}

#[derive(Clone, Copy)]
struct TextPrecision {
    scale: i64,
    min_step: i64,
}

impl TextPrecision {
    fn new(digits: u8) -> Self {
        let scale = 10_i64.pow(u32::from(digits));
        let min_step = (HUNDRED_BP + 50 * scale) / (100 * scale);
        Self { scale, min_step }
    }
}

#[derive(PartialEq)]
struct TextString {
    font_id: u32,
    font_size: i64,
    suppress_text: bool,
}

enum TextMove {
    Line { x: f64, y: f64, matrix: Option<i16> },
    Adjust(i64),
}

fn is_word_gap(distance_sp: i64, minimum_sp: Option<i64>) -> bool {
    // pdfTeX tolerates a tenth of a big point below the fully shrunk space.
    minimum_sp.is_some_and(|minimum| distance_sp >= minimum - HUNDRED_BP / 1000)
}

#[derive(Default)]
struct TextRun {
    previous_end: Option<[i64; 2]>,
    line_x_sp: i64,
    line_y_sp: i64,
    baseline: i64,
    font_size: i64,
    expansion: i16,
    anchor: i64,
    next_sp: i64,
    offset: i64,
    object_open: bool,
    string: Option<TextString>,
}

impl TextRun {
    fn end_string(&mut self, out: &mut Vec<u8>) {
        if let Some(string) = self.string.take() {
            out.extend_from_slice(b">] TJ\n");
            if string.suppress_text {
                out.extend_from_slice(b"EMC\n");
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<u8>) {
        if self.object_open {
            self.end_string(out);
            out.extend_from_slice(b"ET\n");
        }
        *self = Self::default();
    }

    fn show(
        &mut self,
        out: &mut Vec<u8>,
        font_id: u32,
        suppress_text: bool,
        movement: TextMove,
        code: usize,
    ) {
        let adjust = match movement {
            TextMove::Line { x, y, matrix } => {
                if self.object_open {
                    self.end_string(out);
                } else {
                    out.extend_from_slice(b"BT ");
                    self.object_open = true;
                }
                let (x, y) = (Decimal(x), Decimal(y));
                if let Some(expansion) = matrix {
                    put!(
                        out,
                        "{} 0 0 1 {x} {y} Tm\n",
                        Decimal(horizontal_scale(expansion))
                    );
                } else {
                    put!(out, "{x} {y} Td\n");
                }
                0
            }
            TextMove::Adjust(delta) => delta,
        };
        let string = TextString {
            font_id,
            font_size: self.font_size,
            suppress_text,
        };
        if self.string.as_ref() != Some(&string) {
            self.end_string(out);
            put!(
                out,
                "/F{font_id} {} Tf\n",
                Decimal(self.font_size as f64 / 10_000.)
            );
            if suppress_text {
                out.extend_from_slice(b"/Span << /ActualText () >> BDC\n");
            }
            out.push(b'[');
            if adjust != 0 {
                put!(out, "{}", -adjust);
            }
            out.push(b'<');
            self.string = Some(string);
        } else if adjust != 0 {
            put!(out, ">{}<", -adjust);
        }
        out.extend_from_slice(&[HEX[code >> 4], HEX[code & 15]]);
    }

    // Td is relative to the previous *represented* line origin. Glyphs and
    // TJ corrections advance the text matrix, leaving that origin unchanged.
    fn native_position(
        &mut self,
        x: i64,
        y: i64,
        metrics: TextMetrics,
        precision: TextPrecision,
        minimum_space: Option<i64>,
        encoded_space: Option<EncodedSpace>,
    ) -> (TextMove, bool) {
        self.font_size = metrics.font_size;
        let (adjust, distance) =
            text_distance(x - self.next_sp, metrics.font_sp, 1000, metrics.expansion);
        let dy = y - self.line_y_sp;
        let TextPrecision { scale, min_step } = precision;
        let insert_space =
            self.object_open && dy.abs() < min_step && is_word_gap(distance, minimum_space);
        let movement = if !self.object_open
            || (insert_space && encoded_space.is_none())
            || dy.abs() >= min_step
            || adjust.abs() >= 32_768
            || self.expansion != metrics.expansion
        {
            // Tm replaces the matrix at an absolute position. Restore the identity
            // this way as well, since Td would still move in expanded text space.
            let absolute = self.expansion != 0 || metrics.expansion != 0;
            self.expansion = metrics.expansion;
            if absolute {
                self.line_x_sp = 0;
                self.line_y_sp = 0;
            }
            let (dx, horizontal) = scaled_ratio(x - self.line_x_sp, HUNDRED_BP, 100 * scale);
            let (dy, vertical) = if absolute || dy.abs() >= min_step {
                scaled_ratio(y - self.line_y_sp, HUNDRED_BP, 100 * scale)
            } else {
                (0, 0)
            };
            self.line_x_sp += horizontal;
            self.line_y_sp += vertical;
            self.next_sp = self.line_x_sp;
            TextMove::Line {
                x: dx as f64 / scale as f64,
                y: dy as f64 / scale as f64,
                matrix: absolute.then_some(self.expansion),
            }
        } else {
            self.next_sp += distance;
            let advance = encoded_space
                .filter(|_| insert_space)
                .map_or(0, |space| space.width);
            TextMove::Adjust(adjust - advance)
        };
        self.next_sp += metrics.advance_sp;
        (movement, insert_space)
    }

    // Both the PDF font size (bp) and glyph advance (em) have four decimals.
    const ANCHOR_SCALE: i64 = 10_000 * 10_000;

    // The standalone glyph callback needs a cumulative shift from the anchor.
    // Native strings use only the relative TJ correction in thousandths of an em.
    fn standalone_position(
        &mut self,
        x: i64,
        baseline: i64,
        metrics: TextMetrics,
        digits: u8,
    ) -> (PdfNumber, i64) {
        let TextMetrics {
            font_size,
            font_sp,
            width,
            advance_sp,
            expansion,
        } = metrics;
        let (adjust, distance) = text_distance(x - self.next_sp, font_sp, 1000, expansion);
        let reset = self.font_size == 0
            || self.baseline != baseline
            || self.expansion != expansion
            || adjust.abs() >= 32_768;
        if reset {
            let scale = 10_i64.pow(u32::from(digits));
            let (origin, represented) = scaled_ratio(x, HUNDRED_BP, 100 * scale);
            self.anchor = origin * (Self::ANCHOR_SCALE / scale);
            self.next_sp = represented;
            self.offset = 0;
            self.baseline = baseline;
        } else {
            // Tf preserves the text position. Close the old em offset in bp
            // before applying the next TJ adjustment in the new font size.
            if self.font_size != font_size {
                self.anchor += expanded_distance(self.offset * self.font_size, expansion);
                self.offset = 0;
            }
            self.next_sp += distance;
            self.offset += adjust * 10;
        }
        self.font_size = font_size;
        self.expansion = expansion;
        let shift = self.offset;
        self.next_sp += advance_sp;
        self.offset += width;
        let anchor = self.anchor as f64 / Self::ANCHOR_SCALE as f64;
        (PdfNumber::Decimal(anchor), shift)
    }
}

#[derive(Clone, Copy)]
pub(super) enum PdfNumber {
    Host(f64),
    Decimal(f64),
}

impl PdfNumber {
    fn value(self) -> f64 {
        match self {
            Self::Host(value) | Self::Decimal(value) => value,
        }
    }

    // Subtract after rounding so an image at the matrix pivot has zero offset.
    fn relative_to(self, origin: f64) -> Self {
        match self {
            Self::Host(value) => Self::Host(value - origin),
            Self::Decimal(value) => Self::Decimal(value - origin),
        }
    }

    fn from_sp(sp: f64, digits: u8) -> Self {
        // Recover integral scaled points before rounding a coordinate difference.
        let scale = 10_i64.pow(u32::from(digits));
        let (rounded, _) = scaled_ratio(sp.round() as i64, HUNDRED_BP, 100 * scale);
        Self::Decimal(rounded as f64 / scale as f64)
    }
}

impl fmt::Display for PdfNumber {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Host(value) => write!(out, "{value:.10}"),
            Self::Decimal(value) => Decimal(value).fmt(out),
        }
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    width: f64,
    height: f64,
    x_offset: i64,
    y_offset: i64,
    sp_to_bp: f64,
    digits: Option<u8>,
}
impl Geometry {
    fn standalone_space(&self, out: &mut Vec<u8>, id: u32, x: i64, y: i64) -> Result<(), String> {
        let (x, y) = self.position(x, y)?;
        put!(
            out,
            "BT /F{id} {} Tf {} {} Td ( ) Tj ET\n",
            self.size(self.length(SPACE_SIZE_SP)),
            self.coordinate(x),
            self.coordinate(y)
        );
        Ok(())
    }

    fn coordinate(&self, value: f64) -> PdfNumber {
        match self.digits {
            Some(digits) => PdfNumber::from_sp(value / self.sp_to_bp, digits),
            None => PdfNumber::Host(value),
        }
    }

    fn paper(&self, value: f64) -> PdfNumber {
        match self.digits {
            Some(digits) => {
                // Magnification is in thousandths. Paper uses the magnified
                // dimension rounded to a scaled point before conversion to bp.
                let thousandths = (value * 1000. / SP_TO_BP).round();
                PdfNumber::from_sp(thousandths / 1000., digits)
            }
            None => PdfNumber::Host(value),
        }
    }

    fn size(&self, value: f64) -> PdfNumber {
        match self.digits {
            Some(_) => PdfNumber::from_sp(value / self.sp_to_bp, 4),
            None => PdfNumber::Host(value),
        }
    }

    fn form_scale(&self, value: f64, extent: i64, natural: i64) -> PdfNumber {
        match self.digits {
            Some(_) => PdfNumber::Decimal(
                (extent as f64 * 1_000_000. / natural as f64).round() / 1_000_000.,
            ),
            None => PdfNumber::Host(value),
        }
    }

    fn write_rule(&self, out: &mut Vec<u8>, [x, y]: [f64; 2], [w, h]: [i64; 2]) {
        let width = self.coordinate(self.length(w));
        let height = self.coordinate(self.length(h));
        // A thin rule rounded to a zero-width line still paints a device hairline.
        const ONE_BP: i64 = 65_782;
        if self.digits.is_some() && h <= ONE_BP {
            let center = self.coordinate(y + self.length((h + 1) / 2));
            put!(
                out,
                "q\n1 0 0 1 {} {center} cm\n[] 0 d 0 J {height} w 0 0 m {width} 0 l S\nQ\n",
                self.coordinate(x)
            );
        } else if self.digits.is_some() && w <= ONE_BP {
            let center = self.coordinate(x + self.length((w + 1) / 2));
            put!(
                out,
                "q\n1 0 0 1 {center} {} cm\n[] 0 d 0 J {width} w 0 0 m 0 {height} l S\nQ\n",
                self.coordinate(y)
            );
        } else {
            put!(
                out,
                "{} {} {width} {height} re f\n",
                self.coordinate(x),
                self.coordinate(y)
            );
        }
    }

    fn for_page(
        options: SourcePdfOptions,
        page: &ShippedPage,
        use_pdf_page_dimensions: bool,
    ) -> Result<Self, String> {
        let [h_origin, v_origin] = if use_pdf_page_dimensions {
            page.pdf_origins_sp
        } else {
            [None; 2]
        };
        let x_offset = h_origin
            .unwrap_or(options.offset_x_sp)
            .checked_add(page.hoffset_sp)
            .ok_or("source PDF hoffset overflow")?;
        let y_offset = v_origin
            .unwrap_or(options.offset_y_sp)
            .checked_add(page.voffset_sp)
            .ok_or("source PDF voffset overflow")?;
        let magnification = f64::from(page.magnification().per_thousand())
            / f64::from(Magnification::NORMAL.per_thousand());
        let sp_to_bp = SP_TO_BP * magnification;
        let [mut width, mut height] = options.configured_size_sp().map(|sp| sp as f64 * SP_TO_BP);
        if use_pdf_page_dimensions
            && let Some([source_width, source_height]) = page.pdf_page_dimensions_sp
        {
            if options.page_width_sp.is_none() {
                width = page_dimension(source_width, page.width_sp, x_offset)? as f64 * sp_to_bp;
            }
            if options.page_height_sp.is_none() {
                let extent = page
                    .height_sp
                    .checked_add(page.depth_sp)
                    .ok_or("source PDF page height overflow")?;
                height = page_dimension(source_height, extent, y_offset)? as f64 * sp_to_bp;
            }
        }
        let digits = if use_pdf_page_dimensions {
            page.pdf_decimal_digits()
        } else {
            None
        };
        Self::new([width, height], x_offset, y_offset, sp_to_bp, digits)
    }
    fn new(
        [width, height]: [f64; 2],
        x_offset: i64,
        y_offset: i64,
        sp_to_bp: f64,
        digits: Option<u8>,
    ) -> Result<Self, String> {
        if width <= 0.0
            || height <= 0.0
            || width > f64::from(MAX_PAGE_POINTS)
            || height > f64::from(MAX_PAGE_POINTS)
        {
            return Err("source PDF paper must be within 0..14400 big points".into());
        }
        let value = Self {
            width,
            height,
            x_offset,
            y_offset,
            sp_to_bp,
            digits,
        };
        if [width, height]
            .iter()
            .any(|&axis| value.paper(axis).value() == 0.)
        {
            return Err(
                "PDF page dimension rounds to zero at the selected \\pdfdecimaldigits".into(),
            );
        }
        value.position(0, 0)?;
        Ok(value)
    }
    fn length(&self, sp: i64) -> f64 {
        sp as f64 * self.sp_to_bp
    }
    fn position(&self, x: i64, y: i64) -> Result<(f64, f64), String> {
        let x = self
            .x_offset
            .checked_add(x)
            .ok_or("source PDF x coordinate overflow")?;
        let y = self
            .y_offset
            .checked_add(y)
            .ok_or("source PDF y coordinate overflow")?;
        let x = self.length(x);
        let y = self.height - self.length(y);
        if x.abs() > f64::from(MAX_PAGE_POINTS) * 2.0 || y.abs() > f64::from(MAX_PAGE_POINTS) * 2.0
        {
            return Err("source PDF coordinate exceeds PDF geometry limits".into());
        }
        Ok((x, y))
    }
}

#[cfg(test)]
mod font_tests {
    use super::*;
    use latech_core::{MemoryFiles, TexEngine};

    thread_local! {
        pub(super) static WORKERS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
        pub(super) static REFUSED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    const CMR: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");

    fn test_files() -> MemoryFiles {
        // Minimal TFM for slot A with a half-em advance at a 10pt design size.
        let tfm = [14u16, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 0]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .chain(
                [0u32, 10 << 20, 1 << 24, 0, 1 << 19, 0, 0, 0]
                    .into_iter()
                    .flat_map(u32::to_be_bytes),
            )
            .collect::<Vec<_>>();
        let mut files = MemoryFiles::new();
        files.insert_binary("test.tfm", tfm).unwrap();
        files
    }

    fn paint_graphics(source: &str) -> Result<Vec<u8>, String> {
        use latech_core::encode_png_rgba;
        let mut files = test_files();
        files
            .insert_binary("pdftex.map", b"test CMR10 <cmr10.pfb".as_slice())
            .unwrap();
        files.insert_binary("cmr10.pfb", CMR).unwrap();
        files
            .insert_binary("dot.png", encode_png_rgba(1, 1, &[1, 2, 3, 255]).unwrap())
            .unwrap();
        files
            .insert_binary("alpha.png", encode_png_rgba(1, 1, &[1, 2, 3, 128]).unwrap())
            .unwrap();
        paint_with_files(source, files)
    }

    fn paint_with_files(source: &str, mut files: MemoryFiles) -> Result<Vec<u8>, String> {
        use latech_core::InputProvider;
        let mut engine = TexEngine::initialization_with_provider(source, "job.tex", &mut files);
        engine
            .set_input_mode(latech_core::TexInputMode::ClassicBytes)
            .unwrap();
        engine.enable_pdftex_compatibility().unwrap();
        let mut job = crate::execute_source(&mut engine).unwrap();
        let data = job.prepare_render_data(&engine).unwrap();
        drop(engine);
        crate::paint_source(
            &mut job,
            &data,
            &crate::SourcePaintOptions::default(),
            &mut files,
            |files, _, resource, _| files.try_load_binary("job.tex", resource.filename()),
        )
        .map_err(|error| match error {
            crate::SourcePaintError::Font(message)
            | crate::SourcePaintError::Pdf { message, .. } => message,
        })
        .map(|paint| paint.pdf)
    }

    #[test]
    fn source_cmap_keeps_byte_codes_across_empty_entries_and_bfchar_blocks() {
        let keys = (0..=255u8)
            .map(|code| GlyphKey {
                name: "symbol",
                unicode: Cow::Borrowed(match code {
                    99..=199 => "",
                    255 => "𝛼β",
                    _ => "∑",
                }),
                tex_slot: Some(code),
            })
            .collect::<Vec<_>>();
        let cmap = String::from_utf8(unicode_cmap(&keys, false)).unwrap();
        assert_eq!(cmap.matches("beginbfchar").count(), 2);
        assert!(cmap.contains("99 beginbfchar\n<00> <2211>"));
        assert!(cmap.contains("<62> <2211>\nendbfchar\n56 beginbfchar\n<C8> <2211>"));
        assert!(cmap.contains("<FF> <D835DEFC03B2>\nendbfchar"));
        let sparse = String::from_utf8(unicode_cmap(&keys[254..], true)).unwrap();
        assert!(sparse.contains("2 beginbfchar\n<FE> <2211>\n<FF> <D835DEFC03B2>"));
    }

    #[test]
    fn native_text_and_graphics_keep_their_order_and_unicode() {
        let source = r"\catcode123=1 \catcode125=2
            \pdfdecimaldigits=3 \pdfcompresslevel=0 \pdfgentounicode=1
            \pdfglyphtounicode{A}{0041 0301}
            \font\f=test \font\larger=test at 12pt \f \pdfximage width 1pt {dot.png}
            \shipout\hbox{AA\kern1pt A\pdfcolorstack 0 push{0.1 0.2 0.3 0.4 k 1 0 0 RG}A\pdfcolorstack 0 pop
            \pdfliteral direct{0 0 m 2 3 l S}\vrule width 2pt height 3pt\pdfrefximage\pdflastximage\larger AA\f AA}\end";
        let bytes = paint_graphics(source).unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert_eq!(pdf.matches("<00> <00410301>").count(), 2);
        assert_eq!(pdf.matches("/Type /FontDescriptor ").count(), 1);
        assert_eq!(
            pdf.matches("/Widths [ 500 ] /FontDescriptor 6 0 R").count(),
            2
        );
        assert_eq!(pdf.matches("/Differences [0 /A ]").count(), 2);
        assert!(pdf.contains("/Font << /F7 7 0 R /F9 9 0 R >>"));
        assert!(pdf.contains("11.9552 Tf\n[<0000>] TJ\n/F7 9.9626 Tf\n[<0000>] TJ\n"));
        assert!(pdf.contains("/XObject << /Im4 4 0 R >>"));
        assert!(pdf.contains(concat!(
            "BT 72 766.901 Td\n/F7 9.9626 Tf\n[<0000>-100<00>] TJ\n",
            "0.1 0.2 0.3 0.4 k\n1 0 0 RG\n/F7 9.9626 Tf\n[<00>] TJ\n0 g\n0 G\nET\n",
            "0 0 m 2 3 l S\n92.922 766.901 1.993 2.989 re f\n",
            "q\n0.9963 0 0 0.9963 94.914 766.901 cm\n/Im4 Do\nQ\n",
        )));
    }

    #[test]
    fn native_color_specials_apply_to_glyphs_and_rules_with_nested_restoration() {
        let bytes = paint_graphics(
            r"\catcode123=1 \catcode125=2 \pdfcompresslevel=0
            \font\f=test \f
            \shipout\hbox{\special{color push rgb 1 0 0}A
              \special{color push cmyk 0 1 0 0}\vrule width 2pt height 3pt depth 0pt
              \special{color pop}A\special{color pop}}\end",
        )
        .unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        let advance = |content: &str, from: usize, needle: &str, between: Option<&str>| {
            let offset = content[from..]
                .find(needle)
                .unwrap_or_else(|| panic!("missing {needle:?}"));
            if let Some(between) = between {
                assert!(
                    content[from..from + offset].contains(between),
                    "missing {between:?} before {needle:?} in {}",
                    &content[from..from + offset]
                );
            }
            from + offset + needle.len()
        };
        let mut cursor = advance(&pdf, 0, "1 0 0 rg\n1 0 0 RG\n", None);
        cursor = advance(&pdf, cursor, "0 1 0 0 k\n0 1 0 0 K\n", Some("Tj"));
        cursor = advance(&pdf, cursor, " re f\n", None);
        cursor = advance(&pdf, cursor, "1 0 0 rg\n1 0 0 RG\n", None);
        cursor = advance(&pdf, cursor, "0 0 0 1 k\n0 0 0 1 K\n", Some("Tj"));
        let _ = cursor;
    }

    #[test]
    fn clipped_curve_and_reused_transparent_image_keep_their_resources() {
        let bytes = paint_graphics(r"\catcode123=1 \catcode125=2
            \pdfdecimaldigits=4 \pdfcompresslevel=0 \pdfobjcompresslevel=0
            \immediate\pdfobj{<< /Type /ExtGState /ca .75 >>}
            \def\space{ }\edef\setup{\pdfpageresources={/ExtGState << /Fade \the\pdflastobj\space 0 R >>}}
            \setup
            \pdfximage width 1pt {alpha.png}
            \shipout\hbox{\pdfcolorstack 0 push{/Fade gs .25 g .25 .5 .75 RG}
            \pdfliteral direct{q 0 0 8 8 re W n 0 1 m 2 3 4 5 7 6 c h B Q}
            \pdfcolorstack 0 pop
            \pdfrefximage\pdflastximage\pdfrefximage\pdflastximage}\end").unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains(concat!(
            "/Fade gs\n0.25 g\n0.25 0.5 0.75 RG\n",
            "q 0 0 8 8 re W n 0 1 m 2 3 4 5 7 6 c h B Q\n0 g\n0 G\n",
        )));
        assert!(pdf.contains("/Group << /Type /Group /S /Transparency"));
        assert!(pdf.contains("/SMask "));
        let (_, resources) = pdf.split_once("/XObject << /Im").unwrap();
        let (id, rest) = resources.split_once(' ').unwrap();
        assert!(rest.starts_with(&format!("{id} 0 R >>")));
        assert_eq!(pdf.matches(&format!("/Im{id} Do\n")).count(), 2);
    }

    #[test]
    fn progressive_jpeg_keeps_both_scans_and_one_resource_across_pages() {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
        jpeg.extend([1; 64]);
        jpeg.extend([0xff, 0xc2, 0, 11, 8, 0, 1, 0, 1, 1, 1, 0x11, 0]);
        for class in [0, 0x10] {
            jpeg.extend([0xff, 0xc4, 0, 20, class, 1]);
            jpeg.extend([0; 16]);
        }
        for (start, end) in [(0, 0), (1, 63)] {
            jpeg.extend([0xff, 0xda, 0, 8, 1, 1, 0, start, end, 0, 0x7f]);
        }
        jpeg.extend([0xff, 0xd9]);
        let mut files = MemoryFiles::new();
        files.insert_binary("scan.jpg", jpeg.clone()).unwrap();
        let bytes = paint_with_files(
            r"\catcode123=1 \catcode125=2
            \pdfcompresslevel=6 \pdfobjcompresslevel=0
            \pdfximage width 4pt {scan.jpg}
            \shipout\hbox{\pdfrefximage\pdflastximage}
            \shipout\hbox{\pdfrefximage\pdflastximage}\end",
            files,
        )
        .unwrap();
        assert_eq!(bytes.windows(jpeg.len()).filter(|w| *w == jpeg).count(), 1);
        let pdf = String::from_utf8_lossy(&bytes);
        assert_eq!(
            pdf.matches("/Filter /DCTDecode /ColorSpace /DeviceGray")
                .count(),
            1
        );
        assert_eq!(pdf.matches("/XObject << /Im3 3 0 R >>").count(), 2);
    }

    #[test]
    fn invalid_paths_and_excessive_graphics_transforms_fail() {
        for (literal, message) in [
            ("1 2 l S", "invalid path"),
            ("1 2 m W", "unfinished path"),
            ("/Absent gs", "missing PDF literal resources"),
            (
                "100000000000000000000 0 0 1 0 0 cm 100000000000000000000 0 0 1 0 0 cm",
                "exceeds the supported PDF real range",
            ),
        ] {
            let source = format!(
                r"\catcode123=1 \catcode125=2 \shipout\hbox{{\pdfliteral direct{{{literal}}}}}\end"
            );
            let error = paint_graphics(&source).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn text_adjustments_round_half_steps_away_from_zero() {
        for sign in [-1, 1] {
            for font_sp in [660_000, 660_001] {
                assert_eq!(text_distance(sign * 329, font_sp, 1000, 0), (0, 0));
                assert_eq!(
                    text_distance(sign * 331, font_sp, 1000, 0),
                    (sign, sign * 660)
                );
            }
            assert_eq!(
                text_distance(sign * 330, 660_000, 1000, 0),
                (sign, sign * 660)
            );
            assert_eq!(text_distance(sign * 330, 660_001, 1000, 0), (0, 0));
        }
    }

    fn render(faces: &[&Type1Font], first_name: &str) -> Result<Vec<u8>, String> {
        render_at_level(faces, first_name, 0)
    }

    fn render_at_level(
        faces: &[&Type1Font],
        first_name: &str,
        level: u8,
    ) -> Result<Vec<u8>, String> {
        let mut files = test_files();
        let mut source =
            format!(r"\catcode123=1 \catcode125=2 \pdfcompresslevel={level} \shipout\hbox{{");
        for i in 0..faces.len() {
            source.push_str(&format!(r"\font\f=test at {}pt\f A", i + 10));
        }
        source.push_str(r"}\end");
        let mut engine = TexEngine::initialization_with_provider(&source, "job.tex", &mut files);
        let mut job = crate::execute_source(&mut engine).unwrap();
        let data = job.prepare_render_data(&engine).unwrap();
        assert_eq!(data.needed.len(), faces.len());
        let glyphs = |name: &str| {
            BTreeMap::from([(
                'A',
                SourceGlyphMapping {
                    glyph_name: name.to_owned(),
                    unicode: "A".to_owned(),
                },
            )])
        };
        let first = glyphs(first_name);
        let rest = glyphs("A");
        let fonts = data
            .needed
            .keys()
            .zip(faces)
            .enumerate()
            .map(|(i, (&id, font))| SourceType1Font {
                id,
                font,
                glyphs: if i == 0 { &first } else { &rest },
            })
            .collect::<Vec<_>>();
        job.pages.render(&fonts, SourcePdfOptions::default())
    }

    #[test]
    fn shared_program_embeds_once_but_equal_distinct_faces_stay_separate() {
        let font = Type1Font::parse_pfb(CMR).unwrap();
        let distinct = vec![font; 8];
        let mut faces = distinct.iter().collect::<Vec<_>>();
        faces.insert(1, &distinct[0]);
        faces.push(&distinct[0]);
        let pdf = render(&faces, "A").unwrap();
        assert_eq!(pdf.windows(8).filter(|w| *w == b"/Length2").count(), 8);
        assert_eq!(pdf, render(&faces, "A").unwrap());
    }

    #[test]
    fn compressed_shared_font_keeps_object_order_and_xref_offsets() {
        let font = Type1Font::parse_pfb(CMR).unwrap();
        let faces = [&font, &font];
        let pdf = render_at_level(&faces, "A", 9).unwrap();
        assert_eq!(pdf, render_at_level(&faces, "A", 9).unwrap());
        assert_eq!(pdf.windows(8).filter(|w| *w == b"/Length2").count(), 1);
        let xref = pdf.windows(6).position(|w| w == b"\nxref\n").unwrap() + 1;
        let table = std::str::from_utf8(&pdf[xref..]).unwrap();
        let mut lines = table.lines();
        assert_eq!(lines.next(), Some("xref"));
        let size = lines
            .next()
            .unwrap()
            .strip_prefix("0 ")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(lines.next(), Some("0000000000 65535 f "));
        let mut previous = 0;
        for id in 1..size {
            let offset = lines.next().unwrap()[..10].parse::<usize>().unwrap();
            assert!(offset > previous);
            assert!(pdf[offset..].starts_with(format!("{id} 0 obj\n").as_bytes()));
            previous = offset;
        }
        let stream = pdf.windows(8).position(|w| w == b"\nstream\n").unwrap();
        assert!(pdf[..stream].ends_with(b" /Filter /FlateDecode >>"));
        assert_eq!(pdf[stream + 8..stream + 10], [0x78, 0xda]);
        assert!(table.ends_with(&format!("startxref\n{xref}\n%%EOF\n")));
    }

    #[test]
    fn mixed_font_streams_match_serial_bytes_when_workers_are_unavailable() {
        let distinct = (0..9)
            .map(|i| {
                let mut bytes = CMR.to_vec();
                let title = bytes.windows(8).position(|w| w == b"%%Title:").unwrap();
                bytes[title + 9] = b'A' + i;
                Type1Font::parse_pfb(&bytes).unwrap()
            })
            .collect::<Vec<_>>();
        let mut faces = distinct.iter().collect::<Vec<_>>();
        faces.insert(1, &distinct[0]);
        faces.push(&distinct[4]);
        for level in [1, 6, 9] {
            WORKERS.set(Some(1));
            let serial = render_at_level(&faces, "A", level).unwrap();
            assert_eq!(
                serial.windows(8).filter(|w| *w == b"/Length2").count(),
                distinct.len()
            );
            WORKERS.set(Some(4));
            assert_eq!(serial, render_at_level(&faces, "A", level).unwrap());
            REFUSED.set(Some(0));
            assert_eq!(serial, render_at_level(&faces, "A", level).unwrap());
            assert!(REFUSED.take().unwrap() > 0);
        }
        WORKERS.set(None);
    }

    #[test]
    fn programs_past_the_batch_budget_still_embed_in_order() {
        let distinct = vec![Type1Font::parse_pfb(CMR).unwrap(); 65];
        let faces = distinct.iter().collect::<Vec<_>>();
        WORKERS.set(Some(1));
        let serial = render_at_level(&faces, "A", 9).unwrap();
        WORKERS.set(Some(4));
        assert_eq!(serial, render_at_level(&faces, "A", 9).unwrap());
        WORKERS.set(None);
        assert_eq!(
            serial.windows(8).filter(|w| *w == b"/Length2").count(),
            distinct.len()
        );
    }

    #[test]
    fn small_shared_and_uncompressed_fonts_do_not_start_workers() {
        let distinct = vec![Type1Font::parse_pfb(CMR).unwrap(); 9];
        let faces = distinct.iter().collect::<Vec<_>>();
        WORKERS.set(Some(4));
        REFUSED.set(Some(0));
        render_at_level(&faces[..6], "A", 9).unwrap();
        render_at_level(&[&distinct[0]; 12], "A", 9).unwrap();
        render_at_level(&faces, "A", 0).unwrap();
        assert_eq!(REFUSED.take(), Some(0));
        WORKERS.set(None);
    }

    #[test]
    fn invalid_compression_level_reports_the_first_shipout() {
        let source = r"\catcode123=1 \catcode125=2 \pdfcompresslevel=10 \shipout\hbox{}\end";
        let mut engine = TexEngine::new_initialization(source);
        let error = crate::execute_source(&mut engine).err().unwrap().error;
        assert_eq!(&source[error.span.start..error.span.end], r"\shipout");
        assert!(error.message.contains(r"invalid \pdfcompresslevel 10"));
    }

    #[test]
    fn earlier_glyph_error_precedes_later_malformed_programs() {
        let font = Type1Font::parse_pfb(CMR).unwrap();
        // Keep only the four eexec seed bytes in the encrypted segment.
        let mut broken = CMR.to_vec();
        let start = font.clear_len() + 12;
        broken[start - 4..start].copy_from_slice(&4u32.to_le_bytes());
        broken.drain(start + 4..start + font.encrypted_len());
        let bad = Type1Font::parse_pfb(&broken).unwrap();
        let mut distinct = vec![font; 8];
        distinct[1] = bad.clone();
        distinct[7] = bad;
        let faces = distinct.iter().collect::<Vec<_>>();
        assert_eq!(
            render_at_level(&faces, "absent", 9).unwrap_err(),
            "source font 1 glyph /absent: missing Type 1 glyph absent"
        );
        assert_eq!(
            render_at_level(&faces, "A", 9).unwrap_err(),
            "source font 2 (CMR10): missing Type 1 encrypted closefile"
        );
    }

    #[test]
    fn embedded_byte_limit_precedes_decode_errors_and_counts_each_face_once() {
        let font = Type1Font::parse_pfb(CMR).unwrap();
        let mut bytes = MAX_FONT_BYTES - font.program_bytes().len();
        let mut programs = BTreeMap::new();
        let mut next = 7;
        let mut bind = |id, face: &Type1Font, decoded| {
            prepare_type1(id, face, &[], &mut programs, decoded, &mut next, &mut bytes)
                .map(|p| (p.file_id, p.descriptor_id, p.stream.is_some()))
        };
        assert_eq!(
            bind(1, &font, Some(font.decode_program())),
            Ok((7, 8, true))
        );
        assert_eq!(bind(2, &font, None), Ok((7, 8, false)));
        assert_eq!(
            bind(3, &font.clone(), Some(Err("malformed program".into()))).unwrap_err(),
            "source PDF embedded font programs exceed 256 MiB"
        );
        assert_eq!(next, 9);
    }
}
