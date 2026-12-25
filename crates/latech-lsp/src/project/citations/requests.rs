use super::*;
use latech_core::CitationCall;

#[derive(Clone, Copy)]
pub(super) enum LiteralSite {
    Item(Span),
    Resource(Span),
}

fn contains(span: Span, offset: usize) -> bool {
    span.start <= offset && offset < span.end
}

pub(super) fn literal_site(syntax: &CitationSyntax, offset: usize) -> Option<LiteralSite> {
    syntax
        .bibitems
        .iter()
        .find(|item| contains(item.key, offset))
        .map(|item| LiteralSite::Item(item.key))
        .or_else(|| {
            syntax
                .bibliographies
                .iter()
                .find(|resource| contains(resource.span, offset))
                .map(|resource| LiteralSite::Resource(resource.span))
        })
}

fn active_slot(syntax: &CitationSyntax, offset: usize) -> Option<(&CitationCall, usize)> {
    let i = syntax
        .citations
        .partition_point(|call| call.argument.end < offset);
    let call = syntax.citations.get(i)?;
    let index = call.slots.partition_point(|slot| slot.span.end < offset);
    (call.slots.get(index)?.span.start <= offset).then_some((call, index))
}

pub(super) struct KeyCompletion<'a> {
    call: &'a CitationCall,
    active: usize,
    edit: Span,
}

impl KeyCompletion<'_> {
    fn sibling_keys(&self) -> impl Iterator<Item = Span> {
        self.call
            .slots
            .iter()
            .enumerate()
            // After a missing brace, the next comma may be ordinary prose.
            .take_while(|(_, slot)| self.call.closed || slot.kind != CitationSlotKind::Dynamic)
            .filter_map(|(index, slot)| match slot.kind {
                CitationSlotKind::Key(key) if index != self.active => Some(key),
                _ => None,
            })
    }
}

pub(super) fn completion_slot(document: &Document, offset: usize) -> Option<KeyCompletion<'_>> {
    if suppressed_completion_region(document, offset) {
        return None;
    }
    let (call, active) = active_slot(document.citations(), offset)?;
    let slot = call.slots[active];
    let text = &document.text;
    if !call.closed
        && (offset == call.argument.end && offset != text.len()
            || call.slots[..active]
                .iter()
                .any(|slot| !matches!(slot.kind, CitationSlotKind::Key(_))))
    {
        return None;
    }
    let edit = match slot.kind {
        CitationSlotKind::Key(key) if key.start <= offset && offset <= key.end => key,
        CitationSlotKind::Empty => Span {
            start: offset,
            end: offset,
        },
        // An unfinished argument can absorb the rest of the paragraph. Only
        // replace a literal prefix immediately before whitespace, never prose.
        CitationSlotKind::Dynamic
            if !call.closed && text[offset..].starts_with(char::is_whitespace) =>
        {
            let prefix = text[slot.span.start..offset].trim_start();
            if !prefix
                .chars()
                .all(|ch| ch.is_alphanumeric() || "-_.:/+".contains(ch))
                || text[call.argument.start..offset].contains(['\r', '\n'])
            {
                return None;
            }
            Span {
                start: offset - prefix.len(),
                end: offset,
            }
        }
        _ => return None,
    };
    Some(KeyCompletion { call, active, edit })
}

pub(super) enum Site<'a> {
    Cite {
        uri: String,
        key: &'a str,
        span: Span,
    },
    Declaration(Definition, &'a str),
    Resource(String, Span),
}

impl Definition {
    fn identity(&self) -> &str {
        match self {
            Self::Inline(uri, _) | Self::Database(uri, _) => uri,
        }
    }

    fn location(&self, bibliography: &Bibliographies, project: &Project) -> Option<Location> {
        let (uri, range) = match self {
            Self::Inline(uri, span) => (
                project.uri(uri),
                bibliography.sources.get(uri)?.range(*span)?,
            ),
            Self::Database(identity, span) => {
                let database = bibliography.databases.get(identity)?;
                (database.uri.as_str(), database.range(*span)?)
            }
        };
        Some(Location::new(uri.parse().ok()?, range))
    }

    fn spelling<'a>(&self, bibliography: &'a Bibliographies) -> Option<&'a str> {
        match self {
            Self::Inline(uri, span) => Some(bibliography.sources.get(uri)?.slice(*span)),
            Self::Database(uri, span) => {
                let database = bibliography.databases.get(uri)?;
                Some(database.spelling(*span))
            }
        }
    }
}

