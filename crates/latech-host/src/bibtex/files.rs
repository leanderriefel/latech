use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{
    TexLiveTree, lookup_path, missing_input, publication::publish_byte_files, texmf::TreeInputKind,
};

use super::{
    Diagnostic, InputFile, JobLog, MAX_INPUT_BYTES, Reference, Severity, StyleOutput,
    auxiliary::read_aux_recorded, bib::read_databases_recorded, input_error,
    log::LOG_LIMIT_MESSAGE, style::run_style_recorded,
};

pub struct FileJob<'a> {
    pub auxiliary: &'a Path,
    pub output: &'a Path,
    pub include_directories: &'a [PathBuf],
    pub texmf_trees: &'a [PathBuf],
    pub min_crossrefs: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum JobStatus {
    Success = 0,
    #[default]
    NativeFailure = 1,
    BibliographyError = 2,
}

#[derive(Default)]
pub struct Publication {
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub wrote_output: bool,
    pub cleanup_warnings: Vec<String>,
    pub status: JobStatus,
}

/// Resolve a bibliography job and publish the BBL and job log together.
/// An unsuccessful job can publish its log while retaining the previous BBL.
pub fn write_bibliography(job: FileJob<'_>) -> io::Result<Publication> {
    let path = fs::canonicalize(job.auxiliary)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("AUX path has no parent directory"))?;
    let mut files = Files::new(parent, &job)?;
    let main = files.open(path, job.auxiliary.as_os_str(), MAX_INPUT_BYTES)?;
    let location = main.location(0, 0);
    let mut log = JobLog::new(main.name());
    let aux = read_aux_recorded(
        main,
        |reference, limit| files.resolve(reference, Kind::Aux, limit),
        Some(&mut log),
    );
    let mut diagnostics = aux.diagnostics;
    let style = aux.data.and_then(|plan| {
        let style = match files.resolve(plan.style(), Kind::Style, MAX_INPUT_BYTES) {
            Ok(style) => style,
            Err(error) => {
                let reference = plan.style();
                let message = format!("cannot read bibliography style: {error}");
                if input_error(&error) {
                    let name = requested_name(&reference.name, Kind::Style).ok();
                    let name = name
                        .as_deref()
                        .map_or(reference.name.as_slice(), OsStr::as_encoded_bytes);
                    log.style(b"I couldn't open style file ", name);
                } else {
                    log.stop();
                    log.style(b"Latech: ", message.as_bytes());
                }
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    location: reference.location.clone(),
                    message,
                });
                return None;
            }
        };
        log.style(b"The style file: ", style.name());
        let style = run_style_recorded(style, job.min_crossrefs, Some(&mut log), |schema, log| {
            read_databases_recorded(
                &plan,
                schema,
                |reference, limit| files.resolve(reference, Kind::Database, limit),
                log,
            )
        });
        diagnostics.extend(style.diagnostics);
        style.data
    });
    let (bbl, messages) = match style {
        Some(StyleOutput { bbl, messages }) => (Some(bbl), messages),
        None => (None, Vec::new()),
    };
    if log.truncated() {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            location,
            message: LOG_LIMIT_MESSAGE.into(),
        });
    }
    let errors = diagnostics
        .iter()
        .filter(|item| item.severity == Severity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
    let (status, bbl) = match (bbl, errors, log.stopped() || log.truncated()) {
        (Some(bytes), 0, false) => (JobStatus::Success, Some(bytes)),
        (_, 1.., false) => (JobStatus::BibliographyError, None),
        _ => (JobStatus::NativeFailure, None),
    };
    let log_bytes = log.finish(errors, warnings);
    let log_path = job.auxiliary.with_extension("blg");
    let cleanup_warnings = if let Some(bytes) = bbl.as_deref() {
        publish_byte_files(
            &[(job.output, bytes), (&log_path, &log_bytes)],
            &files.inputs,
            None,
        )?
    } else {
        publish_byte_files(&[(&log_path, &log_bytes)], &files.inputs, Some(job.output))?
    };
    Ok(Publication {
        diagnostics,
        messages,
        wrote_output: status == JobStatus::Success,
        cleanup_warnings,
        status,
    })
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
            return self.open(fs::canonicalize(requested)?, &name, limit);
        }
        for directory in &self.roots {
            let candidate = lookup_path(directory, requested);
            match fs::canonicalize(&candidate) {
                Ok(path) if path.is_dir() => continue,
                Ok(path) => return self.open(path, &name, limit),
                Err(error) if missing_input(&error, &candidate) => {}
                Err(error) => return Err(error),
            }
        }
        if let (Some(kind), Some(requested)) = (kind.tree_kind(), requested.to_str()) {
            for tree in &self.trees {
                if let Some(path) = tree.resolve(requested, kind).map_err(io::Error::other)? {
                    return self.open(path, &name, limit);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} was not found", requested.display()),
        ))
    }

    fn open(&mut self, path: PathBuf, name: &OsStr, limit: usize) -> io::Result<InputFile> {
        self.inputs.insert(path.clone());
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
        let mut input = InputFile::new(path, bytes);
        input.logical_name = Some(name.as_encoded_bytes().to_vec());
        Ok(input)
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
