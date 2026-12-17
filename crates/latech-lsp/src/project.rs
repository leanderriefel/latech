//! Bounded raw-source project navigation. Literal edges are deliberately not
//! presented as TeX execution: dynamic filenames and ambiguous bindings remain
//! unresolved, while compiler diagnostics use the execution engine separately.
use super::*;
use latech_core::InputProvider;
use std::{borrow::Cow, collections::HashSet};

mod citations;
mod labels;
#[cfg(test)]
mod tests;
pub(super) use citations::is_bibliography;

const MAX_FILES: usize = 128;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_INSTANCES: usize = 256;
const MAX_COMPLETIONS: usize = 256;

#[derive(Clone, PartialEq, Eq)]
struct Edge {
    span: Span,
    target: String,
}

/// One symbol of a canonical document.
#[derive(Clone, Copy)]
struct Site<'a> {
    uri: &'a str,
    symbol: usize,
    document: &'a Document,
}

impl<'a> Site<'a> {
    fn occurrence(&self) -> &'a latech_core::SymbolOccurrence {
        &self.document.syntax.symbols[self.symbol]
    }
}

impl PartialEq for Site<'_> {
    fn eq(&self, other: &Self) -> bool {
        (self.uri, self.symbol) == (other.uri, other.symbol)
    }
}

/// How much of each file has been read, in every inclusion of one file, when
/// reading arrives at `offset` in it. Only include positions matter, so this
/// needs no pass over symbols.
struct Reading<'a> {
    edges: &'a HashMap<String, Vec<Edge>>,
    uri: &'a str,
    offset: usize,
    read: HashMap<&'a str, usize>,
    arrivals: Option<HashMap<&'a str, usize>>,
}

impl<'a> Reading<'a> {
    /// Callers only ask about components without a gap. `reach` has therefore
    /// visited the same instances within the limits and without a cycle.
    fn visit(&mut self, uri: &'a str) {
        let mut arriving = uri == self.uri;
        for edge in self.edges.get(uri).into_iter().flatten() {
            if arriving && edge.span.end > self.offset {
                self.arrive();
                arriving = false;
            }
            let read = self.read.entry(uri).or_default();
            *read = (*read).max(edge.span.start + 1);
            self.visit(&edge.target);
        }
        if arriving {
            self.arrive();
        }
        self.read.insert(uri, usize::MAX);
    }

    fn arrive(&mut self) {
        let Some(arrivals) = &mut self.arrivals else {
            self.arrivals = Some(self.read.clone());
            return;
        };
        arrivals.retain(|uri, end| {
            let read = self.read.get(uri);
            *end = read.map_or(0, |&read| read.min(*end));
            read.is_some()
        });
    }
}

/// Bindings among connected files for one request. Nothing is kept for the next
/// request, because an edit would invalidate it and few requests arrive between
/// edits.
struct Bindings<'a> {
    project: &'a Project,
    open: &'a HashMap<String, Document>,
    component: HashSet<&'a str>,
    gap: Option<Gap>,
    candidates: Vec<(SymbolKind, &'a str, Vec<Site<'a>>)>,
    /// The latest `Project::read_before` result, for a file and the number of
    /// its includes that end before the offset.
    read: Option<(&'a str, usize, HashMap<&'a str, usize>)>,
}

impl<'a> Bindings<'a> {
    fn new(project: &'a Project, open: &'a HashMap<String, Document>, uri: &'a str) -> Self {
        let component = project.component(uri);
        let gap = project.component_gap(&component);
        Self {
            project,
            open,
            component,
            gap,
            candidates: Vec::new(),
            read: None,
        }
    }

    fn candidates(&mut self, kind: SymbolKind, name: &'a str) -> &[Site<'a>] {
        let known = self
            .candidates
            .iter()
            .position(|(cached, spelling, _)| *cached == kind && *spelling == name);
        let index = known.unwrap_or_else(|| {
            let mut found = Vec::new();
            let uris = self.component.iter().copied();
            self.project
                .each_declaration(self.open, uris, kind, |site| {
                    if site.occurrence().name == name {
                        found.push(site);
                    }
                });
            self.candidates.push((kind, name, found));
            self.candidates.len() - 1
        });
        &self.candidates[index].2
    }

    fn visible(&mut self, uri: &'a str, offset: usize, target: Site<'a>) -> bool {
        let edges = self.project.edges.get(uri).map_or(&[][..], Vec::as_slice);
        let included = edges.partition_point(|edge| edge.span.end <= offset);
        if !matches!(&self.read, Some((file, at, _)) if *file == uri && *at == included) {
            let read = self.project.read_before(&self.component, uri, offset);
            self.read = Some((uri, included, read));
        }
        self.read.as_ref().is_some_and(|(_, _, read)| {
            read.get(target.uri)
                .is_some_and(|&end| target.occurrence().span.start < end)
        })
    }

    fn resolve(&mut self, site: Site<'a>) -> Option<Site<'a>> {
        let occurrence = site.occurrence();
        let kind = match occurrence.kind {
            SymbolKind::MacroDefinition | SymbolKind::MacroReference => SymbolKind::MacroDefinition,
            SymbolKind::EnvironmentDefinition | SymbolKind::EnvironmentReference => {
                SymbolKind::EnvironmentDefinition
            }
            SymbolKind::LabelDefinition | SymbolKind::LabelReference => SymbolKind::LabelDefinition,
            _ => return None,
        };
        let local = if is_definition(occurrence.kind) {
            Some(site.symbol)
        } else {
            occurrence.target
        }
        .map(|symbol| Site { symbol, ..site });
        if self.gap == Some(Gap::Inputs)
            || (self.gap.is_some() && kind != SymbolKind::LabelDefinition)
        {
            return local;
        }
        let candidates = self.candidates(kind, &occurrence.name);
        if kind == SymbolKind::LabelDefinition {
            return (candidates.len() == 1).then(|| candidates[0]);
        }
        if let Some(local) = local {
            let shadows = local.occurrence().scope != site.document.syntax.root;
            return (shadows || candidates.iter().all(|found| found.uri == site.uri))
                .then_some(local);
        }
        let &[target] = candidates else {
            return None;
        };
        (target.uri != site.uri && self.visible(site.uri, occurrence.span.start, target))
            .then_some(target)
    }
}

/// Missing package definitions prevent command resolution and rename. Missing
/// document inputs also make the set of literal source labels uncertain.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    Commands,
    Inputs,
}

