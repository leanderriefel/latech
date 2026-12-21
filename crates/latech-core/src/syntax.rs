//! Recoverable, lossless source syntax under ordinary LaTeX category assumptions.
//!
//! This is an editor-facing concrete syntax tree. It does not expand macros or
//! implement TeX's mutable category-code tokenizer (`TexEngine` does that).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use crate::{Diagnostic, Lexer, LintPolicy, Severity, Span, Token, TokenKind};

mod citations;
mod incremental;
mod packages;
#[cfg(test)]
mod tests;
pub use citations::{
    BibItem, BibliographyKind, BibliographyResource, CitationCall, CitationSlot, CitationSlotKind,
    CitationSyntax,
};

use incremental::Structure;
pub use incremental::{PreservedSyntax, SyntaxSnapshot};

pub type NodeId = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Group,
    MacroBody,
    OptionalArgument,
    Command,
    Environment { name: String },
    InlineMath,
    DisplayMath,
    Comment,
    Verbatim,
    Token(TokenKind),
}

/// Every node uses half-open UTF-8 source offsets and indexes the unchanged
/// token sequence. Children are stored in source order in an arena.
#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub span: Span,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub token_range: Range<usize>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolOccurrence {
    pub kind: SymbolKind,
    pub name: String,
    pub span: Span,
    /// Visibility scope for macro definitions; global definitions use the root.
    /// Other occurrences use their containing syntax node.
    pub scope: NodeId,
    /// Index into `SyntaxTree::symbols`, when a source definition can be found.
    pub target: Option<usize>,
    /// Section nesting level (0 for non-sections).
    pub level: u8,
}

#[derive(Debug, Clone)]
pub struct SyntaxTree {
    pub root: NodeId,
    pub nodes: Vec<Node>,
    /// Contiguous token spans reconstruct the source byte for byte.
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<SymbolOccurrence>,
    reference_arguments: HashMap<usize, bool>,
}

#[derive(Debug, Clone)]
enum VerbatimRegion {
    Inline {
        span: Span,
        closed: bool,
    },
    Environment {
        span: Span,
        name: String,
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

#[derive(Debug, Clone)]
enum FrameKind {
    Root,
    Group,
    /// A literal text-list/alignment body starts its own math-delimiter nest.
    TextGroup,
    MacroBody,
    OptionalArgument(bool),
    Environment(String),
    Math(MathDelimiter),
}

#[derive(Debug, Clone)]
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
    math: [usize; 4],
    environments: BTreeMap<String, usize>,
}

impl MathDelimiter {
    fn index(self) -> usize {
        match self {
            Self::Dollar => 0,
            Self::DoubleDollar => 1,
            Self::Parenthesis => 2,
            Self::Bracket => 3,
        }
    }
}

impl OpenCounts {
    fn add(&mut self, kind: &FrameKind) {
        match kind {
            FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody => self.groups += 1,
            FrameKind::Math(delimiter) => self.math[delimiter.index()] += 1,
            FrameKind::Environment(name) => {
                *self.environments.entry(name.clone()).or_default() += 1
            }
            FrameKind::Root | FrameKind::OptionalArgument(_) => {}
        }
    }

