#![cfg(target_os = "linux")]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const PAGE: &str = r"\shipout\hbox{\vrule width 1pt height 4pt}\end";
const WRITE: &str = r"\immediate\openout1=main.aux
\immediate\write1{hello}
\immediate\closeout1";

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-aux-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        project.write("init.tex", r"\catcode123=1 \catcode125=2 \dump");
        assert!(
            project
                .command()
                .args(["make-format", "init.tex", "-o", "init.ltf"])
                .output()
                .unwrap()
                .status
                .success()
        );
        project.document(WRITE);
        project
    }
    fn write(&self, path: &str, data: &str) {
        fs::write(self.0.join(path), data).unwrap();
    }
    fn document(&self, text: &str) {
        self.write("main.tex", &format!("{text}\n{PAGE}\n"));
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_latech"));
        command
            .current_dir(&self.0)
            .env_remove("LATECH_TEXLIVE_ROOT")
            .env_remove("LATECH_TIMINGS")
            .env_remove("LATECH_BUILD_CACHE")
            .env("PATH", "")
            .env("LATECH_CACHE_DIR", self.0.join("cache"));
        command
    }
    fn build(&self) -> Command {
        let mut command = self.command();
        command.args(["build", "main.tex", "--format", "init.ltf"]);
        command
    }
    /// Build with the cached engine state only. Finished results are covered
    /// separately, and would hide these layers.
    fn timed(&self, args: &[&str]) -> Output {
        for name in ["result", "forecast"] {
            let _ = fs::remove_dir_all(self.0.join("cache").join(name));
        }
        self.cached(args)
    }
    fn cached(&self, args: &[&str]) -> Output {
        self.build()
            .env("LATECH_BUILD_CACHE", "1")
            .env("LATECH_TIMINGS", "1")
            .args(args)
            .output()
            .unwrap()
    }
    fn run(&self, args: &[&str], expected: &str) {
        let output = self.timed(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stderr.contains(expected),
            "{stderr}"
        );
    }
    fn hit(&self) {
        // A wall-clock minute can tick between invocations.
        let mut result = self.timed(&[]);
        if String::from_utf8_lossy(&result.stderr).contains("Build cache saved") {
            result = self.timed(&[]);
        }
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success()
                && stderr.contains("Build cache hit, 1 execution")
                && !stderr.contains("Pass 2 execution"),
            "{stderr}"
        );
    }
    fn entries(&self) -> Vec<PathBuf> {
        fs::read_dir(self.0.join("cache/build"))
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().path())
            .collect()
    }
}

#[test]
fn hit_reexecutes_once_preserves_messages_and_carries_unwritten_files() {
    let project = Project::new();
    project.document(&format!(
        r"\message{{Warning: visible}}
\openin0=gen.fd
\ifeof0
\immediate\openout1=gen.fd
\immediate\write1{{carry}}
\immediate\closeout1
\fi
\closein0
{WRITE}"
    ));
    let normal = project.build().output().unwrap();
    assert!(normal.status.success());
    assert!(project.entries().is_empty());
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    project.run(&[], "Build cache saved");
    let entries = project.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        entries[0]
            .parent()
            .unwrap()
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let bytes = fs::read(&entries[0]).unwrap();
    for text in ["hello\n", "carry\n"] {
        assert!(bytes.windows(text.len()).any(|w| w == text.as_bytes()));
    }
    project.hit();
    fs::remove_file(project.0.join("main.pdf")).unwrap();
    let warm = project
        .build()
        .env("LATECH_BUILD_CACHE", "1")
        .output()
        .unwrap();
    assert_eq!(normal, warm);
    assert_eq!(pdf, fs::read(project.0.join("main.pdf")).unwrap());
    assert!(!project.0.join("main.aux").exists());
    assert!(!project.0.join("gen.fd").exists());
}