#[derive(Clone)]
struct Dependency {
    name: String,
    span: Span,
    missing: Gap,
}

/// Only raw-source analysis is reusable. Dependency resolution still runs on
/// every refresh so disk changes and newly created inputs remain visible.
struct SourceAnalysis {
    text: Arc<str>,
    dependencies: Vec<Dependency>,
    gap: Option<Gap>,
    declarations: Vec<usize>,
}

impl SourceAnalysis {
    fn matches(&self, document: &Document) -> bool {
        Arc::ptr_eq(&self.text, &document.text) || self.text == document.text
    }

    fn new(document: &Document) -> Self {
        let (dependencies, gap, source_end) = literal_dependencies(document);
        Self {
            text: Arc::clone(&document.text),
            dependencies,
            gap,
            declarations: declaration_indices(document, source_end),
        }
    }
}

#[derive(Default)]
pub(super) struct Project {
    pub(super) lint: LintPolicy,
    cached: HashMap<String, Document>,
    analysis: HashMap<String, Arc<SourceAnalysis>>,
    aliases: HashMap<String, String>,
    edges: HashMap<String, Vec<Edge>>,
    previous_edges: HashMap<String, Vec<Edge>>,
    roots: Vec<String>,
    incomplete: HashMap<String, Gap>,
    citations: citations::Bibliographies,
}

pub(super) fn key(uri: &str) -> String {
    file_uri_path(uri)
        .ok()
        .map(|path| output_uri(&fs::canonicalize(&path).unwrap_or(path)))
        .unwrap_or_else(|| uri.to_owned())
}

fn environment_command(environment: &str, command: &str) -> bool {
    command.strip_prefix('\\') == Some(environment)
        || command.strip_prefix("\\end") == Some(environment)
}

fn environment_names_overlap(left: &str, right: &str) -> bool {
    left == right
        || left.strip_prefix("end") == Some(right)
        || right.strip_prefix("end") == Some(left)
}

fn available_command_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_alphabetic())
        && command_docs(name).is_none()
}

fn available_operator_name(name: &str) -> bool {
    available_command_name(name)
        && !name.starts_with("end")
        && !matches!(
            name,
            "operatornamewithlimits"
                | "operatorfont"
                | "qopname"
                | "varinjlim"
                | "varprojlim"
                | "varliminf"
                | "varlimsup"
        )
}

fn rename_conflict(
    definition: &latech_core::SymbolOccurrence,
    replacement: &str,
    candidate: &latech_core::SymbolOccurrence,
) -> bool {
    use SymbolKind::*;
    let same_name = candidate.name == replacement && candidate.name != definition.name;
    match (definition.kind, candidate.kind) {
        (MacroDefinition, MacroDefinition | MacroReference)
        | (LabelDefinition, LabelDefinition) => same_name,
        (EnvironmentDefinition, EnvironmentDefinition | EnvironmentReference) => {
            candidate.name != definition.name
                && (environment_names_overlap(&definition.name, &candidate.name)
                    || environment_names_overlap(replacement, &candidate.name))
        }
        (EnvironmentDefinition, MacroDefinition | MacroReference) => {
            environment_command(&definition.name, &candidate.name)
                || environment_command(replacement, &candidate.name)
        }
        (MacroDefinition, EnvironmentDefinition | EnvironmentReference) => {
            environment_command(&candidate.name, &definition.name)
                || environment_command(&candidate.name, replacement)
        }
        _ => false,
    }
}

fn latech_settings(params: &Value) -> Option<&Value> {
    params.get("settings")?.get("latech")
}

