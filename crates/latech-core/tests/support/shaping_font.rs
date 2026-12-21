// Synthetic minimal TrueType fixture with GSUB substitution lookups for core and PDF tests.

use std::collections::BTreeMap;

fn be16(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

fn be32(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

fn put_u16(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&be16(value));
}

fn put_i16(data: &mut [u8], offset: usize, value: i16) {
    data[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

fn put_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&be32(value));
}

fn push_u16(data: &mut Vec<u8>, value: u16) {
    data.extend_from_slice(&be16(value));
}

fn push_i16(data: &mut Vec<u8>, value: i16) {
    data.extend_from_slice(&value.to_be_bytes());
}

fn push_u32(data: &mut Vec<u8>, value: u32) {
    data.extend_from_slice(&be32(value));
}

fn coverage(glyph: u16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 1);
    push_u16(&mut data, glyph);
    data
}

fn single_format1(glyph: u16, delta: i16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 6);
    push_i16(&mut data, delta);
    data.extend_from_slice(&coverage(glyph));
    data
}

fn multiple_format1(glyph: u16, outputs: &[u16]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 14);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u16(&mut data, outputs.len() as u16);
    for &output in outputs {
        push_u16(&mut data, output);
    }
    data.extend_from_slice(&coverage(glyph));
    data
}

fn alternate_format1(glyph: u16, alternates: &[u16]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 14);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u16(&mut data, alternates.len() as u16);
    for &alternate in alternates {
        push_u16(&mut data, alternate);
    }
    data.extend_from_slice(&coverage(glyph));
    data
}

fn contextual_format1(glyph: u16, input: &[u16], lookup_index: u16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 22);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u16(&mut data, 1);
    push_u16(&mut data, 4);
    push_u16(&mut data, (1 + input.len()) as u16);
    push_u16(&mut data, 1);
    for &value in input {
        push_u16(&mut data, value);
    }
    push_u16(&mut data, 0);
    push_u16(&mut data, lookup_index);
    data.extend_from_slice(&coverage(glyph));
    data
}

fn chaining_format3(backtrack: u16, input: u16, lookahead: u16, lookup_index: u16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 3);
    push_u16(&mut data, 1);
    push_u16(&mut data, 20);
    push_u16(&mut data, 1);
    push_u16(&mut data, 26);
    push_u16(&mut data, 1);
    push_u16(&mut data, 32);
    push_u16(&mut data, 1);
    push_u16(&mut data, 0);
    push_u16(&mut data, lookup_index);
    data.extend_from_slice(&coverage(backtrack));
    data.extend_from_slice(&coverage(input));
    data.extend_from_slice(&coverage(lookahead));
    data
}

fn ligature_format1(first: u16, second: u16, output: u16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 18);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u16(&mut data, 1);
    push_u16(&mut data, 4);
    push_u16(&mut data, output);
    push_u16(&mut data, 2);
    push_u16(&mut data, second);
    data.extend_from_slice(&coverage(first));
    data
}

fn lookup(lookup_type: u16, subtable: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, lookup_type);
    push_u16(&mut data, 0);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    data.extend_from_slice(subtable);
    data
}

fn gsub_table() -> Vec<u8> {
    let lookups = [
        lookup(1, &single_format1(2, 1)),
        lookup(2, &multiple_format1(4, &[5, 6])),
        lookup(3, &alternate_format1(7, &[8, 9])),
        lookup(1, &single_format1(3, 1)),
        lookup(5, &contextual_format1(3, &[5], 3)),
        lookup(1, &single_format1(5, 1)),
        lookup(6, &chaining_format3(9, 5, 26, 5)),
        lookup(4, &ligature_format1(25, 26, 27)),
    ];

    let mut feature_list = Vec::new();
    push_u16(&mut feature_list, 3);
    let feature_tags = [*b"calt", *b"ccmp", *b"liga"];
    let feature_lookups: [&[u16]; 3] = [&[4, 6], &[0, 1, 2], &[7]];
    let feature_header = 2 + 6 * feature_tags.len();
    let mut feature_offsets = Vec::new();
    let mut features = Vec::new();
    for lookup_indices in feature_lookups {
        feature_offsets.push(feature_header + features.len());
        push_u16(&mut features, 0);
        push_u16(&mut features, lookup_indices.len() as u16);
        for &index in lookup_indices {
            push_u16(&mut features, index);
        }
    }
    for (tag, offset) in feature_tags.iter().zip(feature_offsets) {
        feature_list.extend_from_slice(tag);
        push_u16(&mut feature_list, offset as u16);
    }
    feature_list.extend_from_slice(&features);

    let feature_indices = [0_u16, 1, 2];
    let mut script_list = Vec::new();
    let scripts = [*b"DFLT", *b"latn"];
    push_u16(&mut script_list, scripts.len() as u16);
    let script_header = 2 + 6 * scripts.len();
    let langsys_size = 6 + 2 * feature_indices.len();
    let script_size = 4 + langsys_size;
    for (index, tag) in scripts.iter().enumerate() {
        script_list.extend_from_slice(tag);
        push_u16(
            &mut script_list,
            (script_header + index * script_size) as u16,
        );
    }
    for _ in scripts {
        push_u16(&mut script_list, 4);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, u16::MAX);
        push_u16(&mut script_list, feature_indices.len() as u16);
        for &feature in &feature_indices {
            push_u16(&mut script_list, feature);
        }
    }

    let mut lookup_list = Vec::new();
    push_u16(&mut lookup_list, lookups.len() as u16);
    let lookup_header = 2 + 2 * lookups.len();
    let mut offset = lookup_header;
    for item in &lookups {
        push_u16(&mut lookup_list, offset as u16);
        offset += item.len();
    }
    for item in &lookups {
        lookup_list.extend_from_slice(item);
    }

    let mut gsub = Vec::new();
    push_u32(&mut gsub, 0x0001_0000);
    let script_offset = 10_usize;
    let feature_offset = script_offset + script_list.len();
    let lookup_offset = feature_offset + feature_list.len();
    push_u16(&mut gsub, script_offset as u16);
    push_u16(&mut gsub, feature_offset as u16);
    push_u16(&mut gsub, lookup_offset as u16);
    gsub.extend_from_slice(&script_list);
    gsub.extend_from_slice(&feature_list);
    gsub.extend_from_slice(&lookup_list);
    gsub
}

fn name_table() -> Vec<u8> {
    let names = [
        (1, "TestShaping"),
        (2, "Regular"),
        (4, "TestShaping Regular"),
        (6, "TestShaping"),
    ];
    let mut records = Vec::new();
    let mut storage = Vec::new();
    for (id, text) in names {
        let encoded: Vec<u8> = text
            .encode_utf16()
            .flat_map(|word| word.to_be_bytes())
            .collect();
        let offset = storage.len() as u16;
        storage.extend_from_slice(&encoded);
        records.push((id, encoded.len() as u16, offset));
    }
    let string_offset = 6 + 12 * records.len() as u16;
    let mut table = Vec::new();
    push_u16(&mut table, 0);
    push_u16(&mut table, records.len() as u16);
    push_u16(&mut table, string_offset);
    for (id, length, offset) in records {
        push_u16(&mut table, 3);
        push_u16(&mut table, 1);
        push_u16(&mut table, 0x0409);
        push_u16(&mut table, id);
        push_u16(&mut table, length);
        push_u16(&mut table, offset);
    }
    table.extend_from_slice(&storage);
    table
}