#[test]
fn replay_rechecks_every_lookup_and_the_initial_disk_state() {
    let p = Project::new();
    p.write("included.tex", r"\def\answer{a}");
    let body = format!("\\input included.tex\n\\openin0=absent.tex\n\\closein0\n{WRITE}");
    p.document(&body);
    p.run(&[], "Build cache saved");
    p.hit();
    let file = p.0.join("included.tex");
    let mtime = file.metadata().unwrap().modified().unwrap();
    p.write("included.tex", r"\def\answer{b}");
    fs::File::open(file).unwrap().set_modified(mtime).unwrap();
    p.run(&[], "Pass 2 execution");
    p.write("absent.tex", "present");
    p.run(&[], "Pass 2 execution");
    p.write("main.aux", "existing");
    p.run(&[], "Pass 2 execution");
    p.hit();
    p.write("main.aux", "modified");
    p.run(&[], "Pass 2 execution");
    p.document(&format!("\\relax\n{body}"));
    p.run(&[], "Pass 2 execution");
    p.run(&["-I", "."], "Pass 2 execution");
    assert_eq!(
        fs::read_to_string(p.0.join("main.aux")).unwrap(),
        "modified"
    );
}

#[test]
fn invalid_entries_are_silent_misses() {
    let p = Project::new();
    p.run(&[], "Build cache saved");
    let path = p.entries().pop().unwrap();
    let original = fs::read(&path).unwrap();
    for index in [0, 6, original.len() - 1] {
        let mut damaged = original.clone();
        damaged[index] ^= 1;
        if index < 8 {
            let end = damaged.len() - 32;
            let checksum = sha256::digest(&damaged[..end]);
            damaged[end..].copy_from_slice(&checksum);
        }
        fs::write(&path, damaged).unwrap();
        p.run(&[], "Pass 2 execution");
    }
    fs::write(&path, &original[..original.len() / 2]).unwrap();
    p.run(&[], "Pass 2 execution");
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    p.run(&[], "Pass 2 execution");
    p.hit();
}

#[test]
fn pass_limits_and_failed_publication_never_commit_a_seed() {
    let p = Project::new();
    p.document(
        r"\openin0=main.aux
\ifeof0 \def\result{a}\else \def\result{b}\fi
\closein0
\immediate\openout1=main.aux
\immediate\write1{\result}
\immediate\closeout1",
    );
    let args = ["--max-passes", "2"];
    let normal = p.build().args(args).output().unwrap();
    assert!(!normal.status.success());
    assert!(String::from_utf8_lossy(&normal.stderr).contains("did not stabilize"));
    let limited = || {
        p.build()
            .env("LATECH_BUILD_CACHE", "1")
            .args(args)
            .output()
            .unwrap()
    };
    assert_eq!(normal, limited());
    assert!(p.entries().is_empty());
    assert!(!p.timed(&["-o", "missing/main.pdf"]).status.success());
    assert!(p.entries().is_empty());
    p.run(&[], "Pass 3 execution");
    p.hit();
    let previous = fs::read(p.0.join("main.pdf")).unwrap();
    assert_eq!(normal, limited());
    assert_eq!(previous, fs::read(p.0.join("main.pdf")).unwrap());
}

#[test]
fn output_permissions_are_current_and_cached_files_are_never_published() {
    let p = Project::new();
    p.write("data.tex", r"\relax");
    p.document(&format!(
        "\\input data.tex\n{}",
        WRITE.replace("main.aux", "data.tex")
    ));
    let args = ["--managed-output", "data.tex"];
    p.run(&args, "Build cache saved");
    let ordinary = p.build().output().unwrap();
    assert!(!ordinary.status.success());
    assert_eq!(
        ordinary,
        p.build().env("LATECH_BUILD_CACHE", "1").output().unwrap()
    );
    assert_eq!(fs::read_to_string(p.0.join("data.tex")).unwrap(), r"\relax");
    fs::rename(p.0.join("data.tex"), p.0.join("protected.tex")).unwrap();
    symlink("protected.tex", p.0.join("data.tex")).unwrap();
    assert!(!p.timed(&args).status.success());
    assert_eq!(
        fs::read_to_string(p.0.join("protected.tex")).unwrap(),
        r"\relax"
    );
}