impl Project {
    pub(super) fn configure_lint(&mut self, params: &Value) -> Result<bool, &'static str> {
        let Some(value) = latech_settings(params).and_then(|settings| settings.get("lint")) else {
            return Ok(false);
        };
        let mut policy = LintPolicy::default();
        if !value.is_null() {
            let rules = value.as_object().ok_or("lint must be an object or null")?;
            for (code, level) in rules.iter() {
                policy.set(code, level.as_str().ok_or("lint level must be a string")?)?;
            }
        }
        let changed = self.lint != policy;
        self.lint = policy;
        Ok(changed)
    }

    pub(super) fn document<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
        uri: &str,
    ) -> Option<&'a Document> {
        self.document_by_key(open, &key(uri))
    }

    pub(super) fn document_by_key<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
        canonical: &str,
    ) -> Option<&'a Document> {
        self.aliases
            .get(canonical)
            .and_then(|alias| open.get(alias))
            .or_else(|| self.cached.get(canonical))
    }

    fn uri<'a>(&'a self, canonical: &'a str) -> &'a str {
        self.aliases
            .get(canonical)
            .map_or(canonical, String::as_str)
    }

    pub(super) fn refresh(&mut self, open: &HashMap<String, Document>) {
        self.aliases = open
            .iter()
            .filter(|(_, document)| !document.is_bibliography())
            .map(|(uri, _)| (key(uri), uri.clone()))
            .collect();
        self.previous_edges = std::mem::take(&mut self.edges);
        self.incomplete.clear();
        let mut visited = HashSet::new();
        let mut reserved = HashSet::new();
        let mut bytes = 0;
        let mut seeds: Vec<_> = self.aliases.keys().cloned().collect();
        // Root documents come first so their compiler search root is also used
        // for descendants which happen to be open in the editor.
        seeds.sort_by_cached_key(|uri| {
            let article = self
                .document_by_key(open, uri)
                .is_some_and(|doc| doc.text.contains("\\documentclass"));
            (!article, uri.clone())
        });
        let overlays = LazyCell::new(|| {
            let mut overlays = latech_host::LocalFiles::new(Path::new("."));
            for (uri, document) in open {
                if let Ok(path) = file_uri_path(uri) {
                    let _ = overlays.overlay(&path, document.overlay_text());
                }
            }
            overlays
        });
        for seed in &seeds {
            if visited.contains(seed) {
                continue;
            }
            let Ok(path) = file_uri_path(seed) else {
                continue;
            };
            let mut files = None;
            let mut pending = vec![(seed.clone(), 0)];
            while let Some((uri, depth)) = pending.pop() {
                if visited.contains(&uri) {
                    continue;
                }
                let Some(document) = self.document_by_key(open, &uri) else {
                    continue;
                };
                if !reserved.contains(&uri)
                    && (reserved.len() >= MAX_FILES || bytes + document.text.len() > MAX_BYTES)
                {
                    self.incomplete.insert(seed.clone(), Gap::Inputs);
                    break;
                }
                if reserved.insert(uri.clone()) {
                    bytes += document.text.len();
                }
                let analysis = self
                    .analysis
                    .get(&uri)
                    .filter(|analysis| analysis.matches(document))
                    .cloned()
                    .unwrap_or_else(|| Arc::new(SourceAnalysis::new(document)));
                self.analysis.insert(uri.clone(), Arc::clone(&analysis));
                let mut gap = analysis.gap;
                visited.insert(uri.clone());
                let Ok(parent) = file_uri_path(&uri) else {
                    continue;
                };
                let mut edges = Vec::new();
                for dependency in &analysis.dependencies {
                    if depth >= MAX_DEPTH || reserved.len() >= MAX_FILES {
                        gap = Some(Gap::Inputs);
                        break;
                    }
                    let files = files.get_or_insert_with(|| {
                        overlays.for_root_with_overlays(path.parent().unwrap_or(Path::new(".")))
                    });
                    let name = &dependency.name;
                    let source = match files.try_load(&parent.to_string_lossy(), name) {
                        Ok(Some(source)) => source,
                        Ok(None) if latech_core::builtin_input(name).is_some() => {
                            // Embedded resources are resolved by the compiler. They
                            // have no editable physical file in this raw project.
                            continue;
                        }
                        Ok(None) => {
                            gap = gap.max(Some(dependency.missing));
                            continue;
                        }
                        Err(_) => {
                            gap = Some(Gap::Inputs);
                            continue;
                        }
                    };
                    let target = key(&output_uri(Path::new(&source.path)));
                    if source.text.len() > MAX_BYTES.saturating_sub(bytes)
                        && !reserved.contains(&target)
                    {
                        gap = Some(Gap::Inputs);
                        continue;
                    }
                    if reserved.insert(target.clone()) {
                        bytes += source.text.len();
                    }
                    if !self.aliases.contains_key(&target)
                        && self
                            .cached
                            .get(&target)
                            .is_none_or(|doc| doc.text.as_ref() != source.text.as_ref())
                    {
                        self.cached
                            .insert(target.clone(), Document::new(source.text.to_string(), 0));
                    }
                    edges.push(Edge {
                        span: dependency.span,
                        target: target.clone(),
                    });
                    if !visited.contains(&target) {
                        pending.push((target, depth + 1));
                    }
                }
                if let Some(gap) = gap {
                    self.incomplete.insert(uri.clone(), gap);
                }
                self.edges.insert(uri, edges);
            }
        }
        self.cached
            .retain(|uri, _| visited.contains(uri) && !self.aliases.contains_key(uri));
        // Retain only the bounded traversal's current sources, never historical
        // revisions or every document ever opened in the workspace.
        self.analysis.retain(|uri, _| visited.contains(uri));
        let children: HashSet<_> = self
            .edges
            .values()
            .flatten()
            .map(|edge| edge.target.as_str())
            .collect();
        let roots: Vec<_> = seeds
            .iter()
            .filter(|uri| !children.contains(uri.as_str()))
            .cloned()
            .collect();
        self.roots = if roots.is_empty() { seeds } else { roots };
        let mut count = 0;
        for root in &self.roots {
            reach(
                &self.edges,
                &mut self.incomplete,
                root,
                &mut count,
                &mut HashSet::new(),
            );
        }
    }

    /// Visit the declarations of one kind in `uris`, which must be canonical.
    fn each_declaration<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
        uris: impl IntoIterator<Item = &'a str>,
        kind: SymbolKind,
        mut visit: impl FnMut(Site<'a>),
    ) {
        for uri in uris {
            let Some(document) = self.document_by_key(open, uri) else {
                continue;
            };
            let analysis = self
                .analysis
                .get(uri)
                .filter(|analysis| analysis.matches(document));
            let indices = analysis.map_or_else(
                // Open documents beyond the traversal limits have no analysis.
                || Cow::Owned(declaration_indices(document, document.text.len())),
                |analysis| Cow::Borrowed(analysis.declarations.as_slice()),
            );
            for &symbol in indices.iter() {
                if document.syntax.symbols[symbol].kind == kind {
                    visit(Site {
                        uri,
                        symbol,
                        document,
                    });
                }
            }
        }
    }

    /// The end of each file's text that every inclusion of `uri` has read
    /// before `offset`.
    fn read_before<'a>(
        &'a self,
        component: &HashSet<&str>,
        uri: &'a str,
        offset: usize,
    ) -> HashMap<&'a str, usize> {
        let mut reading = Reading {
            edges: &self.edges,
            uri,
            offset,
            read: HashMap::new(),
            arrivals: None,
        };
        for root in &self.roots {
            if component.contains(root.as_str()) {
                reading.read.clear();
                reading.visit(root);
            }
        }
        reading.arrivals.unwrap_or_default()
    }

    fn component<'a>(&'a self, uri: &'a str) -> HashSet<&'a str> {
        component_in(&self.edges, uri)
    }

    fn component_gap(&self, component: &HashSet<&str>) -> Option<Gap> {
        component
            .iter()
            .filter_map(|&uri| self.incomplete.get(uri).copied())
            .max()
    }

    pub(super) fn connected(&self, left: &str, right: &str) -> bool {
        let (left, right) = (key(left), key(right));
        [&self.edges, &self.previous_edges]
            .into_iter()
            .any(|edges| component_in(edges, &left).contains(right.as_str()))
    }

    /// The symbol at `pos` of a canonical document, and what it refers to.
    fn target_at<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
        uri: &'a str,
        pos: Position,
    ) -> Option<(Bindings<'a>, Site<'a>)> {
        let document = self.document_by_key(open, uri)?;
        let symbol = document.symbol_at(document.offset(pos)?)?;
        let mut bindings = Bindings::new(self, open, uri);
        let target = bindings.resolve(Site {
            uri,
            symbol,
            document,
        })?;
        Some((bindings, target))
    }

    pub(super) fn document_links(&self, document: &Document, uri: &str) -> Value {
        let mut links: Vec<_> = self
            .edges
            .get(&key(uri))
            .into_iter()
            .flatten()
            .filter_map(|edge| {
                let target = self.uri(&edge.target);
                // The resolver can also return virtual inputs, such as the Windows null device.
                file_uri_path(target).ok()?;
                Some(json!({"range": document.range(edge.span)?, "target": target}))
            })
            .collect();
        links.extend(self.citation_links(document, uri));
        json!(links)
    }

    pub(super) fn hover_definition(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        symbol: usize,
    ) -> Option<(&'static str, String)> {
        let document = self.document_by_key(open, uri)?;
        let target = Bindings::new(self, open, uri).resolve(Site {
            uri,
            symbol,
            document,
        })?;
        let document = target.document;
        let span = target.occurrence().span;
        let line = document.position(span.start)?.line + 1;
        let location = if target.uri == uri {
            format!("Defined at line {line}")
        } else {
            format!("Defined in `{}` at line {line}", self.uri(target.uri))
        };
        Some((definition_category(document, span), location))
    }

    pub(super) fn definition(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
    ) -> Value {
        let Some(document) = self.document_by_key(open, uri) else {
            return Value::Null;
        };
        let Some(offset) = document.offset(pos) else {
            return Value::Null;
        };
        if let Some(edge) = self
            .edges
            .get(uri)
            .into_iter()
            .flatten()
            .find(|edge| edge.span.start <= offset && offset <= edge.span.end)
        {
            return json!({"uri":self.uri(&edge.target),"range":Range::new(Position::new(0,0),Position::new(0,0))});
        }
        self.target_at(open, uri, pos)
            .and_then(|(_, target)| {
                super::location(target.document, self.uri(target.uri), target.symbol)
            })
            .unwrap_or(Value::Null)
    }

    pub(super) fn references<R>(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
        declaration: bool,
        max_nodes: usize,
        prepare: impl FnOnce(View<'_>) -> R,
    ) -> R {
        let Some((mut bindings, target)) = self.target_at(open, uri, pos) else {
            return prepare(View::Array(&[]));
        };
        let occurrences = self.occurrences(&mut bindings, target, declaration);
        let found = occurrences
            .chunk_by(|a, b| a.uri == b.uri)
            .flat_map(|group| {
                let uri = self.uri(group[0].uri);
                let mut range = group[0].document.ranges();
                group
                    .iter()
                    .filter_map(move |site| Some((uri, range(site.occurrence().span)?)))
            });
        json::ranged_array(
            found,
            max_nodes,
            |uri, range| [("range", range), ("uri", View::String(uri))],
            prepare,
        )
    }

    fn occurrences<'a>(
        &'a self,
        bindings: &mut Bindings<'a>,
        target: Site<'a>,
        declaration: bool,
    ) -> Vec<Site<'a>> {
        let mut uris: Vec<_> = bindings.component.iter().copied().collect();
        uris.sort_unstable();
        let name = &target.occurrence().name;
        let mut found = Vec::new();
        for uri in uris {
            let Some(document) = self.document_by_key(bindings.open, uri) else {
                continue;
            };
            for (symbol, occurrence) in document.syntax.symbols.iter().enumerate() {
                let site = Site {
                    uri,
                    symbol,
                    document,
                };
                if occurrence.name == *name
                    && (!is_definition(occurrence.kind) || declaration)
                    && bindings.resolve(site) == Some(target)
                {
                    found.push(site);
                }
            }
        }
        found
    }

    fn uncertain_template_binding<'a>(
        &'a self,
        bindings: &mut Bindings<'a>,
        target: Site<'a>,
    ) -> bool {
        let definition = target.occurrence();
        let reference = match definition.kind {
            SymbolKind::MacroDefinition => SymbolKind::MacroReference,
            SymbolKind::EnvironmentDefinition => SymbolKind::EnvironmentReference,
            _ => return false,
        };
        let mut delayed_reference = false;
        let mut other_binding = false;
        for uri in bindings.component.clone() {
            let Some(document) = self.document_by_key(bindings.open, uri) else {
                return true;
            };
            for (symbol, occurrence) in document.syntax.symbols.iter().enumerate() {
                if occurrence.name != definition.name {
                    continue;
                }
                let site = Site {
                    uri,
                    symbol,
                    document,
                };
                let delayed = document.regions.macro_bodies.contains_span(occurrence.span);
                if occurrence.kind == definition.kind {
                    if delayed {
                        return true;
                    }
                    other_binding |= site != target;
                } else if occurrence.kind == reference && delayed {
                    delayed_reference = true;
                    if bindings.resolve(site) != Some(target) {
                        return true;
                    }
                }
            }
        }
        delayed_reference && other_binding
    }

    pub(super) fn prepare_rename(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
    ) -> Value {
        let Some((mut bindings, target)) = self.target_at(open, uri, pos) else {
            return Value::Null;
        };
        if !self.renamable(&mut bindings, target) {
            return Value::Null;
        }
        let Some(document) = self.document_by_key(open, uri) else {
            return Value::Null;
        };
        document
            .offset(pos)
            .and_then(|offset| document.symbol_at(offset))
            .and_then(|symbol| document.range(document.syntax.symbols[symbol].span))
            .map_or(Value::Null, |range| json!(range))
    }

    fn renamable<'a>(&'a self, bindings: &mut Bindings<'a>, target: Site<'a>) -> bool {
        if bindings.gap.is_some() {
            return false;
        }
        let target_document = target.document;
        let definition = target.occurrence();
        if definition.kind != SymbolKind::LabelDefinition {
            let syntax = &target_document.syntax;
            let binding = binding_command(&target_document.text, syntax, definition.span);
            if binding == Some("\\let")
                || (definition.kind == SymbolKind::MacroDefinition
                    && constructed_control(&target_document.text, definition.span))
                || (binding == Some("\\DeclareMathOperator")
                    && !available_operator_name(definition.name.trim_start_matches('\\')))
            {
                return false;
            }
            let renews_existing = |span| {
                binding_command(&target_document.text, syntax, span).is_some_and(|command| {
                    command.starts_with("\\Renew") || command.starts_with("\\renew")
                })
            };
            let repeated = syntax.symbols.iter().any(|other| {
                other.kind == definition.kind
                    && other.span != definition.span
                    && other.name == definition.name
                    && (other.scope == definition.scope || renews_existing(other.span))
            });
            if renews_existing(definition.span)
                || repeated
                || (definition.scope == syntax.root
                    && bindings.candidates(definition.kind, &definition.name).len() > 1)
                || self.uncertain_template_binding(bindings, target)
            {
                return false;
            }
        }
        true
    }

    pub(super) fn rename(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
        new_name: &str,
    ) -> Value {
        let Some((mut bindings, target)) = self.target_at(open, uri, pos) else {
            return Value::Null;
        };
        if !self.renamable(&mut bindings, target) {
            return Value::Null;
        }
        let document = target.document;
        let symbol = target.occurrence();
        let replacement = if symbol.kind == SymbolKind::MacroDefinition {
            let name = new_name.strip_prefix('\\').unwrap_or(new_name);
            let available = match binding_command(&document.text, &document.syntax, symbol.span) {
                Some("\\DeclareMathOperator") => available_operator_name(name),
                _ => available_command_name(name),
            };
            if !available {
                return Value::Null;
            }
            format!("\\{name}")
        } else {
            if new_name.is_empty()
                || new_name.contains(['%', '#', '$', '&', '^', '~'])
                || new_name
                    .chars()
                    .any(|ch| ch.is_whitespace() || matches!(ch, '{' | '}' | '\\'))
            {
                return Value::Null;
            }
            new_name.to_owned()
        };
        if symbol.kind == SymbolKind::EnvironmentDefinition
            && (command_docs(&replacement).is_some()
                || command_docs(&format!("end{replacement}")).is_some())
        {
            return Value::Null;
        }
        if bindings
            .component
            .iter()
            .filter_map(|uri| self.document_by_key(open, uri))
            .any(|document| {
                document
                    .syntax
                    .symbols
                    .iter()
                    .any(|candidate| rename_conflict(symbol, &replacement, candidate))
            })
        {
            return Value::Null;
        }
        let mut changes = std::collections::BTreeMap::<String, Vec<Value>>::new();
        for site in self.occurrences(&mut bindings, target, true) {
            let document = site.document;
            let symbol = site.occurrence();
            // A comma is literal in a single key but splits a cleveref list.
            if symbol.kind == SymbolKind::LabelReference
                && replacement.contains(',')
                && document.text[..symbol.span.start]
                    .rfind('{')
                    .and_then(|opening| document.syntax.label_reference_list(opening))
                    == Some(true)
            {
                return Value::Null;
            }
            if let Some(range) = document.range(symbol.span) {
                changes
                    .entry(self.uri(site.uri).to_owned())
                    .or_default()
                    .push(json!({"range":range,"newText":replacement}));
            }
        }
        json!({"documentChanges":changes.into_iter().map(|(uri,edits)| {let version=open.get(&uri).map(|doc|doc.version); json!({"textDocument":{"uri":uri,"version":version},"edits":edits})}).collect::<Vec<_>>()})
    }

    pub(super) fn resolved_label_spans(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
    ) -> HashSet<Span> {
        let uri = key(uri);
        let component = self.component(&uri);
        if self.component_gap(&component) == Some(Gap::Inputs) {
            return HashSet::new();
        }
        let Some(document) = self.document_by_key(open, &uri) else {
            return HashSet::new();
        };
        let unresolved = || {
            document.syntax.symbols.iter().filter(|symbol| {
                symbol.kind == SymbolKind::LabelReference && symbol.target.is_none()
            })
        };
        // Find only the labels this document needs instead of indexing every
        // declaration in the project after each edit.
        let mut defined: HashMap<&str, bool> = unresolved()
            .map(|symbol| (symbol.name.as_str(), false))
            .collect();
        self.each_declaration(open, component, SymbolKind::LabelDefinition, |site| {
            if let Some(defined) = defined.get_mut(site.occurrence().name.as_str()) {
                *defined = true;
            }
        });
        unresolved()
            .filter(|symbol| defined[symbol.name.as_str()])
            .map(|symbol| symbol.span)
            .collect()
    }

    pub(super) fn completion(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
        trigger: Option<&str>,
    ) -> Value {
        let Some(document) = self.document_by_key(open, uri) else {
            return json!([]);
        };
        let Some(offset) = document.offset(pos) else {
            return json!([]);
        };
        if let Some(slot) = labels::Slot::at(document, offset) {
            return self.label_completions(open, uri, document, slot);
        }
        // Citation slots have already been handled. Ordinary prose commas
        // should not trigger a scan for commands and environments.
        if trigger == Some(",") {
            return json!([]);
        }
        super::completion(document, offset, |kind, prefix, range, items| {
            let component = self.component(uri);
            if self.component_gap(&component).is_some() {
                return;
            }
            let others = component.iter().copied().filter(|&other| other != uri);
            let mut found = HashMap::<&str, Option<Site<'_>>>::new();
            self.each_declaration(open, others, kind, |site| {
                let name = site.occurrence().name.as_str();
                if name.starts_with(prefix) {
                    found
                        .entry(name)
                        .and_modify(|unique| *unique = None)
                        .or_insert(Some(site));
                }
            });
            if found.is_empty() {
                return;
            }
            self.each_declaration(open, [uri], kind, |site| {
                found.remove(site.occurrence().name.as_str());
            });
            let read = self.read_before(&component, uri, offset);
            for site in found.into_values().flatten() {
                let symbol = site.occurrence();
                if read
                    .get(site.uri)
                    .is_none_or(|&end| symbol.span.start >= end)
                {
                    continue;
                }
                let name = &symbol.name;
                let (item_kind, category) = if kind == SymbolKind::EnvironmentDefinition {
                    (7, "environment".to_owned())
                } else {
                    (
                        3,
                        definition_category(site.document, symbol.span).to_lowercase(),
                    )
                };
                items.push(json!({"label":name,"kind":item_kind,"detail":format!("Project {category} (raw source) in {}",self.uri(site.uri)),"textEdit":{"range":range,"newText":name}}));
            }
        })
    }
}