fn cmap_table() -> Vec<u8> {
    let mut subtable = Vec::new();
    push_u16(&mut subtable, 4);
    push_u16(&mut subtable, 40);
    push_u16(&mut subtable, 0);
    push_u16(&mut subtable, 6);
    push_u16(&mut subtable, 4);
    push_u16(&mut subtable, 1);
    push_u16(&mut subtable, 2);
    for end in [0x0020_u16, 0x005A, 0xFFFF] {
        push_u16(&mut subtable, end);
    }
    push_u16(&mut subtable, 0);
    for start in [0x0020_u16, 0x0041, 0xFFFF] {
        push_u16(&mut subtable, start);
    }
    for delta in [0xFFE1_u16, 0xFFC1, 1] {
        push_u16(&mut subtable, delta);
    }
    for offset in [0_u16, 0, 0] {
        push_u16(&mut subtable, offset);
    }
    let mut table = Vec::new();
    push_u16(&mut table, 0);
    push_u16(&mut table, 1);
    push_u16(&mut table, 3);
    push_u16(&mut table, 1);
    push_u32(&mut table, 12);
    table.extend_from_slice(&subtable);
    table
}

fn simple_glyph() -> Vec<u8> {
    let mut glyph = Vec::new();
    push_i16(&mut glyph, 1);
    push_i16(&mut glyph, 100);
    push_i16(&mut glyph, 0);
    push_i16(&mut glyph, 500);
    push_i16(&mut glyph, 700);
    push_u16(&mut glyph, 3);
    push_u16(&mut glyph, 0);
    glyph.extend_from_slice(&[1, 1, 1, 1]);
    for delta in [100_i16, 400, 0, -400] {
        push_i16(&mut glyph, delta);
    }
    for delta in [0_i16, 0, 700, 0] {
        push_i16(&mut glyph, delta);
    }
    glyph
}

fn cmap_table_entries(entries: &[(u32, u16)]) -> Vec<u8> {
    let mut entries = entries.to_vec();
    entries.sort_unstable_by_key(|&(code, _)| code);
    assert!(entries.iter().all(|&(code, _)| code < 0xFFFF));
    let seg_count = entries.len() + 1;
    let search_range = 2 * (1 << seg_count.ilog2());
    let entry_selector = seg_count.ilog2();
    let range_shift = seg_count * 2 - search_range;
    let mut subtable = Vec::new();
    push_u16(&mut subtable, 4);
    push_u16(&mut subtable, 0);
    push_u16(&mut subtable, 0);
    push_u16(&mut subtable, seg_count as u16 * 2);
    push_u16(&mut subtable, search_range as u16);
    push_u16(&mut subtable, entry_selector as u16);
    push_u16(&mut subtable, range_shift as u16);
    for &(code, _) in &entries {
        push_u16(&mut subtable, code as u16);
    }
    push_u16(&mut subtable, 0xFFFF);
    push_u16(&mut subtable, 0);
    for &(code, _) in &entries {
        push_u16(&mut subtable, code as u16);
    }
    push_u16(&mut subtable, 0xFFFF);
    for &(code, glyph) in &entries {
        let delta = (i32::from(glyph) - code as i32) & 0xFFFF;
        push_u16(&mut subtable, delta as u16);
    }
    push_u16(&mut subtable, 1);
    for _ in 0..seg_count {
        push_u16(&mut subtable, 0);
    }
    let length = subtable.len() as u16;
    subtable[2..4].copy_from_slice(&be16(length));
    let mut table = Vec::new();
    push_u16(&mut table, 0);
    push_u16(&mut table, 1);
    push_u16(&mut table, 3);
    push_u16(&mut table, 1);
    push_u32(&mut table, 12);
    table.extend_from_slice(&subtable);
    table
}

fn coverage_list(glyphs: &[u16]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, glyphs.len() as u16);
    for &glyph in glyphs {
        push_u16(&mut data, glyph);
    }
    data
}

fn class_def_format2(entries: &[(u16, u16, u16)]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 2);
    push_u16(&mut data, entries.len() as u16);
    for &(start, end, class) in entries {
        push_u16(&mut data, start);
        push_u16(&mut data, end);
        push_u16(&mut data, class);
    }
    data
}

fn lookup_with_flags(
    lookup_type: u16,
    flags: u16,
    mark_filtering_set: Option<u16>,
    subtables: &[Vec<u8>],
) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, lookup_type);
    push_u16(&mut data, flags);
    push_u16(&mut data, subtables.len() as u16);
    let header_size = 6 + 2 * subtables.len() + if mark_filtering_set.is_some() { 2 } else { 0 };
    let mut offset = header_size;
    for subtable in subtables {
        push_u16(&mut data, offset as u16);
        offset += subtable.len();
    }
    if let Some(set) = mark_filtering_set {
        push_u16(&mut data, set);
    }
    for subtable in subtables {
        data.extend_from_slice(subtable);
    }
    data
}

fn anchor_format1(x: i16, y: i16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_i16(&mut data, x);
    push_i16(&mut data, y);
    data
}

fn mark_attachment_format1(marks: &[(u16, i16, i16)], bases: &[(u16, i16, i16)]) -> Vec<u8> {
    let mut mark_array = Vec::new();
    push_u16(&mut mark_array, marks.len() as u16);
    let mark_header = 2 + 4 * marks.len();
    for (index, _) in marks.iter().enumerate() {
        push_u16(&mut mark_array, 0);
        push_u16(&mut mark_array, (mark_header + index * 6) as u16);
    }
    for &(_, x, y) in marks {
        mark_array.extend_from_slice(&anchor_format1(x, y));
    }
    let mut base_array = Vec::new();
    push_u16(&mut base_array, bases.len() as u16);
    let base_header = 2 + 2 * bases.len();
    for index in 0..bases.len() {
        push_u16(&mut base_array, (base_header + index * 6) as u16);
    }
    for &(_, x, y) in bases {
        base_array.extend_from_slice(&anchor_format1(x, y));
    }
    let mark_glyphs = marks.iter().map(|&(glyph, _, _)| glyph).collect::<Vec<_>>();
    let base_glyphs = bases.iter().map(|&(glyph, _, _)| glyph).collect::<Vec<_>>();
    let mark_coverage = coverage_list(&mark_glyphs);
    let base_coverage = coverage_list(&base_glyphs);
    let mark_coverage_offset = 12_usize;
    let base_coverage_offset = mark_coverage_offset + mark_coverage.len();
    let mark_array_offset = base_coverage_offset + base_coverage.len();
    let base_array_offset = mark_array_offset + mark_array.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, mark_coverage_offset as u16);
    push_u16(&mut data, base_coverage_offset as u16);
    push_u16(&mut data, 1);
    push_u16(&mut data, mark_array_offset as u16);
    push_u16(&mut data, base_array_offset as u16);
    data.extend_from_slice(&mark_coverage);
    data.extend_from_slice(&base_coverage);
    data.extend_from_slice(&mark_array);
    data.extend_from_slice(&base_array);
    data
}

fn pair_pos_format1(first: u16, second: u16, x_advance: i16) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 12);
    push_u16(&mut data, 0x0004);
    push_u16(&mut data, 0);
    push_u16(&mut data, 1);
    push_u16(&mut data, 18);
    data.extend_from_slice(&coverage(first));
    push_u16(&mut data, 1);
    push_u16(&mut data, second);
    push_i16(&mut data, x_advance);
    data
}

