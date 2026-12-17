use super::*;
use std::sync::Arc;

/// An editor snapshot that owns the exact source for its read-only tree.
/// A caller can freely modify an ordinary SyntaxTree, so it cannot serve
/// as evidence that the previous token boundaries are still valid.
pub struct SyntaxSnapshot {
    source: Arc<str>,
    tree: SyntaxTree,
    structure: Option<Structure>,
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
        }
    }

    /// Reuse a structurally equivalent token sequence or rebuild from scratch.
    /// Always resolve names and diagnostics again when the source changes.
    pub fn reparse(&mut self, source: Arc<str>) {
        if self.source == source {
            self.source = source;
            return;
        }
        if !self
            .structure
            .as_mut()
            .is_some_and(|structure| structure.update(&mut self.tree, &self.source, &source))
        {
            self.structure = self.tree.rebuild(&source, true);
        }
        self.source = source;
    }
}

pub(super) struct Structure {
    pub(super) scopes: Vec<NodeId>,
    pub(super) regions: Vec<VerbatimRegion>,
    pub(super) commands: Vec<usize>,
    pub(super) protection: Protection,
    pub(super) text_opens: Vec<usize>,
}

impl Structure {
    pub(super) fn bounded(self, tree: &SyntaxTree, source: &str) -> Option<Self> {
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
        if bytes > LIMIT
            || self.commands.iter().any(|&i| {
                let command = token_text(source, tree.tokens[i]);
                command == r"\let" || is_inline_verbatim(command)
            })
        {
            return None;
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

    fn tokens(&self, tokens: &mut [Token]) {
        let mut changes = self.0.iter().peekable();
        let mut delta = 0;
        let mut start = 0;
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

    fn span(&self, span: &mut Span) {
        span.start = self.offset(span.start);
        span.end = self.offset(span.end);
    }
}

impl Structure {
    // Each mismatch must relex as one token of the same kind. Stop before
    // accepting a changed argument to a command that can consume raw bytes.
    fn edits(&self, tokens: &[Token], old: &str, new: &str) -> Option<Shifts> {
        let mut shifts = Shifts::default();
        let (mut a, mut b) = (0, 0);
        const MAX_PROBES: usize = 256;
        for _ in 0..MAX_PROBES {
            let same = common_prefix(&old.as_bytes()[a..], &new.as_bytes()[b..]);
            let diff = a + same;
            if diff == old.len() && b + same == new.len() {
                return Some(shifts);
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

    fn update(&mut self, tree: &mut SyntaxTree, old: &str, source: &str) -> bool {
        let Some(shifts) = self.edits(&tree.tokens, old, source) else {
            return false;
        };
        if !shifts.0.is_empty() {
            shifts.tokens(&mut tree.tokens);
            for span in &mut self.protection.opaque {
                shifts.span(span);
            }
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
                    return false;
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
            return false;
        }
        if !shifts.0.is_empty() {
            for node in &mut tree.nodes {
                let range = &tree.tokens[node.token_range.clone()];
                let (Some(first), Some(last)) = (range.first(), range.last()) else {
                    return false;
                };
                node.span = Span {
                    start: first.span.start,
                    end: last.span.end,
                };
            }
        }
        tree.diagnostics.clear();
        tree.analyze(SymbolContext {
            source,
            scopes: &self.scopes,
            regions: &self.regions,
            body_opens: &self.protection.body_opens,
            mates: &mates,
            operands: &operands,
            command_indices: commands,
        });
        true
    }
}
