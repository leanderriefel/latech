use super::*;
use latech_host::bibtex::index_entries;
use std::{collections::BTreeSet, io::Read};

const MAX_RESULTS: usize = 256;
const MAX_ENTRIES: usize = 16_384;
const MAX_DEPTH: usize = 32;
const MAX_FILES: usize = 1024;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_DISK_BYTES: usize = 16 * MAX_FILE_BYTES;
const MAX_SYMBOLS: usize = 65_536;
const MAX_NAME_BYTES: usize = 16 * MAX_FILE_BYTES;
const MAX_RAW_TOKENS: usize = 262_144;
const MAX_GROUP_BYTES: usize = 16 * MAX_FILE_BYTES;
const RANGE_CHUNK_BYTES: usize = 16 * 1024;

struct Symbol {
    folded: String,
    span: Span,
    kind: u8,
    range: Range,
}

#[derive(Clone)]
struct IndexedFile {
    uri: String,
    text: Arc<str>,
    source: std::mem::Discriminant<Source>,
    disk_stamp: Option<DiskStamp>,
    settled: bool,
    symbols: Arc<[Symbol]>,
    name_bytes: usize,
    incomplete: bool,
}

impl IndexedFile {
    fn new(
        uri: String,
        text: Arc<str>,
        source: &Source,
        declarations: &Declarations,
        search: &Search,
    ) -> Option<Self> {
        let mut incomplete = declarations.incomplete;
        let mut symbols = Vec::new();
        let mut endpoints = Vec::new();
        let mut name_bytes = 0;
        for &(kind, span) in &declarations.spans {
            if search.cancelled() {
                return None;
            }
            let Some(name) = text.get(span.start..span.end) else {
                incomplete = true;
                continue;
            };
            if name.len() > MAX_NAME || name_bytes + name.len() > MAX_NAME_BYTES {
                incomplete = true;
                continue;
            }
            if name.is_empty() {
                continue;
            }
            name_bytes += name.len();
            endpoints.push((span.start, symbols.len(), false));
            endpoints.push((span.end, symbols.len(), true));
            symbols.push(Symbol {
                folded: name.to_lowercase(),
                span,
                kind,
                range: Range::default(),
            });
        }
        // Titles may contain other symbols. Visit both ends in source order so a
        // long line with many definitions is decoded only once.
        endpoints.sort_unstable();
        let mut previous = 0;
        let mut position = Position::default();
        for (offset, index, end) in endpoints {
            while previous < offset {
                if search.cancelled() {
                    return None;
                }
                let next = text.floor_char_boundary(offset.min(previous + RANGE_CHUNK_BYTES));
                for (relative, ch) in text[previous..next].char_indices() {
                    if relative & 0x3ff == 0 && search.cancelled() {
                        return None;
                    }
                    if ch == '\n'
                        || (ch == '\r'
                            && text.as_bytes().get(previous + relative + 1) != Some(&b'\n'))
                    {
                        position.line += 1;
                        position.character = 0;
                    } else {
                        position.character += ch.len_utf16() as u32;
                    }
                }
                previous = next;
            }
            let range = &mut symbols[index].range;
            if end {
                range.end = position;
            } else {
                range.start = position;
            }
        }
        Some(Self {
            uri,
            text,
            source: std::mem::discriminant(source),
            disk_stamp: None,
            settled: false,
            symbols: symbols.into(),
            name_bytes,
            incomplete,
        })
    }
}

#[derive(Default)]
pub(super) struct Index {
    files: HashMap<String, IndexedFile>,
}

