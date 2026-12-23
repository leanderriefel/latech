use super::boxes::BoxNode;
use super::dimensions::MAX_DIMENSION;
use super::parameters::{
    PDF_FORCE_PAGEBOX, PDF_IMAGE_RESOLUTION, PDF_INCLUSION_ERRORLEVEL,
    PDF_OPTION_ALWAYS_USE_PDFPAGEBOX, PDF_OPTION_PDF_INCLUSION_ERRORLEVEL, PDF_PAGEBOX,
};
use super::pdf_objects::{Object, ShippedPdfObject};
use super::shipout::{PendingForm, ShippedForms};
use super::{CatCode, Key, Meaning, Primitive, TexEngine, TexTokenKind};
use crate::pdf_input::{ImageAttributes, PageBox, PageRequest, PdfInput};
use crate::{
    BinaryInputSource, BinarySource, CompileError, Origin, PdfVersion, RasterImage, SourceImage,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU32;
use std::rc::Rc;

pub(super) const MAX_REGISTRATIONS: usize = 4096;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_IMAGE_STRING_BYTES: usize = 4096;
const SP_PER_100_INCH: i64 = 473_628_672;
const MAX_RESOLUTION: i64 = 65_535;
const MAX_NATURAL_INCHES: i64 = MAX_DIMENSION * 100 / SP_PER_100_INCH;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Register,
    Reference,
    RegisterForm,
    ReferenceForm,
    RegisterObject,
    ReferenceObject,
    Integer(ImageInteger),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ImageInteger {
    Last,
    Pages,
    LastForm,
    LastObject,
    LastLink,
    LastAnnot,
}

impl ImageInteger {
    fn name(self) -> &'static str {
        match self {
            Self::Last => "pdflastximage",
            Self::Pages => "pdflastximagepages",
            Self::LastForm => "pdflastxform",
            Self::LastObject => "pdflastobj",
            Self::LastLink => "pdflastlink",
            Self::LastAnnot => "pdflastannot",
        }
    }
}

#[derive(Clone)]
enum LoadedImage {
    Raster(RasterImage),
    Pdf(Rc<PdfInput>),
}

#[derive(Clone)]
pub(super) enum Registration {
    Graphic(Rc<RegisteredImage>),
    Object(Object),
}

#[derive(Clone, Default)]
pub(super) struct State {
    // Source object numbers are shared by graphics, objects, links and page references.
    last_id: u32,
    pub(super) registered: Vec<(u32, Registration)>,
    last_link: u32,
    last_annot: u32,
    pub(super) shipped_objects: Vec<ShippedPdfObject>,
    pub(super) font_attributes: BTreeMap<u16, crate::pdf_objects::PdfEntries>,
    pub(super) pdf_font_inclusions: BTreeMap<u16, (i64, BTreeSet<char>)>,
    pub(super) pdf_used_fonts: BTreeSet<u16>,
    pub(super) pdf_used_space_font: bool,
    pub(super) object_tokens: usize,
    pub(super) last_object: u32,
    // Keep unshipped boxes outside reference nodes so a long chain of unused
    // forms cannot build a recursive ownership tree.
    pending_forms: HashMap<usize, PendingForm>,
    pub(super) shipped_forms: ShippedForms,
    loaded: HashMap<String, LoadedImage>,
    decoded_bytes: usize,
    last_pages: u32,
    last_image: u32,
    last_form: u32,
    warned_pdf_pagebox: bool,
    pub(super) warned_pdf_page_group: bool,
}

impl State {
    pub(super) fn integer(&self, integer: ImageInteger) -> i64 {
        match integer {
            ImageInteger::Last => self.last_image as i64,
            ImageInteger::Pages => i64::from(self.last_pages),
            ImageInteger::LastForm => self.last_form as i64,
            ImageInteger::LastObject => i64::from(self.last_object),
            ImageInteger::LastLink => i64::from(self.last_link),
            ImageInteger::LastAnnot => i64::from(self.last_annot),
        }
    }

    pub(super) fn has_registrations(&self) -> bool {
        self.last_id != 0
    }

    pub(super) fn has_font_state(&self) -> bool {
        !self.pdf_font_inclusions.is_empty()
            || !self.pdf_used_fonts.is_empty()
            || self.pdf_used_space_font
    }

    pub(super) fn next_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    pub(super) fn register_link(&mut self) -> u32 {
        self.last_link = self.next_id();
        self.last_link
    }

