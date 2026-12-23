use std::collections::{HashMap, HashSet};

use super::{Children, Node, NodeKind, SyntaxTree, diagnostic, trim_span};
use crate::{Diagnostic, LintPolicy, Severity, Span, TokenKind};

const BIBLATEX_CONFLICTS: &[&str] = &[
    "amsrefs",
    "backref",
    "bibtopic",
    "bibunits",
    "chapterbib",
    "cite",
    "multibib",
    "natbib",
];

fn argument<'a>(node: &Node, source: &'a str) -> Option<&'a str> {
    let raw = &source[node.span().start..node.span().end];
    match node.kind() {
        NodeKind::Group => raw.strip_prefix('{')?.strip_suffix('}'),
        NodeKind::OptionalArgument => raw.strip_prefix('[')?.strip_suffix(']'),
        _ => None,
    }
}

fn literal_options(raw: &str) -> Option<impl Iterator<Item = &str>> {
    let parts = raw
        .split(',')
        .map(str::trim_ascii)
        .filter(|s| !s.is_empty());
    parts
        .clone()
        .all(|s| {
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.=".contains(&b))
        })
        .then_some(parts)
}

#[derive(Default)]
struct Preamble<'a> {
    loaded: HashSet<&'a str>,
    forwarded: HashSet<&'a str>,
    options: HashMap<&'a str, HashSet<&'a str>>,
    options_uncertain: bool,
}

impl<'a> Preamble<'a> {
    fn load(&mut self, name: &'a str, span: Span, raw: &'a str, diagnostics: &mut Vec<Diagnostic>) {
        if self.loaded.insert(name) {
            for &other in BIBLATEX_CONFLICTS {
                if (name == "biblatex" && self.loaded.contains(other))
                    || (name == other && self.loaded.contains("biblatex"))
                {
                    diagnostics.push(diagnostic(
                        span,
                        Severity::Warning,
                        LintPolicy::INCOMPATIBLE_PACKAGES,
                        format!(
                            "Package biblatex is incompatible with {other}. Load only one of them"
                        ),
                    ));
                }
            }
        }

        // A package can install a reload handler, load dependencies with options
        // or pass options to a previous package. Restrict comparisons to known loads.
        if self.options_uncertain {
            return;
        }
        match name {
            "graphicx" => {
                self.forwarded.insert("graphics");
            }
            "hyperref" => {
                self.forwarded.insert("color");
            }
            "amsmath" | "color" | "geometry" | "graphics" | "inputenc" | "natbib" => {}
            _ => {
                self.options_uncertain = true;
                return;
            }
        }
        if self.forwarded.contains(name) {
            return;
        }
        let Some(mut options) = literal_options(raw) else {
            self.options_uncertain = true;
            return;
        };
        if let Some(first) = self.options.get(name) {
            if let Some(extra) = options.find(|opt| !first.contains(opt)) {
                diagnostics.push(diagnostic(
                    span,
                    Severity::Warning,
                    LintPolicy::PACKAGE_OPTION_CLASH,
                    format!(
                        "Option clash for package {name}. Move option {extra:?} to the first load"
                    ),
                ));
            }
        } else {
            self.options.insert(name, options.collect());
        }
    }
}

fn body(children: Children<'_>, nodes: &[Node], source: &str, diagnostics: &mut Vec<Diagnostic>) {
    for id in children {
        let node = &nodes[id];
        if node.kind() != NodeKind::Command {
            continue;
        }
        let span = node.span();
        let command = &source[span.start..span.end];
        match command {
            "\\begin" | "\\par" | "\\maketitle" | "\\section" | "\\subsection" => {}
            "\\usepackage"
            | "\\RequirePackage"
            | "\\RequirePackageWithOptions"
            | "\\PassOptionsToPackage" => {
                diagnostics.push(diagnostic(
                    span,
                    Severity::Warning,
                    LintPolicy::PACKAGE_POSITION,
                    format!("Move {command} before \\begin{{document}}"),
                ));
            }
            _ => break,
        }
    }
}

pub(super) fn check(tree: &SyntaxTree, source: &str, diagnostics: &mut Vec<Diagnostic>) {
    let mut children = tree
        .children(tree.root)
        .map(|id| (id, &tree.nodes[id]))
        .filter(|(_, node)| {
            !matches!(
                node.kind(),
                NodeKind::Comment | NodeKind::Token(TokenKind::Whitespace)
            )
        })
        .peekable();
    let mut packages = Preamble::default();
    let mut before_class = None;
    let mut have_class = false;
    while let Some((id, node)) = children.next() {
        if let Some(name) = tree.environment(node) {
            if have_class && name == "document" {
                let children = tree.children(id);
                body(children, &tree.nodes, source, diagnostics);
            }
            break;
        }
        if node.kind() != NodeKind::Command {
            break;
        }
        let command = &source[node.span().start..node.span().end];
        if command == "\\PassOptionsToPackage"
            && children
                .next_if(|(_, n)| n.kind() == NodeKind::Group)
                .is_none()
        {
            break;
        }
        let options = children
            .next_if(|(_, n)| n.kind() == NodeKind::OptionalArgument)
            .and_then(|(_, n)| argument(n, source))
            .unwrap_or_default();
        let Some((_, group)) = children.next_if(|(_, n)| n.kind() == NodeKind::Group) else {
            break;
        };
        let Some(names) = argument(group, source) else {
            break;
        };
        children.next_if(|(_, n)| n.kind() == NodeKind::OptionalArgument);
        match command {
            "\\documentclass" => {
                if have_class || !matches!(names.trim(), "article" | "book" | "report" | "letter") {
                    break;
                }
                have_class = true;
                if let Some(span) = before_class {
                    diagnostics.push(diagnostic(
                        span,
                        Severity::Warning,
                        LintPolicy::PACKAGE_POSITION,
                        "Move \\usepackage after \\documentclass",
                    ));
                }
            }
            "\\PassOptionsToPackage" => {
                let name = names.trim();
                if !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                {
                    break;
                }
                packages.forwarded.insert(name);
            }
            "\\title" | "\\author" | "\\date" => {}
            "\\usepackage" if !have_class => {
                before_class.get_or_insert(node.span());
            }
            "\\RequirePackage" if !have_class => packages.options_uncertain = true,
            "\\usepackage" | "\\RequirePackage" => {
                if !names.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b.is_ascii_whitespace() || b",-_".contains(&b)
                }) {
                    break;
                }
                let mut start = group.span().start + 1;
                let mut seen = HashSet::new();
                for part in names.split(',') {
                    let span = trim_span(
                        source,
                        Span {
                            start,
                            end: start + part.len(),
                        },
                    );
                    start += part.len() + 1;
                    let name = &source[span.start..span.end];
                    if !name.is_empty() && seen.insert(name) {
                        packages.load(name, span, options, diagnostics);
                    }
                }
            }
            _ => break,
        }
    }
}
