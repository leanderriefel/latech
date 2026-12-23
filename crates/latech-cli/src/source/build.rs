//! Stock document builds. The project never participates in kernel capture.
use super::{Config, Initialized};
use crate::{
    native_format,
    texmf::{TreePaths, cache_root},
};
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
       [--fresh] [--verbose] [--max-passes count] [--bibtex] [--biber] [-I directory]

Compile a LaTeX project to PDF. A directory selects main.tex or its single
top-level .tex file. Without a path, use the current directory.
Automatic builds use TeX Live source files and resolve references, BibTeX and
BibLaTeX/Biber in memory. Existing intermediate files stay on disk unchanged.
An existing BBL is used as supplied. --bibtex or --biber explicitly rebuilds and
writes it.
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
    config.passes.auto_bibtex = !config.passes.bibtex && !config.passes.biber;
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

fn private_format_file(meta: &fs::Metadata) -> bool {
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 {
            return false;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if !fs::metadata("/proc/self").is_ok_and(|me| me.uid() == meta.uid()) {
            return false;
        }
    }
    true
}

fn private_cache_root(meta: &fs::Metadata) -> bool {
    if !meta.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o022 != 0 {
            return false;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if !fs::metadata("/proc/self").is_ok_and(|me| me.uid() == meta.uid()) {
            return false;
        }
    }
    true
}

enum FormatInput<'a> {
    Database(Option<(usize, DefaultHasher)>),
    Source(Option<&'a [u8]>),
    Binary(usize),
}

impl Stock {
    pub(super) fn cache_file(&self) -> Option<&Path> {
        self.cache.as_deref()
    }

