use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
};

use latech_core::{BibliographyKind, CitationSlotKind};
use latech_host::{
    LocalFiles, TexLiveTree,
    bibtex::{BibliographyLookup, DatabaseName},
};

use super::*;

mod database;
mod requests;
use database::{CrossDuplicates, Databases};
use requests::{completion_slot, literal_site};

const MAX_KEY_BYTES: usize = 1024;
const MAX_COMPLETION_CANDIDATES: usize = 1024;
const MAX_REFERENCES: usize = 256;
const MAX_DIAGNOSTICS: usize = 128;
const MAX_RELATED: usize = 8;
const MAX_SCOPE_DECLARATIONS: usize = 16_384;

pub(crate) fn is_bibliography(uri: &Uri, language: &str) -> bool {
    matches!(language, "bibtex" | "bib")
        || file_uri_path(uri.as_str()).is_ok_and(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bib"))
        })
}

#[derive(Default)]
pub(super) struct Bibliographies {
    settings: Settings,
    explicit_root: Option<ExplicitRoot>,
    sources: HashMap<String, Rc<Source>>,
    databases: Databases,
    database_errors: HashMap<String, String>,
    roots: Vec<Catalog>,
    memberships: HashMap<String, Vec<usize>>,
    previous_memberships: HashMap<String, Vec<usize>>,
    checked: RefCell<HashMap<String, Checked>>,
}

/// Keys of one source that its only database resolved without an issue.
struct Checked {
    database: CheckedDatabase,
    source: Rc<Source>,
    keys: Vec<Span>,
    clean: Vec<bool>,
}

/// Everything besides its spelling that decides whether a key has an issue.
#[derive(PartialEq, Eq)]
struct CheckedDatabase {
    revision: u64,
    classic: bool,
    reports_missing: bool,
}

impl Checked {
    /// Pair equal spellings from both ends, so an inserted or removed key only
    /// loses the results between the first and last difference.
    fn reuse(&self, source: &Rc<Source>, keys: &[Span]) -> Vec<bool> {
        if Rc::ptr_eq(&self.source, source) {
            return self.clean.clone();
        }
        let same = |(old, new): &(&Span, &Span)| self.source.slice(**old) == source.slice(**new);
        let head = self.keys.iter().zip(keys).take_while(same).count();
        let tail = (self.keys[head..].iter().rev())
            .zip(keys[head..].iter().rev())
            .take_while(same)
            .count();
        let mut clean = Vec::with_capacity(keys.len());
        clean.extend_from_slice(&self.clean[..head]);
        clean.resize(keys.len() - tail, false);
        clean.extend_from_slice(&self.clean[self.clean.len() - tail..]);
        clean
    }
}

#[derive(Default)]
struct Settings {
    includes: Vec<PathBuf>,
    trees: Vec<PathBuf>,
    lookup: BibliographyLookup,
}

struct ExplicitRoot {
    uri: String,
    includes: Vec<PathBuf>,
    tree_paths: Vec<PathBuf>,
    trees: Vec<Rc<TexLiveTree>>,
}

impl ExplicitRoot {
    fn reload(&mut self) {
        self.trees = self
            .tree_paths
            .iter()
            .filter_map(|path| TexLiveTree::from_directory(path).ok().map(Rc::new))
            .collect();
    }
}

struct Source {
    text: Arc<str>,
    lines: Vec<usize>,
    analysis: CitationSyntax,
    dependencies: Vec<Dependency>,
    incomplete: bool,
}

impl Source {
    fn new(document: &Document, cached: Option<&SourceAnalysis>) -> Self {
        let (dependencies, gap) = cached
            .map(|analysis| (analysis.dependencies.clone(), analysis.gap))
            .unwrap_or_else(|| {
                let (dependencies, gap, _) = literal_dependencies(document);
                (dependencies, gap)
            });
        Self {
            text: Arc::clone(&document.text),
            lines: document.line_starts.clone(),
            analysis: document.citations().clone(),
            dependencies,
            incomplete: gap.is_some(),
        }
    }

