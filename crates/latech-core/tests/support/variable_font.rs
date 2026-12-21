// Synthetic minimal variable TrueType fixture shared by core and PDF tests.

use std::collections::BTreeMap;

fn u16_bytes(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

fn i16_bytes(value: i16) -> [u8; 2] {
    value.to_be_bytes()
}

fn u32_bytes(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

fn i32_bytes(value: i32) -> [u8; 4] {
    value.to_be_bytes()
}

fn fixed(value: f32) -> i32 {
    (value * 65536.0).round() as i32
}

pub fn put_u16(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&u16_bytes(value));
}

fn put_i16(data: &mut [u8], offset: usize, value: i16) {
    data[offset..offset + 2].copy_from_slice(&i16_bytes(value));
}

pub fn put_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&u32_bytes(value));
}

fn name_table() -> Vec<u8> {
    let names = [
        (1, "TestVariable"),
        (2, "Regular"),
        (4, "TestVariable Regular"),
        (6, "TestVariable"),
        (16, "TestVariable"),
        (17, "Regular"),
        (256, "Weight"),
        (257, "Regular"),
        (258, "Bold"),
        (259, "TestVariable-Regular"),
        (260, "TestVariable-Bold"),
        (261, "Heavy"),
        (262, "MediumRange"),
        (263, "LinkedBold"),
        (264, "Display"),
        (265, "Italic"),
        (266, "Legacy"),
        (267, "FallbackOnly"),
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
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(records.len() as u16));
    table.extend_from_slice(&u16_bytes(string_offset));
    for (id, length, offset) in records {
        table.extend_from_slice(&u16_bytes(3));
        table.extend_from_slice(&u16_bytes(1));
        table.extend_from_slice(&u16_bytes(0x0409));
        table.extend_from_slice(&u16_bytes(id));
        table.extend_from_slice(&u16_bytes(length));
        table.extend_from_slice(&u16_bytes(offset));
    }
    table.extend_from_slice(&storage);
    table
}

fn cmap_table() -> Vec<u8> {
    let mut subtable = Vec::new();
    subtable.extend_from_slice(&u16_bytes(4));
    subtable.extend_from_slice(&u16_bytes(40));
    subtable.extend_from_slice(&u16_bytes(0));
    subtable.extend_from_slice(&u16_bytes(6));
    subtable.extend_from_slice(&u16_bytes(4));
    subtable.extend_from_slice(&u16_bytes(1));
    subtable.extend_from_slice(&u16_bytes(2));
    for end in [0x0020_u16, 0x0042, 0xffff] {
        subtable.extend_from_slice(&u16_bytes(end));
    }
    subtable.extend_from_slice(&u16_bytes(0));
    for start in [0x0020_u16, 0x0041, 0xffff] {
        subtable.extend_from_slice(&u16_bytes(start));
    }
    for delta in [0xffe3_u16, 0xffc0, 1] {
        subtable.extend_from_slice(&u16_bytes(delta));
    }
    for offset in [0_u16, 0, 0] {
        subtable.extend_from_slice(&u16_bytes(offset));
    }
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(3));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(12));
    table.extend_from_slice(&subtable);
    table
}

fn simple_glyph() -> Vec<u8> {
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&i16_bytes(1));
    glyph.extend_from_slice(&i16_bytes(100));
    glyph.extend_from_slice(&i16_bytes(0));
    glyph.extend_from_slice(&i16_bytes(500));
    glyph.extend_from_slice(&i16_bytes(700));
    glyph.extend_from_slice(&u16_bytes(3));
    glyph.extend_from_slice(&u16_bytes(0));
    glyph.extend_from_slice(&[1, 1, 1, 1]);
    for delta in [100_i16, 400, 0, -400] {
        glyph.extend_from_slice(&i16_bytes(delta));
    }
    for delta in [0_i16, 0, 700, 0] {
        glyph.extend_from_slice(&i16_bytes(delta));
    }
    glyph
}

fn composite_glyph(use_my_metrics: bool) -> Vec<u8> {
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&i16_bytes(-1));
    glyph.extend_from_slice(&i16_bytes(100));
    glyph.extend_from_slice(&i16_bytes(0));
    glyph.extend_from_slice(&i16_bytes(550));
    glyph.extend_from_slice(&i16_bytes(700));
    let first_flags = 0x0022 | if use_my_metrics { 0x0200 } else { 0 };
    glyph.extend_from_slice(&u16_bytes(first_flags));
    glyph.extend_from_slice(&u16_bytes(1));
    glyph.extend_from_slice(&[0, 0]);
    glyph.extend_from_slice(&u16_bytes(0x0002));
    glyph.extend_from_slice(&u16_bytes(1));
    glyph.extend_from_slice(&[50, 0]);
    glyph
}