    pub(super) fn register_annotation(&mut self) -> u32 {
        self.last_annot = self.next_id();
        self.last_annot
    }

    pub(super) fn registration_index(&self, id: u32) -> Option<usize> {
        self.registered
            .binary_search_by_key(&id, |entry| entry.0)
            .ok()
    }

    pub(super) fn take_form(&mut self, index: usize) -> Option<PendingForm> {
        self.pending_forms.remove(&index)
    }
}

#[derive(Debug)]
enum Graphic {
    Image(SourceImage),
    // A reference can live in a box shared across passes. Its first shipout
    // and all deferred effects belong to the executing pass.
    Form(usize),
}

#[derive(Debug)]
pub(crate) struct RegisteredImage {
    graphic: Graphic,
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) depth: i64,
}

impl RegisteredImage {
    pub(super) fn is_form(&self) -> bool {
        matches!(self.graphic, Graphic::Form(_))
    }

    pub(super) fn form_index(&self) -> Option<usize> {
        match self.graphic {
            Graphic::Form(index) => Some(index),
            Graphic::Image(_) => None,
        }
    }

    pub(super) fn shipped(&self, forms: &ShippedForms) -> Option<SourceImage> {
        match &self.graphic {
            Graphic::Image(image) => Some(image.clone()),
            Graphic::Form(index) => forms.get(index).cloned().map(SourceImage::Form),
        }
    }

    pub(crate) fn extent(&self) -> i64 {
        self.height + self.depth
    }

    pub(super) fn has_pdf_page_group(&self) -> bool {
        matches!(
            &self.graphic,
            Graphic::Image(SourceImage::Pdf(page)) if page.source_group_slot().is_some()
        )
    }
}

