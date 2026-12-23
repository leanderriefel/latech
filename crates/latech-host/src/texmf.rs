//! Explicit, immutable filename databases for the native LaTeX source profile.
//! This is a bounded search policy, not an implementation of kpathsea.
mod cache;

use crate::{missing_input, same_identity, watch::disk as fs};
use latech_core::tex_input_candidates;
use latech_pdf::IndexedPdfResource;
use std::{
    borrow::Cow,
    hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

const MAX_DATABASE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const MAX_DIRECTORIES: usize = 131_072;
const MAX_ENTRIES: usize = 1_000_000;
const MAX_NAME_CANDIDATES: usize = 64;
const HEADER: &str = "% ls-R -- filename database for kpathsea; do not change this line.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeInputKind {
    VirtualFont,
    BitmapFont,
    Text,
    Image,
    Tfm,
    Bib,
    Bst,
    PdftexMap,
    DvipsMap,
    Type1,
    Encoding,
    DvipsHeader,
}

impl From<IndexedPdfResource<'_>> for TreeInputKind {
    fn from(resource: IndexedPdfResource<'_>) -> Self {
        match resource {
            IndexedPdfResource::PdftexMap => Self::PdftexMap,
            IndexedPdfResource::DvipsMap => Self::DvipsMap,
            IndexedPdfResource::FontMetric(_) => Self::Tfm,
            IndexedPdfResource::VirtualFont(_) => Self::VirtualFont,
            IndexedPdfResource::BitmapFont(_) => Self::BitmapFont,
            IndexedPdfResource::FontProgram(_) => Self::Type1,
            IndexedPdfResource::Encoding(_) => Self::Encoding,
            IndexedPdfResource::DvipsHeader(_) => Self::DvipsHeader,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Namespace {
    VirtualFont,
    BitmapFont,
    Latex,
    Generic,
    Tfm,
    Bib,
    Bst,
    PdftexMap,
    DvipsMap,
    Type1,
    Encoding,
    DvipsHeader,
}

impl Namespace {
    fn indexes(self, name: &str) -> bool {
        match self {
            Self::Latex | Self::Generic | Self::Tfm | Self::Bib | Self::Bst => true,
            Self::PdftexMap => name == IndexedPdfResource::PdftexMap.filename(),
            Self::DvipsMap => name == IndexedPdfResource::DvipsMap.filename(),
            Self::VirtualFont => name.ends_with(".vf"),
            Self::BitmapFont => name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| pk_extension(ext)),
            Self::Type1 => name.ends_with(".pfb") || name.ends_with(".PFB"),
            Self::Encoding => name.ends_with(".enc"),
            Self::DvipsHeader => name.ends_with(".pro"),
        }
    }
}

struct Directory {
    path: String,
    namespace: Namespace,
}

// Store indexed basenames together. Hash chains use one-based entry numbers
// so zero denotes the end. The ls-R limits keep both indices and offsets in u32.
struct FileIndex {
    hash: RandomState,
    buckets: Vec<u32>,
    entries: Vec<FileEntry>,
    names: String,
    distinct: usize,
}

struct FileEntry {
    start: u32,
    end: u32,
    directory: u32,
    next: u32,
}

impl FileIndex {
    fn new(database_bytes: usize) -> Self {
        // Size the bucket array once. One bucket per 32 database bytes gives
        // close to one bucket per indexed name in a full TeX Live tree.
        let count = (database_bytes / 32).min(MAX_ENTRIES).next_power_of_two();
        Self {
            hash: RandomState::new(),
            buckets: vec![0; count],
            entries: Vec::new(),
            names: String::new(),
            distinct: 0,
        }
    }

    fn bucket(&self, name: &str) -> usize {
        self.hash.hash_one(name) as usize & (self.buckets.len() - 1)
    }

    fn candidates(&self, bucket: usize, name: &str) -> impl Iterator<Item = u32> {
        let mut current = self.buckets[bucket];
        std::iter::from_fn(move || {
            while current != 0 {
                let entry = &self.entries[current as usize - 1];
                current = entry.next;
                if &self.names[entry.start as usize..entry.end as usize] == name {
                    return Some(entry.directory);
                }
            }
            None
        })
    }

    fn insert(
        &mut self,
        name: &str,
        id: u32,
        directories: &[Directory],
    ) -> Result<(), &'static str> {
        let bucket = self.bucket(name);
        let mut count = 0;
        for old in self.candidates(bucket, name) {
            if directories[old as usize].path == directories[id as usize].path {
                return Ok(());
            }
            count += 1;
        }
        if count == MAX_NAME_CANDIDATES {
            return Err("indexed basename exceeds 64 directory candidates");
        }
        self.distinct += usize::from(count == 0);
        let start = self.names.len() as u32;
        self.names.push_str(name);
        self.entries.push(FileEntry {
            start,
            end: self.names.len() as u32,
            directory: id,
            next: self.buckets[bucket],
        });
        self.buckets[bucket] = self.entries.len() as u32;
        Ok(())
    }

    fn directories(&self, name: &str) -> impl Iterator<Item = u32> {
        // Reverse the chain to recover ls-R order for installation trees.
        let mut ids = [0; MAX_NAME_CANDIDATES];
        let mut count = 0;
        for id in self.candidates(self.bucket(name), name) {
            ids[count] = id;
            count += 1;
        }
        ids.into_iter().take(count).rev()
    }
}

