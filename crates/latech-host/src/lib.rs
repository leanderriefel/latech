#![deny(unsafe_code)]

use latech_core::{
    BinaryFileInfo, BinaryInputSource, BinarySource, InputProvider, InputSnapshot, InputSource,
    MAX_SOURCE_TEXT_BYTES, SourceMap, SourceText, tex_input_candidates,
};
use latech_pdf::{IndexedPdfResource, PdfResource};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

pub mod biblatex;
pub mod bibtex;
mod input_journal;
mod publication;
mod texmf;
mod watch;
pub use input_journal::MatchInputs;
pub use latech_core::{InputJournal, PrefixInputs, Recording, RemainingInputs};
pub use publication::{
    BuildInputs, PrimaryOutput, PublicationError, ValidatedOutputs, validate_outputs,
    validate_outputs_with_initialization, write_output, write_private,
};
use std::io::{self, Read};
use texmf::TreeInputKind;
pub use texmf::{TexLiveTree, TexLiveTreeStatistics};
use watch::disk as fs;
pub use watch::{Presence, Watched, finish_watching, join_watched, start_watching};

fn output_identity(path: &Path) -> Result<PathBuf, String> {
    let InputPath { path, canonical } = resolve_identity(path)?;
    // An existing file's canonical path already resolves every parent.
    // New outputs still need to account for symlinked directories.
    if canonical && path.file_name().is_some() {
        Ok(path)
    } else {
        resolve_output_parent(&path)
    }
}

fn resolve_output_parent(path: &Path) -> Result<PathBuf, String> {
    let Some(filename) = path.file_name() else {
        return Err(format!("output path has no filename: {}", path.display()));
    };
    let parent = path
        .parent()
        .ok_or_else(|| format!("output path has no parent: {}", path.display()))?;
    Ok(identity(parent)?.join(filename))
}

// TeX stores this path as the destination itself. Following a final symlink
// here would give publication the target's name and hide the link.
fn stream_destination(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    let path = resolve_output_parent(&absolute)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_symlink() => Err(format!(
            "output path is a symbolic link: {}",
            path.display()
        )),
        // Existing Windows files must keep the same spelling as loaded inputs,
        // including short names and non-ASCII case aliases.
        #[cfg(windows)]
        Ok(_) => identity(&path),
        Err(error) if !missing_input(&error, &path) => {
            Err(format!("cannot inspect output {}: {error}", path.display()))
        }
        _ => Ok(path),
    }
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
#[derive(Clone)]
pub struct LocalFiles {
    roots: Vec<PathBuf>,
    lint_scope: Option<(PathBuf, u64)>,
    texmf_trees: Vec<Rc<TexLiveTree>>,
    cache: HashMap<PathBuf, SourceText>,
    overlays: HashMap<PathBuf, SourceText>,
    binary_cache: HashMap<PathBuf, Rc<[u8]>>,
    managed_outputs: HashSet<PathBuf>,
    initialization_outputs: HashSet<PathBuf>,
    intermediate_root: Option<PathBuf>,
    previous_outputs: HashSet<PathBuf>,
}

const MAX_BINARY_INPUT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BinaryLookup {
    Resource,
    File,
    LocalFile,
}

// TeX's Windows platform probe uses the DOS null device, including `nul:`.
// POSIX expl3 probes `/dev/null` through the same metadata and checksum path.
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
    #[cfg(unix)]
    {
        requested == "/dev/null"
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = requested;
        false
    }
}

fn null_device_path() -> &'static str {
    #[cfg(windows)]
    {
        "latech:device/windows/null"
    }
    #[cfg(not(windows))]
    {
        "latech:device/unix/null"
    }
}

#[cfg(windows)]
fn reserved_device(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "AUX" | "CON" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        })
}

