use super::{CHECKSUM_OFFSET, HEADER_BYTES, MAX_NATIVE_FORMAT_BYTES, checksum};
use crate::{
    Origin, Span, TexEngine, TexFormat,
    tex::{BodyItem, Key, Meaning},
};
use std::rc::Rc;

fn capture() -> TexFormat {
    let mut engine = TexEngine::new_initialization(
        r"\catcode123=1 \catcode125=2 \catcode35=6
\def\first#1{#1#1}\def\second#1{#1}\def\save{\toks0={\first{A}}}\save\dump",
    );
    engine.enable_format_capture().unwrap();
    engine.run_format_initialization().unwrap();
    engine.capture_format().unwrap()
}

fn error(bytes: &[u8]) -> String {
    TexFormat::from_bytes(bytes)
        .err()
        .expect("invalid snapshot")
}

#[test]
fn version_six_hashes_match_saved_vectors_across_block_boundaries() {
    let payload: Vec<_> = (0..=255).collect();
    for (len, hash) in [
        (3, 0x144316e6bdf3a6ea007c3ecd48adc181),
        (4, 0x810797b6d9d4dea38affee85232f1d41),
        (131, 0x2691580da7c3fa6432144885315eb8fe),
        (132, 0x7723fe2fd5708062086b29108c637d14),
        (133, 0x88e261793fc06dda765e71d39e0a3ef5),
    ] {
        assert_eq!(
            u128::from_be_bytes(checksum(&[0x5a; 60], &payload[..len])),
            hash
        );
    }
}

#[test]
fn envelope_checks_precede_payload_decoding() {
    let mut bytes = capture().to_bytes().unwrap();
    assert_eq!(
        TexFormat::from_bytes(&bytes).unwrap().to_bytes().unwrap(),
        bytes
    );
    for (start, end) in [
        (0, 8),
        (8, 12),
        (12, 16),
        (16, 20),
        (20, 52),
        (52, 60),
        (60, 76),
    ] {
        for len in start..end {
            assert_eq!(
                error(&bytes[..len]),
                format!("native format at byte {start}: truncated data")
            );
        }
    }
    bytes[CHECKSUM_OFFSET] ^= 1;
    assert!(error(&bytes).ends_with("native format checksum mismatch"));
    bytes[CHECKSUM_OFFSET] ^= 1;
    bytes[HEADER_BYTES] = 255;
    bytes[12] = 255;
    assert_eq!(
        error(&bytes),
        format!(
            "native format at byte {}: native format checksum mismatch",
            bytes.len()
        )
    );
    let hash = checksum(&bytes[..CHECKSUM_OFFSET], &bytes[HEADER_BYTES..]);
    bytes[CHECKSUM_OFFSET..HEADER_BYTES].copy_from_slice(&hash);
    assert!(error(&bytes).ends_with("unsupported native format capture profile 255"));
    bytes[52..60].copy_from_slice(&(MAX_NATIVE_FORMAT_BYTES as u64 + 1).to_le_bytes());
    assert_eq!(
        error(&bytes),
        "native format at byte 76: native format payload length mismatch"
    );
    bytes[20] = b'Z';
    assert_eq!(
        error(&bytes),
        "native format at byte 52: invalid native format producer stamp"
    );
}

#[test]
fn damaged_origins_fail_even_with_valid_checksums() {
    let mut format = capture();
    let end = format.source_map.sources[0].span.end;
    let past = format.source_map.expansions.len() as u32;
    format.dump_origin = Origin {
        span: Span { start: end, end },
        expansion: None,
    };
    let valid = format.to_bytes().unwrap();
    assert_eq!(
        TexFormat::from_bytes(&valid).unwrap().dump_origin(),
        format.dump_origin
    );
    for (start, end, expansion) in [
        (end, end + 1, None),
        (end, end - 1, None),
        (0, 0, Some(past)),
    ] {
        format.dump_origin = Origin {
            span: Span { start, end },
            expansion,
        };
        assert!(error(&format.to_bytes().unwrap()).ends_with("invalid source origin"));
    }
}

#[test]
fn an_origin_cannot_straddle_two_source_snapshots() {
    let mut format = capture();
    let end = format.source_map.sources[0].span.end;
    let second = Span {
        start: end + 1,
        end: end + 2,
    };
    format.source_map.sources.push(crate::SourceFile {
        path: "other.tex".into(),
        text: "x".into(),
        span: second,
        included_from: Some(format.dump_origin),
    });
    format.input_bytes += 1;
    format.dump_origin.span = second;
    let bytes = format.to_bytes().unwrap();
    assert_eq!(
        TexFormat::from_bytes(&bytes).unwrap().to_bytes().unwrap(),
        bytes
    );
    format.dump_origin.span.start = end;
    assert!(error(&format.to_bytes().unwrap()).ends_with("invalid source origin"));
}

#[test]
fn shared_macro_bodies_must_fit_each_parameter_list() {
    let mut format = capture();
    let first = Key::Control(format.name_ids["first"]);
    let second = Key::Control(format.name_ids["second"]);
    let Some(Meaning::Macro(mut duplicate)) = format.bindings.remove(&second) else {
        panic!()
    };
    let Meaning::Macro(original) = &format.bindings[&first] else {
        panic!()
    };
    let definition = Rc::get_mut(&mut duplicate).unwrap();
    definition.body = Rc::clone(&original.body);
    definition.params = 0;
    definition.delimiters.clear();
    format.bindings.insert(second, Meaning::Macro(duplicate));
    assert!(
        error(&format.to_bytes().unwrap()).ends_with("inconsistent macro body parameter usage")
    );
    let Some(Meaning::Macro(mut invalid)) = format.bindings.remove(&first) else {
        panic!()
    };
    Rc::get_mut(&mut invalid).unwrap().body = Rc::from([BodyItem::Parameter(9)]);
    format.bindings.insert(first, Meaning::Macro(invalid));
    assert!(error(&format.to_bytes().unwrap()).ends_with("invalid macro body parameter"));
}

#[test]
fn truncated_origin_reports_the_first_incomplete_field() {
    let mut format = capture();
    format.dump_origin.span = Span { start: 5, end: 17 };
    let mut bytes = format.to_bytes().unwrap();
    let marker = [5u64.to_le_bytes(), 17u64.to_le_bytes()].concat();
    let offset = bytes
        .windows(marker.len())
        .rposition(|window| window == marker)
        .unwrap();
    for length in (0..20).rev() {
        bytes.truncate(offset + length);
        format.metadata.write(&mut bytes);
        let field = offset - HEADER_BYTES + (length / 8) * 8;
        assert_eq!(
            error(&bytes),
            format!("native format at byte {field}: truncated data")
        );
    }
}

#[test]
fn encoded_and_decoded_limits_are_independent() {
    let format = capture();
    let bytes = format.to_bytes().unwrap();
    assert_eq!(format.to_bytes_with_limit(bytes.len()).unwrap(), bytes);
    assert!(format.to_bytes_with_limit(bytes.len() - 1).is_err());
    let reason = TexFormat::from_bytes_with_allocation_limit(&bytes, 0)
        .err()
        .unwrap();
    assert!(reason.ends_with("decoded allocation budget exceeds 0 bytes"));
}
