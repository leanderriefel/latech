//! Byte-oriented BibTeX jobs with caller-supplied inputs.

mod auxiliary;
mod bib;
mod filenames;
mod job;
mod log;
mod style;

use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub use crate::Severity;
use crate::Span;
use log::JobLog;

pub use auxiliary::{AuxPlan, read_aux};
pub(crate) use bib::read_biblatex_databases;
pub use bib::{
    Entry, EntryIndex, IndexedEntry, ReadData, ReadSchema, Value, index_entries, read_databases,
};
pub use filenames::{DatabaseName, Kind};
pub use job::{JobStatus, PreparedJob, prepare_job};
pub use style::{StyleOutput, run_style};

pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_JOB_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_INPUT_FILES: usize = 4096;
const MAX_DIAGNOSTICS: usize = 1024;
const MAX_CITATIONS: usize = 100_000;

#[derive(Debug)]
pub struct InputFile {
    path: Arc<Path>,
    logical_name: Option<Vec<u8>>,
    bytes: Vec<u8>,
}

impl InputFile {
    pub fn new(path: impl Into<PathBuf>, bytes: Vec<u8>) -> Self {
        Self {
            path: Arc::from(path.into()),
            logical_name: None,
            bytes,
        }
    }

    /// Use the requested filename in the job log and keep the resolved path for diagnostics.
    pub fn with_name(mut self, name: impl Into<Vec<u8>>) -> Self {
        self.logical_name = Some(name.into());
        self
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn location(&self, start: usize, end: usize) -> Location {
        Location {
            path: Arc::clone(&self.path),
            span: Span { start, end },
        }
    }

    fn name(&self) -> &[u8] {
        self.logical_name
            .as_deref()
            .unwrap_or_else(|| self.path.as_os_str().as_encoded_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub path: Arc<Path>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub name: Vec<u8>,
    pub location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub location: Location,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(
            f,
            "{}:{}..{}: {kind}: {}",
            self.location.path.display(),
            self.location.span.start,
            self.location.span.end,
            self.message
        )
    }
}

/// Recoverable input errors can leave data available for inspection.
#[derive(Debug)]
pub struct Outcome<T> {
    pub data: Option<T>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Default)]
struct Diagnostics<'a> {
    items: Vec<Diagnostic>,
    log: Option<&'a mut JobLog>,
}

impl<'a> Diagnostics<'a> {
    fn new(log: Option<&'a mut JobLog>) -> Self {
        Self {
            items: Vec::new(),
            log,
        }
    }

    fn push(&mut self, severity: Severity, location: Location, message: impl Into<String>) {
        self.push_with(severity, location, message, |log, item| {
            log.diagnostic(item.severity, item.message.as_bytes());
        });
    }

    fn push_with(
        &mut self,
        severity: Severity,
        location: Location,
        message: impl Into<String>,
        record: impl FnOnce(&mut JobLog, &Diagnostic),
    ) {
        if self.items.len() < MAX_DIAGNOSTICS {
            let item = Diagnostic {
                severity,
                location,
                message: message.into(),
            };
            if let Some(log) = self.log.as_deref_mut() {
                record(log, &item);
            }
            self.items.push(item);
        } else if self.items.len() == MAX_DIAGNOSTICS {
            let message = "bibliography diagnostic limit exceeded";
            if let Some(log) = self.log.as_deref_mut() {
                log.stop();
                log.diagnostic(Severity::Error, message.as_bytes());
            }
            self.items.push(Diagnostic {
                severity: Severity::Error,
                location,
                message: message.into(),
            });
        }
    }

    fn warning(&mut self, location: Location, message: impl Into<String>) {
        self.push(Severity::Warning, location, message);
    }

    fn exceeded(&self) -> bool {
        self.items.len() > MAX_DIAGNOSTICS
    }

    fn finish<T>(self, data: Option<T>) -> Outcome<T> {
        Outcome {
            data: if self.exceeded() { None } else { data },
            diagnostics: self.items,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct InputBudget {
    bytes: usize,
    files: usize,
}

impl InputBudget {
    fn main(file: &InputFile) -> ScanResult<Self> {
        if file.bytes.len() > MAX_INPUT_BYTES {
            return Err(Failure::limit(
                file.location(0, 0),
                "bibliography input exceeds 16 MiB",
            ));
        }
        Ok(Self {
            bytes: file.bytes.len(),
            files: 1,
        })
    }

    fn load(
        &mut self,
        reference: &Reference,
        kind: &str,
        resolve: &mut impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    ) -> ScanResult<InputFile> {
        let limit = (MAX_JOB_INPUT_BYTES - self.bytes).min(MAX_INPUT_BYTES);
        if self.files == MAX_INPUT_FILES {
            return Err(Failure::limit(
                reference.location.clone(),
                "bibliography input file limit exceeded",
            ));
        }
        self.files += 1;
        let file = resolve(reference, limit).map_err(|error| {
            let message = format!("could not read {kind} {:?}: {error}", show(&reference.name));
            if input_error(&error) {
                Failure::syntax(reference.location.clone(), message)
            } else {
                Failure::host(reference.location.clone(), message)
            }
        })?;
        if file.bytes.len() > limit {
            return Err(Failure::limit(
                reference.location.clone(),
                "bibliography input byte limit exceeded",
            ));
        }
        self.bytes += file.bytes.len();
        Ok(file)
    }
}

type ScanResult<T> = Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    Input,
    Host,
    Limit,
}

struct Failure {
    location: Location,
    message: String,
    kind: FailureKind,
    classic: Option<&'static str>,
}

impl Failure {
    fn syntax(location: Location, message: impl Into<String>) -> Self {
        Self {
            location,
            message: message.into(),
            kind: FailureKind::Input,
            classic: None,
        }
    }

    fn host(location: Location, message: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Host,
            ..Self::syntax(location, message)
        }
    }

    fn limit(location: Location, message: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Limit,
            ..Self::syntax(location, message)
        }
    }

    fn classic(mut self, message: &'static str) -> Self {
        self.classic = Some(message);
        self
    }

    fn stops_job(&self) -> bool {
        self.kind != FailureKind::Input
    }

    fn report(self, diagnostics: &mut Diagnostics<'_>) {
        self.report_with(diagnostics, |log, item, classic| {
            log.diagnostic(Severity::Error, classic.unwrap_or(&item.message).as_bytes());
        });
    }

    fn report_with(
        self,
        diagnostics: &mut Diagnostics<'_>,
        record: impl FnOnce(&mut JobLog, &Diagnostic, Option<&'static str>),
    ) {
        diagnostics.push_with(Severity::Error, self.location, self.message, |log, item| {
            if self.kind != FailureKind::Input {
                log.stop();
            }
            record(log, item, self.classic);
        });
    }
}

fn input_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
    )
}

fn show(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

fn horizontal_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}
