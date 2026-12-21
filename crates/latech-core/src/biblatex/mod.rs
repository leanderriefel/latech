//! Native Biber-compatible backend for minimal BibLaTeX `.bcf` jobs.
//!
//! The processor reads the XML control file emitted by BibLaTeX, selects and
//! reads the requested BibTeX databases, applies the BCF source map subset and
//! writes a BibLaTeX auxiliary `.bbl` file plus a deterministic job log.

mod control;
mod expression;
mod names;
mod xml;

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    path::Path,
    sync::Arc,
};

use crate::{
    Span,
    bibtex::{
        Diagnostic, InputFile, JobStatus, Location, ReadSchema, Reference, Severity,
        read_biblatex_databases,
    },
};

use control::{BcfControl, DataList, DataListFilter, SortPass, SourceMap};
use expression::{Regex, expand_field_captures, fixed_equal, split_fixed_list};
use names::{NameList, parse_name_list};

pub const MAX_BCF_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub struct PreparedJob {
    pub bbl: Option<Vec<u8>>,
    pub log: Vec<u8>,
    pub diagnostics: Vec<Diagnostic>,
    pub messages: Vec<Vec<u8>>,
    pub status: JobStatus,
}

const MONTH_MACROS: &[(&[u8], &[u8])] = &[
    (b"jan", b"January"),
    (b"feb", b"February"),
    (b"mar", b"March"),
    (b"apr", b"April"),
    (b"may", b"May"),
    (b"jun", b"June"),
    (b"jul", b"July"),
    (b"aug", b"August"),
    (b"sep", b"September"),
    (b"oct", b"October"),
    (b"nov", b"November"),
    (b"dec", b"December"),
];

