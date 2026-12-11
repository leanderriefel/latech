use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{LocalFiles, publication::publish_byte_files};

use super::{
    Diagnostic, InputFile, JobLog, MAX_INPUT_BYTES, Reference, Severity, StyleOutput,
    auxiliary::read_aux_recorded,
    bib::read_databases_recorded,
    input_error,
    log::LOG_LIMIT_MESSAGE,
    lookup::{BibliographyLookup, Kind, requested_name, require_regular_file},
    style::run_style_recorded,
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

#[derive(Debug)]
pub struct PreparedBibliography {
    pub bbl: Option<Vec<u8>>,
    pub log: Vec<u8>,
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub status: JobStatus,
    /// Disk inputs to protect during publication, including TeX Live indexes.
    pub inputs: HashSet<PathBuf>,
}

/// Resolve a bibliography job and publish the BBL and job log together.
/// An unsuccessful job can publish its log while retaining the previous BBL.
pub fn write_bibliography(job: FileJob<'_>) -> io::Result<Publication> {
    let path = fs::canonicalize(job.auxiliary)?;
    let lookup = BibliographyLookup::new(job.include_directories, job.texmf_trees)?;
    let prepared = prepare(
        &path,
        job.auxiliary.as_os_str(),
        &lookup,
        None,
        job.min_crossrefs,
    )?;
    let log_path = job.auxiliary.with_extension("blg");
    let log = (log_path.as_path(), prepared.log.as_slice());
    let cleanup_warnings = if let Some(bytes) = prepared.bbl.as_deref() {
        publish_byte_files(&[(job.output, bytes), log], &prepared.inputs, None)?
    } else {
        publish_byte_files(&[log], &prepared.inputs, Some(job.output))?
    };
    Ok(Publication {
        diagnostics: prepared.diagnostics,
        messages: prepared.messages,
        wrote_output: prepared.status == JobStatus::Success,
        cleanup_warnings,
        status: prepared.status,
    })
}

/// Run BibTeX without publishing files. Staged AUX files take precedence over
/// disk copies. The database and style must come from disk.
pub fn prepare_bibliography(
    auxiliary: &Path,
    lookup: &BibliographyLookup,
    overlays: &LocalFiles,
    min_crossrefs: usize,
) -> io::Result<PreparedBibliography> {
    let name = auxiliary
        .file_name()
        .ok_or_else(|| io::Error::other("AUX path has no filename"))?;
    let path = match overlays.overlay_source(auxiliary) {
        Some((path, _)) => path.clone(),
        None => fs::canonicalize(auxiliary)?,
    };
    prepare(&path, name, lookup, Some(overlays), min_crossrefs)
}

fn prepare(
    path: &Path,
    name: &OsStr,
    lookup: &BibliographyLookup,
    overlays: Option<&LocalFiles>,
    min_crossrefs: usize,
) -> io::Result<PreparedBibliography> {
    let root = path
        .parent()
        .ok_or_else(|| io::Error::other("AUX path has no parent directory"))?;
    let mut files = Files {
        root,
        lookup,
        overlays,
        inputs: lookup.index_paths().map(Path::to_path_buf).collect(),
    };
    let main = files.open(path, name, Kind::Aux, MAX_INPUT_BYTES)?;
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
        let style = run_style_recorded(style, min_crossrefs, Some(&mut log), |schema, log| {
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
    Ok(PreparedBibliography {
        bbl,
        log: log.finish(errors, warnings),
        diagnostics,
        messages,
        status,
        inputs: files.inputs,
    })
}

struct Files<'a> {
    root: &'a Path,
    lookup: &'a BibliographyLookup,
    overlays: Option<&'a LocalFiles>,
    inputs: HashSet<PathBuf>,
}

impl Files<'_> {
    fn resolve(
        &mut self,
        reference: &Reference,
        kind: Kind,
        limit: usize,
    ) -> io::Result<InputFile> {
        let name = requested_name(&reference.name, kind)?;
        let Some(candidate) = self.lookup.select(self.root, &name, kind, self.overlays)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} was not found", Path::new(&name).display()),
            ));
        };
        self.open(&candidate.into_path(), &name, kind, limit)
    }

    fn open(
        &mut self,
        path: &Path,
        name: &OsStr,
        kind: Kind,
        limit: usize,
    ) -> io::Result<InputFile> {
        let mut input = if let Some((path, text)) =
            self.overlays.and_then(|files| files.overlay_source(path))
        {
            if !matches!(kind, Kind::Aux) {
                return Err(io::Error::other(format!(
                    "bibliography database or style conflicts with a staged file: {}",
                    path.display()
                )));
            }
            InputFile::new(path, text.as_bytes()[..text.len().min(limit + 1)].to_vec())
        } else {
            self.inputs.insert(path.to_owned());
            require_regular_file(path)?;
            let mut bytes = Vec::new();
            fs::File::open(path)?
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)?;
            InputFile::new(path, bytes)
        };
        input.logical_name = Some(name.as_encoded_bytes().to_vec());
        Ok(input)
    }
}
