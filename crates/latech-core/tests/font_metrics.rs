use latech_core::{
    BUNDLED_FONT, Font, Tfm, TfmGlyphTag, TfmLigKernOperation, glyph_name_to_unicode_strict,
    glyph_name_to_unicode_zapf_strict,
};

fn metrics() -> Vec<u8> {
    let mut bytes: Vec<_> = [28_u16, 2, 65, 67, 2, 2, 2, 2, 6, 1, 0, 2]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    let words = [
        0x12345678_u32,
        10 << 20,
        0x01110501,
        0x01110503,
        0x00110400,
        0,
        0x007abcde,
        0,
        0x00080001,
        0,
        0xfffedcba,
        0,
        0xffffffff,
        0xff430002,
        0x81000002,
        0x01410042,
        0x80420041,
        0x80438000,
        0xff000002,
        0xff000000,
        0x81234567,
        0x00ffffff,
    ];
    bytes.extend(words.into_iter().flat_map(u32::to_be_bytes));
    bytes
}

#[test]
fn rejects_truncation_and_invalid_tables_but_ignores_trailing_data() {
    let mut bytes = metrics();
    for end in 0..bytes.len() {
        let expected = if end < 24 {
            "truncated TFM size directory"
        } else {
            "TFM file is shorter than its declared word count"
        };
        assert_eq!(Tfm::parse(&bytes[..end]).unwrap_err(), expected);
    }
    bytes.extend([1, 2, 3]);
    assert_eq!(Tfm::parse(&bytes).unwrap().checksum(), 0x12345678);
    for (offset, value, error) in [
        (0, 128, "TFM size directory contains a value above 32767"),
        (32, 2, "TFM character 65 references an absent metric entry"),
        (48, 1, "TFM width value exceeds 16 design-size units"),
        (
            83,
            6,
            "TFM ligature instruction 1 restarts outside its table",
        ),
        (84, 3, "TFM ligature instruction 2 skips outside its table"),
        (
            95,
            1,
            "TFM ligature instruction 4 references an absent kern",
        ),
        (
            108,
            254,
            "TFM font parameter value exceeds 16 design-size units",
        ),
    ] {
        let mut malformed = bytes.clone();
        malformed[offset] = value;
        assert_eq!(Tfm::parse(&malformed).unwrap_err(), error);
    }
}

#[test]
fn pairs_follow_initial_restarts_and_skips_but_distinguish_missing_boundary_glyphs() {
    let mut bytes = metrics();
    let tfm = Tfm::parse(&bytes).unwrap();
    let scaled = tfm.scaled(655360).unwrap();
    assert_eq!(
        tfm.glyph(b'A').unwrap().tag,
        TfmGlyphTag::LigKern { start: 1 }
    );
    assert_eq!(tfm.lig_kern_start(b'A'), Some(2));
    assert_eq!(tfm.boundary_char(), Some(b'C'));
    assert!(scaled.glyph(b'C').is_none());
    let pair = |left, right| scaled.pair_instruction(left, right).map(|s| s.operation());
    assert_eq!(
        pair(Some(b'A'), Some(b'A')),
        Some(TfmLigKernOperation::Ligature {
            code: b'B',
            keep_left: false,
            keep_right: false,
            pass_over: 0,
        })
    );
    assert_eq!(pair(Some(b'A'), Some(b'B')), None);
    assert_eq!(pair(Some(b'A'), Some(b'C')), None);
    assert_eq!(
        pair(None, None),
        Some(TfmLigKernOperation::Kern { index: 0 })
    );
    bytes[92..96].copy_from_slice(&[129, b'C', 0, 2]);
    let changed = Tfm::parse(&bytes).unwrap().scaled(655360).unwrap();
    assert_eq!(changed.pair_instruction(Some(b'A'), None), None);
}

fn tex_scale(value: i32, mut size: i64) -> i64 {
    let mut alpha = 16;
    while size >= 1 << 23 {
        size /= 2;
        alpha *= 2;
    }
    let [a, b, c, d] = value.to_be_bytes().map(i64::from);
    let scaled = ((d * size / 256 + c * size) / 256 + b * size) / (256 / alpha);
    if a == 255 {
        scaled - alpha * size
    } else {
        scaled
    }
}

#[test]
fn scaling_matches_tex_byte_divisions_at_each_size_transition() {
    let tfm = Tfm::parse(&metrics()).unwrap();
    assert!(tfm.scaled(0).is_err());
    assert!(tfm.scaled(1 << 27).is_err());
    let sizes = (23..27).flat_map(|bit| [(1 << bit) - 1, 1 << bit, (1 << bit) + 1]);
    for size in sizes.chain([1, 655360, (1 << 27) - 1]) {
        let scaled = tfm.scaled(size).unwrap();
        let glyph = scaled.glyph(b'A').unwrap();
        assert_eq!(glyph.width_sp, tex_scale(0x7abcde, size));
        assert_eq!(glyph.height_sp, tex_scale(0x80001, size));
        assert_eq!(glyph.depth_sp, tex_scale(-0x12346, size));
        assert_eq!(glyph.italic_sp, tex_scale(-1, size));
        assert_eq!(scaled.kern_sp(0), Some(tex_scale(-0x1000000, size)));
        assert_eq!(scaled.fontdimen(1), Some(-0x7edcbaa));
        assert_eq!(scaled.fontdimen(2), Some(tex_scale(0xffffff, size)));
        assert_eq!(scaled.fontdimen(7), Some(0));
        assert_eq!(scaled.fontdimen(8), None);
    }
}

#[test]
fn every_adobe_name_maps_in_its_font_context() {
    let agl = include_str!("../../../assets/fonts/adobe-glyph-list/glyphlist.txt");
    let zapf = include_str!("../../../assets/fonts/adobe-glyph-list/zapfdingbats.txt");
    for (list, map) in [
        (
            agl,
            glyph_name_to_unicode_strict as fn(&str) -> Option<String>,
        ),
        (zapf, glyph_name_to_unicode_zapf_strict),
    ] {
        for line in list
            .lines()
            .filter(|s| !s.starts_with('#') && !s.is_empty())
        {
            let (name, codes) = line.split_once(';').unwrap();
            let text: String = codes
                .split_whitespace()
                .map(|code| char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap())
                .collect();
            assert_eq!(map(name), Some(text), "{name}");
        }
    }
    assert_eq!(
        glyph_name_to_unicode_strict("A_B.alt").as_deref(),
        Some("AB")
    );
    assert_eq!(glyph_name_to_unicode_strict("A_"), None);
    assert_eq!(glyph_name_to_unicode_strict("é"), None);
}

#[test]
fn short_horizontal_metrics_repeat_the_last_advance() {
    let mut bytes = BUNDLED_FONT.to_vec();
    let table = |tag: &[u8]| {
        let record = bytes[12..]
            .chunks_exact(16)
            .find(|r| &r[..4] == tag)
            .unwrap();
        u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize
    };
    let hhea = table(b"hhea");
    let hmtx = table(b"hmtx");
    bytes[hhea + 34..hhea + 36].copy_from_slice(&2_u16.to_be_bytes());
    bytes[hmtx..hmtx + 2].copy_from_slice(&555_u16.to_be_bytes());
    bytes[hmtx + 4..hmtx + 6].copy_from_slice(&777_u16.to_be_bytes());
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.glyph_by_id(0).unwrap().advance, 555);
    assert_eq!(font.glyph_by_id(1).unwrap().advance, 777);
    assert_eq!(font.glyph('A').unwrap().advance, 777);
}
