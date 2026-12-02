use std::{path::Path, sync::Arc};

use latech_core::Span;

use super::super::{Diagnostic, Diagnostics, Failure, MAX_CITATIONS, MAX_INPUT_BYTES, ScanResult};
use super::syntax::{Atom, Record, Scanner};

#[derive(Debug)]
pub struct IndexedEntry {
    pub key_span: Span,
    pub kind_span: Span,
}

#[derive(Debug)]
pub struct EntryIndex {
    pub entries: Vec<IndexedEntry>,
    pub diagnostics: Vec<Diagnostic>,
    /// False after a syntax error or when the index reaches a resource limit.
    pub complete: bool,
}

/// Index one already-resolved database snapshot. Entry spans slice the original
/// bytes, preserving spelling and repeats in file order. Cache the index with
/// that snapshot to reuse it across edits of the citing TeX documents.
pub fn index_entries(path: &Path, bytes: &[u8]) -> EntryIndex {
    let path: Arc<Path> = Arc::from(path);
    let mut scanner = Scanner::from_bytes(&path, bytes);
    let mut entries = Vec::new();
    let mut diagnostics = Diagnostics::default();
    if bytes.len() > MAX_INPUT_BYTES {
        Failure::limit(scanner.location(0, 0), "bibliography input exceeds 16 MiB")
            .report(&mut diagnostics);
    } else {
        let mut replay_bytes = bytes.len();
        while scanner.next_record() {
            let mut recovery_start = scanner.offset();
            if let Err(failure) = index_record(&mut scanner, &mut entries, &mut recovery_start) {
                let stop = failure.stops_job();
                failure.report(&mut diagnostics);
                if stop || diagnostics.exceeded() {
                    break;
                }
                if let Err(failure) = scanner.recover_line_record(recovery_start, &mut replay_bytes)
                {
                    failure.report(&mut diagnostics);
                    break;
                }
            }
        }
    }
    let diagnostics = diagnostics.items;
    EntryIndex {
        entries,
        complete: diagnostics.is_empty(),
        diagnostics,
    }
}

fn index_record(
    scanner: &mut Scanner<'_>,
    entries: &mut Vec<IndexedEntry>,
    recovery_start: &mut usize,
) -> ScanResult<()> {
    match scanner.record()? {
        Record::Comment => Ok(()),
        Record::String(close) => {
            scanner.identifier(b"=", "BIB string name")?;
            scanner.equals()?;
            index_value(scanner, close, recovery_start)?;
            scanner.close_record(close)
        }
        Record::Preamble(close) => {
            index_value(scanner, close, recovery_start)?;
            scanner.close_record(close)
        }
        Record::Entry { kind, close } => {
            let key = scanner.key(close)?;
            if key.bytes.is_empty() {
                return Err(Failure::syntax(key.location, "expected BIB entry key"));
            }
            if scanner.entry_body_starts(close) {
                if entries.len() == MAX_CITATIONS {
                    return Err(Failure::limit(
                        key.location,
                        "bibliography entry index limit exceeded",
                    ));
                }
                entries.push(IndexedEntry {
                    key_span: key.location.span,
                    kind_span: kind.location.span,
                });
            }
            while scanner.next_field(close)?.is_some() {
                index_value(scanner, close, recovery_start)?;
            }
            Ok(())
        }
    }
}

fn index_value(scanner: &mut Scanner<'_>, close: u8, recovery_start: &mut usize) -> ScanResult<()> {
    scanner.value_atoms(close, |atom| {
        // A tentative macro name can begin with a misplaced record marker.
        if let Atom::Text(text) = atom {
            *recovery_start = text.location.span.end;
        }
        Ok(())
    })
}
