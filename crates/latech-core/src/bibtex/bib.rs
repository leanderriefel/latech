mod index;
mod syntax;

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
};

use super::{
    AuxPlan, Diagnostics, Failure, InputBudget, InputFile, JobLog, Location, MAX_CITATIONS,
    Outcome, Reference, ScanResult, Severity, log::SourceLines, show,
};
pub use index::{EntryIndex, IndexedEntry, index_entries};
use syntax::{Atom, Record, RecordType, Scanner, Token, white};

const MAX_VALUE_BYTES: usize = 1024 * 1024;
const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;
const MAX_STORED_FIELDS: usize = 250_000;
const MAX_MACROS: usize = 100_000;
const MAX_PREAMBLES: usize = 4096;
const CROSSREF: &[u8] = b"crossref";

/// The declarations visible to the bibliography style when it executes READ.
#[derive(Debug)]
pub struct ReadSchema<'a> {
    pub fields: &'a [&'a [u8]],
    pub macros: &'a [(&'a [u8], &'a [u8])],
    pub entry_types: &'a [&'a [u8]],
    pub min_crossrefs: usize,
}

impl Default for ReadSchema<'_> {
    fn default() -> Self {
        Self {
            fields: &[],
            macros: &[],
            entry_types: &[],
            min_crossrefs: 2,
        }
    }
}