fn chaining_format3_rule(
    backtrack: &[u16],
    input: &[u16],
    lookahead: &[u16],
    records: &[(u16, u16)],
) -> Vec<u8> {
    let header_size =
        10 + 2 * (backtrack.len() + input.len() + lookahead.len()) + 4 * records.len();
    let mut data = Vec::new();
    push_u16(&mut data, 3);
    let mut coverage_offset = header_size;
    push_u16(&mut data, backtrack.len() as u16);
    for _ in backtrack {
        push_u16(&mut data, coverage_offset as u16);
        coverage_offset += 6;
    }
    push_u16(&mut data, input.len() as u16);
    for _ in input {
        push_u16(&mut data, coverage_offset as u16);
        coverage_offset += 6;
    }
    push_u16(&mut data, lookahead.len() as u16);
    for _ in lookahead {
        push_u16(&mut data, coverage_offset as u16);
        coverage_offset += 6;
    }
    push_u16(&mut data, records.len() as u16);
    for &(sequence_index, lookup_index) in records {
        push_u16(&mut data, sequence_index);
        push_u16(&mut data, lookup_index);
    }
    for &glyph in backtrack.iter().chain(input).chain(lookahead) {
        data.extend_from_slice(&coverage(glyph));
    }
    data
}

fn layout_table(
    feature_tags: &[[u8; 4]],
    feature_lookups: &[&[u16]],
    scripts: &[[u8; 4]],
    lookups: &[Vec<u8>],
) -> Vec<u8> {
    assert_eq!(feature_tags.len(), feature_lookups.len());
    let mut features = Vec::new();
    let feature_count = feature_tags.len();
    push_u16(&mut features, feature_count as u16);
    let feature_header = 2 + 6 * feature_count;
    let mut feature_offsets = Vec::with_capacity(feature_count);
    let mut cursor = feature_header;
    for lookup_indices in feature_lookups {
        feature_offsets.push(cursor);
        cursor += 4 + 2 * lookup_indices.len();
    }
    for (tag, offset) in feature_tags.iter().zip(&feature_offsets) {
        features.extend_from_slice(tag);
        push_u16(&mut features, *offset as u16);
    }
    for lookup_indices in feature_lookups {
        push_u16(&mut features, 0);
        push_u16(&mut features, lookup_indices.len() as u16);
        for &index in *lookup_indices {
            push_u16(&mut features, index);
        }
    }

    let mut script_list = Vec::new();
    let script_count = scripts.len();
    push_u16(&mut script_list, script_count as u16);
    let script_header = 2 + 6 * script_count;
    let langsys_size = 6 + 2 * feature_count;
    let script_size = 4 + langsys_size;
    for (index, tag) in scripts.iter().enumerate() {
        script_list.extend_from_slice(tag);
        push_u16(
            &mut script_list,
            (script_header + index * script_size) as u16,
        );
    }
    for _ in scripts {
        push_u16(&mut script_list, 4);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, 0);
        push_u16(&mut script_list, 0xFFFF);
        push_u16(&mut script_list, feature_count as u16);
        for feature in 0..feature_count {
            push_u16(&mut script_list, feature as u16);
        }
    }

    let mut lookup_list = Vec::new();
    push_u16(&mut lookup_list, lookups.len() as u16);
    let lookup_header = 2 + 2 * lookups.len();
    let mut lookup_offset = lookup_header;
    for lookup in lookups {
        push_u16(&mut lookup_list, lookup_offset as u16);
        lookup_offset += lookup.len();
    }
    for lookup in lookups {
        lookup_list.extend_from_slice(lookup);
    }

    let mut table = Vec::new();
    push_u32(&mut table, 0x0001_0000);
    let script_offset = 10_usize;
    let feature_offset = script_offset + script_list.len();
    let lookup_offset = feature_offset + features.len();
    push_u16(&mut table, script_offset as u16);
    push_u16(&mut table, feature_offset as u16);
    push_u16(&mut table, lookup_offset as u16);
    table.extend_from_slice(&script_list);
    table.extend_from_slice(&features);
    table.extend_from_slice(&lookup_list);
    table
}

fn gdef_table() -> Vec<u8> {
    let glyph_classes = class_def_format2(&[
        (2, 7, 1),
        (8, 8, 4),
        (9, 9, 2),
        (10, 11, 1),
        (12, 12, 2),
        (13, 18, 3),
    ]);
    let mark_attach_classes = class_def_format2(&[
        (13, 13, 1),
        (14, 14, 2),
        (15, 15, 3),
        (16, 16, 1),
        (17, 17, 2),
        (18, 18, 3),
    ]);
    let set0 = coverage_list(&[13, 16]);
    let set1 = coverage_list(&[14, 15]);
    let mut mark_glyph_sets = Vec::new();
    push_u16(&mut mark_glyph_sets, 1);
    push_u16(&mut mark_glyph_sets, 2);
    mark_glyph_sets.extend_from_slice(&12_u32.to_be_bytes());
    mark_glyph_sets.extend_from_slice(&((12 + set0.len()) as u32).to_be_bytes());
    mark_glyph_sets.extend_from_slice(&set0);
    mark_glyph_sets.extend_from_slice(&set1);

    let header_size = 14_usize;
    let glyph_class_offset = header_size;
    let mark_attach_offset = glyph_class_offset + glyph_classes.len();
    let mark_glyph_sets_offset = mark_attach_offset + mark_attach_classes.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 2);
    push_u16(&mut data, glyph_class_offset as u16);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, mark_attach_offset as u16);
    push_u16(&mut data, mark_glyph_sets_offset as u16);
    data.extend_from_slice(&glyph_classes);
    data.extend_from_slice(&mark_attach_classes);
    data.extend_from_slice(&mark_glyph_sets);
    data
}

fn gdef_gsub_table() -> Vec<u8> {
    let lookups = [
        lookup_with_flags(
            4,
            0x0008,
            None,
            &[ligature_format1(2, 3, 9), ligature_format1(4, 5, 12)],
        ),
        lookup_with_flags(4, 0, None, &[ligature_format1(6, 7, 12)]),
        lookup_with_flags(1, 0x0008, None, &[single_format1(18, -5)]),
        lookup_with_flags(
            1,
            0x0100,
            None,
            &[single_format1(13, 2), single_format1(14, 3)],
        ),
        lookup_with_flags(
            1,
            0x0010,
            Some(0),
            &[single_format1(16, 1), single_format1(18, -4)],
        ),
        lookup_with_flags(
            6,
            0x0008,
            None,
            &[chaining_format3_rule(&[], &[2], &[4], &[(0, 8)])],
        ),
        lookup_with_flags(
            6,
            0x0004,
            None,
            &[chaining_format3_rule(&[], &[3], &[5], &[(0, 9)])],
        ),
        lookup_with_flags(
            6,
            0x0002,
            None,
            &[chaining_format3_rule(&[], &[8], &[8], &[(0, 10)])],
        ),
        lookup_with_flags(1, 0, None, &[single_format1(2, 8)]),
        lookup_with_flags(1, 0, None, &[single_format1(3, 8)]),
        lookup_with_flags(1, 0, None, &[single_format1(8, 2)]),
    ];
    layout_table(
        &[*b"calt", *b"ccmp", *b"liga"],
        &[&[5, 6, 7], &[2, 3, 4], &[0, 1]],
        &[*b"DFLT", *b"latn"],
        &lookups,
    )
}

