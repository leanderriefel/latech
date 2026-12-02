use super::boxes::BoxNode;
use super::dimensions::MAX_DIMENSION;
use super::parameters::PDF_IMAGE_RESOLUTION;
use super::{CatCode, Key, Meaning, Primitive, TexEngine, TexTokenKind};
use crate::{BinarySource, CompileError, Origin, PngColor, PngImage, PngTransparency, decode_png};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_IMAGES: usize = 4096;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_FILENAME_BYTES: usize = 4096;
const SP_PER_100_INCH: i64 = 473_628_672;
const MAX_RESOLUTION: i64 = 65_535;
const MAX_NATURAL_INCHES: i64 = MAX_DIMENSION * 100 / SP_PER_100_INCH;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Register,
    Reference,
    Last,
}

#[derive(Default)]
pub(super) struct State {
    registered: Vec<Rc<RegisteredImage>>,
    decoded: HashMap<String, Rc<PngImage>>,
    decoded_bytes: usize,
}

impl State {
    pub(super) fn last(&self) -> i64 {
        self.registered.len() as i64
    }

    pub(super) fn has_registrations(&self) -> bool {
        !self.registered.is_empty()
    }
}

#[derive(Debug)]
pub(crate) struct RegisteredImage {
    pub(crate) png: Rc<PngImage>,
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) depth: i64,
}

impl RegisteredImage {
    pub(crate) fn extent(&self) -> i64 {
        self.height + self.depth
    }
}