impl Index {
    pub(super) fn search(&mut self, search: &Search) -> (Value, Option<&'static str>) {
        let mut scan = Scan {
            previous: &self.files,
            current: HashMap::new(),
            search,
            now: SystemTime::now(),
            incomplete: search.folders.incomplete,
            entries: MAX_ENTRIES,
            files: MAX_FILES,
            bytes: MAX_DISK_BYTES,
            symbols: MAX_SYMBOLS,
            names: MAX_NAME_BYTES,
        };
        for (key, overlay) in &search.overlays {
            if scan.stopped() {
                break;
            }
            scan.add(
                key.clone(),
                overlay.uri.clone(),
                Arc::clone(&overlay.text),
                &overlay.source,
                None,
                false,
            );
        }
        for path in search.folders.roots.values() {
            if scan.stopped() {
                break;
            }
            if local_directory(path) {
                scan.walk(path, 0);
            } else {
                scan.incomplete = true;
            }
        }
        if search.cancelled() {
            return (Value::Null, None);
        }
        let incomplete = scan.incomplete;
        self.files = scan.current;

        let mut hits = BTreeSet::new();
        let mut truncated = false;
        for file in self.files.values() {
            for symbol in file.symbols.iter() {
                if search.cancelled() {
                    return (Value::Null, None);
                }
                if symbol.folded.contains(&search.query) {
                    let range = symbol.range;
                    let name = &file.text[symbol.span.start..symbol.span.end];
                    hits.insert((
                        &symbol.folded,
                        &file.uri,
                        range.start,
                        range.end,
                        name,
                        symbol.kind,
                    ));
                    if hits.len() > MAX_RESULTS {
                        hits.pop_last();
                        truncated = true;
                    }
                }
            }
        }
        let results = hits.into_iter().map(|(_, uri, start, end, name, kind)| {
            json!({"name": name, "kind": kind, "location": {"uri": uri, "range": Range::new(start, end)}})
        }).collect();
        let warning = if incomplete {
            Some(
                "Workspace symbol index is incomplete. Some files, folders or symbols were unavailable or exceeded limits. Search returns at most 256 matches.",
            )
        } else if truncated {
            Some(
                "Workspace symbol search returned the first 256 matches. Narrow the query for more specific results.",
            )
        } else {
            None
        };
        (Value::Array(results), warning)
    }
}

struct Scan<'a> {
    previous: &'a HashMap<String, IndexedFile>,
    current: HashMap<String, IndexedFile>,
    search: &'a Search,
    now: SystemTime,
    incomplete: bool,
    entries: usize,
    files: usize,
    bytes: usize,
    symbols: usize,
    names: usize,
}