impl TexEngine<'_> {
    pub fn shipped_pdf_graphics(&self) -> impl Iterator<Item = (u32, SourceImage)> {
        self.images.registered.iter().filter_map(|(id, entry)| {
            let Registration::Graphic(image) = entry else {
                return None;
            };
            Some((*id, image.shipped(&self.images.shipped_forms)?))
        })
    }

    pub(super) fn register_image_primitives(&mut self) {
        for (name, command) in [
            ("pdfximage", Command::Register),
            ("pdfrefximage", Command::Reference),
            (
                ImageInteger::Last.name(),
                Command::Integer(ImageInteger::Last),
            ),
            (
                ImageInteger::Pages.name(),
                Command::Integer(ImageInteger::Pages),
            ),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Image(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn execute_image(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::Register => {
                self.check_pdf_output("pdfximage", origin)?;
                self.start_pdf_output(origin)?;
                self.register_image(origin)
            }
            Command::RegisterForm => self.register_pdf_form(origin, false),
            Command::RegisterObject => self.register_pdf_object(origin, false),
            Command::ReferenceObject => self.reference_pdf_object(origin),
            Command::Reference | Command::ReferenceForm => {
                let form = command == Command::ReferenceForm;
                let (name, kind) = if form {
                    ("pdfrefxform", "form")
                } else {
                    ("pdfrefximage", "image")
                };
                self.check_pdf_output(name, origin)?;
                let id = self.read_integer(origin)?;
                let image = u32::try_from(id)
                    .ok()
                    .and_then(|id| self.images.registration_index(id))
                    .and_then(|index| match &self.images.registered[index].1 {
                        Registration::Graphic(image) if image.is_form() == form => {
                            Some(Rc::clone(image))
                        }
                        _ => None,
                    })
                    .ok_or_else(|| {
                        self.source_map
                            .error(origin, format!("no {kind} registered for \\{name} {id}"))
                    })?;
                let node = BoxNode::Image { image, origin };
                if self.in_source_math() {
                    self.append_source_math_passthrough(node, origin)
                } else {
                    self.append_box_node(node, origin)
                }
            }
            Command::Integer(integer) => Err(self.source_map.error(
                origin,
                format!(r"\{} requires an internal-value context", integer.name()),
            )),
        }
    }

    pub(super) fn register_pdf_form(
        &mut self,
        origin: Origin,
        immediate: bool,
    ) -> Result<(), CompileError> {
        self.check_pdf_output("pdfxform", origin)?;
        self.retain_special_trace(origin, origin)?;
        let attributes = if self.measurement_keyword("attr", origin)? {
            self.scan_pdf_object_tokens(origin, r"\pdfxform attr")?
        } else {
            Vec::new()
        };
        let resources = if self.measurement_keyword("resources", origin)? {
            self.scan_pdf_object_tokens(origin, r"\pdfxform resources")?
        } else {
            Vec::new()
        };
        let register = self.read_box_index(origin)?;
        let value = self.extract_box(register, false).ok_or_else(|| {
            self.source_map
                .error(origin, r"\pdfxform cannot be used with a void box")
        })?;
        let value = self.snapshot_alignment_box(value, origin)?;
        let index = self.images.registered.len();
        if index >= MAX_REGISTRATIONS {
            return Err(self
                .source_map
                .error(origin, "PDF image and form registration limit exceeded"));
        }
        self.images.registered.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate PDF form registration")
        })?;
        self.images.pending_forms.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not retain PDF form box")
        })?;
        let id = self.images.next_id();
        self.images.registered.push((
            id,
            Registration::Graphic(Rc::new(RegisteredImage {
                graphic: Graphic::Form(index),
                width: value.width,
                height: value.height,
                depth: value.depth,
            })),
        ));
        self.images.pending_forms.insert(
            index,
            PendingForm {
                value,
                origin,
                attributes: attributes.into(),
                resources: resources.into(),
            },
        );
        self.images.last_form = id;
        if immediate {
            self.start_pdf_output(origin)?;
            self.prepare_magnification(origin)?;
            self.ship_pdf_form(index, 0)?;
        }
        Ok(())
    }

    fn register_image(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.images.registered.len() >= MAX_REGISTRATIONS {
            return Err(self
                .source_map
                .error(origin, "image registration limit exceeded"));
        }
        let sizes = self.scan_image_sizes(origin)?;
        let attributes = if self.measurement_keyword("attr", origin)? {
            Some(self.scan_image_text("image attributes", origin)?)
        } else {
            None
        };
        if self.measurement_keyword("named", origin)? {
            return Err(self
                .source_map
                .error(origin, r"\pdfximage named page selection is unsupported"));
        }
        let page = if self.measurement_keyword("page", origin)? {
            self.read_integer(origin)?
        } else {
            1
        };
        if self.measurement_keyword("colorspace", origin)? {
            return Err(self
                .source_map
                .error(origin, r"\pdfximage colorspace overrides are unsupported"));
        }
        let mut page_box = None;
        for (selection, keyword) in PageBox::OPTIONS {
            if self.measurement_keyword(keyword, origin)? {
                page_box = Some((selection, keyword));
                break;
            }
        }
        let default_page_box = self.count_value(PDF_PAGEBOX);
        let mut requested = self.scan_image_text("image filename", origin)?;
        requested.retain(|character| character != '"');
        if requested.is_empty() || requested.contains('\0') {
            return Err(self
                .source_map
                .error(origin, "image filename must be nonempty and contain no NUL"));
        }
        self.scan_pdf_inclusion_aliases(origin)?;
        let force_page_box = self.count_value(PDF_FORCE_PAGEBOX);
        let requested = self.host_filename(requested, origin)?;
        let path = self.load_image(&requested, origin)?;
        let error = |message| self.source_map.error(origin, message);
        let attributes = attributes
            .as_deref()
            .map(|text| ImageAttributes::parse(text, &mut self.pdf_input_budget))
            .transpose()
            .map_err(|detail| error(format!("image {requested:?}: {detail}")))?
            .unwrap_or_default();
        let mut included_pdf_version = None;
        let (graphic, format, pages, natural, aspect) =
            match self.images.loaded.get_mut(&path).expect("loaded image") {
                LoadedImage::Pdf(document) => {
                    let number = u32::try_from(page)
                        .ok()
                        .and_then(NonZeroU32::new)
                        .ok_or_else(|| {
                            error(format!(
                                "PDF image {requested:?} needs a positive page number, got {page}"
                            ))
                        })?;
                    let budget = &mut self.pdf_input_budget;
                    let selection = if force_page_box > 0 {
                        pdf_page_box(force_page_box).ok_or_else(|| {
                            error(format!("unknown value of pagebox spec ({force_page_box})"))
                        })?
                    } else {
                        match page_box {
                            Some((selection, _)) => selection,
                            None => pdf_page_box(default_page_box).ok_or_else(|| {
                                error(format!(
                                    "unknown value of pagebox spec ({default_page_box})"
                                ))
                            })?,
                        }
                    };
                    let request = PageRequest {
                        number,
                        page_box: selection,
                        attributes,
                    };
                    let image = document
                        .page(request, budget)
                        .map_err(|detail| error(format!("PDF image {requested:?}: {detail}")))?;
                    included_pdf_version = Some(image.version());
                    let natural = image.geometry().natural_sp();
                    (
                        SourceImage::Pdf(image),
                        "PDF",
                        document.page_count(),
                        natural,
                        natural,
                    )
                }
                LoadedImage::Raster(raster) => {
                    if attributes.transparency {
                        return Err(error(
                            r"\pdfximage attr /Group is unsupported for raster images".into(),
                        ));
                    }
                    if page != 1 {
                        return Err(error("raster images have only page 1".into()));
                    }
                    if let Some((_, keyword)) = page_box {
                        return Err(error(format!(
                            r"\pdfximage {keyword} is unsupported for raster images"
                        )));
                    }
                    let raster = raster.clone();
                    let format = raster.format();
                    let [x_dpi, y_dpi] = self.raster_resolution(&raster, origin)?;
                    let [x, y] = raster.dimensions().map(i64::from);
                    let natural = [
                        scale(SP_PER_100_INCH, x, 100 * x_dpi),
                        scale(SP_PER_100_INCH, y, 100 * y_dpi),
                    ];
                    let image = match attributes.interpolate {
                        Some(interpolate) => SourceImage::RasterWithInterpolation {
                            image: raster,
                            interpolate,
                        },
                        None => SourceImage::Raster(raster),
                    };
                    (image, format, 1, natural, [x, y])
                }
            };
        if let Some(version) = included_pdf_version {
            self.check_included_pdf_version(version, origin)?;
        }
        let [width, height, depth] = sizes.fit(natural, aspect);
        let extent = height + depth;
        if width < 0 || extent < 0 {
            return Err(self.source_map.error(
                origin,
                format!("mirrored {format} placement is unsupported"),
            ));
        }
        if [width, height, depth, extent]
            .iter()
            .any(|dimension| dimension.abs() > MAX_DIMENSION)
        {
            return Err(self.source_map.error(
                origin,
                format!("{format} image exceeds TeX's dimension range"),
            ));
        }
        self.images.registered.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate image registration")
        })?;
        let id = self.images.next_id();
        self.images.registered.push((
            id,
            Registration::Graphic(Rc::new(RegisteredImage {
                graphic: Graphic::Image(graphic),
                width,
                height,
                depth,
            })),
        ));
        self.images.last_image = id;
        self.images.last_pages = pages;
        Ok(())
    }

    fn scan_pdf_inclusion_aliases(&mut self, origin: Origin) -> Result<(), CompileError> {
        let option = self.count_value(PDF_OPTION_ALWAYS_USE_PDFPAGEBOX);
        if option != 0 {
            self.queue_execution_warning(
                origin,
                r"PDF inclusion: Primitive \pdfoptionalwaysusepdfpagebox is obsolete; use \pdfpagebox instead."
                    .into(),
            )?;
            self.counts.insert(PDF_FORCE_PAGEBOX, option);
            self.counts.insert(PDF_OPTION_ALWAYS_USE_PDFPAGEBOX, 0);
            self.images.warned_pdf_pagebox = true;
        }
        let errorlevel_option = self.count_value(PDF_OPTION_PDF_INCLUSION_ERRORLEVEL);
        if errorlevel_option != 0 {
            self.queue_execution_warning(
                origin,
                r"PDF inclusion: Primitive \pdfoptionpdfinclusionerrorlevel is obsolete; use \pdfinclusionerrorlevel instead."
                    .into(),
            )?;
            self.counts
                .insert(PDF_INCLUSION_ERRORLEVEL, errorlevel_option);
            self.counts.insert(PDF_OPTION_PDF_INCLUSION_ERRORLEVEL, 0);
        }
        if self.count_value(PDF_FORCE_PAGEBOX) > 0 && !self.images.warned_pdf_pagebox {
            self.queue_execution_warning(
                origin,
                r"PDF inclusion: Primitive \pdfforcepagebox is obsolete; use \pdfpagebox instead."
                    .into(),
            )?;
            self.images.warned_pdf_pagebox = true;
        }
        Ok(())
    }

    fn check_included_pdf_version(
        &mut self,
        version: PdfVersion,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if !self.pdftex_compatibility_enabled() {
            return Ok(());
        }
        let limit = self.fixed_pdf_version().unwrap_or(PdfVersion::V1_7);
        if version <= limit {
            return Ok(());
        }
        let errorlevel = self.count_value(PDF_INCLUSION_ERRORLEVEL);
        if errorlevel < 0 {
            return Ok(());
        }
        let message = format!(
            "PDF inclusion: found PDF version <{version}>, but at most version <{limit}> allowed"
        );
        if errorlevel > 0 {
            return Err(self.source_map.error(origin, message));
        }
        self.queue_execution_warning(origin, message)
    }

    fn scan_image_sizes(&mut self, origin: Origin) -> Result<ImageSizes, CompileError> {
        let mut sizes = ImageSizes::default();
        loop {
            let dimension = if self.measurement_keyword("width", origin)? {
                &mut sizes.width
            } else if self.measurement_keyword("height", origin)? {
                &mut sizes.height
            } else if self.measurement_keyword("depth", origin)? {
                &mut sizes.depth
            } else {
                return Ok(sizes);
            };
            *dimension = Some(self.read_dimension(origin)?);
        }
    }

    fn scan_image_text(&mut self, argument: &str, origin: Origin) -> Result<String, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            let opening = loop {
                let token = engine.next_nonspace_expanded()?.ok_or_else(|| {
                    engine
                        .source_map
                        .error(origin, format!("missing braced {argument}"))
                })?;
                if engine.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                    break token;
                }
            };
            if !matches!(
                opening.kind,
                TexTokenKind::Character(_, CatCode::BeginGroup)
            ) {
                return Err(engine.source_map.error(
                    opening.origin,
                    format!(r"\pdfximage requires a braced {argument}"),
                ));
            }
            let tokens = engine.collect_live_expanded_list_limited(
                origin,
                true,
                argument,
                MAX_IMAGE_STRING_BYTES,
            )?;
            let mut text = String::new();
            for token in tokens {
                text.push_str(&engine.converted_write_token(token.kind, true, true));
                if text.len() > MAX_IMAGE_STRING_BYTES {
                    return Err(engine
                        .source_map
                        .error(origin, format!("{argument} exceeds 4096 bytes")));
                }
            }
            Ok(text)
        })
    }

    /// Raster images this job has read. Holding them lets a later pass over the
    /// same files skip their validation.
    pub fn loaded_raster_images(&self) -> Vec<RasterImage> {
        let images = self.images.loaded.values();
        images
            .filter_map(|image| match image {
                LoadedImage::Raster(image) => Some(image.clone()),
                LoadedImage::Pdf(_) => None,
            })
            .collect()
    }

    fn load_image(&mut self, requested: &str, origin: Origin) -> Result<String, CompileError> {
        let parent = &self.source_map.sources[self.physical_source_index()].path;
        let loaded = self
            .provider
            .as_mut()
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "image input requires an input provider")
            })?
            .load_binary(parent, requested)
            .map_err(|message| self.source_map.error(origin, message))?;
        if self.images.loaded.contains_key(&loaded.path) {
            return Ok(loaded.path);
        }
        self.record_pdf_input(&loaded, "image", origin)?;
        let pdf = loaded.data.starts_with(b"%PDF-")
            || (requested
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
                && !RasterImage::has_signature(&loaded.data));
        let image = if pdf {
            let doc =
                PdfInput::read(loaded.data, &mut self.pdf_input_budget).map_err(|detail| {
                    self.source_map
                        .error(origin, format!("PDF image {requested:?}: {detail}"))
                })?;
            LoadedImage::Pdf(Rc::new(doc))
        } else {
            let raster = RasterImage::read(requested, loaded.data)
                .map_err(|message| self.source_map.error(origin, message))?;
            let decoded_bytes = raster.decoded_bytes();
            if decoded_bytes > MAX_DECODED_BYTES - self.images.decoded_bytes {
                return Err(self
                    .source_map
                    .error(origin, "decoded PNG image byte budget exceeded"));
            }
            self.images.decoded_bytes += decoded_bytes;
            LoadedImage::Raster(raster)
        };
        self.images.loaded.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate image input registry")
        })?;
        self.images.loaded.insert(loaded.path.clone(), image);
        Ok(loaded.path)
    }

    pub(super) fn record_pdf_input(
        &mut self,
        input: &BinaryInputSource,
        kind: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let map = &mut self.source_map;
        let len = input.data.len();
        let existing = map
            .binary_sources
            .iter()
            .enumerate()
            .skip(map.binary_main)
            .find(|(index, source)| {
                source.path == input.path
                    && (source.byte_len == len || map.metadata_sources.contains(index))
            });
        let charge = if existing.is_some_and(|(index, _)| !map.metadata_sources.contains(&index)) {
            0
        } else {
            len
        };
        if charge > super::MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(map.error(origin, format!("{kind} binary input byte budget exceeded")));
        }
        let source = BinarySource {
            path: input.path.clone(),
            byte_len: len,
            loaded_from: origin,
        };
        if let Some((index, _)) = existing {
            map.binary_sources[index] = source;
            map.protect_binary_source(index);
        } else {
            if map.binary_sources.len() >= super::MAX_BINARY_INPUT_FILES {
                return Err(map.error(origin, "binary input file count exceeded"));
            }
            map.binary_sources.try_reserve(1).map_err(|_| {
                map.error(
                    origin,
                    format!("could not allocate {kind} input provenance"),
                )
            })?;
            map.binary_sources.push(source);
        }
        self.input_bytes += charge;
        Ok(())
    }

    fn raster_resolution(
        &mut self,
        image: &RasterImage,
        origin: Origin,
    ) -> Result<[i64; 2], CompileError> {
        let default = self
            .count_value(PDF_IMAGE_RESOLUTION)
            .clamp(0, MAX_RESOLUTION);
        let fallback = [if default == 0 { 72 } else { default }; 2];
        let Some([x, y]) = image.density_dpi() else {
            return Ok(fallback);
        };
        let [width, height] = image.dimensions().map(i64::from);
        let warning = if x > MAX_RESOLUTION || y > MAX_RESOLUTION {
            "too large image resolution ignored"
        } else if x == 0 && y == 0 {
            return Ok(fallback);
        } else if width >= x * MAX_NATURAL_INCHES || height >= y * MAX_NATURAL_INCHES {
            "too small image resolution ignored"
        } else {
            return Ok([x, y]);
        };
        self.queue_image_warning(origin, format!("{}: {warning}", image.format()))?;
        Ok(fallback)
    }
}