    /// Installation files recorded by the format, in fingerprint order.
    fn recorded<'a>(
        &self,
        map: &'a SourceMap,
    ) -> impl Iterator<Item = (&'a Path, FormatInput<'a>)> {
        let scratch = self.driver.with_file_name("texsys.aux");
        let sources = map
            .sources
            .iter()
            .enumerate()
            .filter(move |(i, file)| {
                !(map.generated_sources.contains(i)
                    || map.pseudo_sources.contains(i)
                    || (map.stream_sources.contains(i) && Path::new(&file.path) == scratch))
            })
            .map(|(_, file)| {
                (
                    Path::new(&file.path),
                    FormatInput::Source(map.source_bytes(file.span)),
                )
            });
        let binaries = map
            .binary_sources
            .iter()
            .filter(|file| {
                file.path != "latech:device/windows/null" && file.path != "latech:device/unix/null"
            })
            .map(|file| (Path::new(&file.path), FormatInput::Binary(file.byte_len)));
        sources.chain(binaries)
    }

    pub(super) fn inputs<'a>(&self, map: &'a SourceMap) -> impl Iterator<Item = &'a Path> {
        self.recorded(map).map(|(path, _)| path)
    }

    // The fingerprint is a freshness check. The engine independently verifies
    // the snapshot checksum, allocation limits, references and opcode table.
    fn fingerprint(&self, map: &SourceMap, paths: &TreePaths, capturing: bool) -> io::Result<u64> {
        let mut hash = paths.stock_hasher();
        // Never wait on the tree worker here. On a slow read, validate from disk.
        let mut prefixes = if capturing {
            Vec::new()
        } else {
            paths.take_prefixes()
        }
        .into_iter();
        let mut seen = HashSet::new();
        let mut buf = [0; 16 * 1024];
        let mut left = 128 * 1024 * 1024;
        let mut check = |path: &Path, input: FormatInput| -> io::Result<()> {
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
                || matches!(input, FormatInput::Binary(n) if n as u64 != meta.len())
                || (capturing && meta.modified()? >= self.started)
            {
                return Err(io::Error::other(format!(
                    "format input changed: {}",
                    path.display()
                )));
            }
            seen.insert(path.to_owned());
            let changed_input = || {
                io::Error::other(format!(
                    "format input changed or too large: {}",
                    path.display()
                ))
            };
            if let FormatInput::Database(Some((size, prefix))) = input {
                if size as u64 != meta.len() || size as u64 > left {
                    return Err(changed_input());
                }
                left -= size as u64;
                hash = prefix;
                return Ok(());
            }
            let original = match input {
                FormatInput::Source(bytes) => bytes,
                _ => None,
            };
            path.hash(&mut hash);
            let mut file = fs::File::open(path)?.take(left + 1);
            // Keep the v1 byte-slice hash: one length prefix, then the payload.
            let expected = original.map_or(meta.len(), |bytes| bytes.len() as u64);
            (expected as usize).hash(&mut hash);
            let mut size = 0;
            let mut changed = false;
            loop {
                let n = match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                if let Some(bytes) = original {
                    changed |= bytes.get(size..size + n) != Some(&buf[..n]);
                }
                hash.write(&buf[..n]);
                size += n;
            }
            if size as u64 > left || size as u64 != expected || changed {
                return Err(changed_input());
            }
            left -= size as u64;
            Ok(())
        };
        for root in paths.paths() {
            check(&root.join("ls-R"), FormatInput::Database(prefixes.next()))?;
        }
        for (path, input) in self.recorded(map) {
            check(path, input)?;
        }
        Ok(hash.finish())
    }

    pub(super) fn restore(&self, paths: &TreePaths) -> Option<Initialized> {
        if self.fresh {
            return None;
        }
        let path = self.cache.as_ref()?;
        let root = path.parent()?.symlink_metadata().ok()?;
        if !private_cache_root(&root) || !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let file = fs::File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        let cap = MAX_NATIVE_FORMAT_BYTES + 8;
        if !private_format_file(&meta) || meta.len() > cap as u64 {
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
        let root = path.parent().ok_or("invalid cache directory")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)?;
        }
        #[cfg(not(unix))]
        fs::create_dir_all(root)?;
        if !private_cache_root(&root.symlink_metadata()?) {
            return Err(format!("cache directory is not private: {}", root.display()).into());
        }
        latech_host::write_private(path, &bytes)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use latech_core::{SourceFile, Span};
    use std::time::Duration;

    #[test]
    fn stock_restore_requires_an_intact_format_and_current_tree() {
        let root = env::temp_dir().join(format!("latech-restore-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let driver = root.join("driver.tex");
        let cache = root.join("format.cache");
        let database = root.join("ls-R");
        fs::write(&driver, r"\dump").unwrap();
        fs::write(&database, ".:\ndriver.tex\n").unwrap();
        let mut paths = TreePaths::default();
        paths.add_tree(Some(root.clone().into_os_string())).unwrap();
        let stock = Stock {
            driver: driver.clone(),
            cache: Some(cache.clone()),
            fresh: false,
            started: SystemTime::now() + Duration::from_secs(60),
        };
        let captured = native_format::capture(
            &driver,
            &[],
            &[],
            Default::default(),
            TexInputMode::ClassicBytes,
            None,
            true,
        )
        .unwrap();
        assert!(stock.restore(&paths).is_none());
        stock.save(&captured.format, &paths).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                cache.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(stock.restore(&paths).is_some());
        let mut bytes = fs::read(&cache).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for unsafe_root in [0o755, 0o775, 0o777] {
                fs::set_permissions(&root, fs::Permissions::from_mode(unsafe_root)).unwrap();
                assert_eq!(stock.restore(&paths).is_some(), unsafe_root == 0o755);
            }
            fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
            for unsafe_file in [0o644, 0o660, 0o666] {
                fs::set_permissions(&cache, fs::Permissions::from_mode(unsafe_file)).unwrap();
                assert!(stock.restore(&paths).is_none());
            }
            fs::set_permissions(&cache, fs::Permissions::from_mode(0o600)).unwrap();
            assert!(stock.restore(&paths).is_some());
        }
        for end in [0, 7, bytes.len() - 1] {
            fs::write(&cache, &bytes[..end]).unwrap();
            assert!(stock.restore(&paths).is_none());
        }
        for offset in [bytes.len() / 2, bytes.len() - 1] {
            bytes[offset] ^= 1;
            fs::write(&cache, &bytes).unwrap();
            assert!(stock.restore(&paths).is_none());
            bytes[offset] ^= 1;
        }
        fs::write(&cache, bytes).unwrap();
        fs::write(&database, ".:\nfolder.tex\n").unwrap();
        assert!(stock.restore(&paths).is_none());
        fs::remove_file(&database).unwrap();
        assert!(stock.restore(&paths).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::write(&database, ".:\ndriver.tex\n").unwrap();
            let fresh = root.join("private/cache/format.cache");
            let fresh_stock = Stock {
                driver: driver.clone(),
                cache: Some(fresh.clone()),
                fresh: false,
                started: SystemTime::now() + Duration::from_secs(60),
            };
            fresh_stock.save(&captured.format, &paths).unwrap();
            assert_eq!(
                fresh
                    .parent()
                    .unwrap()
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                fresh.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert!(fresh_stock.restore(&paths).is_some());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stock_fingerprint_preserves_v1_hash_and_rejects_stale_sources() {
        let root = env::temp_dir().join(format!("latech-stock-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let db = root.join("ls-R");
        let driver = root.join("driver.tex");
        let source = "0123456789".repeat(8193);
        fs::write(&driver, &source).unwrap();
        fs::write(&db, "% ls-R -- filename database for kpathsea; do not change this line.\n./tex/latex:\ndriver.tex\n").unwrap();
        let mut paths = TreePaths::default();
        paths.add_tree(Some(root.clone().into_os_string())).unwrap();
        let stock = Stock {
            driver: driver.clone(),
            cache: None,
            fresh: false,
            started: SystemTime::now() + Duration::from_secs(60),
        };
        let mut expected = DefaultHasher::new();
        "pdflatex-cache-v1".hash(&mut expected);
        TexFormat::producer_id().hash(&mut expected);
        paths.hash(&mut expected);
        db.hash(&mut expected);
        fs::read(&db).unwrap().hash(&mut expected);
        let mut map = SourceMap::default();
        assert_eq!(
            stock.fingerprint(&map, &paths, false).unwrap(),
            expected.finish()
        );
        map.sources.push(SourceFile {
            path: driver.to_str().unwrap().to_owned(),
            text: source.as_str().into(),
            span: Span {
                start: 0,
                end: source.len(),
            },
            included_from: None,
        });
        driver.hash(&mut expected);
        source.as_bytes().hash(&mut expected);
        assert_eq!(
            stock.fingerprint(&map, &paths, true).unwrap(),
            expected.finish()
        );
        let file = fs::File::options().write(true).open(&driver).unwrap();
        file.set_modified(stock.started + Duration::from_secs(60))
            .unwrap();
        drop(file);
        assert_eq!(
            stock.fingerprint(&map, &paths, false).unwrap(),
            expected.finish()
        );
        assert_eq!(
            stock
                .fingerprint(&map, &paths, true)
                .unwrap_err()
                .to_string(),
            format!("format input changed: {}", driver.display())
        );
        let mut changed = source.into_bytes();
        changed[65536] = b'!';
        fs::write(&driver, changed).unwrap();
        assert_eq!(
            stock
                .fingerprint(&map, &paths, false)
                .unwrap_err()
                .to_string(),
            format!("format input changed or too large: {}", driver.display())
        );
        fs::remove_file(&driver).unwrap();
        assert_eq!(
            stock.fingerprint(&map, &paths, false).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&db, &driver).unwrap();
            assert_eq!(
                stock
                    .fingerprint(&map, &paths, false)
                    .unwrap_err()
                    .to_string(),
                format!("format input changed: {}", driver.display())
            );
        }
        fs::remove_dir_all(root).unwrap();
    }
}
