use latech_core::{BUNDLED_FONT, Font, GaspRange, VerticalMetrics};

#[allow(dead_code)]
#[path = "support/variable_font.rs"]
mod support;
use support::{
    build_font, build_font_with_avar2, build_font_with_cvar,
    build_font_with_hvar_side_bearing_maps, build_font_with_mvar, build_font_with_phantom_advances,
    build_font_with_stat, build_font_with_vertical_mvar, build_font_with_vertical_phantoms,
    build_font_with_vvar, disable_table, put_u16, put_u32, table_range,
};

fn gasp_pairs(font: &Font<'_>) -> Vec<(u16, u16)> {
    font.gasp_ranges()
        .iter()
        .map(|range| (range.max_ppem, range.behavior))
        .collect()
}

fn mvar_record_offset(data: &[u8], tag: &[u8; 4]) -> usize {
    let (offset, _) = table_range(data, b"MVAR");
    let record_size = usize::from(u16::from_be_bytes([data[offset + 6], data[offset + 7]]));
    let record_count = usize::from(u16::from_be_bytes([data[offset + 8], data[offset + 9]]));
    for index in 0..record_count {
        let record = offset + 12 + index * record_size;
        if &data[record..record + 4] == tag {
            return record;
        }
    }
    panic!("missing MVAR record {}", String::from_utf8_lossy(tag));
}

fn table_record_offset(data: &[u8], tag: &[u8; 4]) -> usize {
    let count = usize::from(u16::from_be_bytes([data[4], data[5]]));
    for index in 0..count {
        let record = 12 + 16 * index;
        if &data[record..record + 4] == tag {
            return record;
        }
    }
    panic!("missing table record {}", String::from_utf8_lossy(tag));
}

fn assert_point(point: &latech_core::GlyphPoint, x: f32, y: f32) {
    assert!(
        (point.x - x).abs() < 0.01 && (point.y - y).abs() < 0.01,
        "expected ({x}, {y}), got ({}, {})",
        point.x,
        point.y
    );
}

#[test]
fn variable_font_axes_instances_outlines_and_metrics_apply_by_axis() {
    let bytes = build_font(true, false);
    let font = Font::parse(&bytes).unwrap();
    assert!(font.is_variable());
    assert_eq!(font.variation_axes().len(), 1);
    let axis = &font.variation_axes()[0];
    assert_eq!(axis.tag, "wght");
    assert_eq!(axis.name, "Weight");
    assert_eq!(
        (axis.min, axis.default_value, axis.max),
        (100.0, 400.0, 900.0)
    );
    let instances = font.named_instances();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0].name, "Regular");
    assert_eq!(
        instances[0].postscript_name.as_deref(),
        Some("TestVariable-Regular")
    );
    assert_eq!(instances[0].coordinates, vec![400.0]);
    assert_eq!(instances[1].name, "Bold");
    assert_eq!(
        instances[1].postscript_name.as_deref(),
        Some("TestVariable-Bold")
    );
    assert_eq!(instances[1].coordinates, vec![700.0]);
    assert_eq!(font.variation_coordinates(), &[400.0]);
    assert_eq!(font.normalized_variation(), &[0.0]);

    let default_glyph = font.glyph('A').unwrap();
    assert_eq!(default_glyph.advance, 600);
    let default_outline = font.outline(default_glyph.id).unwrap();
    let default_points = &default_outline.contours[0].points;
    assert_point(&default_points[0], 100.0, 0.0);
    assert_point(&default_points[1], 500.0, 0.0);
    assert_point(&default_points[2], 500.0, 700.0);
    assert_point(&default_points[3], 100.0, 700.0);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.variation_coordinates(), &[700.0]);
    assert!((bold.normalized_variation()[0] - 0.6).abs() < 1e-4);
    let bold_glyph = bold.glyph('A').unwrap();
    assert_eq!(bold_glyph.advance, 540);
    let bold_outline = bold.outline(bold_glyph.id).unwrap();
    let bold_points = &bold_outline.contours[0].points;
    assert_point(&bold_points[0], 106.0, -12.0);
    assert_point(&bold_points[1], 530.0, -12.0);
    assert_point(&bold_points[2], 530.0, 724.0);
    assert_point(&bold_points[3], 106.0, 724.0);

    let by_postscript = font.with_named_instance("TestVariable-Bold").unwrap();
    assert_eq!(by_postscript.variation_coordinates(), &[700.0]);

    let composite = bold.glyph('B').unwrap();
    assert_eq!(composite.advance, 570);
    let composite_outline = bold.outline(composite.id).unwrap();
    assert_eq!(composite_outline.contours.len(), 2);
    assert_point(&composite_outline.contours[0].points[0], 112.0, 0.0);
    assert_point(&composite_outline.contours[1].points[0], 138.0, 12.0);

    let custom = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(custom.normalized_variation(), &[1.0]);
    assert_eq!(custom.glyph('A').unwrap().advance, 500);
    let custom_outline = custom.outline(custom.glyph('A').unwrap().id).unwrap();
    assert_point(&custom_outline.contours[0].points[0], 110.0, -20.0);
    assert_point(&custom_outline.contours[0].points[1], 550.0, -20.0);
    assert_point(&custom_outline.contours[0].points[2], 550.0, 740.0);
    assert_point(&custom_outline.contours[0].points[3], 110.0, 740.0);

    let clamped_high = font.with_variation(&[("wght", 5000.0)]).unwrap();
    assert_eq!(clamped_high.variation_coordinates(), &[900.0]);
    assert_eq!(clamped_high.normalized_variation(), &[1.0]);
    let clamped_low = font.with_variation(&[("wght", -500.0)]).unwrap();
    assert_eq!(clamped_low.variation_coordinates(), &[100.0]);
    assert_eq!(clamped_low.normalized_variation(), &[-1.0]);
    assert_eq!(clamped_low.glyph('A').unwrap().advance, 600);
    let low_outline = clamped_low
        .outline(clamped_low.glyph('A').unwrap().id)
        .unwrap();
    assert_eq!(low_outline.contours[0].points[0].x, 100.0);

    assert!(
        font.with_variation(&[("wdth", 100.0)])
            .err()
            .unwrap()
            .contains("no variation axis")
    );
    assert!(
        font.with_variation(&[("wght", 400.0), ("wght", 500.0)])
            .err()
            .unwrap()
            .contains("more than once")
    );
    assert!(
        font.with_named_instance("Missing")
            .err()
            .unwrap()
            .contains("no named variation instance")
    );
    assert!(
        Font::parse(BUNDLED_FONT)
            .unwrap()
            .with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("not a variable font")
    );
}

#[test]
fn variable_font_without_hvar_selects_instances_and_keeps_gvar_outlines() {
    let bytes = build_font(false, false);
    let font = Font::parse(&bytes).unwrap();
    assert!(font.is_variable());
    assert_eq!(font.glyph('A').unwrap().advance, 600);
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.glyph('A').unwrap().advance, 600);
    let bold_outline = bold.outline(bold.glyph('A').unwrap().id).unwrap();
    assert_point(&bold_outline.contours[0].points[0], 106.0, -12.0);
    assert_point(&bold_outline.contours[0].points[2], 530.0, 724.0);
    let custom = font.with_variation(&[("wght", 700.0)]).unwrap();
    assert_eq!(custom.glyph('A').unwrap().advance, 600);
    assert!(font.with_variation(&[("wght", 400.0)]).is_ok());
}