    fn slice(&self, span: Span) -> &str {
        &self.text[span.start..span.end]
    }

    fn range(&self, span: Span) -> Option<Range> {
        source_range(&self.text, &self.lines, span)
    }

    fn offset(&self, position: Position) -> Option<usize> {
        utf16_line_offset(
            &self.text,
            *self.lines.get(position.line as usize)?,
            position.character,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
enum Definition {
    Inline(String, Span),
    Database(String, Span),
}

struct Resource {
    span: Span,
    target: Result<String, String>,
}

#[derive(Default)]
struct Catalog {
    document_uris: Vec<String>,
    databases: BTreeMap<String, bool>,
    inline: BTreeMap<String, Vec<Definition>>,
    generated: BTreeMap<String, Vec<Definition>>,
    resources: HashMap<String, Vec<Resource>>,
    cross_duplicates: Rc<CrossDuplicates>,
    complete: bool,
    limited: bool,
}

impl Catalog {
    fn applies(&self) -> bool {
        !self.resources.is_empty() || !self.inline.is_empty() || !self.generated.is_empty()
    }

    fn definitions(&self, key: &str, databases: &Databases) -> Vec<Definition> {
        let folded = key.to_ascii_lowercase();
        let mut found = self
            .inline
            .get(key)
            .into_iter()
            .flatten()
            .take(MAX_RELATED)
            .cloned()
            .collect::<Vec<_>>();
        for (uri, classic) in &self.databases {
            let Some(database) = databases.get(uri) else {
                continue;
            };
            let lookup = if *classic { folded.as_str() } else { key };
            for index in database.keys(*classic).matching(lookup) {
                if found.len() == MAX_RELATED {
                    return found;
                }
                found.push(Definition::Database(
                    uri.clone(),
                    database.entries[index].span,
                ));
            }
        }
        if found.is_empty() {
            found.extend(
                self.generated
                    .get(key)
                    .into_iter()
                    .flatten()
                    .take(MAX_RELATED)
                    .cloned(),
            );
        }
        found
    }

    fn reserve_declaration(&mut self, count: &mut usize) -> bool {
        if *count == MAX_SCOPE_DECLARATIONS {
            self.complete = false;
            self.limited = true;
            return false;
        }
        *count += 1;
        true
    }
}

enum Binding {
    Unique(Definition),
    Missing,
    Unknown,
    Ambiguous(Vec<Definition>),
}

fn relevant(syntax: &CitationSyntax) -> bool {
    syntax.uncertain
        || !syntax.bibliographies.is_empty()
        || !syntax.bibitems.is_empty()
        || !syntax.citations.is_empty()
}

impl Project {
    pub(crate) fn set_citation_root(&mut self, params: &Value) {
        self.citations.explicit_root = latech_settings(params)
            .and_then(|settings| settings.get("sourceDiagnostics"))
            .and_then(|settings| {
                let uri = key(settings.get("rootUri")?.as_str()?);
                let mut bytes = 0;
                let includes =
                    source_profile::paths(settings.get("includeDirectories"), 64, true, &mut bytes)
                        .ok()?;
                let tree_paths =
                    source_profile::paths(settings.get("texmfTrees"), 16, true, &mut bytes).ok()?;
                let mut root = ExplicitRoot {
                    uri,
                    includes,
                    tree_paths,
                    trees: Vec::new(),
                };
                root.reload();
                Some(root)
            });
    }

    pub(crate) fn configure_bibliography(&mut self, params: &Value) -> Result<bool, String> {
        let Some(settings) = latech_settings(params).and_then(|value| value.get("bibliography"))
        else {
            return Ok(false);
        };
        if settings.is_null() {
            self.citations.settings = Settings::default();
            self.citations.databases.invalidate_disk();
            return Ok(true);
        }
        let object = settings
            .as_object()
            .ok_or("bibliography must be an object or null")?;
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "includeDirectories" | "texmfTrees"))
        {
            return Err("unknown bibliography setting".into());
        }
        let mut bytes = 0;
        let includes =
            source_profile::paths(settings.get("includeDirectories"), 64, true, &mut bytes)?;
        let trees = source_profile::paths(settings.get("texmfTrees"), 16, true, &mut bytes)?;
        let lookup =
            BibliographyLookup::new(&includes, &trees).map_err(|error| error.to_string())?;
        self.citations.settings = Settings {
            includes,
            trees,
            lookup,
        };
        self.citations.databases.invalidate_disk();
        Ok(true)
    }

    pub(crate) fn watch_bibliography(&mut self, params: &Value) {
        let changes = params
            .get("changes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|event| file_uri_path(event.get("uri")?.as_str()?).ok())
            .collect::<Vec<_>>();
        let changed_files = changes.iter().map(|path| file_identity(path)).collect();
        self.citations.databases.invalidate_paths(&changed_files);
        if let Some(root) = &mut self.citations.explicit_root
            && changes.iter().any(|path| {
                root.tree_paths
                    .iter()
                    .any(|tree| same_path(path, &tree.join("ls-R")))
            })
        {
            root.reload();
        }
        let settings = &mut self.citations.settings;
        let indexes_changed = changes.iter().any(|path| {
            settings
                .trees
                .iter()
                .any(|tree| same_path(path, &tree.join("ls-R")))
        });
        if indexes_changed {
            match BibliographyLookup::new(&settings.includes, &settings.trees) {
                Ok(lookup) => settings.lookup = lookup,
                Err(error) => {
                    // A stale index must not keep selecting old database paths.
                    settings.lookup =
                        BibliographyLookup::new(&settings.includes, &[]).unwrap_or_default();
                    eprintln!("latech-lsp: could not refresh bibliography indexes: {error}");
                }
            }
        }
    }

    pub(crate) fn refresh_citations(&mut self, open: &HashMap<String, Document>) {
        let mut bibliography = std::mem::take(&mut self.citations);
        bibliography.refresh(self, open);
        self.citations = bibliography;
    }

    pub(crate) fn citation_related(&self, left: &str, right: &str) -> bool {
        if self.citations.memberships.is_empty() && self.citations.previous_memberships.is_empty() {
            return false;
        }
        let left = self.citations.identity(left);
        let right = self.citations.identity(right);
        [
            &self.citations.memberships,
            &self.citations.previous_memberships,
        ]
        .into_iter()
        .any(|members| {
            members
                .get(&left)
                .zip(members.get(&right))
                .is_some_and(|(a, b)| a.iter().any(|root| b.contains(root)))
        })
    }

    pub(crate) fn citation_request_needs_refresh(
        &self,
        open: &HashMap<String, Document>,
        method: &str,
        params: &Value,
    ) -> bool {
        let Some(uri) = uri_param(params) else {
            return false;
        };
        if method == "textDocument/documentLink" {
            return self
                .document(open, uri)
                .is_some_and(|document| !document.citations().bibliographies.is_empty());
        }
        if !matches!(
            method,
            "textDocument/completion" | "textDocument/definition" | "textDocument/references"
        ) {
            return false;
        }
        let Some(position) = position_param(params) else {
            return false;
        };
        if (!self.citations.databases.is_empty()
            && self
                .citations
                .databases
                .get(&self.citations.identity(uri))
                .is_some())
            || open.get(uri).is_some_and(Document::is_bibliography)
        {
            return method != "textDocument/completion";
        }
        self.document(open, uri).is_some_and(|document| {
            document.offset(position).is_some_and(|offset| {
                completion_slot(document, offset).is_some()
                    || literal_site(document.citations(), offset).is_some()
            })
        }) || self.citations.site_at(uri, position).is_some()
    }

    pub(crate) fn citation_completion<'a>(
        &'a self,
        document: Option<&'a Document>,
        uri: &str,
        position: Position,
    ) -> Option<CompletionReply<'a>> {
        let document = document?;
        let offset = document.offset(position)?;
        let context = completion_slot(document, offset)?;
        Some(self.citations.completion(document, uri, offset, context))
    }

