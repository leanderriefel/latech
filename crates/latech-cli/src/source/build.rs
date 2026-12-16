//! Stock document builds. The project never participates in kernel capture.
use super::{Config, Initialized};
use crate::{native_format, texmf::TreePaths};
use latech_core::{MAX_NATIVE_FORMAT_BYTES, SourceMap, TexFormat, TexInputMode};
use std::{
    collections::HashSet,
    env,
    error::Error,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

const DRIVER: &str = "tex/latex/tex-ini-files/pdflatex.ini";
const INIT_TOKENS: usize = 640_000_000;
pub(super) const HELP: &str = "\
Usage: latech build [paper.tex | directory] [-o paper.pdf] [--texlive-root directory] [--format saved.ltf]
       [--fresh] [--verbose] [--max-passes count] [--bibtex] [-I directory]

Compile a LaTeX project to PDF. A directory selects main.tex or its single
top-level .tex file. Without a path, use the current directory.
Automatic builds use TeX Live source files and resolve references and BibTeX
in memory. Existing intermediate files stay on disk unchanged.
An existing BBL is used as supplied. --bibtex explicitly rebuilds and writes it.
--fresh rebuilds the private format. --verbose includes engine messages.
--max-tokens changes the per-pass document budget (default 160000000).
Set LATECH_TIMINGS=1 to print setup, pass and output timings to stderr.
Set LATECH_TEXLIVE_ROOT for an installation outside PATH. Use source-pdf
for explicit initialization and publication of all generated files.
";

pub(super) struct Stock {
    driver: PathBuf,
    cache: Option<PathBuf>,
    fresh: bool,
    started: SystemTime,
}

pub(super) fn project(path: PathBuf) -> Result<PathBuf, Box<dyn Error>> {
    if !path.is_dir() {
        return Ok(path);
    }
    let main = path.join("main.tex");
    if main.is_file() {
        return Ok(main);
    }
    let mut candidate = None;
    for entry in fs::read_dir(&path)? {
        let file = entry?.path();
        if file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tex"))
            && file.is_file()
        {
            if candidate.is_some() {
                return Err(format!(
                    "multiple .tex files in '{}'. Run latech build with the main file path",
                    path.display()
                )
                .into());
            }
            candidate = Some(file);
        }
    }
    candidate.ok_or_else(|| format!("no .tex file found in {}", path.display()).into())
}

fn discover(paths: &mut TreePaths) -> Result<(), String> {
    if !paths.is_empty() {
        return Ok(());
    }
    if let Some(dir) = env::var_os("LATECH_TEXLIVE_ROOT").filter(|p| !p.is_empty()) {
        return paths.add_installation(Some(dir));
    }
    // Resolve resources only. Never invoke a program found on PATH.
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path).filter(|p| p.is_absolute()) {
            #[cfg(unix)]
            let dir = fs::canonicalize(&dir).unwrap_or(dir);
            let Some(bin) = dir.parent().filter(|p| p.ends_with("bin")) else {
                continue;
            };
            let Some(root) = bin.parent() else { continue };
            if root.join("texmf-dist").join(DRIVER).is_file()
                && root.join("texmf-var/ls-R").is_file()
                && root.join("texmf-dist/ls-R").is_file()
            {
                return paths.add_installation(Some(root.as_os_str().to_owned()));
            }
        }
    }
    Ok(())
}

pub(super) fn configure(
    config: &mut Config,
    paths: &mut TreePaths,
) -> Result<Option<Stock>, Box<dyn Error>> {
    if !config
        .output
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err("build expects a .pdf output path".into());
    }
    if !config.input.is_file() {
        return Err(format!("cannot open document {}", config.input.display()).into());
    }
    if config.init.is_some() {
        return Err(
            "use source-pdf --init for a custom initializer, or build --format for a saved format"
                .into(),
        );
    }
    config.passes.rerun = true;
    config.passes.auto_bibtex = !config.passes.bibtex;
    config.limits.tokens.get_or_insert(160_000_000);
    discover(paths)?;
    if config.format.is_some() {
        if config.fresh {
            return Err(
                "--fresh rebuilds the stock format and cannot be used with --format".into(),
            );
        }
        return Ok(None);
    }
    config.input_mode = Some(native_format::initialization_mode(config.input_mode, true)?);
    let driver = paths
        .paths()
        .map(|tree| tree.join(DRIVER))
        .find(|p| p.is_file())
        .ok_or(concat!(
            "could not find pdflatex.ini. Set LATECH_TEXLIVE_ROOT or pass ",
            "--texlive-root with the directory containing texmf-var and texmf-dist"
        ))?;
    let driver = fs::canonicalize(driver)?;
    if !paths.paths().any(|tree| driver.starts_with(tree)) {
        return Err("pdflatex.ini resolves outside the selected TeX trees".into());
    }
    let cache = cache_root().filter(|p| p.is_absolute()).map(|root| {
        let mut key = DefaultHasher::new();
        paths.hash(&mut key);
        root.join(format!("pdflatex-{:016x}.cache", key.finish()))
    });
    Ok(Some(Stock {
        driver,
        cache,
        fresh: config.fresh,
        started: SystemTime::now(),
    }))
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn cache_root() -> Option<PathBuf> {
    if env::var_os("LATECH_CACHE_DIR").is_some() {
        return variable("LATECH_CACHE_DIR");
    }
    if cfg!(windows) {
        variable("LOCALAPPDATA").map(|p| p.join("Latech/Cache"))
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|p| p.join("Library/Caches/latech"))
    } else {
        variable("XDG_CACHE_HOME")
            .or_else(|| env::home_dir().map(|p| p.join(".cache")))
            .map(|p| p.join("latech"))
    }
}