impl Scan<'_> {
    fn stopped(&mut self) -> bool {
        if self.symbols == 0 || self.names == 0 {
            self.incomplete = true;
            return true;
        }
        self.search.cancelled()
    }

    fn insert_indexed(&mut self, key: String, file: IndexedFile) {
        if file.symbols.len() > self.symbols || file.name_bytes > self.names {
            self.incomplete = true;
            self.symbols = 0;
            return;
        }
        self.symbols -= file.symbols.len();
        self.names -= file.name_bytes;
        self.incomplete |= file.incomplete;
        self.current.insert(key, file);
    }

    fn add(
        &mut self,
        key: String,
        uri: String,
        text: Arc<str>,
        source: &Source,
        disk_stamp: Option<DiskStamp>,
        settled: bool,
    ) {
        if self.search.cancelled() {
            return;
        }
        let file = if let Some(file) = self.previous.get(&key).filter(|file| {
            file.source == std::mem::discriminant(source)
                && (Arc::ptr_eq(&file.text, &text) || file.text == text)
        }) {
            IndexedFile {
                uri,
                disk_stamp,
                settled,
                ..file.clone()
            }
        } else {
            let declarations = match source {
                Source::OpenTex(tex) => tex.as_ref(),
                Source::Bibliography => {
                    let bib = index_entries(Path::new(&uri), text.as_bytes());
                    &Declarations::collect(
                        bib.entries.iter().map(|entry| (20, entry.key_span)),
                        !bib.complete,
                    )
                }
                Source::DiskTex if within_parse_limits(&text, self.search) => {
                    let syntax = parse(&text);
                    if self.search.cancelled() {
                        return;
                    }
                    &Declarations::tex(&text, &syntax, &syntax.citation_syntax(&text))
                }
                Source::DiskTex => {
                    self.incomplete = true;
                    return;
                }
            };
            let Some(mut file) = IndexedFile::new(uri, text, source, declarations, self.search)
            else {
                return;
            };
            file.disk_stamp = disk_stamp;
            file.settled = settled;
            file
        };
        self.insert_indexed(key, file);
    }

    fn walk(&mut self, dir: &Path, depth: usize) {
        if depth > MAX_DEPTH || self.entries == 0 {
            self.incomplete = true;
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            self.incomplete = true;
            return;
        };
        let mut names = Vec::new();
        for entry in entries {
            if self.search.cancelled() {
                return;
            }
            if self.entries == 0 {
                self.incomplete = true;
                return;
            }
            self.entries -= 1;
            match entry {
                Ok(entry) => names.push(entry.file_name()),
                Err(_) => self.incomplete = true,
            }
        }
        names.sort_unstable();
        for name in names {
            if self.stopped() {
                break;
            }
            let path = dir.join(name);
            if path.to_str().is_none_or(|path| path.len() > MAX_URI) {
                self.incomplete = true;
                continue;
            }
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                self.incomplete = true;
                continue;
            };
            if link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                if !matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some(".git" | ".hg" | ".svn" | "target" | "node_modules")
                ) && !self.search.folders.roots.contains_key(&identity(&path))
                {
                    self.walk(&path, depth + 1);
                }
            } else if metadata.is_file() {
                self.visit(&path, &metadata);
            }
        }
    }

    fn visit(&mut self, path: &Path, metadata: &fs::Metadata) {
        let Some(extension) = path.extension().and_then(|e| e.to_str()) else {
            return;
        };
        let source = match extension.to_ascii_lowercase().as_str() {
            "tex" | "ltx" | "sty" | "cls" => Source::DiskTex,
            "bib" => Source::Bibliography,
            _ => return,
        };
        let key = identity(path);
        if self.current.contains_key(&key) || self.search.overlays.contains_key(&key) {
            return;
        }
        let uri = output_uri(path);
        let length = metadata.len();
        if self.files == 0 || uri.len() > MAX_URI || length > MAX_FILE_BYTES.min(self.bytes) as u64
        {
            self.incomplete = true;
            return;
        }
        self.files -= 1;
        self.bytes -= length as usize;
        let stamp = DiskStamp::new(metadata);
        if let Some(file) = self.previous.get(&key).filter(|file| {
            file.source == std::mem::discriminant(&source)
                && file.settled
                && stamp.is_some()
                && file.disk_stamp == stamp
        }) {
            self.insert_indexed(
                key,
                IndexedFile {
                    uri,
                    ..file.clone()
                },
            );
            return;
        }
        let Ok(file) = fs::File::open(path) else {
            self.incomplete = true;
            return;
        };
        let mut text = String::new();
        let read = (&file).take(length + 1).read_to_string(&mut text);
        if read.is_err() || text.len() as u64 != length {
            self.incomplete = true;
            return;
        }
        let after = file.metadata().ok().as_ref().and_then(DiskStamp::new);
        let verified = (stamp == after).then_some(stamp).flatten();
        let settled = verified.is_some_and(|s| s.is_settled(self.now));
        self.add(key, uri, text.into(), &source, verified, settled);
    }
}

fn within_parse_limits(text: &str, search: &Search) -> bool {
    // A nested heading can copy the same source into many enclosing titles.
    let mut group_bytes = MAX_GROUP_BYTES;
    let mut depth = 0usize;
    for (index, token) in latech_core::Lexer::new(text).enumerate() {
        let length = token.span.end - token.span.start;
        if index >= MAX_RAW_TOKENS
            || length.saturating_mul(depth) > group_bytes
            || search.cancelled()
        {
            return false;
        }
        group_bytes -= length * depth;
        match token.kind {
            TokenKind::OpenBrace => depth += 1,
            TokenKind::CloseBrace => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    !search.cancelled()
}

fn local_directory(path: &Path) -> bool {
    let parts: Vec<_> = path.ancestors().collect();
    parts
        .into_iter()
        .rev()
        .all(|part| fs::symlink_metadata(part).is_ok_and(|meta| meta.is_dir() && !link(&meta)))
}

fn link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}
