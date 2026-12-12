use latech_host::TexLiveTree;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

/// TeX and BibTeX use different namespaces within the same ordered roots.
#[derive(Default, Hash)]
pub(super) struct TreePaths(Vec<(PathBuf, TreeSource)>);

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
            if self.0.len() == 16 {
                return Err(
                    "at most 16 distinct TeX trees are allowed after expanding --texlive-root"
                        .into(),
                );
            }
            self.0.push((path, source));
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().map(|(path, _)| path.as_path())
    }

    pub fn into_paths(self) -> Vec<PathBuf> {
        self.0.into_iter().map(|(path, _)| path).collect()
    }

    fn read(&self) -> Result<Vec<TexLiveTree>, String> {
        self.0
            .iter()
            .map(|(path, source)| match source {
                TreeSource::Standalone => TexLiveTree::from_directory(path),
                TreeSource::Installation => TexLiveTree::from_installation_tree(path),
            })
            .collect()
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
        std::thread::scope(|scope| {
            let Ok(worker) = std::thread::Builder::new().spawn_scoped(scope, || self.read()) else {
                return Ok((self.load()?, prepare()));
            };
            let result = prepare();
            let trees = worker.join().map_err(|_| "TeX tree loader panicked")??;
            Ok((trees.into_iter().map(Rc::new).collect(), result))
        })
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
