use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{
    TexLiveTree, lookup_path, missing_input, output_identity, same_identity, texmf::TreeInputKind,
    write_output,
};

use super::{
    Diagnostic, InputFile, MAX_INPUT_BYTES, Reference, Severity, read_aux, read_databases,
    run_style,
};

pub struct FileJob<'a> {
    pub auxiliary: &'a Path,
    pub output: &'a Path,
    pub include_directories: &'a [PathBuf],
    pub texmf_trees: &'a [PathBuf],
    pub min_crossrefs: usize,
}

#[derive(Default)]
pub struct Publication {
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub wrote_output: bool,
}

/// Resolve a bibliography job and atomically replace its BBL on success.
pub fn write_bibliography(job: FileJob<'_>) -> io::Result<Publication> {
    let path = fs::canonicalize(job.auxiliary)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("AUX path has no parent directory"))?;
    let mut files = Files::new(parent, &job)?;
    let main = files.open(path, MAX_INPUT_BYTES)?;
    let aux = read_aux(main, |reference, limit| {
        files.resolve(reference, Kind::Aux, limit)
    });
    let mut report = Publication {
        diagnostics: aux.diagnostics,
        ..Publication::default()
    };
    let Some(plan) = aux.data else {
        return Ok(report);
    };
    let style = match files.resolve(plan.style(), Kind::Style, MAX_INPUT_BYTES) {
        Ok(style) => style,
        Err(error) => {
            report.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                location: plan.style().location.clone(),
                message: format!("cannot read bibliography style: {error}"),
            });
            return Ok(report);
        }
    };
    let style = run_style(style, job.min_crossrefs, |schema| {
        read_databases(&plan, schema, |reference, limit| {
            files.resolve(reference, Kind::Database, limit)
        })
    });
    report.diagnostics.extend(style.diagnostics);
    if let Some(style) = style.data {
        report.messages = style.messages;
        if report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != Severity::Error)
        {
            files.publish(job.output, &style.bbl)?;
            report.wrote_output = true;
        }
    }
    Ok(report)
}

#[derive(Clone, Copy)]
enum Kind {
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

struct Files {
    roots: Vec<PathBuf>,
    trees: Vec<TexLiveTree>,
    inputs: HashSet<PathBuf>,
}

impl Files {
    fn new(parent: &Path, job: &FileJob<'_>) -> io::Result<Self> {
        let mut roots = vec![parent.to_owned()];
        for directory in job.include_directories {
            let path = fs::canonicalize(directory)?;
            if !path.is_dir() {
                return Err(io::Error::other(format!(
                    "bibliography include path is not a directory: {}",
                    path.display()
                )));
            }
            roots.push(path);
        }
        let mut trees = Vec::new();
        let mut inputs = HashSet::new();
        for directory in job.texmf_trees {
            let tree =
                TexLiveTree::from_bibliography_directory(directory).map_err(io::Error::other)?;
            inputs.insert(fs::canonicalize(tree.root().join("ls-R"))?);
            trees.push(tree);
        }
        Ok(Self {
            roots,
            trees,
            inputs,
        })
    }

    fn resolve(
        &mut self,
        reference: &Reference,
        kind: Kind,
        limit: usize,
    ) -> io::Result<InputFile> {
        let name = requested_name(&reference.name, kind)?;
        let requested = Path::new(&name);
        if requested.is_absolute() {
            return self.open(fs::canonicalize(requested)?, limit);
        }
        for directory in &self.roots {
            let candidate = lookup_path(directory, requested);
            match fs::canonicalize(&candidate) {
                Ok(path) if path.is_dir() => continue,
                Ok(path) => return self.open(path, limit),
                Err(error) if missing_input(&error, &candidate) => {}
                Err(error) => return Err(error),
            }
        }
        if let (Some(kind), Some(requested)) = (kind.tree_kind(), requested.to_str()) {
            for tree in &self.trees {
                if let Some(path) = tree.resolve(requested, kind).map_err(io::Error::other)? {
                    return self.open(path, limit);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} was not found", requested.display()),
        ))
    }

    fn open(&mut self, path: PathBuf, limit: usize) -> io::Result<InputFile> {
        if !fs::metadata(&path)?.is_file() {
            return Err(io::Error::other(format!(
                "bibliography input is not a regular file: {}",
                path.display()
            )));
        }
        let mut bytes = Vec::new();
        fs::File::open(&path)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        self.inputs.insert(path.clone());
        Ok(InputFile::new(path, bytes))
    }

    fn publish(&self, destination: &Path, bbl: &[u8]) -> io::Result<()> {
        let path = output_identity(destination).map_err(io::Error::other)?;
        if self.inputs.iter().any(|input| same_identity(input, &path)) {
            return Err(io::Error::other(format!(
                "bibliography output path refers to an input: {}",
                destination.display()
            )));
        }
        write_output(&path, bbl)
    }
}

fn requested_name(name: &[u8], kind: Kind) -> io::Result<OsString> {
    if name.is_empty() || name.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid bibliography filename",
        ));
    }
    let mut name = filename(name)?.to_os_string();
    if let Some(extension) = kind.extension()
        && !Path::new(&name)
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case(extension))
    {
        name.push(".");
        name.push(extension);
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
