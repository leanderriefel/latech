use crate::{
    HEX, Pdf,
    source::allocate_id,
    source_images::{ImageGroup, ImageResource},
};
use latech_core::{
    EncodedPng, EncodedPngTransparency, JpegColor, JpegImage, PdfStreamCompression, PdfVersion,
    PngColor, PngIccProfile, PngImage, PngTransparency, RasterImage,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;

mod srgb;

const MAX_IMAGES: usize = 4096;
const MAX_EMBEDDED_IMAGE_BYTES: usize = 256 * 1024 * 1024;
const RENDERING_INTENTS: [&str; 4] = [
    "Perceptual",
    "RelativeColorimetric",
    "Saturation",
    "AbsoluteColorimetric",
];

#[derive(Clone, Copy)]
enum ColorModel {
    Gray,
    Rgb,
}

impl ColorModel {
    fn components(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
        }
    }

    fn device_space(self) -> &'static str {
        match self {
            Self::Gray => "/DeviceGray",
            Self::Rgb => "/DeviceRGB",
        }
    }
}

#[derive(Clone, Copy)]
struct CalibratedColor {
    profile_id: u32,
    intent: &'static str,
}

#[derive(Clone, Copy)]
struct ImageObject {
    id: u32,
    interpolate: Option<bool>,
}

impl ImageObject {
    fn entries(self, dimensions: [u32; 2], bits: u8) -> Vec<u8> {
        let mut entries = image_entries(dimensions, bits);
        if let Some(flag) = self.interpolate {
            put!(entries, " /Interpolate {flag}");
        }
        entries
    }
}

#[derive(Clone)]
enum PngSource {
    Decoded(Rc<PngImage>),
    /// Checked scanlines in their original zlib stream.
    Encoded(Rc<EncodedPng>),
}

impl PngSource {
    fn dimensions(&self) -> [u32; 2] {
        match self {
            Self::Decoded(image) => [image.width, image.height],
            Self::Encoded(image) => [image.width(), image.height()],
        }
    }

    fn bits(&self) -> u8 {
        match self {
            Self::Decoded(image) => image.bits_per_component,
            Self::Encoded(image) => image.bits_per_component(),
        }
    }

    fn color(&self) -> &PngColor {
        match self {
            Self::Decoded(image) => &image.color,
            Self::Encoded(image) => &image.color,
        }
    }

    fn profile(&self) -> (Option<&PngIccProfile>, Option<u8>) {
        match self {
            Self::Decoded(image) => (image.icc_profile.as_ref(), image.srgb_intent),
            Self::Encoded(image) => (image.icc_profile.as_ref(), image.srgb_intent),
        }
    }

    fn has_soft_mask(&self) -> bool {
        match self {
            Self::Decoded(image) => matches!(image.transparency, PngTransparency::Alpha { .. }),
            Self::Encoded(image) => matches!(
                image.transparency,
                EncodedPngTransparency::Interleaved | EncodedPngTransparency::Palette(_)
            ),
        }
    }

    fn color_key(&self) -> Option<&[u16]> {
        match self {
            Self::Decoded(image) => match &image.transparency {
                PngTransparency::ColorKey(key) => Some(key),
                _ => None,
            },
            Self::Encoded(image) => match &image.transparency {
                EncodedPngTransparency::ColorKey(key) => Some(key),
                _ => None,
            },
        }
    }

    /// Decoded bytes charged against the document's image budget.
    fn embedded_bytes(&self, model: ColorModel) -> Result<usize, String> {
        match self {
            Self::Decoded(image) => validate_samples(image, model),
            Self::Encoded(image) => {
                let [color, mut mask] = image.sample_bytes();
                if self.color_key().is_some() && self.bits() == 16 {
                    mask = image.width().div_ceil(8) as usize * image.height() as usize;
                }
                let palette = match &image.color {
                    PngColor::Indexed { palette } => palette.len(),
                    _ => 0,
                };
                let profile = image.icc_profile.as_ref().map_or(0, |p| p.bytes().len());
                Ok(color + mask + palette + profile)
            }
        }
    }
}