/// Files connected to a canonical one by includes in either direction.
fn component_in<'a>(edges: &'a HashMap<String, Vec<Edge>>, uri: &'a str) -> HashSet<&'a str> {
    let mut found = HashSet::new();
    let mut pending = vec![uri];
    while let Some(uri) = pending.pop() {
        if !found.insert(uri) {
            continue;
        }
        let targets = edges.get(uri).into_iter().flatten();
        pending.extend(targets.map(|edge| edge.target.as_str()));
        pending.extend(
            edges
                .iter()
                .filter(|(_, edges)| edges.iter().any(|edge| edge.target == uri))
                .map(|(parent, _)| parent.as_str()),
        );
    }
    found
}

/// Mark files whose include traversal stops at a cycle or a limit.
fn reach<'a>(
    edges: &'a HashMap<String, Vec<Edge>>,
    incomplete: &mut HashMap<String, Gap>,
    uri: &'a str,
    count: &mut usize,
    active: &mut HashSet<&'a str>,
) {
    if *count >= MAX_INSTANCES || active.len() >= MAX_DEPTH || !active.insert(uri) {
        incomplete.insert(uri.to_owned(), Gap::Inputs);
        return;
    }
    *count += 1;
    for edge in edges.get(uri).into_iter().flatten() {
        reach(edges, incomplete, &edge.target, count, active);
    }
    active.remove(uri);
}

