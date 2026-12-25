use std::{fs::File, io::Read, time::SystemTime};

use latech_host::bibtex::{self, EntryIndex, MAX_INPUT_BYTES};

use super::*;

const MAX_INDEXED_ENTRIES: usize = 200_000;
type CatalogSignature = Vec<(String, bool, u64)>;

#[derive(Default)]
pub(super) struct CrossDuplicates {
    pub(super) by_file: HashMap<String, Vec<CrossDuplicate>>,
}

pub(super) struct CrossDuplicate {
    pub(super) span: Span,
    pub(super) other: Definition,
}

#[derive(Default)]
pub(super) struct Databases {
    current: HashMap<String, Database>,
    previous: HashMap<String, Database>,
    bytes: usize,
    entries: usize,
    next_revision: u64,
    cross_cache: HashMap<CatalogSignature, Rc<CrossDuplicates>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Editor(u64),
    Disk(Option<DiskStamp>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DiskStamp {
    len: u64,
    modified: SystemTime,
}

impl DiskStamp {
    fn new(metadata: &fs::Metadata) -> Option<Self> {
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

/// Invalid UTF-8 bytes stay available to the byte-oriented index. Locations
/// require a UTF-8 client snapshot so their columns refer to the displayed text.
enum Contents {
    Text(Arc<str>, Vec<usize>),
    Bytes(Vec<u8>),
}

impl Contents {
    fn from_bytes(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => {
                let (lines, _) = line_starts(&text);
                Self::Text(text.into(), lines)
            }
            Err(error) => Self::Bytes(error.into_bytes()),
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text, _) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

pub(super) struct Database {
    origin: Origin,
    /// Unique to these contents for the lifetime of the server.
    revision: u64,
    /// A field edit can move definitions without changing key resolution.
    pub(super) keys_revision: u64,
    contents: Contents,
    pub(super) uri: String,
    pub(super) entries: Vec<Entry>,
    folded: KeyIndex,
    exact: KeyIndex,
    pub(super) diagnostics: Vec<bibtex::Diagnostic>,
    pub(super) complete: bool,
    pub(super) classic_duplicates: Vec<(usize, usize)>,
    pub(super) exact_duplicates: Vec<(usize, usize)>,
}

// The source index breaks ties in file order for duplicate diagnostics and
// for the bounded list of definitions returned by a citation request.
pub(super) struct KeyIndex(Vec<(String, usize)>);

impl KeyIndex {
    fn new(mut keys: Vec<(String, usize)>) -> Self {
        keys.sort_unstable();
        Self(keys)
    }

    fn lower_bound(&self, key: &str) -> &[(String, usize)] {
        &self.0[self.0.partition_point(|(name, _)| name.as_str() < key)..]
    }

    pub(super) fn matching<'a>(&'a self, key: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.lower_bound(key)
            .iter()
            .take_while(move |(name, _)| name == key)
            .map(|&(_, index)| index)
    }

    pub(super) fn prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.lower_bound(prefix)
            .iter()
            .take_while(move |(name, _)| name.starts_with(prefix))
            .map(|&(_, index)| index)
    }

    fn duplicates(&self) -> Vec<(usize, usize)> {
        self.0
            .chunk_by(|a, b| a.0 == b.0)
            .flat_map(|group| {
                let first = group[0].1;
                group[1..].iter().map(move |&(_, index)| (first, index))
            })
            .take(MAX_DIAGNOSTICS)
            .collect()
    }
}

pub(super) struct Entry {
    record: usize,
    pub(super) span: Span,
    title: Option<Span>,
    author: Option<Span>,
    issued: Option<Span>,
}

impl Entry {
    fn shift(&mut self, amount: usize) {
        self.record = self.record.wrapping_add(amount);
        let shift = |span: &mut Span| {
            span.start = span.start.wrapping_add(amount);
            span.end = span.end.wrapping_add(amount);
        };
        shift(&mut self.span);
        for span in [&mut self.title, &mut self.author, &mut self.issued]
            .into_iter()
            .flatten()
        {
            shift(span);
        }
    }
}

fn index(path: &Path, bytes: &[u8]) -> (Vec<Entry>, Vec<bibtex::Diagnostic>, bool) {
    let (indexed, fields) =
        EntryIndex::with_literal_fields(path, bytes, [b"title", b"author", b"year", b"date"]);
    let mut entries = Vec::with_capacity(indexed.entries.len());
    let mut complete = indexed.complete;
    for (entry, [title, author, year, date]) in indexed.entries.into_iter().zip(fields) {
        let span = entry.key_span;
        let Ok(key) = std::str::from_utf8(&bytes[span.start..span.end]) else {
            continue;
        };
        if key.len() > MAX_KEY_BYTES {
            complete = false;
            continue;
        }
        let record = bytes[..entry.kind_span.start]
            .iter()
            .rposition(|&b| b == b'@')
            .expect("record marker");
        entries.push(Entry {
            record,
            span,
            title,
            author,
            issued: year.or(date),
        });
    }
    (entries, indexed.diagnostics, complete)
}

impl Database {
    fn new(uri: String, path: &Path, contents: Contents, origin: Origin, revision: u64) -> Self {
        let bytes = contents.bytes();
        let (entries, diagnostics, complete) = index(path, bytes);
        let mut folded = Vec::with_capacity(entries.len());
        let mut exact = Vec::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            let span = entry.span;
            let key = std::str::from_utf8(&bytes[span.start..span.end]).expect("indexed UTF-8 key");
            folded.push((key.to_ascii_lowercase(), i));
            exact.push((key.to_owned(), i));
        }
        let folded = KeyIndex::new(folded);
        let exact = KeyIndex::new(exact);
        let classic_duplicates = folded.duplicates();
        let exact_duplicates = exact.duplicates();
        Self {
            origin,
            revision,
            keys_revision: revision,
            contents,
            uri,
            entries,
            folded,
            exact,
            diagnostics,
            complete,
            classic_duplicates,
            exact_duplicates,
        }
    }

    /// Reindex complete records around an editor change. A successful scan
    /// starts at a known record marker and can stop before another one only
    /// if whitespace separates it from any preceding @comment identifier.
    /// Errors, changed keys and large replacements rebuild the whole index.
    fn edit(&mut self, path: &Path, document: &Document) -> bool {
        if !self.complete {
            return false;
        }
        let (Origin::Editor(id), Contents::Text(old, _)) = (self.origin, &self.contents) else {
            return false;
        };
        let (prefix, suffix) = document
            .unchanged_edges(id, old, &|| false)
            .expect("uncancelled scan");
        let old = old.as_bytes();
        let new = document.text.as_bytes();
        let head = self
            .entries
            .partition_point(|entry| entry.span.end <= prefix)
            .checked_sub(1);
        let start = head.map_or(0, |i| self.entries[i].record);
        let first = head.unwrap_or(0);
        let tail = self
            .entries
            .partition_point(|entry| entry.record <= old.len() - suffix);
        let end = self
            .entries
            .get(tail)
            .map_or(old.len(), |entry| entry.record);
        let new_end = new.len() - (old.len() - end);
        if new_end - start > 64 * 1024
            || (new_end != new.len() && !matches!(new[new_end - 1], b' ' | b'\t' | b'\r' | b'\n'))
        {
            return false;
        }
        let (mut entries, _, complete) = index(path, &new[start..new_end]);
        if !complete || entries.len() != tail - first {
            return false;
        }
        for (entry, before) in entries.iter_mut().zip(&self.entries[first..tail]) {
            entry.shift(start);
            if new[entry.span.start..entry.span.end] != old[before.span.start..before.span.end] {
                return false;
            }
        }
        let shift = new.len().wrapping_sub(old.len());
        if shift != 0 {
            for entry in &mut self.entries[tail..] {
                entry.shift(shift);
            }
        }
        self.entries.splice(first..tail, entries);
        self.origin = Origin::Editor(document.id);
        self.contents = Contents::Text(Arc::clone(&document.text), document.line_starts.clone());
        true
    }

    pub(super) fn keys(&self, classic: bool) -> &KeyIndex {
        if classic { &self.folded } else { &self.exact }
    }

    pub(super) fn spelling(&self, span: Span) -> &str {
        std::str::from_utf8(&self.contents.bytes()[span.start..span.end])
            .expect("indexed UTF-8 key")
    }

    pub(super) fn range(&self, span: Span) -> Option<Range> {
        match &self.contents {
            Contents::Text(text, lines) => source_range(text, lines, span),
            Contents::Bytes(_) => None,
        }
    }

    pub(super) fn entry_at(&self, position: Position) -> Option<&Entry> {
        let Contents::Text(text, lines) = &self.contents else {
            return None;
        };
        let start = *lines.get(position.line as usize)?;
        let offset = utf16_line_offset(text, start, position.character)?;
        let i = self
            .entries
            .partition_point(|entry| entry.span.end <= offset);
        self.entries
            .get(i)
            .filter(|entry| entry.span.start <= offset)
    }

    pub(super) fn entry(&self, span: Span) -> Option<&Entry> {
        let i = self
            .entries
            .partition_point(|entry| entry.span.start < span.start);
        self.entries.get(i).filter(|entry| entry.span == span)
    }

    pub(super) fn summary(&self, span: Span, separator: &str) -> Option<String> {
        let entry = self.entry(span)?;
        let Contents::Text(text, _) = &self.contents else {
            return None;
        };
        let field = |span: Option<Span>, limit: usize| {
            let span = span?;
            compact_field(text.get(span.start..span.end)?, limit)
        };
        let title = field(entry.title, 240);
        let author = field(entry.author, 160);
        let issued = field(entry.issued, 32);
        let byline = author
            .into_iter()
            .chain(issued)
            .collect::<Vec<_>>()
            .join(" · ");
        let mut lines = title.into_iter().collect::<Vec<_>>();
        if !byline.is_empty() {
            lines.push(byline);
        }
        (!lines.is_empty()).then(|| lines.join(separator))
    }

    pub(super) fn preview(&self, span: Span) -> Option<String> {
        let summary = self.summary(span, "\n")?;
        let filename = self.uri.rsplit('/').next()?;
        Some(format!("{summary}\n\n{} · {filename}", self.spelling(span)))
    }
}

// Keep author lists and long titles within a small plain-text hover.
fn compact_field(value: &str, limit: usize) -> Option<String> {
    let mut text = String::new();
    let mut space = false;
    for (index, ch) in value.chars().enumerate() {
        if index == limit {
            if !text.is_empty() {
                text.push('…');
            }
            break;
        }
        if ch.is_whitespace() || ch.is_control() {
            space = !text.is_empty();
        } else {
            if space {
                text.push(' ');
            }
            space = false;
            text.push(ch);
        }
    }
    (!text.is_empty()).then_some(text)
}

impl Databases {
    pub(super) fn begin(&mut self) {
        self.previous = std::mem::take(&mut self.current);
        self.bytes = 0;
        self.entries = 0;
    }

    pub(super) fn finish(&mut self) {
        self.previous.clear();
        self.cross_cache
            .retain(|_, group| Rc::strong_count(group) > 1);
    }

    pub(super) fn invalidate_disk(&mut self) {
        self.current
            .retain(|_, database| matches!(database.origin, Origin::Editor(_)));
    }

    pub(super) fn invalidate_paths(&mut self, paths: &HashSet<String>) {
        self.current.retain(|identity, database| {
            matches!(database.origin, Origin::Editor(_)) || !paths.contains(identity)
        });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.current.is_empty()
    }

    pub(super) fn get(&self, identity: &str) -> Option<&Database> {
        self.current.get(identity)
    }

    pub(super) fn cross_duplicates(
        &mut self,
        files: &BTreeMap<String, bool>,
    ) -> Rc<CrossDuplicates> {
        if files.len() < 2 {
            return Rc::default();
        }
        let signature = files
            .iter()
            .filter_map(|(uri, classic)| {
                Some((uri.clone(), *classic, self.current.get(uri)?.revision))
            })
            .collect::<CatalogSignature>();
        if let Some(cached) = self.cross_cache.get(&signature) {
            return Rc::clone(cached);
        }
        let mut duplicates = CrossDuplicates::default();
        for (uri, classic) in files {
            let Some(database) = self
                .current
                .get(uri)
                .filter(|database| matches!(database.origin, Origin::Editor(_)))
            else {
                continue;
            };
            let mut found = Vec::new();
            for entry in &database.entries {
                let spelling = database.spelling(entry.span);
                let key = spelling.to_ascii_lowercase();
                let other = files
                    .iter()
                    .filter(|(candidate, _)| *candidate != uri)
                    .find_map(|(candidate, candidate_classic)| {
                        let database = self.current.get(candidate)?;
                        let fold = *classic || *candidate_classic;
                        let key = if fold { &key } else { spelling };
                        let first = database.keys(fold).matching(key).next()?;
                        let matching = &database.entries[first];
                        Some(Definition::Database(candidate.clone(), matching.span))
                    });
                if let Some(other) = other {
                    found.push(CrossDuplicate {
                        span: entry.span,
                        other,
                    });
                    if found.len() == MAX_DIAGNOSTICS {
                        break;
                    }
                }
            }
            if !found.is_empty() {
                duplicates.by_file.insert(uri.clone(), found);
            }
        }
        let duplicates = Rc::new(duplicates);
        self.cross_cache.insert(signature, Rc::clone(&duplicates));
        duplicates
    }

    pub(super) fn load(
        &mut self,
        identity: &str,
        uri: &str,
        path: &Path,
        document: Option<&Document>,
    ) -> Result<&Database, String> {
        if self.current.contains_key(identity) {
            return Ok(&self.current[identity]);
        }
        if self.current.len() >= MAX_FILES {
            return Err("open bibliography index reached its file limit".into());
        }
        let max_bytes = MAX_OPEN_BYTES
            .saturating_sub(self.bytes)
            .min(MAX_INPUT_BYTES);
        let previous = self.previous.remove(identity);
        let mut next_revision = || {
            self.next_revision = self
                .next_revision
                .checked_add(1)
                .expect("bibliography revision exhausted");
            self.next_revision
        };
        let mut database = if let Some(document) = document {
            if document.text.len() > max_bytes {
                return Err("bibliography snapshot exceeds the editor byte limit".into());
            }
            let previous = previous.filter(|snapshot| matches!(snapshot.origin, Origin::Editor(_)));
            match previous {
                Some(snapshot) if matches!(&snapshot.contents, Contents::Text(text, _) if Arc::ptr_eq(text, &document.text)) => {
                    snapshot
                }
                previous => {
                    let revision = next_revision();
                    let edited = previous.and_then(|mut snapshot| {
                        snapshot.revision = revision;
                        snapshot.edit(path, document).then_some(snapshot)
                    });
                    edited.unwrap_or_else(|| {
                        Database::new(
                            uri.to_owned(),
                            path,
                            Contents::Text(
                                Arc::clone(&document.text),
                                document.line_starts.clone(),
                            ),
                            Origin::Editor(document.id),
                            revision,
                        )
                    })
                }
            }
        } else {
            let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
            if !metadata.is_file() || metadata.len() > max_bytes as u64 {
                return Err(
                    "bibliography snapshot is not a regular file within the editor byte limit"
                        .into(),
                );
            }
            let stamp = DiskStamp::new(&metadata);
            if let Some(snapshot) = previous
                .filter(|snapshot| stamp.is_some() && snapshot.origin == Origin::Disk(stamp))
            {
                snapshot
            } else {
                let file = File::open(path).map_err(|error| error.to_string())?;
                let mut bytes = Vec::new();
                (&file)
                    .take(max_bytes as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
                if bytes.len() > max_bytes {
                    return Err("bibliography snapshot exceeds the editor byte limit".into());
                }
                let observed = file.metadata().ok().as_ref().and_then(DiskStamp::new);
                let version = (stamp == observed).then_some(stamp).flatten();
                Database::new(
                    uri.to_owned(),
                    path,
                    Contents::from_bytes(bytes),
                    Origin::Disk(version),
                    next_revision(),
                )
            }
        };
        if database.entries.len() > MAX_INDEXED_ENTRIES - self.entries {
            return Err("open bibliography index reached its citation entry limit".into());
        }
        database.uri = uri.to_owned();
        self.bytes += database.contents.bytes().len();
        self.entries += database.entries.len();
        self.current.insert(identity.to_owned(), database);
        Ok(&self.current[identity])
    }
}
