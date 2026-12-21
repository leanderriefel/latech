use super::*;
use std::sync::{Arc, OnceLock};

/// An editor snapshot that owns the exact source for its read-only tree.
/// A caller can freely modify an ordinary SyntaxTree, so it cannot serve
/// as evidence that the previous token boundaries are still valid.
pub struct SyntaxSnapshot {
    pub(super) source: Arc<str>,
    tree: SyntaxTree,
    structure: Option<Structure>,
    citations: OnceLock<CitationSyntax>,
}

impl std::ops::Deref for SyntaxSnapshot {
    type Target = SyntaxTree;
    fn deref(&self) -> &SyntaxTree {
        &self.tree
    }
}

impl SyntaxSnapshot {
    pub fn new(source: Arc<str>) -> Self {
        let mut tree = empty_tree();
        let structure = tree.rebuild(&source, true);
        Self {
            source,
            tree,
            structure,
            citations: OnceLock::new(),
        }
    }

    /// Obtain the literal citation and bibliography spans for this revision.
    pub fn citations(&self) -> &CitationSyntax {
        self.citations
            .get_or_init(|| self.tree.citation_syntax(&self.source))
    }

    /// Reuse the token sequence and any provably unchanged semantic results.
    ///
    /// Returns a value when token and node indexes still identify the same
    /// items: every kind, token range and command spelling is unchanged. Byte
    /// spans, other token text, symbols and diagnostics can still differ.
    pub fn reparse(&mut self, source: Arc<str>) -> Option<PreservedSyntax> {
        if self.source == source {
            self.source = source;
            return Some(PreservedSyntax {
                shifts: Shifts::default(),
                symbols: true,
                text_only: true,
            });
        }
        let preserved = self.structure.as_mut().and_then(|structure| {
            structure.update(&mut self.tree, &self.source, &source, &mut self.citations)
        });
        if preserved.is_none() {
            self.citations.take();
            self.structure = self.tree.rebuild(&source, true);
        }
        self.source = source;
        preserved
    }
}

/// How the source moved under tokens and nodes that kept their indexes.
pub struct PreservedSyntax {
    shifts: Shifts,
    /// The symbols are also the same, apart from their spans.
    pub symbols: bool,
    /// Every changed token remained an ordinary text token. Comment or
    /// whitespace edits can still change raw command operand scanning even
    /// when the token sequence keeps its shape.
    pub text_only: bool,
}

impl PreservedSyntax {
    /// Move spans whose ends were node or symbol boundaries before the edit.
    pub fn relocate(&self, spans: &mut [Span]) {
        self.shifts.spans(spans);
    }
}

pub(super) struct Structure {
    pub(super) scopes: Vec<NodeId>,
    pub(super) regions: Vec<VerbatimRegion>,
    pub(super) commands: Vec<usize>,
    pub(super) protection: Protection,
    pub(super) text_opens: Vec<usize>,
    pub(super) reads_raw_operands: bool,
}

impl Structure {
    pub(super) fn bounded(mut self, tree: &SyntaxTree, source: &str) -> Option<Self> {
        const LIMIT: usize = 2 * 1024 * 1024;
        let bytes = (self.scopes.capacity()
            + self.commands.capacity()
            + self.text_opens.capacity()
            + self.protection.body_opens.capacity())
            * size_of::<usize>()
            + self.protection.opaque.capacity() * size_of::<Span>()
            + self.regions.capacity() * size_of::<VerbatimRegion>()
            + self
                .regions
                .iter()
                .map(|region| match region {
                    VerbatimRegion::Environment { name, .. } => name.capacity(),
                    VerbatimRegion::Inline { .. } => 0,
                })
                .sum::<usize>();
        if bytes > LIMIT {
            return None;
        }
        for &i in &self.commands {
            let command = token_text(source, tree.tokens[i]);
            if command == r"\let" || is_inline_verbatim(command) {
                return None;
            }
            self.reads_raw_operands |= matches!(
                command,
                r"\csname" | r"\font" | r"\endinput" | r"\IncludeInRelease"
            );
        }
        Some(self)
    }
}

// Compare whole blocks before narrowing down the first changed byte. This
// offset can bisect a UTF-8 character, so only slice at token boundaries.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let mut matched = 0;
    while a.len() - matched >= 64
        && b.len() - matched >= 64
        && a[matched..matched + 64] == b[matched..matched + 64]
    {
        matched += 64;
    }
    matched
        + a[matched..]
            .iter()
            .zip(&b[matched..])
            .take_while(|(a, b)| a == b)
            .count()
}

#[derive(Default)]
struct Shifts(Vec<(usize, isize)>);

impl Shifts {
    fn offset(&self, at: usize) -> usize {
        let count = self.0.partition_point(|&(end, _)| end <= at);
        let delta = self.0[..count].last().map_or(0, |&(_, shift)| shift);
        at.checked_add_signed(delta)
            .expect("validated token offset")
    }