enum RasterObject {
    Profile {
        id: u32,
        model: ColorModel,
        embedded: Option<PngIccProfile>,
        compression: PdfStreamCompression,
    },
    Png {
        object: ImageObject,
        image: PngSource,
        mask_id: Option<u32>,
        model: ColorModel,
        color: Option<CalibratedColor>,
        compression: PdfStreamCompression,
    },
    Jpeg {
        object: ImageObject,
        image: Rc<JpegImage>,
    },
}

#[derive(Default)]
pub(super) struct RasterImages {
    by_image: BTreeMap<(*const (), Option<bool>), ImageResource>,
    objects: Vec<RasterObject>,
    srgb_profiles: [Option<u32>; 2],
    embedded_bytes: usize,
}

impl RasterImages {
    pub(super) fn register(
        &mut self,
        image: &RasterImage,
        interpolate: Option<bool>,
        next_id: &mut u32,
        compression: PdfStreamCompression,
    ) -> Result<(), String> {
        let identity = (image_identity(image), interpolate);
        if self.by_image.contains_key(&identity) {
            return Ok(());
        }
        if self.by_image.len() >= MAX_IMAGES {
            return Err("source PDF exceeds the 4096-image limit".into());
        }

        let (resource, bytes) = match image {
            RasterImage::Png(image) => {
                let image = PngSource::Decoded(Rc::clone(image));
                self.register_png(image, interpolate, next_id, compression)?
            }
            RasterImage::EncodedPng(image) => {
                let image = PngSource::Encoded(Rc::clone(image));
                self.register_png(image, interpolate, next_id, compression)?
            }
            RasterImage::Jpeg(image) => {
                let bytes = image.bytes().len();
                self.check_budget(bytes)?;
                let id = allocate_id(next_id)?;
                self.objects.push(RasterObject::Jpeg {
                    object: ImageObject { id, interpolate },
                    image: Rc::clone(image),
                });
                (ImageResource { id, group: None }, bytes)
            }
        };
        self.by_image.insert(identity, resource);
        self.embedded_bytes += bytes;
        Ok(())
    }

    fn register_png(
        &mut self,
        image: PngSource,
        interpolate: Option<bool>,
        next_id: &mut u32,
        compression: PdfStreamCompression,
    ) -> Result<(ImageResource, usize), String> {
        let model = match image.color() {
            PngColor::Gray => ColorModel::Gray,
            PngColor::Rgb | PngColor::Indexed { .. } => ColorModel::Rgb,
        };
        let bytes = image.embedded_bytes(model)?;
        self.check_budget(bytes)?;

        let color = match image.profile() {
            (Some(_), Some(_)) => return Err("conflicting PNG color profiles".into()),
            (Some(profile), None) => {
                if profile.is_gray() != matches!(model, ColorModel::Gray) {
                    return Err("PNG ICC profile does not match image color space".into());
                }
                let profile_id = allocate_id(next_id)?;
                self.objects.push(RasterObject::Profile {
                    id: profile_id,
                    model,
                    embedded: Some(profile.clone()),
                    compression,
                });
                Some(CalibratedColor {
                    profile_id,
                    intent: RENDERING_INTENTS[usize::from(profile.rendering_intent())],
                })
            }
            (None, Some(intent)) => {
                let intent = *RENDERING_INTENTS
                    .get(usize::from(intent))
                    .ok_or("invalid PNG sRGB rendering intent")?;
                let slot = &mut self.srgb_profiles[model as usize];
                let profile_id = match *slot {
                    Some(id) => id,
                    None => {
                        let id = allocate_id(next_id)?;
                        self.objects.push(RasterObject::Profile {
                            id,
                            model,
                            embedded: None,
                            compression,
                        });
                        *slot = Some(id);
                        id
                    }
                };
                Some(CalibratedColor { profile_id, intent })
            }
            (None, None) => None,
        };
        let has_soft_mask = image.has_soft_mask();
        let mask_id = if has_soft_mask || image.color_key().is_some() && image.bits() == 16 {
            Some(allocate_id(next_id)?)
        } else {
            None
        };
        let resource = ImageResource {
            id: allocate_id(next_id)?,
            group: has_soft_mask.then_some(ImageGroup::RasterSoftMask),
        };
        self.objects.push(RasterObject::Png {
            object: ImageObject {
                id: resource.id,
                interpolate,
            },
            image,
            mask_id,
            model,
            color,
            compression,
        });
        Ok((resource, bytes))
    }