impl ReadSchema<'_> {
    fn check_size(&self, location: &Location) -> ScanResult<()> {
        let strings = self
            .fields
            .iter()
            .copied()
            .chain(self.entry_types.iter().copied())
            .chain(self.macros.iter().flat_map(|&(name, value)| [name, value]));
        let bytes = strings.map(<[u8]>::len).try_fold(0usize, |total, length| {
            total
                .checked_add(length)
                .filter(|&bytes| bytes <= super::MAX_INPUT_BYTES)
        });
        if self.fields.len() > MAX_STORED_FIELDS
            || self.entry_types.len() > MAX_CITATIONS
            || self.macros.len() > MAX_MACROS
            || bytes.is_none()
        {
            return Err(Failure::limit(
                location.clone(),
                "bibliography style declarations exceed the size limit",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Value {
    pub location: Location,
    bytes: Arc<[u8]>,
}

impl Value {
    pub(super) fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Debug)]
pub struct Entry {
    pub key: Vec<u8>,
    pub location: Location,
    pub entry_type: Vec<u8>,
    pub type_is_defined: bool,
    pub(crate) scan_order: usize,
    fields: HashMap<Vec<u8>, Value>,
    field_order: Vec<Vec<u8>>,
}

impl Entry {
    /// Look up a lowercase style field. An empty field still has a value.
    pub fn field(&self, name: &[u8]) -> Option<&Value> {
        self.fields.get(name)
    }

    pub(crate) fn iter_fields(&self) -> impl Iterator<Item = (&[u8], &Value)> {
        self.fields
            .iter()
            .map(|(name, value)| (name.as_slice(), value))
    }

    pub(crate) fn field_order(&self) -> &[Vec<u8>] {
        &self.field_order
    }
}

#[derive(Debug)]
pub struct ReadData {
    pub entries: Vec<Entry>,
    pub preambles: Vec<Value>,
}

/// Read BIB files in AUX order using the fields and macros supplied by the
/// style. The resolver receives each database name before extension lookup.
pub fn read_databases(
    plan: &AuxPlan,
    schema: &ReadSchema<'_>,
    resolve: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
) -> Outcome<ReadData> {
    read_databases_recorded(plan, schema, resolve, None)
}

pub(super) fn read_databases_recorded(
    plan: &AuxPlan,
    schema: &ReadSchema<'_>,
    mut resolve: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    log: Option<&mut JobLog>,
) -> Outcome<ReadData> {
    if let Err(failure) = schema.check_size(&plan.style().location) {
        let mut diagnostics = Diagnostics::new(log);
        failure.report(&mut diagnostics);
        return diagnostics.finish(None);
    }
    let mut reader = DatabaseReader::new(plan, schema, log);
    let read = reader.read(plan, schema, &mut resolve);
    let data = match read {
        Ok(data) => data,
        Err(failure) => {
            failure.report(&mut reader.diagnostics);
            None
        }
    };
    reader.diagnostics.finish(data)
}

/// Read selected BibTeX databases for a BibLaTeX/Biber job. Citations come
/// from the BCF section and databases from its bibdata section.
pub(crate) fn read_biblatex_databases(
    main: &InputFile,
    databases: &[Reference],
    citations: &[Reference],
    wildcard_at: Option<usize>,
    schema: &ReadSchema<'_>,
    mut resolve: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
) -> Outcome<ReadData> {
    let anchor = databases
        .first()
        .map(|reference| reference.location.clone())
        .unwrap_or_else(|| main.location(0, 0));
    if let Err(failure) = schema.check_size(&anchor) {
        let mut diagnostics = Diagnostics::new(None);
        failure.report(&mut diagnostics);
        return diagnostics.finish(None);
    }
    let mut budget = match InputBudget::main(main) {
        Ok(budget) => budget,
        Err(failure) => {
            let mut diagnostics = Diagnostics::new(None);
            failure.report(&mut diagnostics);
            return diagnostics.finish(None);
        }
    };
    let mut reader = DatabaseReader::new_with_selection(
        Selection::from_parts(citations, wildcard_at),
        schema,
        None,
    );
    let result = (|| -> ScanResult<Option<ReadData>> {
        reader.define_schema_macros(schema, &anchor)?;
        for reference in databases {
            match budget.load(reference, "BIB database", &mut resolve) {
                Ok(file) => {
                    reader.scan(&file)?;
                }
                Err(failure) if failure.stops_job() => return Err(failure),
                Err(failure) => {
                    failure.report(&mut reader.diagnostics);
                    break;
                }
            }
            if reader.diagnostics.exceeded() {
                return Ok(None);
            }
        }
        reader.finish(schema.min_crossrefs).map(Some)
    })();
    let data = match result {
        Ok(data) => data,
        Err(failure) => {
            failure.report(&mut reader.diagnostics);
            None
        }
    };
    reader.diagnostics.finish(data)
}

struct DatabaseSource<'a> {
    name: &'a [u8],
    lines: SourceLines<'a>,
    kind: &'static [u8],
}

impl<'a> DatabaseSource<'a> {
    fn new(file: &'a InputFile) -> Self {
        Self {
            name: file.name(),
            lines: SourceLines::new(&file.bytes),
            kind: b"entry",
        }
    }
}

struct DatabaseReader<'a> {
    diagnostics: Diagnostics<'a>,
    selection: Selection,
    fields: HashSet<Vec<u8>>,
    entry_types: HashSet<Vec<u8>>,
    macros: HashMap<Vec<u8>, Arc<[u8]>>,
    preambles: Vec<Value>,
    expanded: usize,
    value_buffer: Vec<u8>,
    stored_fields: usize,
    scanned_entries: usize,
}

impl<'a> DatabaseReader<'a> {
    fn new(plan: &AuxPlan, schema: &ReadSchema<'_>, log: Option<&'a mut JobLog>) -> Self {
        Self::new_with_selection(Selection::new(plan), schema, log)
    }

    fn new_with_selection(
        selection: Selection,
        schema: &ReadSchema<'_>,
        log: Option<&'a mut JobLog>,
    ) -> Self {
        let mut fields: HashSet<_> = schema
            .fields
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect();
        fields.insert(CROSSREF.to_vec());
        Self {
            diagnostics: Diagnostics::new(log),
            selection,
            fields,
            entry_types: schema
                .entry_types
                .iter()
                .map(|name| name.to_ascii_lowercase())
                .collect(),
            macros: HashMap::new(),
            preambles: Vec::new(),
            expanded: 0,
            value_buffer: Vec::new(),
            stored_fields: 0,
            scanned_entries: 0,
        }
    }

    fn define_schema_macros(
        &mut self,
        schema: &ReadSchema<'_>,
        location: &Location,
    ) -> ScanResult<()> {
        for (name, value) in schema.macros {
            let name = name.to_ascii_lowercase();
            let mut normalized = Vec::new();
            self.append_text(&mut normalized, value, location)?;
            self.expanded += normalized.len();
            self.define_macro(name, Arc::from(normalized), location)?;
        }
        Ok(())
    }

    fn read(
        &mut self,
        plan: &AuxPlan,
        schema: &ReadSchema<'_>,
        resolve: &mut impl FnMut(&Reference, usize) -> io::Result<InputFile>,
    ) -> ScanResult<Option<ReadData>> {
        let style_span = &plan.style().location;
        self.define_schema_macros(schema, style_span)?;
        let mut budget = plan.input_budget;
        for (index, reference) in plan.databases().iter().enumerate() {
            match budget.load(reference, "BIB database", resolve) {
                Ok(file) => {
                    if let Some(log) = self.diagnostics.log.as_deref_mut() {
                        let number = (index + 1).to_string();
                        log.line(&[b"Database file #", number.as_bytes(), b": ", file.name()]);
                    }
                    self.scan(&file)?;
                }
                Err(failure) if failure.stops_job() => return Err(failure),
                Err(failure) => {
                    failure.report(&mut self.diagnostics);
                    break;
                }
            }
            if self.diagnostics.exceeded() {
                return Ok(None);
            }
        }
        self.finish(schema.min_crossrefs).map(Some)
    }

    fn scan(&mut self, file: &InputFile) -> ScanResult<()> {
        let mut scanner = Scanner::new(file);
        let mut source = self
            .diagnostics
            .log
            .is_some()
            .then(|| DatabaseSource::new(file));
        while scanner.next_record() {
            if let Err(failure) = self.record(&mut scanner, source.as_mut()) {
                if failure.stops_job() {
                    return Err(failure);
                }
                failure.report_with(&mut self.diagnostics, |log, item, classic| {
                    if let (Some(source), Some(classic)) = (&mut source, classic) {
                        let (number, line, column) = source.lines.at(item.location.span.start);
                        log.source_error(
                            classic.as_bytes(),
                            file.name(),
                            number,
                            line,
                            column,
                            source.kind,
                        );
                    } else {
                        log.diagnostic(Severity::Error, item.message.as_bytes());
                    }
                });
            }
            if self.diagnostics.exceeded() {
                break;
            }
        }
        Ok(())
    }

    fn record(
        &mut self,
        scanner: &mut Scanner<'_>,
        mut source: Option<&mut DatabaseSource<'_>>,
    ) -> ScanResult<()> {
        let kind = scanner.record_type()?;
        if let Some(source) = &mut source {
            source.kind = match &kind {
                RecordType::Entry(_) => b"entry",
                _ => b"command",
            };
        }
        match scanner.record_after_type(kind)? {
            Record::Comment => Ok(()),
            Record::String(close) => {
                let name = scanner.identifier(b"=", "BIB string name")?;
                let folded = name.bytes.to_ascii_lowercase();
                // A malformed definition leaves the macro bound to its own name.
                self.define_macro(folded.clone(), Arc::from(folded.as_slice()), &name.location)?;
                scanner.equals()?;
                if let Some(value) = self.value(scanner, close, true, Some(&folded), source)? {
                    self.define_macro(folded, value.bytes, &name.location)?;
                }
                scanner.close_record(close)
            }
            Record::Preamble(close) => {
                if let Some(value) = self.value(scanner, close, true, None, source)? {
                    if self.preambles.len() == MAX_PREAMBLES {
                        return Err(Failure::limit(
                            value.location,
                            "bibliography preamble limit exceeded",
                        ));
                    }
                    self.preambles.push(value);
                }
                scanner.close_record(close)
            }
            Record::Entry { kind, close } => {
                self.entry(scanner, kind.bytes.to_ascii_lowercase(), close, source)
            }
        }
    }

    fn entry(
        &mut self,
        scanner: &mut Scanner<'_>,
        kind: Vec<u8>,
        close: u8,
        mut source: Option<&mut DatabaseSource<'_>>,
    ) -> ScanResult<()> {
        let key = scanner.key(close)?;
        let type_is_defined = self.entry_types.contains(&kind);
        let scan_order = self.scanned_entries;
        self.scanned_entries += 1;
        let selected = self
            .selection
            .begin(&key, kind, type_is_defined, scan_order)?;
        if selected.is_some() && !type_is_defined {
            self.warn_in_database(
                key.location,
                format!(
                    "entry type for {:?} is not defined by the style",
                    show(key.bytes)
                ),
                source.as_deref_mut(),
                [
                    b"entry type for \"",
                    key.bytes,
                    b"\" isn't style-file defined",
                ],
            );
        }
        while let Some(field) = scanner.next_field(close)? {
            let name = selected
                .map(|_| field.bytes.to_ascii_lowercase())
                .filter(|name| self.fields.contains(name));
            let value = self.value(scanner, close, name.is_some(), None, source.as_deref_mut())?;
            if let (Some(index), Some(name), Some(value)) = (selected, name, value) {
                self.store_field(index, name, value)?;
            }
        }
        Ok(())
    }

    fn define_macro(
        &mut self,
        name: Vec<u8>,
        value: Arc<[u8]>,
        location: &Location,
    ) -> ScanResult<()> {
        if self.macros.len() == MAX_MACROS && !self.macros.contains_key(&name) {
            return Err(Failure::limit(
                location.clone(),
                "bibliography macro limit exceeded",
            ));
        }
        self.macros.insert(name, value);
        Ok(())
    }

    fn value(
        &mut self,
        scanner: &mut Scanner<'_>,
        close: u8,
        store: bool,
        definition: Option<&[u8]>,
        mut source: Option<&mut DatabaseSource<'_>>,
    ) -> ScanResult<Option<Value>> {
        let mut location: Option<Location> = None;
        let mut bytes = std::mem::take(&mut self.value_buffer);
        bytes.clear();
        let parsed = scanner.value_atoms(close, |atom| {
            if store {
                let part = match &atom {
                    Atom::Text(part) | Atom::Macro(part) => part,
                };
                location
                    .get_or_insert_with(|| part.location.clone())
                    .span
                    .end = part.location.span.end;
                match atom {
                    Atom::Text(text) => self.append_text(&mut bytes, text.bytes, &text.location)?,
                    Atom::Macro(name) => {
                        let folded = name.bytes.to_ascii_lowercase();
                        if definition == Some(&folded) {
                            self.warn_in_database(
                                name.location,
                                format!(
                                    "bibliography string {:?} is used in its own definition",
                                    show(&folded)
                                ),
                                source.as_deref_mut(),
                                [
                                    b"string name \"",
                                    &folded,
                                    b"\" is used in its own definition",
                                ],
                            );
                        } else if let Some(value) = self.macros.get(&folded) {
                            self.append_macro(&mut bytes, value, &name.location)?;
                        } else {
                            self.warn_in_database(
                                name.location,
                                format!("undefined bibliography string {:?}", show(&folded)),
                                source.as_deref_mut(),
                                [b"string name \"", &folded, b"\" is undefined"],
                            );
                        }
                    }
                }
            }
            Ok(())
        });
        self.value_buffer = bytes;
        parsed?;
        let Some(location) = location else {
            return Ok(None);
        };
        self.expanded += self.value_buffer.len();
        Ok(Some(Value {
            location,
            bytes: Arc::from(self.value_buffer.as_slice()),
        }))
    }

    fn warn_in_database(
        &mut self,
        location: Location,
        message: String,
        source: Option<&mut DatabaseSource<'_>>,
        classic: [&[u8]; 3],
    ) {
        self.diagnostics
            .push_with(Severity::Warning, location, message, |log, item| {
                if let Some(source) = source {
                    let (line, _, _) = source.lines.at(item.location.span.end);
                    log.source_warning(classic, source.name, line);
                }
            });
    }

    fn append_text(
        &self,
        output: &mut Vec<u8>,
        text: &[u8],
        location: &Location,
    ) -> ScanResult<()> {
        let limit = MAX_VALUE_BYTES.min(MAX_EXPANDED_BYTES - self.expanded);
        output.reserve(text.len().min(limit - output.len()));
        for &byte in text {
            let byte = if white(byte) {
                if output.last() == Some(&b' ') {
                    continue;
                }
                b' '
            } else {
                byte
            };
            if output.len() == limit {
                return self.check_expansion(limit + 1, location);
            }
            output.push(byte);
        }
        Ok(())
    }

    fn append_macro(
        &self,
        output: &mut Vec<u8>,
        value: &[u8],
        location: &Location,
    ) -> ScanResult<()> {
        let value = if output.last() == Some(&b' ') {
            value.strip_prefix(b" ").unwrap_or(value)
        } else {
            value
        };
        self.check_expansion(output.len() + value.len(), location)?;
        output.extend_from_slice(value);
        Ok(())
    }

    fn check_expansion(&self, length: usize, location: &Location) -> ScanResult<()> {
        if length > MAX_VALUE_BYTES {
            Err(Failure::limit(
                location.clone(),
                "bibliography value exceeds 1 MiB",
            ))
        } else if length > MAX_EXPANDED_BYTES - self.expanded {
            Err(Failure::limit(
                location.clone(),
                "bibliography expanded text limit exceeded",
            ))
        } else {
            Ok(())
        }
    }

    fn store_field(&mut self, index: usize, name: Vec<u8>, mut value: Value) -> ScanResult<()> {
        let entry = self.selection.slots[index]
            .entry
            .as_ref()
            .expect("selected entry");
        if entry.fields.contains_key(&name) {
            self.diagnostics.warning(
                value.location,
                format!(
                    "ignoring extra {:?} field in entry {:?}",
                    show(&name),
                    show(&entry.key)
                ),
            );
            return Ok(());
        }
        self.claim_fields(1, &value.location)?;
        let bytes = value.bytes.strip_prefix(b" ").unwrap_or(&value.bytes);
        let bytes = bytes.strip_suffix(b" ").unwrap_or(bytes);
        if bytes.len() != value.bytes.len() {
            value.bytes = Arc::from(bytes);
        }
        if name == CROSSREF && self.selection.wildcard_at.is_none() {
            self.selection.crossref(&value)?;
        }
        let entry = self.selection.slots[index]
            .entry
            .as_mut()
            .expect("selected entry");
        entry.fields.insert(name.clone(), value);
        entry.field_order.push(name);
        Ok(())
    }

    fn claim_fields(&mut self, amount: usize, location: &Location) -> ScanResult<()> {
        if amount > MAX_STORED_FIELDS - self.stored_fields {
            return Err(Failure::limit(
                location.clone(),
                "bibliography stored field limit exceeded",
            ));
        }
        self.stored_fields += amount;
        Ok(())
    }

    fn finish(&mut self, min_crossrefs: usize) -> ScanResult<ReadData> {
        let order = self.selection.order();
        self.inherit(&order)?;
        self.prune_crossrefs(&order, min_crossrefs);
        for &index in &order {
            let slot = &self.selection.slots[index];
            if slot.entry.is_none() {
                missing_entry(&mut self.diagnostics, &slot.reference);
            }
            if self.diagnostics.exceeded() {
                break;
            }
        }
        if let Some(at) = self.selection.wildcard_at {
            for slot in &self.selection.slots[at..self.selection.explicit_count] {
                if slot.entry.is_none() {
                    missing_entry(&mut self.diagnostics, &slot.reference);
                }
                if self.diagnostics.exceeded() {
                    break;
                }
            }
        }
        let entries = order
            .into_iter()
            .filter_map(|index| {
                let slot = &mut self.selection.slots[index];
                if slot.inclusion.keep(min_crossrefs) {
                    slot.entry.take()
                } else {
                    None
                }
            })
            .collect();
        Ok(ReadData {
            entries,
            preambles: std::mem::take(&mut self.preambles),
        })
    }

    fn inherit(&mut self, order: &[usize]) -> ScanResult<()> {
        for &index in order {
            let Some((parent, reference)) = self.selection.parent(index) else {
                continue;
            };
            let Some(parent) = parent else {
                continue;
            };
            let child = self.selection.slots[index]
                .entry
                .as_ref()
                .expect("entry with cross-reference");
            let parent = &self.selection.slots[parent];
            let inherited: Vec<_> = parent
                .entry
                .iter()
                .flat_map(|entry| &entry.fields)
                .filter(|(name, _)| {
                    name.as_slice() != CROSSREF && !child.fields.contains_key(*name)
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let mut canonical = reference.clone();
            canonical.bytes = Arc::from(parent.reference.name.as_slice());
            self.claim_fields(inherited.len(), &canonical.location)?;
            let child = self.selection.slots[index]
                .entry
                .as_mut()
                .expect("entry with cross-reference");
            child.fields.insert(CROSSREF.to_vec(), canonical);
            child.field_order.push(CROSSREF.to_vec());
            let mut inherited_names: Vec<_> =
                inherited.iter().map(|(name, _)| name.clone()).collect();
            inherited_names.sort();
            child.field_order.extend(inherited_names);
            child.fields.extend(inherited);
        }
        Ok(())
    }

    fn prune_crossrefs(&mut self, order: &[usize], min_crossrefs: usize) {
        for &index in order {
            let Some((parent, reference)) = self.selection.parent(index) else {
                continue;
            };
            let child = self.selection.slots[index]
                .entry
                .as_ref()
                .expect("entry with cross-reference");
            let parent = parent.map(|index| &self.selection.slots[index]);
            let remove = match parent
                .and_then(|slot| slot.entry.as_ref().map(|entry| (&slot.inclusion, entry)))
            {
                None => {
                    Failure::syntax(
                        reference.location.clone(),
                        format!(
                            "entry {:?} cross-references missing entry {:?}",
                            show(&child.key),
                            show(&reference.bytes)
                        ),
                    )
                    .report(&mut self.diagnostics);
                    true
                }
                Some((inclusion, parent)) => {
                    if parent.fields.contains_key(CROSSREF) {
                        self.diagnostics.warning(
                            reference.location.clone(),
                            format!(
                                "nested bibliography cross-reference from {:?} to {:?}",
                                show(&child.key),
                                show(&parent.key)
                            ),
                        );
                    }
                    !inclusion.keep(min_crossrefs)
                }
            };
            if remove {
                self.selection.slots[index]
                    .entry
                    .as_mut()
                    .expect("entry with cross-reference")
                    .fields
                    .remove(CROSSREF);
            }
            if self.diagnostics.exceeded() {
                break;
            }
        }
    }
}

fn missing_entry(diagnostics: &mut Diagnostics<'_>, reference: &Reference) {
    diagnostics.push_with(
        Severity::Warning,
        reference.location.clone(),
        format!("no bibliography entry for {:?}", show(&reference.name)),
        |log, _| {
            log.line(&[
                b"Warning--I didn't find a database entry for \"",
                &reference.name,
                b"\"",
            ]);
        },
    );
}

enum Inclusion {
    Explicit,
    Wildcard,
    Crossref(usize),
}

impl Inclusion {
    fn keep(&self, min_crossrefs: usize) -> bool {
        !matches!(self, Self::Crossref(count) if *count < min_crossrefs)
    }
}

struct Slot {
    reference: Reference,
    inclusion: Inclusion,
    entry: Option<Entry>,
}

struct Selection {
    indices: HashMap<Vec<u8>, usize>,
    slots: Vec<Slot>,
    explicit_count: usize,
    wildcard_at: Option<usize>,
    wildcard_entries: Vec<usize>,
}

impl Selection {
    fn new(plan: &AuxPlan) -> Self {
        Self::from_parts(plan.citations(), plan.wildcard_at())
    }

    fn from_parts(citations: &[Reference], wildcard_at: Option<usize>) -> Self {
        let explicit_count = citations.len();
        let indices = citations
            .iter()
            .enumerate()
            .map(|(index, reference)| (reference.name.to_ascii_lowercase(), index))
            .collect();
        let slots = citations
            .iter()
            .map(|reference| Slot {
                reference: reference.clone(),
                inclusion: Inclusion::Explicit,
                entry: None,
            })
            .collect();
        Self {
            indices,
            slots,
            explicit_count,
            wildcard_at,
            wildcard_entries: Vec::new(),
        }
    }

    fn begin(
        &mut self,
        key: &Token<'_>,
        entry_type: Vec<u8>,
        type_is_defined: bool,
        scan_order: usize,
    ) -> ScanResult<Option<usize>> {
        let folded = key.bytes.to_ascii_lowercase();
        let index = if let Some(&index) = self.indices.get(&folded) {
            index
        } else if self.wildcard_at.is_some() {
            self.add(
                folded,
                Reference {
                    name: key.bytes.to_vec(),
                    location: key.location.clone(),
                },
                Inclusion::Wildcard,
            )?
        } else {
            return Ok(None);
        };
        let slot = &mut self.slots[index];
        if slot.entry.is_some() {
            return Err(Failure::syntax(
                key.location.clone(),
                format!("repeated BIB entry {:?}", show(key.bytes)),
            ));
        }
        if matches!(slot.inclusion, Inclusion::Crossref(_)) {
            slot.reference.name = key.bytes.to_vec();
        }
        slot.entry = Some(Entry {
            key: slot.reference.name.clone(),
            location: key.location.clone(),
            entry_type,
            type_is_defined,
            scan_order,
            fields: HashMap::new(),
            field_order: Vec::new(),
        });
        if self.wildcard_at.is_some_and(|at| index >= at) {
            self.wildcard_entries.push(index);
        }
        Ok(Some(index))
    }

    fn crossref(&mut self, value: &Value) -> ScanResult<()> {
        let folded = value.bytes.to_ascii_lowercase();
        if let Some(&index) = self.indices.get(&folded) {
            if let Inclusion::Crossref(count) = &mut self.slots[index].inclusion {
                *count += 1;
            }
        } else {
            self.add(
                folded,
                Reference {
                    name: value.bytes.to_vec(),
                    location: value.location.clone(),
                },
                Inclusion::Crossref(1),
            )?;
        }
        Ok(())
    }

    fn add(
        &mut self,
        folded: Vec<u8>,
        reference: Reference,
        inclusion: Inclusion,
    ) -> ScanResult<usize> {
        let index = self.slots.len();
        if index == MAX_CITATIONS {
            return Err(Failure::limit(
                reference.location,
                "bibliography entry limit exceeded",
            ));
        }
        self.indices.insert(folded, index);
        self.slots.push(Slot {
            reference,
            inclusion,
            entry: None,
        });
        Ok(index)
    }

    fn order(&self) -> Vec<usize> {
        if let Some(at) = self.wildcard_at {
            (0..at)
                .chain(self.wildcard_entries.iter().copied())
                .collect()
        } else {
            (0..self.slots.len()).collect()
        }
    }

    fn parent(&self, index: usize) -> Option<(Option<usize>, &Value)> {
        let reference = self.slots[index].entry.as_ref()?.field(CROSSREF)?;
        let parent = self
            .indices
            .get(&reference.bytes.to_ascii_lowercase())
            .copied();
        Some((parent, reference))
    }
}