#[derive(Default)]
struct ImageSizes {
    width: Option<i64>,
    height: Option<i64>,
    depth: Option<i64>,
}

fn pdf_page_box(value: i64) -> Option<PageBox> {
    match value {
        0 | 2 => Some(PageBox::Crop),
        1 => Some(PageBox::Media),
        3 => Some(PageBox::Bleed),
        4 => Some(PageBox::Trim),
        5 => Some(PageBox::Art),
        _ => None,
    }
}

impl ImageSizes {
    fn fit(self, [natural_width, natural_height]: [i64; 2], [x, y]: [i64; 2]) -> [i64; 3] {
        let Self {
            width,
            height,
            depth,
        } = self;
        match (width, height, depth) {
            (None, None, None) => [natural_width, natural_height, 0],
            (None, None, Some(depth)) => {
                [scale(natural_height, x, y), natural_height - depth, depth]
            }
            (None, Some(height), depth) => {
                let depth = depth.unwrap_or(0);
                [scale(height + depth, x, y), height, depth]
            }
            (Some(width), height, depth) => {
                let depth = depth.unwrap_or(0);
                let height = height.unwrap_or_else(|| scale(width, y, x) - depth);
                [width, height, depth]
            }
        }
    }
}

fn scale(value: i64, numerator: i64, denominator: i64) -> i64 {
    let magnitude = value.abs() * numerator;
    (magnitude + denominator / 2) / denominator * value.signum()
}