#[test]
fn variable_font_without_hvar_derives_advances_from_gvar_phantom_points() {
    let bytes = build_font_with_phantom_advances(false, false);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.glyph('A').unwrap().advance, 600);
    assert_eq!(font.glyph('B').unwrap().advance, 600);
    assert_eq!(font.glyph(' ').unwrap().advance, 300);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.glyph('A').unwrap().advance, 630);
    assert_eq!(bold.glyph('B').unwrap().advance, 618);
    let outline = bold.outline(bold.glyph('A').unwrap().id).unwrap();
    assert_point(&outline.contours[0].points[0], 106.0, -12.0);
    assert_point(&outline.contours[0].points[2], 530.0, 724.0);

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(midpoint.glyph('A').unwrap().advance, 625);
    assert_eq!(midpoint.glyph('B').unwrap().advance, 615);

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(maximum.glyph('A').unwrap().advance, 650);
    assert_eq!(maximum.glyph('B').unwrap().advance, 630);

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(minimum.glyph('A').unwrap().advance, 600);
    assert_eq!(minimum.glyph('B').unwrap().advance, 600);

    let mut out_of_range = build_font_with_phantom_advances(false, false);
    let (hmtx, _) = table_range(&out_of_range, b"hmtx");
    put_u16(&mut out_of_range, hmtx + 4, u16::MAX);
    let font = Font::parse(&out_of_range).unwrap();
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("variable advance width outside OpenType range")
    );
}

#[test]
fn variable_font_with_hvar_prefers_hvar_and_inherits_use_my_metrics_advances() {
    let bytes = build_font_with_phantom_advances(true, false);
    let font = Font::parse(&bytes).unwrap();
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.glyph('A').unwrap().advance, 540);
    assert_eq!(bold.glyph('B').unwrap().advance, 570);

    let inherited = build_font_with_phantom_advances(false, true);
    let font = Font::parse(&inherited).unwrap();
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.glyph('A').unwrap().advance, 630);
    assert_eq!(bold.glyph('B').unwrap().advance, 630);
    let outline = bold.outline(bold.glyph('B').unwrap().id).unwrap();
    assert_eq!(outline.contours.len(), 2);
    assert_point(&outline.contours[0].points[0], 112.0, 0.0);
    assert_point(&outline.contours[1].points[0], 138.0, 12.0);

    let hvar_inherited = build_font_with_phantom_advances(true, true);
    let font = Font::parse(&hvar_inherited).unwrap();
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.glyph('A').unwrap().advance, 540);
    assert_eq!(bold.glyph('B').unwrap().advance, 570);
    let outline = bold.outline(bold.glyph('B').unwrap().id).unwrap();
    assert_eq!(outline.advance_width, 570.0);
    assert_eq!(outline.contours.len(), 2);
    assert_point(&outline.contours[0].points[0], 112.0, 0.0);
    assert_point(&outline.contours[1].points[0], 138.0, 12.0);
}

#[test]
fn variable_font_hvar_applies_horizontal_side_bearings() {
    let horizontal = |font: &Font<'_>| -> Vec<(i16, i16)> {
        (0..font.glyph_count())
            .map(|id| font.horizontal_side_bearings(id).unwrap())
            .collect()
    };
    let bytes = build_font(true, true);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(
        horizontal(&font),
        vec![(0, 500), (100, 100), (100, 50), (0, 300)]
    );
    assert_eq!(font.horizontal_side_bearings(4), None);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(
        horizontal(&bold),
        vec![(0, 500), (175, 125), (81, 43), (3, 305)]
    );
    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(
        horizontal(&midpoint),
        vec![(0, 500), (163, 121), (85, 45), (3, 305)]
    );
    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(
        horizontal(&minimum),
        vec![(0, 500), (40, 79), (111, 65), (-5, 296)]
    );
    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(
        horizontal(&maximum),
        vec![(0, 500), (225, 141), (69, 39), (5, 309)]
    );

    let lsb_only = build_font_with_hvar_side_bearing_maps(true, false);
    let lsb_only = Font::parse(&lsb_only).unwrap();
    let bold = lsb_only.with_named_instance("Bold").unwrap();
    assert_eq!(
        horizontal(&bold),
        vec![(0, 500), (175, 100), (81, 50), (3, 300)]
    );
    let rsb_only = build_font_with_hvar_side_bearing_maps(false, true);
    let rsb_only = Font::parse(&rsb_only).unwrap();
    let bold = rsb_only.with_named_instance("Bold").unwrap();
    assert_eq!(
        horizontal(&bold),
        vec![(0, 500), (100, 125), (100, 43), (0, 305)]
    );
    let no_maps = build_font_with_hvar_side_bearing_maps(false, false);
    let no_maps = Font::parse(&no_maps).unwrap();
    let bold = no_maps.with_named_instance("Bold").unwrap();
    assert_eq!(
        horizontal(&bold),
        vec![(0, 500), (100, 100), (100, 50), (0, 300)]
    );

    let mut sentinel = build_font_with_hvar_side_bearing_maps(true, false);
    let (offset, _) = table_range(&sentinel, b"HVAR");
    let map_offset =
        u32::from_be_bytes(sentinel[offset + 12..offset + 16].try_into().unwrap()) as usize;
    sentinel[offset + map_offset + 8..offset + map_offset + 12]
        .copy_from_slice(&u32::MAX.to_be_bytes());
    let font = Font::parse(&sentinel).unwrap();
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(
        horizontal(&bold),
        vec![(0, 500), (100, 100), (81, 50), (3, 300)]
    );
}

