use std::collections::HashSet;
use std::ops::Range;

use super::{Children, Class, LatexDeclaration, NodeKind, SyntaxTree, skip_trivia, token_text};
use crate::{Span, Token, TokenKind};

/// Literal bibliography and citation syntax in one unchanged source snapshot.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CitationSyntax {
    pub bibliographies: Vec<BibliographyResource>,
    pub bibitems: Vec<BibItem>,
    pub citations: Vec<CitationCall>,
    /// The source contains a bibliography declaration or definition whose
    /// effect needs execution or unsupported resource resolution.
    pub uncertain: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BibliographyKind {
    BibTeX,
    BibLaTeX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BibliographyResource {
    pub kind: BibliographyKind,
    /// The literal filename. BibLaTeX specifies the full name.
    pub span: Span,
    /// The interior of the optional argument, when present.
    pub options: Option<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BibItem {
    pub key: Span,
    /// The source label inside square brackets.
    pub label: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CitationCall {
    pub command: Span,
    /// The interior of the key list, excluding both braces.
    pub argument: Span,
    pub closed: bool,
    pub slots: Vec<CitationSlot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CitationSlot {
    /// The source between consecutive commas or argument edges.
    pub span: Span,
    pub kind: CitationSlotKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitationSlotKind {
    /// The exact key bytes, excluding surrounding trivia.
    Key(Span),
    Empty,
    /// The literal wildcard in \nocite.
    All,
    /// No contiguous literal key can be inferred.
    Dynamic,
}

impl SyntaxTree {
    /// Reuse this tree's recoverable lexical structure to index citations on
    /// demand. Supply the same source snapshot used to build the tree. Calls,
    /// definitions and resources are returned in source order.
    pub fn citation_syntax(&self, source: &str) -> CitationSyntax {
        if self
            .symbols
            .iter()
            .any(|symbol| self.names.class(symbol.name_id).has(Class::CITES))
        {
            Scan { tree: self, source }.collect()
        } else {
            CitationSyntax::default()
        }
    }
}

/// Whether a command can contribute to [`CitationSyntax`].
pub(super) fn is_indexed(command: &str) -> bool {
    Command::new(command).is_some() || unsupported_resources(command)
}

struct Scan<'a> {
    tree: &'a SyntaxTree,
    source: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    File,
    Environment,
    Bibliography,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    Opaque,
    Text,
}

struct Scope<'a> {
    children: Children<'a>,
    context: Context,
    end: usize,
    pending: Pending,
}

#[derive(Clone, Copy)]
enum Command {
    Cite { star: bool, notes: usize },
    NoCite,
    Bibliography(BibliographyKind),
    BibItem,
}

impl Command {
    fn new(command: &str) -> Option<Self> {
        let role = match command {
            "\\cite" | "\\citet" | "\\citep" | "\\citealt" | "\\citealp" | "\\citeauthor"
            | "\\Citet" | "\\Citep" | "\\Citealt" | "\\Citealp" | "\\Citeauthor"
            | "\\parencite" | "\\Parencite" | "\\autocite" | "\\Autocite" => Self::Cite {
                star: true,
                notes: 2,
            },
            "\\citefullauthor" | "\\citeyear" | "\\citeyearpar" | "\\citetalias"
            | "\\citepalias" | "\\Cite" | "\\textcite" | "\\Textcite" | "\\footcite"
            | "\\footcitetext" | "\\smartcite" | "\\Smartcite" => Self::Cite {
                star: false,
                notes: 2,
            },
            "\\citenum" => Self::Cite {
                star: false,
                notes: 0,
            },
            "\\nocite" => Self::NoCite,
            "\\bibliography" => Self::Bibliography(BibliographyKind::BibTeX),
            "\\addbibresource" => Self::Bibliography(BibliographyKind::BibLaTeX),
            "\\bibitem" => Self::BibItem,
            _ => return None,
        };
        Some(role)
    }

    fn defines(self) -> bool {
        matches!(self, Self::Bibliography(_) | Self::BibItem)
    }
}

impl<'a> Scan<'a> {
    fn scope(&self, id: usize, context: Context) -> Scope<'a> {
        let node = &self.tree.nodes[id];
        let mut children = self.tree.children(id);
        if self.tree.environment(node) == Some("document") {
            let _ = children.find(|&child| self.tree.nodes[child].kind() == NodeKind::Group);
        }
        Scope {
            children,
            context,
            end: node.token_range().end,
            pending: Pending::None,
        }
    }

    fn collect(&self) -> CitationSyntax {
        let mut result = CitationSyntax::default();
        let mut stack = vec![self.scope(self.tree.root, Context::File)];
        let mut consumed = 0;
        let mut input_end = None;
        let mut conditionals = 0usize;
        let mut custom_conditionals = HashSet::new();
        let mut redefined = HashSet::new();
        while let Some(scope) = stack.last_mut() {
            let Some(id) = scope.children.next() else {
                stack.pop();
                continue;
            };
            let node = &self.tree.nodes[id];
            let index = node.token_range().start;
            let limit = input_end.unwrap_or(self.tree.tokens.len());
            if index >= limit {
                break;
            }
            if index < consumed {
                continue;
            }
            match node.kind() {
                NodeKind::Environment => {
                    scope.pending = Pending::None;
                    let context = match self.tree.environment(node).unwrap_or_default() {
                        "thebibliography" => Context::Bibliography,
                        "filecontents" | "filecontents*" | "VerbatimOut" | "SaveVerbatim" => {
                            continue;
                        }
                        _ => Context::Environment,
                    };
                    stack.push(self.scope(id, context));
                }
                NodeKind::Group if scope.pending != Pending::Opaque => {
                    scope.pending = Pending::None;
                    stack.push(self.scope(id, Context::Text));
                }
                NodeKind::Command => {
                    let token = self.tree.tokens[index];
                    let command = token_text(self.source, token);
                    // A standalone group after \makeatother is ordinary text,
                    // even when it contains a complete table environment.
                    scope.pending = if category_switch(command) && !redefined.contains(command) {
                        Pending::None
                    } else if text_argument(command) {
                        Pending::Text
                    } else {
                        Pending::Opaque
                    };
                    let end = scope.end.min(limit);
                    let tokens = &self.tree.tokens[..end];
                    let next = skip_trivia(tokens, index + 1);
                    if is_conditional(command) || custom_conditionals.contains(command) {
                        conditionals += 1;
                        if matches!(command, "\\if" | "\\ifcat" | "\\ifx" | "\\ifdefined") {
                            consumed = next + 1;
                            if command != "\\ifdefined" && consumed < end {
                                consumed = skip_trivia(tokens, consumed) + 1;
                            }
                        }
                        continue;
                    }
                    if let Some(target) = self.unexpanded_target(command, next, end) {
                        consumed = target + 1;
                        if let Some(name) = self.command_text(target) {
                            if command == "\\newif" {
                                custom_conditionals.insert(name);
                            } else if is_definition(command) {
                                let role = Command::new(name);
                                if role.is_some() || category_switch(name) {
                                    redefined.insert(name);
                                }
                                result.uncertain |= role.is_some_and(Command::defines);
                            }
                        }
                        if matches!(command, "\\def" | "\\edef" | "\\gdef" | "\\xdef") {
                            consumed = tokens[consumed.min(end)..]
                                .iter()
                                .position(|token| token.kind == TokenKind::OpenBrace)
                                .map_or(end, |offset| consumed + offset);
                        } else if command == "\\let" {
                            let value = skip_trivia(tokens, consumed);
                            consumed = if self.text(value) == Some("=") {
                                skip_trivia(tokens, value + 1) + 1
                            } else {
                                value + 1
                            };
                        }
                        continue;
                    }
                    if command == "\\fi" {
                        conditionals = conditionals.saturating_sub(1);
                    } else if command == "\\catcode" {
                        result.uncertain = true;
                        break;
                    } else if command == "\\endinput" && conditionals == 0 && input_end.is_none() {
                        let end = self.source[token.span.end..]
                            .find(['\r', '\n'])
                            .map_or(self.source.len(), |offset| token.span.end + offset);
                        input_end = Some(
                            self.tree
                                .tokens
                                .partition_point(|token| token.span.start < end),
                        );
                    } else if command == "\\end"
                        && conditionals == 0
                        && self.text(next) == Some("{")
                        && self.text(next + 1) == Some("document")
                        && self.text(next + 2) == Some("}")
                    {
                        break;
                    } else if unsupported_resources(command) {
                        result.uncertain = true;
                    } else if let Some(role) = Command::new(command) {
                        if conditionals > 0 || redefined.contains(command) {
                            result.uncertain |= role.defines();
                            continue;
                        }
                        if let Some(after) =
                            self.collect_command(&mut result, scope, role, token, next, end)
                        {
                            consumed = after;
                            scope.pending = Pending::None;
                        }
                    }
                }
                NodeKind::Token(TokenKind::Text)
                    if scope.pending != Pending::None && self.text(index) == Some("[") =>
                {
                    consumed = self
                        .argument(index, scope.end.min(limit), Delimiter::Bracket)
                        .after();
                }
                NodeKind::Token(TokenKind::Text)
                    if scope.pending != Pending::None && self.text(index) == Some("*") => {}
                NodeKind::Comment
                | NodeKind::Token(TokenKind::Whitespace)
                | NodeKind::OptionalArgument
                | NodeKind::MacroBody
                | NodeKind::Group => {}
                _ => scope.pending = Pending::None,
            }
        }
        result
    }

    fn collect_command(
        &self,
        result: &mut CitationSyntax,
        scope: &Scope<'_>,
        command: Command,
        token: Token,
        mut next: usize,
        end: usize,
    ) -> Option<usize> {
        let (star, notes, allowed) = match command {
            Command::Cite { star, notes } => (star, notes, true),
            Command::NoCite => (false, 0, true),
            Command::Bibliography(BibliographyKind::BibTeX) => {
                (false, 0, scope.context != Context::Text)
            }
            Command::Bibliography(BibliographyKind::BibLaTeX) => {
                (false, 1, scope.context == Context::File)
            }
            Command::BibItem => (false, 1, scope.context == Context::Bibliography),
        };
        if !allowed {
            result.uncertain |= command.defines();
            return None;
        }
        if star && self.text(next) == Some("*") {
            next = skip_trivia(&self.tree.tokens[..end], next + 1);
        }
        let mut optional = None;
        for _ in 0..notes {
            if next >= end || self.text(next) != Some("[") {
                break;
            }
            let argument = self.argument(next, end, Delimiter::Bracket);
            if !argument.closed {
                result.uncertain |= command.defines();
                return Some(argument.after());
            }
            optional = Some(argument.span);
            next = skip_trivia(&self.tree.tokens[..end], argument.after());
        }
        if next >= end || self.tree.tokens[next].kind != TokenKind::OpenBrace {
            result.uncertain |= command.defines();
            return None;
        }
        let bound = scope
            .children
            .clone()
            .map(|id| &self.tree.nodes[id])
            .find(|node| node.token_range().start >= next)
            .filter(|node| node.token_range().start == next && node.kind() == NodeKind::Group)
            .map_or(end, |node| end.min(node.token_range().end));
        let argument = self.argument(next, bound, Delimiter::Brace);
        match command {
            Command::Cite { .. } | Command::NoCite => {
                let mut slots = self.key_slots(&argument, true);
                if matches!(command, Command::NoCite) {
                    for slot in &mut slots {
                        if let CitationSlotKind::Key(key) = slot.kind
                            && self.slice(key) == "*"
                        {
                            slot.kind = CitationSlotKind::All;
                        }
                    }
                }
                result.citations.push(CitationCall {
                    command: token.span,
                    argument: argument.span,
                    closed: argument.closed,
                    slots,
                });
            }
            Command::Bibliography(BibliographyKind::BibTeX) if argument.closed => {
                for slot in self.key_slots(&argument, true) {
                    if let CitationSlotKind::Key(span) = slot.kind
                        && !self.slice(span).contains(['\0', '"'])
                        && !self.slice(span).contains("://")
                    {
                        result.bibliographies.push(BibliographyResource {
                            kind: BibliographyKind::BibTeX,
                            span,
                            options: None,
                        });
                    } else {
                        result.uncertain = true;
                    }
                }
            }
            Command::Bibliography(BibliographyKind::BibLaTeX)
                if argument.closed
                    && optional.is_none_or(|span| local_bibtex_options(self.slice(span))) =>
            {
                let name = self.slice(argument.span);
                if !name.is_empty()
                    && name.trim_matches(' ') == name
                    && !name.contains(['\\', '%', '"', '\0', '\t', '\r', '\n'])
                    && !name.contains("://")
                {
                    result.bibliographies.push(BibliographyResource {
                        kind: BibliographyKind::BibLaTeX,
                        span: argument.span,
                        options: optional,
                    });
                } else {
                    result.uncertain = true;
                }
            }
            Command::BibItem if argument.closed => {
                if let CitationSlotKind::Key(key) = self.key_slots(&argument, false)[0].kind {
                    result.bibitems.push(BibItem {
                        key,
                        label: optional,
                    });
                } else {
                    result.uncertain = true;
                }
            }
            Command::Bibliography(_) | Command::BibItem => result.uncertain = true,
        }
        Some(argument.after())
    }

    fn argument(&self, opening: usize, limit: usize, delimiter: Delimiter) -> Argument {
        let first = opening + 1;
        let mut last = first;
        let mut closed = false;
        let mut groups = 0;
        for &token in &self.tree.tokens[first..limit] {
            match token.kind {
                TokenKind::OpenBrace => groups += 1,
                TokenKind::CloseBrace if groups == 0 => {
                    closed = delimiter == Delimiter::Brace;
                    break;
                }
                TokenKind::CloseBrace => groups -= 1,
                TokenKind::Text
                    if delimiter == Delimiter::Bracket
                        && groups == 0
                        && token_text(self.source, token) == "]" =>
                {
                    closed = true;
                    break;
                }
                _ => {}
            }
            last += 1;
        }
        Argument {
            tokens: first..last,
            span: Span {
                start: self.tree.tokens[opening].span.end,
                end: self.tree.tokens[last - 1].span.end,
            },
            closed,
        }
    }

    fn key_slots(&self, argument: &Argument, list: bool) -> Vec<CitationSlot> {
        let mut groups = 0;
        let mut slots = Vec::new();
        let mut slot = Slot::new(argument.span.start);
        for &token in &self.tree.tokens[argument.tokens.clone()] {
            match token.kind {
                TokenKind::OpenBrace => {
                    groups += 1;
                    slot.content = SlotContent::Dynamic;
                }
                TokenKind::CloseBrace => groups -= 1,
                _ if groups > 0 => {}
                TokenKind::Text => {
                    let mut part = token.span.start;
                    for (offset, _) in token_text(self.source, token).match_indices(',') {
                        let comma = token.span.start + offset;
                        slot.literal(part, comma);
                        if list {
                            slots.push(slot.finish(comma));
                            slot = Slot::new(comma + 1);
                        } else {
                            slot.content = SlotContent::Dynamic;
                        }
                        part = comma + 1;
                    }
                    slot.literal(part, token.span.end);
                }
                TokenKind::Subscript | TokenKind::Alignment | TokenKind::MathShift => {
                    slot.literal(token.span.start, token.span.end);
                }
                TokenKind::Superscript
                    if self.source.as_bytes().get(token.span.end) != Some(&b'^') =>
                {
                    slot.literal(token.span.start, token.span.end);
                }
                TokenKind::Comment | TokenKind::Whitespace => {}
                _ => slot.content = SlotContent::Dynamic,
            }
        }
        slots.push(slot.finish(argument.span.end));
        slots
    }

    fn text(&self, index: usize) -> Option<&'a str> {
        Some(token_text(self.source, *self.tree.tokens.get(index)?))
    }

    fn command_text(&self, index: usize) -> Option<&'a str> {
        let &token = self.tree.tokens.get(index)?;
        (token.kind == TokenKind::Command).then(|| token_text(self.source, token))
    }

    fn slice(&self, span: Span) -> &'a str {
        &self.source[span.start..span.end]
    }

    fn unexpanded_target(&self, command: &str, mut next: usize, end: usize) -> Option<usize> {
        if is_definition(command) {
            if command.ends_with("command") || command.ends_with("Command") {
                if self.text(next) == Some("*") {
                    next = skip_trivia(&self.tree.tokens[..end], next + 1);
                }
                if self.text(next) == Some("{") {
                    next = skip_trivia(&self.tree.tokens[..end], next + 1);
                }
            }
        } else if !matches!(
            command,
            "\\string" | "\\meaning" | "\\show" | "\\noexpand" | "\\newif"
        ) {
            return None;
        }
        (next < end).then_some(next)
    }
}

