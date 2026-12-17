//! Real-font geometry goldens were independently obtained using unhinted,
//! unscaled FreeType outline decomposition and LCDF t1rawafm. Synthetic fragments
//! below are original data exercising Adobe Type 1 chapters 6--8 semantics.

use latech_core::{RasterOptions, Type1Font, Type1PathCommand as Path, Type1Program};

const CMR10: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");

fn number(out: &mut Vec<u8>, n: i32) {
    match n {
        -107..=107 => out.push((n + 139) as u8),
        108..=1131 => {
            out.push(((n - 108) / 256 + 247) as u8);
            out.push(((n - 108) % 256) as u8);
        }
        -1131..=-108 => {
            let n = -n;
            out.push(((n - 108) / 256 + 251) as u8);
            out.push(((n - 108) % 256) as u8);
        }
        _ => {
            out.push(255);
            out.extend(n.to_be_bytes());
        }
    }
}
fn command(out: &mut Vec<u8>, args: &[i32], op: &[u8]) {
    for n in args {
        number(out, *n);
    }
    out.extend(op);
}
fn width() -> Vec<u8> {
    let mut out = Vec::new();
    command(&mut out, &[50, 600], &[13]);
    out
}
fn encrypt(bytes: &[u8], mut state: u16, prefix: usize) -> Vec<u8> {
    let mut output = Vec::new();
    for plain in std::iter::repeat_n(0, prefix).chain(bytes.iter().copied()) {
        let cipher = plain ^ (state >> 8) as u8;
        output.push(cipher);
        state = u16::from(cipher)
            .wrapping_add(state)
            .wrapping_mul(52845)
            .wrapping_add(22719);
    }
    output
}
fn font_bytes(private: &[u8], matrix: &str, paint: u8) -> Vec<u8> {
    let clear = format!(
        "%!PS-AdobeFont-1.0: OriginalConformance 1\n11 dict begin /FontType 1 def /FontName /OriginalConformance def /FontBBox [0 -1000 2000 2000] def /FontMatrix [{matrix}] def /PaintType {paint} def /Encoding StandardEncoding def currentdict end currentfile eexec\n"
    );
    let encrypted = encrypt(private, 55665, 4);
    let trailer = [vec![b'0'; 512], b"\ncleartomark\n".to_vec()].concat();
    let mut out = Vec::new();
    for (kind, bytes) in [
        (1, clear.as_bytes()),
        (2, encrypted.as_slice()),
        (1, trailer.as_slice()),
    ] {
        out.extend([0x80, kind]);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    }
    out.extend([0x80, 3]);
    out
}
fn private(glyphs: &[(&str, Vec<u8>)], subrs: &[Vec<u8>], len_iv: i32) -> Vec<u8> {
    let mut out=format!("dup /Private 8 dict dup begin /RD{{string currentfile exch readstring pop}}bind executeonly def /ND{{noaccess def}}executeonly def /NP{{noaccess put}}executeonly def /lenIV {len_iv} def /Subrs {} array\n",subrs.len()).into_bytes();
    let encode = |bytes: &[u8]| {
        if len_iv < 0 {
            bytes.to_vec()
        } else {
            encrypt(bytes, 4330, len_iv as usize)
        }
    };
    for (i, bytes) in subrs.iter().enumerate() {
        let bytes = encode(bytes);
        out.extend(format!("dup {i} {} RD ", bytes.len()).bytes());
        out.extend(bytes);
        out.extend(b" NP\n");
    }
    out.extend(
        format!(
            "ND 2 index /CharStrings {} dict dup begin\n",
            glyphs.len() + 1
        )
        .bytes(),
    );
    for (name, bytes) in
        std::iter::once((".notdef", vec![139, 139, 13, 14])).chain(glyphs.iter().cloned())
    {
        let bytes = encode(&bytes);
        out.extend(format!("/{name} {} RD ", bytes.len()).bytes());
        out.extend(bytes);
        out.extend(b" ND\n");
    }
    out.extend(b"end end readonly put put dup /FontName get exch definefont pop mark currentfile closefile\n");
    out
}
fn program(glyphs: &[(&str, Vec<u8>)], subrs: &[Vec<u8>], len_iv: i32) -> Type1Program {
    Type1Font::parse_pfb(&font_bytes(
        &private(glyphs, subrs, len_iv),
        "0.001 0 0 0.001 0 0",
        0,
    ))
    .unwrap()
    .decode_program()
    .unwrap()
}

