use super::*;

fn segment(bytes: &mut Vec<u8>, marker: u8, data: &[u8]) {
    bytes.extend([0xff, marker]);
    bytes.extend(u16::try_from(data.len() + 2).unwrap().to_be_bytes());
    bytes.extend(data);
}

fn progressive_gray(width: u16) -> Vec<u8> {
    let mut bytes = SIGNATURE.to_vec();
    let mut quantization = [1; 65];
    quantization[0] = 0;
    segment(&mut bytes, 0xdb, &quantization);
    let [hi, lo] = width.to_be_bytes();
    segment(&mut bytes, 0xc2, &[8, 0, 1, hi, lo, 1, 1, 0x11, 0]);
    for class in [0, 0x10] {
        let mut table = [0; 18];
        table[0] = class;
        table[1] = 1;
        segment(&mut bytes, 0xc4, &table);
    }
    for (first, last) in [(0, 0), (1, 63)] {
        segment(&mut bytes, 0xda, &[1, 1, 0, first, last, 0]);
        bytes.push(0x7f);
    }
    bytes.extend([0xff, 0xd9]);
    bytes
}

#[test]
fn progressive_inspection_preserves_both_scans() {
    let bytes = progressive_gray(1);
    let image = inspect(Rc::from(bytes.as_slice())).unwrap();
    assert_eq!(image.bytes(), bytes);
    assert_eq!(image.dimensions(), [1, 1]);
    assert_eq!(image.color(), JpegColor::Gray);
    assert_eq!(image.density, None);
    assert!(matches!(
        inspect(progressive_gray(16_385).into()),
        Err(JpegError::Limit(_))
    ));
}

#[test]
fn scan_boundaries_preserve_stuffing_restarts_and_errors() {
    let mut bytes = progressive_gray(1);
    bytes.truncate(bytes.len() - 3);
    for (tail, reason) in [
        (&[][..], "unterminated scan"),
        (&[0x42, 0xff, 0], "unterminated scan"),
        (&[0x42, 0xff], "truncated marker"),
        (&[0xff, 0xd9], "scan contains no entropy bytes"),
        (&[0xff, 0xff, 0], "invalid stuffed scan byte"),
        (&[0x42, 0xff, 0xd0], "unexpected restart marker"),
    ] {
        let error = inspect([bytes.as_slice(), tail].concat().into()).unwrap_err();
        assert_eq!(error.to_string(), format!("invalid JPEG ({reason})"));
    }
    let mut with_restarts = SIGNATURE.to_vec();
    segment(&mut with_restarts, 0xdd, &[0, 1]);
    with_restarts.extend_from_slice(&bytes[2..]);
    with_restarts.extend([0xff, 0, 0xff, 0xd0, 0x7f, 0xff, 0xff, 0xd9]);
    assert!(inspect(with_restarts.into()).is_ok());
}