    pub(crate) fn citation_request(
        &self,
        document: Option<&Document>,
        uri: &str,
        position: Position,
        method: &str,
        params: &Value,
    ) -> Option<Result<Value, String>> {
        let bibliography = &self.citations;
        match method {
            "textDocument/hover" => {
                let site = bibliography.site_at(uri, position)?;
                Some(Ok(bibliography.hover(site).unwrap_or(Value::Null)))
            }
            "textDocument/completion" => {
                let _ = document?;
                None
            }
            "textDocument/definition" => {
                let site = bibliography.site_at(uri, position)?;
                Some(Ok(bibliography.definition(self, site)))
            }
            "textDocument/references" => {
                let site = bibliography.site_at(uri, position)?;
                let include_declaration = params
                    .get("context")
                    .and_then(|context| context.get("includeDeclaration"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Some(bibliography.references(self, site, include_declaration))
            }
            _ => None,
        }
    }

    pub(crate) fn citation_links(&self, document: &Document, uri: &str) -> Vec<Value> {
        if document.citations().bibliographies.is_empty() {
            return Vec::new();
        }
        let identity = self.citations.identity(uri);
        document
            .citations()
            .bibliographies
            .iter()
            .filter_map(|resource| {
                Some(json!({
                    "range": document.range(resource.span)?,
                    "target": self.citations.resource_target(&identity, resource.span)?,
                }))
            })
            .collect()
    }

    pub(crate) fn citation_diagnostics(&self, uri: &str, document: &Document) -> Vec<Diagnostic> {
        self.citations.diagnostics(self, uri, document)
    }
}

struct Rebuild<'a> {
    project: &'a Project,
    open: &'a HashMap<String, Document>,
    overlay_names: HashMap<String, &'a str>,
    database_overlays: LocalFiles,
    overlays: OnceCell<LocalFiles>,
    lookup: &'a BibliographyLookup,
    databases: &'a mut Databases,
    previous: HashMap<String, Rc<Source>>,
    sources: HashMap<String, Rc<Source>>,
    bytes: usize,
    visits: usize,
    declarations: usize,
}

impl Bibliographies {
    fn refresh(&mut self, project: &Project, open: &HashMap<String, Document>) {
        self.previous_memberships = std::mem::take(&mut self.memberships);
        self.roots.clear();
        self.database_errors.clear();
        self.databases.begin();
        let previous = std::mem::take(&mut self.sources);
        let active = self.explicit_root.is_some()
            || open
                .values()
                .any(|doc| doc.is_bibliography() || relevant(doc.citations()))
            || project
                .cached
                .values()
                .any(|entry| relevant(entry.document.citations()));
        if !active {
            self.checked.get_mut().clear();
            self.databases.finish();
            return;
        }
        let mut database_overlays = LocalFiles::new(Path::new("."));
        let mut overlay_names = HashMap::new();
        let mut open_databases = Vec::new();
        for (uri, document) in open {
            if let Ok(path) = file_uri_path(uri) {
                let _ = database_overlays.overlay(&path, "");
                let id = project
                    .open_keys
                    .get(uri)
                    .map(|canonical| {
                        #[cfg(windows)]
                        return canonical.to_ascii_lowercase();
                        #[cfg(not(windows))]
                        return canonical.clone();
                    })
                    .unwrap_or_else(|| file_identity(&path));
                overlay_names.insert(id, uri.as_str());
            }
            if document.is_bibliography() {
                open_databases.push((uri, document));
            }
        }
        open_databases.sort_by_key(|(uri, _)| uri.as_str());
        for (uri, document) in open_databases {
            let identity = identity(uri);
            let path = file_uri_path(uri).unwrap_or_else(|_| PathBuf::from(uri));
            if let Err(message) = self.databases.load(&identity, uri, &path, Some(document)) {
                self.database_errors.insert(identity, message);
            }
        }
        let mut rebuild = Rebuild {
            project,
            open,
            overlay_names,
            database_overlays,
            overlays: OnceCell::new(),
            lookup: &self.settings.lookup,
            databases: &mut self.databases,
            previous,
            sources: HashMap::new(),
            bytes: 0,
            visits: 0,
            declarations: 0,
        };
        let mut seeds = project.aliases.keys().cloned().collect::<Vec<_>>();
        seeds.sort();
        if let Some(root) = &self.explicit_root {
            let catalog = rebuild.catalog(&root.uri, Some(root));
            Self::add_catalog(&mut self.roots, &mut self.memberships, catalog);
        }
        for root in seeds.iter().filter(|root| {
            self.explicit_root
                .as_ref()
                .is_none_or(|explicit| explicit.uri != **root)
                && project
                    .document_by_key(open, root)
                    .is_some_and(|document| document.compiler_candidate)
        }) {
            let catalog = rebuild.catalog(root, None);
            Self::add_catalog(&mut self.roots, &mut self.memberships, catalog);
        }
        for root in seeds {
            if self.memberships.contains_key(&root)
                || !project
                    .document_by_key(open, &root)
                    .is_some_and(|document| relevant(document.citations()))
            {
                continue;
            }
            let catalog = rebuild.catalog(&root, None);
            Self::add_catalog(&mut self.roots, &mut self.memberships, catalog);
        }
        self.sources = rebuild.sources;
        self.databases.finish();
        let sources = &self.sources;
        self.checked
            .get_mut()
            .retain(|uri, _| sources.contains_key(uri));
    }