/// Process a BCF control file. The resolver receives each BibTeX datasource
/// name from the control file (as written, including any `.bib` suffix).
pub fn prepare_job(
    main: InputFile,
    mut resolve: impl FnMut(&Reference, usize) -> io::Result<InputFile>,
) -> PreparedJob {
    let main_location = main.location(0, 0);
    let main_path = Arc::clone(&main_location.path);
    let mut reporter = Reporter {
        path: main_path,
        diagnostics: Vec::new(),
        log: Vec::new(),
        warnings: 0,
        errors: 0,
    };
    let filename = main_basename(&main_location.path, "bcf");
    let logfile = main_basename(&main_location.path, "blg");
    let basename = main_basename(&main_location.path, "");
    reporter.info(
        "Config.pm:328",
        format!(
            "This is Latech Biber {} (native BibLaTeX backend)",
            env!("CARGO_PKG_VERSION")
        ),
    );
    reporter.info("Config.pm:331", format!("Logfile is '{logfile}'"));
    reporter.info("Biber.pm:421", format!("Reading '{filename}'"));

    if main.bytes().len() > MAX_BCF_BYTES {
        reporter.error(
            (0, main.bytes().len()),
            format!("BCF control file exceeds {MAX_BCF_BYTES} bytes"),
        );
        return finish_without_bbl(reporter, &main_location);
    }
    let root = match xml::parse(main.bytes(), &filename) {
        Ok(root) => root,
        Err(error) => {
            reporter.error(
                (error.start, error.end),
                format!("invalid BCF XML: {}", error.message),
            );
            return finish_without_bbl(reporter, &main_location);
        }
    };
    let parsed = control::parse(&root);
    for issue in parsed.issues {
        if issue.warning {
            reporter.warn_span(issue.span, issue.message);
        } else {
            reporter.error(issue.span, issue.message);
        }
    }
    let control = parsed.control;
    if reporter.errors > 0 {
        return finish_without_bbl(reporter, &main_location);
    }
    if control.version.is_empty() {
        reporter.warn_span(
            (0, main.bytes().len()),
            "BCF control file has no version attribute".into(),
        );
    }
    for map in &control.maps {
        if map.unsupported {
            reporter.warn_span(
                (0, main.bytes().len()),
                "some BCF source map steps are unsupported and were skipped".into(),
            );
        }
    }

    let global_sorting_template = control
        .global_sorting_template
        .clone()
        .or_else(|| {
            control
                .datalists
                .first()
                .map(|datalist| datalist.sorting_template.clone())
        })
        .unwrap_or_else(|| "nty".to_owned());

    let mut datalists: Vec<DataList> = Vec::new();
    for datalist in &control.datalists {
        if !datalists
            .iter()
            .any(|existing| existing.same_identity(datalist))
        {
            datalists.push(datalist.clone());
        }
    }
    let mut sections: BTreeSet<usize> = control.section_numbers.iter().copied().collect();
    for citekey in &control.citekeys {
        sections.insert(citekey.section);
    }
    for datalist in &control.datalists {
        sections.insert(datalist.section);
    }
    for &section in &sections {
        if !datalists.iter().any(|datalist| {
            datalist.section == section && datalist.is_global_default(&global_sorting_template)
        }) {
            datalists.push(DataList::global_default(section, &global_sorting_template));
        }
    }
    for datalist in &datalists {
        if !control
            .sorting_templates
            .contains_key(&datalist.sorting_template)
        {
            reporter.error(
                (0, main.bytes().len()),
                format!(
                    "BCF sorting template {:?} is missing",
                    datalist.sorting_template
                ),
            );
            return finish_without_bbl(reporter, &main_location);
        }
    }

    let mut datasources_by_section: BTreeMap<usize, Vec<Reference>> = BTreeMap::new();
    let mut found_sources: Vec<String> = Vec::new();
    let mut found_sources_seen: HashSet<String> = HashSet::new();
    for source in &control.datasources {
        if source.kind != "file" {
            reporter.error(
                source.span,
                format!(
                    "unsupported BibLaTeX datasource type {:?} (only file datasources are supported)",
                    source.kind
                ),
            );
            continue;
        }
        if source.datatype != "bibtex" {
            reporter.error(
                source.span,
                format!(
                    "unsupported BibLaTeX datasource datatype {:?} (only bibtex is supported)",
                    source.datatype
                ),
            );
            continue;
        }
        if source.glob {
            reporter.error(
                source.span,
                "BibLaTeX glob datasources are unsupported".into(),
            );
            continue;
        }
        let reference = Reference {
            name: source.path.as_bytes().to_vec(),
            location: reporter.location(source.span),
        };
        let entries = datasources_by_section.entry(source.section).or_default();
        if !entries
            .iter()
            .any(|existing| existing.name == reference.name)
        {
            entries.push(reference);
        }
        if found_sources_seen.insert(source.path.clone()) {
            found_sources.push(source.path.clone());
        }
    }
    if reporter.errors > 0 {
        return finish_without_bbl(reporter, &main_location);
    }

    let mut citations: BTreeMap<usize, SectionCitations> = BTreeMap::new();
    for citekey in &control.citekeys {
        let section = citations.entry(citekey.section).or_default();
        section.total_citekeys += 1;
        if citekey.key == "*" {
            section.wildcard = true;
            if citekey.nocite {
                section.wildcard_nocite = true;
            }
            section.wildcard_order = Some(citekey.order);
            continue;
        }
        let folded = citekey.key.to_ascii_lowercase();
        if section.cite_order.contains_key(&folded) {
            continue;
        }
        if citekey.nocite {
            section.nocited.insert(folded.clone(), true);
        } else {
            section.cited.insert(folded.clone());
        }
        section
            .cite_order
            .insert(folded, (citekey.order, citekey.intorder));
        section.explicit.push(Reference {
            name: citekey.key.as_bytes().to_vec(),
            location: reporter.location(citekey.span),
        });
    }
    for (&section, info) in &citations {
        reporter.info(
            "Biber.pm:1002",
            format!(
                "Found {} citekeys in bib section {section}",
                info.total_citekeys
            ),
        );
    }

    // Build a schema containing every field the control file knows about and
    // the source-map input aliases needed before mapping.
    let mut field_names: Vec<Vec<u8>> = control
        .fields
        .values()
        .map(|spec| spec.name.as_bytes().to_vec())
        .collect();
    let mut field_set: HashSet<Vec<u8>> = field_names.iter().cloned().collect();
    let mut add_schema_field = |name: &str, field_names: &mut Vec<Vec<u8>>| {
        if name.contains('$') {
            return;
        }
        let name = name.to_ascii_lowercase();
        if name.is_empty() {
            return;
        }
        let bytes = name.into_bytes();
        if field_set.insert(bytes.clone()) {
            field_names.push(bytes);
        }
    };
    for map in &control.maps {
        if let Some(foreach) = &map.foreach {
            for value in foreach.split(',') {
                add_schema_field(value.trim(), &mut field_names);
            }
        }
        for step in &map.steps {
            for name in [
                step.field_source.as_deref(),
                step.field_target.as_deref(),
                step.field_set.as_deref(),
                step.notfield.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                add_schema_field(name, &mut field_names);
            }
        }
    }
    let field_refs: Vec<&[u8]> = field_names.iter().map(Vec::as_slice).collect();
    let mut type_names: Vec<Vec<u8>> = control
        .entry_types
        .iter()
        .map(|name| name.as_bytes().to_vec())
        .collect();
    let mut type_set: HashSet<Vec<u8>> = type_names.iter().cloned().collect();
    let mut add_schema_type = |name: &str, type_names: &mut Vec<Vec<u8>>| {
        if name.contains('$') {
            return;
        }
        let name = name.to_ascii_lowercase();
        if name.is_empty() {
            return;
        }
        let bytes = name.into_bytes();
        if type_set.insert(bytes.clone()) {
            type_names.push(bytes);
        }
    };
    for map in &control.maps {
        for step in &map.steps {
            for name in [
                step.type_source.as_deref(),
                step.type_target.as_deref(),
                step.entry_new_type.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                add_schema_type(name, &mut type_names);
            }
        }
    }
    let type_refs: Vec<&[u8]> = type_names.iter().map(Vec::as_slice).collect();
    let schema = ReadSchema {
        fields: &field_refs,
        macros: MONTH_MACROS,
        entry_types: &type_refs,
        min_crossrefs: 2,
    };

    let mut map_uniq = MapUniqState::default();
    let mut rendered_sections: Vec<(usize, String)> = Vec::new();
    for (&section, info) in &citations {
        let datasource_refs = datasources_by_section
            .get(&section)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if datasource_refs.is_empty() {
            reporter.error(
                (0, main.bytes().len()),
                format!("BCF section {section} has citekeys but no BibTeX datasource"),
            );
            return finish_without_bbl(reporter, &main_location);
        }
        reporter.info("Biber.pm:4487", format!("Processing section {section}"));
        let wildcard_at = info.wildcard.then_some(info.explicit.len());
        let read = read_biblatex_databases(
            &main,
            datasource_refs,
            &info.explicit,
            wildcard_at,
            &schema,
            &mut resolve,
        );
        let raw_entry_keys: HashSet<String> = read
            .data
            .as_ref()
            .map(|data| {
                data.entries
                    .iter()
                    .map(|entry| String::from_utf8_lossy(&entry.key).to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        for diagnostic in read.diagnostics {
            if diagnostic.severity == Severity::Warning
                && diagnostic.message.starts_with("no bibliography entry for")
            {
                continue;
            }
            reporter.record(diagnostic);
        }
        let Some(data) = read.data else {
            return finish_without_bbl(reporter, &main_location);
        };
        if reporter.errors > 0 {
            return finish_without_bbl(reporter, &main_location);
        }

        let max_key_order = info
            .cite_order
            .values()
            .map(|(order, _)| *order)
            .chain(info.wildcard_order)
            .max()
            .unwrap_or(0);
        let mut pending: Vec<PendingMapEntry> = Vec::with_capacity(data.entries.len());
        let mut created_keys: HashSet<String> = HashSet::new();
        let mut generated_total: usize = 0;
        for (scan_index, entry) in data.entries.iter().enumerate() {
            let key = String::from_utf8_lossy(&entry.key).into_owned();
            let folded = key.to_ascii_lowercase();
            let mut entry_type = String::from_utf8_lossy(&entry.entry_type).to_ascii_lowercase();
            let mut fields: BTreeMap<String, String> = BTreeMap::new();
            for (name, value) in entry.iter_fields() {
                let name = String::from_utf8_lossy(name).to_ascii_lowercase();
                let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                fields.insert(name, value);
            }
            let location = entry.location.clone();
            let citation_state = MapCitationState {
                cited: info.cited.contains(&folded),
                explicit_nocite: info.nocited.get(&folded).copied().unwrap_or(false),
                allkeys_nocite: info.wildcard && info.wildcard_nocite,
            };
            let mapped = apply_source_maps(
                &control,
                MapEntryInput {
                    section,
                    entry_key: &key,
                    datasource: &entry.location.path,
                    citation: citation_state,
                },
                &mut map_uniq,
                &mut entry_type,
                &mut fields,
                &mut reporter,
                &location,
            );
            if mapped.dropped {
                if !info.wildcard && info.cite_order.contains_key(&folded) {
                    reporter.warning(
                        location.clone(),
                        format!(
                            "Entry with key '{key}' in section '{section}' is cited and found but not created (likely due to sourcemap)"
                        ),
                    );
                }
                continue;
            }
            pending.push(PendingMapEntry {
                key,
                entry_type,
                fields,
                location: location.clone(),
                generated: false,
                entry_nocite: false,
                original_scan_index: scan_index,
                original_scan_order: entry.scan_order,
                generated_rank: 0,
            });
            for generated in mapped.generated {
                let folded_generated = generated.key.to_ascii_lowercase();
                created_keys.insert(folded_generated.clone());
                let included = generated.nocite
                    || info.cite_order.contains_key(&folded_generated)
                    || info.wildcard;
                if !included {
                    continue;
                }
                let rank = generated_total;
                generated_total += 1;
                pending.push(PendingMapEntry {
                    key: generated.key,
                    entry_type: generated.entry_type,
                    fields: generated.fields,
                    location: location.clone(),
                    generated: true,
                    entry_nocite: generated.nocite,
                    original_scan_index: scan_index,
                    original_scan_order: 0,
                    generated_rank: rank,
                });
            }
        }

        let mut entry_keys = raw_entry_keys;
        entry_keys.extend(created_keys);
        let mut missing = Vec::new();
        let mut missing_seen = HashSet::new();
        for cite in &info.explicit {
            let folded = String::from_utf8_lossy(&cite.name).to_ascii_lowercase();
            if !entry_keys.contains(&folded) && missing_seen.insert(folded) {
                let key = String::from_utf8_lossy(&cite.name).into_owned();
                reporter.warning(
                    cite.location.clone(),
                    format!("I didn't find a database entry for '{key}' (section {section})"),
                );
                missing.push(key);
            }
        }
        missing.sort();

        let original_count = data.entries.len();
        let mut entries = Vec::with_capacity(pending.len());
        for pending in pending {
            let PendingMapEntry {
                key,
                entry_type,
                mut fields,
                location,
                generated,
                entry_nocite,
                original_scan_index,
                original_scan_order,
                generated_rank,
            } = pending;
            let folded = key.to_ascii_lowercase();
            parse_dates(&mut fields, &mut reporter, &location);
            let mut parsed_names = BTreeMap::new();
            let mut parsed_lists = BTreeMap::new();
            let name_fields: Vec<String> = control
                .fields
                .values()
                .filter(|spec| spec.fieldtype == "list" && spec.datatype == "name")
                .map(|spec| spec.name.clone())
                .collect();
            for name_field in &name_fields {
                if let Some(raw) = fields.get(name_field).cloned() {
                    let list = parse_name_list(&raw);
                    if !list.is_empty() {
                        parsed_names.insert(name_field.clone(), list);
                    }
                    fields.remove(name_field);
                }
            }
            let list_fields: Vec<String> = control
                .fields
                .values()
                .filter(|spec| spec.fieldtype == "list" && spec.datatype != "name")
                .map(|spec| spec.name.clone())
                .collect();
            for list_field in &list_fields {
                if let Some(raw) = fields.get(list_field).cloned() {
                    let items = split_list_items(&raw);
                    if !items.is_empty() {
                        parsed_lists.insert(list_field.clone(), items);
                    }
                    fields.remove(list_field);
                }
            }
            let labelname_source = [
                "shortauthor",
                "author",
                "shorteditor",
                "editor",
                "translator",
            ]
            .into_iter()
            .find(|name| parsed_names.get(*name).is_some_and(|list| !list.is_empty()))
            .map(str::to_owned);
            let labeltitle_source = ["shorttitle", "title", "maintitle"]
                .into_iter()
                .find(|name| fields.get(*name).is_some_and(|value| !value.is_empty()))
                .map(str::to_owned);
            let sortinit = compute_sortinit(
                labelname_source.as_deref(),
                labeltitle_source.as_deref(),
                &parsed_names,
                &fields,
                &key,
            );
            let (page_text, page_range) = match fields.get("pages") {
                Some(value) => format_range(value),
                None => (None, None),
            };
            const UNCITED_GENERATED_ORDER: u32 = 2_000_000_000;
            let (order, intorder) = if info.wildcard {
                let allkeys_order = info.wildcard_order.unwrap_or(0);
                let sequence_index = if generated {
                    generated_rank
                } else {
                    generated_total + original_scan_order
                };
                let biborder = max_key_order
                    .saturating_add(sequence_index as u32)
                    .saturating_add(1);
                match info.cite_order.get(&folded).copied() {
                    Some(cite) if allkeys_order >= cite.0 => cite,
                    Some(_) => (biborder, 0),
                    None => (biborder, 0),
                }
            } else if let Some(&cite) = info.cite_order.get(&folded) {
                cite
            } else if generated {
                (UNCITED_GENERATED_ORDER, UNCITED_GENERATED_ORDER)
            } else {
                (0, original_scan_index as u32)
            };
            let is_nocited = entry_nocite
                || info.nocited.get(&folded).copied().unwrap_or(false)
                || (info.wildcard && !info.cite_order.contains_key(&folded));
            let scan_index = if generated {
                if info.wildcard {
                    generated_rank
                } else {
                    original_count + generated_rank
                }
            } else if info.wildcard && generated_total > 0 {
                generated_total + original_scan_index
            } else {
                original_scan_index
            };
            entries.push(EntryData {
                key,
                entry_type,
                fields,
                names: parsed_names,
                lists: parsed_lists,
                labelname_source,
                labeltitle_source,
                sortinit,
                page_text,
                page_range,
                order,
                intorder,
                scan_index,
                nocite: is_nocited,
            });
        }

        let mut ordered_datalists: Vec<&DataList> = datalists
            .iter()
            .filter(|datalist| {
                datalist.section == section
                    && !(datalist.list_type == "entry"
                        && datalist.sorting_template == global_sorting_template)
            })
            .collect();
        ordered_datalists.sort_by(|left, right| left.sorting_template.cmp(&right.sorting_template));
        ordered_datalists.extend(datalists.iter().filter(|datalist| {
            datalist.section == section
                && datalist.list_type == "entry"
                && datalist.sorting_template == global_sorting_template
        }));
        let mut body = String::new();
        for datalist in ordered_datalists {
            let passes = control
                .sorting_templates
                .get(&datalist.sorting_template)
                .expect("validated sorting template");
            let mut sorted = sorted_indices(&entries, passes, &control);
            sorted.retain(|&index| datalist_passes(datalist, &entries[index]));
            reporter.info(
                "Biber.pm:4307",
                format!(
                    "Sorting list '{}' of type '{}' with template '{}'",
                    datalist.name, datalist.list_type, datalist.sorting_template
                ),
            );
            if sorted.is_empty() {
                continue;
            }
            body.push_str("  \\datalist[");
            body.push_str(&datalist.list_type);
            body.push_str("]{");
            body.push_str(&datalist.name);
            body.push_str("}\n");
            for index in sorted {
                render_entry(&mut body, &control, &entries[index]);
            }
            body.push_str("  \\enddatalist\n");
        }
        if !entries.is_empty() {
            for key in &missing {
                body.push_str("  \\missing{");
                body.push_str(key);
                body.push_str("}\n");
            }
            rendered_sections.push((section, body));
        }
    }

    for source in &found_sources {
        reporter.info(
            "bibtex.pm:1519",
            format!("Found BibTeX data source '{source}'"),
        );
    }
    reporter.info(
        "bbl.pm:676",
        format!("Writing '{}.bbl' with encoding 'UTF-8'", basename),
    );
    let bbl = render_bbl(&control, &rendered_sections);
    reporter.info("bbl.pm:779", format!("Output to {basename}.bbl"));
    if reporter.errors > 0 {
        return finish_without_bbl(reporter, &main_location);
    }
    let log = reporter.finish_log();
    let messages: Vec<Vec<u8>> = reporter
        .log
        .iter()
        .map(|line| line.as_bytes().to_vec())
        .collect();
    PreparedJob {
        bbl: Some(bbl),
        log,
        diagnostics: reporter.diagnostics,
        messages,
        status: JobStatus::Success,
    }
}

fn finish_without_bbl(mut reporter: Reporter, _location: &Location) -> PreparedJob {
    let log = reporter.finish_log();
    let messages: Vec<Vec<u8>> = reporter
        .log
        .iter()
        .map(|line| line.as_bytes().to_vec())
        .collect();
    PreparedJob {
        bbl: None,
        log,
        diagnostics: reporter.diagnostics,
        messages,
        status: if reporter.errors > 0 {
            JobStatus::BibliographyError
        } else {
            JobStatus::Success
        },
    }
}

struct Reporter {
    path: Arc<std::path::Path>,
    diagnostics: Vec<Diagnostic>,
    log: Vec<String>,
    warnings: usize,
    errors: usize,
}

impl Reporter {
    fn location(&self, span: (usize, usize)) -> Location {
        Location {
            path: Arc::clone(&self.path),
            span: Span {
                start: span.0,
                end: span.1,
            },
        }
    }

    fn info(&mut self, module: &str, message: String) {
        self.log.push(format!("[0] {module}> INFO - {message}"));
    }

    fn warn_span(&mut self, span: (usize, usize), message: String) {
        let location = self.location(span);
        self.warning(location, message);
    }

    fn error(&mut self, span: (usize, usize), message: String) {
        let location = self.location(span);
        self.add(Severity::Error, location, message);
    }

    fn warning(&mut self, location: Location, message: String) {
        self.add(Severity::Warning, location, message);
    }

    fn record(&mut self, diagnostic: Diagnostic) {
        self.add(diagnostic.severity, diagnostic.location, diagnostic.message);
    }

    fn add(&mut self, severity: Severity, location: Location, message: String) {
        match severity {
            Severity::Error => {
                self.errors += 1;
                self.log
                    .push(format!("[0] Biber.pm:130> ERROR - {message}"));
            }
            Severity::Warning => {
                self.warnings += 1;
                self.log.push(format!("[0] Biber.pm:132> WARN - {message}"));
            }
        }
        if self.diagnostics.len() < 1024 {
            self.diagnostics.push(Diagnostic {
                severity,
                location,
                message,
            });
        }
    }

    fn finish_log(&mut self) -> Vec<u8> {
        let mut log = self.log.clone();
        if self.errors > 0 {
            log.push(format!("[0] Biber.pm:136> INFO - ERRORS: {}", self.errors));
        }
        if self.warnings > 0 {
            log.push(format!(
                "[0] Biber.pm:134> INFO - WARNINGS: {}",
                self.warnings
            ));
        }
        let mut out = String::new();
        for line in &log {
            out.push_str(line);
            out.push('\n');
        }
        out.into_bytes()
    }
}

fn main_basename(path: &std::path::Path, extension: &str) -> String {
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "job".to_owned());
    if extension.is_empty() {
        stem
    } else {
        format!("{stem}.{extension}")
    }
}

#[derive(Clone, Copy)]
struct MapCitationState {
    cited: bool,
    explicit_nocite: bool,
    allkeys_nocite: bool,
}

impl MapCitationState {
    fn cited_or_nocited(self) -> bool {
        self.cited || self.explicit_nocite
    }

    fn nocited(self) -> bool {
        !self.cited && (self.explicit_nocite || self.allkeys_nocite)
    }

    fn starnocited(self) -> bool {
        // Biber 2.21 treats starnocited as true unless nocite=* included an
        // explicitly cited or nocited key.
        !(self.allkeys_nocite && (self.cited || self.explicit_nocite))
    }
}

struct MapEntryInput<'a> {
    section: usize,
    entry_key: &'a str,
    datasource: &'a Path,
    citation: MapCitationState,
}

fn perl_truthy(value: &str) -> bool {
    !value.is_empty() && value != "0"
}

struct PendingMapEntry {
    key: String,
    entry_type: String,
    fields: BTreeMap<String, String>,
    location: Location,
    generated: bool,
    entry_nocite: bool,
    original_scan_index: usize,
    original_scan_order: usize,
    generated_rank: usize,
}

#[derive(Default)]
struct MapUniqState {
    next: u64,
    last: String,
}

impl MapUniqState {
    fn replace(&mut self, value: &str, loop_value: &str) -> String {
        if !perl_truthy(loop_value) {
            return value.to_owned();
        }
        let mut out = value.replace("$MAPLOOP", loop_value);
        out = out.replace("$MAPUNIQVAL", &self.last);
        if out.contains("$MAPUNIQ") {
            self.next += 1;
            let id = format!("ltmap{:08x}", self.next);
            out = out.replace("$MAPUNIQ", &id);
            self.last = id;
        }
        out
    }
}

struct MapEntryState {
    key: String,
    entrykey_value: String,
    entry_type: String,
    fields: BTreeMap<String, String>,
    nocite: bool,
}

struct GeneratedMapEntry {
    key: String,
    entry_type: String,
    fields: BTreeMap<String, String>,
    nocite: bool,
}

struct MappedOutcome {
    dropped: bool,
    generated: Vec<GeneratedMapEntry>,
}

fn generated_index(states: &[MapEntryState], key: &str) -> Option<usize> {
    states
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, state)| state.key == key)
        .map(|(index, _)| index)
}

fn insert_generated(states: &mut Vec<MapEntryState>, mut state: MapEntryState, nocite: bool) {
    if let Some(index) = generated_index(states, &state.key) {
        state.nocite |= states[index].nocite || nocite;
        states[index] = state;
    } else {
        state.nocite = nocite;
        states.push(state);
    }
}