impl TexEngine<'_> {
    pub(super) fn register_image_primitives(&mut self) {
        for (name, command) in [
            ("pdfximage", Command::Register),
            ("pdfrefximage", Command::Reference),
            ("pdflastximage", Command::Last),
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
                self.register_png(origin)
            }
            Command::Reference => {
                self.check_pdf_output("pdfrefximage", origin)?;
                let id = self.read_integer(origin)?;
                let image = usize::try_from(id - 1)
                    .ok()
                    .and_then(|index| self.images.registered.get(index))
                    .cloned()
                    .ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            format!("no image registered for \\pdfrefximage {id}"),
                        )
                    })?;
                let node = BoxNode::Image { image, origin };
                if self.in_source_math() {
                    self.append_source_math_passthrough(node, origin)
                } else {
                    self.append_box_node(node, origin)
                }
            }
            Command::Last => Err(self
                .source_map
                .error(origin, "\\pdflastximage requires an internal-value context")),
        }
    }

    fn register_png(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.images.registered.len() == MAX_IMAGES {
            return Err(self
                .source_map
                .error(origin, "image registration limit exceeded"));
        }
        let (mut width, mut height, mut depth) = (None, None, None);
        loop {
            let dimension = if self.measurement_keyword("width", origin)? {
                &mut width
            } else if self.measurement_keyword("height", origin)? {
                &mut height
            } else if self.measurement_keyword("depth", origin)? {
                &mut depth
            } else {
                break;
            };
            *dimension = Some(self.read_dimension(origin)?);
        }
        for option in ["attr", "named"] {
            if self.measurement_keyword(option, origin)? {
                return Err(self.source_map.error(
                    origin,
                    format!("\\pdfximage {option} is unsupported for PNG"),
                ));
            }
        }
        if self.measurement_keyword("page", origin)? && self.read_integer(origin)? != 1 {
            return Err(self.source_map.error(origin, "PNG images have only page 1"));
        }
        for option in [
            "colorspace",
            "mediabox",
            "cropbox",
            "bleedbox",
            "trimbox",
            "artbox",
        ] {
            if self.measurement_keyword(option, origin)? {
                return Err(self.source_map.error(
                    origin,
                    format!("\\pdfximage {option} is unsupported for PNG"),
                ));
            }
        }
        let path = self.scan_image_filename(origin)?;
        let png = self.load_png(&path, origin)?;
        let (x_dpi, y_dpi) = self.png_resolution(&png, origin)?;
        let x = i64::from(png.width);
        let y = i64::from(png.height);
        let (width, height, depth) = match (width, height, depth) {
            (None, None, depth) => {
                let natural_height = scale(SP_PER_100_INCH, y, 100 * y_dpi);
                if let Some(depth) = depth {
                    (scale(natural_height, x, y), natural_height - depth, depth)
                } else {
                    (scale(SP_PER_100_INCH, x, 100 * x_dpi), natural_height, 0)
                }
            }
            (None, Some(height), depth) => {
                let depth = depth.unwrap_or(0);
                (scale(height + depth, x, y), height, depth)
            }
            (Some(width), height, depth) => {
                let depth = depth.unwrap_or(0);
                let height = height.unwrap_or_else(|| scale(width, y, x) - depth);
                (width, height, depth)
            }
        };
        let extent = height + depth;
        if width < 0 || extent < 0 {
            return Err(self
                .source_map
                .error(origin, "mirrored PNG placement is unsupported"));
        }
        if [width, height, depth, extent]
            .iter()
            .any(|dimension| dimension.abs() > MAX_DIMENSION)
        {
            return Err(self
                .source_map
                .error(origin, "PNG image exceeds TeX's dimension range"));
        }
        self.images.registered.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate image registration")
        })?;
        self.images.registered.push(Rc::new(RegisteredImage {
            png,
            width,
            height,
            depth,
        }));
        Ok(())
    }

    fn scan_image_filename(&mut self, origin: Origin) -> Result<String, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            let opening = loop {
                let token = engine.next_nonspace_expanded()?.ok_or_else(|| {
                    engine
                        .source_map
                        .error(origin, "missing braced \\pdfximage filename")
                })?;
                if engine.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                    break token;
                }
            };
            if !matches!(
                opening.kind,
                TexTokenKind::Character(_, CatCode::BeginGroup)
            ) {
                return Err(engine
                    .source_map
                    .error(opening.origin, "\\pdfximage requires a braced PNG filename"));
            }
            let tokens = engine.collect_live_expanded_list_limited(
                origin,
                true,
                "image filename",
                MAX_FILENAME_BYTES,
            )?;
            let mut name = String::new();
            for token in tokens {
                name.push_str(&engine.converted_write_token(token.kind, true, true));
                if name.len() > MAX_FILENAME_BYTES {
                    return Err(engine
                        .source_map
                        .error(origin, "image filename exceeds 4096 bytes"));
                }
            }
            name.retain(|character| character != '"');
            if name.is_empty() || name.contains('\0') {
                return Err(engine
                    .source_map
                    .error(origin, "image filename must be nonempty and contain no NUL"));
            }
            engine.host_filename(name, origin)
        })
    }

    fn load_png(&mut self, requested: &str, origin: Origin) -> Result<Rc<PngImage>, CompileError> {
        let parent = &self.source_map.sources[self.physical_source_index()].path;
        let loaded = self
            .provider
            .as_mut()
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "PNG input requires an input provider")
            })?
            .load_binary(parent, requested)
            .map_err(|message| self.source_map.error(origin, message))?;
        if let Some(png) = self.images.decoded.get(&loaded.path) {
            return Ok(Rc::clone(png));
        }
        if self.source_map.binary_sources.len() >= super::MAX_INPUT_FILES {
            return Err(self
                .source_map
                .error(origin, "binary input file count exceeded"));
        }
        if loaded.data.len() > super::MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(self
                .source_map
                .error(origin, "PNG binary input byte budget exceeded"));
        }
        self.source_map.binary_sources.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate PNG input provenance")
        })?;
        self.input_bytes += loaded.data.len();
        self.source_map.binary_sources.push(BinarySource {
            path: loaded.path.clone(),
            byte_len: loaded.data.len(),
            loaded_from: origin,
        });
        let png = decode_png(&loaded.data).map_err(|error| {
            self.source_map
                .error(origin, format!("PNG image {requested:?}: {error}"))
        })?;
        let palette_bytes = match &png.color {
            PngColor::Indexed { palette } => palette.capacity(),
            _ => 0,
        };
        let transparency_bytes = match &png.transparency {
            PngTransparency::Opaque => 0,
            PngTransparency::Alpha { samples, .. } => samples.capacity(),
            PngTransparency::ColorKey(keys) => keys.capacity() * size_of::<u16>(),
        };
        let decoded_bytes = png.samples.capacity() + palette_bytes + transparency_bytes;
        if decoded_bytes > MAX_DECODED_BYTES - self.images.decoded_bytes {
            return Err(self
                .source_map
                .error(origin, "decoded PNG image byte budget exceeded"));
        }
        self.images.decoded.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "could not allocate decoded PNG registry")
        })?;
        self.images.decoded_bytes += decoded_bytes;
        let png = Rc::new(png);
        self.images.decoded.insert(loaded.path, Rc::clone(&png));
        Ok(png)
    }

    fn png_resolution(
        &mut self,
        png: &PngImage,
        origin: Origin,
    ) -> Result<(i64, i64), CompileError> {
        let default = self
            .count_value(PDF_IMAGE_RESOLUTION)
            .clamp(0, MAX_RESOLUTION);
        let fallback = if default == 0 { 72 } else { default };
        let Some(pixels) = png.pixel_dimensions.filter(|pixels| pixels.meters) else {
            return Ok((fallback, fallback));
        };
        let x = (f64::from(pixels.x) * 0.0254).round() as i64;
        let y = (f64::from(pixels.y) * 0.0254).round() as i64;
        let warning = if x > MAX_RESOLUTION || y > MAX_RESOLUTION {
            "too large image resolution ignored"
        } else if x == 0 && y == 0 {
            return Ok((fallback, fallback));
        } else if i64::from(png.width) >= x * MAX_NATURAL_INCHES
            || i64::from(png.height) >= y * MAX_NATURAL_INCHES
        {
            "too small image resolution ignored"
        } else {
            return Ok((x, y));
        };
        self.queue_execution_trace(origin, format!("PNG: {warning}"))?;
        Ok((fallback, fallback))
    }
}

fn scale(value: i64, numerator: i64, denominator: i64) -> i64 {
    let magnitude = value.abs() * numerator;
    (magnitude + denominator / 2) / denominator * value.signum()
}
