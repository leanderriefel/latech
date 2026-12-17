use super::*;
use std::collections::BTreeMap;

/// One reference key at the cursor. A closing brace may not exist yet.
pub(super) struct Slot<'a> {
    prefix: &'a str,
    edit: Span,
    siblings: Option<HashSet<&'a str>>,
}

impl<'a> Slot<'a> {
    pub(super) fn at(document: &'a Document, offset: usize) -> Option<Self> {
        if suppressed_completion_region(document, offset) {
            return None;
        }
        let tokens = &document.syntax.tokens;
        let cursor = tokens.partition_point(|token| token.span.start < offset);
        let mut previous = tokens[..cursor].iter().rev();
        let opening = previous.find(|token| {
            !matches!(
                token.kind,
                TokenKind::Text | TokenKind::Whitespace | TokenKind::Subscript
            )
        })?;
        if opening.kind != TokenKind::OpenBrace {
            return None;
        }
        let list = document.syntax.label_reference_list(opening.span.start)?;
        let mut left = &document.text[opening.span.end..offset];
        let tail = &document.text[offset..];
        let end = tail.find(['}', '{', '\\', '%']).unwrap_or(tail.len());
        let mut right = &tail[..end];
        let mut terminated = tail.as_bytes().get(end) == Some(&b'}');
        if !terminated && end < tail.len() && !right.contains(['\r', '\n']) {
            return None;
        }
        let siblings = list.then(|| {
            let mut used = HashSet::new();
            if let Some((before, active)) = left.rsplit_once(',') {
                used.extend(before.split(',').map(str::trim));
                left = active;
            }
            if let Some((active, after)) = right.split_once(',') {
                used.extend(after.split(',').map(str::trim));
                right = active;
                terminated = true;
            }
            used
        });
        let prefix = left.trim_start();
        if prefix.contains(['\r', '\n']) {
            return None;
        }
        // A closed key can contain spaces. With no delimiter, preserve any
        // following prose. LSP completion edits must stay on the cursor line.
        let suffix = if terminated {
            right.split(['\r', '\n']).next()?.trim_end()
        } else {
            right.split(char::is_whitespace).next()?
        };
        let edit = Span {
            start: offset - prefix.len(),
            end: offset + suffix.len(),
        };
        Some(Self {
            prefix,
            edit,
            siblings,
        })
    }

    fn accepts(&self, name: &str) -> bool {
        !name.is_empty()
            && name.starts_with(self.prefix)
            && !name.contains(['\\', '#', '$', '&', '^', '~', '\r', '\n'])
            && self
                .siblings
                .as_ref()
                .is_none_or(|used| !name.contains(',') && !used.contains(name))
    }
}

impl Project {
    pub(super) fn label_completions<'a>(
        &'a self,
        open: &'a HashMap<String, Document>,
        uri: &'a str,
        document: &'a Document,
        slot: Slot<'_>,
    ) -> CompletionReply<'a> {
        let Some(range) = document.range(slot.edit) else {
            return CompletionReply::Empty;
        };
        let component = self.component(uri);
        let local_only = self.component_gap(component) == Some(Gap::Inputs);
        let files = component.iter().filter(|&file| file == uri || !local_only);
        // Labels, unlike macros, can be referenced before their definition.
        let mut found = HashMap::<&'a str, Option<Site<'a>>>::new();
        self.each_declaration(open, files, SymbolKind::LabelDefinition, |site| {
            let name = site.occurrence().name.as_str();
            if slot.accepts(name) {
                found
                    .entry(name)
                    .and_modify(|unique| *unique = None)
                    .or_insert(Some(site));
            }
        });
        let mut matches = BTreeMap::new();
        let mut incomplete = false;
        for (name, site) in found {
            if let Some(site) = site {
                matches.insert(name, site);
                if matches.len() > MAX_COMPLETIONS {
                    matches.pop_last();
                    incomplete = true;
                }
            }
        }
        let mut detail_cache: HashMap<&'a str, Rc<str>> = HashMap::new();
        let items: Vec<_> = matches
            .into_iter()
            .map(|(name, site)| {
                let detail = if site.uri == uri {
                    CompletionText::Borrowed("Document label")
                } else {
                    let cached = Rc::clone(detail_cache.entry(site.uri).or_insert_with(|| {
                        let path = self.uri(site.uri);
                        Rc::from(format!(
                            "Project label in {}",
                            path.rsplit('/').next().unwrap_or(path)
                        ))
                    }));
                    CompletionText::Shared(cached)
                };
                CompletionItem {
                    label: CompletionText::Borrowed(name),
                    kind: 18,
                    detail: Some(detail),
                    documentation: None,
                }
            })
            .collect();
        CompletionReply::Items {
            range,
            items,
            incomplete: incomplete.then_some(true),
        }
    }
}