    fn add_catalog(
        roots: &mut Vec<Catalog>,
        memberships: &mut HashMap<String, Vec<usize>>,
        catalog: Catalog,
    ) {
        for uri in catalog.document_uris.iter().chain(catalog.databases.keys()) {
            memberships
                .entry(uri.clone())
                .or_default()
                .push(roots.len());
        }
        roots.push(catalog);
    }

    fn identity(&self, uri: &str) -> String {
        if self.sources.contains_key(uri) || self.memberships.contains_key(uri) {
            uri.to_owned()
        } else {
            let canonical = key(uri);
            if self.sources.contains_key(&canonical) || self.memberships.contains_key(&canonical) {
                canonical
            } else {
                identity(uri)
            }
        }
    }

    fn catalogs(&self, uri: &str) -> impl Iterator<Item = &Catalog> {
        self.memberships
            .get(uri)
            .into_iter()
            .flatten()
            .map(|&index| &self.roots[index])
    }

    fn bind(&self, uri: &str, key: &str) -> Binding {
        if key.len() > MAX_KEY_BYTES {
            return Binding::Unknown;
        }
        let mut first = None;
        let mut complete = true;
        let mut absent = false;
        let mut seen = false;
        for root in self.catalogs(uri) {
            seen = true;
            let definitions = root.definitions(key, &self.databases);
            match definitions.as_slice() {
                [] => {
                    absent = true;
                    complete &= root.complete && root.applies();
                }
                [definition] => {
                    if let Some(other) = first.as_ref()
                        && definition != other
                    {
                        return Binding::Ambiguous(vec![other.clone(), definition.clone()]);
                    }
                    first = definitions.into_iter().next();
                }
                _ => return Binding::Ambiguous(definitions),
            }
        }
        match (first, absent, complete && seen) {
            (Some(definition), false, _) => Binding::Unique(definition),
            (None, true, true) => Binding::Missing,
            _ => Binding::Unknown,
        }
    }
}

impl Rebuild<'_> {
    fn source(&mut self, uri: &str, text: Option<&str>) -> Option<Rc<Source>> {
        if let Some(source) = self.sources.get(uri) {
            return Some(Rc::clone(source));
        }
        let existing = self
            .project
            .document_by_key(self.open, uri)
            .filter(|doc| text.is_none_or(|text| text == doc.text.as_ref()));
        let body = existing.map(|doc| doc.text.as_ref()).or(text)?;
        if self.sources.len() >= MAX_FILES || body.len() > MAX_BYTES.saturating_sub(self.bytes) {
            return None;
        }
        let source = if let Some(source) = self.previous.remove(uri).filter(|source| {
            existing.is_some_and(|doc| Arc::ptr_eq(&source.text, &doc.text))
                || source.text.as_ref() == body
        }) {
            source
        } else if let Some(document) = existing {
            let cached = self
                .project
                .analysis
                .get(uri)
                .filter(|analysis| analysis.matches(document));
            Rc::new(Source::new(document, cached.map(Arc::as_ref)))
        } else {
            Rc::new(Source::new(&Document::new(body.to_owned(), 0), None))
        };
        self.bytes += source.text.len();
        self.sources.insert(uri.to_owned(), Rc::clone(&source));
        Some(source)
    }