fn fvar_table() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(16));
    table.extend_from_slice(&u16_bytes(2));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(20));
    table.extend_from_slice(&u16_bytes(2));
    table.extend_from_slice(&u16_bytes(10));
    table.extend_from_slice(b"wght");
    table.extend_from_slice(&i32_bytes(fixed(100.0)));
    table.extend_from_slice(&i32_bytes(fixed(400.0)));
    table.extend_from_slice(&i32_bytes(fixed(900.0)));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(256));
    for (name_id, coordinate, postscript_id) in [(257, 400.0, 259), (258, 700.0, 260)] {
        table.extend_from_slice(&u16_bytes(name_id));
        table.extend_from_slice(&u16_bytes(0));
        table.extend_from_slice(&i32_bytes(fixed(coordinate)));
        table.extend_from_slice(&u16_bytes(postscript_id));
    }
    table
}

fn gvar_table() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(40));
    table.extend_from_slice(&u16_bytes(4));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(42));
    for offset in [0_u32, 0, 18, 36, 36] {
        table.extend_from_slice(&u32_bytes(offset));
    }
    table.extend_from_slice(&i16_bytes(0x4000));
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(6));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[2, 1, 0, 2]);
    table.extend_from_slice(&[1, 10, 50, 1, 0xec, 40]);
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(6));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[2, 1, 0, 1]);
    table.extend_from_slice(&[1, 10, 0xe2, 1, 20, 40]);
    table
}

fn gvar_table_with_phantom_advances() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(40));
    table.extend_from_slice(&u16_bytes(4));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(42));
    for offset in [0_u32, 0, 24, 48, 48] {
        table.extend_from_slice(&u32_bytes(offset));
    }
    table.extend_from_slice(&i16_bytes(0x4000));
    // Glyph 1 (A): outline points 0 and 2, plus left/right phantom X deltas.
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(10));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[4, 3, 0, 2, 2, 1]);
    table.extend_from_slice(&[3, 10, 50, 0, 50]);
    table.extend_from_slice(&[3, 0xec, 40, 0, 0]);
    // Glyph 2 (B): two components plus left/right phantom X deltas.
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(10));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[4, 3, 0, 1, 1, 1]);
    table.extend_from_slice(&[3, 10, 0xe2, 0, 30]);
    table.extend_from_slice(&[3, 20, 40, 0, 0]);
    table
}

fn gvar_table_with_vertical_phantoms() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(40));
    table.extend_from_slice(&u16_bytes(4));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(42));
    for offset in [0_u32, 0, 18, 36, 36] {
        table.extend_from_slice(&u32_bytes(offset));
    }
    table.extend_from_slice(&i16_bytes(0x4000));
    // Glyph 1 (A): top/bottom phantom Y deltas 41 and -10, zero X deltas.
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(6));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[2, 1, 6, 1]);
    table.extend_from_slice(&[0x81]);
    table.extend_from_slice(&[0x41]);
    table.extend_from_slice(&i16_bytes(41));
    table.extend_from_slice(&i16_bytes(-10));
    // Glyph 2 (B): component pseudo-points 0..1, top/bottom phantom Y deltas
    // 30 and -10 on phantom point numbers 4 and 5.
    table.extend_from_slice(&u16_bytes(0x8001));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(6));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&[2, 1, 4, 1]);
    table.extend_from_slice(&[0x81]);
    table.extend_from_slice(&[0x41]);
    table.extend_from_slice(&i16_bytes(30));
    table.extend_from_slice(&i16_bytes(-10));
    table
}

fn vvar_data(rows: [[i16; 2]; 4]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&u16_bytes(rows.len() as u16));
    data.extend_from_slice(&u16_bytes(2));
    data.extend_from_slice(&u16_bytes(2));
    data.extend_from_slice(&u16_bytes(0));
    data.extend_from_slice(&u16_bytes(1));
    for row in rows {
        for value in row {
            data.extend_from_slice(&i16_bytes(value));
        }
    }
    data
}