fn null_device_input(requested: &str) -> Result<Option<Vec<u8>>, String> {
    if !null_device_name(requested) {
        return Ok(None);
    }
    #[cfg(windows)]
    {
        fs::read("\\\\.\\NUL")
            .map(Some)
            .map_err(|error| format!("cannot read Windows null device: {error}"))
    }
    #[cfg(unix)]
    {
        fs::read(requested)
            .map(Some)
            .map_err(|error| format!("cannot read Unix null device: {error}"))
    }
    #[cfg(not(any(windows, unix)))]
    {
        Ok(Some(Vec::new()))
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
    /// Retrieve a binary already loaded during successful input replay.
    /// No new lookup or filesystem access is performed.
    pub fn cached_binary(&self, path: &str) -> Option<Rc<[u8]>> {
        self.binary_cache.get(Path::new(path)).cloned()
    }

    pub fn new(root: &Path) -> Self {
        Self {
            roots: vec![root.to_owned()],
            lint_scope: None,
            texmf_trees: Vec::new(),
            cache: HashMap::new(),
            overlays: HashMap::new(),
            binary_cache: HashMap::new(),
            managed_outputs: HashSet::new(),
            initialization_outputs: HashSet::new(),
            intermediate_root: None,
            previous_outputs: HashSet::new(),
        }
    }
    /// Limit automatic lint lookups to text files below the canonical project root.
    pub fn for_lint(root: &Path) -> Self {
        Self {
            lint_scope: Some((root.to_owned(), 8 * 1024 * 1024)),
            ..Self::new(root)
        }
    }
    /// Start a local lookup with the same normalized text overlays.
    pub fn for_root_with_overlays(&self, root: &Path) -> Self {
        Self {
            overlays: self.overlays.clone(),
            lint_scope: self.lint_scope.clone(),
            ..Self::new(root)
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
    /// Enable chapter AUX and previous-pass feedback for a PDF-only build.
    /// Use BuildInputs for every pass so intermediate streams cannot be published.
    pub fn keep_intermediates_in_memory(&mut self) {
        self.intermediate_root = self.roots.first().cloned();
    }
    /// Declare one exact local job artifact as replaceable after source input.
    /// An absent path is resolved through its existing parent directory, so
    /// symlinked parents cannot produce a second policy identity.
    pub fn manage_output(&mut self, path: &Path) -> Result<(), String> {
        self.managed_outputs.insert(stream_destination(path)?);
        Ok(())
    }
    /// Permit a document to consume and replace a staged initialization file.
    pub fn manage_initialization_output(&mut self, path: &Path) -> Result<(), String> {
        self.initialization_outputs
            .insert(stream_destination(path)?);
        Ok(())
    }
    pub fn overlay(&mut self, path: &Path, text: impl Into<Rc<str>>) -> Result<(), String> {
        self.overlay_source_text(path, SourceText::utf8(text))
    }

    pub fn overlay_source_text(&mut self, path: &Path, text: SourceText) -> Result<(), String> {
        self.insert_overlay(output_identity(path)?, text);
        Ok(())
    }

    fn insert_overlay(&mut self, path: PathBuf, text: SourceText) {
        if cfg!(windows)
            && !self.overlays.contains_key(&path)
            && let Some((key, existing)) = self
                .overlays
                .iter_mut()
                .find(|(key, _)| same_identity(key, &path))
        {
            self.previous_outputs.remove(key);
            *existing = text;
        } else {
            self.previous_outputs.remove(&path);
            self.overlays.insert(path, text);
        }
    }

    /// Only PDF-only builds can recycle a preceding pass's private streams.
    /// Caller overlays and publishing jobs still require explicit grants.
    pub fn for_pass(&self, outputs: &[latech_core::GeneratedFile]) -> Result<Self, String> {
        let mut files = Self {
            roots: self.roots.clone(),
            lint_scope: self.lint_scope.clone(),
            texmf_trees: self.texmf_trees.clone(),
            overlays: self.overlays.clone(),
            managed_outputs: self.managed_outputs.clone(),
            initialization_outputs: self.initialization_outputs.clone(),
            intermediate_root: self.intermediate_root.clone(),
            previous_outputs: HashSet::new(),
            cache: HashMap::new(),
            binary_cache: HashMap::new(),
        };
        for file in outputs {
            let path = output_identity(Path::new(&file.path))?;
            files.insert_overlay(path.clone(), SourceText::utf8(file.text.as_str()));
            if let Some(root) = &self.intermediate_root
                && path.starts_with(root)
                && self.overlay_source(&path).is_none()
                && matches!(fs::symlink_metadata(&path), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                files.previous_outputs.insert(path);
            }
        }
        Ok(files)
    }
    /// Resolve a source PDF resource and record the actual loaded bytes. A
    /// painted input loses any replacement grant held by a prior size probe.
    pub fn read_pdf_resource(
        &mut self,
        map: &mut SourceMap,
        resource: PdfResource<'_>,
        limit: Option<usize>,
    ) -> Result<Option<BinaryInputSource>, String> {
        let main = map
            .main_source()
            .ok_or("job source map has no main input")?;
        let loaded = match resource {
            PdfResource::Explicit(path) => {
                if let Some(limit) = limit
                    && self
                        .file_size(&main.path, path)?
                        .is_some_and(|info| info.byte_len > limit)
                {
                    return Err(format!("resource {path:?} exceeds {limit} bytes"));
                }
                Some(self.load_binary(&main.path, path)?)
            }
            PdfResource::LocalOrIndexed(resource) => {
                #[cfg(windows)]
                if let IndexedPdfResource::BitmapFont(name) = resource
                    && reserved_device(name)
                {
                    return Ok(None);
                }
                match self.lookup_binary(
                    &main.path,
                    resource.filename(),
                    BinaryLookup::LocalFile,
                )? {
                    Some(source) => Some(source),
                    None => self.read_indexed_pdf_resource(resource, limit)?,
                }
            }
            PdfResource::Indexed(resource) => self.read_indexed_pdf_resource(resource, limit)?,
        };
        let Some(mut loaded) = loaded else {
            return Ok(None);
        };
        if let Some(limit) = limit
            && loaded.data.len() > limit
        {
            return Err(format!("resource {:?} exceeds {limit} bytes", loaded.path));
        }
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
        Ok(Some(loaded))
    }

    fn read_indexed_pdf_resource(
        &mut self,
        resource: IndexedPdfResource<'_>,
        limit: Option<usize>,
    ) -> Result<Option<BinaryInputSource>, String> {
        let name = resource.filename();
        for index in 0..self.texmf_trees.len() {
            let Some(path) = self.texmf_trees[index].resolve(name, resource.into())? else {
                continue;
            };
            if let Some(source) =
                self.binary_at_path(InputPath::canonical(path), BinaryLookup::Resource, limit)?
            {
                return Ok(Some(source));
            }
        }
        Ok(None)
    }

    /// Does this exact resolved input name refer to an in-memory overlay?
    pub fn is_overlay(&self, path: &Path) -> bool {
        self.overlays.contains_key(path)
    }

    fn overlay_source(&self, path: &Path) -> Option<(&PathBuf, &SourceText)> {
        self.input_overlay(path, false)
    }

    fn input_overlay(&self, path: &Path, canonical: bool) -> Option<(&PathBuf, &SourceText)> {
        if let Some(source) = self.overlays.get_key_value(path) {
            return Some(source);
        }
        if self.overlays.is_empty() {
            return None;
        }
        let resolved;
        let path = if canonical {
            path
        } else {
            resolved = self.overlay_identity(path)?;
            &resolved
        };
        self.overlays
            .iter()
            .find(|(candidate, _)| same_identity(candidate, path))
    }

    fn overlay_identity(&self, path: &Path) -> Option<PathBuf> {
        let InputPath { path, canonical } = self.resolve_input(path).ok()??;
        let name = path.file_name()?;
        if canonical {
            return Some(path);
        }
        // A staged file can live below an aliased parent. Resolving the parent
        // cannot change an ordinary final component.
        if !self.may_match_overlay_name(name) {
            return None;
        }
        resolve_output_parent(&path).ok()
    }

    fn may_match_overlay_name(&self, name: &std::ffi::OsStr) -> bool {
        Path::new(name).file_name() != Some(name)
            || self.overlays.keys().any(|key| {
                key.file_name()
                    .is_some_and(|other| same_identity(Path::new(other), Path::new(name)))
            })
    }

    fn resolve_input(&self, candidate: &Path) -> Result<Option<InputPath>, String> {
        // Linux realpath walks every component even for a missing leaf.
        // Cached names only skip the extra probe. Always resolve them afresh.
        if cfg!(target_os = "linux")
            && candidate.is_absolute()
            && !self.cache.contains_key(candidate)
            && !self.binary_cache.contains_key(candidate)
            && matches!(fs::symlink_metadata(candidate), Err(e) if e.kind() == io::ErrorKind::NotFound)
        {
            // Cleaning .. can reveal a file, and an aliased parent can
            // lead to a staged file with the same name.
            if !candidate
                .components()
                .any(|part| part == std::path::Component::ParentDir)
                && candidate
                    .file_name()
                    .is_some_and(|name| !self.may_match_overlay_name(name))
            {
                return Ok(None);
            }
            return Ok(Some(InputPath::unresolved(candidate)));
        }
        resolve_identity(candidate).map(Some)
    }

    fn binary_at_path(
        &mut self,
        InputPath { path, canonical }: InputPath,
        lookup: BinaryLookup,
        limit: Option<usize>,
    ) -> Result<Option<BinaryInputSource>, String> {
        let exceeds_limit = || match limit {
            Some(limit) => format!("resource {} exceeds {limit} bytes", path.display()),
            None => "binary input exceeds 16 MiB".into(),
        };
        if let Some((path, text)) = self.input_overlay(&path, canonical) {
            if limit.is_some_and(|limit| text.len() > limit) {
                return Err(exceeds_limit());
            }
            return Ok(Some(BinaryInputSource {
                path: path.to_string_lossy().into_owned(),
                data: Rc::from(text.as_bytes()),
            }));
        }
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error)
                if missing_input(&error, &path)
                    || (lookup == BinaryLookup::LocalFile
                        && error.kind() == io::ErrorKind::NotADirectory) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        };
        if lookup != BinaryLookup::Resource && metadata.is_dir() {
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
            let limit = limit
                .unwrap_or(MAX_BINARY_INPUT_BYTES)
                .min(MAX_BINARY_INPUT_BYTES);
            if metadata.len() > limit as u64 {
                return Err(exceeds_limit());
            }
            let mut data = Vec::with_capacity(metadata.len() as usize + 1);
            fs::File::open(&path)
                .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut data))
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            if data.len() > limit {
                return Err(exceeds_limit());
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
    fn size_at_path(
        &self,
        InputPath { path, canonical }: InputPath,
    ) -> Result<Option<BinaryFileInfo>, String> {
        if let Some((path, text)) = self.input_overlay(&path, canonical) {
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
        let path = if self.lint_scope.is_some() {
            match fs::canonicalize(candidate) {
                Ok(path) => InputPath::canonical(path),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => {
                    return Err(format!("cannot resolve {}: {error}", candidate.display()));
                }
            }
        } else {
            let Some(path) = self.resolve_input(candidate)? else {
                return Ok(None);
            };
            path
        };
        self.text_at_path(path, allow_raw)
    }

    fn text_at_path(
        &mut self,
        InputPath { path, canonical }: InputPath,
        allow_raw: bool,
    ) -> Result<Option<InputSnapshot>, String> {
        if let Some((root, _)) = &self.lint_scope
            && !path.starts_with(root)
        {
            return Err("lint input outside project root".into());
        }
        if let Some((path, text)) = self.input_overlay(&path, canonical) {
            if !allow_raw && !text.is_utf8() {
                return Err(format!(
                    "cannot read {}: stream did not contain valid UTF-8",
                    path.display()
                ));
            }
            return Ok(Some(InputSnapshot {
                path: path.to_string_lossy().into_owned(),
                text: text.clone(),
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
            let text = if let Some((_, remaining)) = &mut self.lint_scope {
                if metadata.len() > *remaining {
                    return Err("lint input exceeds remaining source budget".into());
                }
                let mut text = String::new();
                let read = fs::File::open(&path)
                    .and_then(|file| file.take(*remaining + 1).read_to_string(&mut text))
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
                *remaining = remaining
                    .checked_sub(read as u64)
                    .ok_or("lint input exceeds remaining source budget")?;
                SourceText::utf8(text)
            } else if allow_raw {
                let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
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

    fn local_candidates(&self, parent: &str, requested: &Path) -> Vec<PathBuf> {
        let directory = Path::new(parent).parent().unwrap_or(Path::new("."));
        let mut candidates = std::iter::once(directory)
            .chain(self.roots.iter().map(PathBuf::as_path))
            .map(|base| lookup_path(base, requested))
            .collect::<Vec<_>>();
        // The main file's directory is also the first search root. Compare
        // exact spellings because a trailing separator can change a probe.
        candidates.dedup_by(|a, b| a.as_os_str() == b.as_os_str());
        candidates
    }

    fn lookup_source(
        &mut self,
        parent: &str,
        requested: &str,
        allow_raw: bool,
        kind: TreeInputKind,
    ) -> Result<Option<InputSnapshot>, String> {
        #[cfg(windows)]
        if self.lint_scope.is_some() && requested.split(['/', '\\']).any(reserved_device) {
            return Err("reserved device name in lint input".into());
        }
        if let Some(data) = null_device_input(requested)? {
            return Ok(Some(InputSnapshot {
                path: null_device_path().into(),
                text: SourceText::from_bytes(data)?,
            }));
        }
        let requested_name = requested;
        let candidates: Vec<Cow<'_, str>> = if kind == TreeInputKind::Text {
            tex_input_candidates(requested_name).collect()
        } else {
            vec![Cow::Borrowed(requested_name)]
        };
        let directory = Path::new(parent).parent().unwrap_or(Path::new("."));
        let mut bases = vec![directory.to_path_buf()];
        for root in &self.roots {
            if !bases.iter().any(|old| old.as_os_str() == root.as_os_str()) {
                bases.push(root.clone());
            }
        }
        for base in bases {
            for candidate in &candidates {
                let path = lookup_path(&base, Path::new(candidate.as_ref()));
                if let Some(source) = self.text_at(&path, allow_raw)? {
                    return Ok(Some(source));
                }
            }
        }
        for index in 0..self.texmf_trees.len() {
            if let Some(path) = self.texmf_trees[index].resolve(requested_name, kind)?
                && let Some(source) = self.text_at_path(InputPath::canonical(path), allow_raw)?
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
                path: null_device_path().into(),
                data: data.into(),
            }));
        }
        let requested_name = requested;
        let requested = Path::new(requested);
        for candidate in self.local_candidates(parent, requested) {
            if let Some(path) = self.resolve_input(&candidate)?
                && let Some(source) = self.binary_at_path(path, lookup, None)?
            {
                return Ok(Some(source));
            }
        }
        let kind = match lookup {
            BinaryLookup::Resource => texmf::metadata_kind(requested_name)
                .filter(|kind| matches!(kind, TreeInputKind::Tfm | TreeInputKind::Image)),
            BinaryLookup::File => texmf::metadata_kind(requested_name),
            BinaryLookup::LocalFile => None,
        };
        if let Some(kind) = kind {
            for index in 0..self.texmf_trees.len() {
                if let Some(path) = self.texmf_trees[index].resolve(requested_name, kind)?
                    && let Some(source) =
                        self.binary_at_path(InputPath::canonical(path), lookup, None)?
                {
                    return Ok(Some(source));
                }
            }
        }
        Ok(None)
    }
}
fn is_chapter_aux(root: Option<&Path>, path: &Path) -> bool {
    root.is_some_and(|root| path.starts_with(root) && path.extension().is_some_and(|s| s == "aux"))
}

impl InputProvider for LocalFiles {
    fn managed_output(&mut self, path: &str) -> Result<bool, String> {
        let path = stream_destination(Path::new(path))?;
        Ok(is_chapter_aux(self.intermediate_root.as_deref(), &path)
            || self
                .managed_outputs
                .iter()
                .chain(&self.initialization_outputs)
                .chain(&self.previous_outputs)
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
        let path = stream_destination(&lookup_path(
            Path::new(root).parent().unwrap_or(Path::new(".")),
            Path::new(requested),
        ))?;
        let path = self.overlay_source(&path).map_or(&path, |(key, _)| key);
        Ok(path.to_string_lossy().into_owned())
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
                path: null_device_path().into(),
                byte_len: data.len(),
            }));
        }
        let requested_name = requested;
        let requested = Path::new(requested);
        for candidate in self.local_candidates(parent, requested) {
            if let Some(path) = self.resolve_input(&candidate)?
                && let Some(info) = self.size_at_path(path)?
            {
                return Ok(Some(info));
            }
        }
        if let Some(kind) = texmf::metadata_kind(requested_name) {
            for tree in &self.texmf_trees {
                if let Some(path) = tree.resolve(requested_name, kind)?
                    && let Some(info) = self.size_at_path(InputPath::canonical(path))?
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
            .lookup_source(parent, requested, false, TreeInputKind::Text)?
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
        self.lookup_source(parent, requested, true, TreeInputKind::Text)
    }
    fn try_load_read_stream(
        &mut self,
        parent: &str,
        requested: &str,
    ) -> Result<Option<InputSnapshot>, String> {
        let kind = match texmf::metadata_kind(requested) {
            Some(TreeInputKind::Image) => TreeInputKind::Image,
            _ => TreeInputKind::Text,
        };
        self.lookup_source(parent, requested, true, kind)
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

struct InputPath {
    path: PathBuf,
    canonical: bool,
}

impl InputPath {
    fn unresolved(absolute: &Path) -> Self {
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
        Self {
            path: clean,
            canonical: false,
        }
    }

    fn canonical(path: PathBuf) -> Self {
        Self {
            path,
            canonical: true,
        }
    }
}

fn identity(path: &Path) -> Result<PathBuf, String> {
    resolve_identity(path).map(|input| input.path)
}

fn resolve_identity(path: &Path) -> Result<InputPath, String> {
    // GetFullPathNameW via std normalizes even absent ordinary destinations.
    // Explicit verbatim paths retain their exact suffixes and components.
    #[cfg(windows)]
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    #[cfg(not(windows))]
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    if let Ok(canonical) = fs::canonicalize(&absolute) {
        return Ok(InputPath::canonical(canonical));
    }
    #[cfg(windows)]
    return Ok(InputPath {
        path: absolute,
        canonical: false,
    });
    #[cfg(not(windows))]
    Ok(InputPath::unresolved(&absolute))
}