impl State {
    pub(super) fn write_checkpoint(&self, w: &mut super::format_io::Encoder) -> Result<(), String> {
        if self.last_id as usize != self.registered.len()
            || self.last_link != 0
            || self.last_annot != 0
            || !self.shipped_objects.is_empty()
            || !self.font_attributes.is_empty()
            || self.has_font_state()
            || self.object_tokens != 0
            || !self.pending_forms.is_empty()
            || !self.shipped_forms.is_empty()
            || self.last_form != 0
            || self.decoded_bytes != 0
        {
            return Err("unsupported image registry".into());
        }
        let mut files = std::collections::HashSet::new();
        w.usize(self.registered.len())?;
        for (i, (id, reg)) in self.registered.iter().enumerate() {
            if *id as usize != i + 1 {
                return Err("non-contiguous PDF registrations".into());
            }
            let image = match reg {
                Registration::Graphic(image) => {
                    w.u8(1)?;
                    image
                }
                Registration::Object(Object::Reserved) => {
                    w.u8(0)?;
                    continue;
                }
                _ => return Err("unsupported PDF object".into()),
            };
            let Graphic::Image(SourceImage::Pdf(page)) = &image.graphic else {
                return Err("expected PDF page".into());
            };
            let (path, request) = self
                .loaded
                .iter()
                .find_map(|(path, file)| match file {
                    LoadedImage::Pdf(pdf) => {
                        pdf.checkpoint_request(page).map(|request| (path, request))
                    }
                    _ => None,
                })
                .ok_or("missing PDF page")?;
            w.bool(request.attributes.transparency)?;
            w.u8(match request.attributes.interpolate {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            })?;
            files.insert(path);
            w.string(path)?;
            w.u32(request.number.get())?;
            w.u8(PageBox::OPTIONS
                .iter()
                .position(|(b, _)| *b == request.page_box)
                .ok_or("invalid page box")? as u8)?;
            for value in [image.width, image.height, image.depth] {
                w.i64(value)?;
            }
        }
        for n in [self.last_object, self.last_image, self.last_pages] {
            w.u32(n)?;
        }
        if files.len() != self.loaded.len() {
            return Err("untracked images".into());
        }
        Ok(())
    }