#[test]
fn volatile_inputs_and_disabled_cache_are_not_reused() {
    let p = Project::new();
    for input in [
        r"\message{\the\randomseed}\setrandomseed 4",
        r"\message{\uniformdeviate100}",
    ] {
        p.document(&format!("{input}\n{WRITE}"));
        p.run(&[], "Pass 2 execution");
        assert!(p.entries().is_empty());
    }
    p.document(WRITE);
    assert!(
        p.build()
            .env("LATECH_CACHE_DIR", "")
            .env("LATECH_BUILD_CACHE", "1")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(p.entries().is_empty());
}

#[test]
fn full_timestamp_changes_invalidate_an_otherwise_identical_fixed_point() {
    let p = Project::new();
    p.document(&format!("\\message{{Warning: \\pdfcreationdate}}\n{WRITE}"));
    p.run(&[], "Build cache saved");
    std::thread::sleep(std::time::Duration::from_secs(1));
    p.run(&[], "Pass 2 execution");
}

#[test]
fn failed_speculation_discards_the_seed_and_restarts_from_disk() {
    let p = Project::new();
    p.run(&[], "Build cache saved");
    let path = p.entries().pop().unwrap();
    let mut entry = fs::read(&path).unwrap();
    let index = entry
        .windows(6)
        .position(|bytes| bytes == b"hello\n")
        .unwrap();
    entry[index..index + 5].copy_from_slice(b"world");
    let end = entry.len() - 32;
    let checksum = sha256::digest(&entry[..end]);
    entry[end..].copy_from_slice(&checksum);
    fs::write(&path, entry).unwrap();
    let result = p.timed(&[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success()
            && stderr.contains("Pass 2 execution")
            && !stderr.contains("Build cache hit"),
        "{stderr}"
    );
    p.hit();
    assert!(!p.0.join("main.aux").exists());
}

#[path = "../src/source/auxiliary_cache/sha256.rs"]
mod sha256;

#[test]
fn earlier_pass_inputs_and_format_identity_are_required() {
    let p = Project::new();
    p.write("first.tex", r"\def\answer{a}");
    p.document(&format!(
        r"\openin0=main.aux
\ifeof0 \input first.tex \fi
\closein0
{WRITE}"
    ));
    p.run(&[], "Build cache saved");
    p.hit();
    p.write("first.tex", r"\def\answer{b}");
    p.run(&[], "Pass 2 execution");
    p.hit();
    p.write("init.tex", r"\catcode123=1 \catcode125=2 \def\a{a}\dump");
    assert!(
        p.command()
            .args(["make-format", "init.tex", "-o", "init.ltf"])
            .output()
            .unwrap()
            .status
            .success()
    );
    p.run(&[], "Pass 2 execution");
}

#[test]
fn oscillating_auxiliary_output_never_becomes_a_seed() {
    let p = Project::new();
    p.document(
        r"\count0=0
\openin0=main.aux
\ifeof0 \else \input main.aux \fi
\closein0
\immediate\openout1=main.aux
\ifnum\count0=0
\immediate\write1{\string\count0=1}
\else
\immediate\write1{\string\count0=0}
\fi
\immediate\closeout1",
    );
    let ordinary = p.build().output().unwrap();
    assert!(!ordinary.status.success());
    assert!(String::from_utf8_lossy(&ordinary.stderr).contains("did not stabilize"));
    assert_eq!(
        ordinary,
        p.build().env("LATECH_BUILD_CACHE", "1").output().unwrap()
    );
    assert!(p.entries().is_empty());
}

#[test]
fn size_only_probe_validates_content_and_private_entry_permissions() {
    let p = Project::new();
    p.write("size.bin", "first");
    p.document(&format!(
        r"\message{{Warning: \pdffilesize{{size.bin}}}}
{WRITE}"
    ));
    p.run(&[], "Build cache saved");
    p.hit();
    p.write("size.bin", "other");
    p.run(&[], "Pass 2 execution");
    p.hit();
    let path = p.entries().pop().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    p.run(&[], "Pass 2 execution");
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    p.hit();
}

impl Project {
    fn prefix(&self, before: &str, body: &str) {
        self.document(&format!(
            "\\catcode35=6 \\def\\begin#1{{\\message{{Warning: begin #1}}}}\n{before}\n\\begin{{document}}\n{body}\n{WRITE}"
        ));
    }
    fn checkpoint(&self) -> PathBuf {
        let mut files = fs::read_dir(self.0.join("cache/preamble")).unwrap();
        let path = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none());
        path
    }
    fn check_prefix(&self, args: &[&str], hit: bool) {
        let result = self.timed(args);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{stderr}");
        assert_eq!(stderr.contains("Preamble cache hit"), hit, "{stderr}");
        if !hit {
            assert!(stderr.contains("Preamble cache saved"), "{stderr}");
        }
    }
}

#[test]
fn checkpoint_replays_observations_and_relocates_diagnostics_after_body_edits() {
    let p = Project::new();
    p.write("included.tex", r"\def\answer{a}\message{Warning: included}");
    let before = "\\input included.tex\n\\openin0=absent.tex\n\\closein0";
    p.prefix(before, r"\message{Warning: first}");
    let cold = p.build().output().unwrap();
    assert!(cold.status.success());
    assert!(!p.0.join("cache/preamble").exists());
    p.check_prefix(&[], false);
    p.check_prefix(&[], true);
    assert_eq!(
        cold,
        p.build().env("LATECH_BUILD_CACHE", "1").output().unwrap()
    );
    for body in [r"\message{Warning: second, longer \answer}", r"\relax"] {
        p.prefix(before, body);
        let normal = p.build().output().unwrap();
        let pdf = fs::read(p.0.join("main.pdf")).unwrap();
        p.check_prefix(&[], true);
        assert_eq!(pdf, fs::read(p.0.join("main.pdf")).unwrap());
        assert_eq!(
            normal,
            p.build().env("LATECH_BUILD_CACHE", "1").output().unwrap()
        );
    }
    p.write("included.tex", r"\def\answer{b}\message{Warning: included}");
    p.check_prefix(&[], false);
    p.write("absent.tex", r"\relax");
    p.check_prefix(&[], false);
    p.prefix(&format!("\\relax\n{before}"), "");
    p.check_prefix(&[], false);
    p.check_prefix(&["-o", "alternate.pdf"], false);
    p.check_prefix(&["-o", "alternate.pdf"], true);
    p.write(
        "init.tex",
        r"\catcode123=1 \catcode125=2 \def\changed{a}\dump",
    );
    assert!(
        p.command()
            .args(["make-format", "init.tex", "-o", "init.ltf"])
            .output()
            .unwrap()
            .status
            .success()
    );
    p.check_prefix(&["-o", "alternate.pdf"], false);
}

#[test]
fn checkpoint_rejects_bad_envelopes_and_unsafe_permissions() {
    let p = Project::new();
    p.prefix(r"\message{Warning: once}", "");
    p.check_prefix(&[], false);
    let path = p.checkpoint();
    let bytes = fs::read(&path).unwrap();
    let inner = bytes.windows(5).position(|w| w == b"LTCHK").unwrap();
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    for offset in [
        0,
        8,
        inner,
        inner + 8,
        inner + 12,
        inner + 60,
        bytes.len() - 33,
        bytes.len() - 1,
    ] {
        let mut bad = bytes.clone();
        bad[offset] ^= 1;
        fs::write(&path, bad).unwrap();
        for entry in p.entries() {
            fs::remove_file(entry).unwrap();
        }
        p.check_prefix(&[], false);
    }
    for size in [0, 42, 96 * 1024 * 1024 + 1] {
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(size)
            .unwrap();
        for entry in p.entries() {
            fs::remove_file(entry).unwrap();
        }
        p.check_prefix(&[], false);
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    for entry in p.entries() {
        fs::remove_file(entry).unwrap();
    }
    p.check_prefix(&[], false);
    p.check_prefix(&[], true);
}

#[test]
fn automatically_seeded_prefix_does_not_persist() {
    let p = Project::new();
    p.prefix(r"\message{\the\randomseed}\setrandomseed 4", "");
    p.run(&[], "Pass 2 execution");
    assert!(
        fs::read_dir(p.0.join("cache/preamble"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn checkpoint_validates_tree_order_limits_and_negative_size_queries() {
    let p = Project::new();
    for tree in ["one", "two"] {
        fs::create_dir_all(p.0.join(tree).join("tex/latex/pkg")).unwrap();
        p.write(&format!("{tree}/ls-R"),"% ls-R -- filename database for kpathsea; do not change this line.\n./tex/latex/pkg:\nchoice.tex\n");
        p.write(
            &format!("{tree}/tex/latex/pkg/choice.tex"),
            &format!("\\message{{Warning: {tree}}}"),
        );
    }
    p.prefix(
        "\\input choice.tex\n\\message{Warning: \\pdffilesize{data.bin}}",
        "",
    );
    let first = ["--texmf-tree", "one", "--texmf-tree", "two"];
    let second = ["--texmf-tree", "two", "--texmf-tree", "one"];
    p.check_prefix(&first, false);
    p.check_prefix(&first, true);
    p.check_prefix(&second, false);
    p.write("data.bin", "new");
    p.check_prefix(&second, false);
    p.write("data.bin", "same length changed");
    p.check_prefix(&second, false);
    p.write("data.bin", "same length CHANGED");
    p.check_prefix(&second, false);
    let limited = [
        "--texmf-tree",
        "two",
        "--texmf-tree",
        "one",
        "--max-tokens",
        "4096",
    ];
    p.check_prefix(&limited, false);
    p.check_prefix(&limited, true);
}

#[test]
fn startup_only_date_allows_cross_second_hits_until_a_pass_uses_it() {
    let p = Project::new();
    p.write(
        "init.tex",
        r"\catcode123=1 \catcode125=2 \catcode95=11
        \everyjob{\edef\c_sys_timestamp_str{\pdfcreationdate}}\dump",
    );
    assert!(
        p.command()
            .args(["make-format", "init.tex", "-o", "init.ltf"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let before = r"\message{Warning: \the\year/\the\month/\the\day/\the\time}";
    p.prefix(before, "");
    p.run(&[], "Build cache saved");
    let across_second = || {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let result = p.timed(&[]);
        let log = String::from_utf8(result.stderr).unwrap();
        assert!(result.status.success(), "{log}");
        log
    };
    let mut log = across_second();
    if log.contains("Build cache saved") {
        log = across_second();
    }
    assert!(
        log.contains("Build cache hit, 1 execution") && log.contains("Preamble cache hit"),
        "{log}"
    );
    p.prefix(
        before,
        r"\message{Warning: \c_sys_timestamp_str/\pdfcreationdate}",
    );
    p.run(&[], "Build cache saved");
    log = across_second();
    if !log.contains("Preamble cache hit") {
        log = across_second();
    }
    assert!(
        log.contains("Preamble cache hit") && log.contains("Pass 2 execution"),
        "{log}"
    );
    let dates: Vec<_> = log.split("D:").skip(1).map(|date| &date[..15]).collect();
    assert!(
        dates.len() >= 2 && dates.iter().all(|d| *d == dates[0]),
        "{log}"
    );
    p.prefix(
        r"\edef\other{\c_sys_timestamp_str}",
        r"\message{Warning: \other}",
    );
    p.run(&[], "Build cache saved");
    log = across_second();
    assert!(
        !log.contains("Preamble cache hit") && log.contains("Pass 2 execution"),
        "{log}"
    );
    p.prefix(
        before,
        r"\openin0=main.aux
        \ifeof0\message{Warning: first pass \c_sys_timestamp_str}\fi
        \closein0",
    );
    p.run(&[], "Build cache saved");
    log = across_second();
    assert!(log.contains("Pass 2 execution"), "{log}");
    p.prefix(r"\message{\the\randomseed}\setrandomseed 4", "");
    let result = p.timed(&[]);
    let log = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && !log.contains("cache saved") && log.contains("Pass 2 execution"),
        "{log}"
    );
}

#[test]
fn auxiliary_history_checks_clock_reads_from_every_pass() {
    let project = Project::new();
    project.document(&format!(
        r"\openin0=main.aux
\ifeof0 \edef\first{{\the\time}}\else \message{{\the\year}}\fi
\closein0
{WRITE}"
    ));
    project.run(&[], "Build cache saved");
    let path = project.entries().pop().unwrap();
    let original = fs::read(&path).unwrap();
    let checksum = original.len() - 32;
    let registers = checksum - 4 - 64 - 32;
    let saved: [i64; 4] = std::array::from_fn(|i| {
        let start = registers + 8 * i;
        i64::from_le_bytes(original[start..start + 8].try_into().unwrap())
    });
    assert!(saved[0] > 0);
    assert_eq!(&saved[1..3], &[-1, -1]);
    assert!((0..1440).contains(&saved[3]));

    for (index, value, repair) in [
        (3, -1, false),
        (3, (saved[3] + 60) % 1440, true),
        (0, -1, true),
        (1, -2, true),
    ] {
        let mut bytes = original.clone();
        let start = registers + 8 * index;
        bytes[start..start + 8].copy_from_slice(&value.to_le_bytes());
        if repair {
            let hash = sha256::digest(&bytes[..checksum]);
            bytes[checksum..].copy_from_slice(&hash);
        }
        fs::write(&path, bytes).unwrap();
        project.run(&[], "Pass 2 execution");
    }
    project.hit();
}

const READ_AUX: &str = r"\openin0=main.aux
\ifeof0 \message{Warning: no auxiliary file}\else \closein0 \input main.aux \fi
\closein0";
const DEFINE: &str = r"\immediate\openout1=main.aux
\immediate\write1{\string\def\string\answer{1}}
\immediate\closeout1";

impl Project {
    /// Run the default build twice, once with timings to count executed passes.
    fn passes(&self, args: &[&str]) -> (Output, Vec<u8>, usize) {
        let pdf = self.0.join("main.pdf");
        let _ = fs::remove_file(&pdf);
        let output = self.build().args(args).output().unwrap();
        let bytes = fs::read(pdf).unwrap_or_default();
        let timed = self
            .build()
            .env("LATECH_TIMINGS", "1")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.stdout, timed.stdout);
        let log = String::from_utf8_lossy(&timed.stderr).into_owned();
        (output, bytes, log.matches(" execution in ").count())
    }
}

#[test]
fn a_repeated_pass_runs_once_and_publishes_the_same_result() {
    for prefix in [
        "",
        "\\catcode35=6 \\def\\begin#1{}\\input included.tex\n\\begin{document}",
        // An open stream prevents a snapshot, so the journal covers the pass.
        "\\catcode35=6 \\def\\begin#1{}\\openin3=included.tex\n\\begin{document}",
    ] {
        let p = Project::new();
        p.write("included.tex", r"\message{Warning: included}");
        p.document(&format!("{prefix}\n{READ_AUX}\n{DEFINE}"));
        let (clean, pdf, executed) = p.passes(&["--verbose"]);
        assert!(clean.status.success());
        assert_eq!(executed, 2, "{prefix}");
        p.write("main.aux", "\\def\\answer{1}\n");
        for args in [
            &["--verbose"][..],
            &["--verbose", "--max-passes", "2"],
            &["--verbose", "--max-tokens", "100000"],
        ] {
            let (warm, bytes, executed) = p.passes(args);
            assert_eq!(executed, 1, "{prefix} {args:?}");
            assert_eq!(clean.stdout, warm.stdout);
            assert_eq!(pdf, bytes);
            assert!(
                String::from_utf8_lossy(&warm.stdout)
                    .contains("Auxiliary files stable after 2 passes.")
            );
        }
        assert_eq!(
            fs::read(p.0.join("main.aux")).unwrap(),
            b"\\def\\answer{1}\n"
        );
    }
}

#[test]
fn a_pass_runs_again_unless_its_inputs_and_state_repeat() {
    let p = Project::new();
    p.write("main.aux", "\\def\\answer{1}\n");
    let document = format!("{READ_AUX}\n{DEFINE}");
    p.document(&document);
    assert_eq!(p.passes(&[]).2, 1);

    for input in [
        r"\message{\the\randomseed}\setrandomseed 4",
        r"\message{\uniformdeviate100}",
    ] {
        p.document(&format!("{input}\n{document}"));
        assert_eq!(p.passes(&[]).2, 2, "{input}");
    }
    p.document(&format!(
        "\\setrandomseed 4 \\message{{\\uniformdeviate100 \\pdfcreationdate}}\n{document}"
    ));
    assert_eq!(p.passes(&[]).2, 1);

    // The second pass sees the first pass's file in place of a size or absence.
    p.document(&format!(
        "\\message{{\\pdffilesize{{other.aux}}}}\n{document}\n\\immediate\\openout2=other.aux \\immediate\\closeout2"
    ));
    assert_eq!(p.passes(&[]).2, 2);

    p.document(&document);
    p.write("main.aux", "\\def\\answer{2}\n");
    assert_eq!(p.passes(&[]).2, 2);

    p.write("main.aux", "\\def\\answer{1}\n");
    p.document(&format!("{document}\n\\undefined"));
    let (failed, pdf, _) = p.passes(&[]);
    assert!(!failed.status.success() && pdf.is_empty());
}

impl Project {
    /// Let earlier writes age past the timestamp granularity of an entry.
    fn settle(&self) {
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
    fn result(&self) -> Option<PathBuf> {
        let mut files = fs::read_dir(self.0.join("cache/result")).ok()?;
        let path = files.next()?.unwrap().path();
        assert!(files.next().is_none());
        Some(path)
    }
    /// Run a build and report whether it reused a finished result.
    fn reused(&self, args: &[&str]) -> bool {
        self.settle();
        let output = self.cached(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let reused = stderr.contains("Build result reused");
        assert_ne!(reused, stderr.contains(" execution"), "{stderr}");
        reused
    }
    /// A change must cause one real build, whose result is then reusable.
    fn rebuilds(&self, change: &str) {
        assert!(!self.reused(&[]), "{change}");
        assert!(self.reused(&[]), "{change}");
    }
}

#[test]
fn unchanged_builds_reuse_the_published_result() {
    let p = Project::new();
    p.document(&format!("\\message{{Warning: visible}}\n{WRITE}"));
    let normal = p.build().output().unwrap();
    assert!(normal.status.success());
    let pdf = fs::read(p.0.join("main.pdf")).unwrap();
    assert_eq!(p.result(), None);
    p.rebuilds("first build");
    let entry = p.result().unwrap();
    for (path, mode) in [(entry.as_path(), 0o600), (entry.parent().unwrap(), 0o700)] {
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, mode);
    }
    for damage in [false, true] {
        if damage {
            p.write("main.pdf", "replaced");
        } else {
            fs::remove_file(p.0.join("main.pdf")).unwrap();
        }
        let warm = p.build().env("LATECH_BUILD_CACHE", "1").output().unwrap();
        assert_eq!(normal, warm);
        assert_eq!(pdf, fs::read(p.0.join("main.pdf")).unwrap());
        assert!(!p.0.join("main.aux").exists());
    }
    // Options and an ordinary build never see the entry.
    assert!(!p.reused(&["-I", "."]));
    assert!(!p.reused(&["--verbose"]));
    let ordinary = p.build().env("LATECH_TIMINGS", "1").output().unwrap();
    assert!(String::from_utf8_lossy(&ordinary.stderr).contains("Pass 1 execution"));
}

#[test]
fn a_result_requires_every_consulted_path_to_be_unchanged() {
    let p = Project::new();
    fs::create_dir(p.0.join("sub")).unwrap();
    p.write("sub/included.tex", r"\def\answer{a}");
    p.write("size.bin", "first");
    let body = format!(
        "\\input sub/included.tex\n\\message{{\\pdffilesize{{size.bin}}}}\n\\openin0=absent.tex\n\\closein0\n{WRITE}"
    );
    p.document(&body);
    p.rebuilds("first build");

    let file = p.0.join("sub/included.tex");
    let mtime = file.metadata().unwrap().modified().unwrap();
    p.write("sub/included.tex", r"\def\answer{b}");
    fs::File::open(&file).unwrap().set_modified(mtime).unwrap();
    p.rebuilds("same size and modification time");
    p.write("size.bin", "other");
    p.rebuilds("size probe");
    p.write("absent.tex", "present");
    p.rebuilds("new file");
    p.write("main.aux", "existing");
    p.rebuilds("intermediate file");
    p.document(&format!("\\relax\n{body}"));
    p.rebuilds("document");
    p.write("unrelated.tex", "ignored");
    assert!(p.reused(&[]));

    fs::rename(p.0.join("sub"), p.0.join("moved")).unwrap();
    symlink("moved", p.0.join("sub")).unwrap();
    p.rebuilds("directory replaced by a link to itself");
    p.write("init.tex", r"\catcode123=1 \catcode125=2 \def\a{a}\dump");
    let format = p
        .command()
        .args(["make-format", "init.tex", "-o", "init.ltf"])
        .output()
        .unwrap();
    assert!(format.status.success());
    p.rebuilds("format");

    let entry = p.result().unwrap();
    let original = fs::read(&entry).unwrap();
    for index in [0, 9, 60, original.len() / 2, original.len() - 1] {
        let mut damaged = original.clone();
        damaged[index] ^= 1;
        fs::write(&entry, damaged).unwrap();
        assert!(!p.reused(&[]), "byte {index}");
    }
    fs::write(&entry, &original[..original.len() / 2]).unwrap();
    p.rebuilds("truncated entry");
}

#[test]
fn reused_results_only_replace_an_unshared_output() {
    let p = Project::new();
    p.rebuilds("first build");
    let pdf = p.0.join("main.pdf");
    fs::hard_link(&pdf, p.0.join("other.pdf")).unwrap();
    assert!(!p.reused(&[]));
    // That build replaced the shared name with a new file.
    assert!(p.reused(&[]));
    // Publication through a link keeps its ordinary meaning.
    fs::remove_file(&pdf).unwrap();
    symlink("other.pdf", &pdf).unwrap();
    assert!(!p.reused(&[]));
    // A document that inspects its own output has no reusable result.
    p.document(&format!(
        "\\openin0=main.pdf\n\\closein0\n\\message{{\\pdffilesize{{main.pdf}}}}\n{WRITE}"
    ));
    fs::remove_file(&pdf).unwrap();
    p.settle();
    p.cached(&[]);
    p.settle();
    let output = p.cached(&[]);
    assert!(!String::from_utf8_lossy(&output.stderr).contains("Build result reused"));
}

#[test]
fn volatile_or_unsettled_builds_store_no_result() {
    let p = Project::new();
    for input in [
        r"\message{\the\randomseed}\setrandomseed 4",
        r"\message{\pdfcreationdate}",
    ] {
        p.document(&format!("{input}\n{WRITE}"));
        assert!(!p.reused(&[]), "{input}");
        assert_eq!(p.result(), None, "{input}");
    }
    p.document(&format!("\\message{{\\the\\year}}\n{WRITE}"));
    p.rebuilds("calendar register");
    let _ = fs::remove_dir_all(p.0.join("cache/result"));
    // A file this new could change again without a new timestamp.
    p.document(WRITE);
    assert!(p.cached(&[]).status.success());
    assert_eq!(p.result(), None);
    p.document(&format!("{WRITE}\n\\undefined"));
    p.settle();
    assert!(!p.cached(&[]).status.success());
    assert_eq!(p.result(), None);
}

/// Three passes: the first writes `first`, later ones write `later`.
fn chain(first: &str, later: &str, extra: &str) -> String {
    format!(
        r"\message{{Warning: {extra}}}\endlinechar=-1
\openin0=main.aux\relax
\ifeof0 \def\new{{{first}}}\else\read0 to\old\def\new{{{later}}}\fi
\closein0
\message{{Warning: writes \new}}
\immediate\openout1=main.aux\relax
\immediate\write1{{\new}}
\immediate\closeout1
\shipout\hbox{{\vrule width 2pt height 4pt}}"
    )
}

#[test]
fn passes_run_ahead_only_count_while_their_inputs_were_real() {
    if std::thread::available_parallelism().unwrap().get() < 3 {
        return;
    }
    let p = Project::new();
    p.document(&chain("a", "b", "one"));
    p.run(&[], "Pass 3 execution");
    let edits = [
        (chain("a", "b", "two"), Some("Accepted 2 of 2")),
        (chain("a", "c", "two"), Some("Accepted 2 of 2")),
        (chain("d", "c", "two"), Some("Accepted 1 of 2")),
        // Both passes write the same text, so the second is already stable.
        (chain("c", "c", "two"), Some("Accepted 1 of 2")),
        (chain("c", "c", "three"), Some("Accepted 1 of 1")),
        (chain("a", "b", "three"), Some("Accepted 1 of 1")),
        (chain("a", "b", r"\undefined"), Some("Accepted 0 of 2")),
        (chain("a", "b", "four"), Some("Accepted 2 of 2")),
        (r"\relax".to_owned(), Some("Accepted 0 of 2")),
        (r"\relax\relax".to_owned(), None),
    ];
    for (text, accepted) in edits {
        p.document(&text);
        let _ = fs::remove_file(p.0.join("main.pdf"));
        let ordinary = p.build().output().unwrap();
        let pdf = fs::read(p.0.join("main.pdf")).ok();
        let _ = fs::remove_file(p.0.join("main.pdf"));
        let ahead = p.cached(&[]);
        let log = String::from_utf8(ahead.stderr).unwrap();
        assert_eq!(pdf, fs::read(p.0.join("main.pdf")).ok(), "{text}\n{log}");
        assert_eq!(ordinary.status, ahead.status, "{text}\n{log}");
        assert_eq!(ordinary.stdout, ahead.stdout, "{text}\n{log}");
        for line in String::from_utf8(ordinary.stderr).unwrap().lines() {
            assert!(log.contains(line), "{text}\n{line}\n{log}");
        }
        match accepted {
            Some(message) => assert!(log.contains(message), "{text}\n{log}"),
            None => assert!(!log.contains("Accepted"), "{text}\n{log}"),
        }
    }
}