#[test]
fn variable_font_mvar_adjusts_horizontal_metrics_with_fixed_point_rounding() {
    let bytes = build_font_with_mvar(true, false, true);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.ascender(), 800);
    assert_eq!(font.descender(), -200);
    assert_eq!(font.line_gap(), 25);
    assert_eq!(font.clipping_ascent(), 900);
    assert_eq!(font.clipping_descent(), 250);
    assert_eq!(font.caret_slope_rise(), 1);
    assert_eq!(font.caret_slope_run(), 0);
    assert_eq!(font.caret_offset(), 0);
    assert_eq!(font.cap_height(), 700);
    assert_eq!(font.x_height(), Some(500));
    assert_eq!(font.subscript_x_size(), 650);
    assert_eq!(font.subscript_y_size(), 600);
    assert_eq!(font.subscript_x_offset(), 0);
    assert_eq!(font.subscript_y_offset(), 75);
    assert_eq!(font.superscript_x_size(), 650);
    assert_eq!(font.superscript_y_size(), 600);
    assert_eq!(font.superscript_x_offset(), 0);
    assert_eq!(font.superscript_y_offset(), 350);
    assert_eq!(font.strikeout_size(), 50);
    assert_eq!(font.strikeout_position(), 300);
    assert_eq!(font.underline_thickness(), 50);
    assert_eq!(font.underline_position(), -100);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.ascender(), 860);
    assert_eq!(bold.descender(), -230);
    assert_eq!(bold.line_gap(), 37);
    assert_eq!(bold.clipping_ascent(), 918);
    assert_eq!(bold.clipping_descent(), 256);
    assert_eq!(bold.caret_slope_rise(), 2);
    assert_eq!(bold.caret_slope_run(), 1);
    assert_eq!(bold.caret_offset(), -2);
    assert_eq!(bold.cap_height(), 724);
    assert_eq!(bold.x_height(), Some(519));
    assert_eq!(bold.subscript_x_size(), 656);
    assert_eq!(bold.subscript_y_size(), 612);
    assert_eq!(bold.subscript_x_offset(), -3);
    assert_eq!(bold.subscript_y_offset(), 84);
    assert_eq!(bold.superscript_x_size(), 657);
    assert_eq!(bold.superscript_y_size(), 613);
    assert_eq!(bold.superscript_x_offset(), -4);
    assert_eq!(bold.superscript_y_offset(), 360);
    assert_eq!(bold.strikeout_size(), 56);
    assert_eq!(bold.strikeout_position(), 315);
    assert_eq!(bold.underline_thickness(), 53);
    assert_eq!(bold.underline_position(), -108);

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(midpoint.ascender(), 850);
    assert_eq!(midpoint.descender(), -225);
    assert_eq!(midpoint.clipping_ascent(), 915);
    assert_eq!(midpoint.clipping_descent(), 255);
    assert_eq!(midpoint.x_height(), Some(516));
    assert_eq!(midpoint.cap_height(), 720);
    assert_eq!(midpoint.subscript_x_offset(), -2);
    assert_eq!(midpoint.subscript_y_offset(), 83);
    assert_eq!(midpoint.superscript_x_offset(), -3);
    assert_eq!(midpoint.strikeout_position(), 313);
    assert_eq!(midpoint.underline_thickness(), 53);
    assert_eq!(midpoint.underline_position(), -106);

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(minimum.ascender(), 800);
    assert_eq!(minimum.descender(), -200);
    assert_eq!(minimum.x_height(), Some(500));
    assert_eq!(minimum.underline_position(), -100);

    let clamped = font.with_variation(&[("wght", 5000.0)]).unwrap();
    assert_eq!(clamped.ascender(), 900);
    assert_eq!(clamped.descender(), -250);
    assert_eq!(clamped.line_gap(), 45);
    assert_eq!(clamped.clipping_ascent(), 930);
    assert_eq!(clamped.clipping_descent(), 260);
    assert_eq!(clamped.caret_slope_rise(), 3);
    assert_eq!(clamped.caret_slope_run(), 1);
    assert_eq!(clamped.caret_offset(), -3);
    assert_eq!(clamped.cap_height(), 740);
    assert_eq!(clamped.x_height(), Some(531));
    assert_eq!(clamped.subscript_x_size(), 660);
    assert_eq!(clamped.subscript_y_size(), 620);
    assert_eq!(clamped.subscript_x_offset(), -5);
    assert_eq!(clamped.subscript_y_offset(), 90);
    assert_eq!(clamped.superscript_x_size(), 662);
    assert_eq!(clamped.superscript_y_size(), 622);
    assert_eq!(clamped.superscript_x_offset(), -6);
    assert_eq!(clamped.superscript_y_offset(), 366);
    assert_eq!(clamped.strikeout_size(), 60);
    assert_eq!(clamped.strikeout_position(), 325);
    assert_eq!(clamped.underline_thickness(), 55);
    assert_eq!(clamped.underline_position(), -113);
}

#[test]
fn variable_font_mvar_applies_vertical_metrics_and_gasp_ranges() {
    let bytes = build_font_with_vertical_mvar(true, true);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(
        font.vertical_metrics(),
        Some(VerticalMetrics {
            ascender: 900,
            descender: -300,
            line_gap: 50,
            caret_slope_rise: 1,
            caret_slope_run: 0,
            caret_offset: 5,
        })
    );
    assert_eq!(gasp_pairs(&font), vec![(10, 1), (20, 7), (65535, 15)]);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(
        bold.vertical_metrics(),
        Some(VerticalMetrics {
            ascender: 936,
            descender: -318,
            line_gap: 62,
            caret_slope_rise: 2,
            caret_slope_run: 1,
            caret_offset: 3,
        })
    );
    assert_eq!(gasp_pairs(&bold), vec![(12, 1), (24, 7), (65535, 15)]);

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(
        midpoint.vertical_metrics(),
        Some(VerticalMetrics {
            ascender: 930,
            descender: -315,
            line_gap: 60,
            caret_slope_rise: 2,
            caret_slope_run: 1,
            caret_offset: 3,
        })
    );
    assert_eq!(gasp_pairs(&midpoint), vec![(12, 1), (24, 7), (65535, 15)]);

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(
        maximum.vertical_metrics(),
        Some(VerticalMetrics {
            ascender: 960,
            descender: -330,
            line_gap: 70,
            caret_slope_rise: 3,
            caret_slope_run: 1,
            caret_offset: 1,
        })
    );
    assert_eq!(gasp_pairs(&maximum), vec![(14, 1), (27, 7), (65535, 15)]);

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(minimum.vertical_metrics(), font.vertical_metrics());
    assert_eq!(gasp_pairs(&minimum), gasp_pairs(&font));

    let static_bytes = build_font_with_vertical_mvar(true, false);
    let static_font = Font::parse(&static_bytes).unwrap();
    assert_eq!(static_font.vertical_metrics(), font.vertical_metrics());
    assert_eq!(gasp_pairs(&static_font), gasp_pairs(&font));
}