/// A parsed `DIR/ls-R`, explicitly supplied by the caller. TeX source and font
/// metrics use their own namespaces, separate from the renderer's map, Type1,
/// bitmap, virtual font, encoding and dvips header requests. Names match exactly,
/// independent of host filesystem case folding.
///
/// Text and image searches prefer LaTeX over generic TeX. Standalone trees
/// reject distinct matches in the same namespace. Aliases count as one file.
/// Repeated trees are ordered by the host. Missing database entries are skipped,
/// and unlisted files are never discovered. No environment, configuration file,
/// process, network connection, or recursive directory walk is consulted.
pub struct TexLiveTree {
    root: PathBuf,
    directories: Box<[Directory]>,
    files: FileIndex,
    statistics: TexLiveTreeStatistics,
    ordered_tex_inputs: bool,
}

/// Database parsing work, rather than compiler or filesystem cache statistics.
#[derive(Debug, Clone, Copy)]
pub struct TexLiveTreeStatistics {
    pub database_bytes: usize,
    pub directory_sections: usize,
    pub listed_entries: usize,
    pub indexed_entries: usize,
    pub indexed_names: usize,
}

impl TexLiveTree {
    /// Parse one genuine ls-R database. The database and each subsequently
    /// selected file must resolve inside the canonical supplied directory.
    /// Parsing is bounded to 32 MiB, 131072 directory sections, one million
    /// entries, 4096-byte paths, and 64 candidates for an indexed basename.
    pub fn from_directory(directory: &Path) -> Result<Self, String> {
        Self::from_namespaces(directory, namespace, None)
    }

    /// Load a texmf-var or texmf-dist tree from a selected TeX Live installation.
    /// For text and images within each namespace, follow the database order
    /// used by Kpathsea for indexed TEXINPUTS. Font resources remain strict.
    pub fn from_installation_tree(directory: &Path) -> Result<Self, String> {
        let mut tree = Self::from_directory(directory)?;
        tree.ordered_tex_inputs = true;
        Ok(tree)
    }

    pub(crate) fn from_bibliography_directory(directory: &Path) -> Result<Self, String> {
        Self::from_namespaces(directory, bibliography_namespace, None)
    }

    /// Append the exact ls-R byte slice to the caller's format fingerprint.
    /// The resulting digest also identifies this database in the private cache.
    pub fn from_cached_directory(
        directory: &Path,
        ordered_tex_inputs: bool,
        cache_root: &Path,
        fingerprint: &mut DefaultHasher,
    ) -> Result<Self, String> {
        let mut tree =
            Self::from_namespaces(directory, namespace, Some((cache_root, fingerprint)))?;
        tree.ordered_tex_inputs = ordered_tex_inputs;
        Ok(tree)
    }

