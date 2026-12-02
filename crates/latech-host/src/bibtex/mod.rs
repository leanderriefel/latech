//! Byte-oriented inputs for a native BibTeX job.

mod auxiliary;
mod bib;
mod files;
mod style;

use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub use latech_core::Severity;
use latech_core::Span;

pub use auxiliary::{AuxPlan, read_aux};
pub use bib::{Entry, ReadData, ReadSchema, Value, read_databases};
pub use files::{FileJob, Publication, write_bibliography};
pub use style::{StyleOutput, run_style};

pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_JOB_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_INPUT_FILES: usize = 4096;
const MAX_DIAGNOSTICS: usize = 1024;
const MAX_CITATIONS: usize = 100_000;

#[derive(Debug)]
pub struct InputFile {
    path: Arc<Path>,
    bytes: Vec<u8>,
}

impl InputFile {
    pub fn new(path: impl Into<PathBuf>, bytes: Vec<u8>) -> Self {
        Self {
            path: Arc::from(path.into()),
            bytes,
        }
    }

    fn location(&self, start: usize, end: usize) -> Location {
        Location {
            path: Arc::clone(&self.path),
            span: Span { start, end },
        }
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

#[derive(Debug, Default)]
struct Diagnostics(Vec<Diagnostic>);

impl Diagnostics {
    fn push(&mut self, severity: Severity, location: Location, message: impl Into<String>) {
        if self.0.len() < MAX_DIAGNOSTICS {
            self.0.push(Diagnostic {
                severity,
                location,
                message: message.into(),
            });
        } else if self.0.len() == MAX_DIAGNOSTICS {
            self.0.push(Diagnostic {
                severity: Severity::Error,
                location,
                message: "bibliography diagnostic limit exceeded".into(),
            });
        }
    }

    fn warning(&mut self, location: Location, message: impl Into<String>) {
        self.push(Severity::Warning, location, message);
    }

    fn exceeded(&self) -> bool {
        self.0.len() > MAX_DIAGNOSTICS
    }

    fn finish<T>(self, data: Option<T>) -> Outcome<T> {
        Outcome {
            data: if self.exceeded() { None } else { data },
            diagnostics: self.0,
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
            Failure::syntax(
                reference.location.clone(),
                format!("could not read {kind} {:?}: {error}", show(&reference.name)),
            )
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

struct Failure {
    location: Location,
    message: String,
    stop_job: bool,
}

impl Failure {
    fn syntax(location: Location, message: impl Into<String>) -> Self {
        Self {
            location,
            message: message.into(),
            stop_job: false,
        }
    }

    fn limit(location: Location, message: impl Into<String>) -> Self {
        Self {
            stop_job: true,
            ..Self::syntax(location, message)
        }
    }

    fn report(self, diagnostics: &mut Diagnostics) {
        diagnostics.push(Severity::Error, self.location, self.message);
    }
}

fn show(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

fn horizontal_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}