#[test]
fn malformed_and_unsupported_vertical_and_gasp_data_fail_explicitly() {
    let mut missing_gasp = build_font_with_vertical_mvar(true, true);
    disable_table(&mut missing_gasp, b"gasp");
    let font = Font::parse(&missing_gasp).unwrap();
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("requires a gasp table")
    );

    let mut missing_vhea = build_font_with_vertical_mvar(true, true);
    disable_table(&mut missing_vhea, b"vhea");
    let font = Font::parse(&missing_vhea).unwrap();
    assert_eq!(font.vertical_metrics(), None);
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("requires a vhea table")
    );

    let mut final_gasp = build_font_with_vertical_mvar(true, true);
    let record = mvar_record_offset(&final_gasp, b"gsp1");
    final_gasp[record..record + 4].copy_from_slice(b"gsp2");
    let font = Font::parse(&final_gasp).unwrap();
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("must precede the final 0xFFFF range")
    );

    let mut bad_gasp_version = build_font_with_vertical_mvar(true, false);
    let (offset, _) = table_range(&bad_gasp_version, b"gasp");
    put_u16(&mut bad_gasp_version, offset, 2);
    assert!(
        Font::parse(&bad_gasp_version)
            .err()
            .unwrap()
            .contains("unsupported gasp table version")
    );

    let mut bad_gasp_count = build_font_with_vertical_mvar(true, false);
    let (offset, _) = table_range(&bad_gasp_count, b"gasp");
    put_u16(&mut bad_gasp_count, offset + 2, 2);
    assert!(
        Font::parse(&bad_gasp_count)
            .err()
            .unwrap()
            .contains("gasp table length does not match range count")
    );

    let mut bad_gasp_order = build_font_with_vertical_mvar(true, false);
    let (offset, _) = table_range(&bad_gasp_order, b"gasp");
    put_u16(&mut bad_gasp_order, offset + 4, 30);
    assert!(
        Font::parse(&bad_gasp_order)
            .err()
            .unwrap()
            .contains("gasp ranges are not strictly increasing")
    );

    let mut bad_gasp_sentinel = build_font_with_vertical_mvar(true, false);
    let (offset, _) = table_range(&bad_gasp_sentinel, b"gasp");
    put_u16(&mut bad_gasp_sentinel, offset + 12, 0xfffe);
    assert!(
        Font::parse(&bad_gasp_sentinel)
            .err()
            .unwrap()
            .contains("gasp table lacks final 0xFFFF range")
    );

    let mut bad_gasp_behavior = build_font_with_vertical_mvar(true, false);
    let (offset, _) = table_range(&bad_gasp_behavior, b"gasp");
    put_u16(&mut bad_gasp_behavior, offset + 6, 0x0010);
    assert!(
        Font::parse(&bad_gasp_behavior)
            .err()
            .unwrap()
            .contains("reserved gasp behavior flag")
    );

    let mut vertical_overflow = build_font_with_vertical_mvar(true, true);
    let (offset, _) = table_range(&vertical_overflow, b"vhea");
    put_u16(&mut vertical_overflow, offset + 4, 0x7fff);
    let font = Font::parse(&vertical_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("variable vertical ascender outside OpenType range")
    );

    let static_bytes = build_font_with_vertical_mvar(true, false);
    let static_font = Font::parse(&static_bytes).unwrap();
    assert_eq!(
        static_font.gasp_ranges(),
        &[
            GaspRange {
                max_ppem: 10,
                behavior: 1,
            },
            GaspRange {
                max_ppem: 20,
                behavior: 7,
            },
            GaspRange {
                max_ppem: 65535,
                behavior: 15,
            },
        ]
    );
}

#[test]
fn variable_font_vvar_applies_vertical_advances_and_side_bearings() {
    let bytes = build_font_with_vvar(true, true);
    let font = Font::parse(&bytes).unwrap();
    let vertical = |font: &Font<'_>| -> Vec<(u16, (i16, i16))> {
        (0..font.glyph_count())
            .map(|id| {
                (
                    font.vertical_advance(id).unwrap(),
                    font.vertical_side_bearings(id).unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        vertical(&font),
        vec![
            (1000, (0, 1000)),
            (1000, (100, 200)),
            (1000, (100, 200)),
            (500, (0, 500)),
        ]
    );
    assert_eq!(font.vertical_advance(4), None);
    assert_eq!(font.vertical_side_bearings(4), None);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(
        vertical(&bold),
        vec![
            (1000, (0, 1006)),
            (1075, (125, 213)),
            (925, (81, 209)),
            (80, (3, 470)),
        ]
    );

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(
        vertical(&midpoint),
        vec![
            (1000, (0, 1005)),
            (1063, (121, 211)),
            (938, (85, 208)),
            (150, (3, 475)),
        ]
    );

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(
        vertical(&minimum),
        vec![
            (1000, (0, 1000)),
            (940, (79, 189)),
            (1040, (111, 195)),
            (500, (-5, 510)),
        ]
    );

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(
        vertical(&maximum),
        vec![
            (1000, (0, 1010)),
            (1125, (141, 221)),
            (875, (69, 215)),
            (0, (5, 450)),
        ]
    );

    let implicit_bytes = build_font_with_vvar(false, true);
    let implicit = Font::parse(&implicit_bytes).unwrap();
    assert_eq!(
        vertical(&implicit.with_named_instance("Bold").unwrap()),
        vertical(&bold)
    );

    let no_side_bearing_bytes = build_font_with_vvar(true, false);
    let no_side_bearing = Font::parse(&no_side_bearing_bytes).unwrap();
    let bold = no_side_bearing.with_named_instance("Bold").unwrap();
    assert_eq!(bold.vertical_advance(1), Some(1075));
    assert_eq!(bold.vertical_side_bearings(1), Some((100, 200)));
    assert_eq!(bold.vertical_side_bearings(3), Some((0, 500)));
}

#[test]
fn variable_font_without_vvar_derives_vertical_advances_from_gvar_phantoms() {
    let bytes = build_font_with_vertical_phantoms(false);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.vertical_advance(0), Some(1000));
    assert_eq!(font.vertical_advance(1), Some(1000));
    assert_eq!(font.vertical_advance(2), Some(1000));
    assert_eq!(font.vertical_advance(3), Some(500));
    assert_eq!(font.vertical_side_bearings(1), Some((100, 200)));
    assert_eq!(font.vertical_side_bearings(2), Some((100, 200)));

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.vertical_advance(1), Some(1031));
    assert_eq!(bold.vertical_advance(2), Some(1024));

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(midpoint.vertical_advance(1), Some(1026));
    assert_eq!(midpoint.vertical_advance(2), Some(1020));

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(maximum.vertical_advance(1), Some(1051));
    assert_eq!(maximum.vertical_advance(2), Some(1040));

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(minimum.vertical_advance(1), Some(1000));
    assert_eq!(minimum.vertical_advance(2), Some(1000));

    let inherited_bytes = build_font_with_vertical_phantoms(true);
    let inherited = Font::parse(&inherited_bytes).unwrap();
    let bold = inherited.with_named_instance("Bold").unwrap();
    assert_eq!(bold.vertical_advance(1), Some(1031));
    assert_eq!(bold.vertical_advance(2), Some(1031));
}