    fn check_budget(&self, bytes: usize) -> Result<(), String> {
        if bytes > MAX_EMBEDDED_IMAGE_BYTES - self.embedded_bytes {
            return Err("source PDF embedded raster data exceed 256 MiB".into());
        }
        Ok(())
    }

    pub(super) fn resource(
        &self,
        image: &RasterImage,
        interpolate: Option<bool>,
    ) -> Result<ImageResource, String> {
        self.by_image
            .get(&(image_identity(image), interpolate))
            .copied()
            .ok_or_else(|| "source PDF image was not registered".into())
    }

    pub(super) fn write(&self, pdf: &mut Pdf) -> Result<(), String> {
        for object in &self.objects {
            match object {
                RasterObject::Profile {
                    id,
                    model,
                    embedded,
                    compression,
                } => {
                    pdf.require_version(PdfVersion::V1_3, "embedding ICC color profiles")?;
                    let entries = format!(
                        " /N {} /Alternate {}",
                        model.components(),
                        model.device_space()
                    );
                    let generated;
                    let bytes = match embedded {
                        Some(profile) => profile.bytes(),
                        None => {
                            generated = srgb::profile(*model);
                            &generated
                        }
                    };
                    pdf.generated_stream(*id, bytes, None, entries.as_bytes(), *compression)?;
                }
                RasterObject::Png {
                    object,
                    image,
                    mask_id,
                    model,
                    color,
                    compression,
                } => {
                    if image.bits() == 16 {
                        pdf.require_version(PdfVersion::V1_5, "embedding 16-bit PNG samples")?;
                    }
                    write_png(pdf, *object, image, *mask_id, *model, *color, *compression)?;
                }
                RasterObject::Jpeg { object, image } => write_jpeg(pdf, *object, image),
            }
        }
        Ok(())
    }
}

fn image_identity(image: &RasterImage) -> *const () {
    match image {
        RasterImage::Png(image) => Rc::as_ptr(image).cast(),
        RasterImage::EncodedPng(image) => Rc::as_ptr(image).cast(),
        RasterImage::Jpeg(image) => Rc::as_ptr(image).cast(),
    }
}

fn write_jpeg(pdf: &mut Pdf, object: ImageObject, image: &JpegImage) {
    let mut entries = object.entries(image.dimensions(), 8);
    entries.extend_from_slice(b" /Filter /DCTDecode");
    entries.extend_from_slice(match image.color() {
        JpegColor::Gray => b" /ColorSpace /DeviceGray",
        JpegColor::Rgb => b" /ColorSpace /DeviceRGB",
        // pdfTeX uses inverted CMYK samples for four-component JPEGs.
        JpegColor::Cmyk => b" /ColorSpace /DeviceCMYK /Decode [1 0 1 0 1 0 1 0]",
    });
    pdf.stream_with_entries(object.id, image.bytes(), None, &entries);
}

