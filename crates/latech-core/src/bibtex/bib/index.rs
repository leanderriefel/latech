use std::{path::Path, sync::Arc};

use crate::Span;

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
    EntryIndex::with_literal_fields(path, bytes, []).0
}

impl EntryIndex {
    /// Also collect value spans for the requested case-insensitive field names,
    /// in entry order. Only complete records and single literal values qualify.
    /// Repeated, concatenated and macro-valued fields have no span.
    pub fn with_literal_fields<const N: usize>(
        path: &Path,
        bytes: &[u8],
        names: [&[u8]; N],
    ) -> (Self, Vec<[Option<Span>; N]>) {
        let path: Arc<Path> = Arc::from(path);
        let mut scanner = Scanner::from_bytes(&path, bytes);
        let mut entries = Vec::new();
        let mut fields = Vec::new();
        let mut diagnostics = Diagnostics::default();
        if bytes.len() > MAX_INPUT_BYTES {
            Failure::limit(scanner.location(0, 0), "bibliography input exceeds 16 MiB")
                .report(&mut diagnostics);
        } else {
            let mut replay_bytes = bytes.len();
            while scanner.next_record() {
                let mut recovery_start = scanner.offset();
                if let Err(failure) = index_record(
                    &mut scanner,
                    &mut entries,
                    &mut recovery_start,
                    &names,
                    &mut fields,
                ) {
                    let stop = failure.stops_job();
                    failure.report(&mut diagnostics);
                    if stop || diagnostics.exceeded() {
                        break;
                    }
                    if let Err(failure) =
                        scanner.recover_line_record(recovery_start, &mut replay_bytes)
                    {
                        failure.report(&mut diagnostics);
                        break;
                    }
                }
            }
        }
        let diagnostics = diagnostics.items;
        (
            EntryIndex {
                entries,
                complete: diagnostics.is_empty(),
                diagnostics,
            },
            fields,
        )
    }
}

fn index_record<const N: usize>(
    scanner: &mut Scanner<'_>,
    entries: &mut Vec<IndexedEntry>,
    recovery_start: &mut usize,
    names: &[&[u8]; N],
    fields: &mut Vec<[Option<Span>; N]>,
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
            let record = if scanner.entry_body_starts(close) {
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
                fields.push([None; N]);
                fields.last_mut()
            } else {
                None
            };
            let mut values = [None; N];
            let mut seen = [false; N];
            while let Some(field) = scanner.next_field(close)? {
                let value = index_value(scanner, close, recovery_start)?;
                for (i, name) in names.iter().enumerate() {
                    if field.bytes.eq_ignore_ascii_case(name) {
                        values[i] = if seen[i] { None } else { value };
                        seen[i] = true;
                    }
                }
            }
            if let Some(record) = record {
                *record = values;
            }
            Ok(())
        }
    }
}

fn index_value(
    scanner: &mut Scanner<'_>,
    close: u8,
    recovery_start: &mut usize,
) -> ScanResult<Option<Span>> {
    let mut first = true;
    let mut literal = None;
    scanner.value_atoms(close, |atom| {
        // A tentative macro name can begin with a misplaced record marker.
        literal = match atom {
            Atom::Text(text) => {
                *recovery_start = text.location.span.end;
                first.then_some(text.location.span)
            }
            Atom::Macro(_) => None,
        };
        first = false;
        Ok(())
    })?;
    Ok(literal)
}
