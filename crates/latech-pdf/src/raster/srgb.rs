use super::ColorModel;

const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

// ICC's sRGB colorimetry and D65-to-D50 adaptation:
// https://registry.color.org/rgb-registry/files/sRGB.pdf
const D65_TO_D50: [f64; 9] = [
    1.047844354,
    0.022898981,
    -0.050206648,
    0.029549008,
    0.990508029,
    -0.017074711,
    -0.009250984,
    0.015072338,
    0.751717835,
];
const RED_XYZ: [f64; 3] = [0.436030343, 0.222438466, 0.013897440];
const GREEN_XYZ: [f64; 3] = [0.385101860, 0.716942746, 0.097076381];
const BLUE_XYZ: [f64; 3] = [0.143067807, 0.060618777, 0.713926258];

pub(super) fn profile(model: ColorModel) -> Vec<u8> {
    let (signature, name) = match model {
        ColorModel::Gray => (b"GRAY", "Latech sRGB neutral gray"),
        ColorModel::Rgb => (b"RGB ", "Latech sRGB"),
    };

    let mut tags = vec![
        (b"desc", localized_text(name)),
        (b"cprt", localized_text("Latech")),
        (b"wtpt", fixed_tag(b"XYZ ", &D50)),
        (b"chad", fixed_tag(b"sf32", &D65_TO_D50)),
    ];
    // ICC.1:2004-10 parametric curve type 3 encodes the piecewise sRGB
    // transfer function. The monochrome profile uses the same neutral axis.
    let mut trc = b"para\0\0\0\0\0\x03\0\0".to_vec();
    append_fixed(
        &mut trc,
        &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045],
    );
    match model {
        ColorModel::Gray => tags.push((b"kTRC", trc)),
        ColorModel::Rgb => tags.extend([
            (b"rXYZ", fixed_tag(b"XYZ ", &RED_XYZ)),
            (b"gXYZ", fixed_tag(b"XYZ ", &GREEN_XYZ)),
            (b"bXYZ", fixed_tag(b"XYZ ", &BLUE_XYZ)),
            (b"rTRC", trc.clone()),
            (b"gTRC", trc.clone()),
            (b"bTRC", trc),
        ]),
    }

    let mut bytes = vec![0; 132 + 12 * tags.len()];
    bytes[8..16].copy_from_slice(b"\x04\x20\0\0mntr");
    bytes[16..20].copy_from_slice(signature);
    bytes[20..24].copy_from_slice(b"XYZ ");
    bytes[24..36].copy_from_slice(&[0x07, 0xD0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    bytes[36..40].copy_from_slice(b"acsp");
    let mut illuminant = Vec::with_capacity(12);
    append_fixed(&mut illuminant, &D50);
    bytes[68..80].copy_from_slice(&illuminant);
    bytes[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());

    for (index, (signature, tag)) in tags.into_iter().enumerate() {
        let start = 132 + 12 * index;
        let offset = bytes.len() as u32;
        bytes[start..start + 4].copy_from_slice(signature);
        bytes[start + 4..start + 8].copy_from_slice(&offset.to_be_bytes());
        bytes[start + 8..start + 12].copy_from_slice(&(tag.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&tag);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    let size = bytes.len() as u32;
    bytes[..4].copy_from_slice(&size.to_be_bytes());
    bytes
}

fn fixed_tag(signature: &[u8; 4], values: &[f64]) -> Vec<u8> {
    let mut tag = Vec::with_capacity(8 + 4 * values.len());
    tag.extend_from_slice(signature);
    tag.extend_from_slice(&[0; 4]);
    append_fixed(&mut tag, values);
    tag
}

fn append_fixed(bytes: &mut Vec<u8>, values: &[f64]) {
    for value in values {
        bytes.extend_from_slice(&((value * 65_536.0).round() as i32).to_be_bytes());
    }
}

fn localized_text(text: &str) -> Vec<u8> {
    let mut tag = b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0CenUS".to_vec();
    let length = text.encode_utf16().count() as u32 * 2;
    tag.extend_from_slice(&length.to_be_bytes());
    tag.extend_from_slice(&28u32.to_be_bytes());
    for unit in text.encode_utf16() {
        tag.extend_from_slice(&unit.to_be_bytes());
    }
    tag
}