fn write_png(
    pdf: &mut Pdf,
    object: ImageObject,
    source: &PngSource,
    mask_id: Option<u32>,
    model: ColorModel,
    color: Option<CalibratedColor>,
    compression: PdfStreamCompression,
) -> Result<(), String> {
    let dimensions = source.dimensions();
    let bits = source.bits();
    let mut entries = object.entries(dimensions, bits);
    entries.extend_from_slice(b" /ColorSpace ");
    if matches!(source.color(), PngColor::Indexed { .. }) {
        entries.extend_from_slice(b"[/Indexed ");
    }
    if let Some(color) = color {
        put!(entries, "[/ICCBased {} 0 R]", color.profile_id);
    } else {
        entries.extend_from_slice(model.device_space().as_bytes());
    }
    if let PngColor::Indexed { palette } = source.color() {
        put!(entries, " {} <", palette.len() / 3 - 1);
        entries.reserve(palette.len() * 2 + 2);
        for &byte in palette {
            entries.extend_from_slice(&[HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
        }
        entries.extend_from_slice(b">]");
    }
    if let Some(color) = color {
        put!(entries, " /Intent /{}", color.intent);
    }
    if let (Some(key), None) = (source.color_key(), mask_id) {
        entries.extend_from_slice(b" /Mask [");
        for component in key {
            put!(entries, " {component} {component}");
        }
        entries.extend_from_slice(b" ]");
    }

    // A writer that leaves streams uncompressed still receives plain samples.
    let encoded = match source {
        PngSource::Encoded(image) if compression.encode(b"")?.is_some() => Some(image),
        _ => None,
    };
    if let (Some(image), Some(mask_id)) = (encoded, mask_id)
        && image.transparency == EncodedPngTransparency::Interleaved
    {
        let rows = image.split_scanlines().map_err(|error| error.to_string())?;
        let mut mask_entries = image_entries(dimensions, bits);
        mask_entries.extend_from_slice(b" /ColorSpace /DeviceGray");
        predictor_entries(&mut mask_entries, 1, bits, dimensions[0]);
        pdf.generated_stream(mask_id, &rows.alpha, None, &mask_entries, compression)?;
        put!(entries, " /SMask {mask_id} 0 R");
        predictor_entries(&mut entries, model.components(), bits, dimensions[0]);
        return pdf.generated_stream(object.id, &rows.color, None, &entries, compression);
    }

    // Only a separate mask or an uncompressed image needs decoded samples.
    let decoded;
    let image = match source {
        PngSource::Decoded(image) => Some(&**image),
        PngSource::Encoded(image) if encoded.is_none() || mask_id.is_some() => {
            decoded = image.decode().map_err(|error| error.to_string())?;
            Some(&decoded)
        }
        PngSource::Encoded(_) => None,
    };
    if let (Some(image), Some(mask_id)) = (image, mask_id) {
        match &image.transparency {
            PngTransparency::ColorKey(key) => {
                let samples = stencil_mask(image, key)?;
                let mut mask_entries = image_entries(dimensions, 1);
                mask_entries.extend_from_slice(b" /ImageMask true");
                pdf.generated_stream(mask_id, &samples, None, &mask_entries, compression)?;
                put!(entries, " /Mask {mask_id} 0 R");
            }
            PngTransparency::Alpha {
                bits_per_component,
                samples,
            } => {
                let mut mask_entries = image_entries(dimensions, *bits_per_component);
                mask_entries.extend_from_slice(b" /ColorSpace /DeviceGray");
                pdf.generated_stream(mask_id, samples, None, &mask_entries, compression)?;
                put!(entries, " /SMask {mask_id} 0 R");
            }
            PngTransparency::Opaque => {
                unreachable!("mask IDs follow the registered raster transparency")
            }
        }
    }
    if let Some(image) = encoded {
        let components = match image.color {
            PngColor::Rgb => 3,
            PngColor::Gray | PngColor::Indexed { .. } => 1,
        };
        predictor_entries(&mut entries, components, bits, dimensions[0]);
        pdf.compressed_stream(object.id, &image.zlib_bytes(), None, &entries);
        return Ok(());
    }
    let samples = &image.expect("uncompressed images are decoded").samples;
    pdf.generated_stream(object.id, samples, None, &entries, compression)
}

/// PDF readers undo PNG filters row by row when a predictor of at least 10 is set.
fn predictor_entries(entries: &mut Vec<u8>, colors: usize, bits: u8, columns: u32) {
    put!(
        entries,
        " /DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent {bits} /Columns {columns} >>"
    );
}

fn stencil_mask(image: &PngImage, key: &[u16]) -> Result<Vec<u8>, String> {
    // Consumers can truncate 16-bit samples before applying a color-key array.
    // Compare the original channels and transport the exact binary mask instead.
    let length = sample_length(image, 1, 1).ok_or("source PDF mask sample size overflow")?;
    let mut samples = Vec::new();
    samples
        .try_reserve_exact(length)
        .map_err(|_| "could not allocate source PDF image mask")?;
    match key {
        [gray] => pack_stencil(image, [*gray], &mut samples),
        [r, g, b] => pack_stencil(image, [*r, *g, *b], &mut samples),
        _ => unreachable!("validated grayscale or RGB color key"),
    }
    Ok(samples)
}

fn pack_stencil<const CHANNELS: usize>(image: &PngImage, key: [u16; CHANNELS], mask: &mut Vec<u8>) {
    let key = key.map(u16::to_be_bytes);
    let (channels, _) = image.samples.as_chunks::<2>();
    let (pixels, _) = channels.as_chunks::<CHANNELS>();
    for row in pixels.chunks_exact(image.width as usize) {
        for group in row.chunks(8) {
            let mut byte = 0;
            for (bit, pixel) in group.iter().enumerate() {
                byte |= u8::from(*pixel == key) << (7 - bit);
            }
            mask.push(byte);
        }
    }
}

fn image_entries([width, height]: [u32; 2], bits: u8) -> Vec<u8> {
    format!(
        " /Type /XObject /Subtype /Image /Width {width} /Height {height} /BitsPerComponent {bits}"
    )
    .into_bytes()
}

fn validate_samples(image: &PngImage, model: ColorModel) -> Result<usize, String> {
    if image.width == 0 || image.height == 0 {
        return Err("source PDF image has zero pixel dimensions".into());
    }
    let bits = image.bits_per_component;
    let (components, palette_bytes) = match &image.color {
        PngColor::Gray if matches!(bits, 1 | 2 | 4 | 8 | 16) => (1, 0),
        PngColor::Rgb if matches!(bits, 8 | 16) => (3, 0),
        PngColor::Indexed { palette }
            if matches!(bits, 1 | 2 | 4 | 8)
                && !palette.is_empty()
                && palette.len().is_multiple_of(3)
                && palette.len() / 3 <= 1 << bits =>
        {
            (1, palette.len())
        }
        _ => return Err("source PDF image has an invalid PNG color model or sample depth".into()),
    };
    if sample_length(image, components, bits) != Some(image.samples.len()) {
        return Err("source PDF image has an invalid sample length".into());
    }
    let mask_bytes = match &image.transparency {
        PngTransparency::Opaque => 0,
        PngTransparency::ColorKey(key) => {
            if palette_bytes != 0
                || key.len() != model.components()
                || key.iter().any(|&value| u32::from(value) >= 1u32 << bits)
            {
                return Err("source PDF image has an invalid color-key mask".into());
            }
            if bits == 16 {
                sample_length(image, 1, 1).ok_or("source PDF mask sample size overflow")?
            } else {
                0
            }
        }
        PngTransparency::Alpha {
            bits_per_component,
            samples,
        } => {
            if !matches!(bits_per_component, 8 | 16)
                || sample_length(image, 1, *bits_per_component) != Some(samples.len())
            {
                return Err("source PDF image has an invalid alpha sample depth or length".into());
            }
            samples.len()
        }
    };
    image
        .samples
        .len()
        .checked_add(palette_bytes)
        .and_then(|bytes| bytes.checked_add(mask_bytes))
        .and_then(|bytes| {
            bytes.checked_add(image.icc_profile.as_ref().map_or(0, |p| p.bytes().len()))
        })
        .ok_or_else(|| "source PDF raster sample size overflow".into())
}

fn sample_length(image: &PngImage, components: usize, bits: u8) -> Option<usize> {
    (image.width as usize)
        .checked_mul(components * usize::from(bits))?
        .div_ceil(8)
        .checked_mul(image.height as usize)
}

#[cfg(test)]
mod tests;
