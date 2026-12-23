//! Local input lookup and publication for native BibLaTeX/Biber jobs.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io::{self, Read},
    path::{Path, PathBuf},
};

use latech_core::biblatex::{MAX_BCF_BYTES, prepare_job};
use latech_core::bibtex::{Diagnostic, InputFile, JobStatus};

use crate::{
    LocalFiles,
    bibtex::{BibliographyLookup, Candidate},
    publication::publish_byte_files,
    watch::disk as fs,
};

type Observe<'a> = dyn FnMut(&OsStr, &Path, &[u8]) -> io::Result<()> + 'a;

pub struct FileJob<'a> {
    pub control: &'a Path,
    pub output: &'a Path,
    pub include_directories: &'a [PathBuf],
    pub texmf_trees: &'a [PathBuf],
}

#[derive(Default)]
pub struct Publication {
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub log: Vec<u8>,
    pub wrote_output: bool,
    pub cleanup_warnings: Vec<String>,
    pub status: JobStatus,
}

#[derive(Debug)]
pub struct PreparedBiber {
    pub bbl: Option<Vec<u8>>,
    pub log: Vec<u8>,
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub status: JobStatus,
    /// Disk inputs to protect during publication, including TeX Live indexes.
    pub inputs: HashSet<PathBuf>,
}

/// Resolve a BibLaTeX control file and publish the BBL and job log together.
pub fn write_bibliography(job: FileJob<'_>) -> io::Result<Publication> {
    let path = fs::canonicalize(job.control)?;
    let lookup = BibliographyLookup::new(job.include_directories, job.texmf_trees)?;
    let prepared = prepare(
        &path,
        job.control.as_os_str(),
        &lookup,
        None,
        &mut |_, _, _| Ok(()),
    )?;
    let log_path = job.control.with_extension("blg");
    let log = (log_path.as_path(), prepared.log.as_slice());
    let cleanup_warnings = if let Some(bytes) = prepared.bbl.as_deref() {
        publish_byte_files(&[(job.output, bytes), log], &prepared.inputs, None)?
    } else {
        publish_byte_files(&[log], &prepared.inputs, Some(job.output))?
    };
    Ok(Publication {
        diagnostics: prepared.diagnostics,
        messages: prepared.messages,
        log: prepared.log,
        wrote_output: prepared.status == JobStatus::Success,
        cleanup_warnings,
        status: prepared.status,
    })
}

/// Detect a staged BibLaTeX control file written by the current TeX pass.
pub fn biber_requested(control: &Path, overlays: &LocalFiles) -> bool {
    let Some((_, text)) = overlays.overlay_source(control) else {
        return false;
    };
    let bytes = text.as_bytes();
    let prefix = &bytes[..bytes.len().min(4096)];
    let marker = b"<bcf:controlfile";
    prefix.windows(marker.len()).any(|window| window == marker)
}

/// Run the native Biber backend against staged inputs without publishing files.
pub fn prepare_biblatex(
    control: &Path,
    lookup: &BibliographyLookup,
    overlays: &LocalFiles,
) -> io::Result<PreparedBiber> {
    prepare_biblatex_observed(control, lookup, overlays, |_, _, _| Ok(()))
}

pub fn prepare_biblatex_observed(
    control: &Path,
    lookup: &BibliographyLookup,
    overlays: &LocalFiles,
    mut observe: impl FnMut(&OsStr, &Path, &[u8]) -> io::Result<()>,
) -> io::Result<PreparedBiber> {
    let name = control
        .file_name()
        .ok_or_else(|| io::Error::other("BCF path has no filename"))?;
    let path = match overlays.overlay_source(control) {
        Some((path, _)) => path.clone(),
        None => fs::canonicalize(control)?,
    };
    prepare(
        &path,
        name,
        lookup,
        Some(overlays),
        &mut |name, path, data| observe(name, path, data),
    )
}

fn prepare(
    path: &Path,
    name: &OsStr,
    lookup: &BibliographyLookup,
    overlays: Option<&LocalFiles>,
    observe: &mut Observe<'_>,
) -> io::Result<PreparedBiber> {
    let root = path
        .parent()
        .ok_or_else(|| io::Error::other("BCF path has no parent directory"))?;
    let mut files = Files {
        root,
        lookup,
        overlays,
        inputs: HashSet::new(),
        observe,
    };
    let main = files.open_control(path, name)?;
    let job = prepare_job(main, |reference, limit| {
        files.open_datasource(reference, limit)
    });
    Ok(PreparedBiber {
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
    observe: &'a mut Observe<'a>,
}

impl Files<'_> {
    fn open_control(&mut self, path: &Path, name: &OsStr) -> io::Result<InputFile> {
        if let Some(files) = self.overlays
            && let Some((_, text)) = files.overlay_source(path)
        {
            let bytes = &text.as_bytes()[..text.len().min(MAX_BCF_BYTES + 1)];
            (self.observe)(name, path, bytes)?;
            return Ok(InputFile::new(path, bytes.to_vec()).with_name(name.as_encoded_bytes()));
        }
        self.inputs.insert(path.to_owned());
        require_regular(path)?;
        let bytes = read_bounded(path, MAX_BCF_BYTES)?;
        (self.observe)(name, path, &bytes)?;
        Ok(InputFile::new(path, bytes).with_name(name.as_encoded_bytes()))
    }

    fn open_datasource(
        &mut self,
        reference: &latech_core::bibtex::Reference,
        limit: usize,
    ) -> io::Result<InputFile> {
        let name = os_name(&reference.name)?;
        let candidate = self
            .lookup
            .select_file(self.root, &name, self.overlays)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("BibTeX data source {:?} was not found", name),
                )
            })?;
        let path = match candidate {
            Candidate::Disk(path) | Candidate::Overlay(path) => path,
        };
        let input = if let Some(files) = self.overlays
            && let Some((staged, text)) = files.overlay_source(&path)
        {
            if !files.previous_outputs.contains(&path) {
                return Err(io::Error::other(format!(
                    "bibliography database conflicts with a staged file: {}",
                    staged.display()
                )));
            }
            let bytes = &text.as_bytes()[..text.len().min(limit + 1)];
            (self.observe)(&name, &path, bytes)?;
            InputFile::new(&path, bytes.to_vec())
        } else {
            self.inputs.insert(path.clone());
            require_regular(&path)?;
            let bytes = read_bounded(&path, limit)?;
            (self.observe)(&name, &path, &bytes)?;
            InputFile::new(&path, bytes)
        };
        Ok(input.with_name(reference.name.clone()))
    }
}

fn read_bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} exceeds its input limit", path.display()),
        ));
    }
    Ok(bytes)
}

fn require_regular(path: &Path) -> io::Result<()> {
    if fs::metadata(path)?.is_file() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "bibliography input is not a regular file: {}",
            path.display()
        )))
    }
}

fn os_name(bytes: &[u8]) -> io::Result<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(OsStr::from_bytes(bytes).to_os_string())
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes)
            .map(OsString::from)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid filename"))
    }
}
