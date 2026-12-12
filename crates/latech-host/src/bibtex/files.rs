use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use latech_core::bibtex::{
    Diagnostic, InputFile, JobStatus, Kind, MAX_INPUT_BYTES, Reference, prepare_job, read_aux,
};

use crate::{LocalFiles, publication::publish_byte_files};

use super::lookup::{BibliographyLookup, require_regular_file};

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

/// Detect database requests in the current job's AUX tree. A citation or a
/// template's default style alone does not require an external bibliography.
pub fn bibliography_requested(
    auxiliary: &Path,
    overlays: &LocalFiles,
    includes: &[PathBuf],
) -> io::Result<bool> {
    let Some((path, text)) = overlays.overlay_source(auxiliary) else {
        return Ok(false);
    };
    let has_data = |bytes: &[u8]| {
        bytes
            .split(|b| matches!(b, b'\r' | b'\n'))
            .any(|line| line.starts_with(br"\bibdata{"))
    };
    if has_data(text.as_bytes()) {
        return Ok(true);
    }
    let children: HashSet<_> = overlays
        .overlays
        .iter()
        .filter(|(candidate, text)| {
            *candidate != path
                && candidate
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(OsStr::new("aux")))
                && has_data(text.as_bytes())
        })
        .map(|(path, _)| path)
        .collect();
    if children.is_empty() {
        return Ok(false);
    }

    // Let BibTeX follow the actual includes with its usual budgets. Only
    // staged files trigger a job. Full diagnostics belong to that job.
    let lookup = BibliographyLookup::new(includes, &[])?;
    let mut files = Files {
        root: path
            .parent()
            .ok_or_else(|| io::Error::other("AUX path has no parent directory"))?,
        lookup: &lookup,
        overlays: Some(overlays),
        inputs: HashSet::new(),
    };
    let main = files.open(path, path.as_os_str(), Kind::Aux, MAX_INPUT_BYTES)?;
    let mut requested = false;
    read_aux(main, |reference, limit| {
        let (path, name) = files.select(reference, Kind::Aux)?;
        let (staged, _) = overlays
            .overlay_source(&path)
            .ok_or(io::ErrorKind::NotFound)?;
        requested |= children.contains(staged);
        files.open(&path, &name, Kind::Aux, limit)
    });
    Ok(requested)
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
    let job = prepare_job(main, min_crossrefs, |reference, kind, limit| {
        let (path, name) = files.select(reference, kind)?;
        files.open(&path, &name, kind, limit)
    });
    Ok(PreparedBibliography {
        bbl: job.bbl,
        log: job.log,
        diagnostics: job.diagnostics,
        messages: job.messages,
        status: job.status,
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
    fn select(&self, reference: &Reference, kind: Kind) -> io::Result<(PathBuf, OsString)> {
        let name = kind.requested_name(&reference.name)?;
        let Some(candidate) = self.lookup.select(self.root, &name, kind, self.overlays)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} was not found", Path::new(&name).display()),
            ));
        };
        Ok((candidate.into_path(), name))
    }

    fn open(
        &mut self,
        path: &Path,
        name: &OsStr,
        kind: Kind,
        limit: usize,
    ) -> io::Result<InputFile> {
        let input = if let Some((path, text)) =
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
        Ok(input.with_name(name.as_encoded_bytes()))
    }
}