fn gdef_gpos_table() -> Vec<u8> {
    let marks = [
        (13, 0, 0),
        (14, 10, 0),
        (15, 20, 0),
        (16, 30, 0),
        (17, 40, 0),
        (18, 50, 0),
    ];
    let bases = [
        (2, 300, 700),
        (3, 280, 650),
        (4, 300, 660),
        (5, 300, 680),
        (9, 450, 720),
        (10, 260, 690),
        (11, 270, 695),
        (12, 400, 710),
    ];
    let lookups = [
        lookup_with_flags(2, 0x0008, None, &[pair_pos_format1(5, 4, -100)]),
        lookup_with_flags(2, 0, None, &[pair_pos_format1(6, 5, -60)]),
        lookup_with_flags(4, 0, None, &[mark_attachment_format1(&marks, &bases)]),
        lookup_with_flags(
            4,
            0x0010,
            Some(1),
            &[mark_attachment_format1(&marks, &[(6, 250, 620)])],
        ),
        lookup_with_flags(
            4,
            0x0300,
            None,
            &[mark_attachment_format1(&marks, &[(7, 200, 600)])],
        ),
        lookup_with_flags(
            6,
            0x0010,
            Some(1),
            &[mark_attachment_format1(
                &[(14, 10, 0), (15, 20, 0)],
                &[(14, 210, 640), (15, 220, 650)],
            )],
        ),
    ];
    layout_table(
        &[*b"kern", *b"mark", *b"mkmk"],
        &[&[0, 1], &[2, 3, 4], &[5]],
        &[*b"DFLT", *b"latn"],
        &lookups,
    )
}

pub fn build_gdef_font() -> Vec<u8> {
    const GLYPH_COUNT: u16 = 19;
    let advances: [u16; 19] = [
        500, 250, 600, 550, 620, 580, 640, 560, 500, 900, 400, 450, 700, 0, 0, 0, 0, 0, 0,
    ];
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5F0F_3CF5);
    put_u16(&mut head, 16, 0x000B);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 500), (42, 700)] {
        put_i16(&mut head, offset, value);
    }
    put_u16(&mut head, 46, 8);
    put_i16(&mut head, 48, 2);
    put_i16(&mut head, 50, 1);
    tables.insert(*b"head", head);
    let mut hhea = vec![0_u8; 36];
    put_u32(&mut hhea, 0, 0x0001_0000);
    put_i16(&mut hhea, 4, 800);
    put_i16(&mut hhea, 6, -200);
    put_i16(&mut hhea, 8, 25);
    put_u16(&mut hhea, 10, 600);
    put_i16(&mut hhea, 12, 100);
    put_i16(&mut hhea, 14, 50);
    put_i16(&mut hhea, 16, 550);
    put_i16(&mut hhea, 18, 1);
    put_i16(&mut hhea, 20, 0);
    put_i16(&mut hhea, 22, 0);
    put_i16(&mut hhea, 34, GLYPH_COUNT as i16);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, GLYPH_COUNT);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 0);
    put_u16(&mut maxp, 12, 0);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for advance in advances {
        push_u16(&mut hmtx, advance);
        push_i16(&mut hmtx, 100);
    }
    tables.insert(*b"hmtx", hmtx);
    let mut post = vec![0_u8; 32];
    put_u32(&mut post, 0, 0x0003_0000);
    put_i16(&mut post, 8, -100);
    put_i16(&mut post, 10, 50);
    tables.insert(*b"post", post);
    let mut os2 = vec![0_u8; 96];
    put_u16(&mut os2, 0, 4);
    put_u16(&mut os2, 8, 0);
    for (offset, value) in [
        (10, 650_i16),
        (12, 600),
        (14, 0),
        (16, 75),
        (18, 650),
        (20, 600),
        (22, 0),
        (24, 350),
        (26, 50),
        (28, 300),
        (68, 800),
        (70, -200),
        (72, 25),
        (86, 500),
        (88, 700),
    ] {
        put_i16(&mut os2, offset, value);
    }
    put_u16(&mut os2, 74, 900);
    put_u16(&mut os2, 76, 250);
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"name", name_table());
    tables.insert(
        *b"cmap",
        cmap_table_entries(&[
            (0x0020, 1),
            (0x0042, 6),
            (0x0043, 8),
            (0x0044, 7),
            (0x004C, 9),
            (0x0056, 4),
            (0x0057, 5),
            (0x0058, 2),
            (0x0059, 3),
            (0x0300, 14),
            (0x0301, 13),
            (0x0302, 17),
            (0x0303, 18),
            (0x0308, 16),
            (0x0327, 15),
        ]),
    );
    let glyph = simple_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    push_u32(&mut loca, 0);
    for _ in 0..GLYPH_COUNT {
        glyf.extend_from_slice(&glyph);
        push_u32(&mut loca, glyf.len() as u32);
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"GDEF", gdef_table());
    tables.insert(*b"GSUB", gdef_gsub_table());
    tables.insert(*b"GPOS", gdef_gpos_table());

    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    push_u32(&mut output, 0x0001_0000);
    push_u16(&mut output, count);
    push_u16(&mut output, search_range);
    push_u16(&mut output, entry_selector);
    push_u16(&mut output, 16 * count - search_range);
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&be32(offset));
        output[record + 12..record + 16].copy_from_slice(&be32(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}

pub fn build_gsub_font() -> Vec<u8> {
    const GLYPH_COUNT: u16 = 28;
    let advances: [u16; 28] = [
        500, 250, 600, 700, 800, 500, 400, 650, 450, 550, 600, 610, 620, 630, 640, 650, 660, 670,
        680, 690, 700, 710, 720, 730, 740, 350, 360, 370,
    ];
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5F0F_3CF5);
    put_u16(&mut head, 16, 0x000B);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 500), (42, 700)] {
        put_i16(&mut head, offset, value);
    }
    put_u16(&mut head, 46, 8);
    put_i16(&mut head, 48, 2);
    put_i16(&mut head, 50, 1);
    tables.insert(*b"head", head);
    let mut hhea = vec![0_u8; 36];
    put_u32(&mut hhea, 0, 0x0001_0000);
    put_i16(&mut hhea, 4, 800);
    put_i16(&mut hhea, 6, -200);
    put_i16(&mut hhea, 8, 25);
    put_u16(&mut hhea, 10, 600);
    put_i16(&mut hhea, 12, 100);
    put_i16(&mut hhea, 14, 50);
    put_i16(&mut hhea, 16, 550);
    put_i16(&mut hhea, 18, 1);
    put_i16(&mut hhea, 20, 0);
    put_i16(&mut hhea, 22, 0);
    put_i16(&mut hhea, 34, GLYPH_COUNT as i16);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, GLYPH_COUNT);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 0);
    put_u16(&mut maxp, 12, 0);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for advance in advances {
        push_u16(&mut hmtx, advance);
        push_i16(&mut hmtx, 100);
    }
    tables.insert(*b"hmtx", hmtx);
    let mut post = vec![0_u8; 32];
    put_u32(&mut post, 0, 0x0003_0000);
    put_i16(&mut post, 8, -100);
    put_i16(&mut post, 10, 50);
    tables.insert(*b"post", post);
    let mut os2 = vec![0_u8; 96];
    put_u16(&mut os2, 0, 4);
    put_u16(&mut os2, 8, 0);
    for (offset, value) in [
        (10, 650_i16),
        (12, 600),
        (14, 0),
        (16, 75),
        (18, 650),
        (20, 600),
        (22, 0),
        (24, 350),
        (26, 50),
        (28, 300),
        (68, 800),
        (70, -200),
        (72, 25),
        (86, 500),
        (88, 700),
    ] {
        put_i16(&mut os2, offset, value);
    }
    put_u16(&mut os2, 74, 900);
    put_u16(&mut os2, 76, 250);
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"name", name_table());
    tables.insert(*b"cmap", cmap_table());
    let glyph = simple_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    push_u32(&mut loca, 0);
    for _ in 0..GLYPH_COUNT {
        glyf.extend_from_slice(&glyph);
        push_u32(&mut loca, glyf.len() as u32);
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"GSUB", gsub_table());

    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    push_u32(&mut output, 0x0001_0000);
    push_u16(&mut output, count);
    push_u16(&mut output, search_range);
    push_u16(&mut output, entry_selector);
    push_u16(&mut output, 16 * count - search_range);
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&be32(offset));
        output[record + 12..record + 16].copy_from_slice(&be32(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}

fn reverse_chaining_format1(
    coverage_glyphs: &[u16],
    backtrack: &[&[u16]],
    lookahead: &[&[u16]],
    substitutes: &[u16],
) -> Vec<u8> {
    assert_eq!(coverage_glyphs.len(), substitutes.len());
    let input_coverage = coverage_list(coverage_glyphs);
    let backtrack_coverages = backtrack
        .iter()
        .map(|glyphs| coverage_list(glyphs))
        .collect::<Vec<_>>();
    let lookahead_coverages = lookahead
        .iter()
        .map(|glyphs| coverage_list(glyphs))
        .collect::<Vec<_>>();
    let header_size =
        10 + 2 * backtrack_coverages.len() + 2 * lookahead_coverages.len() + 2 * substitutes.len();
    let mut cursor = header_size + input_coverage.len();
    let mut backtrack_offsets = Vec::with_capacity(backtrack_coverages.len());
    for coverage in &backtrack_coverages {
        backtrack_offsets.push(cursor);
        cursor += coverage.len();
    }
    let mut lookahead_offsets = Vec::with_capacity(lookahead_coverages.len());
    for coverage in &lookahead_coverages {
        lookahead_offsets.push(cursor);
        cursor += coverage.len();
    }
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, header_size as u16);
    push_u16(&mut data, backtrack_coverages.len() as u16);
    for offset in backtrack_offsets {
        push_u16(&mut data, offset as u16);
    }
    push_u16(&mut data, lookahead_coverages.len() as u16);
    for offset in lookahead_offsets {
        push_u16(&mut data, offset as u16);
    }
    push_u16(&mut data, substitutes.len() as u16);
    for &substitute in substitutes {
        push_u16(&mut data, substitute);
    }
    data.extend_from_slice(&input_coverage);
    for coverage in backtrack_coverages {
        data.extend_from_slice(&coverage);
    }
    for coverage in lookahead_coverages {
        data.extend_from_slice(&coverage);
    }
    data
}