    pub(super) fn read_checkpoint(
        &mut self,
        d: &mut super::format_io::Decoder<'_>,
        budget: &mut crate::pdf_input::Budget,
        binary: &impl Fn(&str) -> Option<Rc<[u8]>>,
    ) -> Result<(), String> {
        let count = d.count(MAX_REGISTRATIONS, 1)?;
        self.registered = d.vector(count)?;
        if count > 0 {
            d.claim(128 * 1024 * 1024 + count * 256)?;
        }
        for _ in 0..count {
            match d.u8()? {
                0 => {
                    let id = self.next_id();
                    self.last_object = id;
                    self.registered
                        .push((id, Registration::Object(Object::Reserved)));
                    continue;
                }
                1 => {}
                _ => return d.fail("unknown PDF registration"),
            }
            let attributes = ImageAttributes {
                transparency: d.bool()?,
                interpolate: match d.u8()? {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    _ => return d.fail("invalid image interpolation"),
                },
            };
            let path = d.string()?;
            let number = NonZeroU32::new(d.u32()?).ok_or("invalid PDF page")?;
            let page_box = PageBox::OPTIONS
                .get(d.u8()? as usize)
                .ok_or("invalid PDF page box")?
                .0;
            let [width, height, depth] = [d.i64()?, d.i64()?, d.i64()?];
            if width < 0
                || height + depth < 0
                || [width, height, depth, height + depth]
                    .iter()
                    .any(|v| v.abs() > MAX_DIMENSION)
            {
                return d.fail("invalid image extent");
            }
            let loaded = match self.loaded.entry(path) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let bytes = binary(e.key()).ok_or("missing validated image")?;
                    if !d
                        .source_map
                        .binary_sources
                        .iter()
                        .skip(d.source_map.binary_main)
                        .any(|s| s.path == *e.key() && s.byte_len == bytes.len())
                    {
                        return d.fail("unknown image source");
                    }
                    let pdf = PdfInput::read(bytes, budget).map_err(|e| e.to_string())?;
                    e.insert(LoadedImage::Pdf(Rc::new(pdf)))
                }
            };
            let LoadedImage::Pdf(pdf) = loaded else {
                return d.fail("unknown image type");
            };
            let request = PageRequest {
                number,
                page_box,
                attributes,
            };
            let page = pdf.page(request, budget).map_err(|e| e.to_string())?;
            self.last_pages = pdf.page_count();
            let id = self.next_id();
            self.last_image = id;
            self.registered.push((
                id,
                Registration::Graphic(Rc::new(RegisteredImage {
                    graphic: Graphic::Image(SourceImage::Pdf(page)),
                    width,
                    height,
                    depth,
                })),
            ));
        }
        if [self.last_object, self.last_image, self.last_pages] != [d.u32()?, d.u32()?, d.u32()?] {
            return d.fail("inconsistent PDF counters");
        }
        Ok(())
    }
}
