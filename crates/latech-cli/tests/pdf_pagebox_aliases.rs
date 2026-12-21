use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const PAGEBOXES: &[u8] = include_bytes!("../../latech-pdf/tests/fixtures/pageboxes.pdf");
const ALIASES_JOB: &str = include_str!("../../latech-pdf/tests/fixtures/pagebox_aliases.tex");
const TRANSFER_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/pagebox_alias_transfer.tex");
const DVI_JOB: &str = include_str!("../../latech-pdf/tests/fixtures/pagebox_aliases_dvi.tex");

const ALIASES_AUX: &str = "INIT=0,0\nF1=4,0\nOUT=0,0\nNEG=-2\nOVR=5,6\n";
const TRANSFER_AUX: &str = "INIT=0,0\nT1=0,5\nT2=0,5\nING=0,2\nOUT=0,2\nNEG=0,-1\nZERO=0,-1\n";
const DVI_AUX: &str = "INIT=0,0\nSET=4,5\nIN=2,1\nOUT=4,5\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-pagebox-aliases-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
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

#[test]
fn source_pdf_and_dvi_cli_preserve_obsolete_pagebox_aliases() {
    let project = Project::new();
    project.write("pageboxes.pdf", PAGEBOXES);
    project.write("job.tex", ALIASES_JOB);
    let pdf = project.run(&["source-pdf", "job.tex", "--pdftex-compat", "-o", "job.pdf"]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert_eq!(
        String::from_utf8_lossy(&project.read("pagebox_aliases.aux")),
        ALIASES_AUX
    );
    let warnings = stderr(&pdf);
    assert_eq!(
        warnings
            .matches("Primitive \\pdfforcepagebox is obsolete")
            .count(),
        1,
        "{warnings}"
    );
    let pdf_text = String::from_utf8_lossy(&project.read("job.pdf")).into_owned();
    assert_eq!(pdf_text.matches("/Type /Page /").count(), 6, "{pdf_text}");
    for bbox in [
        "/BBox [30 20 270 180]",
        "/BBox [0 0 300 200]",
        "/BBox [10 5 290 195]",
        "/BBox [40 30 260 170]",
    ] {
        assert!(pdf_text.contains(bbox), "missing {bbox}: {pdf_text}");
    }

    project.write("transfer.tex", TRANSFER_JOB);
    let transfer = project.run(&[
        "source-pdf",
        "transfer.tex",
        "--pdftex-compat",
        "-o",
        "transfer.pdf",
    ]);
    assert!(transfer.status.success(), "{}", stderr(&transfer));
    assert_eq!(
        String::from_utf8_lossy(&project.read("pagebox_alias_transfer.aux")),
        TRANSFER_AUX
    );
    let warnings = stderr(&transfer);
    assert_eq!(
        warnings
            .matches("Primitive \\pdfoptionalwaysusepdfpagebox is obsolete")
            .count(),
        3,
        "{warnings}"
    );
    assert!(
        !warnings.contains("Primitive \\pdfforcepagebox is obsolete"),
        "{warnings}"
    );

    project.write("dvi.tex", DVI_JOB);
    let dvi = project.run(&["source-dvi", "dvi.tex", "--pdftex-compat", "-o", "dvi.dvi"]);
    assert!(dvi.status.success(), "{}", stderr(&dvi));
    assert_eq!(
        String::from_utf8_lossy(&project.read("pagebox_aliases_dvi.aux")),
        DVI_AUX
    );
    assert!(project.read("dvi.dvi").starts_with(&[0xf7, 0x02]));
}

#[test]
fn restored_pdftex_format_keeps_obsolete_pagebox_parameters() {
    let project = Project::new();
    project.write(
        "init.tex",
        "\\catcode123=1 \\catcode125=2\n\\pdfforcepagebox=4\n\\dump\n",
    );
    let format = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(format.status.success(), "{}", stderr(&format));

    project.write("pageboxes.pdf", PAGEBOXES);
    project.write(
        "job.tex",
        "\\pdfoutput=1 \\pdfpagewidth=300bp \\pdfpageheight=200bp\n\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\pdfximage {pageboxes.pdf}\\shipout\\hbox{\\pdfrefximage\\pdflastximage}\n\\end\n",
    );
    let pdf = project.run(&[
        "source-pdf",
        "job.tex",
        "--format",
        "layout.ltf",
        "-o",
        "job.pdf",
    ]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    let warnings = stderr(&pdf);
    assert_eq!(
        warnings
            .matches("Primitive \\pdfforcepagebox is obsolete")
            .count(),
        1,
        "{warnings}"
    );
    let pdf_bytes = project.read("job.pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.contains("/BBox [30 20 270 180]"), "{pdf_text}");
}
