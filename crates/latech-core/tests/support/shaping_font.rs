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
