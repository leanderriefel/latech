use super::*;

fn png(width: u32, height: u32, depth: u8, format: u8, interlace: u8, rows: &[u8]) -> Vec<u8> {
    let mut bytes = SIGNATURE.to_vec();
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([depth, format, 0, 0, interlace]);
    chunk(&mut bytes, b"IHDR", &header);
    if format == 3 {
        chunk(&mut bytes, b"PLTE", &[0, 0, 0, 100, 200, 250]);
        chunk(&mut bytes, b"tRNS", &[128]);
    }
    chunk(&mut bytes, b"IDAT", &encode_zlib(rows));
    chunk(&mut bytes, b"IEND", &[]);
    bytes
}

#[test]
fn filters_recover_color_and_alpha_at_each_pixel_stride() {
    for (format, depth, channels, alpha) in [
        (0, 8, 1, false),
        (4, 8, 2, true),
        (2, 8, 3, false),
        (4, 16, 2, true),
        (6, 8, 4, true),
        (2, 16, 3, false),
        (6, 16, 4, true),
    ] {
        let size = usize::from(depth) / 8;
        let stride = channels * size;
        let width = 17;
        let row = width * stride;
        let pixels: Vec<u8> = (0..row * 5).map(|i| (i * 97 + i / 3) as u8).collect();
        let mut colors = Vec::new();
        let mut opacity = Vec::new();
        for pixel in pixels.chunks_exact(stride) {
            let (color, a) = pixel.split_at(stride - usize::from(alpha) * size);
            colors.extend_from_slice(color);
            opacity.extend_from_slice(a);
        }
        for first in 0..5 {
            let mut rows = Vec::new();
            for y in 0..5 {
                let filter = (first + y) % 5;
                rows.push(filter as u8);
                for x in 0..row {
                    let i = y * row + x;
                    let a = if x < stride { 0 } else { pixels[i - stride] };
                    let b = if y == 0 { 0 } else { pixels[i - row] };
                    let c = if y == 0 || x < stride {
                        0
                    } else {
                        pixels[i - row - stride]
                    };
                    let prediction = match filter {
                        0 => 0,
                        1 => a,
                        2 => b,
                        3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                        _ => {
                            let p = i16::from(a) + i16::from(b) - i16::from(c);
                            [a, b, c]
                                .into_iter()
                                .min_by_key(|&v| (p - i16::from(v)).abs())
                                .unwrap()
                        }
                    };
                    rows.push(pixels[i].wrapping_sub(prediction));
                }
            }
            let image = decode_png(&png(width as u32, 5, depth, format, 0, &rows)).unwrap();
            assert_eq!(image.samples, colors);
            assert_eq!(image.bits_per_component, depth);
            assert_eq!(
                image.transparency,
                if alpha {
                    PngTransparency::Alpha {
                        bits_per_component: depth,
                        samples: opacity.clone(),
                    }
                } else {
                    PngTransparency::Opaque
                }
            );
        }
    }
}

#[test]
fn adam7_reassembles_sparse_pixels_and_full_rows() {
    let pixels: Vec<u8> = (0..72).collect();
    let mut rows = Vec::new();
    for pass_row in [&[0][..], &[2], &[6, 8], &[1], &[7], &[3, 4, 5]] {
        rows.push(0);
        for &i in pass_row {
            rows.extend_from_slice(&pixels[i * 8..i * 8 + 8]);
        }
    }
    let image = decode_png(&png(3, 3, 16, 6, 1, &rows)).unwrap();
    let plain: Vec<_> = pixels
        .chunks_exact(24)
        .flat_map(|row| std::iter::once(0).chain(row.iter().copied()))
        .collect();
    assert_eq!(image, decode_png(&png(3, 3, 16, 6, 0, &plain)).unwrap());
}

#[test]
fn indexed_samples_check_bounds_and_default_missing_alpha_to_opaque() {
    for (depth, row) in [(1, &[0, 0x5f][..]), (8, &[0, 0, 1, 0])] {
        let image = decode_png(&png(3, 1, depth, 3, 0, row)).unwrap();
        assert_eq!(
            image.transparency,
            PngTransparency::Alpha {
                bits_per_component: 8,
                samples: vec![128, 255, 128]
            }
        );
    }
    assert_eq!(
        decode_png(&png(1, 1, 8, 3, 0, &[0, 2])),
        Err(PngError::Invalid("sample indexes past the end of PLTE"))
    );
}

#[test]
fn rgba_roundtrip_and_scanline_limits() {
    for width in [1, 3, 4, 5, 4096] {
        let rgba: Vec<u8> = (0..width * 4).map(|x| x as u8).collect();
        let decoded = decode_png(&encode_png_rgba(width, 1, &rgba).unwrap()).unwrap();
        let PngTransparency::Alpha { samples, .. } = decoded.transparency else {
            panic!("missing alpha")
        };
        assert_eq!(samples.len(), width as usize);
        assert_eq!(decoded.samples.len(), width as usize * 3);
        for ((rgb, a), pixel) in decoded
            .samples
            .chunks_exact(3)
            .zip(samples)
            .zip(rgba.chunks_exact(4))
        {
            assert_eq!(rgb, &pixel[..3]);
            assert_eq!(a, pixel[3]);
        }
    }
    assert!(matches!(
        decode_png(&png(16_384, 513, 8, 0, 0, &[])),
        Err(PngError::Limit(_))
    ));
    assert_eq!(
        decode_png(&png(1, 1, 8, 0, 0, &[5, 0])),
        Err(PngError::Invalid("scanline filter type"))
    );
    assert_eq!(
        decode_png(&png(1, 1, 8, 0, 0, &[0, 0, 0])),
        Err(PngError::Invalid(
            "inflated PNG data exceeds the scanline size"
        ))
    );
}