fn vvar_table(explicit_advance_map: bool, include_side_bearing_maps: bool) -> Vec<u8> {
    let mut dataset = Vec::new();
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u32_bytes(0));
    dataset.extend_from_slice(&u16_bytes(3));
    for _ in 0..3 {
        dataset.extend_from_slice(&u32_bytes(0));
    }
    let region_list_offset = dataset.len() as u32;
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u16_bytes(2));
    for (start, peak, end) in [(0.0_f32, 1.0_f32, 1.0_f32), (-1.0, -1.0, 0.0)] {
        dataset.extend_from_slice(&i16_bytes((start * 16384.0) as i16));
        dataset.extend_from_slice(&i16_bytes((peak * 16384.0) as i16));
        dataset.extend_from_slice(&i16_bytes((end * 16384.0) as i16));
    }
    let data0_offset = dataset.len() as u32;
    dataset.extend_from_slice(&vvar_data([[0, 0], [125, -60], [-125, 40], [-700, 0]]));
    let data1_offset = dataset.len() as u32;
    dataset.extend_from_slice(&vvar_data([[0, 0], [41, -21], [-31, 11], [5, -5]]));
    let data2_offset = dataset.len() as u32;
    dataset.extend_from_slice(&vvar_data([[10, 0], [21, -11], [15, -5], [-50, 10]]));
    put_u32(&mut dataset, 2, region_list_offset);
    put_u32(&mut dataset, 8, data0_offset);
    put_u32(&mut dataset, 12, data1_offset);
    put_u32(&mut dataset, 16, data2_offset);

    let mut table = vec![0_u8; 24];
    put_u16(&mut table, 0, 1);
    put_u16(&mut table, 2, 0);
    let advance_map_offset = if explicit_advance_map {
        let offset = table.len() as u32;
        table.extend_from_slice(&[0, 0x01, 0, 4, 0, 1, 2, 3]);
        offset
    } else {
        0
    };
    let (tsb_map_offset, bsb_map_offset) = if include_side_bearing_maps {
        let tsb = table.len() as u32;
        table.extend_from_slice(&[0, 0x01, 0, 4, 4, 5, 6, 7]);
        let bsb = table.len() as u32;
        table.extend_from_slice(&[0, 0x01, 0, 4, 8, 9, 10, 11]);
        (tsb, bsb)
    } else {
        (0, 0)
    };
    let store_offset = table.len() as u32;
    table.extend_from_slice(&dataset);
    put_u32(&mut table, 4, store_offset);
    put_u32(&mut table, 8, advance_map_offset);
    put_u32(&mut table, 12, tsb_map_offset);
    put_u32(&mut table, 16, bsb_map_offset);
    put_u32(&mut table, 20, 0);
    table
}

#[derive(Clone, Copy)]
enum GvarKind {
    Default,
    PhantomAdvances,
    VerticalPhantoms,
}

fn hvar_table(include_lsb_map: bool, include_rsb_map: bool) -> Vec<u8> {
    let mut dataset = Vec::new();
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u32_bytes(0));
    dataset.extend_from_slice(&u16_bytes(3));
    for _ in 0..3 {
        dataset.extend_from_slice(&u32_bytes(0));
    }
    let region_list_offset = dataset.len() as u32;
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u16_bytes(2));
    for (start, peak, end) in [(0.0_f32, 1.0_f32, 1.0_f32), (-1.0, -1.0, 0.0)] {
        dataset.extend_from_slice(&i16_bytes((start * 16384.0) as i16));
        dataset.extend_from_slice(&i16_bytes((peak * 16384.0) as i16));
        dataset.extend_from_slice(&i16_bytes((end * 16384.0) as i16));
    }
    let push_rows = |dataset: &mut Vec<u8>, rows: [[i16; 2]; 4]| {
        dataset.extend_from_slice(&u16_bytes(rows.len() as u16));
        dataset.extend_from_slice(&u16_bytes(2));
        dataset.extend_from_slice(&u16_bytes(2));
        dataset.extend_from_slice(&u16_bytes(0));
        dataset.extend_from_slice(&u16_bytes(1));
        for row in rows {
            for value in row {
                dataset.extend_from_slice(&i16_bytes(value));
            }
        }
    };
    let advance_offset = dataset.len() as u32;
    dataset.extend_from_slice(&u16_bytes(4));
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u16_bytes(1));
    dataset.extend_from_slice(&u16_bytes(0));
    for delta in [0_i16, -100, -50, 0] {
        dataset.extend_from_slice(&i16_bytes(delta));
    }
    let lsb_offset = dataset.len() as u32;
    push_rows(&mut dataset, [[0, 0], [125, -60], [-31, 11], [5, -5]]);
    let rsb_offset = dataset.len() as u32;
    push_rows(&mut dataset, [[0, 0], [41, -21], [-11, 15], [9, -4]]);
    put_u32(&mut dataset, 2, region_list_offset);
    put_u32(&mut dataset, 8, advance_offset);
    put_u32(&mut dataset, 12, lsb_offset);
    put_u32(&mut dataset, 16, rsb_offset);

    let mut table = vec![0_u8; 20];
    put_u16(&mut table, 0, 1);
    put_u16(&mut table, 2, 0);
    let lsb_map_offset = if include_lsb_map {
        let offset = table.len() as u32;
        table.extend_from_slice(&[0, 0x3f, 0, 4]);
        for inner in 0..4_u32 {
            table.extend_from_slice(&((1_u32 << 16) | inner).to_be_bytes());
        }
        offset
    } else {
        0
    };
    let rsb_map_offset = if include_rsb_map {
        let offset = table.len() as u32;
        table.extend_from_slice(&[0, 0x3f, 0, 4]);
        for inner in 0..4_u32 {
            table.extend_from_slice(&((2_u32 << 16) | inner).to_be_bytes());
        }
        offset
    } else {
        0
    };
    let store_offset = table.len() as u32;
    table.extend_from_slice(&dataset);
    put_u32(&mut table, 4, store_offset);
    put_u32(&mut table, 8, 0);
    put_u32(&mut table, 12, lsb_map_offset);
    put_u32(&mut table, 16, rsb_map_offset);
    table
}

