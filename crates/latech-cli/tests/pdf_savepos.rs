use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-savepos-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &str) {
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

const PDF_JOB: &str = r"\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\immediate\openout0=savepos.aux
\setbox0=\hbox{\kern11bp\pdfsavepos\write0{P1=\the\pdflastxpos,\the\pdflastypos}\kern13bp\vrule width 8bp height 4bp depth 0pt}
\shipout\box0
\immediate\write0{A1=\the\pdflastxpos,\the\pdflastypos}
\immediate\closeout0
\end
";

const PDF_AUX: &str = "P1=2039234,10919773\nA1=2039234,10919773\n";

const DVI_JOB: &str = r"\catcode123=1 \catcode125=2
\pdfoutput=0
\pdfpagewidth=300bp \pdfpageheight=200bp
\hoffset=5bp \voffset=7bp
\immediate\openout0=savepos_dvi.aux
\setbox0=\hbox{\kern11bp\pdfsavepos\write0{D1=\the\pdflastxpos,\the\pdflastypos}\kern13bp\vrule width 8bp height 4bp depth 0pt}
\shipout\box0
\immediate\write0{A1=\the\pdflastxpos,\the\pdflastypos}
\immediate\closeout0
\end
";

const DVI_AUX: &str = "D1=5788793,7696467\nA1=5788793,7696467\n";

#[test]
fn source_pdf_and_dvi_cli_preserve_saved_positions() {
    let project = Project::new();
    project.write("job.tex", PDF_JOB);
    let pdf = project.run(&["source-pdf", "job.tex", "--pdftex-compat", "-o", "job.pdf"]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert!(
        String::from_utf8_lossy(&pdf.stdout).contains("Compiled 1 executed source page(s)"),
        "{}",
        String::from_utf8_lossy(&pdf.stdout)
    );
    assert_eq!(
        String::from_utf8_lossy(&project.read("savepos.aux")),
        PDF_AUX
    );
    let pdf_bytes = project.read("job.pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.contains("/MediaBox [0 0 300 200]"), "{pdf_text}");
    assert!(pdf_text.contains("44 166 8 4 re f"), "{pdf_text}");

    project.write("dvi.tex", DVI_JOB);
    let dvi = project.run(&["source-dvi", "dvi.tex", "--pdftex-compat", "-o", "dvi.dvi"]);
    assert!(dvi.status.success(), "{}", stderr(&dvi));
    assert!(
        String::from_utf8_lossy(&dvi.stdout).contains("Compiled 1 executed source page(s)"),
        "{}",
        String::from_utf8_lossy(&dvi.stdout)
    );
    assert_eq!(
        String::from_utf8_lossy(&project.read("savepos_dvi.aux")),
        DVI_AUX
    );
    let dvi_bytes = project.read("dvi.dvi");
    assert!(dvi_bytes.starts_with(&[0xf7, 0x02]));
    assert!(dvi_bytes.len() > 20);
}

#[test]
fn restored_pdftex_format_keeps_savepos_primitives() {
    let project = Project::new();
    project.write("init.tex", "\\catcode123=1 \\catcode125=2 \\dump\n");
    let format = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(format.status.success(), "{}", stderr(&format));

    project.write("job.tex", PDF_JOB);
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
        String::from_utf8_lossy(&project.read("savepos.aux")),
        PDF_AUX
    );
    let pdf_bytes = project.read("job.pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.contains("44 166 8 4 re f"), "{pdf_text}");
}
