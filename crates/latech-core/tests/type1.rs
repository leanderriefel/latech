//! Portable Type 1 font-program regressions. These do not test a charstring
//! interpreter or rasterizer. Fixture provenance and primary references live
//! in conformance/fixtures/type1/README.md.

use latech_core::{Type1Encoding, Type1Font};

const CMR10: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");

// These independent golden offsets are the three original PFB payloads, whose
// lengths were checked with the upstream t1utils converter, not this parser.
fn clear() -> &'static [u8] {
    &CMR10[6..4293]
}

fn cipher() -> &'static [u8] {
    &CMR10[4299..35199]
}

fn trailer() -> &'static [u8] {
    &CMR10[35205..35750]
}

fn segment(output: &mut Vec<u8>, kind: u8, bytes: &[u8]) {
    output.extend_from_slice(&[0x80, kind]);
    output.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
    output.extend_from_slice(bytes);
}

fn container(clear: &[u8], encrypted: &[u8], trailer: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    segment(&mut result, 1, clear);
    segment(&mut result, 2, encrypted);
    segment(&mut result, 1, trailer);
    result.extend_from_slice(&[0x80, 3]);
    result
}

fn replace_once(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = bytes
        .windows(from.len())
        .position(|part| part == from)
        .unwrap();
    let mut changed = bytes[..at].to_vec();
    changed.extend_from_slice(to);
    changed.extend_from_slice(&bytes[at + from.len()..]);
    changed
}

fn rejected(bytes: &[u8], reason: &str) {
    let error = Type1Font::parse_pfb(bytes).expect_err("malformed or unsupported font must fail");
    assert!(error.contains(reason), "expected {reason:?}, got {error:?}");
}

#[test]
fn unchanged_canonical_font_matches_independent_metadata_and_payload_goldens() {
    let font = Type1Font::parse_pfb(CMR10).unwrap();
    assert_eq!(CMR10.len(), 35_752);
    assert_eq!(font.postscript_name(), "CMR10");
    assert_eq!(font.font_bbox(), [-40.0, -250.0, 1009.0, 750.0]);
    assert_eq!(font.font_matrix(), [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]);
    assert_eq!(font.paint_type(), 0);
    assert_eq!(font.italic_angle(), Some(0.0));
    assert_eq!(font.is_fixed_pitch(), Some(false));
    assert_eq!(
        (font.clear_len(), font.encrypted_len(), font.trailer_len()),
        (4287, 30900, 545)
    );
    assert_eq!(
        font.program_bytes(),
        [clear(), cipher(), trailer()].concat()
    );
    assert_eq!(
        &font.program_bytes()[font.clear_len()..font.clear_len() + font.encrypted_len()],
        cipher(),
        "PDF embedding must preserve every original encrypted byte",
    );
    let encoding = font.encoding();
    for (code, name) in [
        (0, "Gamma"),
        (11, "ff"),
        (32, "suppress"),
        (65, "A"),
        (97, "a"),
        (160, "space"),
        (196, "dieresis"),
        (159, ".notdef"),
    ] {
        assert_eq!(encoding.custom_glyph_name(code), Some(name));
    }
}

#[test]
fn segment_boundaries_do_not_change_the_program_or_encoding() {
    let mut resegmented = Vec::new();
    // Deliberately split inside tokens, literal strings and arbitrary ciphertext.
    for chunk in clear().chunks(13) {
        segment(&mut resegmented, 1, chunk);
    }
    for chunk in cipher().chunks(127) {
        segment(&mut resegmented, 2, chunk);
    }
    for chunk in trailer().chunks(7) {
        segment(&mut resegmented, 1, chunk);
    }
    resegmented.extend_from_slice(&[0x80, 3]);
    let original = Type1Font::parse_pfb(CMR10).unwrap();
    let font = Type1Font::parse_pfb(&resegmented).unwrap();
    assert_eq!(font.program_bytes(), original.program_bytes());
    assert_eq!(font.encoding(), original.encoding());
    assert_eq!(font.postscript_name(), original.postscript_name());
    assert_eq!(font.font_matrix(), original.font_matrix());
}

#[test]
fn metadata_names_inside_data_or_nested_dictionaries_do_not_leak() {
    let decoys = br#"% /FontName /CommentDecoy def
(/FontName /StringDecoy def (nested) \) tail) pop
<2f466f6e744e616d65202f4865784465636f7920646566> pop
<~/FontName/Fake~> pop
{/FontName /ProcedureDecoy def} pop
[/FontName /ArrayDecoy /def] pop
<< /FontName /DictionaryDecoy >> pop
"#;
    let mut insertion = decoys.to_vec();
    insertion.extend_from_slice(b"11 dict begin");
    let changed = replace_once(clear(), b"11 dict begin", &insertion);
    let changed = replace_once(
        &changed,
        b"/FullName (CMR10)",
        b"/FontName /NestedDecoy def\n/FullName (CMR10)",
    );
    let font = Type1Font::parse_pfb(&container(&changed, cipher(), trailer())).unwrap();
    assert_eq!(font.postscript_name(), "CMR10");
    // With no actual declaration, decoys must not invent a usable font name.
    let no_name = replace_once(
        &changed,
        b"/FontName /CMR10 def",
        b"(/FontName /CMR10 def) pop",
    );
    rejected(
        &container(&no_name, cipher(), trailer()),
        "missing Type 1 /FontName",
    );
    let immediate_name = replace_once(clear(), b"/FontName /CMR10 def", b"//FontName /CMR10 def");
    rejected(
        &container(&immediate_name, cipher(), trailer()),
        "missing Type 1 /FontName",
    );
}