fn vhea_table() -> Vec<u8> {
    let mut table = vec![0_u8; 36];
    put_u32(&mut table, 0, 0x0001_0000);
    put_i16(&mut table, 4, 900);
    put_i16(&mut table, 6, -300);
    put_i16(&mut table, 8, 50);
    put_i16(&mut table, 10, 1000);
    put_i16(&mut table, 16, 900);
    put_i16(&mut table, 18, 1);
    put_i16(&mut table, 20, 0);
    put_i16(&mut table, 22, 5);
    put_u16(&mut table, 34, 4);
    table
}

fn vmtx_table() -> Vec<u8> {
    let mut table = Vec::new();
    for (advance, bearing) in [(1000_u16, 0_i16), (1000, 100), (1000, 100), (500, 0)] {
        table.extend_from_slice(&u16_bytes(advance));
        table.extend_from_slice(&i16_bytes(bearing));
    }
    table
}

fn gasp_table() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(3));
    for (max_ppem, behavior) in [(10_u16, 1_u16), (20, 7), (0xffff, 15)] {
        table.extend_from_slice(&u16_bytes(max_ppem));
        table.extend_from_slice(&u16_bytes(behavior));
    }
    table
}

fn mvar_table(include_vertical: bool) -> Vec<u8> {
    let mut records = vec![
        (*b"cpht", 40_i16),
        (*b"hcla", 30),
        (*b"hcld", 10),
        (*b"hcof", -3),
        (*b"hcrn", 1),
        (*b"hcrs", 2),
        (*b"hdsc", -50),
        (*b"hlgp", 20),
        (*b"hasc", 100),
        (*b"sbxo", -5),
        (*b"sbxs", 10),
        (*b"sbys", 20),
        (*b"sbyo", 15),
        (*b"spxo", -6),
        (*b"spxs", 12),
        (*b"spys", 22),
        (*b"spyo", 16),
        (*b"stro", 25),
        (*b"strs", 10),
        (*b"undo", -13),
        (*b"unds", 5),
        (*b"xhgt", 31),
    ];
    if include_vertical {
        records.extend([
            (*b"gsp0", 4),
            (*b"gsp1", 7),
            (*b"vasc", 60),
            (*b"vdsc", -30),
            (*b"vcof", -4),
            (*b"vcrn", 1),
            (*b"vcrs", 2),
            (*b"vlgp", 20),
        ]);
    }
    records.sort_by_key(|(tag, _)| *tag);
    let store_offset = 12 + records.len() * 8;
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(records.len() as u16));
    table.extend_from_slice(&u16_bytes(store_offset as u16));
    for (index, (tag, _)) in records.iter().enumerate() {
        table.extend_from_slice(tag);
        table.extend_from_slice(&u16_bytes(0));
        table.extend_from_slice(&u16_bytes(index as u16));
    }
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(12));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u32_bytes(22));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&i16_bytes(0));
    table.extend_from_slice(&i16_bytes(0x4000));
    table.extend_from_slice(&i16_bytes(0x4000));
    table.extend_from_slice(&u16_bytes(records.len() as u16));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    for (_, delta) in records {
        table.extend_from_slice(&i16_bytes(delta));
    }
    table
}