fn declaration_indices(document: &Document, source_end: usize) -> Vec<usize> {
    let macro_bodies_empty = document.regions.macro_bodies.spans.is_empty();
    document
        .syntax
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, symbol)| {
            symbol.span.start < source_end
                && is_definition(symbol.kind)
                && document.text.as_bytes().get(symbol.span.end) != Some(&b'@')
                && (symbol.kind == SymbolKind::LabelDefinition
                    || (symbol.scope == document.syntax.root
                        && (macro_bodies_empty
                            || !document.regions.macro_bodies.contains_span(symbol.span))))
        })
        .map(|(index, _)| index)
        .collect()
}

/// A conservative raw-source scheduling hint, not a claim about TeX execution.
/// Only direct root markers count: nested arguments, verbatim text and macro
/// bodies cannot establish a root, and comments contain no command nodes.
/// Conditional and macro-generated document starts require an explicit compile.
pub(super) fn literal_article_candidate(source: &str, tree: &SyntaxTree) -> bool {
    if !source.contains("\\documentclass") {
        return false;
    }
    let definitions: HashSet<_> = tree
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroDefinition)
        .map(|symbol| symbol.span.start)
        .collect();
    let redefined_role = tree
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.kind == SymbolKind::MacroDefinition
                && symbol.scope == tree.root
                && matches!(
                    symbol.name.as_str(),
                    "\\documentclass" | "\\begin" | "\\end"
                )
        })
        .map(|symbol| symbol.span.start)
        .min();
    let mut class_seen = false;
    let mut conditional_depth = 0usize;
    let mut consumed_until = 0usize;
    let mut input_end = source.len();
    for &index in &tree.nodes[tree.root].children {
        let node = &tree.nodes[index];
        if node.span.start < consumed_until || node.span.start >= input_end {
            continue;
        }
        if matches!(&node.kind, NodeKind::Environment { name } if name == "document") {
            return class_seen
                && conditional_depth == 0
                && redefined_role.is_none_or(|start| start >= node.span.start);
        }
        if node.kind != NodeKind::Command || definitions.contains(&node.span.start) {
            continue;
        }
        let command = &source[node.span.start..node.span.end];
        let mut next = tree.tokens[node.token_range.end..]
            .iter()
            .filter(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment));
        if matches!(command, "\\def" | "\\gdef" | "\\edef" | "\\xdef") {
            // Both the definition target and its parameter delimiters are read
            // without execution, including a literal \begin delimiter.
            consumed_until = next
                .find(|token| token.kind == TokenKind::OpenBrace)
                .map_or(source.len(), |token| token.span.start);
            continue;
        }
        let operands = match command {
            "\\string" | "\\meaning" | "\\show" | "\\noexpand" | "\\newif" | "\\futurelet"
            | "\\chardef" | "\\mathchardef" | "\\countdef" | "\\dimendef" | "\\skipdef"
            | "\\muskipdef" | "\\toksdef" | "\\newbox" => 1,
            "\\let" => 2,
            _ => 0,
        };
        if operands > 0 {
            for operand in 0..operands {
                let Some(mut token) = next.next() else {
                    return false;
                };
                if command == "\\let"
                    && operand == 0
                    && matches!(
                        &source[token.span.start..token.span.end],
                        "\\documentclass" | "\\begin" | "\\end"
                    )
                {
                    return false;
                }
                if command == "\\let"
                    && operand == 1
                    && &source[token.span.start..token.span.end] == "="
                {
                    let Some(value) = next.next() else {
                        return false;
                    };
                    token = value;
                }
                consumed_until = token.span.end;
            }
            continue;
        }
        if command.starts_with("\\if") {
            conditional_depth += 1;
        } else if command == "\\fi" {
            conditional_depth = conditional_depth.saturating_sub(1);
        } else if command == "\\endinput" && conditional_depth == 0 {
            input_end = node.span.end
                + source[node.span.end..]
                    .find(['\r', '\n'])
                    .unwrap_or(source.len() - node.span.end);
        } else if command == "\\end" && conditional_depth == 0 {
            return false;
        } else if command == "\\documentclass" && conditional_depth == 0 {
            let mut cursor = node.span.end;
            skip_space_comments(source, &mut cursor);
            if source.as_bytes().get(cursor) == Some(&b'[') {
                let Some((_, after)) = braced_argument(source, cursor, b'[', b']') else {
                    return false;
                };
                cursor = after;
                skip_space_comments(source, &mut cursor);
            }
            let Some((name, after)) = braced_argument(source, cursor, b'{', b'}') else {
                continue;
            };
            let name = source[name.start..name.end].trim();
            if name.is_empty() || name.contains(['\\', '{', '%', '#', '$']) {
                continue;
            }
            cursor = after;
            skip_space_comments(source, &mut cursor);
            if source.as_bytes().get(cursor) == Some(&b'[') {
                let Some((_, after)) = braced_argument(source, cursor, b'[', b']') else {
                    return false;
                };
                cursor = after;
            }
            class_seen = true;
            consumed_until = cursor;
        }
    }
    false
}

