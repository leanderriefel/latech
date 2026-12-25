//! Recoverable, lossless source syntax under ordinary LaTeX category assumptions.
//!
//! This is an editor-facing concrete syntax tree. It does not expand macros or
//! implement TeX's mutable category-code tokenizer (`TexEngine` does that).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::{Diagnostic, Lexer, LintPolicy, Severity, Span, Token, TokenKind};

mod citations;
mod incremental;
mod names;
mod packages;
#[cfg(test)]
mod tests;
mod tokens;
pub use citations::{
    BibItem, BibliographyKind, BibliographyResource, CitationCall, CitationSlot, CitationSlotKind,
    CitationSyntax,
};

use incremental::Structure;
pub use incremental::{PreservedSyntax, SyntaxSnapshot};
use names::Class;
pub use names::{Name, NameId, Names};
use tokens::{CommandToken, Lexed, TokenizeMode, VerbatimScan, relist, tokenize_into};

pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Group,
    MacroBody,
    OptionalArgument,
    Command,
    /// [`SyntaxTree::environment`] returns the name.
    Environment,
    InlineMath,
    DisplayMath,
    Comment,
    Verbatim,
    Token(TokenKind),
}

const NO_PARENT: u32 = u32::MAX;
const TOKEN_LABEL: u32 = 9;
const ENVIRONMENT_LABEL: u32 = 1 << 31;

/// Every node uses half-open UTF-8 source offsets and indexes the unchanged
/// token sequence. Nodes are stored in source order, parents first, so the
/// descendants of a node are the nodes between it and its `after` index.
///
/// The layout is seven `u32` words: label, start, end, parent, first token,
/// token end and after. The WASM bridge copies them to its host unchanged.
/// Labels index [`Node::LABELS`]. An environment instead sets the top bit and
/// puts its name identifier in the rest. The root has the parent `u32::MAX`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Node {
    label: u32,
    start: u32,
    end: u32,
    parent: u32,
    first_token: u32,
    end_token: u32,
    after: u32,
}

impl Node {
    pub const WORDS: usize = 7;
    pub const LABELS: [NodeKind; 21] = [
        NodeKind::Document,
        NodeKind::Group,
        NodeKind::MacroBody,
        NodeKind::OptionalArgument,
        NodeKind::Command,
        NodeKind::InlineMath,
        NodeKind::DisplayMath,
        NodeKind::Comment,
        NodeKind::Verbatim,
        NodeKind::Token(TokenKind::Text),
        NodeKind::Token(TokenKind::Whitespace),
        NodeKind::Token(TokenKind::Comment),
        NodeKind::Token(TokenKind::Command),
        NodeKind::Token(TokenKind::OpenBrace),
        NodeKind::Token(TokenKind::CloseBrace),
        NodeKind::Token(TokenKind::MathShift),
        NodeKind::Token(TokenKind::Alignment),
        NodeKind::Token(TokenKind::Parameter),
        NodeKind::Token(TokenKind::Superscript),
        NodeKind::Token(TokenKind::Subscript),
        NodeKind::Token(TokenKind::Active),
    ];

    /// Index into [`Self::LABELS`], or the environment bit and a name.
    pub fn label(&self) -> u32 {
        self.label
    }

    pub fn kind(&self) -> NodeKind {
        Self::LABELS
            .get(self.label as usize)
            .copied()
            .unwrap_or(NodeKind::Environment)
    }

    pub fn environment(&self) -> Option<NameId> {
        (self.label & ENVIRONMENT_LABEL != 0).then_some(self.label & !ENVIRONMENT_LABEL)
    }

    pub fn span(&self) -> Span {
        Span {
            start: self.start as usize,
            end: self.end as usize,
        }
    }

    pub fn parent(&self) -> Option<NodeId> {
        (self.parent != NO_PARENT).then_some(self.parent as usize)
    }

    pub fn token_range(&self) -> Range<usize> {
        self.first_token as usize..self.end_token as usize
    }

    /// Index of the first later node that is not a descendant.
    pub fn after(&self) -> NodeId {
        self.after as usize
    }
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("kind", &self.kind())
            .field("span", &self.span())
            .field("parent", &self.parent())
            .field("token_range", &self.token_range())
            .field("after", &self.after)
            .finish()
    }
}

/// The label of a structural kind, or of the leaf for a token.
const fn structure_label(kind: NodeKind) -> u32 {
    match kind {
        NodeKind::Document => 0,
        NodeKind::Group => 1,
        NodeKind::MacroBody => 2,
        NodeKind::OptionalArgument => 3,
        NodeKind::Command => 4,
        NodeKind::InlineMath => 5,
        NodeKind::DisplayMath => 6,
        NodeKind::Comment => 7,
        NodeKind::Verbatim => 8,
        NodeKind::Token(token) => TOKEN_LABEL + token as u32,
        NodeKind::Environment => ENVIRONMENT_LABEL,
    }
}

const fn leaf_label(kind: TokenKind) -> u32 {
    match kind {
        TokenKind::Command => structure_label(NodeKind::Command),
        TokenKind::Comment => structure_label(NodeKind::Comment),
        other => TOKEN_LABEL + other as u32,
    }
}

/// Direct children of a node in source order.
#[derive(Clone)]
pub struct Children<'a> {
    nodes: &'a [Node],
    next: usize,
    end: usize,
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let id = self.next;
        (id < self.end).then(|| {
            self.next = self.nodes[id].after();
            id
        })
    }
}

/// Source offsets and indices fit in 32 bits throughout the tree.
fn assert_addressable(source: &str) {
    assert!(
        source.len() < ENVIRONMENT_LABEL as usize,
        "source is too large to analyze"
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// A literal control sequence binding, including macros, font selectors,
    /// and register aliases. This editor namespace does not model execution.
    MacroDefinition,
    MacroReference,
    EnvironmentDefinition,
    EnvironmentReference,
    LabelDefinition,
    LabelReference,
    Section,
}

#[derive(Debug, Clone)]
pub struct SymbolOccurrence {
    pub kind: SymbolKind,
    pub name: Name,
    /// The same spelling in the tree's name table.
    pub name_id: NameId,
    pub span: Span,
    /// Visibility scope for macro definitions; global definitions use the root.
    /// Other occurrences use their containing syntax node.
    pub scope: NodeId,
    /// Index into `SyntaxTree::symbols`, when a source definition can be found.
    pub target: Option<usize>,
    /// Section nesting level (0 for non-sections).
    pub level: u8,
}

/// Identifiers depend on the history of a tree's name table, so only compare
/// the names themselves.
impl PartialEq for SymbolOccurrence {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.name == other.name
            && self.span == other.span
            && self.scope == other.scope
            && self.target == other.target
            && self.level == other.level
    }
}

impl Eq for SymbolOccurrence {}

#[derive(Debug, Clone)]
pub struct SyntaxTree {
    pub root: NodeId,
    pub nodes: Vec<Node>,
    /// Contiguous token spans reconstruct the source byte for byte.
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<SymbolOccurrence>,
    /// Openings of label reference arguments in source order, and whether each
    /// accepts a comma list.
    reference_arguments: Vec<(usize, bool)>,
    names: Names,
}

#[derive(Debug, Clone)]
enum VerbatimRegion {
    Inline {
        span: Span,
        closed: bool,
    },
    Environment {
        span: Span,
        name: NameId,
        begin_end: usize,
        body_end: usize,
        end_start: Option<usize>,
    },
}

impl VerbatimRegion {
    fn span(&self) -> Span {
        match self {
            Self::Inline { span, .. } | Self::Environment { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MathDelimiter {
    Dollar,
    DoubleDollar,
    Parenthesis,
    Bracket,
}

#[derive(Debug, Clone, Copy)]
enum FrameKind {
    Root,
    Group,
    /// A literal text-list/alignment body starts its own math-delimiter nest.
    TextGroup,
    MacroBody,
    OptionalArgument(bool),
    Environment(NameId),
    Math(MathDelimiter),
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    node: NodeId,
    kind: FrameKind,
    opener: Span,
    protected: bool,
}

fn command_reports_unclosed_optional(command: &str) -> bool {
    matches!(
        command,
        "\\usepackage"
            | "\\RequirePackage"
            | "\\RequirePackageWithOptions"
            | "\\PassOptionsToPackage"
            | "\\documentclass"
            | "\\LoadClass"
            | "\\LoadClassWithOptions"
            | "\\section"
            | "\\subsection"
            | "\\subsubsection"
            | "\\chapter"
            | "\\part"
            | "\\paragraph"
            | "\\subparagraph"
            | "\\caption"
            | "\\includegraphics"
            | "\\rotatebox"
            | "\\scalebox"
            | "\\resizebox"
            | "\\raisebox"
            | "\\parbox"
            | "\\makebox"
            | "\\framebox"
            | "\\color"
            | "\\textcolor"
            | "\\colorbox"
            | "\\fcolorbox"
            | "\\newcolumntype"
            | "\\newcommand"
            | "\\renewcommand"
            | "\\providecommand"
            | "\\newenvironment"
            | "\\renewenvironment"
            | "\\provideenvironment"
            | "\\NewDocumentCommand"
            | "\\RenewDocumentCommand"
            | "\\ProvideDocumentCommand"
            | "\\NewDocumentEnvironment"
            | "\\RenewDocumentEnvironment"
            | "\\cite"
            | "\\citep"
            | "\\citet"
            | "\\citeauthor"
            | "\\citeyear"
            | "\\parencite"
            | "\\textcite"
            | "\\autocite"
            | "\\item"
            | "\\sqrt"
            | "\\begin"
    )
}

#[derive(Default)]
struct OpenCounts {
    groups: usize,
    /// Open environments by name identifier.
    environments: Vec<u32>,
}

impl OpenCounts {
    fn environment(&mut self, name: NameId) -> &mut u32 {
        let index = name as usize;
        if self.environments.len() <= index {
            self.environments.resize(index + 1, 0);
        }
        &mut self.environments[index]
    }

    fn add(&mut self, kind: FrameKind) {
        match kind {
            FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody => self.groups += 1,
            FrameKind::Environment(name) => *self.environment(name) += 1,
            FrameKind::Root | FrameKind::OptionalArgument(_) | FrameKind::Math(_) => {}
        }
    }

    fn remove(&mut self, kind: FrameKind) {
        match kind {
            FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody => self.groups -= 1,
            FrameKind::Environment(name) => *self.environment(name) -= 1,
            FrameKind::Root | FrameKind::OptionalArgument(_) | FrameKind::Math(_) => {}
        }
    }
}

fn diagnostic(
    span: Span,
    severity: Severity,
    code: &'static str,
    message: impl Into<String>,
) -> Diagnostic {
    Diagnostic {
        span,
        severity,
        code,
        message: message.into(),
    }
}

fn token_text(source: &str, token: Token) -> &str {
    &source[token.span.start..token.span.end]
}

fn literal_argument_span(source: &str, after_command: usize) -> Option<(Span, usize)> {
    let bytes = source.as_bytes();
    let opening = skip_raw_trivia(source, after_command);
    if bytes.get(opening) != Some(&b'{') {
        return None;
    }
    let name_start = opening + 1;
    let mut closing = name_start;
    while let Some(&byte) = bytes.get(closing) {
        if byte == b'}' {
            let raw = source.get(name_start..closing)?;
            let trimmed = raw.trim();
            let trim_start = if trimmed.is_empty() {
                0
            } else {
                raw.len() - raw.trim_start().len()
            };
            let span = Span {
                start: name_start + trim_start,
                end: name_start + trim_start + trimmed.len(),
            };
            return Some((span, closing + 1));
        }
        if matches!(byte, b'{' | b'\\' | b'%') {
            return None;
        }
        closing += 1;
    }
    None
}

fn skip_raw_trivia(source: &str, mut offset: usize) -> usize {
    let bytes = source.as_bytes();
    loop {
        while bytes.get(offset).is_some_and(u8::is_ascii_whitespace) {
            offset += 1;
        }
        if bytes.get(offset) != Some(&b'%') {
            break;
        }
        while bytes
            .get(offset)
            .is_some_and(|b| !matches!(b, b'\r' | b'\n'))
        {
            offset += 1;
        }
    }
    offset
}

/// Only literal, non-nested names are useful for raw environment recognition.
pub(crate) fn literal_argument(
    source: &str,
    after_command: usize,
) -> Option<(String, Span, usize)> {
    let (span, after) = literal_argument_span(source, after_command)?;
    Some((source[span.start..span.end].to_owned(), span, after))
}

fn is_verbatim_environment(name: &str) -> bool {
    matches!(
        name,
        "verbatim"
            | "verbatim*"
            | "Verbatim"
            | "Verbatim*"
            | "VerbatimOut"
            | "BVerbatim"
            | "LVerbatim"
            | "SaveVerbatim"
            | "lstlisting"
            | "minted"
            | "filecontents"
            | "filecontents*"
            | "comment"
            | "macrocode"
            | "macrocode*"
            | "defineJS"
            | "defineJS*"
            | "insDLJS"
            | "everbatim"
            | "verbatimsc"
    )
}

fn verbatim_environment_end(source: &str, body_start: usize, name: &str) -> Option<Span> {
    let needle = format!("\\end{{{name}}}");
    for (relative, _) in source[body_start..].match_indices(&needle) {
        let start = body_start + relative;
        if start == 0 || source.as_bytes()[start - 1] != b'\\' {
            return Some(Span {
                start,
                end: start + needle.len(),
            });
        }
    }
    None
}

fn defines_verbatim_environment(command: &str) -> bool {
    matches!(
        command,
        "\\DefineVerbatimEnvironment" | "\\lstnewenvironment" | "\\lstdefinenewenvironment"
    )
}

fn is_inline_verbatim(command: &str) -> bool {
    matches!(command, "\\verb" | "\\lstinline" | "\\mintinline")
}

fn inline_verbatim_end(source: &str, command_end: usize, command: &str) -> Option<(usize, bool)> {
    let bytes = source.as_bytes();
    let mut delimiter_at = command_end;
    if bytes.get(delimiter_at) == Some(&b'*') {
        delimiter_at += 1;
    }
    if matches!(command, "\\lstinline" | "\\mintinline") && bytes.get(delimiter_at) == Some(&b'[') {
        delimiter_at += 1;
        while let Some(&byte) = bytes.get(delimiter_at) {
            delimiter_at += 1;
            if byte == b']' {
                break;
            }
            if matches!(byte, b'\r' | b'\n') {
                return Some((delimiter_at - 1, false));
            }
        }
    }
    if command == "\\mintinline" {
        delimiter_at = skip_raw_trivia(source, delimiter_at);
        let (_, _, after_language) = literal_argument(source, delimiter_at)?;
        delimiter_at = after_language;
    }
    let Some(delimiter) = source.get(delimiter_at..).and_then(|s| s.chars().next()) else {
        return Some((source.len(), false));
    };
    if delimiter.is_whitespace() || matches!(delimiter, '%' | '}') {
        return None;
    }
    let content_start = delimiter_at + delimiter.len_utf8();
    let closing_delimiter = if delimiter == '{' { '}' } else { delimiter };
    let mut nested_braces = 0usize;
    for (relative, ch) in source[content_start..].char_indices() {
        if matches!(ch, '\r' | '\n') {
            return Some((content_start + relative, false));
        }
        if delimiter == '{' && ch == '{' {
            nested_braces += 1;
        }
        if delimiter == '{' && ch == '}' && nested_braces > 0 {
            nested_braces -= 1;
            continue;
        }
        if ch == closing_delimiter {
            return Some((content_start + relative + ch.len_utf8(), true));
        }
    }
    Some((source.len(), false))
}

fn valid_inline_verbatim(source: &str, token: Token, command: &str) -> Option<(usize, bool)> {
    let continued_name = source
        .as_bytes()
        .get(token.span.end)
        .is_some_and(|byte| matches!(byte, b'@' | b'_' | b':'));
    let (end, closed) = inline_verbatim_end(source, token.span.end, command)?;
    (!continued_name || closed).then_some((end.max(token.span.end), closed))
}

#[derive(Clone, Copy)]
enum LetOperand {
    Target { name: Span },
    Value { target: usize },
}

#[derive(Default)]
struct LetOperands {
    /// Operands by their start.
    entries: Vec<(usize, LetOperand)>,
    /// Source of each declaration, from its command to the end of its value.
    declarations: Vec<Span>,
}

impl LetOperands {
    fn record(&mut self, declaration: Span, first: Span, name: Span, value: Span) {
        debug_assert!(
            self.declarations
                .last()
                .is_none_or(|last| last.end <= declaration.start)
        );
        debug_assert!(first.start < value.start);
        self.declarations.push(declaration);
        self.entries
            .push((first.start, LetOperand::Target { name }));
        self.entries
            .push((value.start, LetOperand::Value { target: name.start }));
    }

    fn get(&self, offset: usize) -> Option<&LetOperand> {
        let i = self
            .entries
            .binary_search_by_key(&offset, |&(start, _)| start)
            .ok()?;
        Some(&self.entries[i].1)
    }
}

/// Membership test for ascending queries against ascending values.
fn ascending<T>(values: &[T], start: impl Fn(&T) -> usize) -> impl FnMut(usize) -> bool {
    let mut remaining = values.iter();
    let mut next = remaining.next().map(&start);
    move |offset| {
        while next.is_some_and(|value| value < offset) {
            next = remaining.next().map(&start);
        }
        next == Some(offset)
    }
}

/// [`inside_span`] for ascending offsets.
fn inside_spans(spans: &[Span]) -> impl FnMut(usize) -> bool {
    let mut remaining = spans.iter().copied();
    let mut span = remaining.next();
    move |offset| {
        while let Some(current) = span {
            if offset < current.end {
                return current.start <= offset;
            }
            span = remaining.next();
        }
        false
    }
}

#[inline]
fn is_operand(operands: &LetOperands, offset: usize) -> bool {
    operands.get(offset).is_some()
}

#[inline]
fn sorted_contains(values: &[usize], value: usize) -> bool {
    values.last().is_some_and(|&last| value <= last) && values.binary_search(&value).is_ok()
}

fn sorted_insert(values: &mut Vec<usize>, value: usize) {
    if values.last().is_none_or(|&last| last < value) {
        values.push(value);
    } else if let Err(index) = values.binary_search(&value) {
        values.insert(index, value);
    }
}

fn control_trivia(source: &str, at: usize) -> Option<usize> {
    let end = skip_raw_trivia(source, at);
    // A blank line contributes a \par token. Neither comments nor indentation
    // on the next line are blank lines.
    let skipped = source.get(at..end)?.trim_end_matches([' ', '\t']);
    (!skipped.lines().skip(1).any(|line| line.trim().is_empty())).then_some(end)
}

fn literal_control(source: &str, start: usize) -> Option<Span> {
    let token = Lexer::new(source.get(start..)?).next()?;
    (token.kind == TokenKind::Command && !source.as_bytes().get(start + 1)?.is_ascii_whitespace())
        .then_some(Span {
            start,
            end: start + token.span.end,
        })
}

/// A control sequence or one literal character token, as read by \let.
fn literal_token(source: &str, start: usize) -> Option<Span> {
    if let Some(span) = literal_control(source, start) {
        return Some(span);
    }
    let token = Lexer::new(source.get(start..)?).next()?;
    if matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment) {
        return None;
    }
    let ch = source.get(start..)?.chars().next()?;
    Some(Span {
        start,
        end: start + ch.len_utf8(),
    })
}

fn extend_let_name(source: &str, span: Span) -> Span {
    if source.as_bytes().get(span.start) != Some(&b'\\') {
        return span;
    }
    let rest = &source[span.end..];
    let starts_continuation = rest.as_bytes().first().is_some_and(|byte| {
        matches!(byte, b'@' | b'_' | b':')
            && rest.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic)
    });
    let symbol_prefix = matches!(&source[span.start..span.end], "\\@" | "\\_" | "\\:")
        && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    if starts_continuation || symbol_prefix {
        let extra = rest
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'@' | b'_' | b':'))
            .count();
        Span {
            start: span.start,
            end: span.end + extra,
        }
    } else {
        span
    }
}

fn let_value(source: &str, target: Span) -> Option<Span> {
    let mut at = control_trivia(source, target.end)?;
    if source.as_bytes().get(at) == Some(&b'=') {
        at = control_trivia(source, at + 1)?;
    }
    let value = literal_token(source, at)?;
    Some(extend_let_name(source, value))
}

/// The navigable part of a name and the token that ends the operand coincide
/// for a direct command, but differ in \csname Parent-4\endcsname.
struct ControlTarget {
    name: Span,
    last: Span,
}

fn constructed_name(source: &str, opening: Span) -> Option<ControlTarget> {
    if source.get(opening.start..opening.end)? != "\\csname" {
        return None;
    }
    let start = control_trivia(source, opening.end)?;
    // Whitespace inside a name (even a trailing space) is significant. Keep
    // only a contiguous, literal spelling under ordinary category assumptions.
    let end = start
        + source[start..]
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"@:/+*-._".contains(byte))
            .count();
    if start == end {
        return None;
    }
    let last = literal_control(source, end)?;
    (&source[last.start..last.end] == "\\endcsname").then_some(ControlTarget {
        name: Span { start, end },
        last,
    })
}

fn significant(tokens: &[Token]) -> impl Iterator<Item = &Token> {
    tokens
        .iter()
        .rev()
        .filter(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
}

fn read_unexpanded<'a>(
    source: &str,
    mut previous: impl Iterator<Item = &'a Token>,
    operands: &LetOperands,
) -> bool {
    let command = |token: &Token| {
        (token.kind == TokenKind::Command && !is_operand(operands, token.span.start))
            .then(|| token_text(source, *token))
    };
    previous.next().and_then(command).is_some_and(reads_token)
        || previous.next().and_then(command) == Some("\\ifx")
}

pub(crate) fn reads_token(command: &str) -> bool {
    matches!(
        command,
        "\\string"
            | "\\meaning"
            | "\\show"
            | "\\noexpand"
            | "\\futurelet"
            | "\\ifdefined"
            | "\\ifx"
            | "\\afterassignment"
            | "\\aftergroup"
            | "\\expandafter"
            | "\\let"
            | "\\def"
            | "\\gdef"
            | "\\edef"
            | "\\xdef"
    )
}