fn cvt_table() -> Vec<u8> {
    let mut table = Vec::new();
    for value in [100_i16, 0, -50, 300, 25, -10, 40, 55] {
        table.extend_from_slice(&i16_bytes(value));
    }
    table
}

fn cvar_table() -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(1));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(0x8004));
    table.extend_from_slice(&u16_bytes(36));
    // Tuple 0: positive peak, private repeated points.
    table.extend_from_slice(&u16_bytes(11));
    table.extend_from_slice(&u16_bytes(0xa000));
    table.extend_from_slice(&i16_bytes(0x4000));
    // Tuple 1: negative peak, shared points.
    table.extend_from_slice(&u16_bytes(4));
    table.extend_from_slice(&u16_bytes(0x8000));
    table.extend_from_slice(&i16_bytes(-0x4000));
    // Tuple 2: intermediate region 0..0.5..1, shared points.
    table.extend_from_slice(&u16_bytes(4));
    table.extend_from_slice(&u16_bytes(0xc000));
    table.extend_from_slice(&i16_bytes(0x2000));
    table.extend_from_slice(&i16_bytes(0));
    table.extend_from_slice(&i16_bytes(0x4000));
    // Tuple 3: positive peak, private all-points zero count.
    table.extend_from_slice(&u16_bytes(10));
    table.extend_from_slice(&u16_bytes(0xa000));
    table.extend_from_slice(&i16_bytes(0x4000));
    debug_assert_eq!(table.len(), 36);
    table.extend_from_slice(&[3, 2, 1, 2, 3]);
    table.extend_from_slice(&[4, 3, 0, 2, 3, 0, 3, 10, 20, 5, 7]);
    table.extend_from_slice(&[2, 0xf1, 0xfb, 8]);
    table.extend_from_slice(&[2, 4, 6, 0xf8]);
    table.extend_from_slice(&[0, 7, 1, 0, 0, 1, 0, 0, 0, 0]);
    table
}

pub fn build_font(include_hvar: bool, side_bearing_map: bool) -> Vec<u8> {
    build_font_with_mvar(include_hvar, side_bearing_map, false)
}

pub fn build_font_with_mvar(
    include_hvar: bool,
    side_bearing_map: bool,
    include_mvar: bool,
) -> Vec<u8> {
    build_font_internal(include_hvar, side_bearing_map, include_mvar, false)
}

pub fn build_font_with_vertical_mvar(include_hvar: bool, include_mvar: bool) -> Vec<u8> {
    build_font_internal(include_hvar, false, include_mvar, true)
}

pub fn build_font_with_hvar_side_bearing_maps(
    include_lsb_map: bool,
    include_rsb_map: bool,
) -> Vec<u8> {
    build_font_with_options(
        true,
        (include_lsb_map, include_rsb_map),
        false,
        false,
        GvarKind::Default,
        false,
        false,
        None,
        None,
        false,
    )
}

pub fn build_font_with_phantom_advances(include_hvar: bool, use_my_metrics: bool) -> Vec<u8> {
    build_font_with_options(
        include_hvar,
        (false, false),
        false,
        false,
        GvarKind::PhantomAdvances,
        use_my_metrics,
        false,
        None,
        None,
        false,
    )
}

pub fn build_font_with_vvar(
    explicit_advance_map: bool,
    include_side_bearing_maps: bool,
) -> Vec<u8> {
    build_font_with_options(
        false,
        (false, false),
        false,
        true,
        GvarKind::Default,
        false,
        false,
        None,
        Some((explicit_advance_map, include_side_bearing_maps)),
        false,
    )
}

pub fn build_font_with_vertical_phantoms(use_my_metrics: bool) -> Vec<u8> {
    build_font_with_options(
        false,
        (false, false),
        false,
        true,
        GvarKind::VerticalPhantoms,
        use_my_metrics,
        false,
        None,
        None,
        false,
    )
}

pub fn build_font_with_stat(include_hvar: bool) -> Vec<u8> {
    build_font_with_options(
        include_hvar,
        (false, false),
        false,
        false,
        GvarKind::Default,
        false,
        true,
        None,
        None,
        false,
    )
}

pub fn build_font_with_avar2(include_hvar: bool, explicit_map: bool) -> Vec<u8> {
    build_font_with_options(
        include_hvar,
        (false, false),
        false,
        false,
        GvarKind::Default,
        false,
        false,
        Some(explicit_map),
        None,
        false,
    )
}