#[test]
fn malformed_vvar_tables_fail_explicitly() {
    let mut bad_version = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bad_version, b"VVAR");
    put_u16(&mut bad_version, offset, 2);
    assert!(
        Font::parse(&bad_version)
            .err()
            .unwrap()
            .contains("unsupported VVAR table version")
    );

    let mut bad_minor = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bad_minor, b"VVAR");
    put_u16(&mut bad_minor, offset + 2, 1);
    assert!(
        Font::parse(&bad_minor)
            .err()
            .unwrap()
            .contains("only 1.0 is supported")
    );

    let mut bad_store = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bad_store, b"VVAR");
    put_u32(&mut bad_store, offset + 4, 10000);
    assert!(
        Font::parse(&bad_store)
            .err()
            .unwrap()
            .contains("VVAR item variation store outside table")
    );

    for (field, expected) in [
        (8, "VVAR advance height map outside table"),
        (12, "VVAR top side-bearing map outside table"),
        (16, "VVAR bottom side-bearing map outside table"),
    ] {
        let mut bad_map = build_font_with_vvar(true, true);
        let (offset, _) = table_range(&bad_map, b"VVAR");
        put_u32(&mut bad_map, offset + field, 10000);
        assert!(Font::parse(&bad_map).err().unwrap().contains(expected));
    }

    let mut bad_vorg = build_font_with_vvar(true, false);
    let (offset, _) = table_range(&bad_vorg, b"VVAR");
    put_u32(&mut bad_vorg, offset + 20, 24);
    assert!(
        Font::parse(&bad_vorg)
            .err()
            .unwrap()
            .contains("VVAR vertical-origin variation mappings are unsupported")
    );

    let mut bad_map_format = build_font_with_vvar(true, false);
    let (offset, _) = table_range(&bad_map_format, b"VVAR");
    let map_offset =
        u32::from_be_bytes(bad_map_format[offset + 8..offset + 12].try_into().unwrap()) as usize;
    bad_map_format[offset + map_offset] = 1;
    assert!(
        Font::parse(&bad_map_format)
            .err()
            .unwrap()
            .contains("unsupported VVAR delta-set index map format")
    );

    let mut bad_entry_format = build_font_with_vvar(true, false);
    let (offset, _) = table_range(&bad_entry_format, b"VVAR");
    let map_offset = u32::from_be_bytes(
        bad_entry_format[offset + 8..offset + 12]
            .try_into()
            .unwrap(),
    ) as usize;
    bad_entry_format[offset + map_offset + 1] = 0x40;
    assert!(
        Font::parse(&bad_entry_format)
            .err()
            .unwrap()
            .contains("reserved VVAR delta-set index map entry format bits")
    );

    let mut bad_store_format = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bad_store_format, b"VVAR");
    let store_offset =
        u32::from_be_bytes(bad_store_format[offset + 4..offset + 8].try_into().unwrap()) as usize;
    put_u16(&mut bad_store_format, offset + store_offset, 2);
    assert!(
        Font::parse(&bad_store_format)
            .err()
            .unwrap()
            .contains("unsupported item variation store format")
    );

    let mut bad_outer = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bad_outer, b"VVAR");
    let map_offset =
        u32::from_be_bytes(bad_outer[offset + 8..offset + 12].try_into().unwrap()) as usize;
    bad_outer[offset + map_offset + 4 + 1] = (3 << 2) | 1;
    let font = Font::parse(&bad_outer).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("VVAR delta-set outer index outside item variation store")
    );

    let mut missing_vertical = build_font_with_vvar(true, true);
    disable_table(&mut missing_vertical, b"vhea");
    assert!(
        Font::parse(&missing_vertical)
            .err()
            .unwrap()
            .contains("VVAR requires vhea and vmtx tables")
    );

    let mut advance_overflow = build_font_with_vvar(true, false);
    let (offset, _) = table_range(&advance_overflow, b"vmtx");
    put_u16(&mut advance_overflow, offset + 4, 65500);
    let font = Font::parse(&advance_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("variable vertical advance outside OpenType range")
    );

    let mut bearing_overflow = build_font_with_vvar(true, true);
    let (offset, _) = table_range(&bearing_overflow, b"vmtx");
    put_u16(&mut bearing_overflow, offset + 6, 0x7fff);
    let font = Font::parse(&bearing_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("variable vertical top side bearing outside OpenType range")
    );
}

#[test]
fn malformed_and_unsupported_variation_tables_fail_explicitly() {
    let mut bad_lsb_map = build_font(true, true);
    let (offset, _) = table_range(&bad_lsb_map, b"HVAR");
    put_u32(&mut bad_lsb_map, offset + 12, 10000);
    assert!(
        Font::parse(&bad_lsb_map)
            .err()
            .unwrap()
            .contains("HVAR left side-bearing map outside table")
    );
    let mut bad_rsb_map = build_font(true, true);
    let (offset, _) = table_range(&bad_rsb_map, b"HVAR");
    put_u32(&mut bad_rsb_map, offset + 16, 10000);
    assert!(
        Font::parse(&bad_rsb_map)
            .err()
            .unwrap()
            .contains("HVAR right side-bearing map outside table")
    );
    let mut bad_lsb_format = build_font(true, true);
    let (offset, _) = table_range(&bad_lsb_format, b"HVAR");
    let map_offset =
        u32::from_be_bytes(bad_lsb_format[offset + 12..offset + 16].try_into().unwrap()) as usize;
    bad_lsb_format[offset + map_offset] = 1;
    assert!(
        Font::parse(&bad_lsb_format)
            .err()
            .unwrap()
            .contains("unsupported HVAR delta-set index map format")
    );
    let mut bad_rsb_entry = build_font(true, true);
    let (offset, _) = table_range(&bad_rsb_entry, b"HVAR");
    let map_offset =
        u32::from_be_bytes(bad_rsb_entry[offset + 16..offset + 20].try_into().unwrap()) as usize;
    bad_rsb_entry[offset + map_offset + 1] = 0x40;
    assert!(
        Font::parse(&bad_rsb_entry)
            .err()
            .unwrap()
            .contains("reserved HVAR delta-set index map entry format bits")
    );
    let mut bad_outer = build_font(true, true);
    let (offset, _) = table_range(&bad_outer, b"HVAR");
    let map_offset =
        u32::from_be_bytes(bad_outer[offset + 12..offset + 16].try_into().unwrap()) as usize;
    bad_outer[offset + map_offset + 4] = 12;
    let font = Font::parse(&bad_outer).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("HVAR delta-set outer index outside item variation store")
    );
    let mut lsb_overflow = build_font(true, true);
    let (offset, _) = table_range(&lsb_overflow, b"hmtx");
    put_u16(&mut lsb_overflow, offset + 6, 0x7fff);
    let font = Font::parse(&lsb_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("variable horizontal left side bearing outside OpenType range")
    );
    let mut rsb_overflow = build_font(true, true);
    let (offset, _) = table_range(&rsb_overflow, b"hmtx");
    put_u16(&mut rsb_overflow, offset + 4, 0xffff);
    let font = Font::parse(&rsb_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("variable horizontal right side bearing outside OpenType range")
    );
    let mut bad_axis_count = build_font(true, false);
    let (offset, _) = table_range(&bad_axis_count, b"fvar");
    put_u16(&mut bad_axis_count, offset + 8, 65);
    assert!(
        Font::parse(&bad_axis_count)
            .err()
            .unwrap()
            .contains("unsupported number of axes")
    );
    let mut bad_hvar = build_font(true, false);
    let (offset, _) = table_range(&bad_hvar, b"HVAR");
    put_u32(&mut bad_hvar, offset + 4, 10000);
    assert!(
        Font::parse(&bad_hvar)
            .err()
            .unwrap()
            .contains("HVAR item variation store outside table")
    );
    let mut bad_gvar = build_font(true, false);
    let (offset, _) = table_range(&bad_gvar, b"gvar");
    put_u32(&mut bad_gvar, offset + 8, 10000);
    assert!(
        Font::parse(&bad_gvar)
            .err()
            .unwrap()
            .contains("gvar shared tuples outside table")
    );

    let mut bad_mvar_version = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_version, b"MVAR");
    put_u16(&mut bad_mvar_version, offset + 2, 1);
    assert!(
        Font::parse(&bad_mvar_version)
            .err()
            .unwrap()
            .contains("unsupported MVAR table version")
    );
    let mut bad_mvar_size = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_size, b"MVAR");
    put_u16(&mut bad_mvar_size, offset + 6, 4);
    assert!(
        Font::parse(&bad_mvar_size)
            .err()
            .unwrap()
            .contains("invalid MVAR value record size")
    );
    let mut bad_mvar_store = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_store, b"MVAR");
    put_u16(&mut bad_mvar_store, offset + 10, 0);
    assert!(
        Font::parse(&bad_mvar_store)
            .err()
            .unwrap()
            .contains("MVAR item variation store outside table")
    );
    let mut bad_mvar_records = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_records, b"MVAR");
    put_u16(&mut bad_mvar_records, offset + 8, 100);
    assert!(
        Font::parse(&bad_mvar_records)
            .err()
            .unwrap()
            .contains("MVAR value records outside table")
    );
    let mut bad_mvar_order = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_order, b"MVAR");
    bad_mvar_order[offset + 12 + 8..offset + 12 + 12].copy_from_slice(b"aaaa");
    assert!(
        Font::parse(&bad_mvar_order)
            .err()
            .unwrap()
            .contains("MVAR value tags are not in binary order")
    );
    let mut bad_mvar_duplicate = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_duplicate, b"MVAR");
    let first = [
        bad_mvar_duplicate[offset + 12],
        bad_mvar_duplicate[offset + 13],
        bad_mvar_duplicate[offset + 14],
        bad_mvar_duplicate[offset + 15],
    ];
    bad_mvar_duplicate[offset + 20..offset + 24].copy_from_slice(&first);
    assert!(
        Font::parse(&bad_mvar_duplicate)
            .err()
            .unwrap()
            .contains("duplicate MVAR value tag")
    );
    let mut bad_mvar_index = build_font_with_mvar(true, false, true);
    let (offset, _) = table_range(&bad_mvar_index, b"MVAR");
    put_u16(&mut bad_mvar_index, offset + 12 + 6, 0xffff);
    assert!(
        Font::parse(&bad_mvar_index)
            .err()
            .unwrap()
            .contains("MVAR delta-set inner index outside item variation store")
    );
}