/// Number of following tokens a read/unexpanded prefix consumes before the
/// next token is executed again.
fn read_operand_count(command: &str) -> usize {
    match command {
        "\\string" | "\\meaning" | "\\show" | "\\showthe" | "\\noexpand" | "\\futurelet"
        | "\\ifdefined" | "\\afterassignment" | "\\aftergroup" | "\\expandafter" => 1,
        "\\ifx" => 2,
        _ => 0,
    }
}

fn command_blocks_optional_argument(command: &str) -> bool {
    command.starts_with("\\if")
        || command.contains("ifnext")
        || command.contains("ifbrack")
        || read_operand_count(command) > 0
        || matches!(
            command,
            "\\relax"
                | "\\protect"
                | "\\csname"
                | "\\endcsname"
                | "\\bgroup"
                | "\\egroup"
                | "\\begingroup"
                | "\\endgroup"
                | "\\begin"
                | "\\end"
                | "\\let"
                | "\\def"
                | "\\gdef"
                | "\\edef"
                | "\\xdef"
                | "\\left"
                | "\\right"
                | "\\middle"
                | "\\big"
                | "\\Big"
                | "\\bigg"
                | "\\Bigg"
                | "\\bigl"
                | "\\bigr"
                | "\\Bigl"
                | "\\Bigr"
                | "\\biggl"
                | "\\biggr"
                | "\\Biggl"
                | "\\Biggr"
                | "\\bigm"
                | "\\Bigm"
                | "\\biggm"
                | "\\Biggm"
                | "\\mathopen"
                | "\\mathclose"
                | "\\mathinner"
                | "\\mathord"
                | "\\mathbin"
                | "\\mathrel"
                | "\\mathop"
                | "\\mathpunct"
                | "\\tt"
                | "\\ttfamily"
                | "\\rm"
                | "\\rmfamily"
                | "\\it"
                | "\\itshape"
                | "\\bf"
                | "\\bfseries"
                | "\\sf"
                | "\\sffamily"
                | "\\sl"
                | "\\slshape"
                | "\\sc"
                | "\\scshape"
                | "\\mdseries"
                | "\\normalfont"
                | "\\upshape"
                | "\\em"
                | "\\tiny"
                | "\\scriptsize"
                | "\\footnotesize"
                | "\\small"
                | "\\normalsize"
                | "\\large"
                | "\\Large"
                | "\\LARGE"
                | "\\huge"
                | "\\Huge"
        )
}

fn valid_environment_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('#')
}

/// A logical command name including a literal expl3 `_`/`:` suffix. Ordinary
/// TeX still tokenizes the suffix separately; only exact known names use this.
fn extended_command_name(source: &str, token: Token) -> Option<&str> {
    let bytes = source.as_bytes();
    let mut end = token.span.end;
    while bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'@'))
    {
        end += 1;
    }
    (end > token.span.end).then(|| &source[token.span.start..end])
}

/// Whether a byte can continue a command name under package or expl3
/// conventions.
fn continues_command_name(source: &str, end: usize) -> bool {
    source
        .as_bytes()
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'@'))
}

/// Literal command name span including contiguous suffix bytes that can be
/// letters under LaTeX package or expl3 conventions. Tokens keep their
/// ordinary category boundaries; only symbol spans use this extent.
fn extended_command_span(source: &str, token: Token) -> Span {
    if token.kind != TokenKind::Command {
        return token.span;
    }
    let bytes = source.as_bytes();
    if bytes.get(token.span.start) != Some(&b'\\') {
        return token.span;
    }
    let control_word = bytes
        .get(token.span.start + 1)
        .is_some_and(u8::is_ascii_alphabetic);
    if !control_word
        && !matches!(
            &source[token.span.start..token.span.end],
            "\\@" | "\\_" | "\\:"
        )
    {
        return token.span;
    }
    let mut end = token.span.end;
    while bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'@' | b'_' | b':'))
    {
        end += 1;
    }
    Span {
        start: token.span.start,
        end,
    }
}

fn text_extends_command_name(tokens: &[Token], source: &str, index: usize) -> bool {
    let Some(token) = tokens.get(index).copied() else {
        return false;
    };
    if token.kind != TokenKind::Text {
        return false;
    }
    let mut start = token.span.start;
    let mut previous = index;
    while previous > 0 {
        let prior = tokens[previous - 1];
        if prior.kind == TokenKind::Command {
            let span = extended_command_span(source, prior);
            return span.end > start && span.start < token.span.end;
        }
        let text = &source[prior.span.start..prior.span.end];
        if text
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'@' | b'_' | b':'))
        {
            start = prior.span.start;
            previous -= 1;
        } else {
            break;
        }
    }
    false
}

fn let_declaration(
    source: &str,
    token: Token,
    previous: &[Token],
    operands: &LetOperands,
    brace_depth: usize,
) -> Option<(Span, ControlTarget, Span)> {
    let at = control_trivia(source, token.span.end)?;
    let first = literal_token(source, at)?;
    let first_is_command = source.as_bytes().get(first.start) == Some(&b'\\');
    if !first_is_command && matches!(&source[first.start..first.end], "{" | "}") {
        return None;
    }
    let mut target = if first_is_command {
        control_target(source, previous, operands, first)?
    } else {
        ControlTarget {
            name: first,
            last: first,
        }
    };
    if first_is_command && target.name == first {
        let extended = extend_let_name(source, first);
        target.name = extended;
        target.last = extended;
    }
    let value = let_value(source, target.last)?;
    if brace_depth > 0 && matches!(&source[value.start..value.end], "{" | "}") {
        return None;
    }
    Some((first, target, value))
}

fn control_target(
    source: &str,
    previous: &[Token],
    operands: &LetOperands,
    first: Span,
) -> Option<ControlTarget> {
    let mut prior = significant(previous).peekable();
    if let Some(token) = prior.peek()
        && token.kind == TokenKind::Command
        && !is_operand(operands, token.span.start)
        && token_text(source, **token) == "\\expandafter"
    {
        prior.next();
        if read_unexpanded(source, prior, operands) {
            return None;
        }
        return constructed_name(source, first);
    }
    if read_unexpanded(source, prior, operands) {
        return None;
    }
    Some(ControlTarget {
        name: first,
        last: first,
    })
}

#[inline(never)]
fn detect_verbatim_regions(
    candidates: &[Token],
    source: &str,
    scan: &VerbatimScan,
    operands: &LetOperands,
    names: &mut Names,
) -> Vec<VerbatimRegion> {
    let mut regions = Vec::new();
    let mut region_end = 0usize;
    for token in candidates.iter().copied() {
        if token.span.start < region_end
            || is_operand(operands, token.span.start)
            || scan.skips(token.span.start)
        {
            continue;
        }
        let command = token_text(source, token);
        if is_inline_verbatim(command) {
            let continued_name = source
                .as_bytes()
                .get(token.span.end)
                .is_some_and(|byte| matches!(byte, b'@' | b'_' | b':'));
            if let Some((end, closed)) = inline_verbatim_end(source, token.span.end, command)
                && (!continued_name || closed)
            {
                let end = end.max(token.span.end);
                regions.push(VerbatimRegion::Inline {
                    span: Span {
                        start: token.span.start,
                        end,
                    },
                    closed,
                });
                region_end = end;
            }
        } else if command == "\\begin"
            && let Some((name_span, begin_end)) = literal_argument_span(source, token.span.end)
            && scan.is_verbatim_environment(&source[name_span.start..name_span.end])
        {
            let name = &source[name_span.start..name_span.end];
            let ending = verbatim_environment_end(source, begin_end, name);
            let body_end = ending.map_or(source.len(), |span| span.start);
            let end = ending.map_or(source.len(), |span| span.end);
            regions.push(VerbatimRegion::Environment {
                span: Span {
                    start: token.span.start,
                    end,
                },
                name: names.intern(name),
                begin_end,
                body_end,
                end_start: ending.map(|span| span.start),
            });
            region_end = end;
        }
    }
    regions
}

fn verbatim_token_is_harmless(token: Token, source: &str) -> bool {
    match token.kind {
        TokenKind::Command | TokenKind::OpenBrace | TokenKind::CloseBrace => false,
        TokenKind::Text if token.span.end - token.span.start == 1 => {
            !matches!(source.as_bytes()[token.span.start], b'[' | b']')
        }
        _ => true,
    }
}

#[inline(never)]
fn verbatim_bodies_are_harmless(
    tokens: &[Token],
    source: &str,
    regions: &[VerbatimRegion],
) -> bool {
    for region in regions {
        match region {
            VerbatimRegion::Inline { span, .. } => {
                let start = tokens.partition_point(|token| token.span.start < span.start);
                let mut i = start + 1;
                while let Some(&token) = tokens.get(i) {
                    if token.span.start >= span.end {
                        break;
                    }
                    if !verbatim_token_is_harmless(token, source) {
                        return false;
                    }
                    i += 1;
                }
            }
            VerbatimRegion::Environment {
                begin_end,
                body_end,
                ..
            } => {
                let mut i = tokens.partition_point(|token| token.span.start < *begin_end);
                while let Some(&token) = tokens.get(i) {
                    if token.span.start >= *body_end {
                        break;
                    }
                    if token.span.end > *body_end || !verbatim_token_is_harmless(token, source) {
                        return false;
                    }
                    i += 1;
                }
            }
        }
    }
    true
}

#[inline(never)]
fn collapse_verbatim_regions(tokens: &mut Vec<Token>, regions: &[VerbatimRegion]) -> bool {
    let mut read = 0usize;
    let mut write = 0usize;
    for region in regions {
        let start = region.span().start;
        let start_i = tokens.partition_point(|token| token.span.start < start);
        if start_i < read
            || tokens
                .get(start_i)
                .is_none_or(|token| token.span.start != start)
        {
            return false;
        }
        if write != read {
            tokens.copy_within(read..start_i, write);
        }
        write += start_i - read;
        read = start_i;
        match region {
            VerbatimRegion::Inline { span, .. } => {
                let command = tokens[read];
                read += 1;
                let mut crossing = None;
                while read < tokens.len() && tokens[read].span.start < span.end {
                    let token = tokens[read];
                    if token.span.end > span.end {
                        if token.kind != TokenKind::Text {
                            return false;
                        }
                        crossing = Some(Token {
                            kind: TokenKind::Text,
                            span: Span {
                                start: span.end,
                                end: token.span.end,
                            },
                        });
                    }
                    read += 1;
                }
                tokens[write] = command;
                write += 1;
                if command.span.end < span.end {
                    tokens[write] = Token {
                        kind: TokenKind::Text,
                        span: Span {
                            start: command.span.end,
                            end: span.end,
                        },
                    };
                    write += 1;
                }
                if let Some(remainder) = crossing {
                    if write < read {
                        tokens[write] = remainder;
                        write += 1;
                    } else if write == read {
                        tokens.insert(write, remainder);
                        write += 1;
                        read += 1;
                    } else {
                        return false;
                    }
                }
            }
            VerbatimRegion::Environment {
                span,
                begin_end,
                body_end,
                end_start,
                ..
            } => {
                let begin_i = tokens.partition_point(|token| token.span.start < *begin_end);
                if begin_i <= read
                    || tokens
                        .get(begin_i - 1)
                        .is_none_or(|token| token.span.end != *begin_end)
                {
                    return false;
                }
                if write != read {
                    tokens.copy_within(read..begin_i, write);
                }
                write += begin_i - read;
                read = begin_i;
                let body_i = tokens.partition_point(|token| token.span.start < *body_end);
                if body_i < read
                    || (body_i > read
                        && tokens
                            .get(body_i - 1)
                            .is_some_and(|token| token.span.end > *body_end))
                {
                    return false;
                }
                read = body_i;
                if *begin_end < *body_end {
                    tokens[write] = Token {
                        kind: TokenKind::Text,
                        span: Span {
                            start: *begin_end,
                            end: *body_end,
                        },
                    };
                    write += 1;
                }
                if let Some(end_start) = end_start {
                    if read >= tokens.len() || tokens[read].span.start != *end_start {
                        return false;
                    }
                    let end_i = tokens.partition_point(|token| token.span.start < span.end);
                    if end_i <= read
                        || tokens
                            .get(end_i - 1)
                            .is_none_or(|token| token.span.end != span.end)
                    {
                        return false;
                    }
                    if write != read {
                        tokens.copy_within(read..end_i, write);
                    }
                    write += end_i - read;
                    read = end_i;
                } else if read != tokens.len() {
                    return false;
                }
            }
        }
    }
    let len = tokens.len();
    if write != read {
        tokens.copy_within(read..len, write);
    }
    write += len - read;
    tokens.truncate(write);
    true
}

fn verbatim_regions_are_live(
    regions: &[VerbatimRegion],
    tokens: &[Token],
    mates: &DelimiterMates,
    protection: &Protection,
) -> bool {
    let mut opaque = inside_spans(&protection.opaque);
    let mut opens = protection.body_opens.iter().copied().peekable();
    let mut protected_until = 0;
    regions.iter().all(|region| {
        let offset = region.span().start;
        while let Some(open) = opens.next_if(|&open| open <= offset) {
            let index = token_after(tokens, open);
            if tokens
                .get(index)
                .is_some_and(|token| token.span.start == open)
            {
                let end = mates
                    .group(index)
                    .map_or(usize::MAX, |close| tokens[close].span.end);
                protected_until = protected_until.max(end);
            }
        }
        offset >= protected_until && !opaque(offset)
    })
}