    fn from_namespaces(
        directory: &Path,
        namespace: fn(&str) -> Option<Namespace>,
        cache: Option<(&Path, &mut DefaultHasher)>,
    ) -> Result<Self, String> {
        let root = fs::canonicalize(directory)
            .map_err(|error| format!("cannot resolve TeX tree {}: {error}", directory.display()))?;
        if !root.is_dir() {
            return Err(format!("TeX tree is not a directory: {}", root.display()));
        }
        let database = fs::canonicalize(root.join("ls-R"))
            .map_err(|error| format!("cannot resolve {}/ls-R: {error}", root.display()))?;
        require_containment(&root, &database)?;
        let file = fs::File::open(&database)
            .map_err(|error| format!("cannot open {}: {error}", database.display()))?;
        let mut bytes = Vec::new();
        if let Ok(meta) = file.metadata() {
            let _ = bytes.try_reserve_exact(meta.len().min(MAX_DATABASE_BYTES) as usize + 1);
        }
        file.take(MAX_DATABASE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("cannot read {}: {error}", database.display()))?;
        if bytes.len() as u64 > MAX_DATABASE_BYTES {
            return Err("TeX tree ls-R exceeds 32 MiB".into());
        }
        let source = std::str::from_utf8(&bytes)
            .map_err(|error| format!("TeX tree ls-R is not UTF-8: {error}"))?;
        let mut lines = source.lines();
        if lines.next() != Some(HEADER) {
            return Err("TeX tree ls-R has no supported filename-database header".into());
        }
        let mut cache = cache.and_then(|(dir, fingerprint)| {
            bytes.hash(fingerprint);
            cache::Index::new(dir, &root, bytes.len(), fingerprint.finish())
        });
        if let Some(tree) = cache.as_ref().and_then(|index| index.load(&root, source)) {
            return Ok(tree);
        }
        let mut directories = Vec::new();
        let mut files = FileIndex::new(bytes.len());
        let mut current: Option<(&str, Option<u32>)> = None;
        let mut sections = 0;
        let mut entries = 0;
        for (index, line) in lines.enumerate() {
            let line_number = index + 2;
            let fail = |message| format!("TeX tree ls-R line {line_number}: {message}");
            if line.is_empty() {
                continue;
            }
            // Most rows are simple ASCII filenames. Validate those in one pass.
            let plain = plain_name(line);
            if line.len() > MAX_PATH_BYTES || (!plain && line.chars().any(char::is_control)) {
                return Err(fail("line is too long or contains a control character"));
            }
            if let Some(path) = line
                .strip_prefix("./")
                .and_then(|line| line.strip_suffix(':'))
                .or_else(|| (line == ".:").then_some(""))
            {
                if !path.is_empty() && !relative_path(path) {
                    return Err(fail("directory must contain only relative path components"));
                }
                sections += 1;
                if sections > MAX_DIRECTORIES {
                    return Err(fail("directory-section limit exceeded"));
                }
                let id = add_directory(&mut directories, path, namespace);
                if let Some(index) = &mut cache {
                    index.directory(line);
                }
                current = Some((path, id));
                continue;
            }
            if !plain && !component(line) {
                return Err(fail("filename must be a single relative path component"));
            }
            let Some((directory, id)) = current else {
                return Err(fail("filename appears before its directory section"));
            };
            if directory.len() + 1 + line.len() > MAX_PATH_BYTES {
                return Err(fail("combined filename exceeds 4096 bytes"));
            }
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err(fail("filename-entry limit exceeded"));
            }
            let indexed = id.filter(|&id| directories[id as usize].namespace.indexes(line));
            if let Some(index) = &mut cache {
                index.filename(line, indexed.is_some());
            }
            if let Some(id) = indexed {
                files.insert(line, id, &directories).map_err(fail)?;
            }
        }
        if sections == 0 {
            return Err("TeX tree ls-R contains no directory sections".into());
        }
        if let Some(index) = cache {
            index.save();
        }
        Ok(Self::parsed(
            root,
            directories,
            files,
            bytes.len(),
            sections,
            entries,
        ))
    }

    fn parsed(
        root: PathBuf,
        directories: Vec<Directory>,
        files: FileIndex,
        database_bytes: usize,
        sections: usize,
        entries: usize,
    ) -> Self {
        let statistics = TexLiveTreeStatistics {
            database_bytes,
            directory_sections: sections,
            listed_entries: entries,
            indexed_entries: files.entries.len(),
            indexed_names: files.distinct,
        };
        Self {
            root,
            directories: directories.into_boxed_slice(),
            files,
            statistics,
            ordered_tex_inputs: false,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn statistics(&self) -> TexLiveTreeStatistics {
        self.statistics
    }

    pub(crate) fn resolve(
        &self,
        requested: &str,
        kind: TreeInputKind,
    ) -> Result<Option<PathBuf>, String> {
        // Absolute paths and traversal remain direct caller-supplied local
        // paths. They cannot acquire an implicit tree-search interpretation.
        let requested = requested.replace('\\', "/");
        let requested = requested.strip_prefix("./").unwrap_or(&requested);
        if !relative_path(requested) || requested.len() > MAX_PATH_BYTES {
            return Ok(None);
        }
        let mut names: Vec<Cow<'_, str>> = if kind == TreeInputKind::Text {
            tex_input_candidates(requested).collect()
        } else {
            vec![Cow::Borrowed(requested)]
        };
        if kind == TreeInputKind::BitmapFont
            && let Some(alternative) = requested
                .strip_suffix("pk")
                .and_then(|name| name.rsplit_once('.'))
                .filter(|(_, dpi)| is_resolution(dpi))
                .map(|(stem, dpi)| format!("dpi{dpi}/{stem}.pk"))
        {
            names.push(Cow::Owned(alternative));
        }
        let namespaces: &[Namespace] = match kind {
            TreeInputKind::Text | TreeInputKind::Image => &[Namespace::Latex, Namespace::Generic],
            TreeInputKind::Tfm => &[Namespace::Tfm],
            TreeInputKind::VirtualFont => &[Namespace::VirtualFont],
            TreeInputKind::BitmapFont => &[Namespace::BitmapFont],
            TreeInputKind::Bib => &[Namespace::Bib],
            TreeInputKind::Bst => &[Namespace::Bst],
            TreeInputKind::PdftexMap => &[Namespace::PdftexMap],
            TreeInputKind::DvipsMap => &[Namespace::DvipsMap],
            TreeInputKind::Type1 => &[Namespace::Type1],
            TreeInputKind::Encoding => &[Namespace::Encoding],
            TreeInputKind::DvipsHeader => &[Namespace::DvipsHeader],
        };
        for &namespace in namespaces {
            for name in &names {
                let name = name.as_ref();
                if matches!(
                    kind,
                    TreeInputKind::Text | TreeInputKind::Image | TreeInputKind::Tfm
                ) && metadata_kind(name) != Some(kind)
                {
                    continue;
                }
                let basename = name.rsplit('/').next().unwrap_or(name);
                let mut matches = Vec::<PathBuf>::new();
                for id in self.files.directories(basename) {
                    let directory = &self.directories[id as usize];
                    if directory.namespace != namespace {
                        continue;
                    }
                    // A dpiNNN directory qualifies a bare .pk filename. Only
                    // the matching resolution request may use that entry.
                    if kind == TreeInputKind::BitmapFont
                        && name.ends_with(".pk")
                        && !name.contains('/')
                        && directory
                            .path
                            .rsplit_once("/dpi")
                            .is_some_and(|(_, dpi)| is_resolution(dpi))
                    {
                        continue;
                    }
                    let relative = format!("{}/{basename}", directory.path);
                    if name.contains('/')
                        && relative != name
                        && (name.starts_with("tex/")
                            || name.starts_with("fonts/")
                            || (matches!(kind, TreeInputKind::Bib | TreeInputKind::Bst)
                                && name.starts_with("bibtex/"))
                            || (kind == TreeInputKind::DvipsHeader && name.starts_with("dvips/"))
                            || !relative.ends_with(&format!("/{name}")))
                    {
                        continue;
                    }
                    let candidate = self.root.join(&relative);
                    let canonical = match fs::canonicalize(&candidate) {
                        Ok(path) => path,
                        Err(error)
                            if error.kind() == ErrorKind::NotADirectory
                                || missing_input(&error, &candidate) =>
                        {
                            continue;
                        }
                        Err(error) => {
                            return Err(format!(
                                "cannot resolve indexed TeX input {}: {error}",
                                candidate.display()
                            ));
                        }
                    };
                    require_containment(&self.root, &canonical)?;
                    let metadata = fs::metadata(&canonical).map_err(|error| {
                        format!(
                            "cannot inspect indexed TeX input {}: {error}",
                            canonical.display()
                        )
                    })?;
                    // ls-R lists subdirectories alongside files. They are not
                    // file candidates and must not hide a lower-ranked file.
                    if metadata.is_dir() {
                        continue;
                    }
                    if !metadata.is_file() {
                        return Err(format!(
                            "indexed TeX input is not a regular file: {}",
                            canonical.display()
                        ));
                    }
                    if self.ordered_tex_inputs
                        && matches!(kind, TreeInputKind::Text | TreeInputKind::Image)
                    {
                        return Ok(Some(canonical));
                    }
                    if !matches.iter().any(|old| same_identity(old, &canonical)) {
                        matches.push(canonical);
                    }
                }
                matches.sort();
                if matches.len() > 1 {
                    let paths = matches
                        .iter()
                        .take(8)
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let remedy = match kind {
                        TreeInputKind::Bib | TreeInputKind::Bst => {
                            "; use an explicit -I directory or tree-relative filename"
                        }
                        TreeInputKind::Text
                        | TreeInputKind::Image
                        | TreeInputKind::Tfm
                        | TreeInputKind::VirtualFont => {
                            ". Use an explicit -I directory or tree-relative filename"
                        }
                        TreeInputKind::BitmapFont => ". Supply an explicit --font-map binding",
                        TreeInputKind::PdftexMap | TreeInputKind::DvipsMap => {
                            ". Supply an explicit font map or a tree with one aggregate"
                        }
                        TreeInputKind::Type1 | TreeInputKind::Encoding => {
                            ". Supply an explicit font or encoding binding"
                        }
                        TreeInputKind::DvipsHeader => {
                            ". Supply an explicit PostScript header binding"
                        }
                    };
                    return Err(format!(
                        "ambiguous TeX tree input {name:?}: {} distinct files ({paths}){remedy}",
                        matches.len()
                    ));
                }
                if let Some(path) = matches.pop() {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }
}

fn add_directory(
    directories: &mut Vec<Directory>,
    path: &str,
    namespace: fn(&str) -> Option<Namespace>,
) -> Option<u32> {
    let namespace = namespace(path)?;
    let id = directories.len() as u32;
    directories.push(Directory {
        path: path.to_owned(),
        namespace,
    });
    Some(id)
}

fn plain_name(line: &str) -> bool {
    line.len() <= MAX_PATH_BYTES
        && !matches!(line, "." | "..")
        && line
            .bytes()
            .all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'/' | b'\\' | b':'))
}

fn component(value: &str) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && !value.contains(['/', '\\', ':'])
        && !value.chars().any(char::is_control)
}