pub fn build_font_with_cvar(include_hvar: bool) -> Vec<u8> {
    build_font_with_options(
        include_hvar,
        (false, false),
        false,
        false,
        GvarKind::Default,
        false,
        false,
        None,
        None,
        true,
    )
}

fn avar2_table(explicit_map: bool) -> Vec<u8> {
    let mut table = Vec::new();
    table.extend_from_slice(&u16_bytes(2));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(0));
    table.extend_from_slice(&u16_bytes(1));
    let segments = [(-1.0_f32, -1.0_f32), (0.0, 0.0), (0.5, 0.25), (1.0, 1.0)];
    table.extend_from_slice(&u16_bytes(segments.len() as u16));
    for (from, to) in segments {
        table.extend_from_slice(&i16_bytes((from * 16384.0) as i16));
        table.extend_from_slice(&i16_bytes((to * 16384.0) as i16));
    }
    let tail_offset = table.len();
    table.extend_from_slice(&u32_bytes(0));
    table.extend_from_slice(&u32_bytes(0));
    let index_map_offset = if explicit_map {
        let offset = table.len() as u32;
        table.extend_from_slice(&[0, 0]);
        table.extend_from_slice(&u16_bytes(1));
        table.push(2);
        Some(offset)
    } else {
        None
    };
    let store_offset = table.len() as u32;
    let mut region_list = Vec::new();
    region_list.extend_from_slice(&u16_bytes(1));
    region_list.extend_from_slice(&u16_bytes(2));
    for (start, peak, end) in [(0.0_f32, 1.0_f32, 1.0_f32), (-1.0, -1.0, 0.0)] {
        region_list.extend_from_slice(&i16_bytes((start * 16384.0) as i16));
        region_list.extend_from_slice(&i16_bytes((peak * 16384.0) as i16));
        region_list.extend_from_slice(&i16_bytes((end * 16384.0) as i16));
    }
    let mut data0 = Vec::new();
    data0.extend_from_slice(&u16_bytes(1));
    data0.extend_from_slice(&u16_bytes(2));
    data0.extend_from_slice(&u16_bytes(2));
    data0.extend_from_slice(&u16_bytes(0));
    data0.extend_from_slice(&u16_bytes(1));
    data0.extend_from_slice(&i16_bytes(0));
    data0.extend_from_slice(&i16_bytes(0));
    let mut data1 = data0.clone();
    let delta_offset = data1.len() - 4;
    put_i16(&mut data1, delta_offset, -4096);
    put_i16(&mut data1, delta_offset + 2, 2048);
    let header_size = 16_usize;
    let region_list_offset = header_size as u32;
    let data0_offset = (header_size + region_list.len()) as u32;
    let data1_offset = data0_offset + data0.len() as u32;
    let mut store = Vec::new();
    store.extend_from_slice(&u16_bytes(1));
    store.extend_from_slice(&u32_bytes(region_list_offset));
    store.extend_from_slice(&u16_bytes(2));
    store.extend_from_slice(&u32_bytes(data0_offset));
    store.extend_from_slice(&u32_bytes(data1_offset));
    store.extend_from_slice(&region_list);
    store.extend_from_slice(&data0);
    store.extend_from_slice(&data1);
    table.extend_from_slice(&store);
    put_u32(&mut table, tail_offset, index_map_offset.unwrap_or(0));
    put_u32(&mut table, tail_offset + 4, store_offset);
    table
}

pub fn stat_table() -> Vec<u8> {
    let axes = [(b"wght", 256_u16, 0_u16), (b"ital", 265, 1)];
    let values: Vec<Vec<u8>> = vec![
        stat_value_format1(0, 0, 261, 700.0),
        stat_value_format2(0, 0, 262, 500.0, 400.0, 600.0),
        stat_value_format3(0, 0, 263, 900.0, 700.0),
        stat_value_format4(0, 264, &[(0, 650.0), (1, 1.0)]),
        stat_value_format1(0, 1, 266, 100.0),
        stat_value_format1(1, 0, 265, 1.0),
        stat_value_format1(0, 2, 257, 400.0),
        stat_value_format1(0, 0, 258, 700.0),
    ];
    let header_size = 20_usize;
    let axes_offset = header_size;
    let offsets_offset = axes_offset + axes.len() * 8;
    let mut table = Vec::new();
    table.extend_from_slice(&u32_bytes(0x0001_0002));
    table.extend_from_slice(&u16_bytes(8));
    table.extend_from_slice(&u16_bytes(axes.len() as u16));
    table.extend_from_slice(&u32_bytes(axes_offset as u32));
    table.extend_from_slice(&u16_bytes(values.len() as u16));
    table.extend_from_slice(&u32_bytes(offsets_offset as u32));
    table.extend_from_slice(&u16_bytes(267));
    for (tag, name_id, ordering) in axes {
        table.extend_from_slice(tag);
        table.extend_from_slice(&u16_bytes(name_id));
        table.extend_from_slice(&u16_bytes(ordering));
    }
    let mut offset = values.len() * 2;
    for value in &values {
        table.extend_from_slice(&u16_bytes(offset as u16));
        offset += value.len();
    }
    for value in &values {
        table.extend_from_slice(value);
    }
    debug_assert_eq!(table.len(), offsets_offset + offset);
    table
}

