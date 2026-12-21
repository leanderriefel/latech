use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const VERSION17: &[u8] = include_bytes!("../../latech-pdf/tests/fixtures/version17.pdf");
const GROUPED: &[u8] = include_bytes!("../../latech-pdf/tests/fixtures/grouped.pdf");
const ERRORLEVEL_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/inclusion_errorlevel.tex");
const ALIAS_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/inclusion_errorlevel_alias.tex");
const FAIL_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/inclusion_errorlevel_fail.tex");
const GROUP_WARNING_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/page_group_warning.tex");
const GROUP_SUPPRESSED_JOB: &str =
    include_str!("../../latech-pdf/tests/fixtures/page_group_suppressed.tex");
const DVI_JOB: &str = include_str!("../../latech-pdf/tests/fixtures/inclusion_controls_dvi.tex");

const ERRORLEVEL_AUX: &str = "INIT=0,0\nW1=0,0\nW2=0,0\nNEG=-1,0\nING=5,0\nOUT=-1,0\n";
const ALIAS_AUX: &str = "INIT=0,0\nA=1,0\nB=1,0\nC=-2,0\nD=-2,0\nE=-2,0\n";
const GROUP_WARNING_AUX: &str = "INIT=0\nSET=1\nIN=-2\nOUT=1\n";
const GROUP_SUPPRESSED_AUX: &str = "SUP=1\n";
const DVI_AUX: &str = "INIT=0,0,0\nSET=2,-3,4\nIN=-1,5,-2\nOUT=2,-3,4\n";

const VERSION_WARNING: &str =
    "PDF inclusion: found PDF version <1.7>, but at most version <1.4> allowed";
const ALIAS_WARNING: &str =
    r"Primitive \pdfoptionpdfinclusionerrorlevel is obsolete; use \pdfinclusionerrorlevel instead.";
const GROUP_WARNING: &str =
    "PDF inclusion: multiple pdfs with page group included in a single page";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-inclusion-controls-{}-{}",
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
fn source_pdf_and_dvi_cli_preserve_inclusion_controls() {
    let project = Project::new();
    project.write("version17.pdf", VERSION17);
    project.write("grouped.pdf", GROUPED);

    project.write("errorlevel.tex", ERRORLEVEL_JOB);
    let pdf = project.run(&[
        "source-pdf",
        "errorlevel.tex",
        "--pdftex-compat",
        "-o",
        "errorlevel.pdf",
    ]);
    assert!(pdf.status.success(), "{}", stderr(&pdf));
    assert_eq!(
        String::from_utf8_lossy(&project.read("inclusion_errorlevel.aux")),
        ERRORLEVEL_AUX
    );
    let warnings = stderr(&pdf);
    assert_eq!(warnings.matches(VERSION_WARNING).count(), 2, "{warnings}");
    let bytes = project.read("errorlevel.pdf");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("%PDF-1.4\n"), "{text}");
    assert_eq!(text.matches("/Type /Page /").count(), 3);

    project.write("alias.tex", ALIAS_JOB);
    let alias = project.run(&[
        "source-pdf",
        "alias.tex",
        "--pdftex-compat",
        "-o",
        "alias.pdf",
    ]);
    assert!(alias.status.success(), "{}", stderr(&alias));
    assert_eq!(
        String::from_utf8_lossy(&project.read("inclusion_errorlevel_alias.aux")),
        ALIAS_AUX
    );
    let warnings = stderr(&alias);
    assert_eq!(warnings.matches(ALIAS_WARNING).count(), 2, "{warnings}");
    assert!(!warnings.contains(VERSION_WARNING), "{warnings}");

    project.write("fail.tex", FAIL_JOB);
    let failed = project.run(&[
        "source-pdf",
        "fail.tex",
        "--pdftex-compat",
        "-o",
        "fail.pdf",
    ]);
    assert!(!failed.status.success());
    assert!(
        stderr(&failed).contains(VERSION_WARNING),
        "{}",
        stderr(&failed)
    );
    assert!(!project.0.join("fail.pdf").exists());

    project.write("group.tex", GROUP_WARNING_JOB);
    let group = project.run(&[
        "source-pdf",
        "group.tex",
        "--pdftex-compat",
        "-o",
        "group.pdf",
    ]);
    assert!(group.status.success(), "{}", stderr(&group));
    assert_eq!(
        String::from_utf8_lossy(&project.read("page_group_warning.aux")),
        GROUP_WARNING_AUX
    );
    let warnings = stderr(&group);
    assert_eq!(warnings.matches(GROUP_WARNING).count(), 1, "{warnings}");

    project.write("suppressed.tex", GROUP_SUPPRESSED_JOB);
    let suppressed = project.run(&[
        "source-pdf",
        "suppressed.tex",
        "--pdftex-compat",
        "-o",
        "suppressed.pdf",
    ]);
    assert!(suppressed.status.success(), "{}", stderr(&suppressed));
    assert_eq!(
        String::from_utf8_lossy(&project.read("page_group_suppressed.aux")),
        GROUP_SUPPRESSED_AUX
    );
    assert!(
        !stderr(&suppressed).contains(GROUP_WARNING),
        "{}",
        stderr(&suppressed)
    );

    project.write("dvi.tex", DVI_JOB);
    let dvi = project.run(&["source-dvi", "dvi.tex", "--pdftex-compat", "-o", "dvi.dvi"]);
    assert!(dvi.status.success(), "{}", stderr(&dvi));
    assert_eq!(
        String::from_utf8_lossy(&project.read("inclusion_controls_dvi.aux")),
        DVI_AUX
    );
    assert!(project.read("dvi.dvi").starts_with(&[0xf7, 0x02]));
}