fn relative_path(value: &str) -> bool {
    value.split('/').all(component)
}

fn namespace(path: &str) -> Option<Namespace> {
    [
        ("tex/latex", Namespace::Latex),
        ("tex/generic", Namespace::Generic),
        ("fonts/tfm", Namespace::Tfm),
        ("fonts/vf", Namespace::VirtualFont),
        ("fonts/pk", Namespace::BitmapFont),
        ("fonts/map/pdftex", Namespace::PdftexMap),
        ("fonts/map/dvips", Namespace::DvipsMap),
        ("fonts/type1", Namespace::Type1),
        ("fonts/enc", Namespace::Encoding),
        ("dvips", Namespace::DvipsHeader),
    ]
    .into_iter()
    .find_map(|(base, namespace)| {
        (path == base
            || path
                .strip_prefix(base)
                .is_some_and(|tail| tail.starts_with('/')))
        .then_some(namespace)
    })
}

fn bibliography_namespace(path: &str) -> Option<Namespace> {
    match path.strip_prefix("bibtex/")?.split('/').next()? {
        "bib" => Some(Namespace::Bib),
        "bst" => Some(Namespace::Bst),
        _ => None,
    }
}

fn require_containment(root: &Path, path: &Path) -> Result<(), String> {
    if path.starts_with(root) {
        Ok(())
    } else {
        Err(format!(
            "indexed TeX input escapes supplied tree {}: {}",
            root.display(),
            path.display()
        ))
    }
}

fn is_resolution(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn pk_extension(extension: &str) -> bool {
    extension == "pk" || extension.strip_suffix("pk").is_some_and(is_resolution)
}

/// Indexed file probes and reads share one extension policy. An image may
/// live beside package sources without becoming an executable TeX input.
pub(crate) fn metadata_kind(requested: &str) -> Option<TreeInputKind> {
    let extension = Path::new(requested)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        ext if pk_extension(ext) => None,
        "tfm" => (extension == "tfm").then_some(TreeInputKind::Tfm),
        "pdf" | "png" | "jpg" | "jpeg" => Some(TreeInputKind::Image),
        "vf" | "pfb" | "pfa" | "ttf" | "otf" | "woff" | "woff2" | "eps" | "ps" | "pro" | "svg"
        | "bmp" | "tif" | "tiff" | "gif" | "webp" | "avif" | "mps" | "dvi" | "xdv" => None,
        _ => Some(TreeInputKind::Text),
    }
}
