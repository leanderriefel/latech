use super::*;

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

pub(super) fn citation_slot(
    syntax: &CitationSyntax,
    text: &str,
    offset: usize,
    completion: bool,
) -> Option<CitationSlotKind> {
    let i = syntax
        .citations
        .partition_point(|call| call.argument.end < offset);
    let call = syntax.citations.get(i)?;
    if offset < call.argument.start
        || (!contains(call.argument, offset)
            && !(completion && (call.closed || call.argument.end == text.len())))
    {
        return None;
    }
    call.slots.iter().find_map(|slot| match slot.kind {
        CitationSlotKind::Key(key) if contains(key, offset) || completion && offset == key.end => {
            Some(slot.kind)
        }
        CitationSlotKind::Empty
            if completion && slot.span.start <= offset && offset <= slot.span.end =>
        {
            Some(slot.kind)
        }
        _ => None,
    })
}

pub(super) enum Site<'a> {
    Cite(&'a str),
    Declaration(Definition, &'a str),
    Resource(Span),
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
                let i = database
                    .entries
                    .partition_point(|entry| entry.span.start < span.start);
                Some(&database.entries.get(i)?.spelling)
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
                &entry.spelling,
            ));
        }
        let source = self.sources.get(&uri)?;
        let offset = source.offset(position)?;
        if let Some(site) = literal_site(&source.analysis, offset) {
            return Some(match site {
                LiteralSite::Item(span) => {
                    Site::Declaration(Definition::Inline(uri, span), source.slice(span))
                }
                LiteralSite::Resource(span) => Site::Resource(span),
            });
        }
        let CitationSlotKind::Key(span) =
            citation_slot(&source.analysis, &source.text, offset, false)?
        else {
            return None;
        };
        Some(Site::Cite(source.slice(span)))
    }

    pub(super) fn definition(&self, project: &Project, uri: &str, site: Site<'_>) -> Value {
        let uri = self.identity(uri);
        let definition = match site {
            Site::Declaration(definition, _) => definition,
            Site::Cite(key) => match self.bind(&uri, key) {
                Binding::Unique(definition) => definition,
                _ => return Value::Null,
            },
            Site::Resource(span) => {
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

    pub(super) fn completion(
        &self,
        document: &Document,
        uri: &str,
        offset: usize,
        context: CitationSlotKind,
    ) -> Value {
        let span = match context {
            CitationSlotKind::Key(span) => span,
            _ => Span {
                start: offset,
                end: offset,
            },
        };
        let Some(range) = document.range(span) else {
            return Value::Null;
        };
        let prefix = &document.text[span.start..offset];
        let uri = self.identity(uri);
        let (candidates, mut incomplete) = self.completion_keys(&uri, prefix);
        let mut items = Vec::new();
        for key in candidates {
            let Binding::Unique(definition) = self.bind(&uri, &key) else {
                continue;
            };
            let Some(label) = definition.spelling(self) else {
                continue;
            };
            if items.len() == MAX_COMPLETIONS {
                incomplete = true;
                break;
            }
            items.push(
                json!({"label": label, "kind": 18, "textEdit": {"range": range, "newText": label}}),
            );
        }
        json!({"isIncomplete": incomplete, "items": items})
    }

    fn completion_keys(&self, uri: &str, prefix: &str) -> (BTreeSet<String>, bool) {
        let mut names = BTreeSet::new();
        let mut examined = 0;
        let folded_prefix = prefix.to_ascii_lowercase();
        for catalog in self.catalogs(uri) {
            let inline = [&catalog.inline, &catalog.generated]
                .into_iter()
                .flat_map(|entries| {
                    entries
                        .range(prefix.to_owned()..)
                        .map(|(key, _)| key)
                        .take_while(|key| key.starts_with(prefix))
                });
            for key in inline {
                examined += 1;
                if examined > MAX_COMPLETION_CANDIDATES {
                    return (names, true);
                }
                names.insert(key.clone());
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
                for (_, entries) in database
                    .keys(*classic)
                    .range(lookup.to_owned()..)
                    .take_while(|(key, _)| key.starts_with(lookup))
                {
                    for &index in entries {
                        examined += 1;
                        if examined > MAX_COMPLETION_CANDIDATES {
                            return (names, true);
                        }
                        names.insert(database.entries[index].spelling.clone());
                    }
                }
            }
        }
        (names, false)
    }

    pub(super) fn references(
        &self,
        project: &Project,
        uri: &str,
        site: Site<'_>,
        include_declaration: bool,
    ) -> Result<Value, String> {
        let (target, key) = match site {
            Site::Declaration(definition, key) => (definition, key),
            Site::Cite(key) => match self.bind(&self.identity(uri), key) {
                Binding::Unique(definition) => (definition, key),
                _ => return Ok(json!([])),
            },
            Site::Resource(_) => return Ok(json!([])),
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
        for span in citation_keys(&source.analysis, true) {
            let spelling = source.slice(span);
            let Some(range) = source.range(span) else {
                continue;
            };
            let issue = match self.bind(&uri, spelling) {
                Binding::Missing => Some(diagnostic(
                    range,
                    "BIB002",
                    DiagnosticSeverity::WARNING,
                    format!("Unresolved citation key {spelling:?}"),
                )),
                Binding::Ambiguous(definitions) => {
                    let mut issue = diagnostic(
                        range,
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
                Binding::Unique(definition) => definition
                    .spelling(self)
                    .filter(|key| *key != spelling)
                    .map(|key| {
                        diagnostic(
                            range,
                            "BIB004",
                            DiagnosticSeverity::INFORMATION,
                            format!("Bibliography spells this key {key:?}"),
                        )
                    }),
                Binding::Unknown => None,
            };
            if let Some(issue) = issue {
                issues.push(issue);
                if issues.len() == MAX_DIAGNOSTICS {
                    break;
                }
            }
        }
        issues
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
                database.range(first),
                database.range(repeated),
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
