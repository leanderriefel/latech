use super::{SymbolKind, parse};
use crate::{LintPolicy, Severity};

#[test]
fn forward_references_keep_the_first_label_across_duplicates_and_verbatim() {
    let source = r"\cref{ β ,missing,β }\label{ β }\label{β}\label{ β }
\verb|\ref{missing}|\begin{verbatim}\label{missing}\end{verbatim}\ref{β}";
    let mut tree = parse(r"\label{missing}\ref{missing}");
    tree.reparse(source);
    let first = source.find("β }\\label{β}").unwrap();
    let targets: Vec<_> = tree
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::LabelReference)
        .map(|s| s.target.map(|id| tree.symbols[id].span.start))
        .collect();
    assert_eq!(targets, [Some(first), None, Some(first), Some(first)]);
    let warnings: Vec<_> = tree
        .diagnostics
        .iter()
        .map(|d| (d.severity, d.code, &source[d.span.start..d.span.end]))
        .collect();
    assert_eq!(
        warnings,
        [
            (Severity::Warning, LintPolicy::UNDEFINED_LABEL, "missing"),
            (Severity::Warning, LintPolicy::DUPLICATE_LABEL, "β"),
            (Severity::Warning, LintPolicy::DUPLICATE_LABEL, "β"),
        ]
    );
    assert_eq!(tree.symbols, parse(source).symbols);
}

#[test]
fn let_values_see_the_previous_binding_and_do_not_execute_as_commands() {
    let source = r"\def\x{a}\let\x=\x\verb|\let\x=\wrong|\x
\let\c=\catcode\let\b=\begin\let\l=\label{not-a-label}
\expandafter\let\csname alias-1\endcsname=\x
\csname alias-1\endcsname";
    let tree = parse(source);
    assert!(tree.diagnostics.is_empty());
    assert!(
        !tree
            .symbols
            .iter()
            .any(|s| s.kind == SymbolKind::LabelDefinition)
    );
    let targets: Vec<_> = tree
        .symbols
        .iter()
        .filter(|s| {
            s.kind == SymbolKind::MacroReference && matches!(s.name.as_str(), "\\x" | "\\alias-1")
        })
        .map(|s| tree.symbols[s.target.unwrap()].span.start)
        .collect();
    let original = source.find("\\x").unwrap();
    let rebound = source.find("\\x=").unwrap();
    let alias = source.find("alias-1").unwrap();
    assert_eq!(targets, [original, rebound, rebound, alias]);
}
