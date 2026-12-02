use super::{JpegError, centimeters_to_dpi};

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn short(self, bytes: [u8; 2]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes(bytes),
            Self::Big => u16::from_be_bytes(bytes),
        }
    }

    fn long(self, bytes: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(bytes),
            Self::Big => u32::from_be_bytes(bytes),
        }
    }
}

pub(super) fn density(tiff: &[u8]) -> Result<[i64; 2], JpegError> {
    let endian = match tiff.get(..4) {
        Some(b"II\x2a\0") => Endian::Little,
        Some(b"MM\0\x2a") => Endian::Big,
        _ => return Err(JpegError::Invalid("Exif TIFF header")),
    };
    let offset = tiff
        .get(4..8)
        .and_then(|bytes| bytes.try_into().ok())
        .map(|bytes| endian.long(bytes) as usize)
        .filter(|&offset| offset >= 8)
        .ok_or(JpegError::Invalid("Exif IFD0 offset"))?;
    let (count, ifd) = tiff
        .get(offset..)
        .and_then(|bytes| bytes.split_first_chunk::<2>())
        .ok_or(JpegError::Invalid("truncated Exif IFD0"))?;
    let entry_bytes = usize::from(endian.short(*count)) * 12;
    if ifd.len() < entry_bytes + 4 {
        return Err(JpegError::Invalid("truncated Exif IFD0 entries"));
    }

    let mut axes = [None; 2];
    let mut centimeters = None;
    for &[t1, t2, f1, f2, c1, c2, c3, c4, v1, v2, v3, v4] in ifd[..entry_bytes].as_chunks::<12>().0
    {
        let tag = endian.short([t1, t2]);
        let value_type = endian.short([f1, f2]);
        let count = endian.long([c1, c2, c3, c4]);
        match tag {
            282 | 283 => {
                let axis = &mut axes[usize::from(tag - 282)];
                if axis.is_some() || value_type != 5 || count != 1 {
                    return Err(JpegError::Invalid("Exif XResolution or YResolution tag"));
                }
                let offset = endian.long([v1, v2, v3, v4]) as usize;
                let Some(&[n1, n2, n3, n4, d1, d2, d3, d4]) = tiff
                    .get(offset..)
                    .and_then(|bytes| bytes.first_chunk::<8>())
                    .filter(|_| offset >= 8)
                else {
                    return Err(JpegError::Invalid("Exif resolution rational offset"));
                };
                let numerator = endian.long([n1, n2, n3, n4]);
                let denominator = endian.long([d1, d2, d3, d4]);
                *axis = Some(
                    numerator
                        .checked_div(denominator)
                        .ok_or(JpegError::Invalid("Exif resolution has a zero denominator"))?,
                );
            }
            296 => {
                if centimeters.is_some() || value_type != 3 || count != 1 {
                    return Err(JpegError::Invalid("Exif ResolutionUnit tag"));
                }
                centimeters = Some(match endian.short([v1, v2]) {
                    1 | 2 => false,
                    3 => true,
                    _ => return Err(JpegError::Unsupported("Exif resolution unit")),
                });
            }
            _ => {}
        }
    }
    Ok(axes.map(|axis| {
        let density = i64::from(axis.unwrap_or(72));
        if centimeters == Some(true) {
            centimeters_to_dpi(density)
        } else {
            density
        }
    }))
}