#[test]
fn restored_pdftex_format_keeps_inclusion_controls_and_resets_page_group_warning() {
    let project = Project::new();
    project.write(
        "init.tex",
        "\\catcode123=1 \\catcode125=2\n\\pdfinclusionerrorlevel=1\n\\pdfsuppresswarningpagegroup=1\n\\dump\n",
    );
    let format = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(format.status.success(), "{}", stderr(&format));

    project.write("grouped.pdf", GROUPED);
    project.write("version17.pdf", VERSION17);
    project.write(
        "suppress.tex",
        "\\pdfoutput=1 \\pdfmajorversion=1 \\pdfminorversion=4\n\\pdfpagewidth=300bp \\pdfpageheight=200bp\n\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\immediate\\openout0=restored.aux\n\\immediate\\write0{V=\\the\\pdfinclusionerrorlevel,\\the\\pdfsuppresswarningpagegroup}\n\\pdfximage width 60bp height 40bp {grouped.pdf}\n\\pdfximage width 60bp height 40bp {grouped.pdf}\n\\shipout\\hbox{\\pdfrefximage 1\\hskip 10bp\\pdfrefximage 2}\n\\immediate\\closeout0\n\\end\n",
    );
    let suppress = project.run(&[
        "source-pdf",
        "suppress.tex",
        "--format",
        "layout.ltf",
        "-o",
        "suppress.pdf",
    ]);
    assert!(suppress.status.success(), "{}", stderr(&suppress));
    assert_eq!(
        String::from_utf8_lossy(&project.read("restored.aux")),
        "V=1,1\n"
    );
    assert!(
        !stderr(&suppress).contains(GROUP_WARNING),
        "{}",
        stderr(&suppress)
    );

    project.write(
        "fail.tex",
        "\\pdfoutput=1 \\pdfmajorversion=1 \\pdfminorversion=4\n\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\\pdfximage {version17.pdf}\n\\shipout\\hbox{\\pdfrefximage\\pdflastximage}\n\\end\n",
    );
    let failed = project.run(&[
        "source-pdf",
        "fail.tex",
        "--format",
        "layout.ltf",
        "-o",
        "fail.pdf",
    ]);
    assert!(!failed.status.success());
    assert!(
        stderr(&failed).contains(VERSION_WARNING),
        "{}",
        stderr(&failed)
    );
    assert!(!project.0.join("fail.pdf").exists());
}
