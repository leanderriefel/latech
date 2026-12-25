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

    /// Whether lexing can restart at any token boundary without knowing
    /// preceding commands. Verbatim text and literal operands can change the
    /// tokenization of an otherwise identical suffix.
    pub fn has_independent_tokens(&self) -> bool {
        self.structure.as_ref().is_some_and(|structure| {
            let lexed = &structure.lexed;
            lexed.regions.is_empty() && lexed.operands.declarations.is_empty()
        })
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
        assert_addressable(&source);
        let mut lexed = None;
        let preserved = self.structure.as_mut().and_then(|structure| {
            if let Some(edits) = structure.edits(&self.tree, &self.source, &source) {
                structure.update(&mut self.tree, edits, &source, &mut self.citations)
            } else {
                lexed = structure.splice(&mut self.tree, &self.source, &source);
                None
            }
        });
        if preserved.is_none() {
            self.citations.take();
            self.structure = match lexed {
                Some(lexed) => self.tree.build_from_tokens(&source, true, lexed),
                None => self.tree.rebuild(&source, true),
            };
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

/// Everything below the tree that one parse derives from the token sequence.
/// It stays valid while edits keep every token's kind and command spelling.
pub(super) struct Structure {
    pub(super) lexed: Lexed,
    pub(super) mates: DelimiterMates,
    pub(super) protection: Protection,
    pub(super) text_opens: Vec<usize>,
    /// Problems with the structure of the tree.
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) reads_raw_lines: bool,
}

impl Structure {
    /// Keep a structure of reasonable size that later edits can reuse.
    pub(super) fn bounded(mut self, tree: &SyntaxTree) -> Option<Self> {
        // Text after the line can close an inline region.
        if self
            .lexed
            .regions
            .iter()
            .any(|region| matches!(region, VerbatimRegion::Inline { closed: false, .. }))
        {
            return None;
        }
        const LIMIT: usize = 2 * 1024 * 1024;
        self.lexed.commands.shrink_to_fit();
        self.lexed.marks.shrink_to_fit();
        let bytes = self.lexed.commands.capacity() * size_of::<CommandToken>()
            + self.lexed.regions.capacity() * size_of::<VerbatimRegion>()
            + (self.lexed.marks.capacity()
                + self.mates.braces.capacity()
                + self.mates.closings.capacity()
                + 2 * self.mates.brackets.capacity())
                * size_of::<u32>()
            + (self.text_opens.capacity() + self.protection.body_opens.capacity())
                * size_of::<usize>()
            + (self.protection.opaque.capacity() + self.lexed.operands.declarations.capacity())
                * size_of::<Span>()
            + self.lexed.operands.entries.capacity() * size_of::<(usize, LetOperand)>()
            + self.diagnostics.capacity() * size_of::<Diagnostic>()
            + self
                .diagnostics
                .iter()
                .map(|entry| entry.message.capacity())
                .sum::<usize>();
        if bytes > LIMIT {
            return None;
        }
        let mut reads_raw_lines = false;
        {
            let Lexed {
                regions, operands, ..
            } = &self.lexed;
            let mut at_operand = ascending(&operands.entries, |&(start, _)| start);
            let mut at_declaration = ascending(&operands.declarations, |span| span.start);
            let mut at_region = ascending(regions, |region| region.span().start);
            for command in &self.lexed.commands {
                let class = tree.names.class(command.name);
                // A command that did not read its operands could read them after an
                // edit further on, where only a new parse would look.
                let start = tree.tokens[command.token as usize].span.start;
                if (class.has(Class::LET) || class.has(Class::INLINE_VERBATIM))
                    && !at_operand(start)
                    && !at_declaration(start)
                    && !at_region(start)
                {
                    return None;
                }
                reads_raw_lines |= class.has(Class::RAW_LINE);
            }
        }
        self.reads_raw_lines = reads_raw_lines;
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

    /// Move the suffix beginning with the first changed token.
    fn tokens(&self, tokens: &mut [Token]) {
        if let [(end, shift)] = *self.0 {
            let (changed, following) = tokens.split_first_mut().expect("changed token");
            debug_assert_eq!(changed.span.end, end);
            changed.span.end = end.wrapping_add_signed(shift);
            for token in following {
                token.span.start = token.span.start.wrapping_add_signed(shift);
                token.span.end = token.span.end.wrapping_add_signed(shift);
            }
            return;
        }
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
        let after = nodes.partition_point(|node| node.first_token as usize <= first);
        let mut enclosing = after.checked_sub(1);
        while let Some(index) = enclosing {
            let node = &mut nodes[index];
            node.start = self.offset(node.start as usize) as u32;
            node.end = self.offset(node.end as usize) as u32;
            enclosing = node.parent();
        }
        let nodes = &mut nodes[after..];
        if let [(_, delta)] = *self.0 {
            // Nodes crossing the edited token were handled as ancestors above.
            for node in nodes {
                node.start = node.start.wrapping_add(delta as u32);
                node.end = node.end.wrapping_add(delta as u32);
            }
        } else {
            for node in nodes {
                node.start = self.offset(node.start as usize) as u32;
                node.end = self.offset(node.end as usize) as u32;
            }
        }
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
        for (open, _) in &mut tree.reference_arguments {
            *open = self.offset(*open);
        }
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

/// Whether an optional argument can contain this token. Readers find the end of
/// one from matched brackets, from the tree or by scanning to the next bracket,
/// so check all three.
fn inside_brackets(tree: &SyntaxTree, mates: &DelimiterMates, index: usize) -> bool {
    let brackets = &mates.brackets;
    let before = brackets.partition_point(|&(open, _)| (open as usize) < index);
    if brackets[..before]
        .iter()
        .any(|&(_, close)| close as usize > index)
    {
        return true;
    }
    let nodes = &tree.nodes;
    let after = nodes.partition_point(|node| node.first_token as usize <= index);
    let mut enclosing = after.checked_sub(1);
    while let Some(id) = enclosing {
        if nodes[id].kind() == NodeKind::OptionalArgument {
            return true;
        }
        enclosing = nodes[id].parent();
    }
    false
}

// Symbol spellings, package options and resource declarations read argument
// interiors, even when the node builder suppresses a group in an opaque span.
// Count lexical delimiters independently of the tree. A lone citation key
// can change spelling because the citation index stores only its extent.
fn can_reuse_summaries(
    tree: &SyntaxTree,
    source: &str,
    structure: &Structure,
    changed: &[usize],
) -> bool {
    let tokens = &tree.tokens;
    let (mut braces, mut after_bracket) = (0usize, false);
    let marks = structure.lexed.marks.iter();
    let mut marks = marks.map(|&mark| mark as usize).peekable();
    for &index in changed {
        while let Some(mark) = marks.next_if(|&mark| mark < index) {
            let token = tokens[mark];
            match token.kind {
                TokenKind::OpenBrace => braces += 1,
                TokenKind::CloseBrace => braces = braces.saturating_sub(1),
                TokenKind::Text if braces == 0 => {
                    after_bracket = source.as_bytes()[token.span.start] == b'[';
                }
                _ => {}
            }
        }
        if after_bracket || inside_brackets(tree, &structure.mates, index) {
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
    fn edits(&self, tree: &SyntaxTree, old: &str, new: &str) -> Option<(Shifts, bool, bool)> {
        let tokens = &tree.tokens;
        let mut changed = Vec::new();
        let mut reuse = !self.reads_raw_lines;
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
                    reuse && can_reuse_summaries(tree, old, self, &changed),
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
            let commands = &self.lexed.commands;
            let prior = commands.partition_point(|command| (command.token as usize) < index);
            reuse &= !commands[prior.saturating_sub(2)..prior]
                .iter()
                .any(|command| tree.names.class(command.name).has(Class::RAW_OPERANDS));
            if prior > 0 {
                let command = tokens[commands[prior - 1].token as usize];
                if matches!(token_text(old, command), "\\begin" | "\\end")
                    && token.span.start < literal_argument_span(old, command.span.end)?.1
                {
                    return None;
                }
            }
            let regions = &self.lexed.regions;
            let r = regions.partition_point(|r| r.span().end <= token.span.start);
            if regions
                .get(r)
                .is_some_and(|r| r.span().start < token.span.end)
            {
                return None;
            }
            let declarations = &self.lexed.operands.declarations;
            let d = declarations.partition_point(|span| span.end <= token.span.start);
            if declarations
                .get(d)
                .is_some_and(|span| span.start < token.span.end)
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

    /// Relex a small changed window, then rebuild the full tree. Reject
    /// context-sensitive commands and edits reaching into a preceding
    /// environment name. The last token must synchronize both scans.
    fn splice(&mut self, tree: &mut SyntaxTree, old: &str, new: &str) -> Option<Lexed> {
        let tokens = &mut tree.tokens;
        let lexed = &mut self.lexed;
        if tokens.len() < 1024
            || !lexed.regions.is_empty()
            || !lexed.operands.declarations.is_empty()
            || tree.names.is_stale()
        {
            return None;
        }
        let prefix = common_prefix(old.as_bytes(), new.as_bytes());
        let mut suffix = 0;
        let shared = old.len().min(new.len()) - prefix;
        while shared - suffix >= 64
            && old.as_bytes()[old.len() - suffix - 64..old.len() - suffix]
                == new.as_bytes()[new.len() - suffix - 64..new.len() - suffix]
        {
            suffix += 64;
        }
        // Include a preceding token that may absorb inserted bytes and
        // a whole unchanged token beyond the first shared suffix byte.
        let first = tokens.partition_point(|token| token.span.end < prefix);
        let start = tokens[first].span.start;
        let after = (tokens.partition_point(|token| token.span.start <= old.len() - suffix) + 1)
            .min(tokens.len());
        let shift = new.len().wrapping_sub(old.len());
        let end = tokens[after - 1].span.end.wrapping_add(shift);
        if end - start > 4096 {
            return None;
        }
        for command in &lexed.commands {
            let class = tree.names.class(command.name);
            if class.has(Class::TOKENIZE) {
                if !class.has(Class::BEGIN) {
                    return None;
                }
                let index = command.token as usize;
                if index < first {
                    literal_argument_span(&old[..start], tokens[index].span.end)?;
                }
            }
        }
        let mut middle = Vec::new();
        Lexed::plain_tokens(new, Span { start, end }, |token| middle.push(token));
        if middle.iter().any(|&token| {
            token.kind == TokenKind::Command
                && Class::of(token_text(new, token)).has(Class::TOKENIZE)
        }) {
            return None;
        }
        if after != tokens.len() {
            let old = tokens[after - 1];
            let last = middle.last()?;
            if old.kind != last.kind || old.span.start.wrapping_add(shift) != last.span.start {
                return None;
            }
        }

        // Intern only after proving the cut cannot split a command.
        let mut fresh = Lexed::default();
        for (i, &token) in middle.iter().enumerate() {
            fresh.note(new, &mut tree.names, first + i, token);
        }
        let delta = (first + middle.len()).wrapping_sub(after) as u32;
        let from = lexed
            .commands
            .partition_point(|cmd| (cmd.token as usize) < first);
        let to = lexed
            .commands
            .partition_point(|cmd| (cmd.token as usize) < after);
        for command in &mut lexed.commands[to..] {
            command.token = command.token.wrapping_add(delta);
        }
        lexed.commands.splice(from..to, fresh.commands);
        for cmd in &mut lexed.commands {
            cmd.scope = 0;
        }

        let from = lexed.marks.partition_point(|&mark| (mark as usize) < first);
        let to = lexed.marks.partition_point(|&mark| (mark as usize) < after);
        for mark in &mut lexed.marks[to..] {
            *mark = mark.wrapping_add(delta);
        }
        lexed.marks.splice(from..to, fresh.marks);
        if shift != 0 {
            for token in &mut tokens[after..] {
                token.span.start = token.span.start.wrapping_add(shift);
                token.span.end = token.span.end.wrapping_add(shift);
            }
        }
        tokens.splice(first..after, middle);
        Some(std::mem::take(lexed))
    }

    fn update(
        &mut self,
        tree: &mut SyntaxTree,
        (shifts, symbols, text_only): (Shifts, bool, bool),
        source: &str,
        citations: &mut OnceLock<CitationSyntax>,
    ) -> Option<PreservedSyntax> {
        // Forget unused spellings, which only a full parse can do.
        if !symbols && tree.names.is_stale() {
            return None;
        }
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
            for region in &mut self.lexed.regions {
                match region {
                    VerbatimRegion::Inline { span, .. } => shifts.span(span),
                    VerbatimRegion::Environment {
                        span,
                        begin_end,
                        body_end,
                        end_start,
                        ..
                    } => {
                        shifts.span(span);
                        *begin_end = shifts.offset(*begin_end);
                        *body_end = shifts.offset(*body_end);
                        *end_start = end_start.map(|at| shifts.offset(at));
                    }
                }
            }
            let operands = &mut self.lexed.operands;
            shifts.spans(&mut operands.declarations);
            for (start, operand) in &mut operands.entries {
                *start = shifts.offset(*start);
                match operand {
                    LetOperand::Target { name } => shifts.span(name),
                    LetOperand::Value { target } => *target = shifts.offset(*target),
                }
            }
            shifts.spans(self.diagnostics.iter_mut().map(|entry| &mut entry.span));
        }
        let Lexed {
            operands, commands, ..
        } = &self.lexed;
        let (tokens, names, mates) = (&tree.tokens, &tree.names, &self.mates);
        if self.protection != analyze_protection(tokens, source, mates, operands, commands, names)
            || self.text_opens != text_body_opens(tokens, source, operands, commands, names)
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
        tree.analyze(source, self);
        Some(preserved)
    }
}