fn skip_trivia(tokens: &[Token], mut i: usize) -> usize {
    while tokens
        .get(i)
        .is_some_and(|t| matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
    {
        i += 1;
    }
    i
}

const NO_MATE: u32 = u32::MAX;

/// Matching braces and single brackets by token index. Edits that keep every
/// token's kind keep these too.
#[derive(Default)]
struct DelimiterMates {
    /// Brace tokens in source order.
    braces: Vec<u32>,
    /// The closing brace of each matched opening brace.
    closings: Vec<u32>,
    brackets: Vec<(u32, u32)>,
}

impl DelimiterMates {
    fn new(tokens: &[Token], source: &str, marks: &[u32]) -> Self {
        let mut mates = Self::default();
        let mut brace_stack = Vec::new();
        let mut bracket_stack = Vec::new();
        let bytes = source.as_bytes();
        for &i in marks {
            let token = tokens[i as usize];
            match token.kind {
                TokenKind::OpenBrace => {
                    brace_stack.push(mates.braces.len());
                    mates.braces.push(i);
                    mates.closings.push(NO_MATE);
                }
                TokenKind::CloseBrace => {
                    if let Some(open) = brace_stack.pop() {
                        mates.closings[open] = i;
                    }
                    mates.braces.push(i);
                    mates.closings.push(NO_MATE);
                }
                TokenKind::Text if bytes[token.span.start] == b'[' => {
                    bracket_stack.push(mates.brackets.len());
                    mates.brackets.push((i, NO_MATE));
                }
                TokenKind::Text => {
                    if let Some(open) = bracket_stack.pop() {
                        mates.brackets[open].1 = i;
                    }
                }
                _ => {}
            }
        }
        mates.brackets.retain(|&(_, close)| close != NO_MATE);
        mates
    }

    fn group(&self, opening: usize) -> Option<usize> {
        let index = self.braces.binary_search(&(opening as u32)).ok()?;
        let close = self.closings[index];
        (close != NO_MATE).then_some(close as usize)
    }

    fn optional_after(&self, opening: usize) -> Option<usize> {
        self.brackets
            .binary_search_by_key(&(opening as u32), |&(open, _)| open)
            .ok()
            .map(|index| self.brackets[index].1 as usize + 1)
    }

    fn next_brace(&self, from: usize) -> Option<usize> {
        self.braces
            .get(
                self.braces
                    .partition_point(|&index| (index as usize) < from),
            )
            .map(|&index| index as usize)
    }

    /// Whether a closing brace after `from` has no opening brace after `from`.
    fn closes_after(&self, tokens: &[Token], from: usize) -> bool {
        let mut at = from;
        while let Some(brace) = self.next_brace(at) {
            if tokens[brace].kind == TokenKind::CloseBrace {
                return true;
            }
            let Some(close) = self.group(brace) else {
                return false;
            };
            at = close + 1;
        }
        false
    }
}

#[derive(Clone, Copy)]
enum LatexDeclaration {
    Command,
    Environment,
    DocumentCommand,
    DocumentEnvironment,
    MathOperator,
}

impl LatexDeclaration {
    // biblatex uses the \newcommand argument grammar for its own named
    // macros. Only the replacement is a template in our control-sequence index.
    fn body_syntax(command: &str) -> Option<Self> {
        match command {
            "\\newbibmacro" | "\\renewbibmacro" | "\\providebibmacro" => Some(Self::Command),
            _ => Self::parse(command),
        }
    }

    fn parse(command: &str) -> Option<Self> {
        match command {
            "\\newcommand" | "\\renewcommand" | "\\providecommand" | "\\DeclareRobustCommand" => {
                Some(Self::Command)
            }
            "\\newenvironment" | "\\renewenvironment" | "\\provideenvironment" => {
                Some(Self::Environment)
            }
            "\\DeclareMathOperator" => Some(Self::MathOperator),
            "\\NewDocumentCommand"
            | "\\RenewDocumentCommand"
            | "\\ProvideDocumentCommand"
            | "\\DeclareDocumentCommand"
            | "\\NewExpandableDocumentCommand"
            | "\\RenewExpandableDocumentCommand"
            | "\\ProvideExpandableDocumentCommand"
            | "\\DeclareExpandableDocumentCommand" => Some(Self::DocumentCommand),
            "\\NewDocumentEnvironment"
            | "\\RenewDocumentEnvironment"
            | "\\ProvideDocumentEnvironment"
            | "\\DeclareDocumentEnvironment" => Some(Self::DocumentEnvironment),
            _ => None,
        }
    }

    fn is_command(self) -> bool {
        matches!(
            self,
            Self::Command | Self::DocumentCommand | Self::MathOperator
        )
    }

    fn has_signature(self) -> bool {
        matches!(self, Self::DocumentCommand | Self::DocumentEnvironment)
    }

    fn name_index(self, tokens: &[Token], source: &str, mut next: usize) -> usize {
        loop {
            let Some(token) = tokens.get(next).copied() else {
                break;
            };
            let text = token_text(source, token);
            if (text == "*" || (text.starts_with('<') && text.ends_with('>')))
                && !self.has_signature()
            {
                next = skip_trivia(tokens, next + 1);
            } else {
                break;
            }
        }
        next
    }
}

#[derive(Default, PartialEq, Eq)]
struct Protection {
    body_opens: Vec<usize>,
    opaque: Vec<Span>,
    verbatim_environments: HashSet<String>,
}

impl Protection {
    fn add_opaque(&mut self, span: Span) {
        if span.start < span.end {
            self.opaque.push(span);
        }
    }

    fn finish(&mut self) {
        self.body_opens.sort_unstable();
        self.body_opens.dedup();
        self.opaque.sort_unstable_by_key(|span| span.start);
        if self.opaque.is_empty() {
            return;
        }
        let mut write = 0usize;
        for read in 0..self.opaque.len() {
            let span = self.opaque[read];
            if write > 0 {
                let last = &mut self.opaque[write - 1];
                if span.start <= last.end {
                    last.end = last.end.max(span.end);
                    continue;
                }
            }
            self.opaque[write] = span;
            write += 1;
        }
        self.opaque.truncate(write);
    }

    fn protected_spans(&self, tokens: &[Token], mates: &DelimiterMates) -> Vec<Span> {
        let mut spans = self.opaque.clone();
        if !mates.braces.is_empty() {
            for &open in &self.body_opens {
                let i = tokens.partition_point(|token| token.span.start < open);
                if tokens.get(i).is_some_and(|token| token.span.start == open)
                    && let Some(close) = mates.group(i)
                {
                    spans.push(Span {
                        start: open,
                        end: tokens[close].span.end,
                    });
                }
            }
        }
        spans.sort_unstable_by_key(|span| span.start);
        merge_spans(&spans)
    }
}

fn next_significant_index(tokens: &[Token], from: usize) -> Option<usize> {
    let index = skip_trivia(tokens, from);
    (index < tokens.len()).then_some(index)
}

const EXPL3_BODY_COMMANDS: &[&str] = &[
    "\\cs_new:Npn",
    "\\cs_new_protected:Npn",
    "\\cs_set:Npn",
    "\\cs_set_protected:Npn",
    "\\cs_gset:Npn",
    "\\cs_gset_protected:Npn",
    "\\cs_new:Nn",
    "\\cs_set:Nn",
    "\\cs_gset:Nn",
    "\\tl_set:Nn",
    "\\tl_set:Nx",
    "\\tl_put_right:Nn",
    "\\tl_put_right:Nx",
    "\\tl_put_left:Nn",
    "\\tl_put_left:Nx",
    "\\tl_gput_right:Nn",
    "\\tl_gput_left:Nn",
    "\\tl_const:Nn",
    "\\tl_const:Nx",
];

fn protect_template_body(
    protection: &mut Protection,
    tokens: &[Token],
    mates: &DelimiterMates,
    from_index: usize,
) {
    let Some(next) = next_significant_index(tokens, from_index) else {
        return;
    };
    let Some(body) = mates.next_brace(next) else {
        return;
    };
    if tokens[body].kind != TokenKind::OpenBrace {
        return;
    }
    protection.add_opaque(Span {
        start: tokens[next].span.start,
        end: tokens[body].span.start,
    });
    protection.body_opens.push(tokens[body].span.start);
}

fn protect_following_groups(
    protection: &mut Protection,
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    mut from_index: usize,
    max_groups: usize,
) {
    let mut protected = 0usize;
    while protected < max_groups {
        let Some(index) = next_significant_index(tokens, from_index) else {
            break;
        };
        let token = tokens[index];
        match token.kind {
            TokenKind::OpenBrace => {
                protection.body_opens.push(token.span.start);
                protected += 1;
                let Some(close) = mates.group(index) else {
                    break;
                };
                from_index = close + 1;
            }
            TokenKind::Text if token_text(source, token) == "[" => {
                let Some(after) = mates.optional_after(index) else {
                    break;
                };
                from_index = after;
            }
            TokenKind::Text => {
                let text = token_text(source, token);
                if text == "*" || (text.starts_with('<') && text.ends_with('>')) {
                    from_index = index + 1;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
}

fn protect_argument_groups(
    protection: &mut Protection,
    tokens: &[Token],
    mates: &DelimiterMates,
    from_index: usize,
    max_groups: usize,
) {
    let mut from_index = from_index;
    let mut first_significant: Option<usize> = None;
    let mut protected = 0usize;
    while protected < max_groups {
        let Some(index) = next_significant_index(tokens, from_index) else {
            break;
        };
        let token = tokens[index];
        match token.kind {
            TokenKind::OpenBrace => {
                if protected == 0
                    && let Some(first) = first_significant
                    && tokens[first].span.start < token.span.start
                {
                    protection.add_opaque(Span {
                        start: tokens[first].span.start,
                        end: token.span.start,
                    });
                }
                protection.body_opens.push(token.span.start);
                protected += 1;
                let Some(close) = mates.group(index) else {
                    break;
                };
                from_index = close + 1;
            }
            TokenKind::CloseBrace => break,
            _ if protected == 0 => {
                first_significant.get_or_insert(index);
                from_index = index + 1;
            }
            _ => break,
        }
    }
}

#[inline]
fn command_may_affect_protection(command: &str) -> bool {
    matches!(
        command,
        // Only as part of \@boole@def.
        "\\@"
            | "\\everyhbox"
            | "\\everyvbox"
            | "\\everyeof"
            | "\\everyjob"
            | "\\everypar"
            | "\\everymath"
            | "\\everydisplay"
            | "\\everycr"
            | "\\output"
            | "\\errhelp"
            | "\\mark"
            | "\\marks"
            | "\\patterns"
            | "\\hyphenation"
            | "\\def"
            | "\\edef"
            | "\\gdef"
            | "\\xdef"
            | "\\csdef"
            | "\\csgdef"
            | "\\csedef"
            | "\\csxdef"
            | "\\AtEveryBibitem"
            | "\\AtEveryCitekey"
            | "\\newbibmacro"
            | "\\renewbibmacro"
            | "\\providebibmacro"
            | "\\newcommand"
            | "\\renewcommand"
            | "\\providecommand"
            | "\\DeclareRobustCommand"
            | "\\newenvironment"
            | "\\renewenvironment"
            | "\\provideenvironment"
            | "\\DeclareMathOperator"
            | "\\NewDocumentCommand"
            | "\\RenewDocumentCommand"
            | "\\ProvideDocumentCommand"
            | "\\DeclareDocumentCommand"
            | "\\NewExpandableDocumentCommand"
            | "\\RenewExpandableDocumentCommand"
            | "\\ProvideExpandableDocumentCommand"
            | "\\DeclareExpandableDocumentCommand"
            | "\\NewDocumentEnvironment"
            | "\\RenewDocumentEnvironment"
            | "\\ProvideDocumentEnvironment"
            | "\\DeclareDocumentEnvironment"
            | "\\newcolumntype"
            | "\\BeforeBeginEnvironment"
            | "\\AfterEndEnvironment"
            | "\\AtBeginEnvironment"
            | "\\AtEndEnvironment"
            | "\\NewEnviron"
            | "\\RenewEnviron"
            | "\\pgfkeys"
            | "\\pgfkeysalso"
            | "\\pgfqkeys"
            | "\\tikzset"
            | "\\pgfplotsset"
            | "\\pgfplotstablestyles"
            | "\\pgfplotstablestyle"
            | "\\IncludeInRelease"
            | "\\StartIncludeInRelease"
            | "\\defbeamertemplate"
            | "\\setbeamertemplate"
            | "\\setbeamercolor"
            | "\\setbeamerfont"
            | "\\cs"
            | "\\tl"
            | "\\regex"
            | "\\str"
            | "\\csname"
            | "\\detokenize"
            | "\\showtokens"
            | "\\string"
            | "\\meaning"
            | "\\show"
            | "\\showthe"
            | "\\noexpand"
            | "\\futurelet"
            | "\\ifdefined"
            | "\\ifx"
            | "\\afterassignment"
            | "\\aftergroup"
            | "\\expandafter"
            | "\\DefineVerbatimEnvironment"
            | "\\lstnewenvironment"
            | "\\lstdefinenewenvironment"
    )
}

/// Identify delayed token-list bodies and literal operands before structural
/// parsing: environment and math fragments remain source templates until TeX
/// executes their tokens.
#[inline(never)]
fn analyze_protection(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    operands: &LetOperands,
    commands: &[CommandToken],
    names: &Names,
) -> Protection {
    let mut protection = Protection::default();
    let mut endcsnames: Option<Vec<usize>> = None;
    // In source order, nested starts that read to the same delimiter
    // contribute only a suffix of the range already protected.
    let mut csname_end = 0;
    let mut parameters_end = 0;
    let mut protect_parameters = |protection: &mut Protection, start: usize, body: usize| {
        if parameters_end == body {
            return;
        }
        parameters_end = body;
        protection.body_opens.push(tokens[body].span.start);
        for member in &tokens[start..body] {
            if !matches!(member.kind, TokenKind::OpenBrace | TokenKind::CloseBrace)
                && !matches!(token_text(source, *member), "[" | "]")
            {
                protection.add_opaque(member.span);
            }
        }
    };
    let mut visit = |i: usize, token: Token| {
        let command = token_text(source, token);
        if command == "\\@" {
            if extended_command_name(source, token) != Some("\\@boole@def") {
                return;
            }
            if is_operand(operands, token.span.start) {
                return;
            }
            let command_end = token.span.start + "\\@boole@def".len();
            let from = tokens.partition_point(|t| t.span.start < command_end);
            if let Some((body, _)) = tokens
                .iter()
                .enumerate()
                .skip(from)
                .find(|(_, t)| t.kind == TokenKind::OpenBrace)
            {
                protection.body_opens.push(tokens[body].span.start);
            }
            return;
        }
        if is_operand(operands, token.span.start) {
            return;
        }
        if defines_verbatim_environment(command)
            && let Some((name, _, _)) = literal_argument(source, token.span.end)
            && valid_environment_name(&name)
        {
            protection.verbatim_environments.insert(name);
        }
        let mut next = skip_trivia(tokens, i + 1);
        if matches!(
            command,
            "\\everyhbox"
                | "\\everyvbox"
                | "\\everyeof"
                | "\\everyjob"
                | "\\everypar"
                | "\\everymath"
                | "\\everydisplay"
                | "\\everycr"
                | "\\output"
                | "\\errhelp"
                | "\\mark"
                | "\\patterns"
                | "\\hyphenation"
        ) {
            let is_internal_value = tokens[..i]
                .iter()
                .rfind(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
                .is_some_and(|token| {
                    token.kind == TokenKind::Command && token_text(source, *token) == "\\the"
                });
            if is_internal_value {
                return;
            }
            if tokens
                .get(next)
                .is_some_and(|token| token_text(source, *token) == "=")
            {
                next = skip_trivia(tokens, next + 1);
            }
            if tokens
                .get(next)
                .is_some_and(|token| token.kind == TokenKind::OpenBrace)
            {
                protection.body_opens.push(tokens[next].span.start);
            }
        } else if command == "\\marks" {
            // Raw analysis recognizes an immediate literal class or one
            // control-sequence class operand. It does not expand expressions.
            if tokens.get(next).is_some_and(|token| {
                token.kind == TokenKind::Command
                    || (token.kind == TokenKind::Text
                        && token_text(source, *token).parse::<i64>().is_ok())
            }) {
                next = skip_trivia(tokens, next + 1);
                if tokens
                    .get(next)
                    .is_some_and(|token| token.kind == TokenKind::OpenBrace)
                {
                    protection.body_opens.push(tokens[next].span.start);
                }
            }
        } else if matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef") {
            if tokens
                .get(next)
                .is_none_or(|t| t.kind != TokenKind::Command)
            {
                return;
            }
            let target = next;
            next += 1;
            if let Some(body) = mates.next_brace(next)
                && tokens[body].kind == TokenKind::OpenBrace
            {
                protect_parameters(&mut protection, target, body);
            } else {
                protection.add_opaque(tokens[target].span);
            }
        } else if matches!(command, "\\csdef" | "\\csgdef" | "\\csedef" | "\\csxdef") {
            // etoolbox defines these with a computed name followed by def-style
            // parameter text and a replacement body.
            if tokens
                .get(next)
                .is_none_or(|token| token.kind != TokenKind::OpenBrace)
            {
                return;
            }
            let Some(close) = mates.group(next) else {
                return;
            };
            let body = skip_trivia(tokens, close + 1);
            let Some(body) = mates.next_brace(body) else {
                return;
            };
            if tokens[body].kind != TokenKind::OpenBrace {
                return;
            }
            protect_parameters(&mut protection, next, body);
        } else if matches!(command, "\\AtEveryBibitem" | "\\AtEveryCitekey") {
            if mates.group(next).is_some() {
                protection.body_opens.push(tokens[next].span.start);
            }
        } else if let Some(declaration) = LatexDeclaration::body_syntax(command) {
            next = declaration.name_index(tokens, source, next);
            if tokens
                .get(next)
                .is_some_and(|t| t.kind == TokenKind::OpenBrace)
            {
                let Some(close) = mates.group(next) else {
                    return;
                };
                protection.body_opens.push(tokens[next].span.start);
                next = skip_trivia(tokens, close + 1);
            } else if declaration.is_command()
                && tokens
                    .get(next)
                    .is_some_and(|t| t.kind == TokenKind::Command)
            {
                let target = next;
                let extended_end = extended_command_name(source, tokens[next])
                    .map_or(tokens[next].span.end, |name| {
                        tokens[next].span.start + name.len()
                    });
                let after_target = tokens.partition_point(|t| t.span.start < extended_end);
                for member in &tokens[target..after_target] {
                    protection.add_opaque(member.span);
                }
                next = skip_trivia(tokens, after_target);
            } else {
                return;
            }
            if matches!(
                declaration,
                LatexDeclaration::Command | LatexDeclaration::Environment
            ) {
                for _ in 0..2 {
                    let Some(after) = mates.optional_after(next) else {
                        break;
                    };
                    protection.add_opaque(Span {
                        start: tokens[next].span.start,
                        end: tokens[after - 1].span.end,
                    });
                    next = skip_trivia(tokens, after);
                }
            }
            let bodies = if declaration.is_command() { 1 } else { 2 };
            let delayed_groups = bodies + usize::from(declaration.has_signature());
            for _ in 0..delayed_groups {
                if tokens
                    .get(next)
                    .is_none_or(|t| t.kind != TokenKind::OpenBrace)
                {
                    break;
                }
                protection.body_opens.push(tokens[next].span.start);
                let Some(close) = mates.group(next) else {
                    break;
                };
                next = skip_trivia(tokens, close + 1);
            }
        } else if command == "\\newcolumntype" {
            next = skip_trivia(tokens, next);
            if tokens
                .get(next)
                .is_some_and(|t| t.kind == TokenKind::OpenBrace)
                && let Some(close) = mates.group(next)
            {
                protection.body_opens.push(tokens[next].span.start);
                next = skip_trivia(tokens, close + 1);
            } else if tokens
                .get(next)
                .is_some_and(|t| t.kind == TokenKind::Command)
            {
                protection.add_opaque(tokens[next].span);
                next = skip_trivia(tokens, next + 1);
            } else {
                return;
            }
            for _ in 0..2 {
                let Some(after) = mates.optional_after(next) else {
                    break;
                };
                protection.add_opaque(Span {
                    start: tokens[next].span.start,
                    end: tokens[after - 1].span.end,
                });
                next = skip_trivia(tokens, after);
            }
            if tokens
                .get(next)
                .is_some_and(|t| t.kind == TokenKind::OpenBrace)
            {
                protection.body_opens.push(tokens[next].span.start);
            }
        } else if matches!(
            command,
            "\\BeforeBeginEnvironment"
                | "\\AfterEndEnvironment"
                | "\\AtBeginEnvironment"
                | "\\AtEndEnvironment"
                | "\\NewEnviron"
                | "\\RenewEnviron"
        ) {
            protect_following_groups(&mut protection, tokens, source, mates, next, 2);
        } else if matches!(
            command,
            "\\pgfkeys"
                | "\\pgfkeysalso"
                | "\\pgfqkeys"
                | "\\tikzset"
                | "\\pgfplotsset"
                | "\\pgfplotstablestyles"
                | "\\pgfplotstablestyle"
                | "\\IncludeInRelease"
                | "\\StartIncludeInRelease"
        ) {
            protect_following_groups(&mut protection, tokens, source, mates, next, 4);
        } else if matches!(
            command,
            "\\defbeamertemplate"
                | "\\defbeamertemplate*"
                | "\\setbeamertemplate"
                | "\\setbeamercolor"
                | "\\setbeamerfont"
        ) {
            protect_following_groups(&mut protection, tokens, source, mates, next, 3);
        } else if let Some(extended) = extended_command_name(source, token)
            && (EXPL3_BODY_COMMANDS.contains(&extended)
                || matches!(
                    extended,
                    "\\regex_const:Nn"
                        | "\\regex_const:Nx"
                        | "\\regex_replace_once:nnN"
                        | "\\regex_replace_all:nnN"
                        | "\\regex_replace_once:nn"
                        | "\\regex_replace_all:nn"
                        | "\\str_if_eq_p:nn"
                        | "\\str_if_eq:nn"
                        | "\\str_if_eq:ee"
                ))
        {
            let after_name =
                tokens.partition_point(|t| t.span.start < token.span.start + extended.len());
            match extended {
                "\\regex_const:Nn" | "\\regex_const:Nx" => {
                    protect_argument_groups(&mut protection, tokens, mates, after_name, 1);
                }
                "\\regex_replace_once:nnN"
                | "\\regex_replace_all:nnN"
                | "\\regex_replace_once:nn"
                | "\\regex_replace_all:nn"
                | "\\str_if_eq_p:nn"
                | "\\str_if_eq:nn"
                | "\\str_if_eq:ee" => {
                    protect_argument_groups(&mut protection, tokens, mates, after_name, 2);
                }
                _ => protect_template_body(&mut protection, tokens, mates, after_name),
            }
        } else if command == "\\csname" {
            if i < csname_end {
                return;
            }
            let ends = endcsnames.get_or_insert_with(|| {
                let name = names.find("\\endcsname");
                commands
                    .iter()
                    .filter(|command| Some(command.name) == name)
                    .map(|command| command.token as usize)
                    .collect()
            });
            let position = ends.partition_point(|&index| index <= i);
            if let Some(&end) = ends.get(position) {
                csname_end = end;
                for member in &tokens[i..=end] {
                    if !matches!(member.kind, TokenKind::OpenBrace | TokenKind::CloseBrace) {
                        protection.add_opaque(member.span);
                    }
                }
            }
        } else if let Some(count) =
            (read_operand_count(command) > 0).then(|| read_operand_count(command))
        {
            let mut from = i + 1;
            for _ in 0..count {
                let Some(operand) = next_significant_index(tokens, from) else {
                    break;
                };
                if !matches!(
                    tokens[operand].kind,
                    TokenKind::OpenBrace | TokenKind::CloseBrace
                ) {
                    protection.add_opaque(tokens[operand].span);
                }
                from = operand + 1;
            }
        } else if command == "\\detokenize" {
            if let Some(start) = next_significant_index(tokens, i + 1)
                && tokens[start].kind == TokenKind::OpenBrace
            {
                protection.body_opens.push(tokens[start].span.start);
            }
        } else if command == "\\showtokens"
            && let Some(start) = next_significant_index(tokens, i + 1)
        {
            if tokens[start].kind == TokenKind::OpenBrace {
                protection.body_opens.push(tokens[start].span.start);
            } else {
                let mut depth = 0usize;
                let mut resolved = false;
                for candidate in tokens.iter().skip(start) {
                    match candidate.kind {
                        TokenKind::OpenBrace if depth == 0 => {
                            protection.add_opaque(Span {
                                start: tokens[start].span.start,
                                end: candidate.span.start,
                            });
                            protection.body_opens.push(candidate.span.start);
                            resolved = true;
                            break;
                        }
                        TokenKind::OpenBrace => depth += 1,
                        TokenKind::CloseBrace if depth == 0 => {
                            protection.add_opaque(Span {
                                start: tokens[start].span.start,
                                end: candidate.span.end,
                            });
                            resolved = true;
                            break;
                        }
                        TokenKind::CloseBrace => depth -= 1,
                        _ => {}
                    }
                }
                if !resolved {
                    protection.add_opaque(Span {
                        start: tokens[start].span.start,
                        end: source.len(),
                    });
                }
            }
        }
    };
    for command in commands {
        if names.class(command.name).has(Class::PROTECTS) {
            let index = command.token as usize;
            visit(index, tokens[index]);
        }
    }
    protection.finish();
    protection
}

fn takes_text_body(command: &str) -> bool {
    matches!(
        command,
        "\\hbox"
            | "\\vbox"
            | "\\vtop"
            | "\\vcenter"
            | "\\vadjust"
            | "\\insert"
            | "\\halign"
            | "\\valign"
    )
}

/// Recognize only direct literal bodies. Macro aliases and computed dimensions
/// need execution; treating their next arbitrary brace as a body is unsound.
fn text_body_opens(
    tokens: &[Token],
    source: &str,
    operands: &LetOperands,
    commands: &[CommandToken],
    names: &Names,
) -> Vec<usize> {
    let mut opens = Vec::new();
    let mut visit = |i: usize, token: Token| {
        let command = token_text(source, token);
        if is_operand(operands, token.span.start) {
            return;
        }
        let mut next = skip_trivia(tokens, i + 1);
        if command == "\\vadjust"
            && tokens
                .get(next)
                .is_some_and(|token| token_text(source, *token).eq_ignore_ascii_case("pre"))
        {
            next = skip_trivia(tokens, next + 1);
        }
        if command == "\\insert" {
            // Match the raw mark-class operand policy: a literal integer or
            // one control-sequence operand, with no expression expansion.
            if !tokens.get(next).is_some_and(|token| {
                token.kind == TokenKind::Command
                    || (token.kind == TokenKind::Text
                        && token_text(source, *token).parse::<i64>().is_ok())
            }) {
                return;
            }
            next = skip_trivia(tokens, next + 1);
        }
        if tokens
            .get(next)
            .is_some_and(|token| token.kind == TokenKind::OpenBrace)
        {
            opens.push(tokens[next].span.start);
        }
    };
    for command in commands {
        if names.class(command.name).has(Class::TEXT_BODY) {
            let index = command.token as usize;
            visit(index, tokens[index]);
        }
    }
    opens.sort_unstable();
    opens.dedup();
    opens
}

impl SyntaxTree {
    /// Whether a reference argument at this opening brace accepts a comma list.
    /// Includes unclosed arguments so completion can use the same grammar.
    pub fn label_reference_list(&self, opening: usize) -> Option<bool> {
        self.reference_arguments
            .binary_search_by_key(&opening, |&(open, _)| open)
            .ok()
            .map(|index| self.reference_arguments[index].1)
    }

    /// Direct children of a node in source order.
    pub fn children(&self, node: NodeId) -> Children<'_> {
        Children {
            nodes: &self.nodes,
            next: node + 1,
            end: self.nodes[node].after(),
        }
    }

    /// The name of an environment node.
    pub fn environment(&self, node: &Node) -> Option<&str> {
        node.environment().map(|name| self.names.get(name).as_str())
    }

    /// Spellings of commands, symbols and environments by [`NameId`]. This can
    /// also hold spellings that no longer occur in the source.
    pub fn names(&self) -> &Names {
        &self.names
    }

    /// Literal source operand of a control-sequence \let declaration.
    /// For an expanded \csname target, accept either the opening command's
    /// token span or the name span used for navigation.
    /// The caller supplies the same source snapshot used to build this tree.
    pub fn let_source(&self, source: &str, target: Span) -> Option<Span> {
        let before = self
            .tokens
            .partition_point(|token| token.span.start < target.start);
        let token = self.tokens.get(before)?;
        let mut previous = significant(&self.tokens[..before]);
        let first = if token.kind == TokenKind::Command && token.span == target {
            token.span
        } else {
            previous.next()?.span
        };
        let command = previous.next()?.span;
        if source.get(command.start..command.end)? != "\\let" {
            return None;
        }
        if let Some(prefix) = previous.next()
            && source.get(prefix.span.start..prefix.span.end)? == "\\expandafter"
            && let Some(constructed) = constructed_name(source, first)
        {
            if target == first || target == constructed.name {
                return let_value(source, constructed.last);
            }
            return None;
        }
        if target != first {
            return None;
        }
        let_value(source, first)
    }

    #[inline]
    fn add_node(
        &mut self,
        parent: NodeId,
        label: u32,
        span: Span,
        token_range: Range<usize>,
    ) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            label,
            start: span.start as u32,
            end: span.end as u32,
            parent: parent as u32,
            first_token: token_range.start as u32,
            end_token: token_range.end as u32,
            after: id as u32 + 1,
        });
        id
    }

    #[inline]
    fn leaf(&mut self, parent: NodeId, token_index: usize) {
        self.leaves(parent, token_index..token_index + 1);
    }

    #[inline]
    fn leaves(&mut self, parent: NodeId, range: Range<usize>) {
        let first = self.nodes.len() as u32;
        self.nodes.extend(
            self.tokens[range.clone()]
                .iter()
                .zip(0u32..)
                .map(|(token, i)| {
                    let index = range.start as u32 + i;
                    Node {
                        label: leaf_label(token.kind),
                        start: token.span.start as u32,
                        end: token.span.end as u32,
                        parent: parent as u32,
                        first_token: index,
                        end_token: index + 1,
                        after: first + i + 1,
                    }
                }),
        );
    }

    /// Include every node added since `id` in its descendants.
    fn seal(&mut self, id: NodeId) {
        self.nodes[id].after = self.nodes.len() as u32;
    }

    fn finish_node(&mut self, id: NodeId, end: usize, end_token: usize) {
        self.nodes[id].end = end as u32;
        self.nodes[id].end_token = end_token as u32;
        self.seal(id);
    }

    fn raw_children(&mut self, parent: NodeId, start: usize, end: usize) {
        let mut argument: Option<NodeId> = None;
        for i in start..end {
            let token = self.tokens[i];
            if token.kind == TokenKind::OpenBrace && argument.is_none() {
                let id = self.add_node(
                    parent,
                    structure_label(NodeKind::Group),
                    token.span,
                    i..i + 1,
                );
                self.leaf(id, i);
                argument = Some(id);
            } else if token.kind == TokenKind::CloseBrace
                && let Some(id) = argument.take()
            {
                self.leaf(id, i);
                self.finish_node(id, token.span.end, i + 1);
            } else {
                self.leaf(argument.unwrap_or(parent), i);
            }
        }
        if let Some(id) = argument {
            self.seal(id);
        }
    }
}

fn close_incomplete(tree: &mut SyntaxTree, frame: Frame, at: usize, token_index: usize) {
    if matches!(&frame.kind, FrameKind::OptionalArgument(false)) {
        tree.finish_node(frame.node, at, token_index);
        return;
    }
    let (code, message) = match &frame.kind {
        FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody => (
            "L0002",
            "Opening brace has no matching closing brace".to_owned(),
        ),
        FrameKind::OptionalArgument(_) => (
            "L0005",
            "Optional argument has no closing bracket".to_owned(),
        ),
        FrameKind::Environment(name) => (
            "L0006",
            format!(
                "Environment {:?} has no matching \\end",
                tree.names.get(*name)
            ),
        ),
        FrameKind::Math(_) => ("L0008", "Math delimiter has no matching close".to_owned()),
        FrameKind::Root => return,
    };
    tree.diagnostics
        .push(diagnostic(frame.opener, Severity::Error, code, message));
    tree.finish_node(frame.node, at, token_index);
}

fn close_through(
    tree: &mut SyntaxTree,
    frames: &mut Vec<Frame>,
    counts: &mut OpenCounts,
    target: usize,
    at: usize,
    token_index: usize,
) -> Frame {
    while frames.len() > target + 1 {
        let frame = frames.pop().expect("target remains");
        counts.remove(frame.kind);
        close_incomplete(tree, frame, at, token_index);
    }
    let frame = frames.pop().expect("target remains");
    counts.remove(frame.kind);
    frame
}

fn is_brace_group_frame(frame: &Frame) -> bool {
    matches!(
        frame.kind,
        FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody
    )
}

fn group_scope_start(frames: &[Frame]) -> usize {
    frames
        .iter()
        .rposition(is_brace_group_frame)
        .map_or(0, |index| index + 1)
}

fn inside_group_scope(frames: &[Frame]) -> bool {
    frames.iter().any(is_brace_group_frame)
}

/// A brace group cannot close over a live environment or math delimiter.
/// Fragments opened inside an argument or template group are recovered as
/// deferred source text instead of structural errors.
fn close_group_through(
    tree: &mut SyntaxTree,
    frames: &mut Vec<Frame>,
    counts: &mut OpenCounts,
    target: usize,
    at: usize,
    token_index: usize,
) -> Frame {
    while frames.len() > target + 1 {
        let frame = frames.pop().expect("target remains");
        counts.remove(frame.kind);
        match frame.kind {
            FrameKind::Environment(_) | FrameKind::Math(_) => {
                tree.finish_node(frame.node, at, token_index);
            }
            _ => close_incomplete(tree, frame, at, token_index),
        }
    }
    let frame = frames.pop().expect("target remains");
    counts.remove(frame.kind);
    frame
}

fn token_after(tokens: &[Token], offset: usize) -> usize {
    tokens.partition_point(|token| token.span.start < offset)
}

fn math_token_count(tokens: &[Token], i: usize) -> usize {
    if tokens.get(i + 1).is_some_and(|next| {
        next.kind == TokenKind::MathShift && next.span.start == tokens[i].span.end
    }) {
        2
    } else {
        1
    }
}

fn math_open(
    tree: &mut SyntaxTree,
    frames: &mut Vec<Frame>,
    kind: MathDelimiter,
    i: usize,
    count: usize,
) {
    let parent = frames.last().expect("root frame").node;
    let start = tree.tokens[i].span.start;
    let end = tree.tokens[i + count - 1].span.end;
    let node_kind = if matches!(kind, MathDelimiter::Dollar | MathDelimiter::Parenthesis) {
        NodeKind::InlineMath
    } else {
        NodeKind::DisplayMath
    };
    let label = structure_label(node_kind);
    let id = tree.add_node(parent, label, Span { start, end }, i..i + count);
    tree.leaves(id, i..i + count);
    frames.push(Frame {
        node: id,
        kind: FrameKind::Math(kind),
        opener: Span { start, end },
        protected: false,
    });
}

fn math_delimiter_name(kind: MathDelimiter, closing: bool) -> &'static str {
    match (kind, closing) {
        (MathDelimiter::Dollar, _) => "$",
        (MathDelimiter::DoubleDollar, _) => "$$",
        (MathDelimiter::Parenthesis, false) => "\\(",
        (MathDelimiter::Parenthesis, true) => "\\)",
        (MathDelimiter::Bracket, false) => "\\[",
        (MathDelimiter::Bracket, true) => "\\]",
    }
}