#[test]
fn variable_font_stat_axis_values_select_named_styles_after_fvar() {
    let bytes = build_font_with_stat(true);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.named_instances().len(), 2);

    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.variation_coordinates(), &[700.0]);
    let heavy = font.with_named_instance("Heavy").unwrap();
    assert_eq!(heavy.variation_coordinates(), &[700.0]);
    assert_eq!(heavy.glyph('A').unwrap().advance, 540);
    let heavy_outline = heavy.outline(heavy.glyph('A').unwrap().id).unwrap();
    assert_point(&heavy_outline.contours[0].points[0], 106.0, -12.0);

    let medium_range = font.with_named_instance("MediumRange").unwrap();
    assert_eq!(medium_range.variation_coordinates(), &[500.0]);
    assert!((medium_range.normalized_variation()[0] - 0.2).abs() < 1e-4);
    assert_eq!(medium_range.glyph('A').unwrap().advance, 580);

    let linked = font.with_named_instance("LinkedBold").unwrap();
    assert_eq!(linked.variation_coordinates(), &[900.0]);
    assert_eq!(linked.glyph('A').unwrap().advance, 500);

    let display = font.with_named_instance("Display").unwrap();
    assert_eq!(display.variation_coordinates(), &[650.0]);
    assert_eq!(display.glyph('A').unwrap().advance, 550);

    let italic_only = font.with_named_instance("Italic").unwrap();
    assert_eq!(italic_only.variation_coordinates(), &[400.0]);
    let fallback = font.with_named_instance("FallbackOnly").unwrap();
    assert_eq!(fallback.variation_coordinates(), &[400.0]);

    assert!(
        font.with_named_instance("Legacy")
            .err()
            .unwrap()
            .contains("no named variation instance")
    );
    assert!(
        font.with_named_instance("Bold Italic")
            .err()
            .unwrap()
            .contains("no named variation instance")
    );

    let mut no_instances = bytes;
    let (fvar, _) = table_range(&no_instances, b"fvar");
    put_u16(&mut no_instances, fvar + 12, 0);
    let font = Font::parse(&no_instances).unwrap();
    assert!(font.named_instances().is_empty());
    let regular = font.with_named_instance("Regular").unwrap();
    assert_eq!(regular.variation_coordinates(), &[400.0]);
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(bold.variation_coordinates(), &[700.0]);
    let heavy = font.with_named_instance("Heavy").unwrap();
    assert_eq!(heavy.variation_coordinates(), &[700.0]);
    assert!(
        font.with_named_instance("TestVariable-Bold")
            .err()
            .unwrap()
            .contains("no named variation instance")
    );
}

#[test]
fn variable_font_avar_version2_maps_normalized_coordinates() {
    let bytes = build_font_with_avar2(true, true);
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.normalized_variation(), &[0.0]);
    assert_eq!(font.glyph('A').unwrap().advance, 600);

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(maximum.normalized_variation(), &[0.75]);
    assert_eq!(maximum.glyph('A').unwrap().advance, 525);
    let outline = maximum.outline(maximum.glyph('A').unwrap().id).unwrap();
    assert_point(&outline.contours[0].points[0], 107.5, -15.0);
    assert_point(&outline.contours[0].points[2], 537.5, 730.0);

    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert!((minimum.normalized_variation()[0] + 0.875).abs() < 1e-6);
    assert_eq!(minimum.glyph('A').unwrap().advance, 600);
    let outline = minimum.outline(minimum.glyph('A').unwrap().id).unwrap();
    assert_point(&outline.contours[0].points[0], 100.0, 0.0);

    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(midpoint.normalized_variation(), &[0.1875]);
    assert_eq!(midpoint.glyph('A').unwrap().advance, 581);
    let outline = midpoint.outline(midpoint.glyph('A').unwrap().id).unwrap();
    assert_point(&outline.contours[0].points[0], 101.875, -3.75);

    let bold = font.with_named_instance("Bold").unwrap();
    assert!((bold.normalized_variation()[0] - 0.30005).abs() < 1e-4);
    assert_eq!(bold.glyph('A').unwrap().advance, 570);

    let implicit_bytes = build_font_with_avar2(true, false);
    let implicit = Font::parse(&implicit_bytes).unwrap();
    let maximum = implicit.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(maximum.normalized_variation(), &[1.0]);
    assert_eq!(maximum.glyph('A').unwrap().advance, 500);
    let midpoint = implicit.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(midpoint.normalized_variation(), &[0.25]);
    assert_eq!(midpoint.glyph('A').unwrap().advance, 575);

    let mut no_store = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&no_store, b"avar");
    put_u32(&mut no_store, offset + 30, 0);
    let no_store_font = Font::parse(&no_store).unwrap();
    let maximum = no_store_font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(maximum.normalized_variation(), &[1.0]);
    assert_eq!(maximum.glyph('A').unwrap().advance, 500);
}