    /// Move `tokens`, which start at or before the first changed token.
    fn tokens(&self, tokens: &mut [Token]) {
        let mut changes = self.0.iter().peekable();
        let mut delta = 0;
        let mut start = tokens.first().map_or(0, |token| token.span.start);
        for token in tokens {
            if let Some(&(_, shift)) = changes.next_if(|&&(end, _)| end == token.span.end) {
                delta = shift;
            }
            token.span.start = start;
            start = token
                .span
                .end
                .checked_add_signed(delta)
                .expect("validated token offset");
            token.span.end = start;
        }
    }

    /// Nodes are stored in token order, parents first. Only the nodes after the
    /// first changed token and the ancestors of its last node reach past it.
    fn nodes(&self, nodes: &mut [Node], first: usize) {
        let after = nodes.partition_point(|node| node.token_range.start <= first);
        let mut enclosing = after.checked_sub(1);
        while let Some(index) = enclosing {
            self.span(&mut nodes[index].span);
            enclosing = nodes[index].parent;
        }
        self.spans(nodes[after..].iter_mut().map(|node| &mut node.span));
    }

    /// Move many spans. One edit usually makes one shift, which needs no search.
    fn spans<'a>(&self, spans: impl IntoIterator<Item = &'a mut Span>) {
        match *self.0 {
            [] => {}
            [(end, delta)] => {
                let offset = |at: usize| {
                    if at < end {
                        at
                    } else {
                        at.wrapping_add_signed(delta)
                    }
                };
                for span in spans {
                    span.start = offset(span.start);
                    span.end = offset(span.end);
                }
            }
            _ => spans.into_iter().for_each(|span| self.span(span)),
        }
    }

    fn span(&self, span: &mut Span) {
        span.start = self.offset(span.start);
        span.end = self.offset(span.end);
    }

    fn summaries(&self, tree: &mut SyntaxTree, citations: &mut OnceLock<CitationSyntax>) {
        if self.0.is_empty() {
            return;
        }
        self.spans(tree.symbols.iter_mut().map(|symbol| &mut symbol.span));
        self.spans(tree.diagnostics.iter_mut().map(|entry| &mut entry.span));
        tree.reference_arguments = tree
            .reference_arguments
            .drain()
            .map(|(open, list)| (self.offset(open), list))
            .collect();
        if let Some(syntax) = citations.get_mut() {
            for resource in &mut syntax.bibliographies {
                self.span(&mut resource.span);
                if let Some(options) = &mut resource.options {
                    self.span(options);
                }
            }
            for item in &mut syntax.bibitems {
                self.span(&mut item.key);
                if let Some(label) = &mut item.label {
                    self.span(label);
                }
            }
            for call in &mut syntax.citations {
                self.span(&mut call.command);
                self.span(&mut call.argument);
                for slot in &mut call.slots {
                    self.span(&mut slot.span);
                    if let CitationSlotKind::Key(key) = &mut slot.kind {
                        self.span(key);
                    }
                }
            }
        }
    }
}

