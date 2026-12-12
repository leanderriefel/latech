use crate::{JpegImage, PngColor, PngImage, PngTransparency, decode_png, raster_jpeg, raster_png};
use std::rc::Rc;

/// Raster data shared by image registrations and shipped pages.
#[derive(Clone, Debug)]
pub enum RasterImage {
    Png(Rc<PngImage>),
    Jpeg(Rc<JpegImage>),
}

impl RasterImage {
    pub fn dimensions(&self) -> [u32; 2] {
        match self {
            Self::Png(image) => [image.width, image.height],
            Self::Jpeg(image) => image.dimensions(),
        }
    }

    pub(crate) fn format(&self) -> &'static str {
        match self {
            Self::Png(_) => "PNG",
            Self::Jpeg(_) => "JPEG",
        }
    }

    pub(crate) fn decoded_bytes(&self) -> usize {
        let Self::Png(image) = self else {
            return 0;
        };
        let palette = match &image.color {
            PngColor::Indexed { palette } => palette.capacity(),
            _ => 0,
        };
        let transparency = match &image.transparency {
            PngTransparency::Opaque => 0,
            PngTransparency::Alpha { samples, .. } => samples.capacity(),
            PngTransparency::ColorKey(keys) => keys.capacity() * size_of::<u16>(),
        };
        let profile = image
            .icc_profile
            .as_ref()
            .map_or(0, |icc| icc.bytes().len());
        image.samples.capacity() + palette + transparency + profile
    }

    pub(crate) fn density_dpi(&self) -> Option<[i64; 2]> {
        match self {
            Self::Png(image) => {
                image
                    .pixel_dimensions
                    .filter(|density| density.meters)
                    .map(|density| {
                        [density.x, density.y].map(|axis| (f64::from(axis) * 0.0254).round() as i64)
                    })
            }
            Self::Jpeg(image) => image.density,
        }
    }

    pub(crate) fn has_signature(bytes: &[u8]) -> bool {
        bytes.starts_with(raster_png::SIGNATURE) || bytes.starts_with(raster_jpeg::SIGNATURE)
    }

    pub(crate) fn read(requested: &str, data: Rc<[u8]>) -> Result<Self, String> {
        let extension = requested
            .rsplit_once('.')
            .map_or("", |(_, extension)| extension);
        let png = data.starts_with(raster_png::SIGNATURE);
        let jpeg = data.starts_with(raster_jpeg::SIGNATURE);
        if png || (!jpeg && extension.eq_ignore_ascii_case("png")) {
            return decode_png(&data)
                .map(|image| Self::Png(Rc::new(image)))
                .map_err(|error| format!("PNG image {requested:?}: {error}"));
        }
        if jpeg
            || ["jpg", "jpeg"]
                .iter()
                .any(|name| extension.eq_ignore_ascii_case(name))
        {
            return raster_jpeg::inspect(data)
                .map(|image| Self::Jpeg(Rc::new(image)))
                .map_err(|error| format!("JPEG image {requested:?}: {error}"));
        }
        Err(format!(
            "unsupported image {requested:?}, expected PDF, PNG or JPEG"
        ))
    }
}
