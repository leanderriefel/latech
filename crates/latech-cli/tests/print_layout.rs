use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const SOURCE: &str = r"\catcode123=1 \catcode125=2 \catcode35=6
\def\Long{abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz}
\show\Long
\end
";
const NARROW: &str =
    "->abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345\n6789abcdefghijklmnopqrstuvwxyz.";
const WIDE: &str =
    "->abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz.";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-print-layout-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        project.write("job.tex", SOURCE);
        project.write("init.tex", "\\catcode123=1 \\catcode125=2 \\dump\n");
        project
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_latech"));
        command
            .current_dir(&self.0)
            .env_remove("LATECH_TEXLIVE_ROOT")
            .env_remove("LATECH_TIMINGS")
            .env_remove("LATECH_BUILD_CACHE")
            .env_remove("max_print_line")
            .env("PATH", "")
            .env("LATECH_CACHE_DIR", self.0.join("cache"));
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn expand_and_source_jobs_reject_invalid_max_print_line() {
    let project = Project::new();
    for args in [
        vec!["expand", "job.tex"],
        vec!["source-pdf", "job.tex", "-o", "job.pdf"],
    ] {
        let output = project
            .command()
            .env("max_print_line", "59")
            .args(&args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains("max_print_line must be between 60 and 1000000"),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn run_format_replay_and_expand_wrap_at_configured_max_print_line() {
    let project = Project::new();
    let init = project.run(&[
        "make-format",
        "init.tex",
        "--pdftex-compat",
        "-o",
        "layout.ltf",
    ]);
    assert!(init.status.success(), "{}", stderr(&init));

    let narrow = project
        .command()
        .env("max_print_line", "60")
        .args([
            "run-format",
            "--format",
            "layout.ltf",
            "job.tex",
            "--typeset",
        ])
        .output()
        .unwrap();
    assert!(stderr(&narrow).contains(NARROW), "{}", stderr(&narrow));
    assert!(!stderr(&narrow).contains(WIDE), "{}", stderr(&narrow));

    let wide = project
        .command()
        .env("max_print_line", "120")
        .args([
            "run-format",
            "--format",
            "layout.ltf",
            "job.tex",
            "--typeset",
        ])
        .output()
        .unwrap();
    assert!(stderr(&wide).contains(WIDE), "{}", stderr(&wide));

    let expanded = project
        .command()
        .env("max_print_line", "60")
        .args(["expand", "job.tex"])
        .output()
        .unwrap();
    assert!(stderr(&expanded).contains(NARROW), "{}", stderr(&expanded));
}