#[test]
fn encoding_and_computed_metadata_keep_their_actual_semantic_status() {
    let prefix = clear()
        .windows(b"/Encoding 256 array".len())
        .position(|part| part == b"/Encoding 256 array")
        .unwrap();
    let suffix = clear()
        .windows(b"currentdict end".len())
        .position(|part| part == b"currentdict end")
        .unwrap();
    for (declaration, expected_standard) in [
        (
            b"/Encoding StandardEncoding readonly def\n".as_slice(),
            true,
        ),
        (b"/Encoding SomeExternalEncoding def\n".as_slice(), false),
    ] {
        let mut changed = clear()[..prefix].to_vec();
        changed.extend_from_slice(declaration);
        changed.extend_from_slice(&clear()[suffix..]);
        let font = Type1Font::parse_pfb(&container(&changed, cipher(), trailer())).unwrap();
        if expected_standard {
            assert_eq!(font.encoding(), &Type1Encoding::Standard);
        } else {
            assert!(
                matches!(font.encoding(), Type1Encoding::Unknown(reason) if !reason.is_empty())
            );
        }
        assert_eq!(font.encoding().custom_glyph_name(65), None);
    }
    let computed = replace_once(
        clear(),
        b"/FontName /CMR10 def",
        b"/FontName (CMR10) cvn def",
    );
    rejected(
        &container(&computed, cipher(), trailer()),
        "literal PostScript name",
    );
    let invalid_index = replace_once(clear(), b"dup 0 /Gamma put", b"dup 256 /Gamma put");
    rejected(
        &container(&invalid_index, cipher(), trailer()),
        "Encoding index outside",
    );
}

#[test]
fn encoding_overrides_keep_the_last_name_for_equivalent_numeric_codes() {
    let changed = replace_once(
        clear(),
        b"dup 0 /Gamma put",
        b"dup 0 /First put dup 16#0 /Second put dup 0.0 /Gamma put",
    );
    let font = Type1Font::parse_pfb(&container(&changed, cipher(), trailer())).unwrap();
    assert_eq!(font.encoding().glyph_name(0), Some("Gamma"));
    assert_eq!(font.encoding().glyph_name(159), Some(".notdef"));
    assert_eq!(font.decode_program().unwrap().encoding(), font.encoding());
}

#[test]
fn encrypted_prefix_and_private_program_are_checked_separately() {
    rejected(
        &container(clear(), &cipher()[..3], trailer()),
        "requires clear text, encrypted data and an ASCII trailer",
    );
    let font = Type1Font::parse_pfb(&container(clear(), &cipher()[..4], trailer())).unwrap();
    assert_eq!(
        font.decode_program().unwrap_err(),
        "missing Type 1 encrypted closefile"
    );
}

#[test]
fn malformed_container_boundaries_are_errors_not_partial_fonts() {
    for cut in [
        0, 1, 2, 3, 4, 5, 6, 4292, 4293, 4294, 4295, 4296, 4297, 4298, 4299, 35198, 35199, 35200,
        35201, 35202, 35203, 35204, 35205, 35749, 35750, 35751,
    ] {
        assert!(
            Type1Font::parse_pfb(&CMR10[..cut]).is_err(),
            "truncation at {cut}"
        );
    }
    let mut trailing = CMR10.to_vec();
    trailing.push(0);
    rejected(&trailing, "follow the Type 1 PFB EOF");
    rejected(
        &[0x80, 1, 0xff, 0xff, 0xff, 0xff],
        "truncated Type 1 PFB segment payload",
    );
    let mut reordered = CMR10[..CMR10.len() - 2].to_vec();
    segment(&mut reordered, 2, cipher());
    reordered.extend_from_slice(&[0x80, 3]);
    rejected(&reordered, "phase order");
    rejected(
        &container(clear(), b"123", trailer()),
        "requires clear text, encrypted data",
    );
    let shorter_padding = container(clear(), cipher(), b"000\ncleartomark\n");
    let font = Type1Font::parse_pfb(&shorter_padding).unwrap();
    assert_eq!(font.trailer_len(), 16);
    let missing_cleartomark = replace_once(trailer(), b"cleartomark", b"(cleartomark) pop");
    rejected(
        &container(clear(), cipher(), &missing_cleartomark),
        "missing cleartomark",
    );
}

#[test]
fn untrusted_program_resource_guards_fail_with_explicit_diagnostics() {
    let mut long_token = b"%!\n".to_vec();
    long_token.resize(3 + 65_536, b'x');
    long_token.extend_from_slice(b"\n");
    long_token.extend_from_slice(clear());
    rejected(
        &container(&long_token, cipher(), trailer()),
        "token exceeds 65535",
    );
    let mut nested = b"%!\n".to_vec();
    nested.extend_from_slice(&[b'{'; 65]);
    nested.extend_from_slice(&[b'}'; 65]);
    nested.extend_from_slice(clear());
    rejected(
        &container(&nested, cipher(), trailer()),
        "nesting exceeds 64",
    );
    let mut segments = Vec::new();
    for _ in 0..65_537 {
        segment(&mut segments, 1, b"");
    }
    segments.extend_from_slice(CMR10);
    rejected(&segments, "segment budget");
    let oversized_clear = vec![b' '; 4 * 1024 * 1024 + 1];
    rejected(
        &container(&oversized_clear, cipher(), trailer()),
        "4 MiB budget",
    );
    // The input guard runs before allocation or interpreting any font program.
    let oversized_input = vec![0; 64 * 1024 * 1024 + 1];
    rejected(&oversized_input, "64 MiB input budget");
}