#[test]
fn malformed_avar_version2_tables_fail_explicitly() {
    let mut bad_version = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_version, b"avar");
    put_u16(&mut bad_version, offset, 3);
    assert!(
        Font::parse(&bad_version)
            .err()
            .unwrap()
            .contains("unsupported avar table version")
    );

    let mut bad_minor = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_minor, b"avar");
    put_u16(&mut bad_minor, offset + 2, 1);
    assert!(
        Font::parse(&bad_minor)
            .err()
            .unwrap()
            .contains("only 1.0 and 2.0 are supported")
    );

    let mut bad_map_offset = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_map_offset, b"avar");
    put_u32(&mut bad_map_offset, offset + 26, 10000);
    assert!(
        Font::parse(&bad_map_offset)
            .err()
            .unwrap()
            .contains("avar delta-set index map outside table")
    );

    let mut bad_store_offset = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_store_offset, b"avar");
    put_u32(&mut bad_store_offset, offset + 30, 10000);
    assert!(
        Font::parse(&bad_store_offset)
            .err()
            .unwrap()
            .contains("avar item variation store outside table")
    );

    let mut bad_map_format = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_map_format, b"avar");
    let map_offset =
        u32::from_be_bytes(bad_map_format[offset + 26..offset + 30].try_into().unwrap()) as usize;
    bad_map_format[offset + map_offset] = 1;
    assert!(
        Font::parse(&bad_map_format)
            .err()
            .unwrap()
            .contains("unsupported avar delta-set index map format")
    );

    let mut bad_map_entry_format = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_map_entry_format, b"avar");
    let map_offset = u32::from_be_bytes(
        bad_map_entry_format[offset + 26..offset + 30]
            .try_into()
            .unwrap(),
    ) as usize;
    bad_map_entry_format[offset + map_offset + 1] = 0x40;
    assert!(
        Font::parse(&bad_map_entry_format)
            .err()
            .unwrap()
            .contains("reserved avar delta-set index map entry format bits")
    );

    let mut bad_store_format = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_store_format, b"avar");
    let store_offset = u32::from_be_bytes(
        bad_store_format[offset + 30..offset + 34]
            .try_into()
            .unwrap(),
    ) as usize;
    put_u16(&mut bad_store_format, offset + store_offset, 2);
    assert!(
        Font::parse(&bad_store_format)
            .err()
            .unwrap()
            .contains("unsupported item variation store format")
    );

    let mut bad_axis_count = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_axis_count, b"avar");
    let store_offset =
        u32::from_be_bytes(bad_axis_count[offset + 30..offset + 34].try_into().unwrap()) as usize;
    let region_list_offset = u32::from_be_bytes(
        bad_axis_count[offset + store_offset + 2..offset + store_offset + 6]
            .try_into()
            .unwrap(),
    ) as usize;
    put_u16(
        &mut bad_axis_count,
        offset + store_offset + region_list_offset,
        2,
    );
    assert!(
        Font::parse(&bad_axis_count)
            .err()
            .unwrap()
            .contains("item variation region axis count does not match fvar")
    );

    let mut bad_outer = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_outer, b"avar");
    let map_offset =
        u32::from_be_bytes(bad_outer[offset + 26..offset + 30].try_into().unwrap()) as usize;
    bad_outer[offset + map_offset + 4] = 4;
    assert!(
        Font::parse(&bad_outer)
            .err()
            .unwrap()
            .contains("avar delta-set outer index outside item variation store")
    );

    let mut bad_inner = build_font_with_avar2(true, true);
    let (offset, _) = table_range(&bad_inner, b"avar");
    let store_offset =
        u32::from_be_bytes(bad_inner[offset + 30..offset + 34].try_into().unwrap()) as usize;
    let data1_offset = u32::from_be_bytes(
        bad_inner[offset + store_offset + 12..offset + store_offset + 16]
            .try_into()
            .unwrap(),
    ) as usize;
    put_u16(&mut bad_inner, offset + store_offset + data1_offset, 0);
    assert!(
        Font::parse(&bad_inner)
            .err()
            .unwrap()
            .contains("item variation delta-set index outside subtable")
    );
}

#[test]
fn malformed_stat_tables_fail_explicitly() {
    let mut bad_version = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_version, b"STAT");
    put_u16(&mut bad_version, offset, 2);
    assert!(
        Font::parse(&bad_version)
            .err()
            .unwrap()
            .contains("unsupported STAT table version")
    );

    let mut bad_version_minor = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_version_minor, b"STAT");
    bad_version_minor[offset + 2..offset + 4].copy_from_slice(&1_u16.to_be_bytes());
    assert!(
        Font::parse(&bad_version_minor)
            .err()
            .unwrap()
            .contains("format 4 requires table version 1.2")
    );

    let mut bad_axis_size = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_axis_size, b"STAT");
    put_u16(&mut bad_axis_size, offset + 4, 4);
    assert!(
        Font::parse(&bad_axis_size)
            .err()
            .unwrap()
            .contains("invalid STAT design axis record size")
    );

    let mut bad_axes_offset = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_axes_offset, b"STAT");
    put_u32(&mut bad_axes_offset, offset + 8, 10_000);
    assert!(
        Font::parse(&bad_axes_offset)
            .err()
            .unwrap()
            .contains("STAT design axes outside table")
    );

    let mut duplicate_axis = build_font_with_stat(false);
    let (offset, _) = table_range(&duplicate_axis, b"STAT");
    duplicate_axis[offset + 28..offset + 32].copy_from_slice(b"wght");
    assert!(
        Font::parse(&duplicate_axis)
            .err()
            .unwrap()
            .contains("duplicate STAT design axis tag")
    );

    let mut bad_format = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_format, b"STAT");
    let value_offset = offset + 52;
    put_u16(&mut bad_format, value_offset, 5);
    assert!(
        Font::parse(&bad_format)
            .err()
            .unwrap()
            .contains("unsupported STAT axis value format")
    );

    let mut reserved_flags = build_font_with_stat(false);
    let (offset, _) = table_range(&reserved_flags, b"STAT");
    put_u16(&mut reserved_flags, offset + 52 + 4, 0x0010);
    assert!(
        Font::parse(&reserved_flags)
            .err()
            .unwrap()
            .contains("reserved STAT axis value flag")
    );

    let mut bad_axis = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_axis, b"STAT");
    put_u16(&mut bad_axis, offset + 52 + 2, 9);
    assert!(
        Font::parse(&bad_axis)
            .err()
            .unwrap()
            .contains("STAT axis value references unknown design axis")
    );

    let mut bad_range = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_range, b"STAT");
    // Second value table is format 2 after the 12-byte format 1 table.
    let range_offset = offset + 52 + 12;
    put_u32(&mut bad_range, range_offset + 12, 0x02bc_0000);
    assert!(
        Font::parse(&bad_range)
            .err()
            .unwrap()
            .contains("invalid STAT axis value range")
    );

    let mut bad_combo = build_font_with_stat(false);
    let (offset, _) = table_range(&bad_combo, b"STAT");
    let combo_offset = offset + 52 + 12 + 20 + 16;
    put_u16(&mut bad_combo, combo_offset + 2, 1);
    assert!(
        Font::parse(&bad_combo)
            .err()
            .unwrap()
            .contains("invalid STAT format 4 axis count")
    );

    let mut missing_name = build_font_with_stat(false);
    let (offset, _) = table_range(&missing_name, b"STAT");
    put_u16(&mut missing_name, offset + 52 + 6, 9999);
    assert!(
        Font::parse(&missing_name)
            .err()
            .unwrap()
            .contains("missing name ID 9999 for STAT axis value")
    );

    let mut out_of_range = build_font_with_stat(false);
    let (offset, _) = table_range(&out_of_range, b"STAT");
    put_u32(&mut out_of_range, offset + 52 + 8, 2000 * 65536);
    let font = Font::parse(&out_of_range).unwrap();
    assert!(
        font.with_named_instance("Heavy")
            .err()
            .unwrap()
            .contains("outside fvar axis")
    );

    let mut ambiguous = build_font_with_stat(false);
    let (offset, _) = table_range(&ambiguous, b"STAT");
    put_u16(&mut ambiguous, offset + 52 + 12 + 6, 261);
    let font = Font::parse(&ambiguous).unwrap();
    assert!(
        font.with_named_instance("Heavy")
            .err()
            .unwrap()
            .contains("ambiguous STAT axis value name")
    );
}