    fn catalog(&mut self, root: &str, profile: Option<&ExplicitRoot>) -> Catalog {
        let root_path = file_uri_path(root).ok();
        let directory = root_path.as_deref().and_then(Path::parent);
        let mut files: Option<LocalFiles> = None;
        fn open_files<'f>(
            files: &'f mut Option<LocalFiles>,
            overlays: &OnceCell<LocalFiles>,
            open: &HashMap<String, Document>,
            directory: Option<&Path>,
            profile: Option<&ExplicitRoot>,
        ) -> Option<&'f mut LocalFiles> {
            let directory = directory?;
            Some(files.get_or_insert_with(|| {
                let base = overlays.get_or_init(|| {
                    let mut overlays = LocalFiles::new(Path::new("."));
                    for (uri, document) in open {
                        if let Ok(path) = file_uri_path(uri) {
                            let _ = overlays.overlay(&path, document.overlay_text());
                        }
                    }
                    overlays
                });
                let mut local = base.for_root_with_overlays(directory);
                if let Some(profile) = profile {
                    for directory in &profile.includes {
                        local.add_root(directory.clone());
                    }
                    for tree in &profile.trees {
                        local.add_texmf_tree(Rc::clone(tree));
                    }
                }
                local
            }))
        }
        if self.project.document_by_key(self.open, root).is_none()
            && let Some(path) = &root_path
            && let Some(local) =
                open_files(&mut files, &self.overlays, self.open, directory, profile)
            && let Ok(source) = local.load(&path.to_string_lossy(), &path.to_string_lossy())
        {
            self.source(root, Some(&source.text));
        }
        enum Work {
            Enter(String, usize),
            Leave(String),
        }
        let mut pending = vec![Work::Enter(root.to_owned(), 0)];
        let mut visited = HashSet::new();
        let mut active = HashSet::new();
        let mut catalog = Catalog {
            complete: profile.is_none_or(|profile| profile.trees.len() == profile.tree_paths.len()),
            ..Catalog::default()
        };
        while let Some(work) = pending.pop() {
            let (uri, depth) = match work {
                Work::Enter(uri, depth) => (uri, depth),
                Work::Leave(uri) => {
                    active.remove(&uri);
                    continue;
                }
            };
            if active.contains(&uri) {
                catalog.complete = false;
                continue;
            }
            if !visited.insert(uri.clone()) {
                continue;
            }
            if self.visits >= MAX_INSTANCES || depth > MAX_DEPTH {
                catalog.complete = false;
                break;
            }
            self.visits += 1;
            let Some(source) = self.source(&uri, None) else {
                catalog.complete = false;
                continue;
            };
            active.insert(uri.clone());
            pending.push(Work::Leave(uri.clone()));
            catalog.document_uris.push(uri.clone());
            catalog.complete &= !source.incomplete && !source.analysis.uncertain;
            let generated = file_uri_path(&uri).is_ok_and(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bbl"))
            });
            for item in &source.analysis.bibitems {
                if !catalog.reserve_declaration(&mut self.declarations) {
                    break;
                }
                let spelling = source.slice(item.key);
                if spelling.len() > MAX_KEY_BYTES {
                    catalog.limited = true;
                    catalog.complete = false;
                    continue;
                }
                let definitions = if generated {
                    &mut catalog.generated
                } else {
                    &mut catalog.inline
                };
                definitions
                    .entry(spelling.into())
                    .or_default()
                    .push(Definition::Inline(uri.clone(), item.key));
            }
            for resource in &source.analysis.bibliographies {
                if !catalog.reserve_declaration(&mut self.declarations) {
                    break;
                }
                let name = source.slice(resource.span);
                let classic = resource.kind == BibliographyKind::BibTeX;
                let resolved = self.resolve_database(directory, name, classic);
                match &resolved {
                    Ok(target) => {
                        catalog.complete &= self
                            .databases
                            .get(target)
                            .is_some_and(|database| database.complete);
                        catalog
                            .databases
                            .entry(target.clone())
                            .and_modify(|mode| *mode |= classic)
                            .or_insert(classic);
                    }
                    Err(_) => catalog.complete = false,
                }
                catalog
                    .resources
                    .entry(uri.clone())
                    .or_default()
                    .push(Resource {
                        span: resource.span,
                        target: resolved,
                    });
            }
            if directory.is_none() {
                catalog.complete &= source.dependencies.is_empty();
                continue;
            }
            let Ok(path) = file_uri_path(&uri) else {
                catalog.complete = false;
                continue;
            };
            for dependency in &source.dependencies {
                let name = &dependency.name;
                if pending.len() >= MAX_INSTANCES {
                    catalog.complete = false;
                    break;
                }
                if profile.is_none()
                    && let Some(target) = self.project.edge_target(&uri, directory, dependency.span)
                {
                    let target = target.to_owned();
                    if self.source(&target, None).is_some() {
                        pending.push(Work::Enter(target, depth + 1));
                    } else {
                        catalog.complete = false;
                    }
                    continue;
                }
                let Some(local) =
                    open_files(&mut files, &self.overlays, self.open, directory, profile)
                else {
                    catalog.complete = false;
                    continue;
                };
                match local.load(&path.to_string_lossy(), name) {
                    Ok(input) => {
                        let target = key(&output_uri(Path::new(&input.path)));
                        if self.source(&target, Some(&input.text)).is_some() {
                            pending.push(Work::Enter(target, depth + 1));
                        } else {
                            catalog.complete = false;
                        }
                    }
                    Err(_) if latech_core::builtin_input(name).is_some() => {}
                    Err(_) => catalog.complete = false,
                }
            }
        }
        catalog.cross_duplicates = self.databases.cross_duplicates(&catalog.databases);
        catalog
    }

    fn resolve_database(
        &mut self,
        directory: Option<&Path>,
        name: &str,
        classic: bool,
    ) -> Result<String, String> {
        let directory = directory.ok_or("bibliography resources require a file-backed root")?;
        let name = if classic {
            DatabaseName::Classic(OsStr::new(name))
        } else {
            DatabaseName::Explicit(OsStr::new(name))
        };
        let path = self
            .lookup
            .resolve_database(directory, name, Some(&self.database_overlays))
            .map_err(|error| error.to_string())?
            .ok_or("bibliography file was not found")?;
        let identity = file_identity(&path);
        let overlay = self.overlay_names.get(&identity);
        let uri = overlay.map_or_else(|| output_uri(&path), |uri| (*uri).to_owned());
        let document = overlay.and_then(|uri| self.open.get(*uri));
        self.databases.load(&identity, &uri, &path, document)?;
        Ok(identity)
    }
}

fn identity(uri: &str) -> String {
    file_uri_path(uri)
        .map(|path| file_identity(&path))
        .unwrap_or_else(|_| uri.to_owned())
}

fn file_identity(path: &Path) -> String {
    let path = fs::canonicalize(path)
        .or_else(|error| {
            let parent = path
                .parent()
                .ok_or_else(|| std::io::Error::other("no file parent"))?;
            let name = path.file_name().ok_or(error)?;
            Ok::<_, std::io::Error>(fs::canonicalize(parent)?.join(name))
        })
        .unwrap_or_else(|_| path.to_owned());
    let uri = output_uri(&path);
    #[cfg(windows)]
    let uri = uri.to_ascii_lowercase();
    uri
}