fn foreach_values(
    control: &BcfControl,
    map: &SourceMap,
    fields: &BTreeMap<String, String>,
) -> Vec<String> {
    let Some(raw) = &map.foreach else {
        return vec![String::new()];
    };
    if let Some(members) = control.datafield_sets.get(&raw.to_ascii_lowercase()) {
        return members.clone();
    }
    let field_name = raw.to_ascii_lowercase();
    if let Some(value) = fields.get(&field_name)
        && perl_truthy(value)
    {
        return split_fixed_list(value);
    }
    split_fixed_list(raw)
}

fn datasource_matches(path: &Path, wanted: &str) -> bool {
    if path.to_string_lossy() == wanted {
        return true;
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == wanted)
}

fn source_map_applies(
    map: &SourceMap,
    section: usize,
    entry_type: &str,
    datasource: &Path,
) -> bool {
    if map.unsupported {
        return false;
    }
    if map.refsection.is_some_and(|wanted| wanted != section) {
        return false;
    }
    if !map.per_type.is_empty()
        && !map
            .per_type
            .iter()
            .any(|wanted| entry_type.eq_ignore_ascii_case(wanted))
    {
        return false;
    }
    if map
        .per_nottype
        .iter()
        .any(|wanted| entry_type.eq_ignore_ascii_case(wanted))
    {
        return false;
    }
    if !map.per_datasource.is_empty()
        && !map
            .per_datasource
            .iter()
            .any(|wanted| datasource_matches(datasource, wanted))
    {
        return false;
    }
    true
}

fn resolve_regex<'a>(
    regex_match: &'a control::RegexMatch,
    loop_value: &str,
    uniq: &mut MapUniqState,
    reporter: &mut Reporter,
    location: &Location,
) -> Option<Cow<'a, Regex>> {
    let pattern = uniq.replace(&regex_match.pattern, loop_value);
    if pattern == regex_match.pattern {
        return Some(Cow::Borrowed(&regex_match.regex));
    }
    match Regex::compile(&pattern, regex_match.case_insensitive) {
        Ok(regex) => Some(Cow::Owned(regex)),
        Err(message) => {
            reporter.warn_span(
                (location.span.start, location.span.end),
                format!("BCF source map expression {pattern:?}: {message}; step skipped"),
            );
            None
        }
    }
}

fn apply_source_maps(
    control: &BcfControl,
    input: MapEntryInput<'_>,
    uniq: &mut MapUniqState,
    entry_type: &mut String,
    fields: &mut BTreeMap<String, String>,
    reporter: &mut Reporter,
    location: &Location,
) -> MappedOutcome {
    let MapEntryInput {
        section,
        entry_key,
        datasource,
        citation,
    } = input;
    let mut states = vec![MapEntryState {
        key: entry_key.to_owned(),
        entrykey_value: entry_key.to_owned(),
        entry_type: entry_type.clone(),
        fields: fields.clone(),
        nocite: false,
    }];
    let mut dropped = false;
    'maps: for map in &control.maps {
        if !source_map_applies(map, section, &states[0].entry_type, datasource) {
            continue;
        }
        let mut last_type = states[0].entry_type.clone();
        let mut last_field: Option<String> = None;
        let mut last_fieldval: Option<String> = None;
        let mut last_captures: Vec<String> = Vec::new();
        for loop_value in foreach_values(control, map, &states[0].fields) {
            for step in &map.steps {
                if step.entry_null {
                    dropped = true;
                    break 'maps;
                }
                let overwrite = step.overwrite.unwrap_or(map.overwrite);
                if let Some(raw_new) = &step.entry_new {
                    let mut newkey = uniq.replace(raw_new, &loop_value);
                    if perl_truthy(&newkey) {
                        newkey = expand_field_captures(&newkey, &last_captures);
                        let newtype = step
                            .entry_new_type
                            .as_ref()
                            .map(|raw| uniq.replace(raw, &loop_value))
                            .filter(|value| perl_truthy(value));
                        let Some(newtype) = newtype else {
                            reporter.warn_span(
                                (location.span.start, location.span.end),
                                "BCF source map entry creation is missing entrynewtype; step skipped"
                                    .into(),
                            );
                            continue;
                        };
                        let state = MapEntryState {
                            key: newkey.clone(),
                            entrykey_value: newkey,
                            entry_type: newtype.to_ascii_lowercase(),
                            fields: BTreeMap::new(),
                            nocite: false,
                        };
                        insert_generated(&mut states, state, step.entry_nocite);
                    }
                }
                if let Some(raw_clone) = &step.entry_clone {
                    let mut clonekey = uniq.replace(raw_clone, &loop_value);
                    if perl_truthy(&clonekey) {
                        clonekey = expand_field_captures(&clonekey, &last_captures);
                        let state = MapEntryState {
                            key: clonekey,
                            entrykey_value: states[0].entrykey_value.clone(),
                            entry_type: states[0].entry_type.clone(),
                            fields: states[0].fields.clone(),
                            nocite: false,
                        };
                        insert_generated(&mut states, state, step.entry_nocite);
                    }
                }
                let mut target_index = 0usize;
                if let Some(raw_target) = &step.entry_target {
                    let target_key = uniq.replace(raw_target, &loop_value);
                    if perl_truthy(&target_key) {
                        let target_key = expand_field_captures(&target_key, &last_captures);
                        if let Some(index) = generated_index(&states, &target_key) {
                            target_index = index;
                        } else {
                            reporter.warn_span(
                                (location.span.start, location.span.end),
                                format!(
                                    "BCF source map entry {entry_key:?} targets missing entry {target_key:?}; step skipped"
                                ),
                            );
                            continue;
                        }
                    }
                }
                if let Some(source_raw) = &step.type_source {
                    let source = uniq.replace(source_raw, &loop_value).to_ascii_lowercase();
                    if states[target_index].entry_type != source {
                        if step.final_step {
                            break;
                        }
                        continue;
                    }
                    last_type = states[target_index].entry_type.clone();
                    if let Some(target_raw) = &step.type_target {
                        let target = uniq.replace(target_raw, &loop_value).to_ascii_lowercase();
                        states[target_index].entry_type = target;
                    }
                }
                if let Some(raw) = &step.notfield {
                    let name = uniq.replace(raw, &loop_value).to_ascii_lowercase();
                    if states[target_index].fields.contains_key(&name) {
                        if step.final_step {
                            break;
                        }
                        continue;
                    }
                }
                let mut condition_failed = false;
                if step.entrykey_citedornocited && !citation.cited_or_nocited() {
                    condition_failed = true;
                }
                if !condition_failed && step.entrykey_cited && !citation.cited {
                    condition_failed = true;
                }
                if !condition_failed && step.entrykey_nocited && !citation.nocited() {
                    condition_failed = true;
                }
                if !condition_failed && step.entrykey_allnocited && !citation.allkeys_nocite {
                    condition_failed = true;
                }
                if !condition_failed && step.entrykey_starnocited && !citation.starnocited() {
                    condition_failed = true;
                }
                if condition_failed {
                    if step.final_step {
                        break;
                    }
                    continue;
                }
                if let Some(source_raw) = &step.field_source {
                    let source = uniq.replace(source_raw, &loop_value).to_ascii_lowercase();
                    if source != "entrykey" && !states[target_index].fields.contains_key(&source) {
                        if step.final_step {
                            break;
                        }
                        continue;
                    }
                    last_field = Some(source.clone());
                    let last_value = if source == "entrykey" {
                        states[target_index].entrykey_value.clone()
                    } else {
                        states[target_index]
                            .fields
                            .get(&source)
                            .cloned()
                            .unwrap_or_default()
                    };
                    last_fieldval = Some(last_value.clone());

                    if let Some(fixed) = &step.fixed_matches {
                        let replacements = step
                            .replace
                            .as_deref()
                            .map(split_fixed_list)
                            .unwrap_or_default();
                        if fixed.values.len() != replacements.len() {
                            continue;
                        }
                        for (index, wanted) in fixed.values.iter().enumerate() {
                            if fixed_equal(&last_value, wanted, fixed.case_insensitive) {
                                states[target_index]
                                    .fields
                                    .insert(source.clone(), replacements[index].clone());
                            }
                        }
                    }

                    if let Some(regex_match) = &step.regex_match {
                        let regex =
                            match resolve_regex(regex_match, &loop_value, uniq, reporter, location)
                            {
                                Some(regex) => regex,
                                None => continue,
                            };
                        match &step.replace {
                            Some(replacement) => {
                                if source == "entrykey" {
                                    continue;
                                }
                                let replacement = uniq.replace(replacement, &loop_value);
                                match regex.replace_all(&last_value, &replacement) {
                                    Ok(replaced) => {
                                        states[target_index]
                                            .fields
                                            .insert(source.clone(), replaced);
                                    }
                                    Err(message) => reporter.warn_span(
                                        (location.span.start, location.span.end),
                                        format!("BCF source map {message}; step skipped"),
                                    ),
                                }
                            }
                            None => {
                                let found = match regex.find(&last_value) {
                                    Ok(found) => found,
                                    Err(message) => {
                                        reporter.warn_span(
                                            (location.span.start, location.span.end),
                                            format!("BCF source map {message}; step skipped"),
                                        );
                                        continue;
                                    }
                                };
                                let matched = if regex_match.negated {
                                    found.is_none()
                                } else {
                                    found.is_some()
                                };
                                if !matched {
                                    last_captures.clear();
                                    if step.final_step {
                                        break;
                                    }
                                    continue;
                                }
                                last_captures.clear();
                                if regex_match.negated {
                                    last_captures.push("1".to_owned());
                                } else if let Some(found) = found {
                                    let chars: Vec<char> = last_value.chars().collect();
                                    for span in &found.captures {
                                        last_captures.push(match span {
                                            Some((start, end)) => {
                                                chars[*start..*end].iter().collect()
                                            }
                                            None => String::new(),
                                        });
                                    }
                                }
                            }
                        }
                    }

                    if let Some(target_raw) = &step.field_target {
                        if source == "entrykey" {
                            continue;
                        }
                        let target = uniq.replace(target_raw, &loop_value).to_ascii_lowercase();
                        if states[target_index].fields.contains_key(&target) && !overwrite {
                            continue;
                        }
                        let value = if target_index == 0 {
                            states[0]
                                .fields
                                .get(&source)
                                .cloned()
                                .unwrap_or_else(|| last_value.clone())
                        } else {
                            states[0].fields.get(&source).cloned().unwrap_or_default()
                        };
                        states[target_index].fields.insert(target.clone(), value);
                        states[target_index].fields.remove(&source);
                    }
                } else if step.notfield.is_some() {
                    last_field = None;
                    last_fieldval = None;
                }
                if let Some(set_raw) = &step.field_set {
                    let set = uniq.replace(set_raw, &loop_value).to_ascii_lowercase();
                    if step.null {
                        states[target_index].fields.remove(&set);
                    } else if states[target_index].fields.contains_key(&set) && !overwrite {
                        if step.final_step {
                            break;
                        }
                        continue;
                    } else {
                        let raw_orig = if step.append || step.appendstrict {
                            states[target_index]
                                .fields
                                .get(&set)
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let orig = if perl_truthy(&raw_orig) {
                            raw_orig
                        } else {
                            String::new()
                        };
                        let value = if step.origentrytype {
                            if !perl_truthy(&last_type) {
                                continue;
                            }
                            last_type.clone()
                        } else if step.origfieldval {
                            match last_fieldval.as_deref() {
                                Some(value) if perl_truthy(value) => value.to_owned(),
                                _ => continue,
                            }
                        } else if step.origfield {
                            match last_field.as_deref() {
                                Some(value) if perl_truthy(value) => value.to_owned(),
                                _ => continue,
                            }
                        } else if let Some(raw_value) = &step.field_value {
                            let substituted = uniq.replace(raw_value, &loop_value);
                            expand_field_captures(&substituted, &last_captures)
                        } else {
                            reporter.warn_span(
                                (location.span.start, location.span.end),
                                format!("BCF source map sets field {set:?} without a value"),
                            );
                            continue;
                        };
                        let combined = if step.appendstrict {
                            if perl_truthy(&orig) {
                                format!("{orig}{value}")
                            } else {
                                String::new()
                            }
                        } else if step.append {
                            format!("{orig}{value}")
                        } else {
                            value
                        };
                        states[target_index].fields.insert(set, combined);
                    }
                }
            }
        }
    }
    let mut states_iter = states.into_iter();
    if let Some(original) = states_iter.next() {
        *entry_type = original.entry_type;
        *fields = original.fields;
    }
    MappedOutcome {
        dropped,
        generated: if dropped {
            Vec::new()
        } else {
            states_iter
                .map(|state| GeneratedMapEntry {
                    key: state.key,
                    entry_type: state.entry_type,
                    fields: state.fields,
                    nocite: state.nocite,
                })
                .collect()
        },
    }
}