#[test]
fn variable_font_cvar_adjusts_cvt_values() {
    let bytes = build_font_with_cvar(true);
    let font = Font::parse(&bytes).unwrap();
    let base = [100_i16, 0, -50, 300, 25, -10, 40, 55];
    assert_eq!(font.cvt_values(), Some(base.as_slice()));

    let maximum = font.with_variation(&[("wght", 900.0)]).unwrap();
    assert_eq!(
        maximum.cvt_values(),
        Some([111, 0, -30, 301, 25, 2, 40, 55].as_slice())
    );
    let midpoint = font.with_variation(&[("wght", 650.0)]).unwrap();
    assert_eq!(
        midpoint.cvt_values(),
        Some([106, 4, -40, 307, 25, -4, 32, 55].as_slice())
    );
    let negative_half = font.with_variation(&[("wght", 250.0)]).unwrap();
    assert_eq!(
        negative_half.cvt_values(),
        Some([100, -7, -50, 298, 25, -10, 44, 55].as_slice())
    );
    let minimum = font.with_variation(&[("wght", 100.0)]).unwrap();
    assert_eq!(
        minimum.cvt_values(),
        Some([100, -15, -50, 295, 25, -10, 48, 55].as_slice())
    );
    let bold = font.with_named_instance("Bold").unwrap();
    assert_eq!(
        bold.cvt_values(),
        Some([107, 3, -38, 305, 25, -3, 34, 55].as_slice())
    );
    assert_eq!(bold.glyph('A').unwrap().advance, 540);
    let outline = bold.outline(bold.glyph('A').unwrap().id).unwrap();
    assert_point(&outline.contours[0].points[0], 106.0, -12.0);

    assert!(
        Font::parse(&build_font(true, false))
            .unwrap()
            .cvt_values()
            .is_none()
    );
}

#[test]
fn malformed_cvar_tables_fail_explicitly() {
    let bytes = build_font_with_cvar(true);
    let (offset, _) = table_range(&bytes, b"cvar");
    let check = |name: &str, mutate: &dyn Fn(&mut Vec<u8>), expected: &str| {
        let mut bad = bytes.clone();
        mutate(&mut bad);
        let error = Font::parse(&bad).err().unwrap_or_else(|| {
            panic!("{name}: malformed cvar was accepted");
        });
        assert!(
            error.contains(expected),
            "{name}: expected {expected:?}, got {error:?}"
        );
    };

    let mut no_cvt = bytes.clone();
    disable_table(&mut no_cvt, b"cvt ");
    assert!(
        Font::parse(&no_cvt)
            .err()
            .unwrap()
            .contains("cvar requires a cvt table")
    );

    let mut no_fvar = bytes.clone();
    disable_table(&mut no_fvar, b"fvar");
    assert!(
        Font::parse(&no_fvar)
            .err()
            .unwrap()
            .contains("cvar requires a variable font")
    );

    let mut odd_cvt = bytes.clone();
    let record = table_record_offset(&odd_cvt, b"cvt ");
    put_u32(&mut odd_cvt, record + 12, 15);
    assert!(
        Font::parse(&odd_cvt)
            .err()
            .unwrap()
            .contains("cvt table length must be a multiple of two")
    );

    check(
        "version",
        &|data| put_u16(data, offset, 2),
        "unsupported cvar table version",
    );
    check(
        "minor",
        &|data| put_u16(data, offset + 2, 1),
        "only 1.0 is supported",
    );
    check(
        "count-flags",
        &|data| put_u16(data, offset + 4, 0x9004),
        "reserved cvar tuple variation count flag",
    );
    check(
        "count-zero",
        &|data| put_u16(data, offset + 4, 0x8000),
        "invalid cvar tuple variation count",
    );
    check(
        "data-offset",
        &|data| put_u16(data, offset + 6, 10_000),
        "cvar serialized data offset outside table",
    );
    check(
        "headers-exceed-data",
        &|data| put_u16(data, offset + 6, 30),
        "cvar tuple headers exceed serialized data offset",
    );
    check(
        "tuple-reserved",
        &|data| put_u16(data, offset + 10, 0x9000),
        "reserved cvar tuple index flag",
    );
    check(
        "missing-peak",
        &|data| put_u16(data, offset + 10, 0x2000),
        "cvar tuple lacks embedded peak tuple",
    );
    check(
        "tuple-size",
        &|data| put_u16(data, offset + 8, 12),
        "cvar tuple data size mismatch",
    );
    check(
        "tuple-data",
        &|data| put_u16(data, offset + 30, 100),
        "truncated cvar tuple data",
    );
    check(
        "point-count",
        &|data| data[offset + 41] = 9,
        "cvar point count exceeds CVT values",
    );
    check(
        "point-run",
        &|data| data[offset + 42] = 4,
        "cvar point number run exceeds declared count",
    );
    check(
        "point-index",
        &|data| data[offset + 45] = 6,
        "cvar point number outside CVT values",
    );
    check(
        "delta-run",
        &|data| data[offset + 52] = 3,
        "cvar delta run exceeds declared count",
    );
    check(
        "delta-truncated",
        &|data| put_u16(data, offset + 14, 3),
        "cvar deltas exceed tuple data",
    );

    let mut positive_overflow = bytes.clone();
    let (cvt_offset, _) = table_range(&positive_overflow, b"cvt ");
    put_u16(&mut positive_overflow, cvt_offset, 32760);
    let font = Font::parse(&positive_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 900.0)])
            .err()
            .unwrap()
            .contains("variable CVT value outside OpenType range")
    );

    let mut negative_overflow = bytes.clone();
    let (cvt_offset, _) = table_range(&negative_overflow, b"cvt ");
    put_u16(&mut negative_overflow, cvt_offset + 2, 0x8000);
    let font = Font::parse(&negative_overflow).unwrap();
    assert!(
        font.with_variation(&[("wght", 250.0)])
            .err()
            .unwrap()
            .contains("variable CVT value outside OpenType range")
    );
}