struct Argument {
    tokens: Range<usize>,
    span: Span,
    closed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delimiter {
    Brace,
    Bracket,
}

impl Argument {
    fn after(&self) -> usize {
        self.tokens.end + usize::from(self.closed)
    }
}

fn is_definition(command: &str) -> bool {
    matches!(
        command,
        "\\def" | "\\edef" | "\\gdef" | "\\xdef" | "\\let" | "\\futurelet"
    ) || LatexDeclaration::parse(command).is_some_and(LatexDeclaration::is_command)
}

fn unsupported_resources(command: &str) -> bool {
    matches!(
        command,
        "\\addglobalbib" | "\\addsectionbib" | "\\defbibentryset"
    )
}

fn category_switch(command: &str) -> bool {
    matches!(command, "\\makeatletter" | "\\makeatother")
}

fn text_argument(command: &str) -> bool {
    matches!(
        command,
        "\\citetext"
            | "\\emph"
            | "\\textbf"
            | "\\textit"
            | "\\textmd"
            | "\\textnormal"
            | "\\textrm"
            | "\\textsc"
            | "\\textsf"
            | "\\textsl"
            | "\\textup"
            | "\\mbox"
            | "\\footnote"
            | "\\footnotetext"
            | "\\caption"
            | "\\title"
            | "\\chapter"
            | "\\section"
            | "\\subsection"
            | "\\subsubsection"
            | "\\paragraph"
            | "\\subparagraph"
    )
}

fn is_conditional(command: &str) -> bool {
    matches!(
        command,
        "\\if"
            | "\\ifcat"
            | "\\ifx"
            | "\\ifdefined"
            | "\\ifcsname"
            | "\\ifincsname"
            | "\\iftrue"
            | "\\iffalse"
            | "\\ifnum"
            | "\\ifdim"
            | "\\ifodd"
            | "\\ifcase"
            | "\\ifvmode"
            | "\\ifhmode"
            | "\\ifmmode"
            | "\\ifinner"
            | "\\ifvoid"
            | "\\ifhbox"
            | "\\ifvbox"
            | "\\ifeof"
            | "\\iffontchar"
            | "\\ifpdfabsnum"
            | "\\ifpdfabsdim"
    )
}

fn local_bibtex_options(options: &str) -> bool {
    options.trim().is_empty()
        || options.split(',').all(|field| {
            let Some((name, value)) = field.split_once('=') else {
                return false;
            };
            let value = value.trim();
            let value = value
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
                .unwrap_or(value)
                .trim();
            match name.trim() {
                "location" => value == "local",
                "datatype" => value == "bibtex",
                "type" => value == "file",
                "glob" => value == "false",
                "bibencoding" => value.eq_ignore_ascii_case("utf8"),
                "label" => !value.is_empty() && !value.contains(['\\', '#', '%', '{', '}']),
                _ => false,
            }
        })
}

enum SlotContent {
    Empty,
    Key(Span),
    Dynamic,
}

struct Slot {
    start: usize,
    content: SlotContent,
}

impl Slot {
    fn new(start: usize) -> Self {
        Self {
            start,
            content: SlotContent::Empty,
        }
    }

    fn literal(&mut self, start: usize, end: usize) {
        if start < end {
            self.content = match self.content {
                SlotContent::Empty => SlotContent::Key(Span { start, end }),
                SlotContent::Key(span) if span.end == start => SlotContent::Key(Span {
                    start: span.start,
                    end,
                }),
                SlotContent::Key(_) | SlotContent::Dynamic => SlotContent::Dynamic,
            };
        }
    }

    fn finish(self, end: usize) -> CitationSlot {
        let kind = match self.content {
            SlotContent::Key(span) => CitationSlotKind::Key(span),
            SlotContent::Empty => CitationSlotKind::Empty,
            SlotContent::Dynamic => CitationSlotKind::Dynamic,
        };
        CitationSlot {
            span: Span {
                start: self.start,
                end,
            },
            kind,
        }
    }
}