fn stat_value_format1(axis_index: u16, flags: u16, name_id: u16, value: f32) -> Vec<u8> {
    let mut value_table = Vec::new();
    value_table.extend_from_slice(&u16_bytes(1));
    value_table.extend_from_slice(&u16_bytes(axis_index));
    value_table.extend_from_slice(&u16_bytes(flags));
    value_table.extend_from_slice(&u16_bytes(name_id));
    value_table.extend_from_slice(&i32_bytes(fixed(value)));
    value_table
}

fn stat_value_format2(
    axis_index: u16,
    flags: u16,
    name_id: u16,
    nominal: f32,
    minimum: f32,
    maximum: f32,
) -> Vec<u8> {
    let mut value_table = Vec::new();
    value_table.extend_from_slice(&u16_bytes(2));
    value_table.extend_from_slice(&u16_bytes(axis_index));
    value_table.extend_from_slice(&u16_bytes(flags));
    value_table.extend_from_slice(&u16_bytes(name_id));
    value_table.extend_from_slice(&i32_bytes(fixed(nominal)));
    value_table.extend_from_slice(&i32_bytes(fixed(minimum)));
    value_table.extend_from_slice(&i32_bytes(fixed(maximum)));
    value_table
}

fn stat_value_format3(
    axis_index: u16,
    flags: u16,
    name_id: u16,
    value: f32,
    linked: f32,
) -> Vec<u8> {
    let mut value_table = Vec::new();
    value_table.extend_from_slice(&u16_bytes(3));
    value_table.extend_from_slice(&u16_bytes(axis_index));
    value_table.extend_from_slice(&u16_bytes(flags));
    value_table.extend_from_slice(&u16_bytes(name_id));
    value_table.extend_from_slice(&i32_bytes(fixed(value)));
    value_table.extend_from_slice(&i32_bytes(fixed(linked)));
    value_table
}

fn stat_value_format4(flags: u16, name_id: u16, axes: &[(u16, f32)]) -> Vec<u8> {
    let mut value_table = Vec::new();
    value_table.extend_from_slice(&u16_bytes(4));
    value_table.extend_from_slice(&u16_bytes(axes.len() as u16));
    value_table.extend_from_slice(&u16_bytes(flags));
    value_table.extend_from_slice(&u16_bytes(name_id));
    for &(axis_index, value) in axes {
        value_table.extend_from_slice(&u16_bytes(axis_index));
        value_table.extend_from_slice(&i32_bytes(fixed(value)));
    }
    value_table
}

