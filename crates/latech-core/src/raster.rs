use crate::raster_png::{self, CheckedPng};
use crate::{
    EncodedPng, EncodedPngTransparency, JpegImage, PngColor, PngImage, PngTransparency, raster_jpeg,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

/// Raster data shared by image registrations and shipped pages.
#[derive(Clone, Debug)]
pub enum RasterImage {
    Png(Rc<PngImage>),
    /// A checked PNG that can be embedded without decoding its samples.
    EncodedPng(Rc<EncodedPng>),
    Jpeg(Rc<JpegImage>),
}

thread_local! {
    /// Checked PNGs that are still alive, so a later pass over an unchanged
    /// file need not inflate it again. This keeps no image alive by itself.
    static CHECKED: RefCell<Vec<Weak<EncodedPng>>> = const { RefCell::new(Vec::new()) };
}

/// Find a checked PNG read from identical bytes.
fn checked_png(data: &Rc<[u8]>) -> Option<Rc<EncodedPng>> {
    CHECKED.with_borrow_mut(|images| {
        images.retain(|image| image.strong_count() > 0);
        images.iter().filter_map(Weak::upgrade).find(|image| {
            let file = image.file();
            Rc::ptr_eq(file, data) || file == data
        })
    })
}

impl RasterImage {
    pub fn dimensions(&self) -> [u32; 2] {
        match self {
            Self::Png(image) => [image.width, image.height],
            Self::EncodedPng(image) => [image.width(), image.height()],
            Self::Jpeg(image) => image.dimensions(),
        }
    }

    pub(crate) fn format(&self) -> &'static str {
        match self {
            Self::Png(_) | Self::EncodedPng(_) => "PNG",
            Self::Jpeg(_) => "JPEG",
        }
    }

    /// Bytes charged against the job's image budget. A retained PNG stream is
    /// charged for its samples because a writer can still request all of them.
    pub(crate) fn decoded_bytes(&self) -> usize {
        let (color, samples, transparency, profile) = match self {
            Self::Jpeg(_) => return 0,
            Self::Png(image) => (
                &image.color,
                image.samples.capacity(),
                match &image.transparency {
                    PngTransparency::Opaque => 0,
                    PngTransparency::Alpha { samples, .. } => samples.capacity(),
                    PngTransparency::ColorKey(keys) => keys.capacity() * size_of::<u16>(),
                },
                &image.icc_profile,
            ),
            Self::EncodedPng(image) => (
                &image.color,
                image.decoded_bytes(),
                match &image.transparency {
                    EncodedPngTransparency::ColorKey(keys) => keys.capacity() * size_of::<u16>(),
                    _ => 0,
                },
                &image.icc_profile,
            ),
        };
        let palette = match color {
            PngColor::Indexed { palette } => palette.capacity(),
            _ => 0,
        };
        let profile = profile.as_ref().map_or(0, |icc| icc.bytes().len());
        samples + palette + transparency + profile
    }

    pub(crate) fn density_dpi(&self) -> Option<[i64; 2]> {
        let pixels = match self {
            Self::Png(image) => image.pixel_dimensions,
            Self::EncodedPng(image) => image.pixel_dimensions,
            Self::Jpeg(image) => return image.density,
        };
        pixels.filter(|density| density.meters).map(|density| {
            [density.x, density.y].map(|axis| (f64::from(axis) * 0.0254).round() as i64)
        })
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
            if let Some(image) = checked_png(&data) {
                return Ok(Self::EncodedPng(image));
            }
            return CheckedPng::read(&data)
                .map(|png| match png {
                    CheckedPng::Decoded(image) => Self::Png(Rc::new(image)),
                    CheckedPng::Encoded(image) => {
                        let image = Rc::new(image);
                        CHECKED.with_borrow_mut(|images| images.push(Rc::downgrade(&image)));
                        Self::EncodedPng(image)
                    }
                })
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