fn replace(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = bytes.windows(from.len()).position(|p| p == from).unwrap();
    [&bytes[..at], to, &bytes[at + from.len()..]].concat()
}

#[test]
fn canonical_font_decodes_all_glyphs_and_matches_independent_geometry() {
    let font = Type1Font::parse_pfb(CMR10).unwrap();
    let original = font.program_bytes().to_vec();
    let program = font.decode_program().unwrap();
    assert_eq!(program.glyph_names().len(), 132);
    for name in program.glyph_names() {
        program.outline(name).unwrap();
    }
    for (name, width, bounds) in [
        ("A", 750.0, [32.0, 0.0, 717.0, 716.0]),
        ("a", 500.0, [42.0, -11.0, 493.0, 448.0]),
        ("g", 500.0, [28.0, -206.0, 485.0, 453.0]),
        ("zero", 500.0, [39.0, -22.0, 460.0, 666.0]),
        ("space", 333.0, [0.0; 4]),
    ] {
        let outline = program.outline(name).unwrap();
        assert_eq!(outline.advance, [width, 0.0]);
        assert_eq!(outline.bounds, bounds);
    }
    let accent = program.outline("acute").unwrap();
    assert_eq!(
        accent.commands,
        vec![
            Path::Move([375.0, 632.0]),
            Path::Curve([384.0, 639.0], [392.0, 650.0], [392.0, 662.0]),
            Path::Curve([392.0, 680.0], [374.0, 698.0], [356.0, 698.0]),
            Path::Curve([341.0, 698.0], [330.0, 687.0], [326.0, 681.0]),
            Path::Line([206.0, 528.0]),
            Path::Line([223.0, 510.0]),
            Path::Close
        ]
    );
    assert_eq!(font.program_bytes(), original);
    assert!(program.outline("not-a-glyph").is_err());
}

#[test]
fn encrypted_and_unencrypted_charstrings_have_identical_geometry() {
    let mut glyph = width();
    command(&mut glyph, &[108, -1131], &[21]);
    command(&mut glyph, &[1131, 1132], &[5]);
    command(&mut glyph, &[-1132, -108], &[5]);
    glyph.extend([9, 14]);
    for len_iv in [-1, 0, 1, 4, 16, 255] {
        let p = program(&[("shape", glyph.clone())], &[], len_iv);
        let g = p.outline("shape").unwrap();
        assert_eq!(
            g.commands,
            vec![
                Path::Move([158.0, -1131.0]),
                Path::Line([1289.0, 1.0]),
                Path::Line([157.0, -107.0]),
                Path::Close
            ]
        );
    }
}

#[test]
fn hints_and_odd_length_subroutines_preserve_metrics_and_paths() {
    let mut glyph = Vec::new();
    command(&mut glyph, &[10, 20, 600, 0], &[12, 7]);
    command(&mut glyph, &[1, 2], &[1]);
    command(&mut glyph, &[3, 4], &[3]);
    for op in [1, 2] {
        command(&mut glyph, &[1, 2, 3, 4, 5, 6], &[12, op]);
    }
    glyph.extend([12, 0]);
    command(&mut glyph, &[0], &[10]);
    glyph.push(14);
    let mut subr = Vec::new();
    command(&mut subr, &[5, 6], &[21]);
    command(&mut subr, &[7], &[6]);
    subr.extend([9, 11]);
    for len_iv in [-1, 0, 3, 255] {
        let p = program(
            &[("shape", glyph.clone())],
            std::slice::from_ref(&subr),
            len_iv,
        );
        assert_eq!(p.glyph_names().collect::<Vec<_>>(), [".notdef", "shape"]);
        let g = p.outline("shape").unwrap();
        assert_eq!(g.sidebearing, [10.0, 20.0]);
        assert_eq!(g.advance, [600.0, 0.0]);
        assert_eq!(
            g.commands,
            [
                Path::Move([15.0, 26.0]),
                Path::Line([22.0, 26.0]),
                Path::Close
            ]
        );
    }
}