fn math_close(
    tree: &mut SyntaxTree,
    frames: &mut Vec<Frame>,
    counts: &mut OpenCounts,
    kind: MathDelimiter,
    i: usize,
    count: usize,
    explicit_close: bool,
) {
    let at = tree.tokens[i].span.start;
    let closing_end = tree.tokens[i + count - 1].span.end;
    let scope_start = group_scope_start(frames);
    let mut math_in_scope = false;
    let mut matching = None;
    for index in (scope_start..frames.len()).rev() {
        if let FrameKind::Math(existing) = frames[index].kind {
            math_in_scope = true;
            if existing == kind {
                matching = Some(index);
                break;
            }
        }
    }
    if matching.is_none() && inside_group_scope(frames) && (explicit_close || math_in_scope) {
        let parent = frames.last().expect("root frame").node;
        tree.leaves(parent, i..i + count);
        return;
    }
    if let Some(target) = matching {
        let frame = close_through(tree, frames, counts, target, at, i);
        tree.leaves(frame.node, i..i + count);
        tree.finish_node(frame.node, closing_end, i + count);
    } else if matches!(
        frames.last().map(|frame| &frame.kind),
        Some(FrameKind::Math(_))
    ) {
        let frame = frames.pop().expect("math frame");
        counts.remove(frame.kind);
        let expected = match frame.kind {
            FrameKind::Math(open_kind) => math_delimiter_name(open_kind, true),
            _ => unreachable!(),
        };
        tree.diagnostics.push(diagnostic(
            Span {
                start: at,
                end: closing_end,
            },
            Severity::Error,
            "L0009",
            format!(
                "Expected {expected}, found {}",
                math_delimiter_name(kind, true)
            ),
        ));
        tree.leaves(frame.node, i..i + count);
        tree.finish_node(frame.node, closing_end, i + count);
    } else if explicit_close {
        let parent = frames.last().expect("root frame").node;
        tree.leaves(parent, i..i + count);
        tree.diagnostics.push(diagnostic(
            Span {
                start: at,
                end: closing_end,
            },
            Severity::Error,
            "L0007",
            "Math closing delimiter has no matching opener",
        ));
    } else {
        math_open(tree, frames, kind, i, count);
    }
}

/// Build the tree and record the node that contains each command. Only marks
/// can change the structure, so the tokens between them are added in bulk.
fn build_nodes(
    tree: &mut SyntaxTree,
    source: &str,
    lexed: &mut Lexed,
    mates: &DelimiterMates,
    protection: &Protection,
    text_opens: &[usize],
) {
    let Lexed {
        regions,
        operands,
        commands,
        marks,
        ..
    } = lexed;
    let mut commands = commands.iter_mut().peekable();
    // Commands after the end of the document belong to the root.
    let mut place = |until: usize, scope: NodeId| {
        while let Some(command) = commands.next_if(|command| (command.token as usize) < until) {
            command.scope = scope as u32;
        }
    };
    let mut frames = vec![Frame {
        node: 0,
        kind: FrameKind::Root,
        opener: Span { start: 0, end: 0 },
        protected: false,
    }];
    let mut counts = OpenCounts::default();
    let mut regions = regions.iter().peekable();
    let mut opaque = inside_spans(&protection.opaque);
    let mut at_operand = ascending(&operands.entries, |&(start, _)| start);
    let mut at_body = ascending(&protection.body_opens, |&start| start);
    let mut at_text_body = ascending(text_opens, |&start| start);
    let count = tree.tokens.len();
    let mut i = 0;
    for &mark in marks.iter() {
        let mark = mark as usize;
        // A region, marker or double math shift can cover several marks.
        if mark < i {
            continue;
        }
        let Frame {
            node: parent,
            protected,
            ..
        } = *frames.last().expect("root frame");
        if i < mark {
            tree.leaves(parent, i..mark);
        }
        i = mark;
        let token = tree.tokens[i];
        let start = token.span.start;
        if at_operand(start) || opaque(start) {
            place(i + 1, parent);
            tree.leaf(parent, i);
            i += 1;
            continue;
        }
        while regions
            .next_if(|region| region.span().start < start)
            .is_some()
        {}
        if let Some(region) = regions.next_if(|region| region.span().start == start) {
            let end_i = token_after(&tree.tokens, region.span().end);
            place(end_i, parent);
            add_verbatim(tree, region, parent, i..end_i);
            i = end_i;
            continue;
        }
        match token.kind {
            TokenKind::Command => {
                let marker = (!protected)
                    .then(|| structure_command(source, token))
                    .flatten();
                match marker {
                    None => {
                        place(i + 1, parent);
                        tree.leaf(parent, i);
                        i += 1;
                    }
                    Some(StructureCommand::Begin(name_span, end)) => {
                        let name = tree.names.intern(&source[name_span.start..name_span.end]);
                        let end_i = token_after(&tree.tokens, end);
                        let label = ENVIRONMENT_LABEL | name;
                        let id = tree.add_node(parent, label, Span { start, end }, i..end_i);
                        tree.raw_children(id, i, end_i);
                        place(end_i, parent);
                        let kind = FrameKind::Environment(name);
                        counts.add(kind);
                        frames.push(Frame {
                            node: id,
                            kind,
                            opener: token.span,
                            protected: false,
                        });
                        i = end_i;
                    }
                    Some(StructureCommand::End(name_span, end)) => {
                        let end_i = token_after(&tree.tokens, end);
                        let closed = close_environment(
                            tree,
                            source,
                            &mut frames,
                            &mut counts,
                            mates,
                            name_span,
                            end,
                            i..end_i,
                        );
                        place(end_i, closed.scope);
                        i = end_i;
                        if closed.live
                            && frames.len() == 1
                            && &source[name_span.start..name_span.end] == "document"
                        {
                            break;
                        }
                    }
                    Some(StructureCommand::Math(kind, closing)) => {
                        place(i + 1, parent);
                        if closing {
                            math_close(tree, &mut frames, &mut counts, kind, i, 1, true);
                        } else {
                            math_open(tree, &mut frames, kind, i, 1);
                        }
                        i += 1;
                    }
                    Some(StructureCommand::EndInput) => {
                        place(i + 1, parent);
                        tree.leaf(parent, i);
                        i += 1;
                        if frames.len() == 1 {
                            break;
                        }
                    }
                }
                continue;
            }
            TokenKind::MathShift if !protected => {
                let shifts = math_token_count(&tree.tokens, i);
                let kind = if shifts == 2 {
                    MathDelimiter::DoubleDollar
                } else {
                    MathDelimiter::Dollar
                };
                math_close(tree, &mut frames, &mut counts, kind, i, shifts, false);
                i += shifts;
                continue;
            }
            TokenKind::OpenBrace => {
                let body = at_body(start);
                let (node_kind, kind) = if body {
                    (NodeKind::MacroBody, FrameKind::MacroBody)
                } else if at_text_body(start) {
                    (NodeKind::Group, FrameKind::TextGroup)
                } else {
                    (NodeKind::Group, FrameKind::Group)
                };
                let id = tree.add_node(parent, structure_label(node_kind), token.span, i..i + 1);
                tree.leaf(id, i);
                counts.add(kind);
                frames.push(Frame {
                    node: id,
                    kind,
                    opener: token.span,
                    protected: protected || body,
                });
            }
            TokenKind::CloseBrace => {
                let target = (counts.groups > 0)
                    .then(|| frames.iter().rposition(is_brace_group_frame))
                    .flatten();
                if let Some(target) = target {
                    let frame =
                        close_group_through(tree, &mut frames, &mut counts, target, start, i);
                    tree.leaf(frame.node, i);
                    tree.finish_node(frame.node, token.span.end, i + 1);
                } else {
                    tree.leaf(parent, i);
                    tree.diagnostics.push(diagnostic(
                        token.span,
                        Severity::Error,
                        "L0001",
                        "Closing brace has no matching opening brace",
                    ));
                }
            }
            TokenKind::Text => {
                let in_optional = matches!(
                    frames.last(),
                    Some(Frame {
                        kind: FrameKind::OptionalArgument(_),
                        ..
                    })
                );
                let opening = source.as_bytes()[start] == b'[';
                if in_optional && !opening {
                    let frame = frames.pop().expect("optional frame");
                    tree.leaf(frame.node, i);
                    tree.finish_node(frame.node, token.span.end, i + 1);
                } else if opening
                    && !in_optional
                    && !protected
                    && let Some(expected) =
                        optional_argument(&tree.tokens, source, operands, &protection.opaque, i)
                {
                    let label = structure_label(NodeKind::OptionalArgument);
                    let id = tree.add_node(parent, label, token.span, i..i + 1);
                    tree.leaf(id, i);
                    frames.push(Frame {
                        node: id,
                        kind: FrameKind::OptionalArgument(expected),
                        opener: token.span,
                        protected,
                    });
                } else {
                    tree.leaf(parent, i);
                }
            }
            _ => tree.leaf(parent, i),
        }
        i += 1;
    }
    // Nothing after \end{document} or \endinput has structure.
    let parent = frames.last().expect("root frame").node;
    tree.leaves(parent, i..count);
    while frames.len() > 1 {
        let frame = frames.pop().expect("frame remains");
        close_incomplete(tree, frame, source.len(), count);
    }
    tree.seal(tree.root);
}

/// Whether the `[` at `i` opens an optional argument, and if so whether the
/// command before it reports an argument that is not closed.
fn optional_argument(
    tokens: &[Token],
    source: &str,
    operands: &LetOperands,
    opaque: &[Span],
    i: usize,
) -> Option<bool> {
    let command = *significant(&tokens[..i]).next()?;
    if command.kind != TokenKind::Command
        || tokens
            .get(skip_trivia(tokens, i + 1))
            .is_some_and(|next| next.kind == TokenKind::CloseBrace)
        || is_operand(operands, command.span.start)
        || inside_span(opaque, command.span.start)
    {
        return None;
    }
    let spelling = token_text(source, command);
    let blocked = command_blocks_optional_argument(spelling)
        || extended_command_name(source, command).is_some_and(command_blocks_optional_argument);
    (!blocked).then(|| command_reports_unclosed_optional(spelling))
}

enum StructureCommand {
    /// Name and end of the marker.
    Begin(Span, usize),
    End(Span, usize),
    Math(MathDelimiter, bool),
    EndInput,
}

/// Read a command that can open, close or end structure.
#[inline]
fn structure_command(source: &str, token: Token) -> Option<StructureCommand> {
    let marker = || {
        let (name, end) = literal_argument_span(source, token.span.end)?;
        valid_environment_name(&source[name.start..name.end]).then_some((name, end))
    };
    match token_text(source, token) {
        "\\begin" => marker().map(|(name, end)| StructureCommand::Begin(name, end)),
        "\\end" => marker().map(|(name, end)| StructureCommand::End(name, end)),
        "\\(" => Some(StructureCommand::Math(MathDelimiter::Parenthesis, false)),
        "\\[" => Some(StructureCommand::Math(MathDelimiter::Bracket, false)),
        "\\)" => Some(StructureCommand::Math(MathDelimiter::Parenthesis, true)),
        "\\]" => Some(StructureCommand::Math(MathDelimiter::Bracket, true)),
        "\\endinput" => Some(StructureCommand::EndInput),
        _ => None,
    }
}

fn add_verbatim(
    tree: &mut SyntaxTree,
    region: &VerbatimRegion,
    parent: NodeId,
    range: Range<usize>,
) {
    let command = tree.tokens[range.start].span;
    let verbatim = structure_label(NodeKind::Verbatim);
    match *region {
        VerbatimRegion::Inline { span, closed } => {
            let id = tree.add_node(parent, verbatim, span, range.clone());
            tree.leaves(id, range);
            tree.seal(id);
            if !closed {
                tree.diagnostics.push(diagnostic(
                    command,
                    Severity::Error,
                    "L0013",
                    "Inline verbatim delimiter is not closed on this line",
                ));
            }
        }
        VerbatimRegion::Environment {
            span,
            name,
            begin_end,
            body_end,
            end_start,
        } => {
            let id = tree.add_node(parent, ENVIRONMENT_LABEL | name, span, range.clone());
            let begin_i = token_after(&tree.tokens, begin_end);
            tree.raw_children(id, range.start, begin_i);
            let body_i = token_after(&tree.tokens, body_end);
            if begin_i < body_i {
                let body = Span {
                    start: begin_end,
                    end: body_end,
                };
                tree.add_node(id, verbatim, body, begin_i..body_i);
            }
            if let Some(end_start) = end_start {
                let end_marker_i = token_after(&tree.tokens, end_start);
                tree.raw_children(id, end_marker_i, range.end);
            } else {
                let message = format!(
                    "Environment {:?} has no matching \\end",
                    tree.names.get(name)
                );
                tree.diagnostics
                    .push(diagnostic(command, Severity::Error, "L0006", message));
            }
            tree.seal(id);
        }
    }
}

/// Add an `\end` marker to the environment it closes, if any.
#[allow(clippy::too_many_arguments)]
fn close_environment(
    tree: &mut SyntaxTree,
    source: &str,
    frames: &mut Vec<Frame>,
    counts: &mut OpenCounts,
    mates: &DelimiterMates,
    name_span: Span,
    end: usize,
    marker: Range<usize>,
) -> Closed {
    let command = tree.tokens[marker.start].span;
    let name = &source[name_span.start..name_span.end];
    let parent = frames.last().expect("root frame").node;
    let target = tree
        .names
        .find(name)
        .filter(|&name| *counts.environment(name) > 0)
        .and_then(|name| {
            frames.iter().rposition(
                |frame| matches!(frame.kind, FrameKind::Environment(open) if open == name),
            )
        });
    if let Some(target) = target {
        let crosses_argument = frames.last().is_some_and(is_brace_group_frame)
            && frames[target + 1..].iter().all(|frame| {
                is_brace_group_frame(frame) || matches!(frame.kind, FrameKind::OptionalArgument(_))
            })
            && mates.closes_after(&tree.tokens, marker.start + 1);
        if crosses_argument {
            tree.raw_children(parent, marker.start, marker.end);
            return Closed {
                scope: parent,
                live: false,
            };
        }
        let frame = close_through(tree, frames, counts, target, command.start, marker.start);
        tree.raw_children(frame.node, marker.start, marker.end);
        tree.finish_node(frame.node, end, marker.end);
        return Closed {
            scope: frame.node,
            live: true,
        };
    }
    if let Some(&Frame {
        kind: FrameKind::Environment(open),
        node,
        ..
    }) = frames.last()
    {
        frames.pop();
        counts.remove(FrameKind::Environment(open));
        tree.raw_children(node, marker.start, marker.end);
        tree.finish_node(node, end, marker.end);
        let expected = tree.names.get(open);
        let message = format!("Expected \\end{{{expected}}}, found \\end{{{name}}}");
        tree.diagnostics
            .push(diagnostic(name_span, Severity::Error, "L0014", message));
        return Closed {
            scope: node,
            live: true,
        };
    }
    tree.raw_children(parent, marker.start, marker.end);
    if !inside_group_scope(frames) {
        tree.diagnostics.push(diagnostic(
            command,
            Severity::Error,
            "L0004",
            format!("\\end{{{name}}} has no matching \\begin"),
        ));
    }
    Closed {
        scope: parent,
        live: true,
    }
}

/// Where an `\end` marker went.
struct Closed {
    scope: NodeId,
    /// False for a marker that is only part of a template argument.
    live: bool,
}

/// Interiors of the matched bodies in source order. Outer bodies come first,
/// and two bodies nest or are disjoint.
fn body_unit_spans(tokens: &[Token], opens: &[usize], mates: &DelimiterMates) -> Vec<Span> {
    let mut spans = Vec::with_capacity(opens.len());
    for &open in opens {
        let i = token_after(tokens, open);
        if tokens.get(i).is_some_and(|token| token.span.start == open)
            && let Some(end) = mates.group(i)
            && tokens[i].span.end < tokens[end].span.start
        {
            spans.push(Span {
                start: tokens[i].span.end,
                end: tokens[end].span.start,
            });
        }
    }
    spans
}

/// Combine sorted spans that overlap or touch.
fn merge_spans(spans: &[Span]) -> Vec<Span> {
    let mut merged: Vec<Span> = Vec::new();
    for &span in spans {
        if let Some(last) = merged.last_mut()
            && span.start <= last.end
        {
            last.end = last.end.max(span.end);
        } else {
            merged.push(span);
        }
    }
    merged
}

fn inside_span(spans: &[Span], offset: usize) -> bool {
    let before = spans.partition_point(|span| span.start <= offset);
    before > 0 && offset < spans[before - 1].end
}