fn plain_word(text: &str) -> bool {
    const MAX_WORD_BYTES: usize = 256;
    text.len() <= MAX_WORD_BYTES
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

// Symbol spellings, package options and resource declarations read argument
// interiors, even when the node builder suppresses a group in an opaque span.
// Count lexical delimiters independently of the tree. A lone citation key
// can change spelling because the citation index stores only its extent.
fn can_reuse_summaries(tokens: &[Token], source: &str, changed: &[usize]) -> bool {
    let (mut braces, mut brackets) = (0usize, 0usize);
    let mut next = 0;
    for &index in changed {
        for &token in &tokens[next..index] {
            match token.kind {
                TokenKind::OpenBrace => braces += 1,
                TokenKind::CloseBrace => braces = braces.saturating_sub(1),
                TokenKind::Text if braces == 0 && token.span.end - token.span.start == 1 => {
                    match source.as_bytes()[token.span.start] {
                        b'[' => brackets += 1,
                        b']' => brackets = brackets.saturating_sub(1),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        next = index + 1;
        if brackets != 0 {
            return false;
        }
        if braces != 0
            && !(braces == 1
                && index >= 2
                && tokens[index].kind == TokenKind::Text
                && tokens[index - 1].kind == TokenKind::OpenBrace
                && tokens[index - 2].kind == TokenKind::Command
                && token_text(source, tokens[index - 2]) == r"\cite"
                && tokens
                    .get(index + 1)
                    .is_some_and(|t| t.kind == TokenKind::CloseBrace))
        {
            return false;
        }
    }
    true
}

impl Structure {
    // Each mismatch must relex as one token of the same kind. Stop before
    // accepting a changed argument to a command that can consume raw bytes.
    fn edits(&self, tokens: &[Token], old: &str, new: &str) -> Option<(Shifts, bool, bool)> {
        let mut changed = Vec::new();
        let mut reuse = !self.reads_raw_operands;
        let mut text_only = true;
        let mut shifts = Shifts::default();
        let (mut a, mut b) = (0, 0);
        const MAX_PROBES: usize = 256;
        for _ in 0..MAX_PROBES {
            let same = common_prefix(&old.as_bytes()[a..], &new.as_bytes()[b..]);
            let diff = a + same;
            if diff == old.len() && b + same == new.len() {
                return Some((
                    shifts,
                    reuse && can_reuse_summaries(tokens, old, &changed),
                    text_only,
                ));
            }
            let mut index = tokens.partition_point(|t| t.span.end < diff);
            let mut token = *tokens.get(index)?;
            if token.span.end == diff {
                let extend = match token.kind {
                    TokenKind::Whitespace => new
                        .as_bytes()
                        .get(b + same)
                        .is_some_and(u8::is_ascii_whitespace),
                    TokenKind::Comment => new
                        .as_bytes()
                        .get(b + same)
                        .is_some_and(|c| !matches!(c, b'\n' | b'\r')),
                    TokenKind::Text => true,
                    _ => false,
                };
                if !extend {
                    index += 1;
                    token = *tokens.get(index)?;
                }
            }
            if token.span.start < a
                || !matches!(
                    token.kind,
                    TokenKind::Text | TokenKind::Comment | TokenKind::Whitespace
                )
            {
                return None;
            }
            let start = b + (token.span.start - a);
            let fresh = Lexer::new(new.get(start..)?).next()?;
            if fresh.kind != token.kind {
                return None;
            }
            let end = start + fresh.span.end;
            if token.kind == TokenKind::Text
                && (new.as_bytes()[start..end]
                    .iter()
                    .any(|b| matches!(b, b'[' | b']'))
                    || matches!(token_text(old, token), "[" | "]"))
            {
                return None;
            }
            if index > 0 && tokens[index - 1].kind == TokenKind::Command {
                return None;
            }
            if text_extends_command_name(tokens, old, index) {
                reuse = false;
            }
            let prior = self.commands.partition_point(|&j| j < index);
            if prior > 0 {
                let command = tokens[self.commands[prior - 1]];
                if matches!(token_text(old, command), "\\begin" | "\\end")
                    && token.span.start < literal_argument_span(old, command.span.end)?.1
                {
                    return None;
                }
            }
            let r = self
                .regions
                .partition_point(|r| r.span().end <= token.span.start);
            if self
                .regions
                .get(r)
                .is_some_and(|r| r.span().start < token.span.end)
            {
                return None;
            }
            if token.kind != TokenKind::Text {
                text_only = false;
            }
            if reuse {
                reuse = token.kind != TokenKind::Text
                    || (plain_word(token_text(old, token)) && plain_word(&new[start..end]));
                changed.push(index);
            }
            if end - start != token.span.end - token.span.start {
                shifts
                    .0
                    .push((token.span.end, end as isize - token.span.end as isize));
            }
            a = token.span.end;
            b = end;
        }
        None
    }

    fn update(
        &mut self,
        tree: &mut SyntaxTree,
        old: &str,
        source: &str,
        citations: &mut OnceLock<CitationSyntax>,
    ) -> Option<PreservedSyntax> {
        let (shifts, symbols, text_only) = self.edits(&tree.tokens, old, source)?;
        let first = shifts
            .0
            .first()
            .map(|&(end, _)| tree.tokens.partition_point(|token| token.span.end < end));
        if let Some(first) = first {
            shifts.tokens(&mut tree.tokens[first..]);
            shifts.spans(&mut self.protection.opaque);
            for offset in self
                .protection
                .body_opens
                .iter_mut()
                .chain(&mut self.text_opens)
            {
                *offset = shifts.offset(*offset);
            }
            for region in &mut self.regions {
                let VerbatimRegion::Environment {
                    span,
                    begin_end,
                    body_end,
                    end_start,
                    ..
                } = region
                else {
                    return None;
                };
                shifts.span(span);
                *begin_end = shifts.offset(*begin_end);
                *body_end = shifts.offset(*body_end);
                *end_start = end_start.map(|at| shifts.offset(at));
            }
        }
        let operands = LetOperands::default();
        let commands = Some(self.commands.as_slice());
        let mates = DelimiterMates::new(&tree.tokens, source);
        if self.protection != analyze_protection(&tree.tokens, source, &mates, &operands, commands)
            || self.text_opens != text_body_opens(&tree.tokens, source, &operands, commands)
        {
            return None;
        }
        if let Some(first) = first {
            shifts.nodes(&mut tree.nodes, first);
        }
        let preserved = PreservedSyntax {
            shifts,
            symbols,
            text_only,
        };
        if symbols {
            preserved.shifts.summaries(tree, citations);
            return Some(preserved);
        }
        citations.take();
        tree.diagnostics.clear();
        tree.analyze(SymbolContext {
            source,
            scopes: &self.scopes,
            regions: &self.regions,
            body_opens: &self.protection.body_opens,
            opaque: &self.protection.opaque,
            mates: &mates,
            operands: &operands,
            command_indices: commands,
        });
        Some(preserved)
    }
}