fn reverse_extension_lookup(flags: u16, subtable: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 7);
    push_u16(&mut data, flags);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u16(&mut data, 1);
    push_u16(&mut data, 8);
    push_u32(&mut data, 8);
    data.extend_from_slice(subtable);
    data
}

fn reverse_gdef_table() -> Vec<u8> {
    let glyph_classes = class_def_format2(&[(2, 23, 1), (24, 25, 3)]);
    let mark_attach_classes = class_def_format2(&[(24, 24, 1), (25, 25, 2)]);
    let glyph_class_offset = 14_usize;
    let mark_attach_offset = glyph_class_offset + glyph_classes.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 2);
    push_u16(&mut data, glyph_class_offset as u16);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, mark_attach_offset as u16);
    push_u16(&mut data, 0);
    data.extend_from_slice(&glyph_classes);
    data.extend_from_slice(&mark_attach_classes);
    data
}

fn reverse_gsub_table() -> Vec<u8> {
    let lookups = [
        lookup_with_flags(
            8,
            0,
            None,
            &[
                reverse_chaining_format1(&[3], &[&[2]], &[&[4]], &[5]),
                reverse_chaining_format1(&[8], &[], &[], &[10]),
            ],
        ),
        lookup_with_flags(
            8,
            0,
            None,
            &[
                reverse_chaining_format1(&[11], &[], &[], &[10]),
                reverse_chaining_format1(&[9], &[], &[&[10]], &[7]),
            ],
        ),
        lookup_with_flags(
            8,
            0x0008,
            None,
            &[reverse_chaining_format1(&[5], &[&[4]], &[&[6]], &[2])],
        ),
        lookup_with_flags(
            8,
            0,
            None,
            &[reverse_chaining_format1(&[13], &[&[12]], &[&[14]], &[15])],
        ),
        lookup_with_flags(
            8,
            0x0100,
            None,
            &[reverse_chaining_format1(&[17], &[&[16]], &[&[18]], &[19])],
        ),
        reverse_extension_lookup(0, &reverse_chaining_format1(&[20], &[], &[&[21]], &[6])),
        lookup_with_flags(
            8,
            0,
            None,
            &[reverse_chaining_format1(&[22, 23], &[], &[], &[6, 7])],
        ),
    ];
    layout_table(
        &[*b"rclt"],
        &[&[0, 1, 2, 3, 4, 5, 6]],
        &[*b"DFLT", *b"latn"],
        &lookups,
    )
}

fn reverse_gpos_table() -> Vec<u8> {
    let marks = [(24, 10, 50), (25, 10, 50)];
    let bases = (2..=23).map(|glyph| (glyph, 250, 500)).collect::<Vec<_>>();
    let lookups = [lookup_with_flags(
        4,
        0,
        None,
        &[mark_attachment_format1(&marks, &bases)],
    )];
    layout_table(&[*b"mark"], &[&[0]], &[*b"DFLT", *b"latn"], &lookups)
}

struct CursiveRecordSpec {
    glyph: u16,
    entry: Option<(i16, i16)>,
    exit: Option<(i16, i16)>,
}

fn cursive_record(
    glyph: u16,
    entry: Option<(i16, i16)>,
    exit: Option<(i16, i16)>,
) -> CursiveRecordSpec {
    CursiveRecordSpec { glyph, entry, exit }
}

fn cursive_format1(records: &[CursiveRecordSpec]) -> Vec<u8> {
    let coverage = coverage_list(
        &records
            .iter()
            .map(|record| record.glyph)
            .collect::<Vec<_>>(),
    );
    let coverage_offset = 6 + 4 * records.len();
    let anchor_base = coverage_offset + coverage.len();
    let mut anchors = Vec::new();
    let mut offsets = Vec::with_capacity(records.len());
    for record in records {
        let mut entry_offset = 0_u16;
        if let Some((x, y)) = record.entry {
            entry_offset = (anchor_base + anchors.len()) as u16;
            anchors.extend_from_slice(&anchor_format1(x, y));
        }
        let mut exit_offset = 0_u16;
        if let Some((x, y)) = record.exit {
            exit_offset = (anchor_base + anchors.len()) as u16;
            anchors.extend_from_slice(&anchor_format1(x, y));
        }
        offsets.push((entry_offset, exit_offset));
    }
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, coverage_offset as u16);
    push_u16(&mut data, records.len() as u16);
    for (entry_offset, exit_offset) in offsets {
        push_u16(&mut data, entry_offset);
        push_u16(&mut data, exit_offset);
    }
    data.extend_from_slice(&coverage);
    data.extend_from_slice(&anchors);
    data
}

fn cursive_extension(subtable: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 3);
    push_u32(&mut data, 8);
    data.extend_from_slice(subtable);
    data
}

fn cursive_gdef_table() -> Vec<u8> {
    let glyph_classes = class_def_format2(&[(2, 10, 1), (11, 11, 3)]);
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 2);
    push_u16(&mut data, 14);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    data.extend_from_slice(&glyph_classes);
    data
}