impl Bibliographies {
    pub(super) fn site_at(&self, uri: &str, position: Position) -> Option<Site<'_>> {
        if self.sources.is_empty() && self.databases.is_empty() {
            return None;
        }
        let uri = self.identity(uri);
        if let Some(database) = self.databases.get(&uri) {
            let entry = database.entry_at(position)?;
            return Some(Site::Declaration(
                Definition::Database(uri, entry.span),
                database.spelling(entry.span),
            ));
        }
        let source = self.sources.get(&uri)?;
        let offset = source.offset(position)?;
        if let Some(site) = literal_site(&source.analysis, offset) {
            return Some(match site {
                LiteralSite::Item(span) => {
                    Site::Declaration(Definition::Inline(uri, span), source.slice(span))
                }
                LiteralSite::Resource(span) => Site::Resource(uri, span),
            });
        }
        let (call, active) = active_slot(&source.analysis, offset)?;
        let CitationSlotKind::Key(span) = call.slots[active].kind else {
            return None;
        };
        if !contains(span, offset) {
            return None;
        }
        Some(Site::Cite {
            uri,
            key: source.slice(span),
            span,
        })
    }

    pub(super) fn hover(&self, site: Site<'_>) -> Option<Value> {
        let (definition, range) = match site {
            Site::Cite { uri, key, span } => {
                let Binding::Unique(definition) = self.bind(&uri, key) else {
                    return None;
                };
                (definition, self.sources.get(&uri)?.range(span)?)
            }
            Site::Declaration(Definition::Database(identity, span), key) => {
                let database = self.databases.get(&identity)?;
                let unique = if self.memberships.contains_key(&identity) {
                    matches!(self.bind(&identity, key), Binding::Unique(_))
                } else {
                    database.keys(false).matching(key).take(2).count() == 1
                };
                if !unique {
                    return None;
                }
                (Definition::Database(identity, span), database.range(span)?)
            }
            _ => return None,
        };
        let text = match definition {
            Definition::Database(identity, span) => self.databases.get(&identity)?.preview(span)?,
            Definition::Inline(identity, span) => {
                let source = self.sources.get(&identity)?;
                let file = identity.rsplit('/').next()?;
                let line = source.range(span)?.start.line + 1;
                format!(
                    "Bibliography item {}\n{file} · line {line}",
                    source.slice(span)
                )
            }
        };
        Some(json!({"contents": {"kind": "plaintext", "value": text}, "range": range}))
    }

    pub(super) fn definition(&self, project: &Project, site: Site<'_>) -> Value {
        let definition = match site {
            Site::Declaration(definition, _) => definition,
            Site::Cite { uri, key, .. } => match self.bind(&uri, key) {
                Binding::Unique(definition) => definition,
                _ => return Value::Null,
            },
            Site::Resource(uri, span) => {
                return self
                    .resource_target(&uri, span)
                    .map(|target| json!({"uri": target, "range": Range::default()}))
                    .unwrap_or(Value::Null);
            }
        };
        definition
            .location(self, project)
            .map_or(Value::Null, |location| location.to_json())
    }

    pub(super) fn resource_target(&self, uri: &str, span: Span) -> Option<&str> {
        let mut result = None;
        for catalog in self.catalogs(uri) {
            let resource = catalog
                .resources
                .get(uri)?
                .iter()
                .find(|resource| resource.span == span)?;
            let target = resource.target.as_ref().ok()?;
            if result.is_some_and(|existing| existing != target) {
                return None;
            }
            result = Some(target);
        }
        Some(&self.databases.get(result?)?.uri)
    }

    pub(super) fn completion<'a>(
        &'a self,
        document: &Document,
        uri: &str,
        offset: usize,
        context: KeyCompletion<'_>,
    ) -> CompletionReply<'a> {
        let span = context.edit;
        let Some(range) = document.range(span) else {
            return CompletionReply::Null;
        };
        let prefix = &document.text[span.start..offset];
        let uri = self.identity(uri);
        // Comparing definitions respects each catalog's key case rules.
        let mut used = HashSet::new();
        for span in context.sibling_keys() {
            if let Binding::Unique(definition) =
                self.bind(&uri, &document.text[span.start..span.end])
            {
                used.insert(definition);
            }
        }
        let (candidates, mut incomplete) = self.completion_keys(&uri, prefix);
        let mut items = Vec::with_capacity(candidates.len().min(MAX_COMPLETIONS));
        for key in candidates {
            let Binding::Unique(definition) = self.bind(&uri, key) else {
                continue;
            };
            if used.contains(&definition) {
                continue;
            }
            let Some(label) = definition.spelling(self) else {
                continue;
            };
            if items.len() == MAX_COMPLETIONS {
                incomplete = true;
                break;
            }
            let detail = match &definition {
                Definition::Database(identity, span) => self
                    .databases
                    .get(identity)
                    .and_then(|database| database.summary(*span, " · "))
                    .map(CompletionText::Owned),
                Definition::Inline(..) => None,
            };
            items.push(CompletionItem {
                label: CompletionText::Borrowed(label),
                kind: 18,
                detail,
                documentation: None,
            });
        }
        CompletionReply::Items {
            range,
            items,
            incomplete: Some(incomplete),
        }
    }

    fn completion_keys<'a>(&'a self, uri: &str, prefix: &str) -> (BTreeSet<&'a str>, bool) {
        let mut names = BTreeSet::new();
        let mut examined = 0;
        let folded_prefix = prefix.to_ascii_lowercase();
        for catalog in self.catalogs(uri) {
            let inline = [&catalog.inline, &catalog.generated]
                .into_iter()
                .flat_map(|entries| {
                    entries
                        .range::<str, _>((
                            std::ops::Bound::Included(prefix),
                            std::ops::Bound::Unbounded,
                        ))
                        .map(|(key, _)| key.as_str())
                        .take_while(|key| key.starts_with(prefix))
                });
            for key in inline {
                examined += 1;
                if examined > MAX_COMPLETION_CANDIDATES {
                    return (names, true);
                }
                names.insert(key);
            }
            for (identity, classic) in &catalog.databases {
                let Some(database) = self.databases.get(identity) else {
                    continue;
                };
                let lookup = if *classic {
                    folded_prefix.as_str()
                } else {
                    prefix
                };
                for index in database.keys(*classic).prefix(lookup) {
                    examined += 1;
                    if examined > MAX_COMPLETION_CANDIDATES {
                        return (names, true);
                    }
                    names.insert(database.spelling(database.entries[index].span));
                }
            }
        }
        (names, false)
    }

    pub(super) fn references(
        &self,
        project: &Project,
        site: Site<'_>,
        include_declaration: bool,
    ) -> Result<Value, String> {
        let (target, key) = match site {
            Site::Declaration(definition, key) => (definition, key),
            Site::Cite { uri, key, .. } => match self.bind(&uri, key) {
                Binding::Unique(definition) => (definition, key),
                _ => return Ok(json!([])),
            },
            Site::Resource(..) => return Ok(json!([])),
        };
        let mut found = Vec::new();
        if include_declaration {
            found.extend(target.location(self, project));
        }
        let target_scopes = self.memberships.get(target.identity());
        for (uri, source) in &self.sources {
            let Some(scopes) = self.memberships.get(uri) else {
                continue;
            };
            let relevant = scopes
                .iter()
                .filter(|root| {
                    target_scopes.is_some_and(|target_roots| target_roots.contains(root))
                })
                .map(|&root| &self.roots[root])
                .collect::<Vec<_>>();
            if relevant.is_empty() {
                continue;
            }
            let Some(uri) = project.uri(uri).parse::<Uri>().ok() else {
                continue;
            };
            for span in citation_keys(&source.analysis, false) {
                let spelling = source.slice(span);
                if spelling.eq_ignore_ascii_case(key)
                    && relevant.iter().any(|catalog| {
                        matches!(catalog.definitions(spelling, &self.databases).as_slice(), [definition] if definition == &target)
                    })
                    && let Some(range) = source.range(span)
                {
                    if found.len() == MAX_REFERENCES {
                        return Err("citation references exceed the 256-location response limit".into());
                    }
                    found.push(Location::new(uri.clone(), range));
                }
            }
        }
        found.sort_by(|first, second| {
            (first.uri.as_str(), first.range.start).cmp(&(second.uri.as_str(), second.range.start))
        });
        Ok(json!(found))
    }

    pub(super) fn diagnostics(
        &self,
        project: &Project,
        uri: &str,
        document: &Document,
    ) -> Vec<Diagnostic> {
        if self.memberships.is_empty() && !document.is_bibliography() {
            return Vec::new();
        }
        let uri = self.identity(uri);
        if document.is_bibliography() {
            return self.database_diagnostics(project, &uri);
        }
        let Some(source) = self.sources.get(&uri) else {
            return Vec::new();
        };
        let mut issues = Vec::new();
        if self.catalogs(&uri).any(|catalog| catalog.limited) {
            issues.push(diagnostic(
                Range::default(),
                "BIB005",
                DiagnosticSeverity::WARNING,
                "Bibliography scope reached the editor declaration limit".into(),
            ));
        }
        for catalog in self.catalogs(&uri) {
            if let Some(resources) = catalog.resources.get(&uri) {
                for resource in resources {
                    let message = match &resource.target {
                        Err(error) => Some(bounded_message(error)),
                        Ok(target) if self.databases.get(target).is_some_and(|db| !db.complete) => {
                            Some("Bibliography has syntax errors or exceeds an index limit".into())
                        }
                        Ok(_) => None,
                    };
                    if let Some(message) = message
                        && let Some(range) = source.range(resource.span)
                        && !issues.iter().any(|issue: &Diagnostic| {
                            issue.range == range && issue.message == message
                        })
                    {
                        issues.push(diagnostic(
                            range,
                            "BIB001",
                            DiagnosticSeverity::WARNING,
                            message,
                        ));
                        if issues.len() == MAX_DIAGNOSTICS {
                            return issues;
                        }
                    }
                }
            }
        }
        let remaining = MAX_DIAGNOSTICS - issues.len();
        let issue = |span| self.citation_issue(project, &uri, source, span);
        let keys = citation_keys(&source.analysis, true);
        let mut checked = self.checked.borrow_mut();
        let Some((database, mut check)) = self.single_database_check(&uri) else {
            checked.remove(&uri);
            issues.extend(keys.filter_map(issue).take(remaining));
            return issues;
        };
        let keys: Vec<_> = keys.collect();
        let mut clean = match checked.get(&uri) {
            Some(previous) if previous.database == database => previous.reuse(source, &keys),
            _ => vec![false; keys.len()],
        };
        // Keys after the diagnostic limit stay unchecked for the next revision.
        issues.extend(
            keys.iter()
                .zip(&mut clean)
                .filter_map(|(&span, clean)| {
                    *clean = *clean || !check(source.slice(span));
                    if *clean { None } else { issue(span) }
                })
                .take(remaining),
        );
        let source = Rc::clone(source);
        checked.insert(
            uri,
            Checked {
                database,
                source,
                keys,
                clean,
            },
        );
        issues
    }

    fn single_database_check(
        &self,
        uri: &str,
    ) -> Option<(CheckedDatabase, impl FnMut(&str) -> bool + '_)> {
        let [root] = self.memberships.get(uri)?.as_slice() else {
            return None;
        };
        let catalog = &self.roots[*root];
        if !catalog.inline.is_empty()
            || !catalog.generated.is_empty()
            || catalog.databases.len() != 1
        {
            return None;
        }
        let (identity, &classic) = catalog.databases.first_key_value()?;
        let database = self.databases.get(identity)?;
        let keys = database.keys(classic);
        let reports_missing = catalog.complete && catalog.applies();
        let checked = CheckedDatabase {
            revision: database.keys_revision,
            classic,
            reports_missing,
        };
        let mut folded = String::new();
        let check = move |spelling: &str| {
            if spelling.len() > MAX_KEY_BYTES {
                return false;
            }
            let lookup = if classic {
                folded.clear();
                folded.push_str(spelling);
                folded.make_ascii_lowercase();
                folded.as_str()
            } else {
                spelling
            };
            let mut matching = keys.matching(lookup);
            let Some(index) = matching.next() else {
                return reports_missing;
            };
            database.spelling(database.entries[index].span) != spelling || matching.next().is_some()
        };
        Some((checked, check))
    }

    fn citation_issue(
        &self,
        project: &Project,
        uri: &str,
        source: &Source,
        span: Span,
    ) -> Option<Diagnostic> {
        let spelling = source.slice(span);
        match self.bind(uri, spelling) {
            Binding::Missing => Some(diagnostic(
                source.range(span)?,
                "BIB002",
                DiagnosticSeverity::WARNING,
                format!("Unresolved citation key {spelling:?}"),
            )),
            Binding::Ambiguous(definitions) => {
                let mut issue = diagnostic(
                    source.range(span)?,
                    "BIB003",
                    DiagnosticSeverity::WARNING,
                    format!("Ambiguous citation key {spelling:?}"),
                );
                issue.related_information = Some(
                    definitions
                        .iter()
                        .filter_map(|definition| {
                            Some(DiagnosticRelatedInformation {
                                location: definition.location(self, project)?,
                                message: "Citation key definition".into(),
                            })
                        })
                        .collect(),
                );
                Some(issue)
            }
            Binding::Unique(definition) => {
                let key = definition.spelling(self).filter(|key| *key != spelling)?;
                Some(diagnostic(
                    source.range(span)?,
                    "BIB004",
                    DiagnosticSeverity::INFORMATION,
                    format!("Bibliography spells this key {key:?}"),
                ))
            }
            Binding::Unknown => None,
        }
    }

    fn database_diagnostics(&self, project: &Project, uri: &str) -> Vec<Diagnostic> {
        if let Some(error) = self.database_errors.get(uri) {
            return vec![diagnostic(
                Range::default(),
                "BIB001",
                DiagnosticSeverity::WARNING,
                bounded_message(error),
            )];
        }
        let Some(database) = self.databases.get(uri) else {
            return Vec::new();
        };
        let mut issues = database
            .diagnostics
            .iter()
            .take(MAX_DIAGNOSTICS)
            .filter_map(|item| {
                Some(diagnostic(
                    database.range(item.location.span)?,
                    "BIB000",
                    match item.severity {
                        Severity::Error => DiagnosticSeverity::ERROR,
                        Severity::Warning => DiagnosticSeverity::WARNING,
                    },
                    bounded_message(&item.message),
                ))
            })
            .collect::<Vec<_>>();
        let mut scopes = self.catalogs(uri).peekable();
        let classic = scopes.peek().is_none()
            || scopes.any(|catalog| catalog.databases.get(uri).copied().unwrap_or(false));
        let repeats = if classic {
            &database.classic_duplicates
        } else {
            &database.exact_duplicates
        };
        for &(first, repeated) in repeats
            .iter()
            .take(MAX_DIAGNOSTICS.saturating_sub(issues.len()))
        {
            let (Some(first), Some(range), Ok(uri)) = (
                database.range(database.entries[first].span),
                database.range(database.entries[repeated].span),
                database.uri.parse(),
            ) else {
                continue;
            };
            let mut issue = diagnostic(
                range,
                "BIB003",
                DiagnosticSeverity::WARNING,
                "Repeated bibliography key".into(),
            );
            issue.related_information = Some(vec![DiagnosticRelatedInformation {
                location: Location::new(uri, first),
                message: "First definition of this key".into(),
            }]);
            issues.push(issue);
        }
        let mut seen = HashSet::new();
        for duplicate in self
            .catalogs(uri)
            .filter_map(|catalog| catalog.cross_duplicates.by_file.get(uri))
            .flatten()
        {
            if issues.len() == MAX_DIAGNOSTICS {
                break;
            }
            if !seen.insert(duplicate.span) {
                continue;
            }
            let Some(range) = database.range(duplicate.span) else {
                continue;
            };
            let mut issue = diagnostic(
                range,
                "BIB003",
                DiagnosticSeverity::WARNING,
                "Repeated key in this bibliography scope".into(),
            );
            if let Some(location) = duplicate.other.location(self, project) {
                issue.related_information = Some(vec![DiagnosticRelatedInformation {
                    location,
                    message: "Other definition of this key".into(),
                }]);
            }
            issues.push(issue);
        }
        issues
    }
}

fn citation_keys(syntax: &CitationSyntax, closed_only: bool) -> impl Iterator<Item = Span> + '_ {
    syntax
        .citations
        .iter()
        .filter(move |call| !closed_only || call.closed)
        .flat_map(|call| &call.slots)
        .filter_map(|slot| match slot.kind {
            CitationSlotKind::Key(span) => Some(span),
            _ => None,
        })
}

fn bounded_message(message: &str) -> String {
    message.chars().take(512).collect()
}

fn diagnostic(
    range: Range,
    code: &str,
    severity: DiagnosticSeverity,
    message: String,
) -> Diagnostic {
    Diagnostic {
        range,
        code: Some(NumberOrString::String(code.into())),
        severity: Some(severity),
        source: Some("latech bibliography".into()),
        message,
        ..Diagnostic::default()
    }
}