/// Every command that `literal_dependencies` interprets. Ordinary text uses
/// many more commands, which need no lookup in the binding or region indexes.
fn affects_dependencies(command: &str) -> bool {
    command.starts_with("if")
        || matches!(
            command,
            "DeclareMathOperator"
                | "ExplSyntaxOff"
                | "ExplSyntaxOn"
                | "LoadClass"
                | "LoadClassWithOptions"
                | "RequirePackage"
                | "RequirePackageWithOptions"
                | "catcode"
                | "chardef"
                | "countdef"
                | "csname"
                | "def"
                | "dimendef"
                | "documentclass"
                | "edef"
                | "endinput"
                | "fi"
                | "font"
                | "gdef"
                | "include"
                | "input"
                | "let"
                | "mathchardef"
                | "muskipdef"
                | "newbox"
                | "newif"
                | "skipdef"
                | "toksdef"
                | "usepackage"
                | "xdef"
        )
}

fn literal_dependencies(document: &Document) -> (Vec<Dependency>, Option<Gap>, usize) {
    fn contains_sorted(values: &[usize], value: usize) -> bool {
        values.binary_search(&value).is_ok()
    }
    fn insert_sorted(values: &mut Vec<usize>, value: usize) {
        if let Err(index) = values.binary_search(&value) {
            values.insert(index, value);
        }
    }
    let mut found = Vec::new();
    let mut gap = None;
    let mut conditional_depth = 0usize;
    let mut input_end = document.text.len();
    let mut consumed_until = 0usize;
    let mut bound_commands: Vec<usize> = document
        .syntax
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::MacroDefinition)
        .map(|symbol| symbol.span.start)
        .collect();
    bound_commands.sort_unstable();
    bound_commands.dedup();
    let macro_bodies = &document.regions.macro_bodies;
    let tokens = &document.syntax.tokens;
    let commands = document.regions.dependency_commands.get_or_init(|| {
        let commands = tokens.iter().enumerate().filter(|(_, token)| {
            token.kind == TokenKind::Command
                && affects_dependencies(&document.text[token.span.start + 1..token.span.end])
        });
        commands.map(|(index, _)| index).collect()
    });
    for &index in commands {
        let token = &tokens[index];
        if token.span.start >= input_end {
            break;
        }
        let command = &document.text[token.span.start + 1..token.span.end];
        if token.span.start < consumed_until
            || contains_sorted(&bound_commands, token.span.start)
            || suppressed_completion_region(document, token.span.start)
        {
            continue;
        }
        if command == "DeclareMathOperator" {
            let target = tokens[index + 1..].iter().find(|token| {
                !matches!(
                    token.kind,
                    TokenKind::Whitespace | TokenKind::Comment | TokenKind::OpenBrace
                ) && &document.text[token.span.start..token.span.end] != "*"
            });
            if target.is_none_or(|token| !contains_sorted(&bound_commands, token.span.start)) {
                gap = Some(Gap::Inputs);
            }
            continue;
        }
        let literal_font_definition = command == "font"
            && tokens[index + 1..]
                .iter()
                .find(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
                .is_some_and(|target| contains_sorted(&bound_commands, target.span.start));
        if matches!(
            command,
            "newif"
                | "chardef"
                | "mathchardef"
                | "countdef"
                | "dimendef"
                | "skipdef"
                | "muskipdef"
                | "toksdef"
                | "def"
                | "gdef"
                | "edef"
                | "xdef"
                | "let"
                | "newbox"
        ) || literal_font_definition
        {
            // Definition targets are read without expansion. In particular,
            // \newif\iffoo and \def\iffoo{...} do not open a conditional.
            let next_index = tokens[index + 1..]
                .iter()
                .position(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
                .map(|offset| index + 1 + offset);
            if let Some(target_index) = next_index.filter(|&i| tokens[i].kind == TokenKind::Command)
            {
                let target = tokens[target_index];
                insert_sorted(&mut bound_commands, target.span.start);
                // Expanded definitions can be navigated locally. Their names
                // still depend on expansion and active categories at execution.
                if &document.text[target.span.start..target.span.end] == "\\csname" {
                    gap = Some(Gap::Inputs);
                }
                if command == "let"
                    && let Some(value) = document.syntax.let_source(&document.text, target.span)
                {
                    // The meaning copied by \let is also read as a token.
                    insert_sorted(&mut bound_commands, value.start);
                }
                if matches!(command, "def" | "gdef" | "edef" | "xdef") {
                    if let Some(start) = tokens[target_index + 1..]
                        .iter()
                        .find(|token| token.kind == TokenKind::OpenBrace)
                        .map(|token| token.span.start)
                    {
                        // TeX parameter delimiters are not executed either.
                        consumed_until = start;
                    } else {
                        gap = Some(Gap::Inputs);
                    }
                }
            } else {
                // Active-character and constructed targets need execution.
                gap = Some(Gap::Inputs);
            }
            if command == "let" {
                gap = Some(Gap::Inputs);
            }
            continue;
        }
        let in_macro_body =
            !macro_bodies.spans.is_empty() && macro_bodies.contains_span(token.span);
        if command == "endinput" && conditional_depth == 0 && !in_macro_body {
            input_end = token.span.end
                + document.text[token.span.end..]
                    .find(['\r', '\n'])
                    .unwrap_or(document.text.len() - token.span.end);
        }
        if command.starts_with("if") {
            if in_macro_body {
                gap.get_or_insert(Gap::Commands);
            } else {
                conditional_depth += 1;
                gap = Some(Gap::Inputs);
            }
        }
        if command == "fi" && !in_macro_body {
            conditional_depth = conditional_depth.saturating_sub(1);
        }
        if matches!(
            command,
            "catcode" | "csname" | "let" | "ExplSyntaxOn" | "ExplSyntaxOff"
        ) {
            gap = Some(Gap::Inputs);
        }
        if !matches!(
            command,
            "input"
                | "include"
                | "usepackage"
                | "RequirePackage"
                | "RequirePackageWithOptions"
                | "documentclass"
                | "LoadClass"
                | "LoadClassWithOptions"
        ) {
            continue;
        }
        if conditional_depth > 0
            || document
                .regions
                .dependency_arguments
                .contains_span(token.span)
        {
            gap = Some(Gap::Inputs);
            continue;
        }
        let package = matches!(
            command,
            "usepackage" | "RequirePackage" | "RequirePackageWithOptions"
        );
        let class = matches!(
            command,
            "documentclass" | "LoadClass" | "LoadClassWithOptions"
        );
        let resource = package || class;
        let mut cursor = token.span.end;
        skip_space_comments(&document.text, &mut cursor);
        if resource && document.text.as_bytes().get(cursor) == Some(&b'[') {
            let Some((_, next)) = braced_argument(&document.text, cursor, b'[', b']') else {
                gap = Some(Gap::Inputs);
                continue;
            };
            cursor = next;
            skip_space_comments(&document.text, &mut cursor);
        }
        let start;
        let end;
        if document.text.as_bytes().get(cursor) == Some(&b'{') {
            let Some((span, next)) = braced_argument(&document.text, cursor, b'{', b'}') else {
                gap = Some(Gap::Inputs);
                continue;
            };
            start = span.start;
            end = span.end;
            cursor = next;
        } else if !resource && command == "input" {
            start = cursor;
            end = start
                + document.text[start..]
                    .find(|ch: char| ch.is_whitespace() || matches!(ch, '\\' | '%' | '{' | '}'))
                    .unwrap_or(document.text.len() - start);
            cursor = end;
        } else {
            gap = Some(Gap::Inputs);
            continue;
        }
        if resource {
            skip_space_comments(&document.text, &mut cursor);
            if document.text.as_bytes().get(cursor) == Some(&b'[') {
                let Some((_, next)) = braced_argument(&document.text, cursor, b'[', b']') else {
                    gap = Some(Gap::Inputs);
                    continue;
                };
                cursor = next;
            }
        }
        consumed_until = cursor;
        let raw = &document.text[start..end];
        if raw.is_empty() || raw.contains(['\\', '{', '%', '#', '$']) {
            gap = Some(Gap::Inputs);
            continue;
        }
        for name in if package {
            raw.split(',').collect::<Vec<_>>()
        } else {
            vec![raw]
        } {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                gap = Some(Gap::Inputs);
                continue;
            }
            let offset = start + name.as_ptr() as usize - raw.as_ptr() as usize + name.len()
                - name.trim_start().len();
            found.push(Dependency {
                name: if resource {
                    format!("{trimmed}.{}", if class { "cls" } else { "sty" })
                } else {
                    trimmed.to_owned()
                },
                span: Span {
                    start: offset,
                    end: offset + trimmed.len(),
                },
                missing: if resource && !trimmed.contains(['/', '\\', ':']) {
                    Gap::Commands
                } else {
                    Gap::Inputs
                },
            });
        }
    }
    (found, gap, input_end)
}

/// Find an argument boundary without executing tokens. Braces protect optional
/// closing brackets, escaped delimiters are tokens, and comments consume a line.
fn braced_argument(text: &str, start: usize, open: u8, close: u8) -> Option<(Span, usize)> {
    if text.as_bytes().get(start) != Some(&open) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut cursor = start + 1;
    let mut depth = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                cursor += 1;
                let ch = text.get(cursor..)?.chars().next()?;
                cursor += ch.len_utf8();
            }
            b'%' => {
                cursor += text[cursor..]
                    .find(['\r', '\n'])
                    .unwrap_or(text.len() - cursor);
            }
            byte if byte == close && depth == 0 => {
                return Some((
                    Span {
                        start: start + 1,
                        end: cursor,
                    },
                    cursor + 1,
                ));
            }
            b'{' => {
                depth += 1;
                cursor += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }
    None
}

fn skip_space_comments(text: &str, cursor: &mut usize) {
    loop {
        while let Some(ch) = text[*cursor..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            *cursor += ch.len_utf8();
        }
        if text.as_bytes().get(*cursor) != Some(&b'%') {
            break;
        }
        *cursor += text[*cursor..]
            .find(['\r', '\n'])
            .unwrap_or(text.len() - *cursor);
    }
}