fn cursive_gpos_table() -> Vec<u8> {
    let first = cursive_format1(&[
        cursive_record(2, Some((100, 50)), Some((430, 180))),
        cursive_record(3, Some((90, 110)), Some((410, 60))),
        cursive_record(4, Some((70, 20)), Some((390, 130))),
        cursive_record(5, Some((60, 90)), None),
        cursive_record(6, None, Some((350, 40))),
    ]);
    let right_to_left = cursive_format1(&[
        cursive_record(7, Some((120, 200)), Some((420, 60))),
        cursive_record(8, Some((80, 40)), Some((390, 160))),
    ]);
    let ignores_marks = cursive_format1(&[
        cursive_record(9, Some((110, 30)), Some((430, 150))),
        cursive_record(10, Some((60, 150)), None),
    ]);
    let marks = [(11, 0, 0)];
    let bases = (2..=10).map(|glyph| (glyph, 250, 500)).collect::<Vec<_>>();
    let lookups = [
        lookup_with_flags(3, 0, None, &[first]),
        lookup_with_flags(3, 0x0001, None, &[right_to_left]),
        lookup_with_flags(9, 0x0008, None, &[cursive_extension(&ignores_marks)]),
        lookup_with_flags(4, 0, None, &[mark_attachment_format1(&marks, &bases)]),
    ];
    layout_table(
        &[*b"curs", *b"mark"],
        &[&[0, 1, 2], &[3]],
        &[*b"DFLT", *b"latn"],
        &lookups,
    )
}