fn trim_span(source: &str, span: Span) -> Span {
    let raw = &source[span.start..span.end];
    let trimmed = raw.trim();
    let before = if trimmed.is_empty() {
        0
    } else {
        raw.len() - raw.trim_start().len()
    };
    Span {
        start: span.start + before,
        end: span.start + before + trimmed.len(),
    }
}

fn add_symbol(
    tree: &mut SyntaxTree,
    kind: SymbolKind,
    source: &str,
    span: Span,
    scope: NodeId,
    level: u8,
) -> usize {
    let span = trim_span(source, span);
    let spelling = &source[span.start..span.end];
    // Both \Alpha and \csname Alpha\endcsname belong to the same namespace.
    let name = if matches!(
        kind,
        SymbolKind::MacroDefinition | SymbolKind::MacroReference
    ) && !spelling.starts_with('\\')
    {
        tree.names.intern(&format!("\\{spelling}"))
    } else {
        tree.names.intern(spelling)
    };
    tree.add_symbol(kind, name, span, scope, level)
}

impl SyntaxTree {
    #[inline]
    fn add_symbol(
        &mut self,
        kind: SymbolKind,
        name_id: NameId,
        span: Span,
        scope: NodeId,
        level: u8,
    ) -> usize {
        let id = self.symbols.len();
        self.symbols.push(SymbolOccurrence {
            kind,
            name: self.names.get(name_id).clone(),
            name_id,
            span,
            scope,
            target: None,
            level,
        });
        id
    }
}

/// Cleveref permits a literal type override before the label key.
pub(crate) fn label_argument(source: &str, after: usize) -> Option<(String, Span)> {
    let mut at = skip_raw_trivia(source, after);
    if source.as_bytes().get(at) == Some(&b'[') {
        let end = at + 1 + source[at + 1..].find([']', '[', '{', '}', '\\', '%', '#'])?;
        if source.as_bytes()[end] != b']' {
            return None;
        }
        at = end + 1;
    }
    command_argument(source, at)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reference {
    Single,
    List,
    Range,
}

impl Reference {
    /// Argument shape, whether a star can follow and the number of notes.
    fn form(command: &str) -> Option<(Self, bool, usize)> {
        Some(match command {
            "\\ref" | "\\pageref" | "\\autoref" | "\\autopageref" | "\\nameref" | "\\fullref"
            | "\\Fullref" => (Self::Single, true, 0),
            "\\eqref" | "\\namecref" | "\\nameCref" | "\\lcnamecref" | "\\namecrefs"
            | "\\nameCrefs" | "\\lcnamecrefs" => (Self::Single, false, 0),
            "\\cref" | "\\Cref" | "\\cpageref" | "\\Cpageref" | "\\labelcref"
            | "\\labelcpageref" => (Self::List, true, 0),
            "\\crefrange" | "\\Crefrange" | "\\cpagerefrange" | "\\Cpagerefrange"
            | "\\Vrefrange" => (Self::Range, true, 0),
            "\\vref" | "\\Vref" => (Self::Single, true, 1),
            "\\vpageref" => (Self::Single, true, 2),
            "\\vrefrange" | "\\vpagerefrange" => (Self::Range, true, 1),
            _ => return None,
        })
    }

    fn arguments(
        command: &str,
        tokens: &[Token],
        source: &str,
        mates: &DelimiterMates,
        index: usize,
    ) -> Option<(Self, usize)> {
        let (form, star, notes) = Self::form(command)?;
        let mut next = skip_trivia(tokens, index + 1);
        if star && token_text(source, *tokens.get(next)?) == "*" {
            next = skip_trivia(tokens, next + 1);
        }
        for _ in 0..notes {
            let Some(after) = mates.optional_after(next) else {
                break;
            };
            next = skip_trivia(tokens, after);
        }
        Some((form, next))
    }
}

fn command_argument(source: &str, after: usize) -> Option<(String, Span)> {
    literal_argument(source, after).map(|(name, span, _)| (name, span))
}

fn label_span(source: &str, after: usize) -> Option<Span> {
    let mut at = skip_raw_trivia(source, after);
    if source.as_bytes().get(at) == Some(&b'[') {
        let end = at + 1 + source[at + 1..].find([']', '[', '{', '}', '\\', '%', '#'])?;
        if source.as_bytes()[end] != b']' {
            return None;
        }
        at = end + 1;
    }
    literal_argument_span(source, at).map(|(span, _)| span)
}

/// [`in_verbatim_region`] for ascending offsets.
fn region_cursor(mut regions: &[VerbatimRegion]) -> impl FnMut(usize) -> bool {
    move |offset| {
        while let Some(region) = regions.first() {
            let span = region.span();
            if offset < span.end {
                return span.start <= offset;
            }
            regions = &regions[1..];
        }
        false
    }
}

fn verbatim_body_cursor(mut regions: &[VerbatimRegion]) -> impl FnMut(usize) -> bool + '_ {
    move |offset| {
        while let Some(region) = regions.first() {
            if offset < region.span().end {
                return match region {
                    VerbatimRegion::Inline { span, .. } => span.start <= offset,
                    VerbatimRegion::Environment {
                        begin_end,
                        body_end,
                        ..
                    } => *begin_end <= offset && offset < *body_end,
                };
            }
            regions = &regions[1..];
        }
        false
    }
}

// Literal declaration symbols exclude helpers that expand to or construct
// another token rather than naming the command being defined.
fn is_expansion_helper_name(name: &str) -> bool {
    matches!(name, "\\cs:w" | "\\cs_end:")
        || name.starts_with("\\exp_not:")
        || name.starts_with("\\exp_after:")
        || name.starts_with("\\exp_args:")
}

fn macro_definition_target(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    command_index: usize,
    command: &str,
    declaration: Option<LatexDeclaration>,
    operands: &LetOperands,
) -> Option<Span> {
    let mut next = skip_trivia(tokens, command_index + 1);
    if command == "\\font" {
        let target = tokens
            .get(next)
            .filter(|token| token.kind == TokenKind::Command)?;
        let mut filename = skip_raw_trivia(source, target.span.end);
        if source.as_bytes().get(filename) == Some(&b'=') {
            filename = skip_raw_trivia(source, filename + 1);
        }
        let rest = source.get(filename..)?;
        let literal = match rest.chars().next()? {
            '{' => literal_argument(source, filename).is_some_and(|(name, _, _)| !name.is_empty()),
            '"' => rest[1..].find('"').is_some_and(|end| {
                end > 0 && !rest[1..end + 1].contains(['\\', '%', '{', '}', '\r', '\n'])
            }),
            _ => {
                let end = rest
                    .find(|ch: char| ch.is_whitespace() || "\\%{}$&#^_~".contains(ch))
                    .unwrap_or(rest.len());
                end > 0 && !rest[end..].starts_with(['\\', '%'])
            }
        };
        // Dynamic filenames and current-font operands are ambiguous in raw
        // source; only a literal filename establishes a source binding here.
        return literal.then(|| extended_command_span(source, *target));
    }
    if matches!(
        command,
        "\\def" | "\\edef" | "\\gdef" | "\\xdef" | "\\let" | "\\newbox"
    ) {
        let first = tokens.get(next).filter(|t| t.kind == TokenKind::Command)?;
        let first_span = extended_command_span(source, *first);
        if command == "\\let" {
            return match operands.get(first.span.start) {
                Some(LetOperand::Target { name }) => Some(*name),
                _ => None,
            };
        }
        if command != "\\newbox" && &source[first.span.start..first.span.end] == "\\csname" {
            let target = control_target(source, &tokens[..command_index], operands, first.span)?;
            if target.name != first.span {
                let body = mates.next_brace(token_after(tokens, target.last.end))?;
                mates.group(body)?;
            }
            return Some(target.name);
        }
        if is_expansion_helper_name(&source[first_span.start..first_span.end]) {
            return None;
        }
        return Some(first_span);
    }
    if let Some(declaration) = declaration {
        next = declaration.name_index(tokens, source, next);
    }
    let (target, target_span, after) = if let Some(close) = mates.group(next) {
        let target = skip_trivia(tokens, next + 1);
        let token = tokens
            .get(target)
            .filter(|token| token.kind == TokenKind::Command)?;
        let span = extended_command_span(source, *token);
        let after = tokens.partition_point(|t| t.span.start < span.end);
        if after == target
            || tokens
                .get(after - 1)
                .is_none_or(|token| token.span.end != span.end)
            || skip_trivia(tokens, after) != close
        {
            return None;
        }
        (target, span, close + 1)
    } else {
        let token = tokens
            .get(next)
            .filter(|token| token.kind == TokenKind::Command)?;
        let span = extended_command_span(source, *token);
        let after = tokens.partition_point(|t| t.span.start < span.end);
        (next, span, after)
    };
    let token = tokens
        .get(target)
        .filter(|token| token.kind == TokenKind::Command)?;
    if reads_token(token_text(source, *token))
        || matches!(token_text(source, *token), "\\csname" | "\\expandafter")
        || is_expansion_helper_name(&source[target_span.start..target_span.end])
        || tokens
            .get(skip_trivia(tokens, after))
            .is_some_and(|next| next.kind == TokenKind::Command)
    {
        return None;
    }
    if let Some(LatexDeclaration::MathOperator) = declaration {
        mates.group(skip_trivia(tokens, after))?;
    }
    if declaration.is_some_and(LatexDeclaration::has_signature)
        && tokens
            .get(skip_trivia(tokens, after))
            .is_none_or(|t| t.kind != TokenKind::OpenBrace)
    {
        return None;
    }
    Some(target_span)
}

/// A suffixed definition from `suffix.sty` names one literal suffix token after
/// the target command. The base dispatcher and each suffix variant are distinct
/// raw definitions even though the command spelling is shared.
fn definition_suffix(
    tokens: &[Token],
    source: &str,
    command_index: usize,
    target: Span,
) -> Option<Span> {
    let previous = significant(&tokens[..command_index]).next()?;
    if previous.kind != TokenKind::Command || token_text(source, *previous) != "\\WithSuffix" {
        return None;
    }
    let after_target = if source.as_bytes().get(target.end) == Some(&b'}') {
        target.end + 1
    } else {
        target.end
    };
    let suffix = source.get(after_target..)?.chars().next()?;
    if suffix.is_whitespace() || matches!(suffix, '\\' | '%' | '{' | '}' | '#') {
        return None;
    }
    Some(Span {
        start: after_target,
        end: after_target + suffix.len_utf8(),
    })
}

fn is_register_definition(command: &str) -> bool {
    matches!(
        command,
        "\\newcount"
            | "\\newdimen"
            | "\\newskip"
            | "\\newmuskip"
            | "\\newbox"
            | "\\newtoks"
            | "\\newread"
            | "\\newwrite"
            | "\\newfam"
            | "\\newinsert"
            | "\\newlanguage"
    )
}

fn section_level(command: &str) -> Option<u8> {
    match command {
        "\\part" => Some(1),
        "\\chapter" => Some(2),
        "\\section" => Some(3),
        "\\subsection" => Some(4),
        "\\subsubsection" => Some(5),
        "\\paragraph" => Some(6),
        "\\subparagraph" => Some(7),
        _ => None,
    }
}

fn section_title(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    command_index: usize,
) -> Option<Span> {
    let mut next = skip_trivia(tokens, command_index + 1);
    if tokens
        .get(next)
        .is_some_and(|t| token_text(source, *t) == "*")
    {
        next = skip_trivia(tokens, next + 1);
    }
    if let Some(after) = mates.optional_after(next) {
        next = skip_trivia(tokens, after);
    }
    let end = mates.group(next)?;
    Some(Span {
        start: tokens[next].span.end,
        end: tokens[end].span.start,
    })
}

fn is_scope_ancestor(tree: &SyntaxTree, ancestor: NodeId, descendant: NodeId) -> bool {
    ancestor <= descendant && descendant < tree.nodes[ancestor].after()
}

#[derive(Clone, Copy)]
struct ConditionalBranch {
    opener: usize,
    branch: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConditionalKind {
    If,
    IfCase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExclusiveDomain {
    IfNum,
    IfX,
}

struct PendingExclusiveTest<'a> {
    domain: ExclusiveDomain,
    subject: &'a str,
    key: Cow<'a, str>,
    brace_depth: usize,
    depth: usize,
    body_start: usize,
}

#[derive(Clone)]
struct ExclusiveTest<'a> {
    domain: ExclusiveDomain,
    subject: &'a str,
    key: Cow<'a, str>,
    chain: usize,
    start: usize,
    end: usize,
    brace_depth: usize,
    depth: usize,
}

struct ConditionalAnalysis<'a> {
    paths: Vec<Vec<ConditionalBranch>>,
    tests: HashMap<usize, ExclusiveTest<'a>>,
    terminated_at: Option<usize>,
}

impl ConditionalAnalysis<'_> {
    fn empty(count: usize) -> Self {
        Self {
            paths: vec![Vec::new(); count],
            tests: HashMap::new(),
            terminated_at: None,
        }
    }
}

struct ConditionalFrame<'a> {
    opener: usize,
    kind: ConditionalKind,
    branch: u32,
    else_seen: bool,
    endinput_branches: u32,
    else_token: Option<usize>,
    test: Option<PendingExclusiveTest<'a>>,
}

fn is_known_conditional(command: &str) -> bool {
    matches!(
        command,
        "\\if"
            | "\\ifcat"
            | "\\ifnum"
            | "\\ifdim"
            | "\\ifodd"
            | "\\ifvmode"
            | "\\ifhmode"
            | "\\ifmmode"
            | "\\ifinner"
            | "\\ifvoid"
            | "\\ifhbox"
            | "\\ifvbox"
            | "\\ifx"
            | "\\ifeof"
            | "\\iftrue"
            | "\\iffalse"
            | "\\ifcase"
            | "\\ifdefined"
            | "\\ifcsname"
            | "\\ifincsname"
            | "\\ifprimitive"
            | "\\ifpdfprimitive"
            | "\\ifpdfabsnum"
            | "\\ifpdfabsdim"
            | "\\iffontchar"
            | "\\ifpdf"
            | "\\ifxetex"
            | "\\ifluatex"
            | "\\ifPDFTeX"
            | "\\ifXeTeX"
            | "\\ifLuaTeX"
            | "\\iftutex"
            | "\\ifpdftex"
            | "\\ifvtex"
            | "\\ifetex"
            | "\\ifeTeX"
            | "\\ifptex"
            | "\\ifpTeX"
            | "\\ifptexng"
            | "\\ifTUTeX"
            | "\\ifdvioutput"
            | "\\ifpdfoutput"
            | "\\ifshellescape"
            | "\\ifwindows"
            | "\\ifmacosx"
            | "\\iflinux"
            | "\\ifGm"
            | "\\ifHAP"
            | "\\ifin"
            | "\\ifdt"
            | "\\ifh"
            | "\\ifmath"
            | "\\ifmaybe"
            | "\\ifv"
    )
}

fn in_verbatim_region(regions: &[VerbatimRegion], offset: usize) -> bool {
    let index = regions.partition_point(|region| region.span().start <= offset);
    index > 0 && offset < regions[index - 1].span().end
}

fn branches_exclusive(
    a: &[ConditionalBranch],
    b: &[ConditionalBranch],
    tests: &HashMap<usize, ExclusiveTest<'_>>,
) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].opener == b[j].opener {
            if a[i].branch != b[j].branch {
                return true;
            }
            i += 1;
            j += 1;
        } else if a[i].opener < b[j].opener {
            i += 1;
        } else {
            j += 1;
        }
    }
    for left in a {
        if left.branch != 0 {
            continue;
        }
        let Some(left_test) = tests.get(&left.opener) else {
            continue;
        };
        for right in b {
            if right.branch != 0 {
                continue;
            }
            let Some(right_test) = tests.get(&right.opener) else {
                continue;
            };
            if left_test.domain == right_test.domain
                && left_test.subject == right_test.subject
                && left_test.chain == right_test.chain
                && left_test.key != right_test.key
            {
                return true;
            }
        }
    }
    false
}

fn raw_conditional_token(suffix: &str) -> String {
    let mut name = String::from("\\if");
    for ch in suffix.chars() {
        if ch.is_ascii_alphabetic() {
            name.push(ch);
        } else {
            break;
        }
    }
    name
}

fn skip_source_trivia(source: &str, mut at: usize) -> usize {
    let bytes = source.as_bytes();
    loop {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        if bytes.get(at) != Some(&b'%') {
            return at;
        }
        while at < source.len() && !matches!(bytes[at], b'\r' | b'\n') {
            at += 1;
        }
    }
}

struct LiteralDefinition<'a> {
    name: &'a str,
    value: Option<&'a str>,
    end: usize,
}

fn is_simple_literal_body(raw: &str) -> bool {
    !raw.bytes().any(|byte| {
        matches!(
            byte,
            b'\\' | b'%' | b'{' | b'}' | b'#' | b'$' | b'&' | b'^' | b'_' | b'~'
        )
    })
}

fn literal_definition<'a>(
    tokens: &[Token],
    source: &'a str,
    mates: &DelimiterMates,
    command_index: usize,
) -> Option<LiteralDefinition<'a>> {
    let command = token_text(source, tokens[command_index]);
    let newcommand = match command {
        "\\def" | "\\edef" | "\\gdef" | "\\xdef" => false,
        "\\newcommand" | "\\renewcommand" => true,
        _ => return None,
    };
    let mut next = skip_trivia(tokens, command_index + 1);
    if newcommand
        && tokens
            .get(next)
            .is_some_and(|token| token.kind == TokenKind::Text && token_text(source, *token) == "*")
    {
        next = skip_trivia(tokens, next + 1);
    }
    let (name, after_target) = if tokens
        .get(next)
        .is_some_and(|token| token.kind == TokenKind::OpenBrace)
    {
        let close = mates.group(next)?;
        let inner = skip_trivia(tokens, next + 1);
        let token = *tokens.get(inner)?;
        if inner >= close || token.kind != TokenKind::Command {
            return None;
        }
        let span = extended_command_span(source, token);
        let after = tokens.partition_point(|candidate| candidate.span.start < span.end);
        if after > close
            || !source[span.end..tokens[close].span.start].trim().is_empty()
            || tokens[after..close]
                .iter()
                .any(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
        {
            return None;
        }
        (&source[span.start..span.end], close + 1)
    } else {
        let token = *tokens.get(next)?;
        if token.kind != TokenKind::Command {
            return None;
        }
        let span = extended_command_span(source, token);
        let after = tokens.partition_point(|candidate| candidate.span.start < span.end);
        (&source[span.start..span.end], after)
    };
    let body_open = skip_trivia(tokens, after_target);
    let (value, end) = if tokens
        .get(body_open)
        .is_some_and(|token| token.kind == TokenKind::OpenBrace)
    {
        let Some(close) = mates.group(body_open) else {
            return Some(LiteralDefinition {
                name,
                value: None,
                end: body_open + 1,
            });
        };
        let raw = &source[tokens[body_open].span.end..tokens[close].span.start];
        let value = is_simple_literal_body(raw).then_some(raw);
        (value, close + 1)
    } else {
        (None, after_target)
    };
    Some(LiteralDefinition { name, value, end })
}

type LiteralScopes<'a> = Vec<HashMap<&'a str, Option<&'a str>>>;

fn literal_value<'a>(scopes: &LiteralScopes<'a>, name: &str) -> Option<&'a str> {
    scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name).copied())
        .flatten()
}

fn set_literal_value<'a>(
    scopes: &mut LiteralScopes<'a>,
    name: &'a str,
    value: Option<&'a str>,
    global: bool,
) {
    let index = if global { 0 } else { scopes.len() - 1 };
    scopes[index].insert(name, value);
}

fn let_target_name<'a>(tokens: &[Token], source: &'a str, command_index: usize) -> Option<&'a str> {
    let next = skip_trivia(tokens, command_index + 1);
    let token = tokens
        .get(next)
        .filter(|token| token.kind == TokenKind::Command)?;
    let span = extended_command_span(source, *token);
    Some(&source[span.start..span.end])
}

fn ifnum_exclusive_test<'a>(
    tokens: &[Token],
    source: &'a str,
    command_index: usize,
    brace_depth: usize,
    depth: usize,
) -> Option<PendingExclusiveTest<'a>> {
    let subject_index = skip_trivia(tokens, command_index + 1);
    let subject_token = *tokens.get(subject_index)?;
    if subject_token.kind != TokenKind::Command {
        return None;
    }
    let subject_span = extended_command_span(source, subject_token);
    let subject = &source[subject_span.start..subject_span.end];
    let bytes = source.as_bytes();
    let mut at = skip_source_trivia(source, subject_span.end);
    if bytes.get(at) != Some(&b'=') {
        return None;
    }
    at = skip_source_trivia(source, at + 1);
    let negative = match bytes.get(at) {
        Some(b'+') => {
            at += 1;
            false
        }
        Some(b'-') => {
            at += 1;
            true
        }
        _ => false,
    };
    let digits_start = at;
    while bytes.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    if at == digits_start
        || bytes
            .get(at)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'.')
    {
        return None;
    }
    let digits = source[digits_start..at].trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let key = if negative && digits != "0" {
        Cow::Owned(format!("-{digits}"))
    } else {
        Cow::Borrowed(digits)
    };
    let body_start = tokens.partition_point(|token| token.span.start < at);
    Some(PendingExclusiveTest {
        domain: ExclusiveDomain::IfNum,
        subject,
        key,
        brace_depth,
        depth,
        body_start,
    })
}

fn ifx_exclusive_test<'a>(
    tokens: &[Token],
    source: &'a str,
    command_index: usize,
    scopes: &LiteralScopes<'a>,
    brace_depth: usize,
    depth: usize,
) -> Option<PendingExclusiveTest<'a>> {
    let first_index = skip_trivia(tokens, command_index + 1);
    let first = *tokens.get(first_index)?;
    if first.kind != TokenKind::Command {
        return None;
    }
    let first_span = extended_command_span(source, first);
    let after_first = tokens.partition_point(|token| token.span.start < first_span.end);
    let second_index = skip_trivia(tokens, after_first);
    let second = *tokens.get(second_index)?;
    if second.kind != TokenKind::Command {
        return None;
    }
    let second_span = extended_command_span(source, second);
    let probe = &source[second_span.start..second_span.end];
    let key = literal_value(scopes, probe)?;
    let body_start = tokens.partition_point(|token| token.span.start < second_span.end);
    Some(PendingExclusiveTest {
        domain: ExclusiveDomain::IfX,
        subject: &source[first_span.start..first_span.end],
        key: Cow::Borrowed(key),
        brace_depth,
        depth,
        body_start,
    })
}

