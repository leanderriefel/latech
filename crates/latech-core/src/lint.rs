use crate::{Span, syntax};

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

/// Structural editor hints under ordinary LaTeX category assumptions.
/// The raw parser recovers from incomplete source and keeps scanning after
/// category-changing commands, while noting that later structure is tentative.
pub fn lint(source: &str) -> Vec<Diagnostic> {
    syntax::parse(source).diagnostics
}