fn parse_dates(
    fields: &mut BTreeMap<String, String>,
    reporter: &mut Reporter,
    location: &Location,
) {
    let mut warnings = Vec::new();
    for (field, prefix) in [
        ("date", ""),
        ("eventdate", "event"),
        ("origdate", "orig"),
        ("urldate", "url"),
    ] {
        if let Some(raw) = fields.remove(field) {
            if let Some(parts) = parse_iso_date(&raw) {
                if let Some(year) = parts.year {
                    fields.insert(format!("{prefix}year"), year);
                }
                if let Some(month) = parts.month {
                    fields.insert(format!("{prefix}month"), month);
                }
                if let Some(day) = parts.day {
                    fields.insert(format!("{prefix}day"), day);
                }
                fields.insert(format!("{prefix}dateera"), "ce".to_owned());
            } else {
                warnings.push(format!("invalid BibLaTeX {field} date {raw:?}; ignored"));
            }
        }
    }
    if let Some(month) = fields.get("month").cloned() {
        if let Some(number) = parse_month(&month) {
            fields.insert("month".to_owned(), number.to_string());
        } else {
            warnings.push(format!("invalid BibLaTeX month {month:?}; kept as text"));
        }
    }
    for warning in warnings {
        reporter.warning(location.clone(), warning);
    }
}

struct IsoDate {
    year: Option<String>,
    month: Option<String>,
    day: Option<String>,
}

fn parse_iso_date(raw: &str) -> Option<IsoDate> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let start = raw.split('/').next().unwrap_or(raw).trim();
    let mut parts = start.split('-');
    let year: u32 = parts.next()?.trim().parse().ok()?;
    if !(1..=9999).contains(&year) {
        return None;
    }
    let year = Some(year.to_string());
    let month = match parts.next() {
        None | Some("") => None,
        Some(part) => {
            let value: u32 = part.trim().parse().ok()?;
            if !(1..=12).contains(&value) {
                return None;
            }
            Some(value.to_string())
        }
    };
    let day = match parts.next() {
        None | Some("") => None,
        Some(part) => {
            let value: u32 = part.trim().parse().ok()?;
            if !(1..=31).contains(&value) {
                return None;
            }
            Some(value.to_string())
        }
    };
    if parts.next().is_some() {
        return None;
    }
    Some(IsoDate { year, month, day })
}

fn parse_month(raw: &str) -> Option<u32> {
    let raw = raw.trim().trim_matches('{').trim_matches('}').trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(number) = raw.parse::<u32>() {
        return (1..=12).contains(&number).then_some(number);
    }
    let lower = raw.to_ascii_lowercase();
    let names = [
        ("jan", 1),
        ("feb", 2),
        ("mar", 3),
        ("apr", 4),
        ("may", 5),
        ("jun", 6),
        ("jul", 7),
        ("aug", 8),
        ("sep", 9),
        ("oct", 10),
        ("nov", 11),
        ("dec", 12),
    ];
    names
        .iter()
        .find(|(name, _)| lower == *name || lower.starts_with(name))
        .map(|(_, number)| *number)
}

fn split_list_items(raw: &str) -> Vec<String> {
    split_top_level_and(raw)
}

fn split_top_level_and(raw: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut index = 0usize;
    while index < raw.len() {
        let ch = raw[index..].chars().next().unwrap();
        let len = ch.len_utf8();
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && ch.is_whitespace() => {
                let mut word_start = index + len;
                while word_start < raw.len() {
                    let next = raw[word_start..].chars().next().unwrap();
                    if !next.is_whitespace() {
                        break;
                    }
                    word_start += next.len_utf8();
                }
                if raw[word_start..].len() >= 3
                    && raw[word_start..word_start + 3].eq_ignore_ascii_case("and")
                    && raw
                        .as_bytes()
                        .get(word_start + 3)
                        .is_none_or(|byte| byte.is_ascii_whitespace() || *byte == b'{')
                {
                    let piece = raw[start..index].trim();
                    if !piece.is_empty() {
                        pieces.push(piece.to_owned());
                    }
                    let mut next = word_start + 3;
                    while next < raw.len() {
                        let after = raw[next..].chars().next().unwrap();
                        if !after.is_whitespace() {
                            break;
                        }
                        next += after.len_utf8();
                    }
                    start = next;
                    index = next;
                    continue;
                }
            }
            _ => {}
        }
        index += len;
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        pieces.push(tail.to_owned());
    }
    if pieces.is_empty() {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            pieces.push(trimmed.to_owned());
        }
    }
    pieces
}

#[derive(Default)]
struct SectionCitations {
    wildcard: bool,
    wildcard_nocite: bool,
    wildcard_order: Option<u32>,
    explicit: Vec<Reference>,
    cited: HashSet<String>,
    nocited: HashMap<String, bool>,
    cite_order: HashMap<String, (u32, u32)>,
    total_citekeys: usize,
}

struct EntryData {
    key: String,
    entry_type: String,
    fields: BTreeMap<String, String>,
    names: BTreeMap<String, NameList>,
    lists: BTreeMap<String, Vec<String>>,
    labelname_source: Option<String>,
    labeltitle_source: Option<String>,
    sortinit: String,
    page_text: Option<String>,
    page_range: Option<i64>,
    order: u32,
    intorder: u32,
    scan_index: usize,
    nocite: bool,
}

fn compute_sortinit(
    labelname: Option<&str>,
    labeltitle: Option<&str>,
    names: &BTreeMap<String, NameList>,
    fields: &BTreeMap<String, String>,
    key: &str,
) -> String {
    if let Some(name) = labelname
        && let Some(list) = names.get(name)
        && let Some(first) = list.names.first()
    {
        for part in [&first.family, &first.prefix, &first.given] {
            if let Some(ch) = names::first_letter(part) {
                return ch.to_uppercase().collect();
            }
        }
    }
    if let Some(field) = labeltitle
        && let Some(value) = fields.get(field)
        && let Some(ch) = names::first_letter(value)
    {
        return ch.to_uppercase().collect();
    }
    key.chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_default()
}

fn format_range(raw: &str) -> (Option<String>, Option<i64>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let mut formatted = trimmed.replace("--", "\\bibrangedash ");
    while formatted.contains("\\bibrangedash  ") {
        formatted = formatted.replace("\\bibrangedash  ", "\\bibrangedash ");
    }
    let range = (|| {
        let (start, end) = formatted.split_once("\\bibrangedash ")?;
        let start: i64 = start.trim().parse().ok()?;
        let end: i64 = end.trim().parse().ok()?;
        (end >= start).then_some(end - start + 1)
    })();
    (Some(formatted), range)
}

fn normalize_text(input: &str) -> String {
    let mut out = String::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some(next) if next.is_ascii_alphabetic() => {
                    while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                        chars.next();
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '{' || ch == '}' || ch == '$' {
            continue;
        }
        let folded = match ch {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => {
                'a'
            }
            'Æ' | 'æ' => 'a',
            'Ç' | 'ç' => 'c',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ñ' | 'ñ' => 'n',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => {
                'o'
            }
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
            'ß' => 's',
            other => other,
        };
        let folded = folded.to_lowercase().next().unwrap_or(folded);
        if folded.is_alphanumeric() {
            out.push(folded);
        } else if folded.is_whitespace() && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

fn name_sort_key(list: &NameList) -> String {
    let mut out = String::new();
    for name in &list.names {
        if !out.is_empty() {
            out.push('\u{1f}');
        }
        out.push_str(&normalize_text(&name.prefix));
        out.push(' ');
        out.push_str(&normalize_text(&name.family));
        out.push(' ');
        out.push_str(&normalize_text(&name.given));
        out.push(' ');
        out.push_str(&normalize_text(&name.suffix));
    }
    out.trim().to_owned()
}

#[derive(Debug, PartialEq, Eq)]
enum SortValue {
    Int(i64),
    Text(String),
}

impl SortValue {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Int(left), Self::Int(right)) => left.cmp(right),
            (Self::Text(left), Self::Text(right)) => left.cmp(right),
            (left, right) => format!("{left:?}").cmp(&format!("{right:?}")),
        }
    }
}

fn sort_field_value(
    entry: &EntryData,
    field: &str,
    literal: bool,
    control: &BcfControl,
) -> Option<SortValue> {
    if literal {
        return (!field.is_empty()).then(|| {
            field
                .parse::<i64>()
                .map(SortValue::Int)
                .unwrap_or_else(|_| SortValue::Text(normalize_text(field)))
        });
    }
    match field {
        "citeorder" => return Some(SortValue::Int(i64::from(entry.order))),
        "intciteorder" => return Some(SortValue::Int(i64::from(entry.intorder))),
        "presort" => {
            let value = entry
                .fields
                .get("presort")
                .map(String::as_str)
                .unwrap_or(control.presort.as_str());
            return (!value.is_empty()).then(|| SortValue::Text(normalize_text(value)));
        }
        "sortname" => {
            if let Some(value) = entry.fields.get("sortname") {
                return Some(SortValue::Text(normalize_text(value)));
            }
            return None;
        }
        "sortkey" => {
            return entry
                .fields
                .get("sortkey")
                .map(|value| SortValue::Text(normalize_text(value)));
        }
        "sortyear" | "year" | "volume" => {
            if let Some(value) = entry.fields.get(field) {
                let trimmed = value.trim();
                if let Ok(number) = trimmed.parse::<i64>() {
                    return Some(SortValue::Int(number));
                }
                return Some(SortValue::Text(normalize_text(trimmed)));
            }
            if let Some(names) = entry.names.get(field) {
                return (!names.is_empty()).then(|| SortValue::Text(name_sort_key(names)));
            }
            return None;
        }
        _ => {}
    }
    if let Some(names) = entry.names.get(field) {
        if names.is_empty() {
            return None;
        }
        return Some(SortValue::Text(name_sort_key(names)));
    }
    if let Some(items) = entry.lists.get(field) {
        if items.is_empty() {
            return None;
        }
        return Some(SortValue::Text(normalize_text(&items.join(" "))));
    }
    if let Some(value) = entry.fields.get(field) {
        if value.is_empty() {
            return None;
        }
        if let Some(spec) = control.fields.get(field)
            && spec.datatype == "integer"
            && let Ok(number) = value.trim().parse::<i64>()
        {
            return Some(SortValue::Int(number));
        }
        let normalized = normalize_text(value);
        if normalized.is_empty() {
            return None;
        }
        return Some(SortValue::Text(normalized));
    }
    None
}

fn sort_key_for_pass(
    entry: &EntryData,
    pass: &SortPass,
    control: &BcfControl,
) -> Option<SortValue> {
    for item in &pass.items {
        if let Some(value) = sort_field_value(entry, &item.field, item.literal, control) {
            return Some(value);
        }
    }
    None
}

fn sorted_indices(entries: &[EntryData], passes: &[SortPass], control: &BcfControl) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&left_index, &right_index| {
        let left = &entries[left_index];
        let right = &entries[right_index];
        for pass in passes {
            let left_key = sort_key_for_pass(left, pass, control);
            let right_key = sort_key_for_pass(right, pass, control);
            let ordering = match (&left_key, &right_key) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(a), Some(b)) => a.cmp(b),
            };
            if ordering != std::cmp::Ordering::Equal {
                return ordering;
            }
        }
        left.scan_index.cmp(&right.scan_index)
    });
    order
}

fn datalist_passes(datalist: &DataList, entry: &EntryData) -> bool {
    datalist.filters.iter().all(|group| {
        group
            .filters
            .iter()
            .any(|filter| entry_passes_filter(filter, entry))
    })
}

fn entry_passes_filter(filter: &DataListFilter, entry: &EntryData) -> bool {
    match filter.kind.as_str() {
        "type" => entry.entry_type == filter.value.to_ascii_lowercase(),
        "nottype" => entry.entry_type != filter.value.to_ascii_lowercase(),
        "subtype" => entry
            .fields
            .get("entrysubtype")
            .is_some_and(|value| *value == filter.value.to_ascii_lowercase()),
        "notsubtype" => entry
            .fields
            .get("entrysubtype")
            .is_none_or(|value| *value != filter.value.to_ascii_lowercase()),
        "keyword" => entry_has_keyword(entry, &filter.value),
        "notkeyword" => !entry_has_keyword(entry, &filter.value),
        "field" => entry_has_field(entry, &filter.value),
        "notfield" => !entry_has_field(entry, &filter.value),
        _ => true,
    }
}

fn entry_has_field(entry: &EntryData, field: &str) -> bool {
    entry.fields.contains_key(field)
        || entry.names.contains_key(field)
        || entry.lists.contains_key(field)
}

fn entry_has_keyword(entry: &EntryData, keyword: &str) -> bool {
    entry
        .fields
        .get("keywords")
        .is_some_and(|raw| split_keywords(raw).iter().any(|item| item == keyword))
}

fn split_keywords(raw: &str) -> Vec<String> {
    let mut items: Vec<String> = raw.split(',').map(|item| item.trim().to_owned()).collect();
    while items.last().is_some_and(String::is_empty) {
        items.pop();
    }
    items
}

fn render_bbl(control: &BcfControl, sections: &[(usize, String)]) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("% $ biblatex auxiliary file $\n");
    out.push_str(&format!(
        "% $ biblatex bbl format version {} $\n",
        control.bbl_version
    ));
    out.push_str("% Do not modify the above lines!\n");
    out.push_str("%\n");
    out.push_str("% This is an auxiliary file used by the 'biblatex' package.\n");
    out.push_str("% This file may safely be deleted. It will be recreated by\n");
    out.push_str("% biber as required.\n");
    out.push_str("%\n");
    out.push_str("\\begingroup\n");
    out.push_str("\\makeatletter\n");
    out.push_str("\\@ifundefined{ver@biblatex.sty}\n");
    out.push_str("  {\\@latex@error\n");
    out.push_str("     {Missing 'biblatex' package}\n");
    out.push_str("     {The bibliography requires the 'biblatex' package.}\n");
    out.push_str("      \\aftergroup\\endinput}\n");
    out.push_str("  {}\n");
    out.push_str("\\endgroup\n");
    out.push_str("\n\n");
    for (index, (section, body)) in sections.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&format!("\\refsection{{{section}}}\n"));
        out.push_str(body);
        out.push_str("\\endrefsection\n");
    }
    out.push_str("\\endinput\n");
    out.into_bytes()
}