fn only_probe_definitions_between(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    from: usize,
    to: usize,
    subject: &str,
) -> bool {
    let mut i = from;
    while i < to {
        let token = tokens[i];
        if matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment) {
            i += 1;
            continue;
        }
        if token.kind != TokenKind::Command {
            return false;
        }
        let Some(definition) = literal_definition(tokens, source, mates, i) else {
            return false;
        };
        if definition.name == subject || definition.value.is_none() {
            return false;
        }
        if definition.end <= i || definition.end > to {
            return false;
        }
        i = definition.end;
    }
    true
}

fn range_modifies_subject(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    from: usize,
    to: usize,
    subject: &str,
) -> bool {
    let mut i = from;
    while i < to {
        let token = tokens[i];
        if token.kind == TokenKind::Command {
            if let Some(definition) = literal_definition(tokens, source, mates, i)
                && definition.name == subject
            {
                return true;
            }
            if token_text(source, token) == "\\let"
                && let_target_name(tokens, source, i) == Some(subject)
            {
                return true;
            }
            let span = extended_command_span(source, token);
            if &source[span.start..span.end] == subject
                && source.as_bytes().get(skip_source_trivia(source, span.end)) == Some(&b'=')
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn sequential_tests_compatible(
    previous: &ExclusiveTest,
    current: &ExclusiveTest,
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
) -> bool {
    previous.end < current.start
        && previous.domain == current.domain
        && previous.subject == current.subject
        && previous.brace_depth == current.brace_depth
        && previous.depth == current.depth
        && only_probe_definitions_between(
            tokens,
            source,
            mates,
            previous.end + 1,
            current.start,
            current.subject,
        )
}

fn skip_one_argument(tokens: &[Token], mates: &DelimiterMates, next: usize) -> Option<usize> {
    let token = tokens.get(next)?;
    if token.kind == TokenKind::OpenBrace {
        mates.group(next).map(|close| close + 1)
    } else {
        Some(next + 1)
    }
}

fn after_extended_command(tokens: &[Token], token: Token, extended: &str) -> usize {
    skip_trivia(
        tokens,
        tokens
            .partition_point(|candidate| candidate.span.start < token.span.start + extended.len()),
    )
}

fn literal_optional_argument(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    index: usize,
) -> Option<(String, usize)> {
    if tokens
        .get(index)
        .is_none_or(|token| token_text(source, *token) != "[")
    {
        return None;
    }
    let after = mates.optional_after(index)?;
    let close = after.checked_sub(1)?;
    let raw = source.get(tokens[index].span.end..tokens[close].span.start)?;
    let trimmed = raw.trim();
    if trimmed.contains(['\\', '%', '{', '}', '#', '[', ']']) {
        return None;
    }
    Some((trimmed.to_owned(), after))
}

fn literal_braced_argument(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    index: usize,
) -> Option<(String, usize)> {
    if tokens
        .get(index)
        .is_none_or(|token| token.kind != TokenKind::OpenBrace)
    {
        return None;
    }
    let close = mates.group(index)?;
    let raw = source.get(tokens[index].span.end..tokens[close].span.start)?;
    let trimmed = raw.trim();
    if trimmed.contains(['\\', '%', '{', '}', '#']) {
        return None;
    }
    Some((trimmed.to_owned(), close + 1))
}

fn release_module_name(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    command_index: usize,
) -> Option<String> {
    let date_open = skip_trivia(tokens, command_index + 1);
    if tokens.get(date_open)?.kind != TokenKind::OpenBrace {
        return None;
    }
    let date_close = mates.group(date_open)?;
    let module_open = skip_trivia(tokens, date_close + 1);
    if tokens.get(module_open)?.kind != TokenKind::OpenBrace {
        return None;
    }
    let module_close = mates.group(module_open)?;
    let raw = source.get(tokens[module_open].span.end..tokens[module_close].span.start)?;
    let module = raw.trim();
    if module.is_empty()
        || !module.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'@' | b'_' | b':' | b'.' | b'-' | b'+' | b'\\')
        })
    {
        return None;
    }
    Some(module.to_owned())
}

fn setup_keyval_prefix(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    open: usize,
) -> Option<String> {
    let close = mates.group(open)?;
    let raw = source.get(tokens[open].span.end..tokens[close].span.start)?;
    let mut cleaned = String::with_capacity(raw.len());
    let mut comment = false;
    for ch in raw.chars() {
        if comment {
            if matches!(ch, '\r' | '\n') {
                comment = false;
                cleaned.push(ch);
            }
        } else if ch == '%' {
            comment = true;
        } else {
            cleaned.push(ch);
        }
    }
    for part in cleaned.split(',') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        if key.trim() != "prefix" {
            continue;
        }
        let value = value.trim();
        if value.is_empty()
            || value
                .chars()
                .any(|ch| ch.is_whitespace() || matches!(ch, '\\' | '%' | '{' | '}' | '#' | ','))
        {
            continue;
        }
        return Some(value.to_owned());
    }
    None
}

fn record_conditional_name(declared: &mut HashSet<String>, source: &str, token: Token) {
    let raw = token_text(source, token);
    if raw.starts_with("\\if") {
        declared.insert(raw.to_owned());
    }
    if let Some(extended) = extended_command_name(source, token)
        && (extended.starts_with("\\if") || !raw.starts_with("\\if"))
    {
        declared.insert(extended.to_owned());
    }
}

fn expl3_code_definition(name: &str) -> bool {
    matches!(
        name,
        "\\cs_new:Npn"
            | "\\cs_new_protected:Npn"
            | "\\cs_set:Npn"
            | "\\cs_set_protected:Npn"
            | "\\cs_gset:Npn"
            | "\\cs_gset_protected:Npn"
            | "\\cs_new:Nn"
            | "\\cs_new_protected:Nn"
            | "\\cs_set:Nn"
            | "\\cs_set_protected:Nn"
            | "\\cs_gset:Nn"
            | "\\cs_gset_protected:Nn"
    )
}

fn definition_target_and_body(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    i: usize,
    command: &str,
    extended: Option<&str>,
) -> Option<(usize, usize)> {
    if matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef") {
        let target = skip_trivia(tokens, i + 1);
        if tokens.get(target)?.kind != TokenKind::Command {
            return None;
        }
        let body = mates.next_brace(target + 1)?;
        return (tokens.get(body)?.kind == TokenKind::OpenBrace).then_some((target, body));
    }
    if extended.is_some_and(expl3_code_definition) {
        let end = extended.map_or(tokens[i].span.end, |name| tokens[i].span.start + name.len());
        let target = skip_trivia(
            tokens,
            tokens.partition_point(|token| token.span.start < end),
        );
        if tokens.get(target)?.kind != TokenKind::Command {
            return None;
        }
        let body = mates.next_brace(target + 1)?;
        return (tokens.get(body)?.kind == TokenKind::OpenBrace).then_some((target, body));
    }
    let declaration =
        LatexDeclaration::parse(command).filter(|declaration| declaration.is_command())?;
    let mut next = skip_trivia(tokens, i + 1);
    next = declaration.name_index(tokens, source, next);
    let token = *tokens.get(next)?;
    let (target, after) = if token.kind == TokenKind::OpenBrace {
        let close = mates.group(next)?;
        let target = (next + 1..close).find(|&index| tokens[index].kind == TokenKind::Command)?;
        (target, close + 1)
    } else if token.kind == TokenKind::Command {
        let end = extended_command_name(source, token)
            .map_or(token.span.end, |name| token.span.start + name.len());
        (
            next,
            tokens.partition_point(|candidate| candidate.span.start < end),
        )
    } else {
        return None;
    };
    let mut cursor = skip_trivia(tokens, after);
    for _ in 0..2 {
        if tokens
            .get(cursor)
            .is_some_and(|token| token_text(source, *token) == "[")
        {
            let after = mates.optional_after(cursor)?;
            cursor = skip_trivia(tokens, after);
        } else {
            break;
        }
    }
    if declaration.has_signature() {
        if tokens
            .get(cursor)
            .is_some_and(|token| token.kind == TokenKind::OpenBrace)
        {
            let close = mates.group(cursor)?;
            cursor = skip_trivia(tokens, close + 1);
        } else {
            return None;
        }
    }
    (tokens.get(cursor)?.kind == TokenKind::OpenBrace).then_some((target, cursor))
}

// A local helper that expands to an open conditional starts or ends with a
// conditional opener. Balanced conditionals and argument-taking if-macros stay
// ordinary definitions.
fn body_leaves_conditional_open(
    tokens: &[Token],
    source: &str,
    body_open: usize,
    body_close: usize,
) -> bool {
    let mut open = 0i32;
    let mut first_conditional = false;
    let mut first_seen = false;
    let mut last_conditional = false;
    let mut index = body_open + 1;
    while index < body_close {
        let token = tokens[index];
        if matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment) {
            index += 1;
            continue;
        }
        if token.kind == TokenKind::Command {
            let command = token_text(source, token);
            if command == "\\csname" {
                if !first_seen {
                    first_seen = true;
                    first_conditional = false;
                }
                last_conditional = false;
                if literal_csname_control(source, token.span.end) == Some("\\fi") {
                    open -= 1;
                }
                index += 1;
                continue;
            }
            let logical = extended_command_name(source, token).unwrap_or(command);
            let logical_end = token.span.start + logical.len();
            if matches!(command, "\\fi" | "\\else" | "\\or") {
                if !first_seen {
                    first_seen = true;
                    first_conditional = false;
                }
                last_conditional = false;
                if command == "\\fi" {
                    open -= 1;
                }
                index += 1;
                continue;
            }
            let conditional = (command.starts_with("\\if") || logical.starts_with("\\if"))
                && !is_non_conditional_if_macro(command)
                && !is_non_conditional_if_macro(logical);
            if !first_seen {
                first_seen = true;
                first_conditional = conditional;
            }
            last_conditional = conditional;
            if conditional {
                open += 1;
            }
            index += 1;
            while index < body_close && tokens[index].span.start < logical_end {
                index += 1;
            }
            continue;
        }
        if !first_seen {
            first_seen = true;
            first_conditional = false;
        }
        last_conditional = false;
        index += 1;
    }
    open > 0 && (first_conditional || last_conditional)
}

// A conditional token immediately before `}` is a template operand, such as a
// key-value handler switch, rather than a live branch opener.
fn conditional_provider_target(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    i: usize,
    command: &str,
    extended: Option<&str>,
) -> Option<usize> {
    let (target, body_open) =
        definition_target_and_body(tokens, source, mates, i, command, extended)?;
    let target_token = tokens[target];
    let raw = token_text(source, target_token);
    let logical = extended_command_name(source, target_token).unwrap_or(raw);
    if !(raw.starts_with("\\if") || logical.starts_with("\\if"))
        || is_non_conditional_if_macro(raw)
        || is_non_conditional_if_macro(logical)
    {
        return None;
    }
    let body_close = mates.group(body_open)?;
    body_leaves_conditional_open(tokens, source, body_open, body_close).then_some(target)
}

fn conditional_token_is_bare(tokens: &[Token], source: &str, i: usize) -> bool {
    let token = tokens[i];
    let end = extended_command_name(source, token)
        .map_or(token.span.end, |name| token.span.start + name.len());
    let next = skip_trivia(
        tokens,
        tokens.partition_point(|candidate| candidate.span.start < end),
    );
    tokens
        .get(next)
        .is_some_and(|token| token.kind == TokenKind::CloseBrace)
}

fn is_conditional_command(source: &str, token: Token, declared: &HashSet<String>) -> bool {
    let command = token_text(source, token);
    if is_known_conditional(command) || declared.contains(command) {
        return true;
    }
    extended_command_name(source, token)
        .is_some_and(|name| is_known_conditional(name) || declared.contains(name))
}

// pdfcprot defines `\ifpdftex` as a two-argument macro; two braced arguments
// distinguish that use from the block conditional with the same spelling.
fn is_two_group_pdftex_macro(
    tokens: &[Token],
    mates: &DelimiterMates,
    i: usize,
    command: &str,
) -> bool {
    if command != "\\ifpdftex" {
        return false;
    }
    let first = skip_trivia(tokens, i + 1);
    if tokens
        .get(first)
        .is_none_or(|token| token.kind != TokenKind::OpenBrace)
    {
        return false;
    }
    let Some(close) = mates.group(first) else {
        return false;
    };
    let second = skip_trivia(tokens, close + 1);
    tokens
        .get(second)
        .is_some_and(|token| token.kind == TokenKind::OpenBrace)
        && mates.group(second).is_some()
}

fn literal_csname_control(source: &str, from: usize) -> Option<&'static str> {
    let at = skip_source_trivia(source, from);
    let rest = source.get(at..)?;
    for (word, control) in [("fi", "\\fi"), ("else", "\\else"), ("or", "\\or")] {
        if let Some(after) = rest.strip_prefix(word)
            && after.starts_with("\\endcsname")
        {
            return Some(control);
        }
    }
    None
}

fn collect_declared_conditionals(
    context: &ConditionalContext<'_>,
) -> (HashSet<String>, HashSet<String>) {
    let ConditionalContext {
        tokens,
        source,
        opaque,
        bodies,
        regions,
        operands,
        mates,
        commands,
        names,
        ..
    } = *context;
    let mut declared = HashSet::new();
    let mut aliases = HashSet::new();
    let mut kv_prefix: Option<String> = None;
    for entry in commands {
        let i = entry.token as usize;
        let token = tokens[i];
        if !names.class(entry.name).has(Class::CONDITIONAL_NAMES)
            && !continues_command_name(source, token.span.end)
        {
            continue;
        }
        let offset = token.span.start;
        if inside_span(opaque, offset)
            || inside_span(bodies, offset)
            || in_verbatim_region(regions, offset)
            || is_operand(operands, offset)
        {
            continue;
        }
        let command = token_text(source, token);
        let extended = extended_command_name(source, token);
        if matches!(command, "\\newif" | "\\let") {
            let next = skip_trivia(tokens, i + 1);
            let candidate = if tokens
                .get(next)
                .is_some_and(|token| token.kind == TokenKind::Command)
            {
                tokens.get(next).copied()
            } else if command == "\\newif"
                && tokens
                    .get(next)
                    .is_some_and(|token| token.kind == TokenKind::OpenBrace)
            {
                mates.group(next).and_then(|close| {
                    tokens[next + 1..close]
                        .iter()
                        .find(|token| token.kind == TokenKind::Command)
                        .copied()
                })
            } else {
                None
            };
            if let Some(next) = candidate {
                let name = token_text(source, next);
                let logical = extended_command_name(source, next).unwrap_or(name);
                let target_conditional = name.starts_with("\\if") || logical.starts_with("\\if");
                let alias_conditional = command == "\\let" && !target_conditional && {
                    let end = extended_command_name(source, next)
                        .map_or(next.span.end, |extended| next.span.start + extended.len());
                    let rhs_index = skip_trivia(
                        tokens,
                        tokens.partition_point(|token| token.span.start < end),
                    );
                    tokens.get(rhs_index).is_some_and(|rhs| {
                        rhs.kind == TokenKind::Command
                            && is_conditional_command(source, *rhs, &declared)
                    })
                };
                if target_conditional {
                    record_conditional_name(&mut declared, source, next);
                } else if alias_conditional {
                    record_conditional_name(&mut aliases, source, next);
                } else if command == "\\newif" && name == "\\csname" {
                    let mut at = next.span.end;
                    let bytes = source.as_bytes();
                    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                        at += 1;
                    }
                    if source.get(at..).is_some_and(|rest| rest.starts_with("if")) {
                        let mut end = at + 2;
                        while bytes.get(end).is_some_and(u8::is_ascii_alphabetic) {
                            end += 1;
                        }
                        if end > at + 2 {
                            declared.insert(format!("\\if{}", &source[at + 2..end]));
                        }
                    }
                }
            }
        } else if command == "\\FamilyBoolKey" {
            let mut at = skip_trivia(tokens, i + 1);
            if tokens
                .get(at)
                .is_some_and(|token| token_text(source, *token) == "[")
            {
                let Some((_, after)) = literal_optional_argument(tokens, source, mates, at) else {
                    continue;
                };
                at = skip_trivia(tokens, after);
            }
            let Some((_, after)) = literal_braced_argument(tokens, source, mates, at) else {
                continue;
            };
            at = skip_trivia(tokens, after);
            let Some((_, after)) = literal_braced_argument(tokens, source, mates, at) else {
                continue;
            };
            at = skip_trivia(tokens, after);
            if let Some((variable, _)) = literal_braced_argument(tokens, source, mates, at)
                && !variable.is_empty()
            {
                declared.insert(raw_conditional_token(&variable));
            }
        } else if command == "\\SetupKeyvalOptions" {
            let open = skip_trivia(tokens, i + 1);
            if let Some(prefix) = setup_keyval_prefix(tokens, source, mates, open) {
                kv_prefix = Some(prefix);
            }
        } else if command == "\\DeclareBoolOption" {
            let Some(prefix) = kv_prefix.as_deref() else {
                continue;
            };
            let mut at = skip_trivia(tokens, i + 1);
            if tokens
                .get(at)
                .is_some_and(|token| token_text(source, *token) == "[")
            {
                let Some((_, after)) = literal_optional_argument(tokens, source, mates, at) else {
                    continue;
                };
                at = skip_trivia(tokens, after);
            }
            if let Some((name, _)) = literal_braced_argument(tokens, source, mates, at)
                && !name.is_empty()
            {
                declared.insert(raw_conditional_token(&format!("{prefix}{name}")));
            }
        } else if command == "\\define@boolkey" || extended == Some("\\define@boolkey") {
            let command_end = extended.map_or(token.span.end, |name| token.span.start + name.len());
            let mut at = skip_trivia(
                tokens,
                tokens.partition_point(|candidate| candidate.span.start < command_end),
            );
            while tokens
                .get(at)
                .is_some_and(|token| matches!(token_text(source, *token), "*" | "+"))
            {
                at = skip_trivia(tokens, at + 1);
            }
            let prefix = if tokens
                .get(at)
                .is_some_and(|token| token_text(source, *token) == "[")
            {
                let Some((prefix, after)) = literal_optional_argument(tokens, source, mates, at)
                else {
                    continue;
                };
                at = skip_trivia(tokens, after);
                prefix
            } else {
                "KV".to_owned()
            };
            let Some((family, after)) = literal_braced_argument(tokens, source, mates, at) else {
                continue;
            };
            at = skip_trivia(tokens, after);
            let header = if tokens
                .get(at)
                .is_some_and(|token| token_text(source, *token) == "[")
            {
                let Some((header, after)) = literal_optional_argument(tokens, source, mates, at)
                else {
                    continue;
                };
                at = skip_trivia(tokens, after);
                Some(header)
            } else {
                None
            };
            let Some((key, _)) = literal_braced_argument(tokens, source, mates, at) else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            let suffix = if let Some(header) = header {
                format!("{header}{key}")
            } else {
                let mut suffix = String::new();
                if !prefix.is_empty() {
                    suffix.push_str(&prefix);
                    suffix.push('@');
                }
                if !family.is_empty() {
                    suffix.push_str(&family);
                    suffix.push('@');
                }
                suffix.push_str(&key);
                suffix
            };
            declared.insert(raw_conditional_token(&suffix));
        } else if (matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef")
            || LatexDeclaration::parse(command).is_some_and(|declaration| declaration.is_command())
            || extended.is_some_and(expl3_code_definition))
            && let Some(target) =
                conditional_provider_target(tokens, source, mates, i, command, extended)
        {
            record_conditional_name(&mut declared, source, tokens[target]);
        }
    }
    (declared, aliases)
}

fn is_non_conditional_if_macro(command: &str) -> bool {
    matches!(
        command,
        "\\ifthenelse"
            | "\\ifdef"
            | "\\ifundef"
            | "\\ifdefmacro"
            | "\\ifdefparam"
            | "\\ifdefprefix"
            | "\\ifdefprotected"
            | "\\ifdefempty"
            | "\\ifdefvoid"
            | "\\ifdefequal"
            | "\\ifdefstring"
            | "\\ifdefstrequal"
            | "\\ifdefcounter"
            | "\\ifdeflength"
            | "\\ifdefdimen"
            | "\\ifcsdef"
            | "\\ifcsundef"
            | "\\ifcsempty"
            | "\\ifcsvoid"
            | "\\ifcsstring"
            | "\\ifcsstrequal"
            | "\\ifcsequal"
            | "\\ifcsmacro"
            | "\\ifcsparam"
            | "\\ifcslength"
            | "\\ifcsdimen"
            | "\\ifcscounter"
            | "\\ifbool"
            | "\\ifboolexpr"
            | "\\ifstrequal"
            | "\\ifstrempty"
            | "\\ifblank"
            | "\\ifnotblank"
            | "\\ifnotempty"
            | "\\ifnot"
            | "\\ifnumcomp"
            | "\\ifnumequal"
            | "\\ifnumgreater"
            | "\\ifnumless"
            | "\\ifdimcomp"
            | "\\ifdimequal"
            | "\\ifdimgreater"
            | "\\ifdimless"
            | "\\ifstr"
            | "\\ifstrcmp"
            | "\\ifstrstart"
            | "\\ifstrmatch"
            | "\\ifstrdigit"
            | "\\ifstrnum"
            | "\\iftoggle"
            | "\\ifnodedefined"
            | "\\ifpatchable"
            | "\\ifiscs"
            | "\\ifsingletoken"
            | "\\iffirsttoken"
            | "\\iflasttoken"
            | "\\ifthispageodd"
            | "\\iflanguage"
            | "\\iflanguageloaded"
            | "\\ifinlist"
            | "\\ifinlistcs"
            | "\\ifempty"
            | "\\ifnumber"
            | "\\ifnextchar"
            | "\\ifstar"
            | "\\ifnotundefined"
            | "\\ifnamesequal"
            | "\\ifnameundef"
    )
}