    fn remove(&mut self, kind: &FrameKind) {
        match kind {
            FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody => self.groups -= 1,
            FrameKind::Math(delimiter) => self.math[delimiter.index()] -= 1,
            FrameKind::Environment(name) => {
                if let Some(count) = self.environments.get_mut(name) {
                    *count -= 1;
                    if *count == 0 {
                        self.environments.remove(name);
                    }
                }
            }
            FrameKind::Root | FrameKind::OptionalArgument(_) => {}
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

#[inline]
fn push_split_text(tokens: &mut Vec<Token>, token: Token, source: &str) {
    let bytes = &source.as_bytes()[token.span.start..token.span.end];
    if !bytes.iter().any(|&byte| matches!(byte, b'[' | b']')) {
        tokens.push(token);
        return;
    }
    push_split_text_slow(tokens, token, bytes);
}

#[cold]
#[inline(never)]
fn push_split_text_slow(tokens: &mut Vec<Token>, token: Token, bytes: &[u8]) {
    let mut start = token.span.start;
    for (relative, &byte) in bytes.iter().enumerate() {
        let offset = token.span.start + relative;
        if matches!(byte, b'[' | b']') {
            if start < offset {
                tokens.push(Token {
                    kind: TokenKind::Text,
                    span: Span { start, end: offset },
                });
            }
            tokens.push(Token {
                kind: TokenKind::Text,
                span: Span {
                    start: offset,
                    end: offset + 1,
                },
            });
            start = offset + 1;
        }
    }
    if start < token.span.end {
        tokens.push(Token {
            kind: TokenKind::Text,
            span: Span {
                start,
                end: token.span.end,
            },
        });
    }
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

fn append_lexed(tokens: &mut Vec<Token>, source: &str, span: Span) {
    for mut token in Lexer::new(&source[span.start..span.end]) {
        token.span.start += span.start;
        token.span.end += span.start;
        if token.kind == TokenKind::Text {
            push_split_text(tokens, token, source);
        } else {
            tokens.push(token);
        }
    }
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

fn append_verbatim_environment(
    tokens: &mut Vec<Token>,
    regions: &mut Vec<VerbatimRegion>,
    source: &str,
    token: Token,
    name: String,
    begin_end: usize,
    brace_depth: &mut usize,
) -> usize {
    let ending = verbatim_environment_end(source, begin_end, &name);
    let body_end = ending.map_or(source.len(), |span| span.start);
    let end = ending.map_or(source.len(), |span| span.end);
    let before = tokens.len();
    tokens.push(token);
    append_lexed(
        tokens,
        source,
        Span {
            start: token.span.end,
            end: begin_end,
        },
    );
    update_brace_depth(tokens, before, brace_depth);
    if begin_end < body_end {
        tokens.push(Token {
            kind: TokenKind::Text,
            span: Span {
                start: begin_end,
                end: body_end,
            },
        });
    }
    if let Some(ending) = ending {
        let before = tokens.len();
        append_lexed(tokens, source, ending);
        update_brace_depth(tokens, before, brace_depth);
    }
    regions.push(VerbatimRegion::Environment {
        span: Span {
            start: token.span.start,
            end,
        },
        name,
        begin_end,
        body_end,
        end_start: ending.map(|span| span.start),
    });
    end
}

#[derive(Clone, Copy)]
enum TokenizeMode<'a> {
    Raw,
    Fast,
    Scan(&'a VerbatimScan),
}

#[derive(Clone, Copy)]
enum LetOperand {
    Target { name: Span },
    Value { target: usize },
}

#[derive(Default)]
struct LetOperands(Vec<(usize, LetOperand)>);

impl LetOperands {
    fn record(&mut self, first: Span, name: Span, value: Span) {
        debug_assert!(self.0.last().is_none_or(|&(start, _)| start < first.start));
        debug_assert!(first.start < value.start);
        self.0.push((first.start, LetOperand::Target { name }));
        self.0
            .push((value.start, LetOperand::Value { target: name.start }));
    }

    fn get(&self, offset: usize) -> Option<&LetOperand> {
        let i = self
            .0
            .binary_search_by_key(&offset, |&(start, _)| start)
            .ok()?;
        Some(&self.0[i].1)
    }

    fn in_source_order(&self) -> impl FnMut(usize) -> bool + '_ {
        let mut remaining = self.0.as_slice();
        move |offset| {
            while let Some(&(start, _)) = remaining.first() {
                if start >= offset {
                    return start == offset;
                }
                remaining = &remaining[1..];
            }
            false
        }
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

struct VerbatimScan {
    protected: Vec<Span>,
    environments: HashSet<String>,
}

impl VerbatimScan {
    fn skips(&self, offset: usize) -> bool {
        inside_span(&self.protected, offset)
    }

    fn is_verbatim_environment(&self, name: &str) -> bool {
        is_verbatim_environment(name) || self.environments.contains(name)
    }
}

fn update_brace_depth(tokens: &[Token], from: usize, depth: &mut usize) {
    for token in &tokens[from..] {
        match token.kind {
            TokenKind::OpenBrace => *depth += 1,
            TokenKind::CloseBrace => *depth = depth.saturating_sub(1),
            _ => {}
        }
    }
}

fn tokenize_into(
    source: &str,
    tokens: &mut Vec<Token>,
    mode: TokenizeMode,
) -> (
    Vec<VerbatimRegion>,
    LetOperands,
    Vec<Token>,
    bool,
    Vec<usize>,
) {
    tokens.clear();
    let wanted = (source.len() / 4).min(64 * 1024) + 16;
    if tokens.capacity() < wanted {
        tokens.reserve(wanted);
    }
    let mut regions = Vec::new();
    let mut operands = LetOperands::default();
    let mut candidates = Vec::new();
    let mut commands = Vec::with_capacity((source.len() / 64).min(16 * 1024) + 8);
    let mut has_custom_verbatim = false;
    let mut lexer = Lexer::new(source);
    let mut brace_depth = 0usize;
    let mut offset = 0;
    while offset < source.len() {
        lexer.seek(offset);
        let Some(token) = lexer.next() else {
            break;
        };
        if token.kind == TokenKind::Command {
            let command = token_text(source, token);
            // Both operands are read as tokens, even when one spells \verb,
            // \begin, a math delimiter, or another definition primitive.
            if command == "\\let"
                && let Some((first, target, value)) =
                    let_declaration(source, token, tokens.as_slice(), &operands, brace_depth)
            {
                operands.record(first, target.name, value);
                let before = tokens.len();
                tokens.push(token);
                append_lexed(
                    tokens,
                    source,
                    Span {
                        start: token.span.end,
                        end: value.end,
                    },
                );
                for (offset, appended) in tokens[before..].iter().enumerate() {
                    if appended.kind == TokenKind::Command {
                        commands.push(before + offset);
                    }
                }
                offset = value.end;
                continue;
            }
            if matches!(
                command,
                "\\DefineVerbatimEnvironment" | "\\lstnewenvironment" | "\\lstdefinenewenvironment"
            ) {
                has_custom_verbatim = true;
            }
            let inline_verbatim = is_inline_verbatim(command);
            if inline_verbatim || command == "\\begin" {
                let detect = match mode {
                    TokenizeMode::Raw => {
                        candidates.push(token);
                        false
                    }
                    TokenizeMode::Fast => true,
                    TokenizeMode::Scan(scan) => !scan.skips(token.span.start),
                };
                if detect {
                    if inline_verbatim {
                        if let Some((end, closed)) = valid_inline_verbatim(source, token, command) {
                            commands.push(tokens.len());
                            tokens.push(token);
                            if token.span.end < end {
                                tokens.push(Token {
                                    kind: TokenKind::Text,
                                    span: Span {
                                        start: token.span.end,
                                        end,
                                    },
                                });
                            }
                            regions.push(VerbatimRegion::Inline {
                                span: Span {
                                    start: token.span.start,
                                    end,
                                },
                                closed,
                            });
                            offset = end;
                            continue;
                        }
                    } else if let Some((name_span, begin_end)) =
                        literal_argument_span(source, token.span.end)
                    {
                        let name = &source[name_span.start..name_span.end];
                        let is_verbatim = match mode {
                            TokenizeMode::Raw => false,
                            TokenizeMode::Fast => is_verbatim_environment(name),
                            TokenizeMode::Scan(scan) => scan.is_verbatim_environment(name),
                        };
                        if is_verbatim {
                            let before = tokens.len();
                            offset = append_verbatim_environment(
                                tokens,
                                &mut regions,
                                source,
                                token,
                                name.to_owned(),
                                begin_end,
                                &mut brace_depth,
                            );
                            for (delta, appended) in tokens[before..].iter().enumerate() {
                                if appended.kind == TokenKind::Command {
                                    commands.push(before + delta);
                                }
                            }
                            continue;
                        }
                    }
                }
            }
        }
        if token.kind == TokenKind::Command {
            commands.push(tokens.len());
            tokens.push(token);
        } else if token.kind == TokenKind::Text {
            push_split_text(tokens, token, source);
        } else {
            match token.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
            tokens.push(token);
        }
        offset = token.span.end;
    }
    (regions, operands, candidates, has_custom_verbatim, commands)
}

#[inline(never)]
fn detect_verbatim_regions(
    candidates: &[Token],
    source: &str,
    scan: &VerbatimScan,
    operands: &LetOperands,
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
                name: name.to_owned(),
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
    for region in regions {
        let offset = region.span().start;
        if inside_span(&protection.opaque, offset) {
            return false;
        }
        for &open in &protection.body_opens {
            if open > offset {
                break;
            }
            let index = tokens.partition_point(|token| token.span.start < open);
            if tokens
                .get(index)
                .is_some_and(|token| token.span.start == open)
            {
                match mates.group(index) {
                    Some(close) if offset < tokens[close].span.end => return false,
                    Some(_) => {}
                    None => return false,
                }
            }
        }
    }
    true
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

const NO_MATE: usize = usize::MAX;

struct DelimiterMates {
    braces: Vec<usize>,
    brackets: Vec<(usize, usize)>,
    brace_tokens: Vec<usize>,
    open_braces: usize,
    commands: usize,
}

impl DelimiterMates {
    fn new(tokens: &[Token], source: &str) -> Self {
        let mut braces = Vec::new();
        let mut brackets = Vec::new();
        let mut brace_stack = Vec::new();
        let mut bracket_stack = Vec::new();
        let mut brace_tokens = Vec::new();
        let mut open_braces = 0;
        let mut commands = 0;
        let bytes = source.as_bytes();
        for (i, token) in tokens.iter().copied().enumerate() {
            match token.kind {
                TokenKind::OpenBrace => {
                    open_braces += 1;
                    if braces.is_empty() {
                        braces.resize(tokens.len(), NO_MATE);
                    }
                    brace_stack.push(i);
                    brace_tokens.push(i);
                }
                TokenKind::CloseBrace => {
                    brace_tokens.push(i);
                    if let Some(open) = brace_stack.pop() {
                        braces[open] = i;
                    }
                }
                TokenKind::Text if token.span.end - token.span.start == 1 => {
                    match bytes[token.span.start] {
                        b'[' => bracket_stack.push(i),
                        b']' => {
                            if let Some(open) = bracket_stack.pop() {
                                brackets.push((open, i));
                            }
                        }
                        _ => {}
                    }
                }
                TokenKind::Command => commands += 1,
                _ => {}
            }
        }
        brackets.sort_unstable_by_key(|&(open, _)| open);
        Self {
            braces,
            brackets,
            brace_tokens,
            open_braces,
            commands,
        }
    }

    fn group(&self, opening: usize) -> Option<usize> {
        self.braces
            .get(opening)
            .copied()
            .filter(|&close| close != NO_MATE)
    }

    fn optional_after(&self, opening: usize) -> Option<usize> {
        self.brackets
            .binary_search_by_key(&opening, |&(open, _)| open)
            .ok()
            .map(|index| self.brackets[index].1 + 1)
    }

    fn next_brace(&self, from: usize) -> Option<usize> {
        self.brace_tokens
            .get(self.brace_tokens.partition_point(|&index| index < from))
            .copied()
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
        if !self.body_opens.is_empty() && !mates.braces.is_empty() {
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
        let mut merged: Vec<Span> = Vec::new();
        for span in spans {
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
    command_indices: Option<&[usize]>,
) -> Protection {
    let mut protection = Protection::default();
    let mut endcsnames: Option<Vec<usize>> = None;
    let mut visit = |i: usize, token: Token| {
        if token.kind != TokenKind::Command {
            return;
        }
        let command = token_text(source, token);
        let extended = extended_command_name(source, token);
        if extended == Some("\\@boole@def") {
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
        if !command_may_affect_protection(command) || is_operand(operands, token.span.start) {
            return;
        }
        if matches!(
            command,
            "\\DefineVerbatimEnvironment" | "\\lstnewenvironment" | "\\lstdefinenewenvironment"
        ) && let Some((name, _, _)) = literal_argument(source, token.span.end)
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
                protection.body_opens.push(tokens[body].span.start);
                for member in &tokens[target..body] {
                    if matches!(member.kind, TokenKind::OpenBrace | TokenKind::CloseBrace)
                        || matches!(token_text(source, *member), "[" | "]")
                    {
                        continue;
                    }
                    protection.add_opaque(member.span);
                }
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
            protection.body_opens.push(tokens[body].span.start);
            for member in &tokens[next..body] {
                if matches!(member.kind, TokenKind::OpenBrace | TokenKind::CloseBrace)
                    || matches!(token_text(source, *member), "[" | "]")
                {
                    continue;
                }
                protection.add_opaque(member.span);
            }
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
            let ends = endcsnames.get_or_insert_with(|| {
                tokens
                    .iter()
                    .enumerate()
                    .filter_map(|(index, candidate)| {
                        (candidate.kind == TokenKind::Command
                            && token_text(source, *candidate) == "\\endcsname")
                            .then_some(index)
                    })
                    .collect()
            });
            let position = ends.partition_point(|&index| index <= i);
            if let Some(&end) = ends.get(position) {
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
    if let Some(indices) = command_indices {
        for &i in indices {
            if let Some(&token) = tokens.get(i) {
                visit(i, token);
            }
        }
    } else {
        for (i, token) in tokens.iter().copied().enumerate() {
            visit(i, token);
        }
    }
    protection.finish();
    protection
}

/// Recognize only direct literal bodies. Macro aliases and computed dimensions
/// need execution; treating their next arbitrary brace as a body is unsound.
fn text_body_opens(
    tokens: &[Token],
    source: &str,
    operands: &LetOperands,
    command_indices: Option<&[usize]>,
) -> Vec<usize> {
    let mut opens = Vec::new();
    let mut visit = |i: usize, token: Token| {
        let command = token_text(source, token);
        if !matches!(
            command,
            "\\hbox"
                | "\\vbox"
                | "\\vtop"
                | "\\vcenter"
                | "\\vadjust"
                | "\\insert"
                | "\\halign"
                | "\\valign"
        ) || is_operand(operands, token.span.start)
        {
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
    if let Some(indices) = command_indices {
        for &i in indices {
            if let Some(&token) = tokens.get(i) {
                visit(i, token);
            }
        }
    } else {
        for (i, &token) in tokens.iter().enumerate() {
            if token.kind == TokenKind::Command {
                visit(i, token);
            }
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
        self.reference_arguments.get(&opening).copied()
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
        kind: NodeKind,
        span: Span,
        token_range: Range<usize>,
    ) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            span,
            parent: Some(parent),
            children: Vec::new(),
            token_range,
        });
        self.nodes[parent].children.push(id);
        id
    }

    #[inline]
    fn leaf(&mut self, parent: NodeId, token_index: usize) -> NodeId {
        let token = self.tokens[token_index];
        let kind = match token.kind {
            TokenKind::Command => NodeKind::Command,
            TokenKind::Comment => NodeKind::Comment,
            other => NodeKind::Token(other),
        };
        self.add_node(parent, kind, token.span, token_index..token_index + 1)
    }

    fn finish_node(&mut self, id: NodeId, end: usize, end_token: usize) {
        self.nodes[id].span.end = end;
        self.nodes[id].token_range.end = end_token;
    }

    fn raw_children(&mut self, parent: NodeId, start: usize, end: usize) {
        let mut argument: Option<NodeId> = None;
        for i in start..end {
            let token = self.tokens[i];
            if token.kind == TokenKind::OpenBrace && argument.is_none() {
                let id = self.add_node(
                    parent,
                    NodeKind::Group,
                    Span {
                        start: token.span.start,
                        end: token.span.end,
                    },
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
            format!("Environment {name:?} has no matching \\end"),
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
        counts.remove(&frame.kind);
        close_incomplete(tree, frame, at, token_index);
    }
    let frame = frames.pop().expect("target remains");
    counts.remove(&frame.kind);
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
        counts.remove(&frame.kind);
        match frame.kind {
            FrameKind::Environment(_) | FrameKind::Math(_) => {
                tree.finish_node(frame.node, at, token_index);
            }
            _ => close_incomplete(tree, frame, at, token_index),
        }
    }
    let frame = frames.pop().expect("target remains");
    counts.remove(&frame.kind);
    frame
}

fn token_after(tokens: &[Token], offset: usize) -> usize {
    tokens.partition_point(|token| token.span.start < offset)
}

fn has_future_close_brace(tokens: &[Token], from: usize) -> bool {
    let mut depth = 0usize;
    for token in &tokens[from..] {
        match token.kind {
            TokenKind::OpenBrace => depth += 1,
            TokenKind::CloseBrace if depth == 0 => return true,
            TokenKind::CloseBrace => depth -= 1,
            _ => {}
        }
    }
    false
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
    counts: &mut OpenCounts,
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
    let id = tree.add_node(parent, node_kind, Span { start, end }, i..i + count);
    for j in i..i + count {
        tree.leaf(id, j);
    }
    frames.push(Frame {
        node: id,
        kind: FrameKind::Math(kind),
        opener: Span { start, end },
        protected: false,
    });
    counts.add(&FrameKind::Math(kind));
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
        for j in i..i + count {
            tree.leaf(parent, j);
        }
        return;
    }
    if let Some(target) = matching {
        let frame = close_through(tree, frames, counts, target, at, i);
        for j in i..i + count {
            tree.leaf(frame.node, j);
        }
        tree.finish_node(frame.node, closing_end, i + count);
    } else if matches!(
        frames.last().map(|frame| &frame.kind),
        Some(FrameKind::Math(_))
    ) {
        let frame = frames.pop().expect("math frame");
        counts.remove(&frame.kind);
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
        for j in i..i + count {
            tree.leaf(frame.node, j);
        }
        tree.finish_node(frame.node, closing_end, i + count);
    } else if explicit_close {
        let parent = frames.last().expect("root frame").node;
        for j in i..i + count {
            tree.leaf(parent, j);
        }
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
        math_open(tree, frames, counts, kind, i, count);
    }
}

fn build_nodes(
    tree: &mut SyntaxTree,
    source: &str,
    regions: &[VerbatimRegion],
    protection: &Protection,
    text_opens: &[usize],
    operands: &LetOperands,
) -> Vec<NodeId> {
    let body_opens = &protection.body_opens;
    let mut token_scopes = vec![0; tree.tokens.len()];
    let mut frames = vec![Frame {
        node: 0,
        kind: FrameKind::Root,
        opener: Span { start: 0, end: 0 },
        protected: false,
    }];
    let mut counts = OpenCounts::default();
    let mut region_cursor = 0;
    let opaque = &protection.opaque;
    let mut opaque_cursor = 0;
    let mut at_operand = operands.in_source_order();
    let mut i = 0;
    'tokens: while i < tree.tokens.len() {
        let token = tree.tokens[i];
        let parent = frames.last().expect("root frame").node;
        token_scopes[i] = parent;
        while opaque_cursor < opaque.len() && opaque[opaque_cursor].end <= token.span.start {
            opaque_cursor += 1;
        }
        let is_opaque =
            opaque_cursor < opaque.len() && opaque[opaque_cursor].start <= token.span.start;
        if at_operand(token.span.start) || is_opaque {
            tree.leaf(parent, i);
            i += 1;
            continue;
        }
        while region_cursor < regions.len()
            && regions[region_cursor].span().start < token.span.start
        {
            region_cursor += 1;
        }
        if region_cursor < regions.len() && regions[region_cursor].span().start == token.span.start
        {
            let region = &regions[region_cursor];
            let end_i = token_after(&tree.tokens, region.span().end);
            for scope in &mut token_scopes[i..end_i] {
                *scope = parent;
            }
            match region {
                VerbatimRegion::Inline { span, closed } => {
                    let id = tree.add_node(parent, NodeKind::Verbatim, *span, i..end_i);
                    for j in i..end_i {
                        tree.leaf(id, j);
                    }
                    if !closed {
                        tree.diagnostics.push(diagnostic(
                            token.span,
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
                    let id = tree.add_node(
                        parent,
                        NodeKind::Environment { name: name.clone() },
                        *span,
                        i..end_i,
                    );
                    let begin_i = token_after(&tree.tokens, *begin_end);
                    tree.raw_children(id, i, begin_i);
                    let body_i = token_after(&tree.tokens, *body_end);
                    if begin_i < body_i {
                        tree.add_node(
                            id,
                            NodeKind::Verbatim,
                            Span {
                                start: *begin_end,
                                end: *body_end,
                            },
                            begin_i..body_i,
                        );
                    }
                    if let Some(end_start) = end_start {
                        let end_marker_i = token_after(&tree.tokens, *end_start);
                        tree.raw_children(id, end_marker_i, end_i);
                    } else {
                        tree.diagnostics.push(diagnostic(
                            token.span,
                            Severity::Error,
                            "L0006",
                            format!("Environment {name:?} has no matching \\end"),
                        ));
                    }
                }
            }
            i = end_i;
            continue;
        }
        let protected = frames.last().expect("root frame").protected;
        let content = if matches!(token.kind, TokenKind::Command | TokenKind::Text) {
            token_text(source, token)
        } else {
            ""
        };
        if !protected
            && token.kind == TokenKind::Command
            && content == "\\begin"
            && let Some((name_span, end)) = literal_argument_span(source, token.span.end)
            && valid_environment_name(&source[name_span.start..name_span.end])
        {
            let name = source[name_span.start..name_span.end].to_owned();
            let end_i = token_after(&tree.tokens, end);
            let id = tree.add_node(
                parent,
                NodeKind::Environment { name: name.clone() },
                Span {
                    start: token.span.start,
                    end,
                },
                i..end_i,
            );
            tree.raw_children(id, i, end_i);
            for scope in &mut token_scopes[i..end_i] {
                *scope = parent;
            }
            let kind = FrameKind::Environment(name);
            counts.add(&kind);
            frames.push(Frame {
                node: id,
                kind,
                opener: token.span,
                protected: false,
            });
            i = end_i;
            continue;
        }
        if !protected
            && token.kind == TokenKind::Command
            && content == "\\end"
            && let Some((name_span, end)) = literal_argument_span(source, token.span.end)
            && valid_environment_name(&source[name_span.start..name_span.end])
        {
            let name = &source[name_span.start..name_span.end];
            let end_i = token_after(&tree.tokens, end);
            if let Some(target) = counts.environments.get(name).and_then(|_| frames.iter().rposition(|frame| matches!(&frame.kind, FrameKind::Environment(open_name) if open_name == name))) {
                    let crosses_argument = frames.len() > target + 1
                        && frames[target + 1..].iter().all(|frame| {
                            matches!(
                                frame.kind,
                                FrameKind::Group
                                    | FrameKind::TextGroup
                                    | FrameKind::MacroBody
                                    | FrameKind::OptionalArgument(_)
                            )
                        })
                        && matches!(
                            frames.last().map(|frame| &frame.kind),
                            Some(FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody)
                        )
                        && has_future_close_brace(&tree.tokens, i + 1);
                    if crosses_argument {
                        tree.raw_children(parent, i, end_i);
                        for scope in &mut token_scopes[i..end_i] {
                            *scope = parent;
                        }
                        i = end_i;
                        continue;
                    }
                    let frame = close_through(tree, &mut frames, &mut counts, target, token.span.start, i);
                    tree.raw_children(frame.node, i, end_i);
                    tree.finish_node(frame.node, end, end_i);
                    for scope in &mut token_scopes[i..end_i] { *scope = frame.node; }
                } else if let Some(Frame { kind: FrameKind::Environment(open_name), .. }) = frames.last() {
                    let expected = open_name.clone();
                    let frame = frames.pop().expect("environment frame");
                    counts.remove(&frame.kind);
                    tree.raw_children(frame.node, i, end_i);
                    tree.finish_node(frame.node, end, end_i);
                    tree.diagnostics.push(diagnostic(name_span, Severity::Error, "L0014", format!("Expected \\end{{{expected}}}, found \\end{{{name}}}")));
                    for scope in &mut token_scopes[i..end_i] { *scope = frame.node; }
                } else {
                    tree.raw_children(parent, i, end_i);
                    if !inside_group_scope(&frames) {
                        tree.diagnostics.push(diagnostic(token.span, Severity::Error, "L0004", format!("\\end{{{name}}} has no matching \\begin")));
                    }
                }
            i = end_i;
            if name == "document" && frames.len() == 1 {
                for (j, scope) in token_scopes.iter_mut().enumerate().skip(i) {
                    *scope = tree.root;
                    tree.leaf(tree.root, j);
                }
                break 'tokens;
            }
            continue;
        }
        if !protected && token.kind == TokenKind::MathShift {
            let count = math_token_count(&tree.tokens, i);
            let kind = if count == 2 {
                MathDelimiter::DoubleDollar
            } else {
                MathDelimiter::Dollar
            };
            math_close(tree, &mut frames, &mut counts, kind, i, count, false);
            i += count;
            continue;
        }
        if !protected
            && token.kind == TokenKind::Command
            && matches!(content, "\\(" | "\\[" | "\\)" | "\\]")
        {
            let (kind, closing) = match content {
                "\\(" => (MathDelimiter::Parenthesis, false),
                "\\[" => (MathDelimiter::Bracket, false),
                "\\)" => (MathDelimiter::Parenthesis, true),
                _ => (MathDelimiter::Bracket, true),
            };
            if closing {
                math_close(tree, &mut frames, &mut counts, kind, i, 1, true);
            } else {
                math_open(tree, &mut frames, &mut counts, kind, i, 1);
            }
            i += 1;
            continue;
        }
        match token.kind {
            TokenKind::OpenBrace => {
                let body = sorted_contains(body_opens, token.span.start);
                let kind = if body {
                    NodeKind::MacroBody
                } else {
                    NodeKind::Group
                };
                let id = tree.add_node(parent, kind, token.span, i..i + 1);
                tree.leaf(id, i);
                let kind = if body {
                    FrameKind::MacroBody
                } else if sorted_contains(text_opens, token.span.start) {
                    FrameKind::TextGroup
                } else {
                    FrameKind::Group
                };
                counts.add(&kind);
                frames.push(Frame {
                    node: id,
                    kind,
                    opener: token.span,
                    protected: protected || body,
                });
            }
            TokenKind::CloseBrace => {
                if let Some(target) = (counts.groups > 0)
                    .then(|| {
                        frames.iter().rposition(|frame| {
                            matches!(
                                frame.kind,
                                FrameKind::Group | FrameKind::TextGroup | FrameKind::MacroBody
                            )
                        })
                    })
                    .flatten()
                {
                    let frame = close_group_through(
                        tree,
                        &mut frames,
                        &mut counts,
                        target,
                        token.span.start,
                        i,
                    );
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
            TokenKind::Text
                if content == "["
                    && !protected
                    && !matches!(
                        frames.last().map(|frame| &frame.kind),
                        Some(FrameKind::OptionalArgument(_))
                    ) =>
            {
                let next_is_close = tree
                    .tokens
                    .get(skip_trivia(&tree.tokens, i + 1))
                    .is_some_and(|next| next.kind == TokenKind::CloseBrace);
                let mut previous_index = i;
                while previous_index > 0 {
                    previous_index -= 1;
                    if !matches!(
                        tree.tokens[previous_index].kind,
                        TokenKind::Whitespace | TokenKind::Comment
                    ) {
                        break;
                    }
                }
                let pending = (previous_index < i)
                    .then(|| tree.tokens[previous_index])
                    .filter(|token| {
                        token.kind == TokenKind::Command
                            && !is_operand(operands, token.span.start)
                            && !inside_span(opaque, token.span.start)
                    });
                let allowed = !next_is_close
                    && pending.is_some_and(|pending_token| {
                        !command_blocks_optional_argument(token_text(source, pending_token))
                            && !extended_command_name(source, pending_token)
                                .is_some_and(command_blocks_optional_argument)
                    });
                if !allowed {
                    tree.leaf(parent, i);
                } else {
                    let pending_token = pending.expect("allowed pending command");
                    let optional_expected =
                        command_reports_unclosed_optional(token_text(source, pending_token));
                    let id =
                        tree.add_node(parent, NodeKind::OptionalArgument, token.span, i..i + 1);
                    tree.leaf(id, i);
                    frames.push(Frame {
                        node: id,
                        kind: FrameKind::OptionalArgument(optional_expected),
                        opener: token.span,
                        protected,
                    });
                }
            }
            TokenKind::Text
                if content == "]"
                    && matches!(
                        frames.last().map(|frame| &frame.kind),
                        Some(FrameKind::OptionalArgument(_))
                    ) =>
            {
                let frame = frames.pop().expect("optional frame");
                tree.leaf(frame.node, i);
                tree.finish_node(frame.node, token.span.end, i + 1);
            }
            TokenKind::Command => {
                if !protected && frames.len() == 1 && content == "\\endinput" {
                    tree.leaf(parent, i);
                    for (j, scope) in token_scopes.iter_mut().enumerate().skip(i + 1) {
                        *scope = tree.root;
                        tree.leaf(tree.root, j);
                    }
                    break 'tokens;
                }
                tree.leaf(parent, i);
            }
            TokenKind::Whitespace | TokenKind::Comment => {
                tree.leaf(parent, i);
            }
            _ => {
                tree.leaf(parent, i);
            }
        }
        i += 1;
    }
    while frames.len() > 1 {
        let frame = frames.pop().expect("frame remains");
        close_incomplete(tree, frame, source.len(), tree.tokens.len());
    }
    token_scopes
}

fn body_spans(tokens: &[Token], opens: &[usize], mates: &DelimiterMates) -> Vec<Span> {
    let mut spans = Vec::with_capacity(opens.len());
    if !opens.is_empty() && !mates.braces.is_empty() {
        for &open in opens {
            let i = tokens.partition_point(|token| token.span.start < open);
            if tokens.get(i).is_some_and(|token| token.span.start == open)
                && let Some(end) = mates.group(i)
            {
                spans.push(Span {
                    start: tokens[i].span.end,
                    end: tokens[end].span.start,
                });
            }
        }
    }
    spans.sort_unstable_by_key(|span| span.start);
    let mut merged: Vec<Span> = Vec::new();
    for span in spans {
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

fn body_unit_spans(tokens: &[Token], opens: &[usize], mates: &DelimiterMates) -> Vec<Span> {
    let mut spans = Vec::with_capacity(opens.len());
    if !opens.is_empty() && !mates.braces.is_empty() {
        for &open in opens {
            let i = tokens.partition_point(|token| token.span.start < open);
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
    }
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    spans.dedup();
    spans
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
    symbols: &mut Vec<SymbolOccurrence>,
    kind: SymbolKind,
    source: &str,
    span: Span,
    scope: NodeId,
    level: u8,
    name_pool: &mut Vec<String>,
) -> usize {
    let span = trim_span(source, span);
    let spelling = &source[span.start..span.end];
    // Both \Alpha and \csname Alpha\endcsname belong to the same namespace.
    let mut name = name_pool.pop().unwrap_or_default();
    name.clear();
    if matches!(
        kind,
        SymbolKind::MacroDefinition | SymbolKind::MacroReference
    ) && !spelling.starts_with('\\')
    {
        name.reserve(1 + spelling.len());
        name.push('\\');
    }
    name.push_str(spelling);
    let id = symbols.len();
    symbols.push(SymbolOccurrence {
        kind,
        name,
        span,
        scope,
        target: None,
        level,
    });
    id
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
    fn arguments(
        command: &str,
        tokens: &[Token],
        source: &str,
        mates: &DelimiterMates,
        index: usize,
    ) -> Option<(Self, usize)> {
        let (form, star, notes) = match command {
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
        };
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

fn is_scope_ancestor(tree: &SyntaxTree, ancestor: NodeId, mut descendant: NodeId) -> bool {
    loop {
        if ancestor == descendant {
            return true;
        }
        let Some(parent) = tree.nodes[descendant].parent else {
            return false;
        };
        descendant = parent;
    }
}

enum CommandIndices<'a> {
    Slice(std::slice::Iter<'a, usize>),
    Range(Range<usize>),
}

impl Iterator for CommandIndices<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        match self {
            Self::Slice(indices) => indices.next().copied(),
            Self::Range(indices) => indices.next(),
        }
    }
}

struct SymbolContext<'a> {
    source: &'a str,
    scopes: &'a [NodeId],
    regions: &'a [VerbatimRegion],
    body_opens: &'a [usize],
    opaque: &'a [Span],
    mates: &'a DelimiterMates,
    operands: &'a LetOperands,
    command_indices: Option<&'a [usize]>,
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

struct PendingExclusiveTest {
    domain: ExclusiveDomain,
    subject: String,
    key: String,
    brace_depth: usize,
    depth: usize,
    body_start: usize,
}

#[derive(Clone)]
struct ExclusiveTest {
    domain: ExclusiveDomain,
    subject: String,
    key: String,
    chain: usize,
    start: usize,
    end: usize,
    brace_depth: usize,
    depth: usize,
}

struct ConditionalAnalysis {
    paths: Vec<Vec<ConditionalBranch>>,
    tests: HashMap<usize, ExclusiveTest>,
    terminated_at: Option<usize>,
}

impl ConditionalAnalysis {
    fn empty(count: usize) -> Self {
        Self {
            paths: vec![Vec::new(); count],
            tests: HashMap::new(),
            terminated_at: None,
        }
    }
}

struct ConditionalFrame {
    opener: usize,
    kind: ConditionalKind,
    branch: u32,
    else_seen: bool,
    endinput_branches: u32,
    else_token: Option<usize>,
    test: Option<PendingExclusiveTest>,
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
    tests: &HashMap<usize, ExclusiveTest>,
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

struct LiteralDefinition {
    name: String,
    value: Option<String>,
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

fn literal_definition(
    tokens: &[Token],
    source: &str,
    mates: &DelimiterMates,
    command_index: usize,
) -> Option<LiteralDefinition> {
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
        (source[span.start..span.end].to_owned(), close + 1)
    } else {
        let token = *tokens.get(next)?;
        if token.kind != TokenKind::Command {
            return None;
        }
        let span = extended_command_span(source, token);
        let after = tokens.partition_point(|candidate| candidate.span.start < span.end);
        (source[span.start..span.end].to_owned(), after)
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
        let value = is_simple_literal_body(raw).then(|| raw.to_owned());
        (value, close + 1)
    } else {
        (None, after_target)
    };
    Some(LiteralDefinition { name, value, end })
}

type LiteralScopes = Vec<HashMap<String, Option<String>>>;

fn literal_value(scopes: &LiteralScopes, name: &str) -> Option<String> {
    for scope in scopes.iter().rev() {
        if let Some(value) = scope.get(name) {
            return value.clone();
        }
    }
    None
}

fn set_literal_value(scopes: &mut LiteralScopes, name: &str, value: Option<String>, global: bool) {
    if scopes.is_empty() {
        scopes.push(HashMap::new());
    }
    let index = if global { 0 } else { scopes.len() - 1 };
    scopes[index].insert(name.to_owned(), value);
}

fn let_target_name(tokens: &[Token], source: &str, command_index: usize) -> Option<String> {
    let next = skip_trivia(tokens, command_index + 1);
    let token = tokens
        .get(next)
        .filter(|token| token.kind == TokenKind::Command)?;
    let span = extended_command_span(source, *token);
    Some(source[span.start..span.end].to_owned())
}

fn ifnum_exclusive_test(
    tokens: &[Token],
    source: &str,
    command_index: usize,
    brace_depth: usize,
    depth: usize,
) -> Option<PendingExclusiveTest> {
    let subject_index = skip_trivia(tokens, command_index + 1);
    let subject_token = *tokens.get(subject_index)?;
    if subject_token.kind != TokenKind::Command {
        return None;
    }
    let subject_span = extended_command_span(source, subject_token);
    let subject = source[subject_span.start..subject_span.end].to_owned();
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
        format!("-{digits}")
    } else {
        digits.to_owned()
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

fn ifx_exclusive_test(
    tokens: &[Token],
    source: &str,
    command_index: usize,
    scopes: &LiteralScopes,
    brace_depth: usize,
    depth: usize,
) -> Option<PendingExclusiveTest> {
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
        subject: source[first_span.start..first_span.end].to_owned(),
        key,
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
                && let_target_name(tokens, source, i).as_deref() == Some(subject)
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
            &current.subject,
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
    tokens: &[Token],
    source: &str,
    opaque: &[Span],
    bodies: &[Span],
    regions: &[VerbatimRegion],
    operands: &LetOperands,
    mates: &DelimiterMates,
) -> (HashSet<String>, HashSet<String>) {
    let mut declared = HashSet::new();
    let mut aliases = HashSet::new();
    let mut kv_prefix: Option<String> = None;
    for (i, token) in tokens.iter().copied().enumerate() {
        if token.kind != TokenKind::Command {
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
}

impl ConditionalContext<'_> {
    fn scan(
        &self,
        declared: &HashSet<String>,
        strict_commands: &[(usize, &str, usize, Option<String>)],
        allow_unknown: bool,
    ) -> Option<ConditionalAnalysis> {
        let ConditionalContext {
            tokens,
            source,
            opaque,
            bodies,
            regions,
            operands,
            mates,
            ..
        } = *self;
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
        for (i, token) in tokens.iter().copied().enumerate() {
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
            let trivia = matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment);
            let offset = token.span.start;
            let skipped_region = inside_span(bodies, offset)
                || in_verbatim_region(regions, offset)
                || is_operand(operands, offset);
            let protected = skipped_region || inside_span(opaque, offset);
            let non_body_protected = in_verbatim_region(regions, offset)
                || is_operand(operands, offset)
                || inside_span(opaque, offset);
            if strict_cursor < strict_commands.len() && strict_commands[strict_cursor].2 == i {
                if !trivia && !non_body_protected && pending_operands == 0 && !in_csname_operand {
                    paths[strict_cursor].extend(ended_branches.iter().copied());
                    paths[strict_cursor].extend(stack.iter().map(|frame| ConditionalBranch {
                        opener: frame.opener,
                        branch: frame.branch,
                    }));
                    paths[strict_cursor].extend(releases.iter().flatten().copied());
                    paths[strict_cursor].sort_unstable_by_key(|branch| branch.opener);
                }
                strict_cursor += 1;
            }
            if let Some(end) = skip_until {
                if i < end {
                    continue;
                }
                skip_until = None;
            }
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
            let expanded = expand_next;
            expand_next = false;
            let csname_in_opaque = protected
                && !skipped_region
                && token.kind == TokenKind::Command
                && token_text(source, token) == "\\csname";
            if (protected && !expanded && !csname_in_opaque) || token.kind != TokenKind::Command {
                continue;
            }
            let raw_command = token_text(source, token);
            let command = if raw_command == "\\csname" {
                literal_csname_control(source, token.span.end).unwrap_or(raw_command)
            } else {
                raw_command
            };
            let extended = extended_command_name(source, token);
            let previous_is_global = significant(&tokens[..i]).next().is_some_and(|previous| {
                previous.kind == TokenKind::Command
                    && !is_operand(operands, previous.span.start)
                    && token_text(source, *previous) == "\\global"
            });
            if let Some(definition) = literal_definition(tokens, source, mates, i) {
                let global = previous_is_global || matches!(command, "\\gdef" | "\\xdef");
                let value = if stack.is_empty() {
                    definition.value
                } else {
                    None
                };
                set_literal_value(&mut literal_scopes, &definition.name, value, global);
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
                    && !inside_span(opaque, offset)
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
                    set_literal_value(&mut literal_scopes, &name, None, previous_is_global);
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
                            &pending.subject,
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

    fn branches(
        &self,
        strict_commands: &[(usize, &str, usize, Option<String>)],
    ) -> ConditionalAnalysis {
        if strict_commands.is_empty() {
            return ConditionalAnalysis::empty(0);
        }
        let (declared, aliases) = collect_declared_conditionals(
            self.tokens,
            self.source,
            self.opaque,
            self.bodies,
            self.regions,
            self.operands,
            self.mates,
        );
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
        strict_commands: &[(usize, &str, usize, Option<String>)],
        analysis: &mut ConditionalAnalysis,
    ) {
        if self.body_units.is_empty() || strict_commands.is_empty() {
            return;
        }
        let mut by_unit: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        for (strict_index, &(_, _, token_index, _)) in strict_commands.iter().enumerate() {
            let Some(token) = self.tokens.get(token_index) else {
                continue;
            };
            let offset = token.span.start;
            if !inside_span(self.bodies, offset) {
                continue;
            }
            let mut best: Option<(usize, usize)> = None;
            for (unit_index, span) in self.body_units.iter().enumerate() {
                if span.start <= offset && offset < span.end {
                    let length = span.end - span.start;
                    if best.is_none_or(|(best_length, _)| length < best_length) {
                        best = Some((length, unit_index));
                    }
                }
            }
            if let Some((_, unit_index)) = best {
                by_unit
                    .entry(unit_index)
                    .or_default()
                    .push((strict_index, token_index));
            }
        }
        for (unit_index, mut targets) in by_unit {
            targets.sort_unstable_by_key(|&(_, token_index)| token_index);
            let span = self.body_units[unit_index];
            let children: Vec<Span> = self
                .body_units
                .iter()
                .copied()
                .filter(|child| child.start > span.start && child.end <= span.end)
                .collect();
            let Some(paths) = self.scan_body_span(span, &children, declared, &targets) else {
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

fn symbols_and_semantics(
    tree: &mut SyntaxTree,
    context: &SymbolContext<'_>,
    name_pool: &mut Vec<String>,
) {
    let SymbolContext {
        source,
        scopes,
        regions,
        body_opens,
        opaque,
        mates,
        operands,
        command_indices,
    } = *context;
    let bodies = body_spans(&tree.tokens, body_opens, mates);
    let body_units = body_unit_spans(&tree.tokens, body_opens, mates);
    let mut definition_tokens = Vec::new();
    let mut strict_new_macros = Vec::new();
    let mut fallback_definitions = HashSet::new();
    let mut tentative_label_refs = HashSet::new();
    let first_indices = match command_indices {
        Some(indices) => CommandIndices::Slice(indices.iter()),
        None => CommandIndices::Range(0..tree.tokens.len()),
    };
    let mut at_operand = operands.in_source_order();
    let mut in_verbatim = verbatim_body_cursor(regions);
    for i in first_indices {
        let token = tree.tokens[i];
        if token.kind != TokenKind::Command
            || sorted_contains(&definition_tokens, token.span.start)
            || at_operand(token.span.start)
            || in_verbatim(token.span.start)
        {
            continue;
        }
        let command = token_text(source, token);
        let in_body = !bodies.is_empty() && inside_span(&bodies, token.span.start);
        let declaration = LatexDeclaration::parse(command);
        if (matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef" | "\\font" | "\\let")
            || declaration.is_some_and(LatexDeclaration::is_command)
            || is_register_definition(command))
            // In \the\font and \fontname\font, \font denotes the current
            // font rather than a definition. Other constructed or indirect
            // operands remain beyond this ordinary-category source scan.
            && !(command == "\\font"
                && tree.tokens[..i]
                    .iter()
                    .rfind(|token| {
                        !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment)
                    })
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
            let scope = if !in_body
                && (matches!(command, "\\gdef" | "\\xdef")
                    || previous_is_global
                    || is_register_definition(command))
            {
                tree.root
            } else {
                scopes[i]
            };
            // Keep the exact source order of symbol insertions while avoiding
            // per-command hashing of definition span offsets.
            let id = add_symbol(
                &mut tree.symbols,
                SymbolKind::MacroDefinition,
                source,
                span,
                scope,
                0,
                name_pool,
            );
            if matches!(
                command,
                "\\newcommand"
                    | "\\NewDocumentCommand"
                    | "\\NewExpandableDocumentCommand"
                    | "\\DeclareMathOperator"
            ) {
                let suffix = definition_suffix(&tree.tokens, source, i, span)
                    .map(|span| source[span.start..span.end].to_owned());
                strict_new_macros.push((id, command, i, suffix));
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
                let id = add_symbol(
                    &mut tree.symbols,
                    SymbolKind::EnvironmentDefinition,
                    source,
                    span,
                    scopes[i],
                    0,
                    name_pool,
                );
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
                add_symbol(
                    &mut tree.symbols,
                    SymbolKind::LabelDefinition,
                    source,
                    span,
                    scopes[i],
                    0,
                    name_pool,
                );
            }
            if let Some(level) = section_level(command)
                && let Some(span) = section_title(&tree.tokens, source, mates, i)
            {
                add_symbol(
                    &mut tree.symbols,
                    SymbolKind::Section,
                    source,
                    span,
                    scopes[i],
                    level,
                    name_pool,
                );
            }
        }
        if matches!(command, "\\begin" | "\\end")
            && let Some((span, _)) = literal_argument_span(source, token.span.end)
            && valid_environment_name(&source[span.start..span.end])
        {
            add_symbol(
                &mut tree.symbols,
                SymbolKind::EnvironmentReference,
                source,
                span,
                scopes[i],
                0,
                name_pool,
            );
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
                    .filter(|t| t.kind == TokenKind::OpenBrace)
                else {
                    break;
                };
                tree.reference_arguments
                    .insert(open.span.start, form == Reference::List);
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
                    let id = add_symbol(
                        &mut tree.symbols,
                        SymbolKind::LabelReference,
                        source,
                        span,
                        scopes[i],
                        0,
                        name_pool,
                    );
                    if in_body {
                        tentative_label_refs.insert(id);
                    }
                }
            }
        }
    }
    let mut first_labels = HashMap::new();
    let mut duplicate_labels = Vec::new();
    let mut environment_definitions = HashMap::<String, Vec<usize>>::new();
    let mut macro_definitions = HashMap::<String, Vec<usize>>::new();
    for (i, symbol) in tree.symbols.iter().enumerate() {
        match symbol.kind {
            SymbolKind::MacroDefinition if !symbol.name.is_empty() => {
                macro_definitions
                    .entry(symbol.name.clone())
                    .or_default()
                    .push(i);
            }
            SymbolKind::LabelDefinition
                if !symbol.name.is_empty() && !symbol.name.contains('\\') =>
            {
                let name = &source[symbol.span.start..symbol.span.end];
                if let Entry::Vacant(entry) = first_labels.entry(name) {
                    entry.insert(i);
                } else {
                    duplicate_labels.push(i);
                }
            }
            SymbolKind::EnvironmentDefinition if !symbol.name.is_empty() => {
                environment_definitions
                    .entry(symbol.name.clone())
                    .or_default()
                    .push(i);
            }
            _ => {}
        }
    }
    let second_indices = match command_indices {
        Some(indices) => CommandIndices::Slice(indices.iter()),
        None => CommandIndices::Range(0..tree.tokens.len()),
    };
    let mut in_verbatim = verbatim_body_cursor(regions);
    for i in second_indices {
        let token = tree.tokens[i];
        if token.kind != TokenKind::Command
            || sorted_contains(&definition_tokens, token.span.start)
            || in_verbatim(token.span.start)
        {
            continue;
        }
        let command = token_text(source, token);
        if command == "\\csname"
            && !is_operand(operands, token.span.start)
            && !read_unexpanded(source, significant(&tree.tokens[..i]), operands)
            && let Some(target) = constructed_name(source, token.span)
            && !sorted_contains(&definition_tokens, target.name.start)
        {
            add_symbol(
                &mut tree.symbols,
                SymbolKind::MacroReference,
                source,
                target.name,
                scopes[i],
                0,
                name_pool,
            );
        }
        if matches!(
            command,
            "\\verb" | "\\lstinline" | "\\mintinline" | "\\(" | "\\)" | "\\[" | "\\]"
        ) && !is_operand(operands, token.span.start)
        {
            continue;
        }
        let span = {
            let extended = extended_command_span(source, token);
            if extended != token.span
                && macro_definitions.contains_key(&source[extended.start..extended.end])
            {
                extended
            } else {
                token.span
            }
        };
        add_symbol(
            &mut tree.symbols,
            SymbolKind::MacroReference,
            source,
            span,
            scopes[i],
            0,
            name_pool,
        );
    }
    for i in 0..tree.symbols.len() {
        let symbol = &tree.symbols[i];
        match symbol.kind {
            SymbolKind::LabelReference
                if !symbol.name.is_empty() && !symbol.name.contains('\\') =>
            {
                let target = first_labels.get(symbol.name.as_str()).copied();
                if target.is_none() && !tentative_label_refs.contains(&i) {
                    tree.diagnostics.push(diagnostic(
                        symbol.span,
                        Severity::Warning,
                        LintPolicy::UNDEFINED_LABEL,
                        format!("Reference to undefined label {:?}", symbol.name),
                    ));
                }
                tree.symbols[i].target = target;
            }
            SymbolKind::EnvironmentReference | SymbolKind::MacroReference => {
                let definitions = if symbol.kind == SymbolKind::EnvironmentReference {
                    &environment_definitions
                } else {
                    &macro_definitions
                };
                let mut best = None;
                if let Some(candidates) = definitions.get(&symbol.name) {
                    // In \let\x=\x the value still denotes the previous \x.
                    let at = match operands.get(symbol.span.start) {
                        Some(LetOperand::Value { target }) => *target,
                        _ => symbol.span.start,
                    };
                    let before = candidates.partition_point(|&candidate_id| {
                        tree.symbols[candidate_id].span.start < at
                    });
                    for &candidate_id in candidates[..before].iter().rev() {
                        if is_scope_ancestor(tree, tree.symbols[candidate_id].scope, symbol.scope) {
                            best = Some(candidate_id);
                            if !fallback_definitions.contains(&candidate_id) {
                                break;
                            }
                        }
                    }
                }
                tree.symbols[i].target = best;
            }
            _ => {}
        }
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
    let conditional_analysis = ConditionalContext {
        tokens: &tree.tokens,
        source,
        opaque,
        bodies: &bodies,
        body_units: &body_units,
        regions,
        operands,
        mates,
    }
    .branches(&strict_new_macros);
    let mut seen_macros: HashMap<(NodeId, String, Option<String>), Vec<usize>> = HashMap::new();
    for (strict_index, &(id, command, _, ref suffix)) in strict_new_macros.iter().enumerate() {
        let symbol = &tree.symbols[id];
        if conditional_analysis
            .terminated_at
            .is_some_and(|end| symbol.span.start >= end)
        {
            continue;
        }
        let key = (symbol.scope, symbol.name.clone(), suffix.clone());
        let previous = seen_macros.entry(key).or_default();
        let duplicate = previous.iter().any(|&earlier| {
            !branches_exclusive(
                &conditional_analysis.paths[strict_index],
                &conditional_analysis.paths[earlier],
                &conditional_analysis.tests,
            )
        });
        previous.push(strict_index);
        if duplicate {
            let name = match suffix {
                Some(suffix) => format!("{}{}", symbol.name, suffix),
                None => symbol.name.clone(),
            };
            tree.diagnostics.push(diagnostic(
                symbol.span,
                Severity::Warning,
                LintPolicy::DUPLICATE_COMMAND,
                format!("Duplicate {command} definition for {name} in this scope"),
            ));
        }
    }
}

impl SyntaxTree {
    #[cold]
    #[inline(never)]
    fn reparse_slow(
        &mut self,
        source: &str,
    ) -> (
        Vec<VerbatimRegion>,
        LetOperands,
        DelimiterMates,
        Protection,
        Option<Vec<usize>>,
    ) {
        let (_, mut operands, candidates, _, commands) =
            tokenize_into(source, &mut self.tokens, TokenizeMode::Raw);
        let mut mates = DelimiterMates::new(&self.tokens, source);
        let mut protection =
            analyze_protection(&self.tokens, source, &mates, &operands, Some(&commands));
        let scan = VerbatimScan {
            protected: protection.protected_spans(&self.tokens, &mates),
            environments: protection.verbatim_environments.clone(),
        };
        let mut regions = detect_verbatim_regions(&candidates, source, &scan, &operands);
        let mut command_indices = Some(commands);
        if !regions.is_empty() {
            command_indices = None;
            let harmless = verbatim_bodies_are_harmless(&self.tokens, source, &regions);
            if collapse_verbatim_regions(&mut self.tokens, &regions) {
                mates = DelimiterMates::new(&self.tokens, source);
                if !harmless {
                    protection = analyze_protection(&self.tokens, source, &mates, &operands, None);
                }
            } else {
                let (fallback_regions, fallback_operands, _, _, fallback_commands) =
                    tokenize_into(source, &mut self.tokens, TokenizeMode::Scan(&scan));
                regions = fallback_regions;
                operands = fallback_operands;
                mates = DelimiterMates::new(&self.tokens, source);
                protection = analyze_protection(
                    &self.tokens,
                    source,
                    &mates,
                    &operands,
                    Some(&fallback_commands),
                );
                command_indices = Some(fallback_commands);
            }
        }
        (regions, operands, mates, protection, command_indices)
    }

    /// Replace this tree's contents with a fresh parse of `source`, reusing
    /// top-level token, node, symbol and root-child allocation capacity.
    pub fn reparse(&mut self, source: &str) {
        self.rebuild(source, false);
    }

    fn rebuild(&mut self, source: &str, retain: bool) -> Option<Structure> {
        let fast = {
            let (regions, operands, _, has_custom_verbatim, commands) =
                tokenize_into(source, &mut self.tokens, TokenizeMode::Fast);
            if has_custom_verbatim {
                None
            } else {
                let mates = DelimiterMates::new(&self.tokens, source);
                let protection =
                    analyze_protection(&self.tokens, source, &mates, &operands, Some(&commands));
                verbatim_regions_are_live(&regions, &self.tokens, &mates, &protection).then_some((
                    regions,
                    operands,
                    mates,
                    protection,
                    Some(commands),
                ))
            }
        };
        let retain = retain && fast.is_some();
        let (regions, operands, mates, protection, command_indices) = match fast {
            Some(fast) => fast,
            None => self.reparse_slow(source),
        };
        let text_opens =
            text_body_opens(&self.tokens, source, &operands, command_indices.as_deref());
        let estimated_nodes = self
            .tokens
            .len()
            .saturating_add(mates.open_braces)
            .saturating_add(mates.commands)
            .saturating_add(regions.len().saturating_mul(2))
            .saturating_add(16);
        let mut root_children = self
            .nodes
            .first_mut()
            .map(|root| std::mem::take(&mut root.children))
            .unwrap_or_default();
        root_children.clear();
        self.nodes.clear();
        if self.nodes.capacity() < estimated_nodes {
            self.nodes.reserve(estimated_nodes);
        }
        self.nodes.push(Node {
            kind: NodeKind::Document,
            span: Span {
                start: 0,
                end: source.len(),
            },
            parent: None,
            children: root_children,
            token_range: 0..self.tokens.len(),
        });
        self.root = 0;
        self.diagnostics.clear();
        let scopes = build_nodes(self, source, &regions, &protection, &text_opens, &operands);
        let retain = retain && self.diagnostics.is_empty();
        self.analyze(SymbolContext {
            source,
            scopes: &scopes,
            regions: &regions,
            body_opens: &protection.body_opens,
            opaque: &protection.opaque,
            mates: &mates,
            operands: &operands,
            command_indices: command_indices.as_deref(),
        });
        if !retain {
            return None;
        }
        Structure {
            scopes,
            regions,
            commands: command_indices?,
            protection,
            text_opens,
            reads_raw_operands: false,
        }
        .bounded(self, source)
    }

    fn analyze(&mut self, context: SymbolContext<'_>) {
        let SymbolContext {
            source,
            mates,
            operands,
            command_indices,
            ..
        } = context;
        let mut name_pool = Vec::with_capacity(self.symbols.len());
        for symbol in self.symbols.drain(..) {
            name_pool.push(symbol.name);
        }
        let symbol_wanted = mates.commands.saturating_add(16);
        if self.symbols.capacity() < symbol_wanted {
            self.symbols.reserve(symbol_wanted);
        }
        self.reference_arguments.clear();
        packages::check(self, source);
        symbols_and_semantics(self, &context, &mut name_pool);
        let mut record_category_change = |token: Token| {
            if matches!(
                token_text(source, token),
                "\\catcode"
                    | "\\ExplSyntaxOn"
                    | "\\ExplSyntaxOff"
                    | "\\makeatletter"
                    | "\\makeatother"
            ) && !is_operand(operands, token.span.start)
            {
                self.diagnostics.push(diagnostic(
                    token.span,
                    Severity::Warning,
                    LintPolicy::CATEGORY_CHANGE,
                    "Source structure after category-code changes is approximate",
                ));
            }
        };
        if let Some(indices) = command_indices {
            for &i in indices {
                if let Some(&token) = self.tokens.get(i) {
                    record_category_change(token);
                }
            }
        } else {
            for token in &self.tokens {
                if token.kind == TokenKind::Command {
                    record_category_change(*token);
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
        reference_arguments: HashMap::new(),
    }
}