impl Stock {
    // The fingerprint is a freshness check. The engine independently verifies
    // the snapshot checksum, allocation limits, references and opcode table.
    fn fingerprint(&self, map: &SourceMap, paths: &TreePaths, capturing: bool) -> io::Result<u64> {
        let mut hash = DefaultHasher::new();
        "pdflatex-cache-v1".hash(&mut hash);
        TexFormat::producer_id().hash(&mut hash);
        paths.hash(&mut hash);
        let mut seen = HashSet::new();
        let mut buf = Vec::new();
        let mut left = 128 * 1024 * 1024;
        let mut check =
            |path: &Path, original: Option<&[u8]>, len: Option<usize>| -> io::Result<()> {
                if !path.is_absolute() || !paths.paths().any(|tree| path.starts_with(tree)) {
                    return Err(io::Error::other(format!(
                        "format input outside installation: {}",
                        path.display()
                    )));
                }
                if seen.contains(path) {
                    return Ok(());
                }
                let canonical = fs::canonicalize(path)?;
                let meta = fs::metadata(path)?;
                if canonical != path
                    || !meta.is_file()
                    || len.is_some_and(|n| n as u64 != meta.len())
                    || (capturing && meta.modified()? >= self.started)
                {
                    return Err(io::Error::other(format!(
                        "format input changed: {}",
                        path.display()
                    )));
                }
                seen.insert(path.to_owned());
                path.hash(&mut hash);
                buf.clear();
                fs::File::open(path)?.take(left + 1).read_to_end(&mut buf)?;
                if buf.len() as u64 > left || original.is_some_and(|original| original != buf) {
                    return Err(io::Error::other(format!(
                        "format input changed or too large: {}",
                        path.display()
                    )));
                }
                left -= buf.len() as u64;
                buf.hash(&mut hash);
                Ok(())
            };
        for root in paths.paths() {
            check(&root.join("ls-R"), None, None)?;
        }
        let scratch = self.driver.with_file_name("texsys.aux");
        for (i, file) in map.sources.iter().enumerate() {
            if map.generated_sources.contains(&i)
                || map.pseudo_sources.contains(&i)
                || (map.stream_sources.contains(&i) && Path::new(&file.path) == scratch)
            {
                continue;
            }
            check(Path::new(&file.path), map.source_bytes(file.span), None)?;
        }
        for file in &map.binary_sources {
            if file.path != "latech:device/windows/null" && file.path != "latech:device/unix/null" {
                check(Path::new(&file.path), None, Some(file.byte_len))?;
            }
        }
        Ok(hash.finish())
    }

    pub(super) fn restore(&self, paths: &TreePaths) -> Option<Initialized> {
        if self.fresh {
            return None;
        }
        let path = self.cache.as_ref()?;
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let file = fs::File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        let cap = MAX_NATIVE_FORMAT_BYTES + 8;
        if !meta.is_file() || meta.len() > cap as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(meta.len() as usize + 1).ok()?;
        file.take(cap as u64 + 1).read_to_end(&mut bytes).ok()?;
        let (payload, fingerprint) = bytes.split_last_chunk::<8>()?;
        let format = TexFormat::from_bytes(payload).ok()?;
        if format.input_mode() != TexInputMode::ClassicBytes
            || format
                .source_map()
                .main_source()
                .map(|f| Path::new(&f.path))
                != Some(&self.driver)
            || self.fingerprint(format.source_map(), paths, false).ok()?
                != u64::from_le_bytes(*fingerprint)
        {
            return None;
        }
        Some(Initialized {
            format: Box::new(format),
            map: SourceMap::default(),
            diagnostics: 0,
            format_input: Some((path.to_str()?.to_owned(), bytes.len())),
        })
    }

    fn save(
        &self,
        format: &TexFormat,
        paths: &TreePaths,
    ) -> Result<Option<(String, usize)>, Box<dyn Error>> {
        let Some(path) = &self.cache else {
            return Ok(None);
        };
        let digest = self.fingerprint(format.source_map(), paths, true)?;
        let mut bytes = format.to_bytes()?;
        bytes.extend_from_slice(&digest.to_le_bytes());
        fs::create_dir_all(path.parent().ok_or("invalid cache directory")?)?;
        latech_host::write_output(path, &bytes)?;
        Ok(Some((path.to_string_lossy().into_owned(), bytes.len())))
    }

    pub(super) fn capture(
        &self,
        config: &Config,
        paths: &TreePaths,
    ) -> Result<Initialized, Box<dyn Error>> {
        if config.verbose {
            eprintln!("Preparing LaTeX from {} …", self.driver.display());
        } else {
            eprintln!("Preparing LaTeX from TeX Live. This can take a minute.");
        }
        let captured = native_format::capture(
            &self.driver,
            &[],
            &config.trees,
            crate::ExecutionLimits {
                tokens: Some(INIT_TOKENS),
                ..Default::default()
            },
            TexInputMode::ClassicBytes,
            None,
            true,
        )?;
        if captured.diagnostics != 0 {
            super::super::report_project_diagnostics(&captured.map, None);
            return Err("LaTeX initialization failed".into());
        }
        // Initialization streams, including texsys.aux, remain private. Only
        // the immutable format is needed by a new document job.
        let format_input = self.save(&captured.format, paths).unwrap_or_else(|e| {
            eprintln!("latech: could not cache the format ({e}). Continuing in memory.");
            None
        });
        Ok(Initialized {
            format: Box::new(captured.format),
            map: SourceMap::default(),
            diagnostics: 0,
            format_input,
        })
    }
}
