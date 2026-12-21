use std::{fs, process::Command};

#[allow(dead_code)]
#[path = "../../latech-core/tests/support/variable_font.rs"]
mod support;

#[test]
fn font_metrics_prints_varied_vertical_metrics_and_gasp_ranges() {
    let bytes = support::build_font_with_vertical_mvar(true, true);
    let path = std::env::temp_dir().join(format!(
        "latech-font-metrics-vertical-{}.ttf",
        std::process::id()
    ));
    fs::write(&path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args([
            "font-metrics",
            "--font",
            path.to_str().unwrap(),
            "--instance",
            "Bold",
        ])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("Font: TestVariable\n"), "{stdout}");
    assert!(stdout.contains("Variation: wght=700\n"), "{stdout}");
    assert!(stdout.contains("Ascender: 860\n"), "{stdout}");
    assert!(stdout.contains("Descender: -230\n"), "{stdout}");
    assert!(stdout.contains("VerticalAscender: 936\n"), "{stdout}");
    assert!(stdout.contains("VerticalDescender: -318\n"), "{stdout}");
    assert!(stdout.contains("VerticalLineGap: 62\n"), "{stdout}");
    assert!(stdout.contains("VerticalCaretSlopeRise: 2\n"), "{stdout}");
    assert!(stdout.contains("VerticalCaretSlopeRun: 1\n"), "{stdout}");
    assert!(stdout.contains("VerticalCaretOffset: 3\n"), "{stdout}");
    assert!(stdout.contains("GaspRange0MaxPPEM: 12\n"), "{stdout}");
    assert!(stdout.contains("GaspRange0Behavior: 1\n"), "{stdout}");
    assert!(stdout.contains("GaspRange1MaxPPEM: 24\n"), "{stdout}");
    assert!(stdout.contains("GaspRange1Behavior: 7\n"), "{stdout}");
    assert!(stdout.contains("GaspRange2MaxPPEM: 65535\n"), "{stdout}");
    assert!(stdout.contains("GaspRange2Behavior: 15\n"), "{stdout}");
}

