use latech_host::TexLiveTree;
use std::{
    env,
    ffi::OsString,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Mutex,
};

/// TeX and BibTeX use different namespaces within the same ordered roots.
#[derive(Default)]
pub(super) struct TreePaths {
    roots: Vec<(PathBuf, TreeSource)>,
    prefixes: Mutex<Vec<(usize, DefaultHasher)>>,
}

impl Hash for TreePaths {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.roots.hash(state);
    }
}

#[derive(Hash)]
enum TreeSource {
    Standalone,
    Installation,
}

impl TreePaths {
    pub fn add_tree(&mut self, value: Option<OsString>) -> Result<(), String> {
        let path = value.ok_or("--texmf-tree requires a directory containing ls-R")?;
        self.insert(directory(Path::new(&path))?, TreeSource::Standalone)
    }

    pub fn add_installation(&mut self, value: Option<OsString>) -> Result<(), String> {
        let path = value.ok_or("--texlive-root requires a TeX Live installation directory")?;
        let root = directory(Path::new(&path))?;
        for name in ["texmf-var", "texmf-dist"] {
            let tree = directory(&root.join(name))?;
            if !tree.starts_with(&root) || tree == root {
                return Err(format!(
                    "--texlive-root requires {name} inside {}, resolved to {}",
                    root.display(),
                    tree.display()
                ));
            }
            self.insert(tree, TreeSource::Installation)?;
        }
        Ok(())
    }

    fn insert(&mut self, path: PathBuf, source: TreeSource) -> Result<(), String> {
        if !self.paths().any(|existing| existing == path) {
            if self.roots.len() == 16 {
                return Err(
                    "at most 16 distinct TeX trees are allowed after expanding --texlive-root"
                        .into(),
                );
            }
            self.roots.push((path, source));
        }
        Ok(())
    }

    /// Distinguishes the ordered roots and their lookup rules.
    pub fn identity(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.hash(&mut hash);
        hash.finish()
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.roots.iter().map(|(path, _)| path.as_path())
    }

    pub fn into_paths(self) -> Vec<PathBuf> {
        self.roots.into_iter().map(|(path, _)| path).collect()
    }

    pub fn stock_hasher(&self) -> DefaultHasher {
        let mut hash = DefaultHasher::new();
        "pdflatex-cache-v1".hash(&mut hash);
        latech_core::TexFormat::producer_id().hash(&mut hash);
        self.hash(&mut hash);
        hash
    }

    pub fn take_prefixes(&self) -> Vec<(usize, DefaultHasher)> {
        std::mem::take(&mut *self.prefixes.lock().unwrap())
    }

    fn read(&self) -> Result<Vec<TexLiveTree>, String> {
        let cache = cache_root().filter(|p| p.is_absolute());
        let mut hash = self.stock_hasher();
        let mut prefixes = Vec::new();
        let mut trees = Vec::new();
        for (path, source) in &self.roots {
            let ordered = matches!(source, TreeSource::Installation);
            let tree = if let Some(dir) = cache.as_deref() {
                path.join("ls-R").hash(&mut hash);
                let tree = TexLiveTree::from_cached_directory(path, ordered, dir, &mut hash)?;
                prefixes.push((tree.statistics().database_bytes, hash.clone()));
                tree
            } else if ordered {
                TexLiveTree::from_installation_tree(path)?
            } else {
                TexLiveTree::from_directory(path)?
            };
            trees.push(tree);
        }
        *self.prefixes.lock().unwrap() = prefixes;
        Ok(trees)
    }

    pub fn load(&self) -> Result<Vec<Rc<TexLiveTree>>, String> {
        Ok(self.read()?.into_iter().map(Rc::new).collect())
    }

    pub fn load_alongside<T>(
        &self,
        prepare: impl FnOnce() -> T,
    ) -> Result<(Vec<Rc<TexLiveTree>>, T), String> {
        // Only completed indexes cross threads. Report tree errors first,
        // just as when loading serially.
        let result = std::thread::scope(|scope| {
            let Ok(worker) = std::thread::Builder::new().spawn_scoped(scope, || self.read()) else {
                return Ok((self.load()?, prepare()));
            };
            let result = prepare();
            let trees = worker.join().map_err(|_| "TeX tree loader panicked")??;
            Ok((trees.into_iter().map(Rc::new).collect(), result))
        });
        self.take_prefixes();
        result
    }
}

fn directory(path: &Path) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve TeX directory {}: {error}", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!("expected a TeX directory, got {}", path.display()));
    }
    Ok(canonical)
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(super) fn cache_root() -> Option<PathBuf> {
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
