use super::{output_identity, same_identity};
use latech_core::{InputSnapshot, SourceMap};
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

mod platform;
mod transaction;
use transaction::Destination;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Replace an output only after a complete sibling temporary file is written.
/// The rename stays on the destination filesystem. An I/O failure retains the
/// previous output and removes this call's temporary file when possible.
pub fn write_output(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, &mut fs::OpenOptions::new())
}

pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let options = &mut fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    write_atomic(path, bytes, options)
}

fn write_atomic(path: &Path, bytes: &[u8], options: &mut fs::OpenOptions) -> io::Result<()> {
    let filename = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "output path has no filename")
    })?;
    let directory = path.parent().unwrap_or(Path::new("."));
    for _ in 0..64 {
        let mut temporary_name = filename.to_os_string();
        temporary_name.push(format!(
            ".latech-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = directory.join(temporary_name);
        let mut file = match options.write(true).create_new(true).open(&temporary) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        let result = result.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate an output temporary file",
    ))
}

pub(crate) fn publish_byte_files(
    outputs: &[(&Path, &[u8])],
    inputs: &HashSet<PathBuf>,
    retained_output: Option<&Path>,
) -> io::Result<Vec<String>> {
    let protected = inputs
        .iter()
        .map(PathBuf::as_path)
        .chain(retained_output)
        .map(|path| {
            let identity = output_identity(path).map_err(io::Error::other)?;
            let id = existing_file_id(&identity)?;
            Ok((identity, id))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let mut validated = Vec::with_capacity(outputs.len());
    let mut payloads = Vec::with_capacity(outputs.len());
    for &(path, bytes) in outputs {
        let identity = output_identity(path).map_err(io::Error::other)?;
        let destination = Destination::new(path.to_owned(), &identity).map_err(io::Error::other)?;
        let id = destination.original_id();
        let aliases = |(other, other_id): &(PathBuf, Option<platform::FileId>)| {
            same_identity(other, &identity) || (id.is_some() && id == *other_id)
        };
        if protected.iter().any(aliases) {
            return Err(io::Error::other(format!(
                "output path refers to an input or retained destination: {}",
                path.display()
            )));
        }
        if validated.iter().any(aliases) {
            return Err(io::Error::other(format!(
                "output destinations collide: {}",
                path.display()
            )));
        }
        validated.push((identity, id));
        payloads.push((destination, bytes));
    }
    transaction::publish(payloads).map_err(io::Error::other)
}

fn existing_file_id(path: &Path) -> io::Result<Option<platform::FileId>> {
    match platform::inspect(path) {
        Ok((metadata, id)) if platform::is_regular(&metadata) => Ok(id),
        Ok(_) => Ok(None),
        Err(error) if crate::missing_input(&error, path) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Validate every destination before a successful job starts replacing files.
/// Current-job stream and generated-input snapshots may be rewritten as
/// auxiliary files. Retained initialization sources and the current main input
/// remain protected regardless of their stream, generated, or managed roles.
/// Explicitly managed input snapshots may be replaced by their own generated
/// output, but remain protected against primary output collisions. Original
/// executed source and byte-loaded inputs remain protected.
pub fn validate_outputs(
    map: &SourceMap,
    primary: Option<&Path>,
) -> Result<ValidatedOutputs, String> {
    validate_output_batches(map, primary, None, None, &[])
}

/// Validate a combined source-PDF job. The caller appends surviving outputs
/// from fresh initialization after the document's own generated outputs.
/// Those outputs retain their initialization-phase permissions while still
/// respecting the document's dependencies and output destinations.
pub fn validate_outputs_with_initialization(
    map: &SourceMap,
    primary: Option<&Path>,
    initialization: &SourceMap,
    first_initialization_output: usize,
) -> Result<ValidatedOutputs, String> {
    validate_output_batches(
        map,
        primary,
        Some((initialization, first_initialization_output)),
        None,
        &[],
    )
}

#[derive(Clone, Copy)]
enum OutputBatch {
    Primary,
    Document(usize),
    Initialization(usize),
    Additional(usize),
}

/// All passes share publication policy, but each engine owns its source map.
/// Retain only file identities and the intersection of replacement permissions.
#[derive(Default)]
pub struct BuildInputs {
    intermediate_root: Option<PathBuf>,
    inputs: HashMap<PathBuf, Protection>,
    managed: HashSet<PathBuf>,
    previous_outputs: HashSet<PathBuf>,
}

struct Protection {
    id: Option<platform::FileId>,
    document: bool,
    initialization: bool,
}

impl BuildInputs {
    /// A pass may read a managed file before a later pass first opens it
    /// for output. Keep grants across engines without granting binary loads.
    pub fn new(files: &super::LocalFiles, feedback: Option<PathBuf>) -> Self {
        let mut managed = files.managed_outputs.clone();
        managed.extend(feedback);
        Self {
            intermediate_root: files.intermediate_root.clone(),
            previous_outputs: files.previous_outputs.clone(),
            managed,
            inputs: HashMap::new(),
        }
    }

    /// A pass may only query a staged file, then leave its rewrite to a later pass.
    pub fn start_pass(&mut self, files: &super::LocalFiles) {
        if self.intermediate_root.is_some() && self.intermediate_root == files.intermediate_root {
            self.previous_outputs.clone_from(&files.previous_outputs);
        } else {
            self.previous_outputs.clear();
        }
    }

    fn manages(&self, path: &Path) -> bool {
        super::is_chapter_aux(self.intermediate_root.as_deref(), path)
            || self.managed.contains(path)
            || self.previous_outputs.contains(path)
            || (cfg!(windows)
                && self
                    .managed
                    .iter()
                    .chain(&self.previous_outputs)
                    .any(|grant| same_identity(grant, path)))
    }

    pub fn protect(&mut self, path: &Path) -> Result<(), String> {
        self.remember(output_identity(path)?, false, false)
    }

    fn remember(
        &mut self,
        path: PathBuf,
        document: bool,
        initialization: bool,
    ) -> Result<(), String> {
        use std::collections::hash_map::Entry;
        match self.inputs.entry(path) {
            Entry::Occupied(mut entry) => {
                let prior = entry.get_mut();
                prior.document &= document;
                prior.initialization &= initialization;
            }
            Entry::Vacant(entry) => {
                let id = existing_file_id(entry.key()).map_err(|error| error.to_string())?;
                entry.insert(Protection {
                    id,
                    document,
                    initialization,
                });
            }
        }
        Ok(())
    }

    pub fn validate_pass(
        &mut self,
        map: &SourceMap,
        primary: &Path,
        initialization: Option<(&SourceMap, usize)>,
        additional: &[InputSnapshot],
    ) -> Result<ValidatedOutputs, String> {
        validate_output_batches(map, Some(primary), initialization, Some(self), additional)
    }

    fn conflicts(&self, path: &Path, id: Option<platform::FileId>, batch: OutputBatch) -> bool {
        self.inputs.iter().any(|(input, protection)| {
            if same_identity(input, path) {
                match batch {
                    OutputBatch::Primary => true,
                    OutputBatch::Document(_) | OutputBatch::Additional(_) => !protection.document,
                    OutputBatch::Initialization(_) => !protection.initialization,
                }
            } else {
                id.is_some() && protection.id == id
            }
        })
    }
}

fn validate_output_batches(
    map: &SourceMap,
    primary: Option<&Path>,
    initialization: Option<(&SourceMap, usize)>,
    mut build: Option<&mut BuildInputs>,
    additional: &[InputSnapshot],
) -> Result<ValidatedOutputs, String> {
    if build.is_none()
        && primary.is_none()
        && map.generated_files.is_empty()
        && additional.is_empty()
    {
        return Ok(ValidatedOutputs {
            entries: Entries::Empty,
            generated: 0,
            has_primary: false,
            additional: Vec::new(),
        });
    }
    let replaces_input = |path: &str| {
        build
            .as_ref()
            .is_some_and(|history| history.manages(Path::new(path)))
    };
    let first_initialization_output =
        initialization.map_or(map.generated_files.len(), |(_, first)| first);
    let mut inputs: Vec<_> = map
        .sources
        .iter()
        .enumerate()
        .filter(|(index, file)| {
            !file.path.starts_with("latech:")
                && (*index <= map.main_source || !map.generated_sources.contains(index))
        })
        .map(|(index, file)| {
            output_identity(Path::new(&file.path)).map(|path| {
                (
                    path,
                    index > map.main_source
                        // A read stream may be reopened for TeX output at its own
                        // name. It still protects against PDF and alias collisions.
                        && (map.stream_sources.contains(&index)
                            || map.managed_sources.contains(&index)
                            || replaces_input(&file.path)),
                    initialization.is_some_and(|(init, _)| {
                        index > init.main_source
                            && index < map.main_source
                            && (init.stream_sources.contains(&index)
                                || init.generated_sources.contains(&index)
                                || init.managed_sources.contains(&index))
                    }),
                )
            })
        })
        .chain(
            map.binary_sources
                .iter()
                .enumerate()
                .filter(|(_, file)| !file.path.starts_with("latech:"))
                .map(|(index, file)| {
                    let managed = map.is_managed_binary_source(index)
                        || (index >= map.binary_main
                            && map.is_binary_query(index)
                            && replaces_input(&file.path));
                    output_identity(Path::new(&file.path)).map(|path| {
                        (
                            path,
                            index >= map.binary_main && managed,
                            initialization.is_some_and(|(init, _)| {
                                index >= init.binary_main && index < map.binary_main && managed
                            }),
                        )
                    })
                }),
        )
        .collect::<Result<_, _>>()?;
    if let Some(history) = build.as_deref_mut() {
        for (path, document, initialization) in inputs.drain(..) {
            history.remember(path, document, document || initialization)?;
        }
    }
    let mut destinations = Vec::with_capacity(
        map.generated_files.len() + additional.len() + usize::from(primary.is_some()),
    );
    if let Some(path) = primary {
        destinations.push((path, OutputBatch::Primary));
    }
    destinations.extend(map.generated_files.iter().enumerate().map(|(index, file)| {
        let batch = if index < first_initialization_output {
            OutputBatch::Document(index)
        } else {
            OutputBatch::Initialization(index)
        };
        (Path::new(&file.path), batch)
    }));
    destinations.extend(
        additional
            .iter()
            .enumerate()
            .map(|(index, file)| (Path::new(&file.path), OutputBatch::Additional(index))),
    );
    let mut validated = Vec::<(Entry<PathBuf>, PathBuf)>::with_capacity(destinations.len());
    let mut identities = Vec::new();
    for (path, batch) in destinations {
        // The job's own destination is an output, not a dependency.
        let canonical = if matches!(batch, OutputBatch::Primary) {
            crate::watch::unwatched(|| output_identity(path))?
        } else {
            output_identity(path)?
        };
        let prior_conflict = if let Some(history) = build.as_deref() {
            let id = existing_file_id(&canonical).map_err(|error| error.to_string())?;
            if let Some(id) = id {
                if identities.contains(&id) {
                    return Err(format!("output destinations collide: {}", path.display()));
                }
                identities.push(id);
            }
            history.conflicts(&canonical, id, batch)
        } else {
            false
        };
        if prior_conflict
            || inputs
                .iter()
                .any(|(input, document_managed, initialization_managed)| {
                    let replaceable = match batch {
                        OutputBatch::Primary => false,
                        OutputBatch::Document(_) | OutputBatch::Additional(_) => *document_managed,
                        OutputBatch::Initialization(_) => {
                            *document_managed || *initialization_managed
                        }
                    };
                    !replaceable && same_identity(input, &canonical)
                })
        {
            let kind = match batch {
                OutputBatch::Primary => "primary output",
                _ => "generated output",
            };
            return Err(format!(
                "{kind} path refers to an input dependency: {}",
                path.display()
            ));
        }
        if validated
            .iter()
            .any(|(_, other)| same_identity(other, &canonical))
        {
            return Err(format!("output destinations collide: {}", path.display()));
        }
        if canonical.is_dir() {
            return Err(format!("output path is a directory: {}", path.display()));
        }
        let parent = canonical
            .parent()
            .ok_or_else(|| format!("output path has no parent: {}", path.display()))?;
        if !parent.is_dir() {
            return Err(format!(
                "output directory does not exist: {}",
                parent.display()
            ));
        }
        validated.push((
            Entry {
                target: path.to_owned(),
                batch,
            },
            canonical,
        ));
    }
    // Check aliases and collisions on the entire batch before restricting
    // publication. Explicit host outputs (e.g. --bibtex) still participate.
    if build
        .as_deref()
        .is_some_and(|history| history.intermediate_root.is_some())
    {
        validated.retain(|(entry, _)| {
            matches!(
                entry.batch,
                OutputBatch::Primary | OutputBatch::Additional(_)
            )
        });
    }
    let entries = match validated.len() {
        0 => Entries::Empty,
        1 => Entries::Single(validated.pop().expect("one validated output").0),
        _ => Entries::Set(
            validated
                .into_iter()
                .map(|(entry, identity)| {
                    let target = Destination::new(entry.target, &identity)?;
                    Ok(Entry {
                        target,
                        batch: entry.batch,
                    })
                })
                .collect::<Result<_, String>>()?,
        ),
    };
    Ok(ValidatedOutputs {
        entries,
        generated: map.generated_files.len(),
        has_primary: primary.is_some(),
        additional: additional.to_vec(),
    })
}

/// Destinations checked against the job's source and configuration inputs.
/// Only these destinations can be used when binding the publication payloads.
pub struct ValidatedOutputs {
    entries: Entries,
    generated: usize,
    has_primary: bool,
    additional: Vec<InputSnapshot>,
}

enum Entries {
    Empty,
    Single(Entry<PathBuf>),
    Set(Vec<Entry<Destination>>),
}

struct Entry<T> {
    target: T,
    batch: OutputBatch,
}

/// The primary artifact and its place in the job's publication order.
#[derive(Clone, Copy)]
pub enum PrimaryOutput<'a> {
    First(&'a [u8]),
    Last(&'a [u8]),
}

impl ValidatedOutputs {
    /// Stage a multi-file set before installing complete files. On a returned
    /// installation error, attempt recovery in reverse order. A process exit
    /// during the operation can leave sibling recovery files.
    ///
    /// The returned warnings identify retained files after successful publication.
    pub fn publish(
        self,
        map: &SourceMap,
        primary: Option<PrimaryOutput<'_>>,
    ) -> Result<Vec<String>, PublicationError> {
        if map.generated_files.len() != self.generated || primary.is_some() != self.has_primary {
            return Err(PublicationError::invalid_payload());
        }
        match self.entries {
            Entries::Empty => Ok(Vec::new()),
            Entries::Single(entry) => {
                let bytes = entry
                    .batch
                    .payload(&entry.target, map, primary, &self.additional)?;
                write_output(&entry.target, bytes)
                    .map_err(|error| PublicationError::at("write", &entry.target, error))?;
                Ok(Vec::new())
            }
            Entries::Set(mut entries) => {
                if matches!(primary, Some(PrimaryOutput::Last(_))) {
                    entries.rotate_left(1);
                }
                let payloads = entries
                    .into_iter()
                    .map(|entry| {
                        let bytes = entry.batch.payload(
                            &entry.target.requested,
                            map,
                            primary,
                            &self.additional,
                        )?;
                        Ok((entry.target, bytes))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                transaction::publish(payloads)
            }
        }
    }
}

impl OutputBatch {
    fn payload<'a>(
        self,
        path: &Path,
        map: &'a SourceMap,
        primary: Option<PrimaryOutput<'a>>,
        additional: &'a [InputSnapshot],
    ) -> Result<&'a [u8], PublicationError> {
        match self {
            Self::Primary => match primary {
                Some(PrimaryOutput::First(bytes) | PrimaryOutput::Last(bytes)) => Ok(bytes),
                None => Err(PublicationError::invalid_payload()),
            },
            Self::Additional(index) => additional
                .get(index)
                .filter(|file| Path::new(&file.path) == path)
                .map(|file| file.text.as_bytes())
                .ok_or_else(PublicationError::invalid_payload),
            Self::Document(index) | Self::Initialization(index) => map
                .generated_files
                .get(index)
                .filter(|file| Path::new(&file.path) == path)
                .map(|file| file.text.as_bytes())
                .ok_or_else(PublicationError::invalid_payload),
        }
    }
}

/// A failed filesystem operation and the recovery outcome, if recovery ran.
#[derive(Debug)]
pub struct PublicationError {
    operation: &'static str,
    path: Option<PathBuf>,
    cause: io::Error,
    recovery: Option<Recovery>,
}

#[derive(Debug, Default)]
struct Recovery {
    issues: Vec<String>,
    links: Vec<String>,
}

impl PublicationError {
    fn at(operation: &'static str, path: &Path, cause: io::Error) -> Self {
        Self {
            operation,
            path: Some(path.to_owned()),
            cause,
            recovery: None,
        }
    }

    fn invalid_payload() -> Self {
        Self {
            operation: "bind output payloads",
            path: None,
            cause: io::Error::new(
                io::ErrorKind::InvalidInput,
                "destinations differ from the validated output set",
            ),
            recovery: None,
        }
    }
}

impl fmt::Display for PublicationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "cannot {}", self.operation)?;
        if let Some(path) = &self.path {
            write!(out, " output {}", path.display())?;
        }
        write!(out, ": {}", self.cause)?;
        if let Some(recovery) = &self.recovery {
            if recovery.issues.is_empty() {
                write!(out, ". Output publication rolled back.")?;
            } else {
                write!(out, ". Output publication rollback incomplete.")?;
            }
            for detail in recovery.issues.iter().chain(&recovery.links) {
                write!(out, " {detail}")?;
            }
        }
        Ok(())
    }
}

impl Error for PublicationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.cause)
    }
}
