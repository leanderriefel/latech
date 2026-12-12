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
        let command = previous
            .find(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))?;
        let list = match &document.text[command.span.start..command.span.end] {
            "\\cref" | "\\Cref" => true,
            "\\ref" | "\\eqref" | "\\pageref" | "\\autoref" | "\\nameref" | "\\vref" => false,
            _ => return None,
        };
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
    pub(super) fn label_completions(
        &self,
        open: &HashMap<String, Document>,
        uri: &str,
        document: &Document,
        slot: Slot<'_>,
    ) -> Value {
        let Some(range) = document.range(slot.edit) else {
            return json!([]);
        };
        let current = key(uri);
        let component = self.component(uri);
        let local_only = self.component_gap(&component) == Some(Gap::Inputs);
        let mut matches = BTreeMap::new();
        let mut incomplete = false;
        for (name, declarations) in &self.declarations {
            if !slot.accepts(name) {
                continue;
            }
            // Labels, unlike macros, can be referenced before their definition.
            let mut candidates = declarations.iter().filter(|target| {
                (target.uri == current || (!local_only && component.contains(&target.uri)))
                    && self
                        .document_by_key(open, &target.uri)
                        .is_some_and(|source| {
                            source.syntax.symbols[target.symbol].kind == SymbolKind::LabelDefinition
                        })
            });
            if let Some(target) = candidates.next()
                && candidates.next().is_none()
            {
                matches.insert(name, target);
                if matches.len() > MAX_COMPLETIONS {
                    matches.pop_last();
                    incomplete = true;
                }
            }
        }
        let items: Vec<_> = matches
            .into_iter()
            .map(|(name, target)| {
                let detail = if target.uri == current {
                    "Document label".to_owned()
                } else {
                    let path = self.uri(&target.uri);
                    format!(
                        "Project label in {}",
                        path.rsplit('/').next().unwrap_or(path)
                    )
                };
                json!({"label": name, "kind": 18, "detail": detail,
                "textEdit": {"range": range, "newText": name}})
            })
            .collect();
        if incomplete {
            json!({"isIncomplete": true, "items": items})
        } else {
            json!(items)
        }
    }
}
