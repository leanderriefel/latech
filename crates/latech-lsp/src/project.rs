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

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(super) struct Target {
    uri: String,
    symbol: usize,
}

struct Instance {
    context: usize,
    points: Vec<(usize, usize)>,
}

/// Source-order positions of each included file instance and its definitions.
#[derive(Default)]
struct Reading {
    instances: HashMap<String, Vec<Instance>>,
    definitions: HashMap<Target, Vec<(usize, usize)>>,
    count: usize,
    order: usize,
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
    source_end: usize,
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
            source_end,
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
    // Requests and diagnostics that need no cross-file binding leave these
    // unset. `refresh` clears both whenever a document they index changes.
    declarations: OnceCell<HashMap<String, Vec<Target>>>,
    reading: OnceCell<Reading>,
    incomplete: HashMap<String, Gap>,
    source_ends: HashMap<String, usize>,
    binding_sources: HashMap<String, Arc<str>>,
    citations: citations::Bibliographies,
}

fn key(uri: &str) -> String {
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

    fn document_by_key<'a>(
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
        let previous_aliases = std::mem::take(&mut self.aliases);
        self.aliases = open
            .iter()
            .filter(|(_, document)| !document.is_bibliography())
            .map(|(uri, _)| (key(uri), uri.clone()))
            .collect();
        self.previous_edges = std::mem::take(&mut self.edges);
        let previous_incomplete = std::mem::take(&mut self.incomplete);
        let previous_source_ends = std::mem::take(&mut self.source_ends);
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
                self.source_ends.insert(uri.clone(), analysis.source_end);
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
        // Every dependency was resolved and loaded above, including newly
        // created files and changed disk/overlay identities. Only the derived
        // binding order can be reused when its complete inputs still match.
        if self.aliases == previous_aliases
            && self.edges == self.previous_edges
            && self.incomplete == previous_incomplete
            && self.source_ends == previous_source_ends
            && self.binding_sources.len() == self.aliases.len() + self.cached.len()
            && self.aliases.keys().chain(self.cached.keys()).all(|uri| {
                self.binding_sources
                    .get(uri)
                    .zip(self.document_by_key(open, uri))
                    .is_some_and(|(text, document)| {
                        Arc::ptr_eq(text, &document.text) || *text == document.text
                    })
            })
        {
            return;
        }
        self.binding_sources = self
            .aliases
            .keys()
            .chain(self.cached.keys())
            .filter_map(|uri| {
                Some((
                    uri.clone(),
                    Arc::clone(&self.document_by_key(open, uri)?.text),
                ))
            })
            .collect();
        self.declarations.take();
        self.reading.take();
        let children: HashSet<_> = self
            .edges
            .values()
            .flatten()
            .map(|edge| edge.target.clone())
            .collect();
        let roots: Vec<_> = seeds
            .iter()
            .filter(|uri| !children.contains(*uri))
            .cloned()
            .collect();
        self.roots = if roots.is_empty() { seeds } else { roots };
        let mut count = 0;
        for root in self.roots.clone() {
            self.reach(open, &root, &mut count, &mut HashSet::new());
        }
    }

    /// Mark files whose include traversal stops at a cycle or a limit. This
    /// visits the same instances as `read`, without indexing their symbols.
    fn reach(
        &mut self,
        open: &HashMap<String, Document>,
        uri: &str,
        count: &mut usize,
        active: &mut HashSet<String>,
    ) {
        if *count >= MAX_INSTANCES || active.len() >= MAX_DEPTH || !active.insert(uri.to_owned()) {
            self.incomplete.insert(uri.to_owned(), Gap::Inputs);
            return;
        }
        *count += 1;
        if self.document_by_key(open, uri).is_some() {
            let mut edges = self.edges.get(uri).cloned().unwrap_or_default();
            edges.sort_by_key(|edge| edge.span.start);
            for edge in &edges {
                self.reach(open, &edge.target, count, active);
            }
        }
        active.remove(uri);
    }

    fn declared<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
    ) -> impl Iterator<Item = (&'a String, &'a Document, Cow<'a, [usize]>)> {
        self.aliases
            .keys()
            .chain(self.cached.keys())
            .filter_map(move |uri| {
                let document = self.document_by_key(open, uri)?;
                let indices = if let Some(analysis) = self
                    .analysis
                    .get(uri)
                    .filter(|analysis| analysis.matches(document))
                {
                    Cow::Borrowed(analysis.declarations.as_slice())
                } else {
                    // Open documents beyond the traversal limits keep their prior
                    // conservative declaration behavior without growing the cache.
                    let source_end = self.source_ends.get(uri).copied();
                    Cow::Owned(declaration_indices(
                        document,
                        source_end.unwrap_or(document.text.len()),
                    ))
                };
                Some((uri, document, indices))
            })
    }

    fn declarations(&self, open: &HashMap<String, Document>) -> &HashMap<String, Vec<Target>> {
        self.declarations.get_or_init(|| {
            let mut declarations = HashMap::<String, Vec<Target>>::new();
            for (uri, document, indices) in self.declared(open) {
                for &index in indices.iter() {
                    let symbol = &document.syntax.symbols[index];
                    let target = Target {
                        uri: uri.clone(),
                        symbol: index,
                    };
                    if let Some(targets) = declarations.get_mut(&symbol.name) {
                        targets.push(target);
                    } else {
                        declarations.insert(symbol.name.clone(), vec![target]);
                    }
                }
            }
            declarations
        })
    }

    fn reading(&self, open: &HashMap<String, Document>) -> &Reading {
        self.reading.get_or_init(|| {
            let mut reading = Reading::default();
            for (context, root) in self.roots.iter().enumerate() {
                reading.order = 0;
                self.read(open, root, context, &mut HashSet::new(), &mut reading);
            }
            reading
        })
    }

    fn read(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        context: usize,
        active: &mut HashSet<String>,
        reading: &mut Reading,
    ) {
        if reading.count >= MAX_INSTANCES
            || active.len() >= MAX_DEPTH
            || !active.insert(uri.to_owned())
        {
            return;
        }
        reading.count += 1;
        let Some(document) = self.document_by_key(open, uri) else {
            active.remove(uri);
            return;
        };
        let source_end = self
            .source_ends
            .get(uri)
            .copied()
            .unwrap_or(document.text.len());
        let edges = self.edges.get(uri).map_or(&[][..], Vec::as_slice);
        const NO_DEFINITION: usize = usize::MAX;
        struct WalkEvent<'a> {
            offset: usize,
            definition: usize,
            edge: Option<&'a Edge>,
        }
        let mut events: Vec<WalkEvent<'_>> = document
            .syntax
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, symbol)| symbol.span.start < source_end)
            .map(|(index, symbol)| WalkEvent {
                offset: symbol.span.start,
                definition: if is_definition(symbol.kind) {
                    index
                } else {
                    NO_DEFINITION
                },
                edge: None,
            })
            .collect();
        for edge in edges {
            events.push(WalkEvent {
                offset: edge.span.start,
                definition: NO_DEFINITION,
                edge: Some(edge),
            });
        }
        events.sort_by_key(|event| (event.offset, event.edge.is_some()));
        let mut points = vec![(0, reading.order)];
        for event in events {
            reading.order += 1;
            points.push((event.offset, reading.order));
            if event.definition != NO_DEFINITION {
                let order = reading.order;
                reading
                    .definitions
                    .entry(Target {
                        uri: uri.to_owned(),
                        symbol: event.definition,
                    })
                    .or_default()
                    .push((context, order));
            }
            if let Some(edge) = event.edge {
                self.read(open, &edge.target, context, active, reading);
                reading.order += 1;
                points.push((edge.span.end, reading.order));
            }
        }
        points.sort_by_key(|point| point.0);
        reading
            .instances
            .entry(uri.to_owned())
            .or_default()
            .push(Instance { context, points });
        active.remove(uri);
    }

    fn component(&self, uri: &str) -> HashSet<String> {
        Self::component_in(&self.edges, uri)
    }

    fn component_gap(&self, component: &HashSet<String>) -> Option<Gap> {
        component
            .iter()
            .filter_map(|uri| self.incomplete.get(uri).copied())
            .max()
    }

    fn component_in(edges: &HashMap<String, Vec<Edge>>, uri: &str) -> HashSet<String> {
        let mut found = HashSet::new();
        let mut pending = vec![key(uri)];
        while let Some(uri) = pending.pop() {
            if !found.insert(uri.clone()) {
                continue;
            }
            pending.extend(
                edges
                    .get(&uri)
                    .into_iter()
                    .flatten()
                    .map(|edge| edge.target.clone()),
            );
            pending.extend(
                edges
                    .iter()
                    .filter(|(_, edges)| edges.iter().any(|edge| edge.target == uri))
                    .map(|(parent, _)| parent.clone()),
            );
        }
        found
    }

    pub(super) fn connected(&self, left: &str, right: &str) -> bool {
        self.component(left).contains(&key(right))
            || Self::component_in(&self.previous_edges, left).contains(&key(right))
    }

    fn visible(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        offset: usize,
        target: &Target,
    ) -> bool {
        let reading = self.reading(open);
        let Some(instances) = reading.instances.get(uri) else {
            return false;
        };
        let Some(definitions) = reading.definitions.get(target) else {
            return false;
        };
        !instances.is_empty()
            && instances.iter().all(|instance| {
                let at = instance.points.partition_point(|(byte, _)| *byte <= offset);
                let order = instance.points[at.saturating_sub(1)].1;
                definitions
                    .iter()
                    .any(|(context, defined)| *context == instance.context && *defined < order)
            })
    }

    fn candidates(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        kind: SymbolKind,
        name: &str,
    ) -> Vec<Target> {
        let component = self.component(uri);
        self.declarations(open)
            .get(name)
            .into_iter()
            .flatten()
            .filter(|target| {
                component.contains(&target.uri)
                    && self
                        .document(open, &target.uri)
                        .is_some_and(|doc| doc.syntax.symbols[target.symbol].kind == kind)
            })
            .cloned()
            .collect()
    }

    pub(super) fn resolve(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        symbol: usize,
    ) -> Option<Target> {
        let uri = key(uri);
        let document = self.document(open, &uri)?;
        let gap = self.component_gap(&self.component(&uri));
        self.resolve_with(open, &uri, document, symbol, gap, |kind, name| {
            self.candidates(open, &uri, kind, name)
        })
    }

    fn resolve_with(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        document: &Document,
        symbol: usize,
        gap: Option<Gap>,
        candidates: impl FnOnce(SymbolKind, &str) -> Vec<Target>,
    ) -> Option<Target> {
        let occurrence = document.syntax.symbols.get(symbol)?;
        let kind = match occurrence.kind {
            SymbolKind::MacroDefinition | SymbolKind::MacroReference => SymbolKind::MacroDefinition,
            SymbolKind::EnvironmentDefinition | SymbolKind::EnvironmentReference => {
                SymbolKind::EnvironmentDefinition
            }
            SymbolKind::LabelDefinition | SymbolKind::LabelReference => SymbolKind::LabelDefinition,
            _ => return None,
        };
        let local = if is_definition(occurrence.kind) {
            Some(symbol)
        } else {
            occurrence.target
        };
        if gap == Some(Gap::Inputs) || (gap.is_some() && kind != SymbolKind::LabelDefinition) {
            return local.map(|symbol| Target {
                uri: uri.to_owned(),
                symbol,
            });
        }
        let candidates = candidates(kind, &occurrence.name);
        if kind == SymbolKind::LabelDefinition {
            return (candidates.len() == 1).then(|| candidates[0].clone());
        }
        if let Some(local) = local {
            if document.syntax.symbols[local].scope != document.syntax.root
                || !candidates.iter().any(|candidate| candidate.uri != uri)
            {
                return Some(Target {
                    uri: uri.to_owned(),
                    symbol: local,
                });
            }
            return None;
        }
        if candidates.len() != 1 || candidates[0].uri == uri {
            return None;
        }
        let target = &candidates[0];
        self.visible(open, uri, occurrence.span.start, target)
            .then(|| target.clone())
    }

    pub(super) fn target_at(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
    ) -> Option<Target> {
        let document = self.document(open, uri)?;
        self.resolve(open, uri, document.symbol_at(document.offset(pos)?)?)
    }

    fn location(&self, open: &HashMap<String, Document>, target: &Target) -> Option<Value> {
        let document = self.document(open, &target.uri)?;
        super::location(document, self.uri(&target.uri), target.symbol)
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
        let target = self.resolve(open, uri, symbol)?;
        let document = self.document_by_key(open, &target.uri)?;
        let span = document.syntax.symbols[target.symbol].span;
        let line = document.position(span.start)?.line + 1;
        let location = if target.uri == key(uri) {
            format!("Defined at line {line}")
        } else {
            format!("Defined in `{}` at line {line}", self.uri(&target.uri))
        };
        Some((definition_category(document, span), location))
    }

    pub(super) fn definition(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
    ) -> Value {
        let Some(document) = self.document(open, uri) else {
            return Value::Null;
        };
        let Some(offset) = document.offset(pos) else {
            return Value::Null;
        };
        if let Some(edge) = self
            .edges
            .get(&key(uri))
            .into_iter()
            .flatten()
            .find(|edge| edge.span.start <= offset && offset <= edge.span.end)
        {
            return json!({"uri":self.uri(&edge.target),"range":Range::new(Position::new(0,0),Position::new(0,0))});
        }
        self.target_at(open, uri, pos)
            .and_then(|target| self.location(open, &target))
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
        let Some(target) = self.target_at(open, uri, pos) else {
            return prepare(View::Array(&[]));
        };
        let occurrences = self.occurrences(open, &target, declaration);
        let found = occurrences
            .chunk_by(|a, b| a.uri == b.uri)
            .filter_map(|group| {
                let uri = &group[0].uri;
                let document = self.document(open, uri)?;
                let uri = self.uri(uri);
                let mut range = document.ranges();
                Some(group.iter().filter_map(move |target| {
                    let span = document.syntax.symbols.get(target.symbol)?.span;
                    Some((uri, range(span)?))
                }))
            })
            .flatten();
        json::ranged_array(
            found,
            max_nodes,
            |uri, range| [("range", range), ("uri", View::String(uri))],
            prepare,
        )
    }

    fn occurrences(
        &self,
        open: &HashMap<String, Document>,
        target: &Target,
        declaration: bool,
    ) -> Vec<Target> {
        let mut found = Vec::new();
        let Some(definition) = self
            .document(open, &target.uri)
            .and_then(|document| document.syntax.symbols.get(target.symbol))
        else {
            return found;
        };
        let component = self.component(&target.uri);
        let gap = self.component_gap(&component);
        for uri in component {
            let canonical = key(&uri);
            let Some(document) = self.document(open, &canonical) else {
                continue;
            };
            // Every matching occurrence has the same name. At most three
            // declaration namespaces can resolve it; reuse their candidates
            // within this request instead of walking paths for every symbol.
            let mut candidates: Vec<(SymbolKind, Vec<Target>)> = Vec::new();
            for (symbol, occurrence) in document.syntax.symbols.iter().enumerate() {
                if occurrence.name == definition.name
                    && (!is_definition(occurrence.kind) || declaration)
                    && self
                        .resolve_with(open, &canonical, document, symbol, gap, |kind, name| {
                            if let Some((_, found)) =
                                candidates.iter().find(|(cached, _)| *cached == kind)
                            {
                                return found.clone();
                            }
                            let found = self.candidates(open, &canonical, kind, name);
                            candidates.push((kind, found.clone()));
                            found
                        })
                        .as_ref()
                        == Some(target)
                {
                    found.push(Target {
                        uri: uri.clone(),
                        symbol,
                    });
                }
            }
        }
        found.sort_by(|a, b| (&a.uri, a.symbol).cmp(&(&b.uri, b.symbol)));
        found
    }

    fn uncertain_template_binding(
        &self,
        open: &HashMap<String, Document>,
        target: &Target,
        definition: &latech_core::SymbolOccurrence,
        candidates: &[Target],
    ) -> bool {
        let reference = match definition.kind {
            SymbolKind::MacroDefinition => SymbolKind::MacroReference,
            SymbolKind::EnvironmentDefinition => SymbolKind::EnvironmentReference,
            _ => return false,
        };
        let mut delayed_reference = false;
        let mut other_binding = false;
        for uri in self.component(&target.uri) {
            let Some(document) = self.document_by_key(open, &uri) else {
                return true;
            };
            for (index, occurrence) in document.syntax.symbols.iter().enumerate() {
                if occurrence.name != definition.name {
                    continue;
                }
                let delayed = document.regions.macro_bodies.contains_span(occurrence.span);
                if occurrence.kind == definition.kind {
                    if delayed {
                        return true;
                    }
                    other_binding |= uri != target.uri || index != target.symbol;
                } else if occurrence.kind == reference && delayed {
                    delayed_reference = true;
                    if self
                        .resolve_with(open, &uri, document, index, None, |_, _| {
                            candidates.to_vec()
                        })
                        .as_ref()
                        != Some(target)
                    {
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
        let Some(target) = self.target_at(open, uri, pos) else {
            return Value::Null;
        };
        let Some(target_document) = self.document(open, &target.uri) else {
            return Value::Null;
        };
        let definition = &target_document.syntax.symbols[target.symbol];
        if self.component_gap(&self.component(uri)).is_some() {
            return Value::Null;
        }
        if definition.kind != SymbolKind::LabelDefinition {
            let syntax = &target_document.syntax;
            let binding = binding_command(&target_document.text, syntax, definition.span);
            if binding == Some("\\let")
                || (definition.kind == SymbolKind::MacroDefinition
                    && constructed_control(&target_document.text, definition.span))
                || (binding == Some("\\DeclareMathOperator")
                    && !available_operator_name(definition.name.trim_start_matches('\\')))
            {
                return Value::Null;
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
            let candidates = self.candidates(open, uri, definition.kind, &definition.name);
            if renews_existing(definition.span)
                || repeated
                || (definition.scope == syntax.root && candidates.len() > 1)
                || self.uncertain_template_binding(open, &target, definition, &candidates)
            {
                return Value::Null;
            }
        }
        let Some(document) = self.document(open, uri) else {
            return Value::Null;
        };
        document
            .offset(pos)
            .and_then(|offset| document.symbol_at(offset))
            .and_then(|symbol| document.range(document.syntax.symbols[symbol].span))
            .map_or(Value::Null, |range| json!(range))
    }

    pub(super) fn rename(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        pos: Position,
        new_name: &str,
    ) -> Value {
        if self.prepare_rename(open, uri, pos).is_null() {
            return Value::Null;
        }
        let Some(target) = self.target_at(open, uri, pos) else {
            return Value::Null;
        };
        let Some(document) = self.document(open, &target.uri) else {
            return Value::Null;
        };
        let symbol = &document.syntax.symbols[target.symbol];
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
        if self
            .component(uri)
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
        for occurrence in self.occurrences(open, &target, true) {
            let Some(document) = self.document(open, &occurrence.uri) else {
                continue;
            };
            let symbol = &document.syntax.symbols[occurrence.symbol];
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
                    .entry(self.uri(&occurrence.uri).to_owned())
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
        let component = self.component(uri);
        if self.component_gap(&component) == Some(Gap::Inputs) {
            return HashSet::new();
        }
        let Some(document) = self.document(open, uri) else {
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
        for (uri, source, indices) in self.declared(open) {
            if !component.contains(uri) {
                continue;
            }
            for &index in indices.iter() {
                let symbol = &source.syntax.symbols[index];
                if symbol.kind == SymbolKind::LabelDefinition
                    && let Some(defined) = defined.get_mut(symbol.name.as_str())
                {
                    *defined = true;
                }
            }
        }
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
        let Some(document) = self.document(open, uri) else {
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
            let current = key(uri);
            for (name, declarations) in self.declarations(open) {
                if !name.starts_with(prefix) {
                    continue;
                }
                let mut candidates = declarations.iter().filter_map(|target| {
                    if !component.contains(&target.uri) {
                        return None;
                    }
                    let source = self.document_by_key(open, &target.uri)?;
                    let symbol = &source.syntax.symbols[target.symbol];
                    (symbol.kind == kind).then_some((target, source, symbol))
                });
                let Some((target, source, symbol)) = candidates.next() else {
                    continue;
                };
                if target.uri == current
                    || candidates.next().is_some()
                    || !self.visible(open, &current, offset, target)
                {
                    continue;
                }
                let (item_kind, category) = if kind == SymbolKind::EnvironmentDefinition {
                    (7, "environment".to_owned())
                } else {
                    (3, definition_category(source, symbol.span).to_lowercase())
                };
                items.push(json!({"label":name,"kind":item_kind,"detail":format!("Project {category} (raw source) in {}",self.uri(&target.uri)),"textEdit":{"range":range,"newText":name}}));
            }
        })
    }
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