#[test]
fn font_metrics_accepts_vvar_and_rejects_malformed_vvar() {
    let bytes = support::build_font_with_vvar(true, true);
    let path = std::env::temp_dir().join(format!(
        "latech-font-metrics-vvar-{}.ttf",
        std::process::id()
    ));
    fs::write(&path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args([
            "font-metrics",
            "--font",
            path.to_str().unwrap(),
            "--instance",
            "Bold",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("Variation: wght=700\n"), "{stdout}");
    assert!(stdout.contains("VerticalAscender: 900\n"), "{stdout}");
    assert!(stdout.contains("VerticalDescender: -300\n"), "{stdout}");
    assert!(stdout.contains("VerticalLineGap: 50\n"), "{stdout}");
    assert!(stdout.contains("GaspRange2MaxPPEM: 65535\n"), "{stdout}");

    let mut bad = support::build_font_with_vvar(true, true);
    let (offset, _) = support::table_range(&bad, b"VVAR");
    support::put_u16(&mut bad, offset, 2);
    fs::write(&path, bad).unwrap();
    let rejected = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args(["font-metrics", "--font", path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("unsupported VVAR table version"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
}

#[test]
fn font_metrics_accepts_cvar_and_rejects_malformed_cvar() {
    let bytes = support::build_font_with_cvar(true);
    let stem = format!("latech-font-metrics-cvar-{}", std::process::id());
    let path = std::env::temp_dir().join(format!("{stem}.ttf"));
    fs::write(&path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args([
            "font-metrics",
            "--font",
            path.to_str().unwrap(),
            "--instance",
            "Bold",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("Variation: wght=700\n"), "{stdout}");
    assert!(stdout.contains("Ascender: 800\n"), "{stdout}");

    let mut bad = support::build_font_with_cvar(true);
    let (offset, _) = support::table_range(&bad, b"cvar");
    support::put_u16(&mut bad, offset, 2);
    fs::write(&path, bad).unwrap();
    let rejected = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args(["font-metrics", "--font", path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("unsupported cvar table version"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
}

#[test]
fn font_metrics_selects_stat_axis_value_instance_after_fvar() {
    let bytes = support::build_font_with_stat(true);
    let path = std::env::temp_dir().join(format!(
        "latech-font-metrics-stat-{}.ttf",
        std::process::id()
    ));
    fs::write(&path, bytes).unwrap();
    let run = |instance: &str| {
        Command::new(env!("CARGO_BIN_EXE_latech"))
            .args([
                "font-metrics",
                "--font",
                path.to_str().unwrap(),
                "--instance",
                instance,
            ])
            .output()
            .unwrap()
    };
    let heavy = run("Heavy");
    let bold = run("Bold");
    let _ = fs::remove_file(&path);
    let heavy_stdout = String::from_utf8_lossy(&heavy.stdout);
    let bold_stdout = String::from_utf8_lossy(&bold.stdout);
    assert!(heavy.status.success(), "{heavy_stdout}");
    assert!(bold.status.success(), "{bold_stdout}");
    assert!(
        heavy_stdout.contains("Variation: wght=700\n"),
        "{heavy_stdout}"
    );
    assert_eq!(heavy_stdout, bold_stdout);
}

#[test]
fn glyph_derives_varied_advance_from_gvar_phantoms_without_hvar() {
    let bytes = support::build_font_with_phantom_advances(false, false);
    let stem = format!("latech-glyph-no-hvar-{}", std::process::id());
    let font_path = std::env::temp_dir().join(format!("{stem}.ttf"));
    let svg_path = std::env::temp_dir().join(format!("{stem}.svg"));
    fs::write(&font_path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args([
            "glyph",
            "A",
            "--font",
            font_path.to_str().unwrap(),
            "--variation",
            "wght=700",
            "--size",
            "1000",
            "-o",
            svg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let _ = fs::remove_file(&font_path);
    let _ = fs::remove_file(&svg_path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("advance 630.000px"), "{stdout}");
}

#[test]
fn glyph_applies_avar_version2_coordinates() {
    let bytes = support::build_font_with_avar2(true, true);
    let stem = format!("latech-glyph-avar2-{}", std::process::id());
    let font_path = std::env::temp_dir().join(format!("{stem}.ttf"));
    let svg_path = std::env::temp_dir().join(format!("{stem}.svg"));
    fs::write(&font_path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args([
            "glyph",
            "A",
            "--font",
            font_path.to_str().unwrap(),
            "--variation",
            "wght=900",
            "--size",
            "1000",
            "-o",
            svg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let _ = fs::remove_file(&font_path);
    let _ = fs::remove_file(&svg_path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("advance 525.000px"), "{stdout}");
}

#[test]
fn font_metrics_accepts_hvar_side_bearing_maps_and_rejects_malformed_maps() {
    let base = support::build_font(true, false);
    let with_maps = support::build_font(true, true);
    let stem = format!("latech-hvar-side-bearings-{}", std::process::id());
    let base_path = std::env::temp_dir().join(format!("{stem}-base.ttf"));
    let map_path = std::env::temp_dir().join(format!("{stem}-maps.ttf"));
    fs::write(&base_path, base).unwrap();
    fs::write(&map_path, with_maps).unwrap();
    let run = |font: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_latech"))
            .args([
                "font-metrics",
                "--font",
                font.to_str().unwrap(),
                "--instance",
                "Bold",
            ])
            .output()
            .unwrap()
    };
    let base_output = run(&base_path);
    let map_output = run(&map_path);
    let _ = fs::remove_file(&base_path);
    assert!(map_output.status.success());
    assert_eq!(map_output.stdout, base_output.stdout);
    let mut bad_lsb = support::build_font(true, true);
    let (offset, _) = support::table_range(&bad_lsb, b"HVAR");
    support::put_u32(&mut bad_lsb, offset + 12, 10000);
    fs::write(&map_path, bad_lsb).unwrap();
    let rejected_lsb = run(&map_path);
    let _ = fs::remove_file(&map_path);
    assert!(!rejected_lsb.status.success());
    assert!(
        String::from_utf8_lossy(&rejected_lsb.stderr)
            .contains("HVAR left side-bearing map outside table"),
        "{}",
        String::from_utf8_lossy(&rejected_lsb.stderr)
    );
}

#[test]
fn font_metrics_prints_bundled_static_metrics_and_rejects_variations() {
    let output = Command::new(env!("CARGO_BIN_EXE_latech"))
        .arg("font-metrics")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(
        stdout.contains("Font: LibertinusSerif-Regular\n"),
        "{stdout}"
    );
    assert!(stdout.contains("UnitsPerEm: 1000\n"), "{stdout}");
    assert!(stdout.contains("Variation: none\n"), "{stdout}");
    assert!(stdout.contains("Ascender: 894\n"), "{stdout}");
    assert!(stdout.contains("Descender: -246\n"), "{stdout}");
    assert!(stdout.contains("CapHeight: 658\n"), "{stdout}");
    assert!(stdout.contains("XHeight: 429\n"), "{stdout}");
    assert!(stdout.contains("UnderlinePosition: -78\n"), "{stdout}");
    assert!(stdout.contains("UnderlineThickness: 40\n"), "{stdout}");

    let rejected = Command::new(env!("CARGO_BIN_EXE_latech"))
        .args(["font-metrics", "--variation", "wght=700"])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a variable font"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
}
