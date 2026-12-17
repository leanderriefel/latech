use super::*;
use crate::PdfSettings;

fn png(
    width: u32,
    bits: u8,
    color: PngColor,
    samples: Vec<u8>,
    transparency: PngTransparency,
) -> RasterImage {
    RasterImage::Png(Rc::new(PngImage {
        width,
        height: 2,
        bits_per_component: bits,
        color,
        samples,
        transparency,
        srgb_intent: None,
        icc_profile: None,
        pixel_dimensions: None,
    }))
}

fn objects(images: &[RasterImage]) -> Result<Vec<u8>, String> {
    let mut rasters = RasterImages::default();
    let mut id = 1;
    let mut pdf = Pdf::new(&PdfSettings::default());
    for image in images {
        rasters.register(image, None, &mut id, PdfStreamCompression::default())?;
    }
    rasters.write(&mut pdf)?;
    Ok(pdf.bytes)
}

#[test]
fn color_keys_compare_all_sixteen_bits_and_pad_each_stencil_row() {
    for (color, key) in [
        (PngColor::Gray, vec![0x1234_u16]),
        (PngColor::Rgb, vec![0x1234, 0x5678, 0x9abc]),
    ] {
        for width in (1..=17).chain([16_384_usize]) {
            let mut expected = vec![0; 2 * width.div_ceil(8)];
            let mut samples = Vec::new();
            for i in 0..2 * width {
                let mut pixel = key.clone();
                if i % 3 == 0 {
                    expected[i / width * width.div_ceil(8) + i % width / 8] |=
                        0x80 >> (i % width % 8);
                } else {
                    pixel[(i / 3) % key.len()] ^= 1;
                }
                samples.extend(pixel.into_iter().flat_map(u16::to_be_bytes));
            }
            let image = png(
                width as u32,
                16,
                color.clone(),
                samples,
                PngTransparency::ColorKey(key.clone()),
            );
            let bytes = objects(&[image]).unwrap();
            let marker = b"/ImageMask true >>\nstream\n";
            let start = bytes
                .windows(marker.len())
                .position(|w| w == marker)
                .unwrap()
                + marker.len();
            assert_eq!(&bytes[start..start + expected.len()], expected);
            assert!(bytes[start + expected.len()..].starts_with(b"\nendstream\n"));
        }
    }
}

#[test]
fn indexed_soft_masks_keep_exact_palette_bytes_and_resource_identity() {
    let image = png(
        2,
        1,
        PngColor::Indexed {
            palette: vec![0, 15, 16, 0xab, 0xcd, 255],
        },
        vec![0x40, 0x80],
        PngTransparency::Alpha {
            bits_per_component: 8,
            samples: vec![255, 0, 0, 255],
        },
    );
    let bytes = objects(&[image.clone(), image]).unwrap();
    let expected = b"1 0 obj\n<< /Length 4 /Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray >>\nstream\n\xff\0\0\xff\nendstream\nendobj\n\
        2 0 obj\n<< /Length 2 /Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 1 /ColorSpace [/Indexed /DeviceRGB 1 <000F10ABCDFF>] /SMask 1 0 R >>\nstream\n\x40\x80\nendstream\nendobj\n";
    assert!(bytes.ends_with(expected));
}

#[test]
fn equal_pixels_in_distinct_images_still_count_toward_the_object_limit() {
    let mut images = (0..4096)
        .map(|_| png(1, 8, PngColor::Gray, vec![0; 2], PngTransparency::Opaque))
        .collect::<Vec<_>>();
    images.push(images[0].clone());
    assert!(objects(&images).is_ok());
    images.push(png(
        1,
        8,
        PngColor::Gray,
        vec![0; 2],
        PngTransparency::Opaque,
    ));
    assert_eq!(
        objects(&images).unwrap_err(),
        "source PDF exceeds the 4096-image limit"
    );
}