fn render_entry(out: &mut String, control: &BcfControl, entry: &EntryData) {
    out.push_str("    \\entry{");
    out.push_str(&entry.key);
    out.push_str("}{");
    out.push_str(&entry.entry_type);
    out.push_str("}{}{}\n");
    for (name, list) in &entry.names {
        if list.more {
            out.push_str("      \\true{more");
            out.push_str(name);
            out.push_str("}\n");
            if entry.labelname_source.as_deref() == Some(name.as_str()) {
                out.push_str("      \\true{morelabelname}\n");
            }
        }
    }
    for (name, list) in &entry.names {
        out.push_str("      \\name{");
        out.push_str(name);
        out.push_str("}{");
        out.push_str(&list.names.len().to_string());
        out.push_str("}{}{%\n");
        for person in &list.names {
            out.push_str("        {{hash=");
            out.push_str(&person.hash);
            out.push_str("}{%\n");
            let parts = [
                ("family", &person.family),
                ("familyi", &person.familyi),
                ("given", &person.given),
                ("giveni", &person.giveni),
                ("prefix", &person.prefix),
                ("prefixi", &person.prefixi),
                ("suffix", &person.suffix),
                ("suffixi", &person.suffixi),
            ]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .collect::<Vec<_>>();
            for (index, (key, value)) in parts.iter().enumerate() {
                out.push_str("           ");
                out.push_str(key);
                out.push('=');
                out.push('{');
                out.push_str(value);
                if index + 1 == parts.len() {
                    out.push_str("}}}%\n");
                } else {
                    out.push_str("},\n");
                }
            }
            if parts.is_empty() {
                out.push_str("           {}}%\n");
            }
        }
        out.push_str("      }\n");
    }
    for (name, items) in &entry.lists {
        out.push_str("      \\list{");
        out.push_str(name);
        out.push_str("}{");
        out.push_str(&items.len().to_string());
        out.push_str("}{%\n");
        for item in items {
            out.push_str("        {");
            out.push_str(item);
            out.push_str("}%\n");
        }
        out.push_str("      }\n");
    }
    if let Some(generic_list) = entry
        .labelname_source
        .as_deref()
        .and_then(|name| entry.names.get(name))
        .or_else(|| entry.names.values().next())
    {
        for field in ["namehash", "fullhash", "fullhashraw", "bibnamehash"] {
            out.push_str("      \\strng{");
            out.push_str(field);
            out.push_str("}{");
            out.push_str(&generic_list.hash);
            out.push_str("}\n");
        }
    }
    for (name, list) in &entry.names {
        for suffix in ["bibnamehash", "namehash", "fullhash", "fullhashraw"] {
            out.push_str("      \\strng{");
            out.push_str(name);
            out.push_str(suffix);
            out.push_str("}{");
            out.push_str(&list.hash);
            out.push_str("}\n");
        }
    }
    if !entry.sortinit.is_empty() {
        out.push_str("      \\field{sortinit}{");
        out.push_str(&entry.sortinit);
        out.push_str("}\n");
        out.push_str("      \\field{sortinithash}{");
        out.push_str(&names::hash_hex(entry.sortinit.as_bytes()));
        out.push_str("}\n");
    }
    if let Some(source) = &entry.labelname_source {
        out.push_str("      \\field{labelnamesource}{");
        out.push_str(source);
        out.push_str("}\n");
    }
    if let Some(source) = &entry.labeltitle_source {
        out.push_str("      \\field{labeltitlesource}{");
        out.push_str(source);
        out.push_str("}\n");
    }
    let mut emitted_pages = false;
    for (name, value) in &entry.fields {
        if name == "keywords" || value.is_empty() {
            continue;
        }
        if name.ends_with("dateera") {
            out.push_str("      \\field{");
            out.push_str(name);
            out.push_str("}{");
            out.push_str(value);
            out.push_str("}\n");
            continue;
        }
        let Some(spec) = control.fields.get(name) else {
            continue;
        };
        if spec.skip_output {
            continue;
        }
        match spec.datatype.as_str() {
            "verbatim" | "uri" => {
                if name == "url" {
                    render_verb(out, "urlraw", value);
                }
                render_verb(out, name, value);
            }
            "range" if name == "pages" => {
                if let Some(text) = &entry.page_text {
                    out.push_str("      \\field{pages}{");
                    out.push_str(text);
                    out.push_str("}\n");
                    emitted_pages = true;
                }
            }
            _ => {
                out.push_str("      \\field{");
                out.push_str(name);
                out.push_str("}{");
                out.push_str(value);
                out.push_str("}\n");
            }
        }
    }
    if emitted_pages && let Some(range) = entry.page_range {
        out.push_str("      \\range{pages}{");
        out.push_str(&range.to_string());
        out.push_str("}\n");
    }
    if entry.nocite {
        out.push_str("      \\true{nocite}\n");
    }
    if let Some(keywords) = entry.fields.get("keywords") {
        out.push_str("      \\keyw{");
        out.push_str(&split_keywords(keywords).join(","));
        out.push_str("}\n");
    }
    out.push_str("    \\endentry\n");
}