struct ConditionalContext<'a> {
    tokens: &'a [Token],
    source: &'a str,
    opaque: &'a [Span],
    bodies: &'a [Span],
    body_units: &'a [Span],
    regions: &'a [VerbatimRegion],
    operands: &'a LetOperands,
    mates: &'a DelimiterMates,
    commands: &'a [CommandToken],
    marks: &'a [u32],
    names: &'a Names,
}

impl<'a> ConditionalContext<'a> {
    fn scan(
        &self,
        declared: &HashSet<String>,
        strict_commands: &[StrictDefinition<'_>],
        allow_unknown: bool,
    ) -> Option<ConditionalAnalysis<'a>> {
        let ConditionalContext {
            tokens,
            source,
            opaque,
            bodies,
            regions,
            operands,
            mates,
            commands,
            marks,
            names,
            ..
        } = *self;
        let mut declared_names = vec![false; names.len()];
        for name in declared {
            if let Some(name) = names.find(name) {
                declared_names[name as usize] = true;
            }
        }
        let mut commands = commands.iter();
        let mut in_opaque = inside_spans(opaque);
        let mut in_body = inside_spans(bodies);
        let mut in_region = region_cursor(regions);
        let mut at_operand = ascending(&operands.entries, |&(start, _)| start);
        let mut previous_mark = 0;
        let mut paths = vec![Vec::new(); strict_commands.len()];
        let mut stack: Vec<ConditionalFrame> = Vec::new();
        let mut ended_branches: Vec<ConditionalBranch> = Vec::new();
        let mut loops: Vec<usize> = Vec::new();
        let mut pending_operands = 0usize;
        let mut in_csname_operand = false;
        let mut skip_until: Option<usize> = None;
        let mut expand_next = false;
        let mut valid = true;
        let mut strict_cursor = 0usize;
        let mut brace_depth = 0usize;
        let mut literal_scopes: LiteralScopes = vec![HashMap::new()];
        let mut tests: HashMap<usize, ExclusiveTest> = HashMap::new();
        let mut last_completed: Option<ExclusiveTest> = None;
        let mut next_chain = 0usize;
        let mut release_modules: HashMap<String, (usize, u32)> = HashMap::new();
        let mut releases: Vec<Option<ConditionalBranch>> = Vec::new();
        let mut terminated_at: Option<usize> = None;
        for &mark in marks {
            let i = mark as usize;
            let token = tokens[i];
            // A token between two marks can only be an operand.
            let between = std::mem::replace(&mut previous_mark, i + 1)..i;
            if (pending_operands > 0 || expand_next) && !in_csname_operand {
                for token in &tokens[between] {
                    if matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment) {
                        continue;
                    }
                    if pending_operands > 0 {
                        pending_operands -= 1;
                    } else {
                        expand_next = false;
                        break;
                    }
                }
            }
            match token.kind {
                TokenKind::OpenBrace => {
                    brace_depth += 1;
                    literal_scopes.push(HashMap::new());
                }
                TokenKind::CloseBrace => {
                    brace_depth = brace_depth.saturating_sub(1);
                    if literal_scopes.len() > 1 {
                        literal_scopes.pop();
                    }
                }
                _ => {}
            }
            let name = (token.kind == TokenKind::Command)
                .then(|| commands.next().expect("one entry for each command").name);
            let offset = token.span.start;
            if strict_cursor < strict_commands.len() && strict_commands[strict_cursor].token == i {
                let protected = in_verbatim_region(regions, offset)
                    || is_operand(operands, offset)
                    || inside_span(opaque, offset);
                if !protected && pending_operands == 0 && !in_csname_operand {
                    let path = &mut paths[strict_cursor];
                    path.extend(ended_branches.iter().copied());
                    path.extend(stack.iter().map(|frame| ConditionalBranch {
                        opener: frame.opener,
                        branch: frame.branch,
                    }));
                    path.extend(releases.iter().flatten().copied());
                    path.sort_unstable_by_key(|branch| branch.opener);
                }
                strict_cursor += 1;
            }
            if let Some(end) = skip_until {
                if i < end {
                    continue;
                }
                skip_until = None;
            }
            if in_csname_operand {
                if token.kind == TokenKind::Command && token_text(source, token) == "\\endcsname" {
                    in_csname_operand = false;
                }
                continue;
            }
            if pending_operands > 0 {
                pending_operands -= 1;
                if token.kind == TokenKind::Command && token_text(source, token) == "\\csname" {
                    in_csname_operand = true;
                }
                continue;
            }
            let expanded = std::mem::take(&mut expand_next);
            let Some(name) = name else {
                continue;
            };
            if !names.class(name).has(Class::CONDITIONAL_SCAN)
                && !declared_names[name as usize]
                && !continues_command_name(source, token.span.end)
            {
                continue;
            }
            let is_opaque = in_opaque(offset);
            let skipped_region = in_body(offset) || in_region(offset) || at_operand(offset);
            if (skipped_region || is_opaque) && !expanded {
                let csname = !skipped_region && token_text(source, token) == "\\csname";
                if !csname {
                    continue;
                }
            }
            let raw_command = token_text(source, token);
            let command = if raw_command == "\\csname" {
                literal_csname_control(source, token.span.end).unwrap_or(raw_command)
            } else {
                raw_command
            };
            let extended = extended_command_name(source, token);
            let previous_is_global = || {
                significant(&tokens[..i]).next().is_some_and(|previous| {
                    previous.kind == TokenKind::Command
                        && !is_operand(operands, previous.span.start)
                        && token_text(source, *previous) == "\\global"
                })
            };
            if let Some(definition) = literal_definition(tokens, source, mates, i) {
                let global = matches!(command, "\\gdef" | "\\xdef") || previous_is_global();
                let value = if stack.is_empty() {
                    definition.value
                } else {
                    None
                };
                set_literal_value(&mut literal_scopes, definition.name, value, global);
                continue;
            }
            if command == "\\expandafter" {
                expand_next = true;
                continue;
            }
            if command == "\\IncludeInRelease" {
                let frame = release_module_name(tokens, source, mates, i).map(|module| {
                    let next = release_modules.entry(module).or_insert((i, 0));
                    let branch = ConditionalBranch {
                        opener: next.0,
                        branch: next.1,
                    };
                    next.1 = next.1.saturating_add(1);
                    branch
                });
                releases.push(frame);
                continue;
            }
            if command == "\\EndIncludeInRelease" {
                releases.pop();
                continue;
            }
            if command == "\\endinput" {
                if brace_depth == 0
                    && !skipped_region
                    && !is_opaque
                    && stack.is_empty()
                    && loops.is_empty()
                    && releases.iter().all(Option::is_none)
                {
                    terminated_at = Some(
                        source[token.span.end..]
                            .find(['\r', '\n'])
                            .map_or(source.len(), |offset| token.span.end + offset),
                    );
                    break;
                }
                // An early \endinput in a top-level branch leaves later source
                // on the alternate path after \fi.
                if brace_depth == 0
                    && !skipped_region
                    && stack.len() == 1
                    && let Some(frame) = stack.last_mut()
                    && frame.kind == ConditionalKind::If
                    && frame.branch < 2
                {
                    frame.endinput_branches |= 1 << frame.branch;
                }
                continue;
            }
            if command == "\\newif" {
                let next = skip_trivia(tokens, i + 1);
                if tokens.get(next).is_some_and(|next| {
                    next.kind == TokenKind::Command && token_text(source, *next) == "\\csname"
                }) {
                    in_csname_operand = true;
                } else if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if command != "\\newif"
                && let Some(extended) = extended
                && !extended.starts_with("\\if")
                && extended.ends_with("newif")
            {
                let next = after_extended_command(tokens, token, extended);
                if tokens.get(next).is_some_and(|next| {
                    next.kind == TokenKind::Command && token_text(source, *next) == "\\csname"
                }) {
                    in_csname_operand = true;
                } else if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if extended == Some("\\@ifdefinable") {
                let next = after_extended_command(tokens, token, "\\@ifdefinable");
                if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if matches!(command, "\\ifthenelse" | "\\ifundef") {
                let next = skip_trivia(tokens, i + 1);
                if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if is_two_group_pdftex_macro(tokens, mates, i, command) {
                continue;
            }
            if command == "\\loop" {
                loops.push(stack.len());
                continue;
            }
            if command == "\\repeat" {
                if let Some(depth) = loops.pop() {
                    if stack.len() < depth {
                        valid = false;
                    } else {
                        stack.truncate(depth);
                    }
                }
                continue;
            }
            if command == "\\let" {
                if let Some(name) = let_target_name(tokens, source, i) {
                    let global = previous_is_global();
                    set_literal_value(&mut literal_scopes, name, None, global);
                }
                continue;
            }
            if command == "\\csname" {
                let at = skip_raw_trivia(source, token.span.end);
                if let Some(rest) = source.get(at..)
                    && let Some(after_if) = rest.strip_prefix("if")
                {
                    let name = raw_conditional_token(after_if);
                    if is_known_conditional(&name) || declared.contains(&name) {
                        stack.push(ConditionalFrame {
                            opener: i,
                            kind: ConditionalKind::If,
                            branch: 0,
                            else_seen: false,
                            endinput_branches: 0,
                            else_token: None,
                            test: None,
                        });
                        in_csname_operand = true;
                    }
                }
                continue;
            }
            if command == "\\else" {
                if let Some(frame) = stack.last_mut() {
                    if frame.else_seen {
                        valid = false;
                    } else {
                        frame.else_seen = true;
                        frame.else_token = Some(i);
                        frame.branch = match frame.kind {
                            ConditionalKind::If => 1,
                            ConditionalKind::IfCase => frame.branch + 1,
                        };
                    }
                } else {
                    valid = false;
                }
                continue;
            }
            if command == "\\or" {
                if let Some(frame) = stack.last_mut() {
                    if frame.kind == ConditionalKind::IfCase && !frame.else_seen {
                        frame.branch += 1;
                    } else {
                        valid = false;
                    }
                } else {
                    valid = false;
                }
                continue;
            }
            if command == "\\fi" {
                if let Some(frame) = stack.pop() {
                    if stack.is_empty() && frame.kind == ConditionalKind::If {
                        // Code after \fi runs only when the branch that ended
                        // input was not taken, so it belongs to the other branch.
                        let branch = match frame.endinput_branches {
                            1 => Some(1),
                            2 => Some(0),
                            _ => None,
                        };
                        if let Some(branch) = branch {
                            ended_branches.push(ConditionalBranch {
                                opener: frame.opener,
                                branch,
                            });
                        }
                    }
                    if let Some(pending) = frame.test {
                        let branch_end = frame.else_token.unwrap_or(i);
                        let body_start = pending.body_start.min(branch_end);
                        let modifies = range_modifies_subject(
                            tokens,
                            source,
                            mates,
                            body_start,
                            branch_end,
                            pending.subject,
                        );
                        if modifies {
                            last_completed = None;
                        } else {
                            let mut test = ExclusiveTest {
                                domain: pending.domain,
                                subject: pending.subject,
                                key: pending.key,
                                chain: 0,
                                start: frame.opener,
                                end: i,
                                brace_depth: pending.brace_depth,
                                depth: pending.depth,
                            };
                            if let Some(previous) = last_completed.as_ref()
                                && sequential_tests_compatible(
                                    previous, &test, tokens, source, mates,
                                )
                            {
                                test.chain = previous.chain;
                            } else {
                                test.chain = next_chain;
                                next_chain += 1;
                            }
                            tests.insert(frame.opener, test.clone());
                            last_completed = Some(test);
                        }
                    }
                } else {
                    valid = false;
                }
                continue;
            }
            if is_conditional_command(source, token, declared) {
                if conditional_token_is_bare(tokens, source, i) {
                    continue;
                }
                let kind = if command == "\\ifcase" {
                    ConditionalKind::IfCase
                } else {
                    ConditionalKind::If
                };
                let test = match command {
                    "\\ifnum" => ifnum_exclusive_test(tokens, source, i, brace_depth, stack.len()),
                    "\\ifx" => ifx_exclusive_test(
                        tokens,
                        source,
                        i,
                        &literal_scopes,
                        brace_depth,
                        stack.len(),
                    ),
                    _ => None,
                };
                stack.push(ConditionalFrame {
                    opener: i,
                    kind,
                    branch: 0,
                    else_seen: false,
                    endinput_branches: 0,
                    else_token: None,
                    test,
                });
                match command {
                    "\\ifcsname" => in_csname_operand = true,
                    "\\if" => {
                        let extended = tokens.get(i + 1).is_some_and(|next| {
                            next.kind == TokenKind::Text && next.span.start == token.span.end
                        });
                        if !extended {
                            pending_operands = 2;
                        }
                    }
                    "\\ifcat" | "\\iffontchar" | "\\ifx" => pending_operands = 2,
                    "\\ifeof" | "\\ifvoid" | "\\ifhbox" | "\\ifvbox" | "\\ifdefined" => {
                        pending_operands = 1;
                    }
                    _ => {}
                }
                continue;
            }
            if allow_unknown && command.starts_with("\\if") && !is_non_conditional_if_macro(command)
            {
                let next = skip_trivia(tokens, i + 1);
                let next_is_argument = tokens.get(next).is_some_and(|token| {
                    token.kind == TokenKind::OpenBrace || token_text(source, *token) == "["
                });
                if !next_is_argument {
                    stack.push(ConditionalFrame {
                        opener: i,
                        kind: ConditionalKind::If,
                        branch: 0,
                        else_seen: false,
                        endinput_branches: 0,
                        else_token: None,
                        test: None,
                    });
                }
            }
        }
        if !valid || !stack.is_empty() || in_csname_operand || !loops.is_empty() {
            return None;
        }
        Some(ConditionalAnalysis {
            paths,
            tests,
            terminated_at,
        })
    }

    fn branches(&self, strict_commands: &[StrictDefinition<'_>]) -> ConditionalAnalysis<'a> {
        if strict_commands.is_empty() {
            return ConditionalAnalysis::empty(0);
        }
        let (declared, aliases) = collect_declared_conditionals(self);
        let scan_scope = |scope: &HashSet<String>| {
            self.scan(scope, strict_commands, false)
                .or_else(|| self.scan(scope, strict_commands, true))
        };
        let mut analysis = if aliases.is_empty() {
            scan_scope(&declared)
        } else {
            let full: HashSet<String> = declared.union(&aliases).cloned().collect();
            scan_scope(&full).or_else(|| scan_scope(&declared))
        }
        .unwrap_or_else(|| ConditionalAnalysis::empty(strict_commands.len()));
        self.apply_body_conditionals(&declared, strict_commands, &mut analysis);
        analysis
    }

    /// Branch paths from conditionals inside delayed template bodies stay local:
    /// surrounding source is not exposed to body branches, nested bodies are
    /// analyzed separately, and malformed or opaque bodies keep conservative paths.
    fn apply_body_conditionals(
        &self,
        declared: &HashSet<String>,
        strict_commands: &[StrictDefinition<'_>],
        analysis: &mut ConditionalAnalysis,
    ) {
        if self.body_units.is_empty() || strict_commands.is_empty() {
            return;
        }
        // The unit around each unit. A unit's descendants follow it directly.
        let mut outer = Vec::with_capacity(self.body_units.len());
        let mut open: Vec<usize> = Vec::new();
        for (index, unit) in self.body_units.iter().enumerate() {
            while open
                .last()
                .is_some_and(|&outer| self.body_units[outer].end <= unit.start)
            {
                open.pop();
            }
            outer.push(open.last().copied());
            open.push(index);
        }
        let mut by_unit: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        for (strict_index, strict) in strict_commands.iter().enumerate() {
            let offset = self.tokens[strict.token].span.start;
            let mut unit = self
                .body_units
                .partition_point(|span| span.start <= offset)
                .checked_sub(1);
            while let Some(index) = unit
                && self.body_units[index].end <= offset
            {
                unit = outer[index];
            }
            if let Some(index) = unit {
                by_unit
                    .entry(index)
                    .or_default()
                    .push((strict_index, strict.token));
            }
        }
        for (unit_index, mut targets) in by_unit {
            targets.sort_unstable_by_key(|&(_, token_index)| token_index);
            let span = self.body_units[unit_index];
            let nested = &self.body_units[unit_index + 1..];
            let children = &nested[..nested.partition_point(|child| child.start < span.end)];
            let Some(paths) = self.scan_body_span(span, children, declared, &targets) else {
                continue;
            };
            for ((strict_index, _), path) in targets.into_iter().zip(paths) {
                if path.is_empty() {
                    continue;
                }
                let target_path = &mut analysis.paths[strict_index];
                target_path.extend(path);
                target_path.sort_unstable_by_key(|branch| branch.opener);
            }
        }
    }

    fn scan_body_span(
        &self,
        span: Span,
        children: &[Span],
        declared: &HashSet<String>,
        targets: &[(usize, usize)],
    ) -> Option<Vec<Vec<ConditionalBranch>>> {
        let ConditionalContext {
            tokens,
            source,
            opaque,
            regions,
            operands,
            mates,
            ..
        } = *self;
        let start = tokens.partition_point(|token| token.span.start < span.start);
        let end = tokens.partition_point(|token| token.span.start < span.end);
        let mut frames: Vec<(usize, ConditionalKind, u32, bool)> = Vec::new();
        let mut loops: Vec<usize> = Vec::new();
        let mut pending_operands = 0usize;
        let mut in_csname_operand = false;
        let mut skip_until: Option<usize> = None;
        let mut valid = true;
        let mut target_cursor = 0usize;
        let mut paths = vec![Vec::new(); targets.len()];
        for i in start..end {
            let token = tokens[i];
            let offset = token.span.start;
            let protected = inside_span(children, offset)
                || inside_span(opaque, offset)
                || in_verbatim_region(regions, offset)
                || is_operand(operands, offset);
            if target_cursor < targets.len() && targets[target_cursor].1 == i {
                if !protected && pending_operands == 0 && !in_csname_operand {
                    paths[target_cursor] = frames
                        .iter()
                        .map(|&(opener, _, branch, _)| ConditionalBranch { opener, branch })
                        .collect();
                }
                target_cursor += 1;
            }
            if let Some(end) = skip_until {
                if i < end {
                    continue;
                }
                skip_until = None;
            }
            let trivia = matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment);
            if trivia {
                continue;
            }
            if in_csname_operand {
                if token.kind == TokenKind::Command && token_text(source, token) == "\\endcsname" {
                    in_csname_operand = false;
                }
                continue;
            }
            if pending_operands > 0 {
                pending_operands -= 1;
                if token.kind == TokenKind::Command && token_text(source, token) == "\\csname" {
                    in_csname_operand = true;
                }
                continue;
            }
            if protected || token.kind != TokenKind::Command {
                continue;
            }
            let raw_command = token_text(source, token);
            let command = if raw_command == "\\csname" {
                literal_csname_control(source, token.span.end).unwrap_or(raw_command)
            } else {
                raw_command
            };
            if command == "\\else" {
                if let Some(frame) = frames.last_mut() {
                    if frame.3 {
                        valid = false;
                    } else {
                        frame.3 = true;
                        frame.2 = match frame.1 {
                            ConditionalKind::If => 1,
                            ConditionalKind::IfCase => frame.2 + 1,
                        };
                    }
                } else {
                    valid = false;
                }
                continue;
            }
            if command == "\\or" {
                if let Some(frame) = frames.last_mut() {
                    if frame.1 == ConditionalKind::IfCase && !frame.3 {
                        frame.2 += 1;
                    } else {
                        valid = false;
                    }
                } else {
                    valid = false;
                }
                continue;
            }
            if command == "\\fi" {
                if frames.pop().is_none() {
                    valid = false;
                }
                continue;
            }
            if is_two_group_pdftex_macro(tokens, mates, i, command) {
                continue;
            }
            if command == "\\loop" {
                loops.push(frames.len());
                continue;
            }
            if command == "\\repeat" {
                if let Some(depth) = loops.pop() {
                    if frames.len() < depth {
                        valid = false;
                    } else {
                        frames.truncate(depth);
                    }
                }
                continue;
            }
            if command == "\\newif" {
                let next = skip_trivia(tokens, i + 1);
                if tokens.get(next).is_some_and(|next| {
                    next.kind == TokenKind::Command && token_text(source, *next) == "\\csname"
                }) {
                    in_csname_operand = true;
                } else if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if command != "\\newif"
                && let Some(extended) = extended_command_name(source, token)
                && !extended.starts_with("\\if")
                && extended.ends_with("newif")
            {
                let next = after_extended_command(tokens, token, extended);
                if tokens.get(next).is_some_and(|next| {
                    next.kind == TokenKind::Command && token_text(source, *next) == "\\csname"
                }) {
                    in_csname_operand = true;
                } else if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if extended_command_name(source, token) == Some("\\@ifdefinable") {
                let next = after_extended_command(tokens, token, "\\@ifdefinable");
                if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if matches!(command, "\\ifthenelse" | "\\ifundef") {
                let next = skip_trivia(tokens, i + 1);
                if let Some(end) = skip_one_argument(tokens, mates, next) {
                    skip_until = Some(end);
                }
                continue;
            }
            if is_conditional_command(source, token, declared) {
                if conditional_token_is_bare(tokens, source, i) {
                    continue;
                }
                let kind = if command == "\\ifcase" {
                    ConditionalKind::IfCase
                } else {
                    ConditionalKind::If
                };
                frames.push((i, kind, 0, false));
                match command {
                    "\\ifcsname" => in_csname_operand = true,
                    "\\if" => {
                        let extended = tokens.get(i + 1).is_some_and(|next| {
                            next.kind == TokenKind::Text && next.span.start == token.span.end
                        });
                        if !extended {
                            pending_operands = 2;
                        }
                    }
                    "\\ifcat" | "\\iffontchar" | "\\ifx" => pending_operands = 2,
                    "\\ifeof" | "\\ifvoid" | "\\ifhbox" | "\\ifvbox" | "\\ifdefined" => {
                        pending_operands = 1;
                    }
                    _ => {}
                }
            }
        }
        if !valid
            || !frames.is_empty()
            || in_csname_operand
            || !loops.is_empty()
            || target_cursor != targets.len()
        {
            return None;
        }
        Some(paths)
    }
}

/// A definition that reports an error when its command already exists.
struct StrictDefinition<'a> {
    symbol: usize,
    command: &'a str,
    token: usize,
    suffix: Option<&'a str>,
}

/// Definitions of one name in source order.
#[derive(Default)]
struct Definitions {
    macros: Vec<usize>,
    environments: Vec<usize>,
    label: Option<usize>,
}

/// Definitions by name identifier.
#[derive(Default)]
struct DefinitionIndex {
    /// One more than the index of the name's entry, or zero.
    slots: Vec<u32>,
    entries: Vec<Definitions>,
}

impl DefinitionIndex {
    fn get(&self, name: NameId) -> Option<&Definitions> {
        let slot = *self.slots.get(name as usize)?;
        self.entries.get((slot as usize).checked_sub(1)?)
    }

    fn entry(&mut self, name: NameId) -> &mut Definitions {
        let slot = &mut self.slots[name as usize];
        if *slot == 0 {
            self.entries.push(Definitions::default());
            *slot = self.entries.len() as u32;
        }
        &mut self.entries[*slot as usize - 1]
    }
}

/// A range index over the definitions of one heavily shadowed name. A whole
/// range can be skipped when its scopes cannot contain the reference. Keep
/// bounds for regular definitions (last visible wins) and provide commands
/// (first visible wins). The leaves follow the original candidate order.
struct ScopedDefinitions {
    bounds: Vec<[Range<u32>; 2]>,
}

impl ScopedDefinitions {
    fn new(tree: &SyntaxTree, ids: &[usize], fallback: &HashSet<usize>) -> Self {
        let first = ids.len().next_power_of_two();
        const EMPTY_SCOPE: Range<u32> = Range {
            start: u32::MAX,
            end: 0,
        };
        let mut bounds = vec![[EMPTY_SCOPE, EMPTY_SCOPE]; 2 * first];
        for (leaf, &id) in bounds[first..].iter_mut().zip(ids) {
            let scope = tree.symbols[id].scope;
            leaf[usize::from(fallback.contains(&id))] =
                scope as u32..tree.nodes[scope].after() as u32;
        }
        for i in (1..first).rev() {
            bounds[i] = std::array::from_fn(|kind| {
                let left = &bounds[2 * i][kind];
                let right = &bounds[2 * i + 1][kind];
                left.start.min(right.start)..left.end.max(right.end)
            });
        }
        Self { bounds }
    }

    fn lookup(&self, scope: NodeId, ids: &[usize]) -> Option<usize> {
        let count = self.bounds.len() / 2;
        self.find::<false>(scope, ids, 1, count)
            .or_else(|| self.find::<true>(scope, ids, 1, count))
    }

    fn find<const PROVIDED: bool>(
        &self,
        scope: NodeId,
        ids: &[usize],
        node: usize,
        count: usize,
    ) -> Option<usize> {
        if ids.is_empty() || !self.bounds[node][usize::from(PROVIDED)].contains(&(scope as u32)) {
            return None;
        }
        if count == 1 {
            return Some(ids[0]);
        }
        let half = count / 2;
        let (left, right) = ids.split_at(half.min(ids.len()));
        let earlier = || self.find::<PROVIDED>(scope, left, node * 2, half);
        let later = || self.find::<PROVIDED>(scope, right, node * 2 + 1, half);
        if PROVIDED {
            earlier().or_else(later)
        } else {
            later().or_else(earlier)
        }
    }
}

fn symbols_and_semantics(tree: &mut SyntaxTree, source: &str, structure: &Structure) {
    let Structure {
        lexed:
            Lexed {
                regions,
                operands,
                commands,
                marks,
                ..
            },
        mates,
        protection: Protection {
            body_opens, opaque, ..
        },
        ..
    } = structure;
    let body_units = body_unit_spans(&tree.tokens, body_opens, mates);
    let bodies = merge_spans(&body_units);
    let mut definition_tokens = Vec::new();
    let mut strict_definitions = Vec::new();
    let mut fallback_definitions = HashSet::new();
    let mut tentative_label_refs = HashSet::new();
    let mut at_operand = ascending(&operands.entries, |&(start, _)| start);
    let mut in_verbatim = verbatim_body_cursor(regions);
    let mut in_bodies = inside_spans(&bodies);
    for entry in commands {
        if !tree.names.class(entry.name).has(Class::DECLARES) {
            continue;
        }
        let i = entry.token as usize;
        let scope = entry.scope as usize;
        let token = tree.tokens[i];
        if sorted_contains(&definition_tokens, token.span.start)
            || at_operand(token.span.start)
            || in_verbatim(token.span.start)
        {
            continue;
        }
        let command = token_text(source, token);
        let in_body = in_bodies(token.span.start);
        let declaration = LatexDeclaration::parse(command);
        if (matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef" | "\\font" | "\\let")
            || declaration.is_some_and(LatexDeclaration::is_command)
            || is_register_definition(command))
            // In \the\font and \fontname\font, \font denotes the current
            // font rather than a definition. Other constructed or indirect
            // operands remain beyond this ordinary-category source scan.
            && !(command == "\\font"
                && significant(&tree.tokens[..i])
                    .next()
                    .is_some_and(|token| {
                        token.kind == TokenKind::Command
                            && matches!(
                                token_text(source, *token),
                                "\\the" | "\\fontname" | "\\hyphenchar" | "\\skewchar"
                            )
                    }))
            && let Some(span) = macro_definition_target(&tree.tokens, source, mates, i, command, declaration, operands)
        {
            sorted_insert(&mut definition_tokens, span.start);
            let mut previous = significant(&tree.tokens[..i]);
            if !source[span.start..span.end].starts_with('\\') {
                previous.next(); // \expandafter
            }
            let previous_is_global = previous.next().is_some_and(|t| {
                t.kind == TokenKind::Command
                    && token_text(source, *t) == "\\global"
                    && !is_operand(operands, t.span.start)
            });
            drop(previous);
            let scope = if !in_body
                && (matches!(command, "\\gdef" | "\\xdef")
                    || previous_is_global
                    || is_register_definition(command))
            {
                tree.root
            } else {
                scope
            };
            let id = add_symbol(tree, SymbolKind::MacroDefinition, source, span, scope, 0);
            if matches!(
                command,
                "\\newcommand"
                    | "\\NewDocumentCommand"
                    | "\\NewExpandableDocumentCommand"
                    | "\\DeclareMathOperator"
            ) {
                strict_definitions.push(StrictDefinition {
                    symbol: id,
                    command,
                    token: i,
                    suffix: definition_suffix(&tree.tokens, source, i, span)
                        .map(|span| &source[span.start..span.end]),
                });
            } else if matches!(
                command,
                "\\providecommand"
                    | "\\ProvideDocumentCommand"
                    | "\\ProvideExpandableDocumentCommand"
            ) {
                fallback_definitions.insert(id);
            }
        }
        if !in_body {
            if let Some(declaration) = declaration.filter(|d| !d.is_command())
                && let Some(open) = tree.tokens.get(declaration.name_index(
                    &tree.tokens,
                    source,
                    skip_trivia(&tree.tokens, i + 1),
                ))
                && let Some((name, span, after)) = literal_argument(source, open.span.start)
                && (!declaration.has_signature()
                    || source.as_bytes().get(skip_raw_trivia(source, after)) == Some(&b'{'))
                && !name.is_empty()
                && !name.contains(['#', '$', '&', '^', '~'])
            {
                let kind = SymbolKind::EnvironmentDefinition;
                let id = add_symbol(tree, kind, source, span, scope, 0);
                if matches!(
                    command,
                    "\\provideenvironment" | "\\ProvideDocumentEnvironment"
                ) {
                    fallback_definitions.insert(id);
                }
            }
            if command == "\\label"
                && !read_unexpanded(source, significant(&tree.tokens[..i]), operands)
                && let Some(span) = label_span(source, token.span.end)
            {
                add_symbol(tree, SymbolKind::LabelDefinition, source, span, scope, 0);
            }
            if let Some(level) = section_level(command)
                && let Some(span) = section_title(&tree.tokens, source, mates, i)
            {
                add_symbol(tree, SymbolKind::Section, source, span, scope, level);
            }
        }
        if matches!(command, "\\begin" | "\\end")
            && let Some((span, _)) = literal_argument_span(source, token.span.end)
            && valid_environment_name(&source[span.start..span.end])
        {
            let kind = SymbolKind::EnvironmentReference;
            add_symbol(tree, kind, source, span, scope, 0);
        }
        if let Some((form, mut index)) =
            Reference::arguments(command, &tree.tokens, source, mates, i)
            && !read_unexpanded(source, significant(&tree.tokens[..i]), operands)
        {
            let count = if form == Reference::Range { 2 } else { 1 };
            for _ in 0..count {
                let Some(open) = tree
                    .tokens
                    .get(index)
                    .copied()
                    .filter(|t| t.kind == TokenKind::OpenBrace)
                else {
                    break;
                };
                tree.reference_arguments
                    .push((open.span.start, form == Reference::List));
                let Some(close) = mates.group(index) else {
                    break;
                };
                index = skip_trivia(&tree.tokens, close + 1);
                let start = open.span.end;
                let end = tree.tokens[close].span.start;
                let argument = &source[start..end];
                if argument.contains(['{', '}', '\\', '%']) {
                    continue;
                }
                let mut at = start;
                for key in argument.split(|ch| form == Reference::List && ch == ',') {
                    let span = Span {
                        start: at,
                        end: at + key.len(),
                    };
                    at = span.end + 1;
                    if key.trim().is_empty() || key.contains('#') {
                        continue;
                    }
                    let id = add_symbol(tree, SymbolKind::LabelReference, source, span, scope, 0);
                    if in_body {
                        tentative_label_refs.insert(id);
                    }
                }
            }
        }
    }
    // Arguments of a range can follow those of a command inside the first one.
    // The last entry for an opening wins.
    tree.reference_arguments.reverse();
    tree.reference_arguments.sort_by_key(|&(open, _)| open);
    tree.reference_arguments.dedup_by_key(|&mut (open, _)| open);

    let mut definitions = DefinitionIndex {
        slots: vec![0; tree.names.len()],
        ..DefinitionIndex::default()
    };
    let mut duplicate_labels = Vec::new();
    for (i, symbol) in tree.symbols.iter().enumerate() {
        if symbol.name.is_empty() {
            continue;
        }
        match symbol.kind {
            SymbolKind::MacroDefinition => {
                definitions.entry(symbol.name_id).macros.push(i);
            }
            SymbolKind::LabelDefinition if !symbol.name.contains('\\') => {
                let label = &mut definitions.entry(symbol.name_id).label;
                if label.is_none() {
                    *label = Some(i);
                } else {
                    duplicate_labels.push(i);
                }
            }
            SymbolKind::EnvironmentDefinition => {
                definitions.entry(symbol.name_id).environments.push(i);
            }
            _ => {}
        }
    }
    let mut in_verbatim = verbatim_body_cursor(regions);
    let mut at_definition = ascending(&definition_tokens, |&start| start);
    for entry in commands {
        let i = entry.token as usize;
        let scope = entry.scope as usize;
        let token = tree.tokens[i];
        let start = token.span.start;
        if at_definition(start) || in_verbatim(start) {
            continue;
        }
        let kind = SymbolKind::MacroReference;
        if tree.names.class(entry.name).has(Class::IRREGULAR) && !is_operand(operands, start) {
            let command = token_text(source, token);
            if command == "\\csname"
                && !read_unexpanded(source, significant(&tree.tokens[..i]), operands)
                && let Some(target) = constructed_name(source, token.span)
                && !sorted_contains(&definition_tokens, target.name.start)
            {
                add_symbol(tree, kind, source, target.name, scope, 0);
            }
            if has_own_syntax(command) {
                continue;
            }
        }
        if continues_command_name(source, token.span.end) {
            let extended = extended_command_span(source, token);
            if extended != token.span
                && let Some(name) = tree.names.find(&source[extended.start..extended.end])
                && definitions
                    .get(name)
                    .is_some_and(|names| !names.macros.is_empty())
            {
                tree.add_symbol(kind, name, extended, scope, 0);
                continue;
            }
        }
        if tree.names.class(entry.name).has(Class::IRREGULAR) {
            add_symbol(tree, kind, source, token.span, scope, 0);
        } else {
            tree.add_symbol(kind, entry.name, token.span, scope, 0);
        }
    }
    let mut scoped = HashMap::new();
    for i in 0..tree.symbols.len() {
        let symbol = &tree.symbols[i];
        let candidates = match symbol.kind {
            SymbolKind::LabelReference
                if !symbol.name.is_empty() && !symbol.name.contains('\\') =>
            {
                let target = definitions
                    .get(symbol.name_id)
                    .and_then(|names| names.label);
                if target.is_none() && !tentative_label_refs.contains(&i) {
                    tree.diagnostics.push(diagnostic(
                        symbol.span,
                        Severity::Warning,
                        LintPolicy::UNDEFINED_LABEL,
                        format!("Reference to undefined label {:?}", symbol.name),
                    ));
                }
                tree.symbols[i].target = target;
                continue;
            }
            SymbolKind::EnvironmentReference => definitions
                .get(symbol.name_id)
                .map(|names| &names.environments),
            SymbolKind::MacroReference => {
                definitions.get(symbol.name_id).map(|names| &names.macros)
            }
            _ => continue,
        };
        let Some(candidates) = candidates else {
            continue;
        };
        // In \let\x=\x the value still denotes the previous \x.
        let at = match operands.get(symbol.span.start) {
            Some(LetOperand::Value { target }) => *target,
            _ => symbol.span.start,
        };
        let before = candidates.partition_point(|&id| tree.symbols[id].span.start < at);
        let mut best = None;
        for (scanned, &id) in candidates[..before].iter().rev().enumerate() {
            if scanned == 16 {
                // A definition belongs to exactly one candidate list.
                let index = scoped.entry(candidates[0]).or_insert_with(|| {
                    ScopedDefinitions::new(tree, candidates, &fallback_definitions)
                });
                best = index.lookup(symbol.scope, &candidates[..before]);
                break;
            }
            if is_scope_ancestor(tree, tree.symbols[id].scope, symbol.scope) {
                best = Some(id);
                if !fallback_definitions.contains(&id) {
                    break;
                }
            }
        }
        tree.symbols[i].target = best;
    }
    for i in duplicate_labels {
        let symbol = &tree.symbols[i];
        tree.diagnostics.push(diagnostic(
            symbol.span,
            Severity::Warning,
            LintPolicy::DUPLICATE_LABEL,
            format!("Duplicate label {:?}", symbol.name),
        ));
    }
    let conditionals = ConditionalContext {
        tokens: &tree.tokens,
        source,
        opaque,
        bodies: &bodies,
        body_units: &body_units,
        regions,
        operands,
        mates,
        commands,
        marks,
        names: &tree.names,
    }
    .branches(&strict_definitions);
    let mut seen: HashMap<(NodeId, NameId, Option<&str>), Vec<usize>> = HashMap::new();
    for (index, strict) in strict_definitions.iter().enumerate() {
        let symbol = &tree.symbols[strict.symbol];
        if conditionals
            .terminated_at
            .is_some_and(|end| symbol.span.start >= end)
        {
            continue;
        }
        let previous = seen
            .entry((symbol.scope, symbol.name_id, strict.suffix))
            .or_default();
        let duplicate = previous.iter().any(|&earlier| {
            !branches_exclusive(
                &conditionals.paths[index],
                &conditionals.paths[earlier],
                &conditionals.tests,
            )
        });
        previous.push(index);
        if duplicate {
            let command = strict.command;
            let name = &symbol.name;
            let suffix = strict.suffix.unwrap_or_default();
            tree.diagnostics.push(diagnostic(
                symbol.span,
                Severity::Warning,
                LintPolicy::DUPLICATE_COMMAND,
                format!("Duplicate {command} definition for {name}{suffix} in this scope"),
            ));
        }
    }
}

/// Commands that the reference pass leaves to their own syntax.
fn has_own_syntax(command: &str) -> bool {
    is_inline_verbatim(command) || matches!(command, "\\(" | "\\)" | "\\[" | "\\]")
}

fn changes_categories(command: &str) -> bool {
    matches!(
        command,
        "\\catcode" | "\\ExplSyntaxOn" | "\\ExplSyntaxOff" | "\\makeatletter" | "\\makeatother"
    )
}

impl SyntaxTree {
    #[cold]
    #[inline(never)]
    fn lex_slow(&mut self, source: &str) -> (Lexed, DelimiterMates, Protection) {
        let Self { tokens, names, .. } = self;
        let mut lexed = tokenize_into(source, tokens, names, TokenizeMode::Raw);
        let mut mates = DelimiterMates::new(tokens, source, &lexed.marks);
        let protect = |tokens: &[Token], names: &Names, lexed: &Lexed, mates: &DelimiterMates| {
            analyze_protection(
                tokens,
                source,
                mates,
                &lexed.operands,
                &lexed.commands,
                names,
            )
        };
        let mut protection = protect(tokens, names, &lexed, &mates);
        let scan = VerbatimScan {
            protected: protection.protected_spans(tokens, &mates),
            environments: protection.verbatim_environments.clone(),
        };
        lexed.regions =
            detect_verbatim_regions(&lexed.candidates, source, &scan, &lexed.operands, names);
        if !lexed.regions.is_empty() {
            let harmless = verbatim_bodies_are_harmless(tokens, source, &lexed.regions);
            let collapsed = collapse_verbatim_regions(tokens, &lexed.regions);
            if collapsed {
                relist(source, names, tokens, &mut lexed);
            } else {
                lexed = tokenize_into(source, tokens, names, TokenizeMode::Scan(&scan));
            }
            mates = DelimiterMates::new(tokens, source, &lexed.marks);
            if !collapsed || !harmless {
                protection = protect(tokens, names, &lexed, &mates);
            }
        }
        (lexed, mates, protection)
    }

    /// Replace this tree's contents with a fresh parse of `source`, reusing
    /// token, node, symbol and name allocations.
    pub fn reparse(&mut self, source: &str) {
        self.rebuild(source, false);
    }

    fn rebuild(&mut self, source: &str, retain: bool) -> Option<Structure> {
        assert_addressable(source);
        self.names.prune();
        let lexed = tokenize_into(
            source,
            &mut self.tokens,
            &mut self.names,
            TokenizeMode::Fast,
        );
        self.build_from_tokens(source, retain, lexed)
    }

    fn build_from_tokens(&mut self, source: &str, retain: bool, lexed: Lexed) -> Option<Structure> {
        let fast = (!lexed.has_custom_verbatim)
            .then(|| {
                let mates = DelimiterMates::new(&self.tokens, source, &lexed.marks);
                let protection = analyze_protection(
                    &self.tokens,
                    source,
                    &mates,
                    &lexed.operands,
                    &lexed.commands,
                    &self.names,
                );
                verbatim_regions_are_live(&lexed.regions, &self.tokens, &mates, &protection)
                    .then_some((lexed, mates, protection))
            })
            .flatten();
        let retain = retain && fast.is_some();
        let (mut lexed, mates, protection) = fast.unwrap_or_else(|| self.lex_slow(source));
        let text_opens = text_body_opens(
            &self.tokens,
            source,
            &lexed.operands,
            &lexed.commands,
            &self.names,
        );
        // Every mark can add at most one node besides its own leaf.
        let estimated_nodes = self.tokens.len() + lexed.marks.len() + 2 * lexed.regions.len() + 16;
        self.nodes.clear();
        self.nodes.reserve(estimated_nodes);
        self.nodes.push(Node {
            label: structure_label(NodeKind::Document),
            start: 0,
            end: source.len() as u32,
            parent: NO_PARENT,
            first_token: 0,
            end_token: self.tokens.len() as u32,
            after: 1,
        });
        self.root = 0;
        self.diagnostics.clear();
        build_nodes(self, source, &mut lexed, &mates, &protection, &text_opens);
        let structure = Structure {
            lexed,
            mates,
            protection,
            text_opens,
            diagnostics: std::mem::take(&mut self.diagnostics),
            reads_raw_lines: false,
        };
        self.analyze(source, &structure);
        self.names.settle();
        retain.then(|| structure.bounded(self)).flatten()
    }

    fn analyze(&mut self, source: &str, structure: &Structure) {
        self.symbols.clear();
        self.symbols.reserve(structure.lexed.commands.len() + 16);
        self.reference_arguments.clear();
        let mut diagnostics = structure.diagnostics.clone();
        packages::check(self, source, &mut diagnostics);
        self.diagnostics = diagnostics;
        symbols_and_semantics(self, source, structure);
        for command in &structure.lexed.commands {
            if self.names.class(command.name).has(Class::CATEGORY) {
                let span = self.tokens[command.token as usize].span;
                if !is_operand(&structure.lexed.operands, span.start) {
                    self.diagnostics.push(diagnostic(
                        span,
                        Severity::Warning,
                        LintPolicy::CATEGORY_CHANGE,
                        "Source structure after category-code changes is approximate",
                    ));
                }
            }
        }
        self.diagnostics
            .sort_by_key(|entry| (entry.span.start, entry.span.end));
    }
}

/// Parse a source snapshot without expansion. Diagnostics remain useful for
/// incomplete editor buffers; unsupported category-changing syntax is noted.
pub fn parse(source: &str) -> SyntaxTree {
    let mut tree = empty_tree();
    tree.reparse(source);
    tree
}

fn empty_tree() -> SyntaxTree {
    SyntaxTree {
        root: 0,
        nodes: Vec::new(),
        tokens: Vec::new(),
        diagnostics: Vec::new(),
        symbols: Vec::new(),
        reference_arguments: Vec::new(),
        names: Names::default(),
    }
}
