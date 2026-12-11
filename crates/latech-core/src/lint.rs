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
