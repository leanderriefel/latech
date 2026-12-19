use latech_core::{BUNDLED_FONT, Font};

#[allow(dead_code)]
#[path = "support/variable_font.rs"]
mod support;
use support::{build_font, build_font_with_mvar, put_u16, put_u32, table_range};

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
fn variable_font_without_hvar_allows_only_the_default_instance() {
    let bytes = build_font(false, false);
    let font = Font::parse(&bytes).unwrap();
    assert!(font.is_variable());
    assert_eq!(font.glyph('A').unwrap().advance, 600);
    assert!(
        font.with_variation(&[("wght", 700.0)])
            .err()
            .unwrap()
            .contains("without HVAR")
    );
    assert!(font.with_variation(&[("wght", 400.0)]).is_ok());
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
fn malformed_and_unsupported_variation_tables_fail_explicitly() {
    let bytes = build_font(true, true);
    assert!(
        Font::parse(&bytes)
            .err()
            .unwrap()
            .contains("side-bearing variation mappings are unsupported")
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