#[test]
fn seac_rejects_a_cycle_through_the_accent() {
    let mut composed = width();
    command(&mut composed, &[20, 100, 200, 65, 194], &[12, 6]);
    let mut base = width();
    base.push(14);
    let p = program(&[("A", base), ("acute", composed)], &[], 4);
    assert_eq!(
        p.outline("acute").unwrap_err(),
        "cyclic or excessively nested Type 1 seac glyph"
    );
}

#[test]
fn shared_subroutine_stack_division_and_closepath_preserve_current_point() {
    let mut glyph = width();
    command(&mut glyph, &[3, 2], &[12, 12]);
    command(&mut glyph, &[0, 0], &[10]);
    glyph.push(9);
    command(&mut glyph, &[10, 20], &[21]);
    command(&mut glyph, &[5, 6], &[5]);
    glyph.extend([9, 14]);
    let mut subr = vec![21];
    command(&mut subr, &[100, 0], &[5]);
    subr.push(11);
    let g = program(&[("shape", glyph)], &[subr], 4)
        .outline("shape")
        .unwrap();
    assert_eq!(
        g.commands,
        vec![
            Path::Move([51.5, 0.0]),
            Path::Line([151.5, 0.0]),
            Path::Close,
            Path::Move([161.5, 20.0]),
            Path::Line([166.5, 26.0]),
            Path::Close
        ]
    );
}

#[test]
fn flex_retains_the_two_design_curves_without_grid_fitting() {
    let mut glyph = width();
    command(&mut glyph, &[50, -10], &[21]);
    command(&mut glyph, &[0, 1], &[12, 16]);
    for delta in [
        [50, 0],
        [-35, 0],
        [10, 10],
        [25, 0],
        [25, 0],
        [10, -10],
        [15, 0],
    ] {
        command(&mut glyph, &delta, &[21]);
        command(&mut glyph, &[0, 2], &[12, 16]);
    }
    command(&mut glyph, &[50, 200, -10, 3, 0], &[12, 16]);
    glyph.extend([12, 17, 12, 17, 12, 33, 9, 14]);
    for len_iv in [-1, 0, 4, 255] {
        let g = program(&[("shape", glyph.clone())], &[], len_iv)
            .outline("shape")
            .unwrap();
        assert_eq!(
            g.commands,
            vec![
                Path::Move([100.0, -10.0]),
                Path::Curve([115.0, -10.0], [125.0, 0.0], [150.0, 0.0]),
                Path::Curve([175.0, 0.0], [185.0, -10.0], [200.0, -10.0]),
                Path::Close
            ]
        );
    }
}

#[test]
fn seac_uses_standard_encoding_and_accent_sidebearing_compensation() {
    let mut base = width();
    command(&mut base, &[0, 0], &[21]);
    command(&mut base, &[100, 0], &[5]);
    base.extend([9, 14]);
    let mut accent = Vec::new();
    command(&mut accent, &[20, 200], &[13]);
    command(&mut accent, &[10, 500], &[21]);
    command(&mut accent, &[30, 40], &[5]);
    accent.extend([9, 14]);
    let mut composed = width();
    command(&mut composed, &[20, 100, 200, 65, 194], &[12, 6]);
    let p = program(
        &[("A", base), ("acute", accent), ("composed", composed)],
        &[],
        4,
    );
    let g = p.outline("composed").unwrap();
    assert_eq!(g.advance, [600.0, 0.0]);
    assert_eq!(
        g.commands,
        vec![
            Path::Move([50.0, 0.0]),
            Path::Line([150.0, 0.0]),
            Path::Close,
            Path::Move([160.0, 700.0]),
            Path::Line([190.0, 740.0]),
            Path::Close
        ]
    );
}

