use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const CMR10_PFB: &[u8] = include_bytes!("../../../conformance/fixtures/type1/cmr10.pfb");
const WARNING: &str = r"Primitive \pdfmovechars is obsolete.";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-font-controls-{}-{}",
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

fn font_metrics(first: u8, last: u8) -> Vec<u8> {
    let count = usize::from(last - first + 1);
    let widths = count + 1;
    let params = 22;
    let header = 2usize;
    let words = 6 + header + count + widths + 3 + params;
    let mut bytes = Vec::with_capacity(words * 4);
    for value in [
        words,
        header,
        usize::from(first),
        usize::from(last),
        widths,
        1,
        1,
        1,
        0,
        0,
        0,
        params,
    ] {
        bytes.extend_from_slice(&(u16::try_from(value).unwrap()).to_be_bytes());
    }
    let mut table = vec![0_u32, 10 << 20];
    for index in 0..count {
        table.push(u32::try_from(index + 1).unwrap() << 24);
    }
    table.push(0);
    table.extend(std::iter::repeat_n(1 << 19, count));
    table.extend([0, 0, 0]);
    table.resize(words - 6, 0);
    for word in table {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

fn project_with_font() -> Project {
    let project = Project::new();
    project.write("single.tfm", font_metrics(65, 67));
    project.write("cmr10.pfb", CMR10_PFB);
    project
}

#[test]
fn source_pdf_and_dvi_preserve_font_controls() {
    let project = project_with_font();
    project.write(
        "job.tex",
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\immediate\openout0=font.aux
\pdfmovechars=1
\shipout\hbox{\f A}
\immediate\write0{AFTER=\the\pdfmovechars,\pdffontsize\f}
\pdfincludechars\f{BC}
\pdfmovechars=2
{\pdfmovechars=7 \pdfincludechars\f{BC}}
\immediate\write0{GROUP=\the\pdfmovechars}
\immediate\closeout0
\end
",
    );
    let pdf = project.run(&[
        "source-pdf",
        "job.tex",
        "--pdftex-compat",
        "-I",
        ".",
        "--font-map",
        "single=cmr10.pfb",
        "-o",
        "job.pdf",
    ]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert_eq!(
        String::from_utf8_lossy(&project.read("font.aux")),
        "AFTER=0,10.0pt\nGROUP=2\n"
    );
    let warnings = stderr(&pdf);
    assert_eq!(warnings.matches(WARNING).count(), 1, "{warnings}");
    let pdf_text = String::from_utf8_lossy(&project.read("job.pdf")).into_owned();
    assert!(
        pdf_text.contains("/Encoding << /Type /Encoding /Differences [0 /A /B /C ] >>"),
        "{pdf_text}"
    );
    assert!(pdf_text.contains("/Widths [ 500 500 500 ]"), "{pdf_text}");
    assert!(pdf_text.contains("/Font << /F"), "{pdf_text}");

    project.write(
        "unreferenced.tex",
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\pdfincludechars\f{AB}
\shipout\hbox{\vrule width10bp height5bp depth0pt}
\end
",
    );
    let unref = project.run(&[
        "source-pdf",
        "unreferenced.tex",
        "--pdftex-compat",
        "-I",
        ".",
        "--font-map",
        "single=cmr10.pfb",
        "-o",
        "unreferenced.pdf",
    ]);
    assert!(unref.status.success(), "{}", stderr(&unref));
    let unref_text = String::from_utf8_lossy(&project.read("unreferenced.pdf")).into_owned();
    assert!(
        unref_text.contains("/Encoding << /Type /Encoding /Differences [0 /A /B ] >>"),
        "{unref_text}"
    );
    assert!(unref_text.contains("/Widths [ 500 500 ]"), "{unref_text}");
    assert!(unref_text.contains("/Resources << >>"), "{unref_text}");
    assert!(!unref_text.contains("/Font <<"), "{unref_text}");

    project.write(
        "dvi.tex",
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=0
\pdfmovechars=5
\immediate\openout0=dvi.aux
\shipout\hbox{\f A}
\immediate\write0{AFTER=\the\pdfmovechars,\pdffontsize\f}
\immediate\closeout0
\end
",
    );
    let dvi = project.run(&[
        "source-dvi",
        "dvi.tex",
        "--pdftex-compat",
        "-I",
        ".",
        "-o",
        "dvi.dvi",
    ]);
    assert!(dvi.status.success(), "{}", stderr(&dvi));
    assert_eq!(
        String::from_utf8_lossy(&project.read("dvi.aux")),
        "AFTER=5,10.0pt\n"
    );
    assert!(!stderr(&dvi).contains(WARNING), "{}", stderr(&dvi));
    assert!(project.read("dvi.dvi").starts_with(&[0xf7, 0x02]));

    project.write(
        "fail.tex",
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=0
\pdfincludechars\f{A}
\end
",
    );
    let failed = project.run(&[
        "source-dvi",
        "fail.tex",
        "--pdftex-compat",
        "-I",
        ".",
        "-o",
        "fail.dvi",
    ]);
    assert!(!failed.status.success());
    assert!(
        stderr(&failed).contains(r"\pdfincludechars is unavailable in DVI mode"),
        "{}",
        stderr(&failed)
    );
    assert!(!project.0.join("fail.dvi").exists());
}

#[test]
fn restored_pdftex_format_keeps_font_size_and_movechars_controls() {
    let project = project_with_font();
    project.write(
        "init.tex",
        "\\catcode123=1 \\catcode125=2 \\pdfmovechars=2 \\dump\n",
    );
    let format = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(format.status.success(), "{}", stderr(&format));

    project.write(
        "job.tex",
        r"\catcode123=1 \catcode125=2
\font\f=single at 10pt
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfcompresslevel=0 \pdfobjcompresslevel=0 \pdfdecimaldigits=3
\immediate\openout0=restored.aux
\pdfincludechars\f{A}
\immediate\write0{AFTER=\the\pdfmovechars,\pdffontsize\f}
\shipout\hbox{\vrule width1bp height1bp}
\immediate\closeout0
\end
",
    );
    for pass in 0..2 {
        let pdf = project.run(&[
            "source-pdf",
            "job.tex",
            "--format",
            "layout.ltf",
            "-I",
            ".",
            "--font-map",
            "single=cmr10.pfb",
            "-o",
            "job.pdf",
        ]);
        assert!(pdf.status.success(), "pass {pass}: {}", stderr(&pdf));
        assert_eq!(
            String::from_utf8_lossy(&project.read("restored.aux")),
            "AFTER=0,10.0pt\n"
        );
        let warnings = stderr(&pdf);
        assert!(warnings.contains(WARNING), "pass {pass}: {warnings}");
    }
}
