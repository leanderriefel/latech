use super::*;
use CubicPathCommand::{Close, Curve, Line, Move};

fn index(data: &mut Vec<u8>, items: &[&[u8]]) {
    data.extend_from_slice(&[0, items.len() as u8, 1, 1]);
    let mut offset = 1;
    for item in items {
        offset += item.len() as u8;
        data.push(offset);
    }
    for item in items {
        data.extend_from_slice(item);
    }
}

fn table(program: &[u8], local: &[u8]) -> Vec<u8> {
    let mut data = vec![1, 0, 4, 1];
    index(&mut data, &[b"Test"]);
    index(&mut data, &[&[0, 15, 0, 16, 0, 17, 143, 0, 18]]);
    let top = data.len() - 9;
    index(&mut data, &[b"custom"]);
    index(&mut data, &[&[142, 143, 144, 145, 8, 11]]);
    data[top] = 139 + data.len() as u8;
    data.extend_from_slice(&[0, 1, 135]);
    data[top + 2] = 139 + data.len() as u8;
    data.extend_from_slice(&[128, 0, 1, 65, 1, 135]);
    data[top + 7] = 139 + data.len() as u8;
    data.extend_from_slice(&[143, 19, 239, 21]);
    index(&mut data, &[local]);
    data[top + 4] = 139 + data.len() as u8;
    index(&mut data, &[&[14], program]);
    data
}

fn outline(program: &[u8], local: &[u8]) -> Result<GlyphOutline, String> {
    Cff::parse(&table(program, local), 2)?.outline(1, 600, 1000)
}

#[test]
fn masked_width_and_nested_subroutines_match_inline_curve() {
    let program = [149, 139, 145, 1, 19, 128, 149, 159, 21, 140, 32, 10, 14];
    let actual = outline(&program, &[141, 32, 29, 11]).unwrap();
    let inline = outline(&[149, 159, 21, 140, 141, 142, 143, 144, 145, 8, 14], &[11]).unwrap();
    assert_eq!(actual.cubic_commands(), inline.cubic_commands());
    assert_eq!(
        actual.cubic_commands().unwrap(),
        &[
            Move([10., 20.]),
            Curve([11., 22.], [14., 26.], [19., 32.]),
            Close
        ]
    );
    assert_eq!(actual.advance_width, 600.);
    assert_eq!(actual.bounds, [10., 20., 19., 32.]);
}

#[test]
fn roll_and_index_use_only_live_operands() {
    let glyph = outline(
        &[
            139, 139, 21, 140, 141, 142, 142, 140, 12, 30, 141, 12, 29, 5, 14,
        ],
        &[11],
    )
    .unwrap();
    assert_eq!(
        glyph.cubic_commands().unwrap(),
        &[Move([0., 0.]), Line([3., 1.]), Line([5., 4.]), Close]
    );
    assert_eq!(
        outline(&[140, 141, 21, 12, 27, 14], &[11]).unwrap_err(),
        "Type 2 dup stack underflow"
    );
}

#[test]
fn literal_extremes_preserve_fractional_coordinates_and_arithmetic_limits() {
    let glyph = outline(&[28, 128, 0, 255, 127, 255, 255, 255, 21, 14], &[11]).unwrap();
    assert_eq!(
        glyph.cubic_commands().unwrap(),
        &[Move([-32768., 32768. - 1. / 65536.]), Close]
    );
    assert_eq!(
        outline(&[28, 127, 255, 12, 27, 12, 24, 14], &[11]).unwrap_err(),
        "CFF numeric or coordinate limit exceeded"
    );
}

#[test]
fn type2_limits_and_truncated_operands_are_rejected() {
    let mut stems = vec![];
    for _ in 0..4 {
        stems.extend([139; 48]);
        stems.push(1);
    }
    assert!(
        outline(&[&stems[..], &[14]].concat(), &[11])
            .unwrap()
            .is_empty()
    );
    stems.extend([139, 140, 1, 14]);
    for (program, expected) in [
        (&stems[..], "Type 2 stem hint limit exceeded"),
        (&[139; 49], "Type 2 operand stack limit exceeded"),
        (&[139, 140, 19], "truncated Type 2 hint mask"),
        (&[32, 10], "Type 2 subroutine nesting limit exceeded"),
        (&[33, 29], "Type 2 subroutine identifier outside INDEX"),
        (&[139, 12, 18, 12, 18], "Type 2 operand stack underflow"),
        (&[255, 0, 0, 1], "truncated CFF data"),
        (&[28, 1], "truncated CFF data"),
        (&[247], "truncated CFF data"),
    ] {
        assert_eq!(outline(program, &[32, 10, 11]).unwrap_err(), expected);
    }
}

#[test]
fn charset_preserves_custom_names_and_checks_supplements() {
    let data = table(&[14], &[11]);
    let font = Cff::parse(&data, 2).unwrap();
    assert_eq!(font.info().postscript_name, b"Test");
    assert_eq!(font.program.charset, [0, 391]);
    let mut names = vec![];
    index(&mut names, &[b"custom"]);
    let strings = Index::parse(&names, &mut 0, &mut 1).unwrap();
    assert_eq!(*sid_bytes(&names, 34, &strings).unwrap(), *b"A");
    assert_eq!(*sid_bytes(&names, 391, &strings).unwrap(), *b"custom");
    assert!(sid_bytes(&names, 392, &strings).is_err());
    let codes = [0, 0, 128, 0, 1, 65, 0, 34];
    assert_eq!(
        encoding(&codes, 2, &font.program.charset, 1).unwrap_err(),
        "invalid CFF encoding supplement"
    );
    let ids = [0, 0, 0, 0, 0, 63, 0, 64, 255, 255];
    assert_eq!(charset(&ids, 3, 4, 0, true).unwrap(), [0, 63, 64, 65535]);
    let mut dup = ids.to_vec();
    dup.extend([255, 255]);
    assert_eq!(
        charset(&dup, 3, 5, 0, true).unwrap_err(),
        "duplicate CFF charset identifier"
    );
    assert_eq!(
        charset(&dup, 3, 6, 0, true).unwrap_err(),
        "truncated CFF data"
    );
}

#[test]
fn index_accepts_empty_items_and_preserves_error_precedence() {
    for size in 1..=4 {
        let mut data = vec![0, 2, size];
        for n in [1u32, 1, 2] {
            data.extend_from_slice(&n.to_be_bytes()[4 - usize::from(size)..]);
        }
        data.push(14);
        let mut cursor = 0;
        let mut budget = 2;
        let entries = Index::parse(&data, &mut cursor, &mut budget).unwrap();
        let items = [0, 1, 2].map(|item| entries.get(&data, item));
        assert_eq!(items, [Some(&[][..]), Some(&[14][..]), None]);
        assert_eq!((cursor, budget), (data.len(), 0));
        assert_eq!(
            Index::parse(&data, &mut 0, &mut budget).err().unwrap(),
            "CFF INDEX entry limit exceeded"
        );
    }
    for (offsets, expected) in [
        (&[1, 5, 4][..], "invalid CFF INDEX offsets"),
        (&[2, 5, 6], "CFF INDEX first offset is not one"),
        (&[1, 5], "truncated CFF data"),
        (&[1, 5, 6], "CFF INDEX outside table"),
        (&[0, 1, 2], "invalid CFF INDEX offsets"),
    ] {
        let data = [&[0, 2, 1][..], offsets].concat();
        assert_eq!(Index::parse(&data, &mut 0, &mut 2).err().unwrap(), expected);
    }
}
