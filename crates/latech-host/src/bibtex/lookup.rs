use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

use crate::{LocalFiles, TexLiveTree, lookup_path, missing_input, texmf::TreeInputKind};

/// Classic AUX database names accept the implicit .bib suffix. BibLaTeX
/// resource names already specify the filename.
#[derive(Clone, Copy)]
pub enum DatabaseName<'a> {
    Classic(&'a OsStr),
    Explicit(&'a OsStr),
}

struct IndexedTree {
    tree: TexLiveTree,
    index: PathBuf,
}

/// Local and indexed file selection shared by bibliography jobs and editors.
#[derive(Default)]
pub struct BibliographyLookup {
    includes: Vec<PathBuf>,
    trees: Vec<IndexedTree>,
}

impl BibliographyLookup {
    pub fn new(include_directories: &[PathBuf], texmf_trees: &[PathBuf]) -> io::Result<Self> {
        let mut includes = Vec::with_capacity(include_directories.len());
        for directory in include_directories {
            let path = fs::canonicalize(directory)?;
            if !path.is_dir() {
                return Err(io::Error::other(format!(
                    "bibliography include path is not a directory: {}",
                    path.display()
                )));
            }
            includes.push(path);
        }
        let mut trees = Vec::with_capacity(texmf_trees.len());
        for directory in texmf_trees {
            let tree =
                TexLiveTree::from_bibliography_directory(directory).map_err(io::Error::other)?;
            let index = fs::canonicalize(tree.root().join("ls-R"))?;
            trees.push(IndexedTree { tree, index });
        }
        Ok(Self { includes, trees })
    }

    /// Find a database without reading its contents. An open buffer may replace
    /// a selected file or provide a new file under an existing local directory.
    pub fn resolve_database(
        &self,
        job_directory: &Path,
        name: DatabaseName<'_>,
        overlays: Option<&LocalFiles>,
    ) -> io::Result<Option<PathBuf>> {
        let (name, suffix) = match name {
            DatabaseName::Classic(name) => (name, Kind::Database.extension()),
            DatabaseName::Explicit(name) => (name, None),
        };
        let name = with_suffix(name, suffix)?;
        let Some(candidate) = self.select(job_directory, &name, Kind::Database, overlays)? else {
            return Ok(None);
        };
        match candidate {
            Candidate::Disk(path) => {
                require_regular_file(&path)?;
                let identity = overlays
                    .and_then(|files| files.overlay_source(&path))
                    .map(|(path, _)| path.clone())
                    .unwrap_or(path);
                Ok(Some(identity))
            }
            Candidate::Overlay(path) => Ok(Some(path)),
        }
    }

    pub(super) fn index_paths(&self) -> impl Iterator<Item = &Path> {
        self.trees.iter().map(|tree| tree.index.as_path())
    }

    pub(super) fn select(
        &self,
        job_directory: &Path,
        name: &OsStr,
        kind: Kind,
        overlays: Option<&LocalFiles>,
    ) -> io::Result<Option<Candidate>> {
        let requested = Path::new(name);
        if requested.is_absolute() {
            return if overlays.is_none() {
                fs::canonicalize(requested).map(|path| Some(Candidate::Disk(path)))
            } else {
                local_candidate(requested, overlays, false)
            };
        }
        let roots =
            std::iter::once(job_directory).chain(self.includes.iter().map(PathBuf::as_path));
        for directory in roots {
            let candidate = lookup_path(directory, requested);
            if let Some(selected) = local_candidate(&candidate, overlays, true)? {
                return Ok(Some(selected));
            }
        }
        if let (Some(kind), Some(requested)) = (kind.tree_kind(), requested.to_str()) {
            for tree in &self.trees {
                if let Some(path) = tree
                    .tree
                    .resolve(requested, kind)
                    .map_err(io::Error::other)?
                {
                    return Ok(Some(Candidate::Disk(path)));
                }
            }
        }
        Ok(None)
    }
}

pub(super) enum Candidate {
    Disk(PathBuf),
    Overlay(PathBuf),
}

impl Candidate {
    pub(super) fn into_path(self) -> PathBuf {
        match self {
            Self::Disk(path) | Self::Overlay(path) => path,
        }
    }
}

fn local_candidate(
    candidate: &Path,
    overlays: Option<&LocalFiles>,
    skip_directories: bool,
) -> io::Result<Option<Candidate>> {
    match fs::canonicalize(candidate) {
        Ok(path) if skip_directories && path.is_dir() => Ok(None),
        Ok(path) => Ok(Some(Candidate::Disk(path))),
        Err(error) if missing_input(&error, candidate) => unsaved_overlay(candidate, overlays),
        Err(error) => Err(error),
    }
}

fn unsaved_overlay(
    candidate: &Path,
    overlays: Option<&LocalFiles>,
) -> io::Result<Option<Candidate>> {
    let (Some(files), Some(parent), Some(name)) =
        (overlays, candidate.parent(), candidate.file_name())
    else {
        return Ok(None);
    };
    if files.overlays.is_empty() {
        return Ok(None);
    }
    let parent = match fs::canonicalize(parent) {
        Ok(path) => path,
        Err(error) if missing_input(&error, parent) => return Ok(None),
        Err(error) => return Err(error),
    };
    if !fs::metadata(&parent)?.is_dir() {
        return Ok(None);
    }
    Ok(files
        .overlay_source(&parent.join(name))
        .map(|(path, _)| Candidate::Overlay(path.clone())))
}

pub(super) fn require_regular_file(path: &Path) -> io::Result<()> {
    if fs::metadata(path)?.is_file() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "bibliography input is not a regular file: {}",
        path.display()
    )))
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Aux,
    Database,
    Style,
}

impl Kind {
    fn extension(self) -> Option<&'static str> {
        match self {
            Self::Aux => None,
            Self::Database => Some("bib"),
            Self::Style => Some("bst"),
        }
    }

    fn tree_kind(self) -> Option<TreeInputKind> {
        match self {
            Self::Aux => None,
            Self::Database => Some(TreeInputKind::Bib),
            Self::Style => Some(TreeInputKind::Bst),
        }
    }
}

pub(super) fn requested_name(name: &[u8], kind: Kind) -> io::Result<OsString> {
    with_suffix(filename(name)?, kind.extension())
}

fn with_suffix(name: &OsStr, suffix: Option<&str>) -> io::Result<OsString> {
    if name.is_empty() || name.as_encoded_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid bibliography filename",
        ));
    }
    let mut name = name.to_os_string();
    if let Some(suffix) = suffix
        && !Path::new(&name)
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case(suffix))
    {
        name.push(".");
        name.push(suffix);
    }
    Ok(name)
}

fn filename(name: &[u8]) -> io::Result<&OsStr> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(OsStr::from_bytes(name))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(name)
            .map(OsStr::new)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }
}
