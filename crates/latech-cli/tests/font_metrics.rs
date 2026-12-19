use std::process::Command;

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