fn render_verb(out: &mut String, name: &str, value: &str) {
    out.push_str("      \\verb{");
    out.push_str(name);
    out.push_str("}\n");
    out.push_str("      \\verb ");
    out.push_str(value);
    out.push('\n');
    out.push_str("      \\endverb\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn bcf(sorting_template: &str, section: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="driver">
      <bcf:map><bcf:map_step map_field_set="day" map_null="1"/></bcf:map>
      <bcf:map>
        <bcf:map_step map_type_source="conference" map_type_target="inproceedings"/>
        <bcf:map_step map_type_source="www" map_type_target="online"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_type_source="phdthesis" map_type_target="thesis" map_final="1"/>
        <bcf:map_step map_field_set="type" map_field_value="phdthesis"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="address" map_field_target="location"/>
        <bcf:map_step map_field_source="journal" map_field_target="journaltitle"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>article</bcf:entrytype>
      <bcf:entrytype>book</bcf:entrytype>
      <bcf:entrytype>inproceedings</bcf:entrytype>
      <bcf:entrytype>misc</bcf:entrytype>
      <bcf:entrytype>online</bcf:entrytype>
      <bcf:entrytype>thesis</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="list" datatype="name">editor</bcf:field>
      <bcf:field fieldtype="list" datatype="name">translator</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">publisher</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">location</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">institution</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">booktitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journal</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">address</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">type</bcf:field>
      <bcf:field fieldtype="field" datatype="integer">volume</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">number</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">month</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">day</bcf:field>
      <bcf:field fieldtype="field" datatype="date">date</bcf:field>
      <bcf:field fieldtype="field" datatype="date">urldate</bcf:field>
      <bcf:field fieldtype="field" datatype="range">pages</bcf:field>
      <bcf:field fieldtype="field" datatype="verbatim">doi</bcf:field>
      <bcf:field fieldtype="field" datatype="uri">url</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
{section}
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1"><bcf:sortitem order="1">presort</bcf:sortitem></bcf:sort>
    <bcf:sort order="2">
      <bcf:sortitem order="1">sortname</bcf:sortitem>
      <bcf:sortitem order="2">author</bcf:sortitem>
      <bcf:sortitem order="3">editor</bcf:sortitem>
      <bcf:sortitem order="4">translator</bcf:sortitem>
      <bcf:sortitem order="5">sorttitle</bcf:sortitem>
      <bcf:sortitem order="6">title</bcf:sortitem>
    </bcf:sort>
    <bcf:sort order="3">
      <bcf:sortitem order="1">sorttitle</bcf:sortitem>
      <bcf:sortitem order="2">title</bcf:sortitem>
    </bcf:sort>
    <bcf:sort order="4">
      <bcf:sortitem order="1">sortyear</bcf:sortitem>
      <bcf:sortitem order="2">year</bcf:sortitem>
    </bcf:sort>
    <bcf:sort order="5">
      <bcf:sortitem order="1">volume</bcf:sortitem>
      <bcf:sortitem order="2" literal="1">0</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:sortingtemplate name="none">
    <bcf:sort order="1"><bcf:sortitem order="1">citeorder</bcf:sortitem></bcf:sort>
    <bcf:sort order="2"><bcf:sortitem order="1">intciteorder</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="{sorting_template}/global//global/global/global"
    type="entry" sortingtemplatename="{sorting_template}"></bcf:datalist>
</bcf:controlfile>"#
        )
    }

    fn cite(order: u32, intorder: u32, key: &str) -> String {
        format!("<bcf:citekey order=\"{order}\" intorder=\"{intorder}\">{key}</bcf:citekey>")
    }

    fn run(bcf: &str, bibs: &[(&str, &str)]) -> PreparedJob {
        let map: HashMap<Vec<u8>, (&str, &str)> = bibs
            .iter()
            .map(|&(name, content)| (name.as_bytes().to_vec(), (name, content)))
            .collect();
        let main =
            InputFile::new("job/main.bcf", bcf.as_bytes().to_vec()).with_name(b"main.bcf".to_vec());
        prepare_job(main, |reference, limit| {
            let Some(&(name, content)) = map.get(&reference.name) else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} was not found", String::from_utf8_lossy(&reference.name)),
                ));
            };
            let bytes = content.as_bytes();
            if bytes.len() > limit {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "too large"));
            }
            Ok(InputFile::new(format!("job/{name}"), bytes.to_vec())
                .with_name(reference.name.clone()))
        })
    }

    fn text(job: &PreparedJob) -> String {
        String::from_utf8(job.bbl.clone().expect("bbl")).unwrap()
    }

    fn with_nodes(control: &str, nodes: &str) -> String {
        control.replacen(
            "</bcf:controlfile>",
            &format!("{nodes}\n</bcf:controlfile>"),
            1,
        )
    }

    fn with_global_sorting(control: &str, sorting: &str) -> String {
        control.replacen(
            "bltxversion=\"3.21\">",
            &format!(
                "bltxversion=\"3.21\">\n  <bcf:options component=\"biblatex\" type=\"global\">\n    <bcf:option type=\"singlevalued\"><bcf:key>sortingtemplatename</bcf:key><bcf:value>{sorting}</bcf:value></bcf:option>\n  </bcf:options>"
            ),
            1,
        )
    }

    fn with_user_maps(control: &str, maps: &str) -> String {
        control.replacen(
            "    <bcf:maps datatype=\"bibtex\" level=\"driver\">",
            &format!("{maps}\n    <bcf:maps datatype=\"bibtex\" level=\"driver\">"),
            1,
        )
    }

    fn with_filter_datamodel(control: &str) -> String {
        control
            .replacen(
                "<bcf:entrytype>thesis</bcf:entrytype>",
                "<bcf:entrytype>thesis</bcf:entrytype>\n      <bcf:entrytype>report</bcf:entrytype>",
                1,
            )
            .replacen(
                "<bcf:field fieldtype=\"field\" datatype=\"literal\">type</bcf:field>",
                "<bcf:field fieldtype=\"field\" datatype=\"literal\">type</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">shorthand</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">entrysubtype</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"keyword\">keywords</bcf:field>",
                1,
            )
    }

    fn with_action_datamodel(control: &str) -> String {
        control.replacen(
            "<bcf:field fieldtype=\"field\" datatype=\"literal\">type</bcf:field>",
            "<bcf:field fieldtype=\"field\" datatype=\"literal\">type</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">shorthand</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">addendum</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">abstract</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">annotation</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">titleaddon</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">usera</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">userb</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">userc</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">userd</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"literal\">usere</bcf:field>\n      <bcf:field fieldtype=\"field\" datatype=\"keyword\">keywords</bcf:field>",
            1,
        )
    }

    fn datalist_block<'a>(bbl: &'a str, name: &str) -> Option<&'a str> {
        let start = bbl
            .find(&format!("\\datalist[list]{{{name}}}"))
            .or_else(|| bbl.find(&format!("\\datalist[entry]{{{name}}}")))?;
        let rest = &bbl[start..];
        let end = rest.find("\\enddatalist")?;
        Some(&rest[..end])
    }

    fn entry_keys(block: &str) -> Vec<String> {
        let mut keys = Vec::new();
        let mut rest = block;
        while let Some(start) = rest.find("\\entry{") {
            let after = &rest[start + "\\entry{".len()..];
            let Some(end) = after.find('}') else {
                break;
            };
            keys.push(after[..end].to_owned());
            rest = &after[end + 1..];
        }
        keys.sort();
        keys
    }

    fn section_bbl(bbl: &str, section: usize) -> &str {
        let marker = format!("\\refsection{{{section}}}\n");
        let start = bbl.find(&marker).expect("section exists");
        let rest = &bbl[start..];
        let end = rest.find("\\endrefsection").expect("section ends");
        &rest[..end]
    }

    #[test]
    fn minimal_book_bbl_and_log() {
        let control = bcf("nty", &cite(1, 1, "knuth84"));
        let bib = r#"@book{knuth84,
          author = {Donald E. Knuth},
          title = {The TeXbook},
          publisher = {Addison-Wesley},
          year = {1984}
        }"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty());
        let bbl = text(&job);
        assert!(
            bbl.starts_with(
                "% $ biblatex auxiliary file $\n% $ biblatex bbl format version 3.3 $\n"
            )
        );
        assert!(
            bbl.contains("\\refsection{0}\n  \\datalist[entry]{nty/global//global/global/global}")
        );
        assert!(bbl.contains("\\entry{knuth84}{book}{}{}"));
        assert!(bbl.contains("\\name{author}{1}{}{%"));
        assert!(bbl.contains("family={Knuth}"));
        assert!(bbl.contains("given={Donald\\bibnamedelima E.}"));
        assert!(bbl.contains("giveni={D\\bibinitperiod\\bibinitdelim E\\bibinitperiod}"));
        assert!(bbl.contains("\\list{publisher}{1}{%\n        {Addison-Wesley}%"));
        assert!(bbl.contains("\\field{title}{The TeXbook}"));
        assert!(bbl.contains("\\field{year}{1984}"));
        assert!(bbl.ends_with("\\endrefsection\n\\endinput\n"));
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains("Reading 'main.bcf'"));
        assert!(log.contains("Writing 'main.bbl' with encoding 'UTF-8'"));
        assert!(log.contains("Found BibTeX data source 'refs.bib'"));
    }

    #[test]
    fn nty_sorting_and_nocite_wildcard() {
        let control = bcf(
            "nty",
            &format!(
                "{}\n{}",
                cite(1, 1, "b"),
                "<bcf:citekey order=\"1\" intorder=\"2\" nocite=\"1\">*</bcf:citekey>"
            ),
        );
        let bib = r#"
@book{b, title={Beta}, author={Baker, Ann}, year={2001}}
@book{a, title={Alpha}, author={Adams, Bob}, year={2000}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        let bbl = text(&job);
        let a = bbl.find("\\entry{a}{book}").unwrap();
        let b = bbl.find("\\entry{b}{book}").unwrap();
        assert!(a < b, "nty order should sort Adams before Baker: {bbl}");
        assert_eq!(bbl.matches("\\true{nocite}").count(), 1);
        let b_entry = &bbl[b..];
        assert!(!b_entry.contains("\\true{nocite}"));
    }

    #[test]
    fn sorting_none_uses_citation_order() {
        let control = bcf("none", &format!("{}\n{}", cite(1, 1, "z"), cite(1, 2, "a")));
        let bib = r#"
@book{a, title={Alpha}, author={Zulu, Zoe}, year={2000}}
@book{z, title={Zeta}, author={Alpha, Ann}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        let bbl = text(&job);
        assert!(bbl.find("\\entry{z}{book}").unwrap() < bbl.find("\\entry{a}{book}").unwrap());
    }

    #[test]
    fn sourcemap_names_dates_ranges_verbatim_and_aliases() {
        let control = bcf(
            "none",
            &format!(
                "{}\n{}\n{}\n{}",
                cite(1, 1, "article1"),
                cite(1, 2, "dated"),
                cite(1, 3, "thesis1"),
                cite(1, 4, "others1")
            ),
        );
        let bib = r#"
@article{article1,
  author = {M{\"u}ller, Hans and de la Cruz, Juan and others},
  title = {A Study},
  journal = {Annals},
  address = {Berlin},
  volume = {12},
  number = {3},
  pages = {45--67},
  year = {2020},
  doi = {10.1000/example},
  url = {https://example.com/a}
}
@book{dated,
  author = {Zed, Zoe},
  title = {Dated Book},
  date = {2020-05-01},
  publisher = {Press}
}
@phdthesis{thesis1,
  author = {Miller, Frank},
  title = {Doctoral Research},
  institution = {Test University},
  year = {2021}
}
@misc{others1,
  author = {{Bureau of Standards}},
  title = {Report},
  month = jan,
  year = {2010},
  note = {A note}
}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        assert!(bbl.contains("\\entry{article1}{article}{}{}"));
        assert!(bbl.contains("family={M{\\\"u}ller}"));
        assert!(bbl.contains("family={Cruz}"));
        assert!(bbl.contains("prefix={de\\bibnamedelima la}"));
        assert!(bbl.contains("prefixi={d\\bibinitperiod\\bibinitdelim l\\bibinitperiod}"));
        assert!(bbl.contains("\\true{moreauthor}"));
        assert!(bbl.contains("\\true{morelabelname}"));
        assert!(bbl.contains("\\field{journaltitle}{Annals}"));
        assert!(bbl.contains("\\list{location}{1}{%\n        {Berlin}%"));
        assert!(bbl.contains("\\field{pages}{45\\bibrangedash 67}"));
        assert!(bbl.contains("\\range{pages}{23}"));
        assert!(bbl.contains("\\verb{doi}\n      \\verb 10.1000/example\n      \\endverb"));
        assert!(
            bbl.contains("\\verb{urlraw}\n      \\verb https://example.com/a\n      \\endverb")
        );
        assert!(bbl.contains("\\field{day}{1}"));
        assert!(bbl.contains("\\field{month}{5}"));
        assert!(bbl.contains("\\field{year}{2020}"));
        assert!(bbl.contains("\\field{dateera}{ce}"));
        assert!(bbl.contains("\\entry{thesis1}{thesis}{}{}"));
        assert!(bbl.contains("\\field{type}{phdthesis}"));
        assert!(bbl.contains("family={{Bureau of Standards}}"));
        assert!(bbl.contains("\\field{month}{1}"));
    }

    #[test]
    fn missing_citekey_is_warning_with_missing_node() {
        let control = bcf(
            "nty",
            &format!("{}\n{}", cite(1, 1, "present"), cite(1, 2, "absent")),
        );
        let bib = "@book{present, title={Present}, author={Author, A.}, year={2000}}";
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert_eq!(job.diagnostics.len(), 1);
        assert_eq!(job.diagnostics[0].severity, Severity::Warning);
        assert!(job.diagnostics[0].message.contains("absent"));
        let bbl = text(&job);
        assert!(bbl.contains("\\enddatalist\n  \\missing{absent}\n\\endrefsection"));
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains("WARN - I didn't find a database entry for 'absent'"));
        assert!(log.contains("WARNINGS: 1"));
    }

    #[test]
    fn missing_database_malformed_xml_and_bad_version_fail() {
        let control = bcf("nty", &cite(1, 1, "a"));
        let job = run(&control, &[]);
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(job.bbl.is_none());
        assert!(
            job.diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
        );

        let main = InputFile::new("main.bcf", b"<bcf:controlfile>".to_vec());
        let job = prepare_job(main, |_, _| unreachable!());
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(job.bbl.is_none());
        assert!(job.log.windows(b"ERROR".len()).any(|w| w == b"ERROR"));

        let bad =
            bcf("nty", &cite(1, 1, "a")).replace("bltxversion=\"3.21\"", "bltxversion=\"9.99\"");
        let job = run(&bad, &[("refs.bib", "@book{a,title={A}}")]);
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(
            job.diagnostics
                .iter()
                .any(|d| d.message.contains("unsupported biblatex"))
        );
    }

    #[test]
    fn multiple_refsections_emit_entries_and_missing_per_section() {
        let control = with_nodes(
            &bcf("none", &format!("{}\n{}", cite(1, 1, "b"), cite(1, 2, "a"))),
            r#"
  <bcf:bibdata section="1">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="1">
    <bcf:citekey order="1" intorder="1">a</bcf:citekey>
    <bcf:citekey order="1" intorder="2">absent</bcf:citekey>
    <bcf:citekey order="1" intorder="3">b</bcf:citekey>
  </bcf:section>
  <bcf:section number="0">
    <bcf:citekey order="2" intorder="1">a</bcf:citekey>
  </bcf:section>
  <bcf:datalist section="1" name="none/global//global/global/global"
    type="entry" sortingtemplatename="none"></bcf:datalist>
"#,
        );
        let bib = r#"
@book{a, title={Alpha}, author={Adams, Bob}, year={2000}}
@book{b, title={Beta}, author={Baker, Ann}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert_eq!(job.diagnostics.len(), 1);
        assert_eq!(job.diagnostics[0].severity, Severity::Warning);
        assert!(job.diagnostics[0].message.contains("absent"));
        assert!(job.diagnostics[0].message.contains("(section 1)"));
        let bbl = text(&job);
        assert!(bbl.find("\\refsection{0}\n").unwrap() < bbl.find("\\refsection{1}\n").unwrap());
        let section0 = section_bbl(&bbl, 0);
        let section1 = section_bbl(&bbl, 1);
        assert!(
            section0.find("\\entry{b}{book}").unwrap() < section0.find("\\entry{a}{book}").unwrap()
        );
        assert!(!section0.contains("\\missing{"));
        assert!(
            section1.find("\\entry{a}{book}").unwrap() < section1.find("\\entry{b}{book}").unwrap()
        );
        assert!(section1.contains("\\enddatalist\n  \\missing{absent}\n"));
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains("Found 3 citekeys in bib section 0"));
        assert!(log.contains("Found 3 citekeys in bib section 1"));
        assert!(log.contains("Processing section 0"));
        assert!(log.contains("Processing section 1"));
        assert!(log.contains("WARN - I didn't find a database entry for 'absent' (section 1)"));
    }

    #[test]
    fn multiple_datalists_and_default_global_list_follow_biber_order() {
        let control = with_nodes(
            &with_global_sorting(
                &bcf(
                    "none",
                    &format!("{}\n{}", cite(1, 1, "first"), cite(1, 2, "second")),
                ),
                "nty",
            ),
            r#"
  <bcf:bibdata section="1">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="1">
    <bcf:citekey order="1" intorder="1">second</bcf:citekey>
  </bcf:section>
"#,
        );
        let bib = r#"
@book{first, title={Zulu}, author={Zulu, Zoe}, year={2000}}
@book{second, title={Alpha}, author={Alpha, Ann}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let section0 = section_bbl(&bbl, 0);
        let none_list = section0
            .find("\\datalist[entry]{none/global//global/global/global}")
            .expect("none list");
        let nty_list = section0
            .find("\\datalist[entry]{nty/global//global/global/global}")
            .expect("generated global nty list");
        assert!(none_list < nty_list, "{section0}");
        let none_body = &section0[none_list..nty_list];
        assert!(
            none_body.find("\\entry{first}{book}").unwrap()
                < none_body.find("\\entry{second}{book}").unwrap()
        );
        let nty_body = &section0[nty_list..];
        assert!(
            nty_body.find("\\entry{second}{book}").unwrap()
                < nty_body.find("\\entry{first}{book}").unwrap()
        );
        let section1 = section_bbl(&bbl, 1);
        assert!(section1.contains("\\datalist[entry]{nty/global//global/global/global}"));
        assert!(!section1.contains("\\datalist[entry]{none/global//global/global/global}"));
        assert!(section1.contains("\\entry{second}{book}"));
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains(
            "Sorting list 'none/global//global/global/global' of type 'entry' with template 'none'"
        ));
        assert!(log.contains(
            "Sorting list 'nty/global//global/global/global' of type 'entry' with template 'nty'"
        ));
    }

    #[test]
    fn wildcard_with_explicit_citations_keeps_citation_order_per_section() {
        let control = with_nodes(
            &bcf(
                "none",
                &format!(
                    "{}\n{}\n{}",
                    cite(1, 1, "lamport"),
                    cite(2, 1, "knuth"),
                    "<bcf:citekey order=\"3\" intorder=\"1\" nocite=\"1\">*</bcf:citekey>"
                ),
            ),
            r#"
  <bcf:bibdata section="1">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="1">
    <bcf:citekey order="1" intorder="1" nocite="1">*</bcf:citekey>
  </bcf:section>
"#,
        );
        let bib = r#"
@book{knuth, title={The TeXbook}, author={Knuth, Donald}, year={1984}}
@book{smith, title={A Study}, author={Smith, Alice}, year={2020}}
@book{lamport, title={LaTeX}, author={Lamport, Leslie}, year={1994}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        let bbl = text(&job);
        let section0 = section_bbl(&bbl, 0);
        let lamport = section0.find("\\entry{lamport}{book}").unwrap();
        let knuth = section0.find("\\entry{knuth}{book}").unwrap();
        let smith = section0.find("\\entry{smith}{book}").unwrap();
        assert!(lamport < knuth && knuth < smith, "{section0}");
        assert_eq!(section0.matches("\\true{nocite}").count(), 1);
        assert!(!section0[lamport..knuth].contains("\\true{nocite}"));
        assert!(section0[smith..].contains("\\true{nocite}"));
        let section1 = section_bbl(&bbl, 1);
        assert!(section1.contains("\\datalist[entry]{none/global//global/global/global}"));
        let knuth = section1.find("\\entry{knuth}{book}").unwrap();
        let smith = section1.find("\\entry{smith}{book}").unwrap();
        let lamport = section1.find("\\entry{lamport}{book}").unwrap();
        assert!(knuth < smith && smith < lamport, "{section1}");
        assert_eq!(section1.matches("\\true{nocite}").count(), 3);
    }

    #[test]
    fn glob_sources_are_rejected() {
        let glob = bcf("nty", &cite(1, 1, "a")).replace("glob=\"false\"", "glob=\"true\"");
        let job = run(&glob, &[("refs.bib", "@book{a,title={A}}")]);
        assert_eq!(job.status, JobStatus::BibliographyError);
        assert!(job.diagnostics.iter().any(|d| d.message.contains("glob")));
    }

    #[test]
    fn datalist_filters_apply_all_kinds_keywords_and_or_groups() {
        let cites = [
            cite(1, 1, "book1"),
            cite(1, 2, "article1"),
            cite(1, 3, "report1"),
            cite(1, 4, "misc1"),
        ]
        .join("\n");
        let extra = r#"
  <bcf:datalist section="0" name="by-field" type="list" sortingtemplatename="nty">
    <bcf:filter type="field">shorthand</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="without-field" type="list" sortingtemplatename="nty">
    <bcf:filter type="notfield">shorthand</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="by-type" type="list" sortingtemplatename="nty">
    <bcf:filter type="type">article</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="without-type" type="list" sortingtemplatename="nty">
    <bcf:filter type="nottype">misc</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="by-subtype" type="list" sortingtemplatename="nty">
    <bcf:filter type="subtype">research</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="without-subtype" type="list" sortingtemplatename="nty">
    <bcf:filter type="notsubtype">research</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="by-keyword" type="list" sortingtemplatename="nty">
    <bcf:filter type="keyword">foo</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="without-keyword" type="list" sortingtemplatename="nty">
    <bcf:filter type="notkeyword">foo</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="either" type="list" sortingtemplatename="nty">
    <bcf:filteror>
      <bcf:filter type="keyword">bar</bcf:filter>
      <bcf:filter type="field">shorthand</bcf:filter>
    </bcf:filteror>
  </bcf:datalist>
  <bcf:datalist section="0" name="both" type="list" sortingtemplatename="nty">
    <bcf:filter type="type">book</bcf:filter>
    <bcf:filter type="keyword">bar</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="empty-list" type="list" sortingtemplatename="nty">
    <bcf:filter type="field">doi</bcf:filter>
  </bcf:datalist>
"#;
        let control = with_filter_datamodel(&with_nodes(&bcf("nty", &cites), extra));
        let bib = r#"
@book{book1,
  title={Book One},
  author={Alpha, Ann},
  shorthand={B1},
  year={2000},
  keywords={foo, bar}
}
@article{article1,
  title={Article One},
  author={Beta, Bob},
  journaltitle={Journal},
  year={2001},
  keywords={foo}
}
@report{report1,
  title={Report One},
  author={Gamma, Gus},
  institution={Institute},
  year={2002},
  entrysubtype={research},
  keywords={bar}
}
@misc{misc1,
  title={Misc One},
  author={Delta, Dina},
  year={2003},
  keywords={baz}
}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let keys = |name: &str| {
            entry_keys(datalist_block(&bbl, name).unwrap_or_else(|| panic!("missing {name}")))
        };
        assert_eq!(keys("by-field"), ["book1"]);
        assert_eq!(keys("without-field"), ["article1", "misc1", "report1"]);
        assert_eq!(keys("by-type"), ["article1"]);
        assert_eq!(keys("without-type"), ["article1", "book1", "report1"]);
        assert_eq!(keys("by-subtype"), ["report1"]);
        assert_eq!(keys("without-subtype"), ["article1", "book1", "misc1"]);
        assert_eq!(keys("by-keyword"), ["article1", "book1"]);
        assert_eq!(keys("without-keyword"), ["misc1", "report1"]);
        assert_eq!(keys("either"), ["book1", "report1"]);
        assert_eq!(keys("both"), ["book1"]);
        assert!(datalist_block(&bbl, "empty-list").is_none());
        let global = datalist_block(&bbl, "nty/global//global/global/global").unwrap();
        assert!(
            global.contains("    \\entry{book1}{book}{}{}\n"),
            "{global}"
        );
        assert!(bbl.contains("\\keyw{foo,bar}"), "{bbl}");
        assert!(bbl.contains("\\keyw{foo}"), "{bbl}");
        assert!(bbl.contains("\\keyw{bar}"), "{bbl}");
        assert!(bbl.contains("\\keyw{baz}"), "{bbl}");
        assert!(!bbl.contains("\\field{keywords}"), "{bbl}");
        let log = String::from_utf8(job.log).unwrap();
        assert!(log.contains("Sorting list 'empty-list' of type 'list' with template 'nty'"));
    }

    #[test]
    fn source_map_match_replace_conditions_and_captures() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_match="Journal of Tests" map_replace="J. Test."/>
        <bcf:map_step map_field_source="journal" map_matchi="j\. test\." map_replace="JOURNAL"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="foo" map_replace="bar"/>
        <bcf:map_step map_field_source="title" map_match="^(.+), (.+)$" map_replace="$2 / $1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="author" map_match="\A([^,]+)\s*," map_final="1"/>
        <bcf:map_step map_field_set="keywords" map_field_value="$1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="type" map_notmatch="Alpha" map_final="1"/>
        <bcf:map_step map_field_set="shorthand" map_field_value="not-alpha"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="publisher" map_matchesi="press,other" map_replace="P1,P2"/>
      </bcf:map>
    </bcf:maps>"#;
        let control = with_user_maps(
            &with_filter_datamodel(&bcf(
                "none",
                &format!("{}\n{}", cite(1, 1, "a"), cite(1, 2, "b")),
            )),
            maps,
        );
        let bib = r#"
@article{a,
  author = {Author, Alice},
  title = {Alpha, Title},
  journal = {Journal of Tests},
  note = {foo foo},
  publisher = {Press},
  type = {Alpha},
  year = {2000}
}
@book{b,
  author = {Brown, Bob},
  title = {Beta},
  note = {keep foo},
  publisher = {Other},
  type = {Beta},
  year = {2001}
}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let a = section_bbl(&bbl, 0);
        let a_entry = a.find("\\entry{a}{article}").unwrap();
        let b_entry = a.find("\\entry{b}{book}").unwrap();
        let first = &a[a_entry..b_entry];
        assert!(first.contains("\\field{journaltitle}{JOURNAL}"), "{first}");
        assert!(first.contains("\\field{note}{bar bar}"), "{first}");
        assert!(first.contains("\\field{title}{Title / Alpha}"), "{first}");
        assert!(
            first.contains("\\list{publisher}{1}{%\n        {P1}%"),
            "{first}"
        );
        assert!(first.contains("\\keyw{Author}"), "{first}");
        assert!(!first.contains("\\field{shorthand}"), "{first}");
        let second = &a[b_entry..];
        assert!(second.contains("\\field{note}{keep bar}"), "{second}");
        assert!(
            second.contains("\\list{publisher}{1}{%\n        {P2}%"),
            "{second}"
        );
        assert!(second.contains("\\field{shorthand}{not-alpha}"), "{second}");
        assert!(second.contains("\\keyw{Brown}"), "{second}");
    }

    #[test]
    fn unsupported_source_map_expression_is_reported_and_skipped() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="(?=Alpha)" map_replace="X"/>
        <bcf:map_step map_field_set="note" map_field_value="changed"/>
      </bcf:map>
    </bcf:maps>"#;
        let control = with_user_maps(&bcf("nty", &cite(1, 1, "a")), maps);
        let bib = r#"@book{a, title={Alpha}, author={Author, Ann}, year={2000}}"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(
            job.diagnostics.iter().any(|diagnostic| {
                diagnostic.severity == Severity::Warning
                    && diagnostic
                        .message
                        .contains("unsupported BCF source map expression")
            }),
            "{:?}",
            job.diagnostics
        );
        let bbl = text(&job);
        assert!(bbl.contains("\\field{title}{Alpha}"), "{bbl}");
        assert!(!bbl.contains("\\field{note}{changed}"), "{bbl}");
    }

    #[test]
    fn source_map_actions_conditions_and_foreach() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_notfield="note" map_final="1"/>
        <bcf:map_step map_field_set="usera" map_field_value="No note"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="title"/>
        <bcf:map_step map_field_set="note" map_origfieldval="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_field_target="journaltitle" map_final="1"/>
        <bcf:map_step map_field_set="type" map_origfield="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_type_source="phdthesis" map_type_target="thesis" map_final="1"/>
        <bcf:map_step map_field_set="addendum" map_origentrytype="1"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_set="note" map_field_value="[start]" map_append="1"/>
        <bcf:map_step map_field_source="title"/>
        <bcf:map_step map_field_set="note" map_origfieldval="1" map_append="1"/>
        <bcf:map_step map_field_set="note" map_field_value="[end]" map_appendstrict="1"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_set="abstract" map_field_value="Strict" map_appendstrict="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:per_type>article</bcf:per_type>
        <bcf:map_step map_field_set="keywords" map_field_value="article-mapped"/>
      </bcf:map>
      <bcf:map>
        <bcf:per_nottype>article</bcf:per_nottype>
        <bcf:map_step map_field_set="shorthand" map_field_value="notarticle"/>
      </bcf:map>
      <bcf:map map_overwrite="1" map_foreach="title,note">
        <bcf:map_step map_field_source="$MAPLOOP" map_match="Alpha" map_replace="OMEGA"/>
      </bcf:map>
      <bcf:map map_overwrite="1" map_foreach="Alpha,Beta">
        <bcf:map_step map_field_source="title" map_match="$MAPLOOP" map_replace="Loop"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_source="title" map_match="Book" map_replace="Volume"/>
        <bcf:map_step map_field_set="titleaddon" map_origfieldval="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_cited="1" map_final="1"/>
        <bcf:map_step map_field_set="annotation" map_field_value="Cited"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_nocited="1" map_final="1"/>
        <bcf:map_step map_field_set="annotation" map_field_value="Nocited"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_citedornocited="1" map_final="1"/>
        <bcf:map_step map_field_set="userc" map_field_value="Specific"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_allnocited="1" map_final="1"/>
        <bcf:map_step map_field_set="userd" map_field_value="AllNocited"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_starnocited="1" map_final="1"/>
        <bcf:map_step map_field_set="userb" map_field_value="StarNocited"/>
      </bcf:map>
    </bcf:maps>
    <bcf:maps datatype="bibtex" level="user" map_overwrite="1">
      <bcf:map>
        <bcf:map_step map_field_set="usere" map_field_value="One" map_append="1"/>
        <bcf:map_step map_field_set="usere" map_field_value="Two" map_append="1"/>
      </bcf:map>
      <bcf:map map_overwrite="0">
        <bcf:map_step map_field_set="title" map_field_value="Blocked"/>
      </bcf:map>
    </bcf:maps>"#;
        let section = format!(
            "{}\n<bcf:citekey order=\"2\" intorder=\"2\" nocite=\"1\">b</bcf:citekey>\n<bcf:citekey order=\"3\" intorder=\"3\" nocite=\"1\">*</bcf:citekey>",
            cite(1, 1, "a")
        );
        let control = with_user_maps(&with_action_datamodel(&bcf("none", &section)), maps);
        let bib = r#"
@article{a, author={Author, Alice}, title={Alpha Study}, journal={Journal of Tests}, note={Original}, year={2000}}
@phdthesis{b, author={Brown, Bob}, title={Beta Book}, note={Existing}, year={2001}}
@book{c, author={Clark, Carol}, title={Gamma}, year={2002}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let a_start = bbl.find("\\entry{a}{article}").unwrap();
        let b_start = bbl.find("\\entry{b}{thesis}").unwrap();
        let c_start = bbl.find("\\entry{c}{book}").unwrap();
        let a = &bbl[a_start..b_start];
        let b = &bbl[b_start..c_start];
        let c = &bbl[c_start..];
        assert!(a.contains("\\field{journaltitle}{Journal of Tests}"), "{a}");
        assert!(a.contains("\\field{type}{journal}"), "{a}");
        assert!(
            a.contains("\\field{note}{Original[start]OMEGA Study[end]}"),
            "{a}"
        );
        assert!(a.contains("\\field{title}{OMEGA Study}"), "{a}");
        assert!(a.contains("\\field{titleaddon}{OMEGA Study}"), "{a}");
        assert!(a.contains("\\keyw{article-mapped}"), "{a}");
        assert!(a.contains("\\field{annotation}{Cited}"), "{a}");
        assert!(a.contains("\\field{userc}{Specific}"), "{a}");
        assert!(a.contains("\\field{userd}{AllNocited}"), "{a}");
        assert!(a.contains("\\field{usere}{OneTwo}"), "{a}");
        assert!(!a.contains("\\field{usera}"), "{a}");
        assert!(!a.contains("\\field{shorthand}"), "{a}");
        assert!(!a.contains("\\field{abstract}"), "{a}");
        assert!(b.contains("\\field{addendum}{phdthesis}"), "{b}");
        assert!(
            b.contains("\\field{note}{Existing[start]Beta Book[end]}"),
            "{b}"
        );
        assert!(b.contains("\\field{title}{Loop Volume}"), "{b}");
        assert!(b.contains("\\field{titleaddon}{Loop Book}"), "{b}");
        assert!(b.contains("\\field{shorthand}{notarticle}"), "{b}");
        assert!(b.contains("\\field{annotation}{Nocited}"), "{b}");
        assert!(b.contains("\\field{userc}{Specific}"), "{b}");
        assert!(b.contains("\\field{userd}{AllNocited}"), "{b}");
        assert!(b.contains("\\field{usere}{OneTwo}"), "{b}");
        assert!(!b.contains("\\field{usera}"), "{b}");
        assert!(!b.contains("\\field{userb}"), "{b}");
        assert!(c.contains("\\field{usera}{No note}"), "{c}");
        assert!(c.contains("\\field{note}{Gamma[start]Gamma[end]}"), "{c}");
        assert!(c.contains("\\field{title}{Gamma}"), "{c}");
        assert!(c.contains("\\field{titleaddon}{Gamma}"), "{c}");
        assert!(c.contains("\\field{shorthand}{notarticle}"), "{c}");
        assert!(c.contains("\\field{annotation}{Nocited}"), "{c}");
        assert!(!c.contains("\\field{userc}"), "{c}");
        assert!(c.contains("\\field{userd}{AllNocited}"), "{c}");
        assert!(c.contains("\\field{userb}{StarNocited}"), "{c}");
        assert!(c.contains("\\field{usere}{OneTwo}"), "{c}");
    }

    #[test]
    fn source_map_entry_null_datafieldset_and_per_datasource() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="drop" map_final="1"/>
        <bcf:map_step map_entry_null="1"/>
      </bcf:map>
      <bcf:map map_overwrite="1" map_foreach="titles">
        <bcf:map_step map_field_source="$MAPLOOP" map_match="Alpha" map_replace="SET"/>
      </bcf:map>
      <bcf:map>
        <bcf:per_datasource>extra.bib</bcf:per_datasource>
        <bcf:map_step map_field_set="shorthand" map_field_value="Extra"/>
      </bcf:map>
    </bcf:maps>"#;
        let section = format!(
            "{}\n{}\n{}",
            cite(1, 1, "a"),
            cite(1, 2, "b"),
            cite(1, 3, "c")
        );
        let base = with_action_datamodel(&bcf("none", &section)).replacen(
            "<bcf:datasource type=\"file\" datatype=\"bibtex\" glob=\"false\">refs.bib</bcf:datasource>",
            "<bcf:datasource type=\"file\" datatype=\"bibtex\" glob=\"false\">refs.bib</bcf:datasource>\n    <bcf:datasource type=\"file\" datatype=\"bibtex\" glob=\"false\">extra.bib</bcf:datasource>",
            1,
        );
        let control = with_nodes(
            &with_user_maps(&base, maps),
            r#"  <bcf:datafieldset name="titles">
    <bcf:member field="title"/>
    <bcf:member field="booktitle"/>
  </bcf:datafieldset>"#,
        );
        let refs = r#"
@book{a, author={Author, Alice}, title={Alpha One}, booktitle={Alpha Proceedings}, note={keep}, year={2000}}
@book{c, author={Clark, Carol}, title={Drop Me}, note={drop}, year={2002}}
"#;
        let extra = r#"
@book{b, author={Brown, Bob}, title={Alpha Two}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", refs), ("extra.bib", extra)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(
            job.diagnostics.iter().any(|diagnostic| {
                diagnostic.severity == Severity::Warning
                    && diagnostic.message.contains(
                        "Entry with key 'c' in section '0' is cited and found but not created",
                    )
            }),
            "{:?}",
            job.diagnostics
        );
        let bbl = text(&job);
        assert!(bbl.contains("\\field{title}{SET One}"), "{bbl}");
        assert!(bbl.contains("\\field{booktitle}{SET Proceedings}"), "{bbl}");
        assert!(bbl.contains("\\field{title}{SET Two}"), "{bbl}");
        assert!(bbl.contains("\\field{shorthand}{Extra}"), "{bbl}");
        assert!(!bbl.contains("\\entry{c}"), "{bbl}");
        assert!(!bbl.contains("\\missing{c}"), "{bbl}");
        let a = &bbl[bbl.find("\\entry{a}").unwrap()..bbl.find("\\entry{b}").unwrap()];
        assert!(!a.contains("\\field{shorthand}"), "{a}");
    }

    #[test]
    fn source_map_entrynew_entryclone_entrytarget_and_mapuniq() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="created" map_entry_newtype="misc" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="created" map_field_set="title" map_field_value="Created Entry"/>
        <bcf:map_step map_entrytarget="created" map_field_set="author" map_field_value="Zeta, Zoe"/>
        <bcf:map_step map_entrytarget="created" map_field_set="year" map_field_value="1999"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_source="title" map_match="^Alpha (.+)$" map_final="1"/>
        <bcf:map_step map_entry_clone="clone-$1" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="title" map_field_value="Cloned $1"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="note" map_field_value="Clone Note"/>
      </bcf:map>
      <bcf:map map_foreach="tags">
        <bcf:map_step map_field_source="tags" map_match="." map_final="1"/>
        <bcf:map_step map_entry_new="made-$MAPLOOP-$MAPUNIQ" map_entry_newtype="misc" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="made-$MAPLOOP-$MAPUNIQVAL" map_field_set="title" map_field_value="Made $MAPLOOP"/>
        <bcf:map_step map_entrytarget="made-$MAPLOOP-$MAPUNIQVAL" map_field_set="note" map_field_value="loop-$MAPLOOP"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="cited-new" map_entry_newtype="misc"/>
        <bcf:map_step map_entrytarget="cited-new" map_field_set="title" map_field_value="Cited New"/>
        <bcf:map_step map_entrytarget="cited-new" map_field_set="year" map_field_value="1998"/>
      </bcf:map>
    </bcf:maps>"#;
        let section = format!("{}\n{}", cite(1, 1, "alpha"), cite(2, 2, "cited-new"));
        let control = with_user_maps(&with_action_datamodel(&bcf("nty", &section)), maps);
        let bib = r#"
@article{alpha, author={Author, Alice}, title={Alpha Study}, journal={Journal of Tests}, year={2000}, tags={one,two}}
@book{beta, author={Brown, Bob}, title={Beta Book}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let block = |key: &str| {
            let marker = format!("\\entry{{{key}}}");
            let start = bbl
                .find(&marker)
                .unwrap_or_else(|| panic!("missing entry {key}: {bbl}"));
            let rest = &bbl[start..];
            let end = rest[marker.len()..]
                .find("\\entry{")
                .map(|offset| marker.len() + offset)
                .unwrap_or(rest.len());
            &rest[..end]
        };
        let created = block("created");
        assert!(
            created.starts_with("\\entry{created}{misc}{}{}"),
            "{created}"
        );
        assert!(
            created.contains("\\field{title}{Created Entry}"),
            "{created}"
        );
        assert!(created.contains("family={Zeta}"), "{created}");
        assert!(created.contains("\\field{year}{1999}"), "{created}");
        assert!(created.contains("\\true{nocite}"), "{created}");

        let clone = block("clone-Study");
        assert!(
            clone.starts_with("\\entry{clone-Study}{article}{}{}"),
            "{clone}"
        );
        assert!(clone.contains("\\field{title}{Cloned Study}"), "{clone}");
        assert!(clone.contains("\\field{note}{Clone Note}"), "{clone}");
        assert!(clone.contains("family={Author}"), "{clone}");
        assert!(clone.contains("\\field{year}{2000}"), "{clone}");
        assert!(clone.contains("\\true{nocite}"), "{clone}");

        let made_one = block("made-one-ltmap00000001");
        assert!(made_one.starts_with("\\entry{made-one-ltmap00000001}{misc}{}{}"));
        assert!(made_one.contains("\\field{title}{Made one}"), "{made_one}");
        assert!(made_one.contains("\\field{note}{loop-one}"), "{made_one}");
        assert!(made_one.contains("\\true{nocite}"), "{made_one}");
        let made_two = block("made-two-ltmap00000002");
        assert!(made_two.contains("\\field{title}{Made two}"), "{made_two}");
        assert!(made_two.contains("\\field{note}{loop-two}"), "{made_two}");

        let cited_new = block("cited-new");
        assert!(
            cited_new.starts_with("\\entry{cited-new}{misc}{}{}"),
            "{cited_new}"
        );
        assert!(
            cited_new.contains("\\field{title}{Cited New}"),
            "{cited_new}"
        );
        assert!(cited_new.contains("\\field{year}{1998}"), "{cited_new}");
        assert!(!cited_new.contains("\\true{nocite}"), "{cited_new}");
        assert!(!bbl.contains("\\missing{cited-new}"), "{bbl}");

        let second = run(&control, &[("refs.bib", bib)]);
        assert_eq!(second.status, JobStatus::Success);
        assert_eq!(text(&second), bbl);
    }

    #[test]
    fn source_map_mapuniq_is_literal_without_foreach_and_tracks_last_id() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_set="usera" map_field_value="$MAPUNIQ"/>
      </bcf:map>
      <bcf:map map_foreach="tags">
        <bcf:map_step map_field_source="tags" map_match="." map_final="1"/>
        <bcf:map_step map_field_set="userb" map_field_value="x$MAPUNIQ"/>
        <bcf:map_step map_field_set="userc" map_field_value="y$MAPUNIQ"/>
        <bcf:map_step map_field_set="userd" map_field_value="z$MAPUNIQVAL"/>
      </bcf:map>
    </bcf:maps>"#;
        let control = with_user_maps(&with_action_datamodel(&bcf("nty", &cite(1, 1, "a"))), maps);
        let bib = r#"@book{a, title={Alpha}, author={Author, Ann}, year={2000}, tags={one}}"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        assert!(bbl.contains("\\field{usera}{$MAPUNIQ}"), "{bbl}");
        assert!(bbl.contains("\\field{userb}{xltmap00000001}"), "{bbl}");
        assert!(bbl.contains("\\field{userc}{yltmap00000002}"), "{bbl}");
        assert!(bbl.contains("\\field{userd}{zltmap00000002}"), "{bbl}");
    }

    #[test]
    fn source_map_entry_creation_warnings_skip_only_the_step() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="badnew"/>
        <bcf:map_step map_entrytarget="missing" map_field_set="title" map_field_value="Nope"/>
        <bcf:map_step map_field_set="shorthand" map_field_value="Still"/>
      </bcf:map>
    </bcf:maps>"#;
        let control = with_user_maps(&with_action_datamodel(&bcf("nty", &cite(1, 1, "a"))), maps);
        let bib = r#"@book{a, title={Alpha}, author={Author, Ann}, year={2000}}"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert_eq!(job.diagnostics.len(), 2, "{:?}", job.diagnostics);
        assert!(
            job.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.severity == Severity::Warning)
        );
        assert!(
            job.diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("entrynewtype")),
            "{:?}",
            job.diagnostics
        );
        assert!(
            job.diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("targets missing entry")),
            "{:?}",
            job.diagnostics
        );
        let bbl = text(&job);
        assert!(bbl.contains("\\field{shorthand}{Still}"), "{bbl}");
        assert!(!bbl.contains("\\entry{badnew}"), "{bbl}");
        assert!(!bbl.contains("\\field{title}{Nope}"), "{bbl}");
    }

    #[test]
    fn source_map_generated_entries_include_under_wildcard_and_allkeys_order() {
        let maps = r#"    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="created" map_entry_newtype="misc"/>
        <bcf:map_step map_entrytarget="created" map_field_set="title" map_field_value="Created Entry"/>
      </bcf:map>
    </bcf:maps>"#;
        let section =
            "<bcf:citekey order=\"1\" intorder=\"1\" nocite=\"1\">*</bcf:citekey>".to_owned();
        let control = with_user_maps(&bcf("none", &section), maps);
        let bib = r#"
@article{alpha, author={Author, Alice}, title={Alpha Study}, journal={Journal of Tests}, year={2000}}
@book{beta, author={Brown, Bob}, title={Beta Book}, year={2001}}
"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert!(job.diagnostics.is_empty(), "{:?}", job.diagnostics);
        let bbl = text(&job);
        let created = bbl.find("\\entry{created}").unwrap();
        let alpha = bbl.find("\\entry{alpha}").unwrap();
        let beta = bbl.find("\\entry{beta}").unwrap();
        assert!(created < alpha && alpha < beta, "{bbl}");
        let created_block = &bbl[created..alpha];
        assert!(
            created_block.contains("\\field{title}{Created Entry}"),
            "{created_block}"
        );
        assert!(created_block.contains("\\true{nocite}"), "{created_block}");
    }

    #[test]
    fn unknown_datalist_filter_is_reported_and_ignored() {
        let control = with_nodes(
            &with_filter_datamodel(&bcf("nty", &cite(1, 1, "book1"))),
            r#"
  <bcf:datalist section="0" name="bad-filter" type="list" sortingtemplatename="nty">
    <bcf:filter type="bogus">x</bcf:filter>
  </bcf:datalist>
"#,
        );
        let bib = r#"@book{book1, title={Book One}, author={Alpha, Ann}, year={2000}}"#;
        let job = run(&control, &[("refs.bib", bib)]);
        assert_eq!(job.status, JobStatus::Success);
        assert_eq!(job.diagnostics.len(), 1);
        assert_eq!(job.diagnostics[0].severity, Severity::Warning);
        assert!(
            job.diagnostics[0]
                .message
                .contains("unsupported BCF datalist filter type")
        );
        let bbl = text(&job);
        assert!(
            datalist_block(&bbl, "bad-filter")
                .expect("filter is ignored so the list stays")
                .contains("\\entry{book1}{book}")
        );
    }
}
