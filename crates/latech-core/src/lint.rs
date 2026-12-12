use std::collections::{HashMap, HashSet};

use crate::{InputProvider, NodeKind, Span, SymbolKind, SyntaxTree, syntax};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
}

/// Per-rule reporting levels for raw-source warnings. A disabled rule has no severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintPolicy([Option<Severity>; Self::CODES.len()]);

impl Default for LintPolicy {
    fn default() -> Self {
        Self([Some(Severity::Warning); Self::CODES.len()])
    }
}

impl LintPolicy {
    pub const CATEGORY_CHANGE: &str = "L0003";
    pub const DUPLICATE_LABEL: &str = "L0010";
    pub const UNDEFINED_LABEL: &str = "L0011";
    pub const DUPLICATE_COMMAND: &str = "L0012";
    pub const PACKAGE_POSITION: &str = "L0015";
    pub const PACKAGE_OPTION_CLASH: &str = "L0016";
    pub const INCOMPATIBLE_PACKAGES: &str = "L0017";
    pub const CODES: [&str; 7] = [
        Self::CATEGORY_CHANGE,
        Self::DUPLICATE_LABEL,
        Self::UNDEFINED_LABEL,
        Self::DUPLICATE_COMMAND,
        Self::PACKAGE_POSITION,
        Self::PACKAGE_OPTION_CLASH,
        Self::INCOMPATIBLE_PACKAGES,
    ];

    fn index(code: &str) -> Option<usize> {
        Self::CODES.iter().position(|&rule| rule == code)
    }

    pub fn set(&mut self, code: &str, level: &str) -> Result<(), &'static str> {
        let index = Self::index(code).ok_or("unknown or non-configurable lint rule")?;
        self.0[index] = match level {
            "off" => None,
            "warning" => Some(Severity::Warning),
            "error" => Some(Severity::Error),
            _ => return Err("lint level must be off, warning, or error"),
        };
        Ok(())
    }

    /// Skip optional analysis for disabled warning codes.
    pub fn enabled(&self, code: &str) -> bool {
        Self::index(code).is_none_or(|index| self.0[index].is_some())
    }

    /// Resolve a warning without modifying the cached syntax tree.
    pub fn severity(&self, diagnostic: &Diagnostic) -> Option<Severity> {
        if diagnostic.severity == Severity::Warning
            && let Some(index) = Self::index(diagnostic.code)
        {
            return self.0[index];
        }
        Some(diagnostic.severity)
    }

    pub fn apply(&self, diagnostics: &mut Vec<Diagnostic>) {
        diagnostics.retain_mut(|item| {
            let Some(severity) = self.severity(item) else {
                return false;
            };
            item.severity = severity;
            true
        });
    }
}

/// Structural editor hints under ordinary LaTeX category assumptions.
/// The raw parser recovers from incomplete source and keeps scanning after
/// category-changing commands, while noting that later structure is tentative.
pub fn lint(source: &str) -> Vec<Diagnostic> {
    syntax::parse(source).diagnostics
}

/// Check the requested buffer, resolving only literal label references through
/// local inputs. An unavailable or uncertain input leaves the warning in place.
pub fn lint_with_provider(
    path: &str,
    source: &str,
    files: &mut dyn InputProvider,
) -> Vec<Diagnostic> {
    let mut tree = syntax::parse(source);
    if !tree
        .diagnostics
        .iter()
        .any(|d| d.code == LintPolicy::UNDEFINED_LABEL)
    {
        return tree.diagnostics;
    }

    let mut search = LabelSearch {
        missing: HashMap::new(),
        resolved: HashSet::new(),
        seen: HashSet::from([path.to_owned()]),
        bytes: 8 * 1024 * 1024,
        lookups: 128,
    };
    for symbol in &tree.symbols {
        if symbol.kind == SymbolKind::LabelReference && symbol.target.is_none() {
            search
                .missing
                .entry(&symbol.name)
                .or_default()
                .push(symbol.span);
        }
    }
    // A gap stops the search, retaining only labels seen before it.
    let _ = search.visit(path, source, &tree, files, 0);
    tree.diagnostics
        .retain(|d| d.code != LintPolicy::UNDEFINED_LABEL || !search.resolved.contains(&d.span));
    tree.diagnostics
}

struct LabelSearch<'a> {
    missing: HashMap<&'a str, Vec<Span>>,
    resolved: HashSet<Span>,
    seen: HashSet<String>,
    bytes: usize,
    lookups: usize,
}

impl LabelSearch<'_> {
    fn visit(
        &mut self,
        path: &str,
        text: &str,
        syntax: &SyntaxTree,
        files: &mut dyn InputProvider,
        depth: usize,
    ) -> Option<()> {
        let mut visible = vec![false; syntax.nodes.len()];
        for (i, node) in syntax.nodes.iter().enumerate() {
            visible[i] = match node.kind {
                NodeKind::Document => true,
                NodeKind::Environment { .. } => node.parent.is_some_and(|id| visible[id]),
                _ => false,
            };
        }
        let shadow = syntax
            .symbols
            .iter()
            .filter(|s| {
                s.kind == SymbolKind::MacroDefinition
                    && matches!(s.name.as_str(), "\\input" | "\\include" | "\\label")
            })
            .map(|s| s.span.start)
            .min()
            .unwrap_or(text.len());
        for symbol in &syntax.symbols {
            if symbol.kind != SymbolKind::MacroReference || !visible[symbol.scope] {
                continue;
            }
            let command = symbol.name.as_str();
            if symbol.span.start >= shadow
                || command.starts_with("\\if")
                || syntax::reads_token(command)
                || matches!(
                    command,
                    "\\includeonly" | "\\endinput" | "\\catcode" | "\\ExplSyntaxOn" | "\\csname"
                )
                || (command == "\\end"
                    && syntax::literal_argument(text, symbol.span.end)
                        .is_some_and(|(name, _, _)| name == "document"))
            {
                return None;
            }
            if !matches!(command, "\\input" | "\\include" | "\\label") {
                continue;
            }
            if symbol.target.is_some() || &text[symbol.span.start..symbol.span.end] != command {
                return None;
            }
            if command == "\\label" {
                let (name, _) = syntax::label_argument(text, symbol.span.end)?;
                if let Some(spans) = self.missing.remove(name.as_str()) {
                    self.resolved.extend(spans);
                    if self.missing.is_empty() {
                        return None;
                    }
                }
                continue;
            }
            let (name, _, _) = syntax::literal_argument(text, symbol.span.end)?;
            if depth >= 32
                || name.is_empty()
                || name.len() > 4096
                || name.starts_with('/')
                || !name
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || "._-/".contains(ch))
                || name.split('/').any(|part| part == "..")
            {
                return None;
            }
            self.lookups = self.lookups.checked_sub(1)?;
            let child = files.try_load(path, &name).ok()??;
            if self.seen.insert(child.path.clone()) {
                self.bytes = self.bytes.checked_sub(child.text.len())?;
                self.visit(
                    &child.path,
                    &child.text,
                    &syntax::parse(&child.text),
                    files,
                    depth + 1,
                )?;
            }
        }
        (shadow == text.len()).then_some(())
    }
}
