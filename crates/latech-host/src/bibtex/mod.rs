//! Local input lookup and publication for BibTeX jobs.

mod files;
mod lookup;

pub use files::{
    FileJob, PreparedBibliography, Publication, bibliography_requested, prepare_bibliography,
    prepare_bibliography_observed, write_bibliography,
};
pub use latech_core::bibtex::{
    AuxPlan, DatabaseName, Diagnostic, Entry, EntryIndex, IndexedEntry, InputFile, JobStatus,
    Location, MAX_INPUT_BYTES, Outcome, ReadData, ReadSchema, Reference, Severity, StyleOutput,
    Value, index_entries, read_aux, read_databases, run_style,
};
pub use lookup::BibliographyLookup;
pub(crate) use lookup::Candidate;