fn build_font_internal(
    include_hvar: bool,
    side_bearing_map: bool,
    include_mvar: bool,
    include_vertical: bool,
) -> Vec<u8> {
    build_font_with_options(
        include_hvar,
        (side_bearing_map, side_bearing_map),
        include_mvar,
        include_vertical,
        GvarKind::Default,
        false,
        false,
        None,
        None,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_font_with_options(
    include_hvar: bool,
    hvar_side_bearing_maps: (bool, bool),
    include_mvar: bool,
    include_vertical: bool,
    gvar: GvarKind,
    use_my_metrics: bool,
    include_stat: bool,
    include_avar2: Option<bool>,
    include_vvar: Option<(bool, bool)>,
    include_cvar: bool,
) -> Vec<u8> {
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = vec![0_u8; 54];
    put_u32(&mut head, 0, 0x0001_0000);
    put_u32(&mut head, 12, 0x5f0f_3cf5);
    put_u16(&mut head, 16, 0x000b);
    put_u16(&mut head, 18, 1000);
    for (offset, value) in [(36, 100_i16), (38, 0), (40, 550), (42, 700)] {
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
    put_i16(&mut hhea, 34, 4);
    tables.insert(*b"hhea", hhea);
    let mut maxp = vec![0_u8; 32];
    put_u32(&mut maxp, 0, 0x0001_0000);
    put_u16(&mut maxp, 4, 4);
    put_u16(&mut maxp, 6, 4);
    put_u16(&mut maxp, 8, 1);
    put_u16(&mut maxp, 10, 8);
    put_u16(&mut maxp, 12, 2);
    put_u16(&mut maxp, 14, 2);
    tables.insert(*b"maxp", maxp);
    let mut hmtx = Vec::new();
    for (advance, lsb) in [(500_u16, 0_i16), (600, 100), (600, 100), (300, 0)] {
        hmtx.extend_from_slice(&u16_bytes(advance));
        hmtx.extend_from_slice(&i16_bytes(lsb));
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
    let simple = simple_glyph();
    let composite = composite_glyph(use_my_metrics);
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    loca.extend_from_slice(&u32_bytes(0));
    loca.extend_from_slice(&u32_bytes(0));
    glyf.extend_from_slice(&simple);
    loca.extend_from_slice(&u32_bytes(glyf.len() as u32));
    glyf.extend_from_slice(&composite);
    loca.extend_from_slice(&u32_bytes(glyf.len() as u32));
    loca.extend_from_slice(&u32_bytes(glyf.len() as u32));
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"loca", loca);
    tables.insert(*b"fvar", fvar_table());
    tables.insert(
        *b"gvar",
        match gvar {
            GvarKind::Default => gvar_table(),
            GvarKind::PhantomAdvances => gvar_table_with_phantom_advances(),
            GvarKind::VerticalPhantoms => gvar_table_with_vertical_phantoms(),
        },
    );
    if include_hvar {
        tables.insert(
            *b"HVAR",
            hvar_table(hvar_side_bearing_maps.0, hvar_side_bearing_maps.1),
        );
    }
    if let Some((explicit_advance_map, include_side_bearing_maps)) = include_vvar {
        tables.insert(
            *b"VVAR",
            vvar_table(explicit_advance_map, include_side_bearing_maps),
        );
    }
    if include_vertical {
        tables.insert(*b"vhea", vhea_table());
        tables.insert(*b"vmtx", vmtx_table());
        tables.insert(*b"gasp", gasp_table());
    }
    if include_mvar {
        tables.insert(*b"MVAR", mvar_table(include_vertical));
    }
    if include_stat {
        tables.insert(*b"STAT", stat_table());
    }
    if let Some(explicit_map) = include_avar2 {
        tables.insert(*b"avar", avar2_table(explicit_map));
    }
    if include_cvar {
        tables.insert(*b"cvt ", cvt_table());
        tables.insert(*b"cvar", cvar_table());
    }
    let count = tables.len() as u16;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut output = Vec::new();
    output.extend_from_slice(&u32_bytes(0x0001_0000));
    output.extend_from_slice(&u16_bytes(count));
    output.extend_from_slice(&u16_bytes(search_range));
    output.extend_from_slice(&u16_bytes(entry_selector));
    output.extend_from_slice(&u16_bytes(16 * count - search_range));
    let directory_size = 12 + 16 * tables.len();
    output.resize(directory_size, 0);
    for (index, (tag, data)) in tables.iter().enumerate() {
        let offset = output.len() as u32;
        let record = 12 + 16 * index;
        output[record..record + 4].copy_from_slice(tag);
        output[record + 8..record + 12].copy_from_slice(&u32_bytes(offset));
        output[record + 12..record + 16].copy_from_slice(&u32_bytes(data.len() as u32));
        output.extend_from_slice(data);
        while output.len() % 4 != 0 {
            output.push(0);
        }
    }
    output
}

pub fn table_range(data: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    let count = u16::from_be_bytes([data[4], data[5]]) as usize;
    for record in data[12..12 + 16 * count].chunks_exact(16) {
        if &record[..4] == tag {
            let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
            let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
            return (offset, length);
        }
    }
    panic!("missing table {}", String::from_utf8_lossy(tag));
}

pub fn disable_table(data: &mut [u8], tag: &[u8; 4]) {
    let count = u16::from_be_bytes([data[4], data[5]]) as usize;
    for record in data[12..12 + 16 * count].chunks_exact_mut(16) {
        if &record[..4] == tag {
            record[..4].copy_from_slice(b"zzzz");
            return;
        }
    }
    panic!("missing table {}", String::from_utf8_lossy(tag));
}
