use latech_core::{
    BinaryFileInfo, BinaryInputSource, BinarySource, InputProvider, InputSnapshot, InputSource,
    MAX_SOURCE_TEXT_BYTES, SourceMap, SourceText,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

mod texmf;
use std::{
    io::{self, Read, Write},
    sync::atomic::{AtomicU64, Ordering},
};
use texmf::TreeInputKind;
pub use texmf::{TexLiveTree, TexLiveTreeStatistics};

/// Replace an output only after a complete sibling temporary file is written.
/// The rename stays on the destination filesystem. An I/O failure retains the
/// previous output and removes this call's temporary file when possible.
pub fn write_output(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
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
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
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

/// Validate every destination before a successful job starts replacing files.
/// Current-job stream and generated-input snapshots may be rewritten as
/// auxiliary files. Retained initialization sources and the current main input
/// remain protected regardless of their stream, generated, or managed roles.
/// Explicitly managed input snapshots may be replaced by their own generated
/// output, but remain protected against primary output collisions. Original
/// executed source and byte-loaded inputs remain protected. Replacement is atomic
/// per file, not per job.
pub fn validate_outputs(map: &SourceMap, primary: Option<&Path>) -> Result<(), String> {
    validate_output_batches(map, primary, None)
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
) -> Result<(), String> {
    validate_output_batches(
        map,
        primary,
        Some((initialization, first_initialization_output)),
    )
}

#[derive(Clone, Copy)]
enum OutputBatch {
    Primary,
    Document,
    Initialization,
}

fn validate_output_batches(
    map: &SourceMap,
    primary: Option<&Path>,
    initialization: Option<(&SourceMap, usize)>,
) -> Result<(), String> {
    let first_initialization_output =
        initialization.map_or(map.generated_files.len(), |(_, first)| first);
    let inputs: Vec<_> = map
        .sources
        .iter()
        .enumerate()
        .filter(|(index, file)| {
            !file.path.starts_with("latech:")
                && (*index <= map.main_source
                    || (!map.stream_sources.contains(index)
                        && !map.generated_sources.contains(index)))
        })
        .map(|(index, file)| {
            output_identity(Path::new(&file.path)).map(|path| {
                (
                    path,
                    index > map.main_source && map.managed_sources.contains(&index),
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
                    let managed = map.is_managed_binary_source(index);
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
    let mut destinations =
        Vec::with_capacity(map.generated_files.len() + usize::from(primary.is_some()));
    if let Some(path) = primary {
        destinations.push((path, OutputBatch::Primary));
    }
    destinations.extend(map.generated_files.iter().enumerate().map(|(index, file)| {
        let batch = if index < first_initialization_output {
            OutputBatch::Document
        } else {
            OutputBatch::Initialization
        };
        (Path::new(&file.path), batch)
    }));
    let mut seen = Vec::<PathBuf>::with_capacity(destinations.len());
    for (path, batch) in destinations {
        let canonical = output_identity(path)?;
        if inputs
            .iter()
            .any(|(input, document_managed, initialization_managed)| {
                let replaceable = match batch {
                    OutputBatch::Primary => false,
                    OutputBatch::Document => *document_managed,
                    OutputBatch::Initialization => *document_managed || *initialization_managed,
                };
                !replaceable && same_identity(input, &canonical)
            })
        {
            let kind = match batch {
                OutputBatch::Primary => "primary output",
                OutputBatch::Document | OutputBatch::Initialization => "generated output",
            };
            return Err(format!(
                "{kind} path refers to an input dependency: {}",
                path.display()
            ));
        }
        if seen.iter().any(|other| same_identity(other, &canonical)) {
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
        seen.push(canonical);
    }
    Ok(())
}

pub fn write_generated_files(map: &SourceMap) -> io::Result<()> {
    for file in &map.generated_files {
        write_output(Path::new(&file.path), file.text.as_bytes())?;
    }
    Ok(())
}

fn output_identity(path: &Path) -> Result<PathBuf, String> {
    let path = identity(path)?;
    let Some(filename) = path.file_name() else {
        return Err(format!("output path has no filename: {}", path.display()));
    };
    let parent = path
        .parent()
        .ok_or_else(|| format!("output path has no parent: {}", path.display()))?;
    Ok(fs::canonicalize(parent).map_or(path.clone(), |parent| parent.join(filename)))
}

fn same_identity(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// Local inputs and job-root output paths. The engine's native job clock uses
/// UTC, avoiding platform FFI and process launches; source may assign date fields.
pub struct LocalFiles {
    roots: Vec<PathBuf>,
    texmf_trees: Vec<Rc<TexLiveTree>>,
    cache: HashMap<PathBuf, SourceText>,
    overlays: HashMap<PathBuf, Rc<str>>,
    binary_cache: HashMap<PathBuf, Rc<[u8]>>,
    managed_outputs: HashSet<PathBuf>,
    initialization_outputs: HashSet<PathBuf>,
}

const MAX_BINARY_INPUT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BinaryLookup {
    Resource,
    File,
}

// TeX's Windows platform probe uses the DOS null device, including `nul:`.
// Verbatim paths and names with extensions are ordinary files. Read the real
// host device through std rather than fabricating an engine/platform identity.
fn null_device_name(requested: &str) -> bool {
    #[cfg(windows)]
    {
        let path = requested.replace('\\', "/");
        !path.starts_with("//?/")
            && path.rsplit('/').next().is_some_and(|name| {
                name.eq_ignore_ascii_case("NUL") || name.eq_ignore_ascii_case("NUL:")
            })
    }
    #[cfg(not(windows))]
    {
        let _ = requested;
        false
    }
}

fn null_device_input(requested: &str) -> Result<Option<Vec<u8>>, String> {
    if null_device_name(requested) {
        fs::read("\\\\.\\NUL")
            .map(Some)
            .map_err(|error| format!("cannot read Windows null device: {error}"))
    } else {
        Ok(None)
    }
}

fn missing_input(error: &io::Error, path: &Path) -> bool {
    error.kind() == io::ErrorKind::NotFound
        // ERROR_INVALID_NAME cannot designate a file in the Win32 namespace.
        // Existence probes report absence; required input still reports missing.
        || (cfg!(windows) && error.raw_os_error() == Some(123))
        || (cfg!(windows)
            && error.raw_os_error() == Some(1)
            && path.as_os_str().to_string_lossy().replace('\\', "/")
                .eq_ignore_ascii_case("//?/NUL"))
}
impl LocalFiles {
    pub fn new(root: &Path) -> Self {
        Self {
            roots: vec![root.to_owned()],
            texmf_trees: Vec::new(),
            cache: HashMap::new(),
            overlays: HashMap::new(),
            binary_cache: HashMap::new(),
            managed_outputs: HashSet::new(),
            initialization_outputs: HashSet::new(),
        }
    }
    pub fn add_root(&mut self, root: PathBuf) {
        self.roots.push(root);
    }
    /// Append an explicit immutable ls-R search tree, after all ordinary local
    /// roots. Share the same Rc across initialization and document jobs; their
    /// overlays, output capabilities and loaded-content caches remain separate.
    pub fn add_texmf_tree(&mut self, tree: Rc<TexLiveTree>) {
        if !self
            .texmf_trees
            .iter()
            .any(|old| same_identity(old.root(), tree.root()))
        {
            self.texmf_trees.push(tree);
        }
    }
    /// Declare one exact local job artifact as replaceable after source input.
    /// An absent path is resolved through its existing parent directory, so
    /// symlinked parents cannot produce a second policy identity.
    pub fn manage_output(&mut self, path: &Path) -> Result<(), String> {
        self.managed_outputs.insert(output_identity(path)?);
        Ok(())
    }
    /// Permit a document to consume and replace a staged initialization file.
    pub fn manage_initialization_output(&mut self, path: &Path) -> Result<(), String> {
        self.initialization_outputs.insert(output_identity(path)?);
        Ok(())
    }
    pub fn overlay(&mut self, path: &Path, text: impl Into<Rc<str>>) -> Result<(), String> {
        self.overlays.insert(output_identity(path)?, text.into());
        Ok(())
    }
    /// Resolve a source PDF resource and record the actual loaded bytes. A
    /// painted input loses any replacement grant held by a prior size probe.
    pub fn read_pdf_resource(
        &mut self,
        map: &mut SourceMap,
        requested: &str,
        limit: Option<usize>,
    ) -> Result<BinaryInputSource, String> {
        let main = map
            .main_source()
            .ok_or("job source map has no main input")?;
        if let Some(limit) = limit
            && self
                .file_size(&main.path, requested)?
                .is_some_and(|info| info.byte_len > limit)
        {
            return Err(format!("resource {requested:?} exceeds {limit} bytes"));
        }
        let mut loaded = self.load_binary(&main.path, requested)?;
        let existing = map
            .binary_sources
            .iter()
            .position(|source| same_identity(Path::new(&source.path), Path::new(&loaded.path)));
        let used = map
            .binary_sources
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != existing && !map.metadata_sources.contains(index))
            .try_fold(0usize, |used, (_, source)| {
                used.checked_add(source.byte_len)
                    .ok_or("source PDF binary dependency size overflow")
            })?;
        if loaded.data.len() > (256 * 1024 * 1024usize).saturating_sub(used) {
            return Err("source PDF binary dependencies exceed the 256 MiB job budget".into());
        }
        if let Some(index) = existing {
            let source = &mut map.binary_sources[index];
            source.byte_len = loaded.data.len();
            loaded.path.clone_from(&source.path);
            map.protect_binary_source(index);
        } else {
            map.binary_sources.push(BinarySource {
                path: loaded.path.clone(),
                byte_len: loaded.data.len(),
                loaded_from: map.main_origin(),
            });
        }
        Ok(loaded)
    }

    fn overlay_source(&self, path: &Path) -> Option<(&PathBuf, &Rc<str>)> {
        if let Some(source) = self.overlays.get_key_value(path) {
            return Some(source);
        }
        if self.overlays.is_empty() {
            return None;
        }
        // A staged file need not exist on disk. Resolve its parent exactly as
        // output_path does, including directory aliases and Windows case.
        let path = output_identity(path).ok()?;
        self.overlays
            .iter()
            .find(|(candidate, _)| same_identity(candidate, &path))
    }
    fn binary_at(
        &mut self,
        candidate: &Path,
        lookup: BinaryLookup,
    ) -> Result<Option<BinaryInputSource>, String> {
        let path = identity(candidate)?;
        if let Some((path, text)) = self.overlay_source(&path) {
            return Ok(Some(BinaryInputSource {
                path: path.to_string_lossy().into_owned(),
                data: Rc::from(text.as_bytes()),
            }));
        }
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if missing_input(&error, &path) => return Ok(None),
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        };
        if lookup == BinaryLookup::File && metadata.is_dir() {
            return Ok(None);
        }
        if !metadata.is_file() {
            return Err(format!(
                "binary input is not a regular file: {}",
                path.display()
            ));
        }
        let data = if let Some(data) = self.binary_cache.get(&path) {
            Rc::clone(data)
        } else {
            if metadata.len() > MAX_BINARY_INPUT_BYTES as u64 {
                return Err("binary input exceeds 16 MiB".into());
            }
            let mut data = Vec::new();
            fs::File::open(&path)
                .and_then(|file| {
                    file.take(MAX_BINARY_INPUT_BYTES as u64 + 1)
                        .read_to_end(&mut data)
                })
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            if data.len() > MAX_BINARY_INPUT_BYTES {
                return Err("binary input exceeds 16 MiB".into());
            }
            let data: Rc<[u8]> = data.into();
            self.binary_cache.insert(path.clone(), Rc::clone(&data));
            data
        };
        Ok(Some(BinaryInputSource {
            path: path.to_string_lossy().into_owned(),
            data,
        }))
    }
    fn size_at(&self, candidate: &Path) -> Result<Option<BinaryFileInfo>, String> {
        let path = identity(candidate)?;
        if let Some((path, text)) = self.overlay_source(&path) {
            return Ok(Some(BinaryFileInfo {
                path: path.to_string_lossy().into_owned(),
                byte_len: text.len(),
            }));
        }
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if missing_input(&error, &path) => return Ok(None),
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        };
        if !metadata.is_file() {
            return Err(format!(
                "binary input is not a regular file: {}",
                path.display()
            ));
        }
        let byte_len = usize::try_from(metadata.len())
            .map_err(|_| "file byte length exceeds this host's address range".to_owned())?;
        Ok(Some(BinaryFileInfo {
            path: path.to_string_lossy().into_owned(),
            byte_len,
        }))
    }
    fn text_at(
        &mut self,
        candidate: &Path,
        allow_raw: bool,
    ) -> Result<Option<InputSnapshot>, String> {
        let path = identity(candidate)?;
        if let Some((path, text)) = self.overlay_source(&path) {
            return Ok(Some(InputSnapshot {
                path: path.to_string_lossy().into_owned(),
                text: SourceText::utf8(Rc::clone(text)),
            }));
        }
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if missing_input(&error, &path) => return Ok(None),
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        };
        if !metadata.is_file() {
            return Err(format!("input is not a regular file: {}", path.display()));
        }
        let text = if let Some(text) = self.cache.get(&path) {
            text.clone()
        } else {
            if metadata.len() > 16 * 1024 * 1024 {
                return Err("input file exceeds 16 MiB".into());
            }
            let text = if allow_raw {
                let mut bytes = Vec::new();
                fs::File::open(&path)
                    .and_then(|file| {
                        file.take(MAX_SOURCE_TEXT_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)
                    })
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
                SourceText::from_bytes(bytes)?
            } else {
                SourceText::utf8(
                    fs::read_to_string(&path)
                        .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
                )
            };
            self.cache.insert(path.clone(), text.clone());
            text
        };
        if !allow_raw && !text.is_utf8() {
            return Err(format!(
                "cannot read {}: stream did not contain valid UTF-8",
                path.display()
            ));
        }
        Ok(Some(InputSnapshot {
            path: path.to_string_lossy().into_owned(),
            text,
        }))
    }

    fn lookup_source(
        &mut self,
        parent: &str,
        requested: &str,
        allow_raw: bool,
    ) -> Result<Option<InputSnapshot>, String> {
        if let Some(data) = null_device_input(requested)? {
            return Ok(Some(InputSnapshot {
                path: "latech:device/windows/null".into(),
                text: SourceText::from_bytes(data)?,
            }));
        }
        let requested_name = requested;
        let requested = Path::new(requested);
        let mut candidates = vec![lookup_path(
            Path::new(parent).parent().unwrap_or(Path::new(".")),
            requested,
        )];
        candidates.extend(self.roots.iter().map(|root| lookup_path(root, requested)));
        for candidate in candidates {
            let mut alternatives = vec![candidate.clone()];
            if candidate.extension().is_none() {
                alternatives.push(candidate.with_extension("tex"));
            }
            for path in alternatives {
                if let Some(source) = self.text_at(&path, allow_raw)? {
                    return Ok(Some(source));
                }
            }
        }
        for index in 0..self.texmf_trees.len() {
            if let Some(path) =
                self.texmf_trees[index].resolve(requested_name, TreeInputKind::Text)?
                && let Some(source) = self.text_at(&path, allow_raw)?
            {
                return Ok(Some(source));
            }
        }
        Ok(None)
    }

    fn lookup_binary(
        &mut self,
        parent: &str,
        requested: &str,
        lookup: BinaryLookup,
    ) -> Result<Option<BinaryInputSource>, String> {
        if let Some(data) = null_device_input(requested)? {
            return Ok(Some(BinaryInputSource {
                path: "latech:device/windows/null".into(),
                data: data.into(),
            }));
        }
        let requested_name = requested;
        let requested = Path::new(requested);
        let mut candidates = vec![lookup_path(
            Path::new(parent).parent().unwrap_or(Path::new(".")),
            requested,
        )];
        candidates.extend(self.roots.iter().map(|root| lookup_path(root, requested)));
        for candidate in candidates {
            if let Some(source) = self.binary_at(&candidate, lookup)? {
                return Ok(Some(source));
            }
        }
        let kind = match lookup {
            BinaryLookup::Resource => Some(TreeInputKind::Tfm),
            BinaryLookup::File => texmf::metadata_kind(requested_name),
        };
        if let Some(kind) = kind {
            for index in 0..self.texmf_trees.len() {
                if let Some(path) = self.texmf_trees[index].resolve(requested_name, kind)?
                    && let Some(source) = self.binary_at(&path, lookup)?
                {
                    return Ok(Some(source));
                }
            }
        }
        Ok(None)
    }
}
impl InputProvider for LocalFiles {
    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        let path = output_identity(Path::new(path))?;
        Ok(self
            .managed_outputs
            .iter()
            .chain(&self.initialization_outputs)
            .any(|managed| same_identity(managed, &path)))
    }
    fn managed_output_path(
        &mut self,
        root: &str,
        requested: &str,
    ) -> Result<Option<String>, String> {
        if self.managed_outputs.is_empty() {
            return Ok(None);
        }
        let path = self.output_path(root, requested)?;
        Ok(self
            .managed_outputs
            .iter()
            .any(|managed| same_identity(managed, Path::new(&path)))
            .then_some(path))
    }
    fn same_output_identity(&self, left: &str, right: &str) -> bool {
        same_identity(Path::new(left), Path::new(right))
    }
    fn output_path(&mut self, root: &str, requested: &str) -> Result<String, String> {
        if requested.is_empty() || requested.contains('\0') {
            return Err("output filename must be nonempty and contain no NUL".into());
        }
        if null_device_name(requested) {
            return Err("output to a host null device is unsupported".into());
        }
        output_identity(&lookup_path(
            Path::new(root).parent().unwrap_or(Path::new(".")),
            Path::new(requested),
        ))
        .map(|path| path.to_string_lossy().into_owned())
    }
    fn load_binary(&mut self, parent: &str, requested: &str) -> Result<BinaryInputSource, String> {
        self.try_load_binary(parent, requested)?
            .ok_or_else(|| format!("binary input {requested:?} not found relative to {parent}"))
    }
    fn try_load_binary(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        self.lookup_binary(parent, requested, BinaryLookup::Resource)
    }
    fn try_load_file_bytes(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryInputSource>, String> {
        self.lookup_binary(parent, requested, BinaryLookup::File)
    }
    fn file_size(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<BinaryFileInfo>, String> {
        if let Some(data) = null_device_input(requested)? {
            return Ok(Some(BinaryFileInfo {
                path: "latech:device/windows/null".into(),
                byte_len: data.len(),
            }));
        }
        let requested_name = requested;
        let requested = Path::new(requested);
        let mut candidates = vec![lookup_path(
            Path::new(parent).parent().unwrap_or(Path::new(".")),
            requested,
        )];
        candidates.extend(self.roots.iter().map(|root| lookup_path(root, requested)));
        for candidate in candidates {
            if let Some(info) = self.size_at(&candidate)? {
                return Ok(Some(info));
            }
        }
        if let Some(kind) = texmf::metadata_kind(requested_name) {
            for tree in &self.texmf_trees {
                if let Some(path) = tree.resolve(requested_name, kind)?
                    && let Some(info) = self.size_at(&path)?
                {
                    return Ok(Some(info));
                }
            }
        }
        Ok(None)
    }
    fn load(&mut self, parent: &str, requested: &str) -> Result<InputSource, String> {
        self.try_load(parent, requested)?
            .ok_or_else(|| format!("input file {:?} not found relative to {parent}", requested))
    }
    fn try_load(&mut self, parent: &str, requested: &str) -> Result<Option<InputSource>, String> {
        Ok(self
            .lookup_source(parent, requested, false)?
            .map(|source| InputSource {
                path: source.path,
                text: Rc::clone(source.text.display_text()),
            }))
    }
    fn try_load_source(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        self.lookup_source(parent, requested, true)
    }
}

/// Canonical source/root paths are an implementation identity, not a request
/// to change ordinary relative filenames into the Windows verbatim namespace.
/// An explicitly verbatim requested path still replaces this base in join.
fn lookup_path(base: &Path, requested: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut parts = base.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            let mut ordinary = match prefix.kind() {
                Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
                Prefix::VerbatimUNC(server, share) => {
                    let mut name = std::ffi::OsString::from("\\\\");
                    name.push(server);
                    name.push("\\");
                    name.push(share);
                    name.push("\\");
                    PathBuf::from(name)
                }
                _ => return base.join(requested),
            };
            for part in parts {
                if part != Component::RootDir {
                    ordinary.push(part.as_os_str());
                }
            }
            return ordinary.join(requested);
        }
    }
    base.join(requested)
}

fn identity(path: &Path) -> Result<PathBuf, String> {
    // GetFullPathNameW via std normalizes even absent ordinary destinations.
    // Explicit verbatim paths retain their exact suffixes and components.
    #[cfg(windows)]
    {
        let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
        Ok(fs::canonicalize(&absolute).unwrap_or(absolute))
    }
    #[cfg(not(windows))]
    {
        let absolute = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(path)
        };
        if let Ok(path) = fs::canonicalize(&absolute) {
            return Ok(path);
        }
        let mut clean = PathBuf::new();
        for part in absolute.components() {
            match part {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    clean.pop();
                }
                part => clean.push(part.as_os_str()),
            }
        }
        Ok(clean)
    }
}