#[test]
fn rasterization_applies_matrix_and_preserves_empty_glyph_advances() {
    let p = Type1Font::parse_pfb(CMR10)
        .unwrap()
        .decode_program()
        .unwrap();
    let options = RasterOptions {
        pixels_per_em: 100.0,
        ..RasterOptions::default()
    };
    let space = p.rasterize("space", options).unwrap();
    assert_eq!((space.width, space.height), (0, 0));
    assert_eq!(space.advance, 33.3);
    let glyph = p.rasterize("A", options).unwrap();
    assert_eq!(
        (glyph.left, glyph.top, glyph.width, glyph.height),
        (3, 72, 69, 72)
    );
    assert_eq!(glyph.advance, 75.0);
    assert!(glyph.rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    let mut shape = width();
    command(&mut shape, &[0, 0], &[21]);
    command(&mut shape, &[100, 0], &[5]);
    command(&mut shape, &[0, 100], &[5]);
    shape.extend([9, 14]);
    let private = private(&[("shape", shape)], &[], -1);
    let p = Type1Font::parse_pfb(&font_bytes(&private, "0.0005 0 0 0.0005 0.1 0.2", 0))
        .unwrap()
        .decode_program()
        .unwrap();
    let glyph = p.rasterize("shape", options).unwrap();
    assert_eq!(
        (glyph.left, glyph.top, glyph.width, glyph.height),
        (12, 25, 6, 5)
    );
    assert_eq!(glyph.advance, 30.0);
}

#[test]
fn malformed_or_unsupported_execution_is_never_silent() {
    let mut cases = Vec::new();
    let mut g = width();
    g.push(5);
    cases.push((g, "requires 2 operands"));
    let mut g = width();
    command(&mut g, &[1, 0], &[12, 12]);
    cases.push((g, "invalid Type 1 div"));
    let mut g = width();
    command(&mut g, &[0, 99], &[12, 16]);
    cases.push((g, "unsupported Type 1 OtherSubrs"));
    let mut g = width();
    command(&mut g, &[0, 0], &[21]);
    command(&mut g, &[0, 1], &[12, 16]);
    g.push(14);
    cases.push((g, "unfinished Type 1 flex"));
    let mut g = width();
    command(&mut g, &[0], &[10]);
    cases.push((g, "missing Type 1 subroutine"));
    let mut g = width();
    g.extend([255, 0, 0]);
    cases.push((g, "truncated Type 1 32-bit"));
    let mut g = width();
    for _ in 0..25 {
        number(&mut g, 0);
    }
    cases.push((g, "exceeds 24 entries"));
    for (glyph, error) in cases {
        let p = program(&[("bad", glyph)], &[], 4);
        assert!(p.outline("bad").unwrap_err().contains(error), "{error}");
    }
    let mut g = width();
    command(&mut g, &[0], &[10]);
    let mut cycle = Vec::new();
    command(&mut cycle, &[0], &[10]);
    cycle.push(11);
    assert!(
        program(&[("cycle", g)], &[cycle], 4)
            .outline("cycle")
            .unwrap_err()
            .contains("nesting limit")
    );
    let mut g = width();
    g.push(14);
    let private = private(&[("shape", g)], &[], 4);
    let p = Type1Font::parse_pfb(&font_bytes(&private, "0.001 0 0 0.001 0 0", 2))
        .unwrap()
        .decode_program()
        .unwrap();
    assert_eq!(p.outline("shape").unwrap().paint_type, 2);
    assert!(
        p.rasterize("shape", RasterOptions::default())
            .unwrap_err()
            .contains("PaintType 2")
    );
}

#[test]
fn private_composite_lookahead_counts_toward_the_token_limit() {
    for (padding, error) in [
        (262_144 - 5, "missing Type 1 CharStrings dictionary"),
        (
            262_144 - 4,
            "Type 1 private dictionary token limit exceeded",
        ),
    ] {
        let mut data = b"/Private /Ignored [ /CharStrings closefile ] ".to_vec();
        data.extend(b"x ".repeat(padding));
        data.extend(b"closefile");
        let font = Type1Font::parse_pfb(&font_bytes(&data, "0.001 0 0 0.001 0 0", 0)).unwrap();
        assert_eq!(font.decode_program().unwrap_err(), error);
    }
}

#[test]
fn binary_lengths_and_encrypted_prefixes_report_distinct_errors() {
    let data = private(&[], &[], 4);
    for (length, error) in [
        ("3", "truncated Type 1 encrypted prefix"),
        ("65535", "truncated Type 1 binary charstring"),
        ("65536", "Type 1 charstring length outside 0..65535"),
    ] {
        let changed = replace(&data, b"8 RD ", format!("{length} RD ").as_bytes());
        let font = Type1Font::parse_pfb(&font_bytes(&changed, "0.001 0 0 0.001 0 0", 0)).unwrap();
        assert_eq!(font.decode_program().unwrap_err(), error);
    }
}

#[test]
fn binary_dictionary_boundaries_and_procedure_definitions_are_validated() {
    let mut g = width();
    g.push(14);
    let valid = private(&[("shape", g)], &[], 4);
    let changed = replace(&valid, b"bind executeonly def", b"bind executeonly pop");
    assert!(
        Type1Font::parse_pfb(&font_bytes(&changed, "0.001 0 0 0.001 0 0", 0))
            .unwrap()
            .decode_program()
            .is_err()
    );
    for cut in [0, 1, 20, valid.len() - 30] {
        assert!(
            Type1Font::parse_pfb(&font_bytes(&valid[..cut], "0.001 0 0 0.001 0 0", 0))
                .unwrap()
                .decode_program()
                .is_err()
        );
    }
}

#[test]
fn postscript_endlines_do_not_consume_binary_payload_whitespace() {
    let mut glyph = Vec::new();
    command(&mut glyph, &[-107, 600], &[13]);
    glyph.push(14);
    assert_eq!(glyph[0], b' ');
    let raw = private(&[("shape", glyph)], &[], -1);
    for delimiter in [b" ".as_slice(), b"\t", b"\n", b"\r", b"\r\n"] {
        // Replace both the .notdef and shape RD delimiters independently.
        let first = replace(&raw, b" RD ", &[b" RD".as_slice(), delimiter].concat());
        let changed = if delimiter == b" " {
            first
        } else {
            replace(&first, b" RD ", &[b" RD".as_slice(), delimiter].concat())
        };
        let p = Type1Font::parse_pfb(&font_bytes(&changed, "0.001 0 0 0.001 0 0", 0))
            .unwrap()
            .decode_program()
            .unwrap();
        assert_eq!(p.outline("shape").unwrap().sidebearing, [-107.0, 0.0]);
    }
}

#[test]
fn subroutine_endchar_stops_callers_and_preserves_partial_operands() {
    let mut glyph = Vec::new();
    command(&mut glyph, &[-107, 0], &[10]);
    glyph.push(11);
    let mut outer = Vec::new();
    command(&mut outer, &[600], &[13]);
    command(&mut outer, &[-107, 107], &[1]);
    command(&mut outer, &[107, -107], &[21]);
    command(&mut outer, &[1, 2, 1], &[10]);
    outer.push(0);
    let mut inner = Vec::new();
    command(&mut inner, &[3, 4, 5, 6], &[8, 14]);
    for len_iv in [-1, 0, 1, 4, 255] {
        let p = program(
            &[("shape", glyph.clone())],
            &[outer.clone(), inner.clone()],
            len_iv,
        );
        let g = p.outline("shape").unwrap();
        assert_eq!(g.sidebearing, [-107.0, 0.0]);
        assert_eq!(g.advance, [600.0, 0.0]);
        assert_eq!(
            g.commands,
            [
                Path::Move([0.0, -107.0]),
                Path::Curve([1.0, -105.0], [4.0, -101.0], [9.0, -95.0]),
            ]
        );
    }
}

#[test]
fn operand_limit_preserves_number_and_subroutine_errors() {
    for (n, tail, error) in [
        (
            22,
            &[32, 246, 14][..],
            "Type 1 charstring requires 0 operands, found 24",
        ),
        (23, &[32, 246], "Type 1 operand stack exceeds 24 entries"),
        (24, &[247], "truncated Type 1 charstring number"),
        (24, &[255, 0], "truncated Type 1 32-bit number"),
        (
            0,
            &[140, 141, 12, 12, 10],
            "Type 1 charstring integer operand out of range",
        ),
        (
            0,
            &[138, 10],
            "Type 1 charstring integer operand out of range",
        ),
        (0, &[139, 10], "Type 1 subroutine lacks return"),
        (
            0,
            &[140, 142, 12, 16],
            "Type 1 callothersubr operand underflow",
        ),
    ] {
        let mut glyph = width();
        glyph.extend(std::iter::repeat_n(139, n));
        glyph.extend(tail);
        let p = program(&[("shape", glyph)], &[vec![], vec![11]], 4);
        assert_eq!(p.outline("shape").unwrap_err(), error);
    }
}

#[test]
fn execution_budget_charges_each_operand_across_calls() {
    let mut subr = [12, 0].repeat(32_000);
    subr.push(11);
    let mut glyph = width();
    glyph.extend([139, 10].repeat(31));
    // Width costs three operations, each call costs 32,003 including return.
    glyph.extend([12, 0].repeat(1_000_000 - 3 - 31 * 32_003 - 4));
    let mut exact = glyph.clone();
    exact.extend([32, 246, 1, 14]);
    let mut over = glyph.clone();
    over.extend([12, 0, 32, 246, 1, 14]);
    glyph.extend([12, 0].repeat(3));
    glyph.extend([32, 246, 1, 14]);
    let p = program(
        &[("exact", exact), ("over", over), ("split", glyph)],
        &[subr],
        -1,
    );
    assert_eq!(p.outline("exact").unwrap().advance, [600.0, 0.0]);
    for name in ["over", "split"] {
        assert_eq!(
            p.outline(name).unwrap_err(),
            "Type 1 charstring execution budget exceeded"
        );
    }
}

#[test]
fn private_length_accepts_signed_and_padded_literals_and_rejects_overflow() {
    let data = private(&[], &[], 4);
    for length in [
        "+8",
        "000000008",
        "0000000008",
        "8x",
        "2147483648",
        "999999999",
    ] {
        let changed = replace(&data, b"8 RD ", format!("{length} RD ").as_bytes());
        let font = Type1Font::parse_pfb(&font_bytes(&changed, "0.001 0 0 0.001 0 0", 0)).unwrap();
        match length {
            "8x" | "2147483648" => assert_eq!(
                font.decode_program().unwrap_err(),
                "Type 1 private literal integer required"
            ),
            "999999999" => assert_eq!(
                font.decode_program().unwrap_err(),
                "Type 1 charstring length outside 0..65535"
            ),
            _ => assert_eq!(
                font.decode_program()
                    .unwrap()
                    .outline(".notdef")
                    .unwrap()
                    .advance,
                [0.0; 2]
            ),
        }
    }
}