pub fn build_cursive_font() -> Vec<u8> {
    const GLYPH_COUNT: u16 = 12;
    let advances: [u16; 12] = [500, 250, 500, 510, 520, 530, 540, 580, 590, 600, 610, 0];
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5F0F_3CF5);
    put_u16(&mut head, 16, 0x000B);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 500), (42, 700)] {
        put_i16(&mut head, offset, value);
    }
    put_u16(&mut head, 46, 8);
    put_i16(&mut head, 48, 2);
    put_i16(&mut head, 50, 1);
    tables.insert(*b"head", head);
    let mut hhea = vec![0_u8; 36];
    put_u32(&mut hhea, 0, 0x0001_0000);
    put_i16(&mut hhea, 4, 800);
    put_i16(&mut hhea, 6, -200);
    put_i16(&mut hhea, 8, 25);
    put_u16(&mut hhea, 10, 600);
    put_i16(&mut hhea, 12, 100);
    put_i16(&mut hhea, 14, 50);
    put_i16(&mut hhea, 16, 550);
    put_i16(&mut hhea, 18, 1);
    put_i16(&mut hhea, 20, 0);
    put_i16(&mut hhea, 22, 0);
    put_i16(&mut hhea, 34, GLYPH_COUNT as i16);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, GLYPH_COUNT);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 0);
    put_u16(&mut maxp, 12, 0);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for advance in advances {
        push_u16(&mut hmtx, advance);
        push_i16(&mut hmtx, 100);
    }
    tables.insert(*b"hmtx", hmtx);
    let mut post = vec![0_u8; 32];
    put_u32(&mut post, 0, 0x0003_0000);
    put_i16(&mut post, 8, -100);
    put_i16(&mut post, 10, 50);
    tables.insert(*b"post", post);
    let mut os2 = vec![0_u8; 96];
    put_u16(&mut os2, 0, 4);
    put_u16(&mut os2, 8, 0);
    for (offset, value) in [
        (10, 650_i16),
        (12, 600),
        (14, 0),
        (16, 75),
        (18, 650),
        (20, 600),
        (22, 0),
        (24, 350),
        (26, 50),
        (28, 300),
        (68, 800),
        (70, -200),
        (72, 25),
        (86, 500),
        (88, 700),
    ] {
        put_i16(&mut os2, offset, value);
    }
    put_u16(&mut os2, 74, 900);
    put_u16(&mut os2, 76, 250);
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"name", name_table());
    tables.insert(
        *b"cmap",
        cmap_table_entries(&[
            (0x0020, 1),
            (0x0041, 2),
            (0x0042, 3),
            (0x0043, 4),
            (0x0044, 5),
            (0x0045, 6),
            (0x0055, 7),
            (0x0056, 8),
            (0x0057, 9),
            (0x0058, 10),
            (0x0301, 11),
        ]),
    );
    let glyph = simple_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    push_u32(&mut loca, 0);
    for _ in 0..GLYPH_COUNT {
        glyf.extend_from_slice(&glyph);
        push_u32(&mut loca, glyf.len() as u32);
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"GDEF", cursive_gdef_table());
    tables.insert(*b"GPOS", cursive_gpos_table());

    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    push_u32(&mut output, 0x0001_0000);
    push_u16(&mut output, count);
    push_u16(&mut output, search_range);
    push_u16(&mut output, entry_selector);
    push_u16(&mut output, 16 * count - search_range);
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&be32(offset));
        output[record + 12..record + 16].copy_from_slice(&be32(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}

type AnchorOption = Option<(i16, i16)>;
type BaseAnchorList<'a> = &'a [AnchorOption];
type LigatureComponentRow = [AnchorOption; 2];
type LigatureComponentList<'a> = &'a [LigatureComponentRow];
type LigatureRuleList<'a> = &'a [(&'a [u16], u16)];

fn mark_attachment_classes_format1(
    marks: &[(u16, u16, i16, i16)],
    bases: &[(u16, BaseAnchorList<'_>)],
    class_count: usize,
) -> Vec<u8> {
    let mut mark_array = Vec::new();
    push_u16(&mut mark_array, marks.len() as u16);
    let mark_header = 2 + 4 * marks.len();
    for (index, &(_, class, _, _)) in marks.iter().enumerate() {
        push_u16(&mut mark_array, class);
        push_u16(&mut mark_array, (mark_header + index * 6) as u16);
    }
    for &(_, _, x, y) in marks {
        mark_array.extend_from_slice(&anchor_format1(x, y));
    }
    let mut base_array = Vec::new();
    push_u16(&mut base_array, bases.len() as u16);
    let base_header = 2 + bases.len() * class_count * 2;
    let mut base_anchors = Vec::new();
    let mut base_offsets = Vec::new();
    for &(_, anchors) in bases {
        let mut row = Vec::with_capacity(class_count);
        for class in 0..class_count {
            if let Some((x, y)) = anchors.get(class).copied().flatten() {
                row.push((base_header + base_anchors.len()) as u16);
                base_anchors.extend_from_slice(&anchor_format1(x, y));
            } else {
                row.push(0);
            }
        }
        base_offsets.push(row);
    }
    for row in base_offsets {
        for offset in row {
            push_u16(&mut base_array, offset);
        }
    }
    base_array.extend_from_slice(&base_anchors);
    let mark_glyphs = marks
        .iter()
        .map(|&(glyph, _, _, _)| glyph)
        .collect::<Vec<_>>();
    let base_glyphs = bases.iter().map(|&(glyph, _)| glyph).collect::<Vec<_>>();
    let mark_coverage = coverage_list(&mark_glyphs);
    let base_coverage = coverage_list(&base_glyphs);
    let mark_coverage_offset = 12_usize;
    let base_coverage_offset = mark_coverage_offset + mark_coverage.len();
    let mark_array_offset = base_coverage_offset + base_coverage.len();
    let base_array_offset = mark_array_offset + mark_array.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, mark_coverage_offset as u16);
    push_u16(&mut data, base_coverage_offset as u16);
    push_u16(&mut data, class_count as u16);
    push_u16(&mut data, mark_array_offset as u16);
    push_u16(&mut data, base_array_offset as u16);
    data.extend_from_slice(&mark_coverage);
    data.extend_from_slice(&base_coverage);
    data.extend_from_slice(&mark_array);
    data.extend_from_slice(&base_array);
    data
}

fn mark_ligature_format1(
    marks: &[(u16, u16, i16, i16)],
    ligatures: &[(u16, LigatureComponentList<'_>)],
) -> Vec<u8> {
    const CLASS_COUNT: usize = 2;
    let mut mark_array = Vec::new();
    push_u16(&mut mark_array, marks.len() as u16);
    let mark_header = 2 + 4 * marks.len();
    for (index, &(_, class, _, _)) in marks.iter().enumerate() {
        assert!(usize::from(class) < CLASS_COUNT);
        push_u16(&mut mark_array, class);
        push_u16(&mut mark_array, (mark_header + index * 6) as u16);
    }
    for &(_, _, x, y) in marks {
        mark_array.extend_from_slice(&anchor_format1(x, y));
    }

    let mut ligature_array = Vec::new();
    push_u16(&mut ligature_array, ligatures.len() as u16);
    let mut attach_offset = 2 + 2 * ligatures.len();
    let mut offsets = Vec::new();
    let mut attaches = Vec::new();
    for &(_, components) in ligatures {
        offsets.push(attach_offset as u16);
        let mut attach = Vec::new();
        push_u16(&mut attach, components.len() as u16);
        let anchors_start = 2 + components.len() * CLASS_COUNT * 2;
        let mut anchors = Vec::new();
        for component in components {
            for &anchor in component {
                if let Some((x, y)) = anchor {
                    push_u16(&mut attach, (anchors_start + anchors.len()) as u16);
                    anchors.extend_from_slice(&anchor_format1(x, y));
                } else {
                    push_u16(&mut attach, 0);
                }
            }
        }
        attach.extend_from_slice(&anchors);
        attach_offset += attach.len();
        attaches.push(attach);
    }
    for offset in offsets {
        push_u16(&mut ligature_array, offset);
    }
    for attach in attaches {
        ligature_array.extend_from_slice(&attach);
    }

    let mark_glyphs = marks
        .iter()
        .map(|&(glyph, _, _, _)| glyph)
        .collect::<Vec<_>>();
    let ligature_glyphs = ligatures
        .iter()
        .map(|&(glyph, _)| glyph)
        .collect::<Vec<_>>();
    let mark_coverage = coverage_list(&mark_glyphs);
    let ligature_coverage = coverage_list(&ligature_glyphs);
    let mark_coverage_offset = 12_usize;
    let ligature_coverage_offset = mark_coverage_offset + mark_coverage.len();
    let mark_array_offset = ligature_coverage_offset + ligature_coverage.len();
    let ligature_array_offset = mark_array_offset + mark_array.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, mark_coverage_offset as u16);
    push_u16(&mut data, ligature_coverage_offset as u16);
    push_u16(&mut data, CLASS_COUNT as u16);
    push_u16(&mut data, mark_array_offset as u16);
    push_u16(&mut data, ligature_array_offset as u16);
    data.extend_from_slice(&mark_coverage);
    data.extend_from_slice(&ligature_coverage);
    data.extend_from_slice(&mark_array);
    data.extend_from_slice(&ligature_array);
    data
}

fn ligature_subst_format1(sets: &[(u16, LigatureRuleList<'_>)]) -> Vec<u8> {
    let first_glyphs = sets.iter().map(|&(glyph, _)| glyph).collect::<Vec<_>>();
    let coverage = coverage_list(&first_glyphs);
    let mut set_blobs = Vec::new();
    for &(_, rules) in sets {
        let mut set = Vec::new();
        push_u16(&mut set, rules.len() as u16);
        let mut offset = 2 + 2 * rules.len();
        let mut rule_offsets = Vec::new();
        let mut rule_blobs = Vec::new();
        for &(components, output) in rules {
            rule_offsets.push(offset as u16);
            let mut rule = Vec::new();
            push_u16(&mut rule, output);
            push_u16(&mut rule, (components.len() + 1) as u16);
            for &component in components {
                push_u16(&mut rule, component);
            }
            offset += rule.len();
            rule_blobs.push(rule);
        }
        for rule_offset in rule_offsets {
            push_u16(&mut set, rule_offset);
        }
        for blob in rule_blobs {
            set.extend_from_slice(&blob);
        }
        set_blobs.push(set);
    }
    let header_size = 6 + 2 * sets.len();
    let coverage_offset = header_size;
    let mut set_offset = coverage_offset + coverage.len();
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, coverage_offset as u16);
    push_u16(&mut data, sets.len() as u16);
    for blob in &set_blobs {
        push_u16(&mut data, set_offset as u16);
        set_offset += blob.len();
    }
    data.extend_from_slice(&coverage);
    for blob in &set_blobs {
        data.extend_from_slice(blob);
    }
    data
}

fn mark_ligature_extension(subtable: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 5);
    push_u32(&mut data, 8);
    data.extend_from_slice(subtable);
    data
}

fn mark_ligature_gdef_table() -> Vec<u8> {
    let glyph_classes = class_def_format2(&[(2, 6, 1), (7, 8, 3), (9, 12, 2)]);
    let mut data = Vec::new();
    push_u16(&mut data, 1);
    push_u16(&mut data, 2);
    push_u16(&mut data, 14);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    push_u16(&mut data, 0);
    data.extend_from_slice(&glyph_classes);
    data
}

fn mark_ligature_gsub_table() -> Vec<u8> {
    let ligatures = ligature_subst_format1(&[
        (2, &[(&[2, 3], 9), (&[2, 4], 11), (&[3], 10)]),
        (5, &[(&[6], 12)]),
    ]);
    let lookups = [lookup_with_flags(4, 0x0008, None, &[ligatures])];
    layout_table(&[*b"liga"], &[&[0]], &[*b"DFLT", *b"latn"], &lookups)
}

fn mark_ligature_gpos_table() -> Vec<u8> {
    let marks = [(7, 0, 50, 20), (8, 1, 70, 30)];
    let base_f = [Some((200, 500)), Some((230, 530))];
    let base_i = [Some((210, 510)), Some((240, 540))];
    let base_l = [Some((220, 520)), Some((250, 550))];
    let base_a = [Some((230, 530)), Some((260, 560))];
    let base_b = [Some((240, 540)), Some((270, 570))];
    let bases = [
        (2, &base_f[..]),
        (3, &base_i[..]),
        (4, &base_l[..]),
        (5, &base_a[..]),
        (6, &base_b[..]),
    ];
    let base_lookup = mark_attachment_classes_format1(&marks, &bases, 2);

    let ffi_components = [
        [Some((100, 500)), Some((130, 530))],
        [Some((420, 520)), Some((450, 550))],
        [Some((700, 540)), Some((730, 570))],
    ];
    let fi_components = [
        [Some((90, 480)), Some((120, 510))],
        [Some((310, 500)), Some((340, 530))],
    ];
    let direct_ligatures = [(9, &ffi_components[..]), (10, &fi_components[..])];
    let direct_ligature_lookup = mark_ligature_format1(&marks, &direct_ligatures);

    let ffl_components = [
        [Some((150, 600)), None],
        [Some((500, 610)), Some((530, 640))],
        [Some((810, 620)), None],
    ];
    let ab_components = [
        [Some((110, 550)), Some((140, 580))],
        [Some((430, 560)), None],
    ];
    let extension_ligatures = [(11, &ffl_components[..]), (12, &ab_components[..])];
    let extension_ligature_lookup =
        mark_ligature_extension(&mark_ligature_format1(&marks, &extension_ligatures));

    let mkmk_lookup =
        mark_attachment_format1(&[(7, 40, 60), (8, 60, 80)], &[(7, 60, 200), (8, 90, 220)]);
    let lookups = [
        lookup_with_flags(4, 0, None, &[base_lookup]),
        lookup_with_flags(5, 0, None, &[direct_ligature_lookup]),
        lookup_with_flags(9, 0, None, &[extension_ligature_lookup]),
        lookup_with_flags(6, 0, None, &[mkmk_lookup]),
    ];
    layout_table(
        &[*b"mark", *b"mkmk"],
        &[&[0, 1, 2], &[3]],
        &[*b"DFLT", *b"latn"],
        &lookups,
    )
}

pub fn build_mark_ligature_font() -> Vec<u8> {
    const GLYPH_COUNT: u16 = 13;
    let advances: [u16; 13] = [
        500, 250, 400, 300, 320, 450, 460, 0, 0, 1100, 700, 1200, 900,
    ];
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5F0F_3CF5);
    put_u16(&mut head, 16, 0x000B);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 500), (42, 700)] {
        put_i16(&mut head, offset, value);
    }
    put_u16(&mut head, 46, 8);
    put_i16(&mut head, 48, 2);
    put_i16(&mut head, 50, 1);
    tables.insert(*b"head", head);
    let mut hhea = vec![0_u8; 36];
    put_u32(&mut hhea, 0, 0x0001_0000);
    put_i16(&mut hhea, 4, 800);
    put_i16(&mut hhea, 6, -200);
    put_i16(&mut hhea, 8, 25);
    put_u16(&mut hhea, 10, 600);
    put_i16(&mut hhea, 12, 100);
    put_i16(&mut hhea, 14, 50);
    put_i16(&mut hhea, 16, 550);
    put_i16(&mut hhea, 18, 1);
    put_i16(&mut hhea, 20, 0);
    put_i16(&mut hhea, 22, 0);
    put_i16(&mut hhea, 34, GLYPH_COUNT as i16);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, GLYPH_COUNT);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 0);
    put_u16(&mut maxp, 12, 0);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for advance in advances {
        push_u16(&mut hmtx, advance);
        push_i16(&mut hmtx, 100);
    }
    tables.insert(*b"hmtx", hmtx);
    let mut post = vec![0_u8; 32];
    put_u32(&mut post, 0, 0x0003_0000);
    put_i16(&mut post, 8, -100);
    put_i16(&mut post, 10, 50);
    tables.insert(*b"post", post);
    let mut os2 = vec![0_u8; 96];
    put_u16(&mut os2, 0, 4);
    put_u16(&mut os2, 8, 0);
    for (offset, value) in [
        (10, 650_i16),
        (12, 600),
        (14, 0),
        (16, 75),
        (18, 650),
        (20, 600),
        (22, 0),
        (24, 350),
        (26, 50),
        (28, 300),
        (68, 800),
        (70, -200),
        (72, 25),
        (86, 500),
        (88, 700),
    ] {
        put_i16(&mut os2, offset, value);
    }
    put_u16(&mut os2, 74, 900);
    put_u16(&mut os2, 76, 250);
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"name", name_table());
    tables.insert(
        *b"cmap",
        cmap_table_entries(&[
            (0x0020, 1),
            (0x0061, 5),
            (0x0062, 6),
            (0x0066, 2),
            (0x0069, 3),
            (0x006C, 4),
            (0x0301, 7),
            (0x0308, 8),
        ]),
    );
    let glyph = simple_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    push_u32(&mut loca, 0);
    for _ in 0..GLYPH_COUNT {
        glyf.extend_from_slice(&glyph);
        push_u32(&mut loca, glyf.len() as u32);
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"GDEF", mark_ligature_gdef_table());
    tables.insert(*b"GSUB", mark_ligature_gsub_table());
    tables.insert(*b"GPOS", mark_ligature_gpos_table());

    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    push_u32(&mut output, 0x0001_0000);
    push_u16(&mut output, count);
    push_u16(&mut output, search_range);
    push_u16(&mut output, entry_selector);
    push_u16(&mut output, 16 * count - search_range);
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&be32(offset));
        output[record + 12..record + 16].copy_from_slice(&be32(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}

pub fn build_reverse_font() -> Vec<u8> {
    const GLYPH_COUNT: u16 = 26;
    let advances: [u16; 26] = [
        500, 250, 500, 510, 520, 530, 540, 550, 560, 570, 580, 590, 600, 610, 620, 630, 640, 650,
        660, 670, 680, 690, 700, 710, 0, 0,
    ];
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5F0F_3CF5);
    put_u16(&mut head, 16, 0x000B);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 500), (42, 700)] {
        put_i16(&mut head, offset, value);
    }
    put_u16(&mut head, 46, 8);
    put_i16(&mut head, 48, 2);
    put_i16(&mut head, 50, 1);
    tables.insert(*b"head", head);
    let mut hhea = vec![0_u8; 36];
    put_u32(&mut hhea, 0, 0x0001_0000);
    put_i16(&mut hhea, 4, 800);
    put_i16(&mut hhea, 6, -200);
    put_i16(&mut hhea, 8, 25);
    put_u16(&mut hhea, 10, 600);
    put_i16(&mut hhea, 12, 100);
    put_i16(&mut hhea, 14, 50);
    put_i16(&mut hhea, 16, 550);
    put_i16(&mut hhea, 18, 1);
    put_i16(&mut hhea, 20, 0);
    put_i16(&mut hhea, 22, 0);
    put_i16(&mut hhea, 34, GLYPH_COUNT as i16);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, GLYPH_COUNT);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 0);
    put_u16(&mut maxp, 12, 0);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for advance in advances {
        push_u16(&mut hmtx, advance);
        push_i16(&mut hmtx, 100);
    }
    tables.insert(*b"hmtx", hmtx);
    let mut post = vec![0_u8; 32];
    put_u32(&mut post, 0, 0x0003_0000);
    put_i16(&mut post, 8, -100);
    put_i16(&mut post, 10, 50);
    tables.insert(*b"post", post);
    let mut os2 = vec![0_u8; 96];
    put_u16(&mut os2, 0, 4);
    put_u16(&mut os2, 8, 0);
    for (offset, value) in [
        (10, 650_i16),
        (12, 600),
        (14, 0),
        (16, 75),
        (18, 650),
        (20, 600),
        (22, 0),
        (24, 350),
        (26, 50),
        (28, 300),
        (68, 800),
        (70, -200),
        (72, 25),
        (86, 500),
        (88, 700),
    ] {
        put_i16(&mut os2, offset, value);
    }
    put_u16(&mut os2, 74, 900);
    put_u16(&mut os2, 76, 250);
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"name", name_table());
    let mut cmap_entries = vec![(0x0020_u32, 1_u16)];
    for offset in 0..22_u32 {
        cmap_entries.push((0x0041 + offset, 2 + offset as u16));
    }
    cmap_entries.push((0x0301, 24));
    cmap_entries.push((0x0308, 25));
    tables.insert(*b"cmap", cmap_table_entries(&cmap_entries));
    let glyph = simple_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    push_u32(&mut loca, 0);
    for _ in 0..GLYPH_COUNT {
        glyf.extend_from_slice(&glyph);
        push_u32(&mut loca, glyf.len() as u32);
    }
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"GDEF", reverse_gdef_table());
    tables.insert(*b"GSUB", reverse_gsub_table());
    tables.insert(*b"GPOS", reverse_gpos_table());

    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    push_u32(&mut output, 0x0001_0000);
    push_u16(&mut output, count);
    push_u16(&mut output, search_range);
    push_u16(&mut output, entry_selector);
    push_u16(&mut output, 16 * count - search_range);
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&be32(offset));
        output[record + 12..record + 16].copy_from_slice(&be32(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}