#[test]
fn png_checksums_cover_partial_and_complete_blocks() {
    let payload: Vec<u8> = (0..64).collect();
    for length in 0..=payload.len() {
        let data = &payload[..length];
        let mut crc = u32::MAX;
        for &byte in b"IDAT".iter().chain(data) {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 0 {
                    crc >> 1
                } else {
                    (crc >> 1) ^ 0xedb8_8320
                };
            }
        }
        assert_eq!(chunk_crc(b"IDAT", data), !crc);
    }
}

fn checked(bytes: &[u8]) -> Result<PngImage, PngError> {
    match CheckedPng::read(&std::rc::Rc::from(bytes))? {
        CheckedPng::Decoded(image) => Ok(image),
        CheckedPng::Encoded(image) => image.decode(),
    }
}

#[test]
fn retained_streams_accept_and_reject_the_same_files_as_the_decoder() {
    let formats = [
        (0, 1, 1),
        (0, 4, 1),
        (0, 8, 1),
        (0, 16, 1),
        (2, 8, 3),
        (2, 16, 3),
        (3, 1, 1),
        (4, 8, 2),
        (4, 16, 2),
        (6, 8, 4),
        (6, 16, 4),
    ];
    for (format, depth, channels) in formats {
        let row = (9 * channels * usize::from(depth)).div_ceil(8);
        let rows: Vec<u8> = (0..6_usize)
            .flat_map(|y| {
                std::iter::once((y % 5) as u8)
                    .chain((0..row).map(move |x| (x * 41 + y * 13 + x * y) as u8))
            })
            .collect();
        let bytes = png(9, 6, depth, format, 0, &rows);
        assert_eq!(checked(&bytes), decode_png(&bytes));
        assert!(checked(&bytes).is_ok());

        // Damage the filter bytes and the compressed stream behind valid CRCs.
        for y in 0..6 {
            let mut rows = rows.clone();
            rows[y * (row + 1)] = 5;
            let bytes = png(9, 6, depth, format, 0, &rows);
            assert!(decode_png(&bytes).is_err());
            assert_eq!(checked(&bytes), decode_png(&bytes));
        }
        for size in [0, 1, rows.len() - 1, rows.len() + 1] {
            let mut rows = rows.clone();
            rows.resize(size, 0);
            let bytes = png(9, 6, depth, format, 0, &rows);
            assert!(decode_png(&bytes).is_err());
            assert_eq!(checked(&bytes), decode_png(&bytes));
        }
        let data = bytes.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        let end = bytes.len() - 16;
        for position in data..end {
            for flip in [1, 0x10, 0xff] {
                let mut bytes = bytes.clone();
                bytes[position] ^= flip;
                let crc = chunk_crc(b"IDAT", &bytes[data..end]);
                bytes[end..end + 4].copy_from_slice(&crc.to_be_bytes());
                assert_eq!(checked(&bytes), decode_png(&bytes), "{format} {position}");
            }
        }
    }
    // A palette entry past the end is only visible in decoded samples.
    for bytes in [
        png(1, 1, 8, 3, 0, &[0, 2]),
        png(3, 1, 2, 3, 0, &[0, 0b0001_1000]),
    ] {
        assert!(decode_png(&bytes).is_err());
        assert_eq!(checked(&bytes), decode_png(&bytes));
    }
}

#[test]
fn separated_alpha_keeps_filter_residuals_and_streams_drop_trailing_bytes() {
    for (format, depth, channels) in [(4, 8, 2), (4, 16, 2), (6, 8, 4), (6, 16, 4)] {
        let size = usize::from(depth) / 8;
        let width = 11;
        let row = width * channels * size;
        let rows: Vec<u8> = (0..10_usize)
            .flat_map(|y| {
                std::iter::once((y % 5) as u8)
                    .chain((0..row).map(move |x| (x * 59 + y * 101 + x * y) as u8))
            })
            .collect();
        let mut stream = encode_zlib(&rows);
        let length = stream.len();
        stream.extend_from_slice(b"unused");
        let mut bytes = png(width as u32, 10, depth, format, 0, &rows);
        bytes.truncate(33);
        // Split streams and streams in one chunk have different storage.
        for parts in [1, 3] {
            let mut bytes = bytes.clone();
            for part in stream.chunks(stream.len().div_ceil(parts)) {
                chunk(&mut bytes, b"IDAT", part);
            }
            chunk(&mut bytes, b"IEND", &[]);
            let CheckedPng::Encoded(image) =
                CheckedPng::read(&std::rc::Rc::from(bytes.as_slice())).unwrap()
            else {
                panic!("noninterlaced images retain their stream")
            };
            assert_eq!(&*image.zlib_bytes(), &stream[..length]);

            let expected = decode_png(&bytes).unwrap();
            let split = image.split_scanlines().unwrap();
            let single = |rows: &[u8], format| {
                let bytes = png(width as u32, 10, depth, format, 0, rows);
                decode_png(&bytes).unwrap().samples
            };
            let color = if format == 4 { 0 } else { 2 };
            assert_eq!(single(&split.color, color), expected.samples);
            let PngTransparency::Alpha { samples, .. } = &expected.transparency else {
                panic!("missing alpha")
            };
            assert_eq!(&single(&split.alpha, 0), samples);
            assert_eq!(
                image.sample_bytes(),
                [expected.samples.len(), samples.len()]
            );
        }
    }
}
