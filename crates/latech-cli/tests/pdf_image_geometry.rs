use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const PAGEBOXES: &[u8] = include_bytes!("../../latech-pdf/tests/fixtures/pageboxes.pdf");

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-page-geometry-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &[u8]) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_latech"))
            .current_dir(&self.0)
            .env_remove("LATECH_TEXLIVE_ROOT")
            .env_remove("LATECH_TIMINGS")
            .env_remove("LATECH_BUILD_CACHE")
            .env("PATH", "")
            .env("LATECH_CACHE_DIR", self.0.join("cache"))
            .args(args)
            .output()
            .unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const PDF_JOB: &str = include_str!("../../latech-pdf/tests/fixtures/page_geometry.tex");
const PDF_AUX: &str = "PX=1.00375pt,65782\nPX96=0.7528pt\nD1200=59203200\nD7=91750\nPB0=0\nEND=5\n";

const DVI_JOB: &str = include_str!("../../latech-pdf/tests/fixtures/page_geometry_dvi.tex");
const DVI_AUX: &str =
    "INIT=1.00375pt\nPX=0.7528pt,49336\nD1200=903.36914pt\nPB=0\nPB4=4\nRESTORED=0\n";

#[test]
fn source_pdf_and_dvi_cli_preserve_pagebox_and_px_dimen() {
    let project = Project::new();
    project.write("pageboxes.pdf", PAGEBOXES);
    project.write("job.tex", PDF_JOB.as_bytes());
    let pdf = project.run(&["source-pdf", "job.tex", "--pdftex-compat", "-o", "job.pdf"]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert_eq!(
        String::from_utf8_lossy(&project.read("page_geometry.aux")),
        PDF_AUX
    );
    let pdf_bytes = project.read("job.pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert_eq!(pdf_text.matches("/Type /Page /").count(), 7);
    for bbox in [
        "/BBox [0 0 300 200]",
        "/BBox [10 5 290 195]",
        "/BBox [20 10 280 190]",
        "/BBox [30 20 270 180]",
        "/BBox [40 30 260 170]",
    ] {
        assert!(pdf_text.contains(bbox), "missing {bbox}: {pdf_text}");
    }

    project.write("dvi.tex", DVI_JOB.as_bytes());
    let dvi = project.run(&["source-dvi", "dvi.tex", "--pdftex-compat", "-o", "dvi.dvi"]);
    assert!(dvi.status.success(), "{}", stderr(&dvi));
    assert_eq!(
        String::from_utf8_lossy(&project.read("page_geometry_dvi.aux")),
        DVI_AUX
    );
    let dvi_bytes = project.read("dvi.dvi");
    assert!(dvi_bytes.starts_with(&[0xf7, 0x02]));
    assert!(dvi_bytes.len() > 20);
}

#[test]
fn restored_pdftex_format_keeps_page_geometry_parameters() {
    let project = Project::new();
    project.write("pageboxes.pdf", PAGEBOXES);
    project.write("init.tex", b"\\catcode123=1 \\catcode125=2 \\dump\n");
    let format = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(format.status.success(), "{}", stderr(&format));

    project.write("job.tex", PDF_JOB.as_bytes());
    let pdf = project.run(&[
        "source-pdf",
        "job.tex",
        "--format",
        "layout.ltf",
        "-o",
        "job.pdf",
    ]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert_eq!(
        String::from_utf8_lossy(&project.read("page_geometry.aux")),
        PDF_AUX
    );
}
