use super::boxes::BoxNode;
use super::dimensions::MAX_DIMENSION;
use super::parameters::PDF_IMAGE_RESOLUTION;
use super::pdf_objects::{Object, ShippedPdfObject};
use super::shipout::{PendingForm, ShippedForms};
use super::{CatCode, Key, Meaning, Primitive, TexEngine, TexTokenKind};
use crate::pdf_input::{ImageAttributes, PageBox, PageRequest, PdfInput};
use crate::{BinaryInputSource, BinarySource, CompileError, Origin, RasterImage, SourceImage};
use std::collections::{BTreeMap, HashMap};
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
}

impl ImageInteger {
    fn name(self) -> &'static str {
        match self {
            Self::Last => "pdflastximage",
            Self::Pages => "pdflastximagepages",
            Self::LastForm => "pdflastxform",
            Self::LastObject => "pdflastobj",
            Self::LastLink => "pdflastlink",
        }
    }
}

enum LoadedImage {
    Raster(RasterImage),
    Pdf(Box<PdfInput>),
}

#[derive(Clone)]
pub(super) enum Registration {
    Graphic(Rc<RegisteredImage>),
    Object(Object),
}

#[derive(Default)]
pub(super) struct State {
    // Source object numbers are shared by graphics, objects, links and page references.
    last_id: u32,
    pub(super) registered: Vec<(u32, Registration)>,
    last_link: u32,
    pub(super) shipped_objects: Vec<ShippedPdfObject>,
    pub(super) font_attributes: BTreeMap<u16, crate::pdf_objects::PdfEntries>,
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
}

impl State {
    pub(super) fn clone_for_preamble(&self) -> Option<Self> {
        let mut loaded = HashMap::with_capacity(self.loaded.len());
        for (path, image) in &self.loaded {
            let LoadedImage::Raster(image) = image else {
                return None;
            };
            loaded.insert(path.clone(), LoadedImage::Raster(image.clone()));
        }
        Some(Self {
            last_id: self.last_id,
            registered: self.registered.clone(),
            last_link: self.last_link,
            shipped_objects: self.shipped_objects.clone(),
            font_attributes: self.font_attributes.clone(),
            object_tokens: self.object_tokens,
            last_object: self.last_object,
            pending_forms: self.pending_forms.clone(),
            shipped_forms: self.shipped_forms.clone(),
            loaded,
            decoded_bytes: self.decoded_bytes,
            last_pages: self.last_pages,
            last_image: self.last_image,
            last_form: self.last_form,
        })
    }

    pub(super) fn integer(&self, integer: ImageInteger) -> i64 {
        match integer {
            ImageInteger::Last => self.last_image as i64,
            ImageInteger::Pages => i64::from(self.last_pages),
            ImageInteger::LastForm => self.last_form as i64,
            ImageInteger::LastObject => i64::from(self.last_object),
            ImageInteger::LastLink => i64::from(self.last_link),
        }
    }

    pub(super) fn has_registrations(&self) -> bool {
        self.last_id != 0
    }

    pub(super) fn next_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    pub(super) fn register_link(&mut self) -> u32 {
        self.last_link = self.next_id();
        self.last_link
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
        let mut requested = self.scan_image_text("image filename", origin)?;
        requested.retain(|character| character != '"');
        if requested.is_empty() || requested.contains('\0') {
            return Err(self
                .source_map
                .error(origin, "image filename must be nonempty and contain no NUL"));
        }
        let requested = self.host_filename(requested, origin)?;
        let path = self.load_image(&requested, origin)?;
        let error = |message| self.source_map.error(origin, message);
        let attributes = attributes
            .as_deref()
            .map(|text| ImageAttributes::parse(text, &mut self.pdf_input_budget))
            .transpose()
            .map_err(|detail| error(format!("image {requested:?}: {detail}")))?
            .unwrap_or_default();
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
                    let request = PageRequest {
                        number,
                        page_box: page_box.map(|(selection, _)| selection).unwrap_or_default(),
                        attributes,
                    };
                    let image = document
                        .page(request, budget)
                        .map_err(|detail| error(format!("PDF image {requested:?}: {detail}")))?;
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
            LoadedImage::Pdf(Box::new(doc))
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
