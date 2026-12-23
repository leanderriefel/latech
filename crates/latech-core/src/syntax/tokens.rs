//! One pass over the source that splits tokens, interns command spellings and
//! lists the few tokens later passes have to look at.

use super::*;

/// A command token, its spelling and the node that contains it. The node is
/// known once the tree is built.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommandToken {
    pub token: u32,
    pub name: NameId,
    pub scope: u32,
}

#[derive(Default)]
pub(super) struct Lexed {
    pub regions: Vec<VerbatimRegion>,
    pub operands: LetOperands,
    /// Commands that can start a verbatim region, in raw mode only.
    pub candidates: Vec<Token>,
    pub has_custom_verbatim: bool,
    /// Every command token.
    pub commands: Vec<CommandToken>,
    /// Commands, braces, math shifts and single brackets. All other tokens are
    /// plain leaves of the tree.
    pub marks: Vec<u32>,
}

const TEXT: u8 = 0;
const SPACE: u8 = 1;
const BRACKET: u8 = 2;
const ESCAPE: u8 = 3;
const PERCENT: u8 = 4;
const OPEN: u8 = 5;
const CLOSE: u8 = 6;
const MATH: u8 = 7;
const OTHER: u8 = 8;

/// Ordinary LaTeX categories. `Lexer` keeps brackets inside text.
const BYTES: [u8; 256] = {
    let mut classes = [TEXT; 256];
    let mut byte = 0;
    while byte < 128 {
        classes[byte] = match byte as u8 {
            b'\\' => ESCAPE,
            b'%' => PERCENT,
            b'{' => OPEN,
            b'}' => CLOSE,
            b'$' => MATH,
            b'[' | b']' => BRACKET,
            b'&' | b'#' | b'^' | b'_' | b'~' => OTHER,
            other if other.is_ascii_whitespace() => SPACE,
            _ => TEXT,
        };
        byte += 1;
    }
    classes
};

fn is_bracket(source: &str, token: Token) -> bool {
    token.kind == TokenKind::Text
        && token.span.end - token.span.start == 1
        && matches!(source.as_bytes()[token.span.start], b'[' | b']')
}

/// First line break at or after `at`.
fn comment_end(bytes: &[u8], at: usize) -> usize {
    const ONES: u64 = u64::from_ne_bytes([1; 8]);
    const HIGH: u64 = u64::from_ne_bytes([0x80; 8]);
    let (blocks, _) = bytes[at..].as_chunks::<8>();
    let whole = blocks
        .iter()
        .take_while(|&&block| {
            // Sets a high bit for each line break. A borrow can also set one
            // above it, which only ends this search in the right block.
            let word = u64::from_ne_bytes(block);
            let zero = |word: u64| word.wrapping_sub(ONES) & !word;
            (zero(word ^ (ONES * b'\n' as u64)) | zero(word ^ (ONES * b'\r' as u64))) & HIGH == 0
        })
        .count();
    let mut end = at + 8 * whole;
    while bytes.get(end).is_some_and(|b| !matches!(b, b'\r' | b'\n')) {
        end += 1;
    }
    end
}

impl Lexed {
    /// List the token at `index`.
    fn note(&mut self, source: &str, names: &mut Names, index: usize, token: Token) {
        match token.kind {
            TokenKind::Command => self.commands.push(CommandToken {
                token: index as u32,
                name: names.intern(token_text(source, token)),
                scope: 0,
            }),
            TokenKind::OpenBrace | TokenKind::CloseBrace | TokenKind::MathShift => {}
            _ if is_bracket(source, token) => {}
            _ => return,
        }
        self.marks.push(index as u32);
    }

    fn push(&mut self, source: &str, names: &mut Names, tokens: &mut Vec<Token>, token: Token) {
        self.note(source, names, tokens.len(), token);
        tokens.push(token);
    }

    /// Tokenize a range that starts and ends at token boundaries, without
    /// recognizing verbatim text or operands. Text is split at brackets.
    fn append(&mut self, source: &str, names: &mut Names, tokens: &mut Vec<Token>, span: Span) {
        for token in Lexer::new(&source[span.start..span.end]) {
            let mut token = Token {
                kind: token.kind,
                span: Span {
                    start: span.start + token.span.start,
                    end: span.start + token.span.end,
                },
            };
            if token.kind == TokenKind::Text {
                let end = token.span.end;
                let start = token.span.start;
                for (at, _) in source[start..end].match_indices(['[', ']']) {
                    let bracket = start + at;
                    for piece in [token.span.start..bracket, bracket..bracket + 1] {
                        if !piece.is_empty() {
                            token.span = Span {
                                start: piece.start,
                                end: piece.end,
                            };
                            self.push(source, names, tokens, token);
                        }
                    }
                    token.span = Span {
                        start: bracket + 1,
                        end,
                    };
                }
                if token.span.start == end {
                    continue;
                }
            }
            self.push(source, names, tokens, token);
        }
    }

    fn append_verbatim_environment(
        &mut self,
        source: &str,
        names: &mut Names,
        tokens: &mut Vec<Token>,
        token: Token,
        name_span: Span,
        begin_end: usize,
    ) -> usize {
        let name = &source[name_span.start..name_span.end];
        let ending = verbatim_environment_end(source, begin_end, name);
        let body_end = ending.map_or(source.len(), |span| span.start);
        let end = ending.map_or(source.len(), |span| span.end);
        let opening = Span {
            start: token.span.start,
            end: begin_end,
        };
        self.append(source, names, tokens, opening);
        if begin_end < body_end {
            let body = Span {
                start: begin_end,
                end: body_end,
            };
            self.push(
                source,
                names,
                tokens,
                Token {
                    kind: TokenKind::Text,
                    span: body,
                },
            );
        }
        if let Some(ending) = ending {
            self.append(source, names, tokens, ending);
        }
        self.regions.push(VerbatimRegion::Environment {
            span: Span {
                start: token.span.start,
                end,
            },
            name: names.intern(name),
            begin_end,
            body_end,
            end_start: ending.map(|span| span.start),
        });
        end
    }
}

#[derive(Clone, Copy)]
pub(super) enum TokenizeMode<'a> {
    Raw,
    Fast,
    Scan(&'a VerbatimScan),
}

pub(super) struct VerbatimScan {
    pub protected: Vec<Span>,
    pub environments: HashSet<String>,
}

impl VerbatimScan {
    pub fn skips(&self, offset: usize) -> bool {
        inside_span(&self.protected, offset)
    }

    pub fn is_verbatim_environment(&self, name: &str) -> bool {
        is_verbatim_environment(name) || self.environments.contains(name)
    }
}

/// List the commands and marks of an existing token sequence.
pub(super) fn relist(source: &str, names: &mut Names, tokens: &[Token], lexed: &mut Lexed) {
    lexed.commands.clear();
    lexed.marks.clear();
    for (index, &token) in tokens.iter().enumerate() {
        lexed.note(source, names, index, token);
    }
}

pub(super) fn tokenize_into(
    source: &str,
    tokens: &mut Vec<Token>,
    names: &mut Names,
    mode: TokenizeMode,
) -> Lexed {
    tokens.clear();
    let wanted = (source.len() / 4).min(64 * 1024) + 16;
    if tokens.capacity() < wanted {
        tokens.reserve(wanted);
    }
    let mut lexed = Lexed {
        commands: Vec::with_capacity((source.len() / 16).min(16 * 1024) + 8),
        marks: Vec::with_capacity((source.len() / 8).min(32 * 1024) + 8),
        ..Lexed::default()
    };
    let bytes = source.as_bytes();
    let mut brace_depth = 0usize;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        at += 1;
        let kind = match BYTES[byte as usize] {
            TEXT => {
                while bytes.get(at).is_some_and(|&b| BYTES[b as usize] == TEXT) {
                    at += 1;
                }
                TokenKind::Text
            }
            SPACE => {
                while bytes.get(at).is_some_and(|&b| BYTES[b as usize] == SPACE) {
                    at += 1;
                }
                TokenKind::Whitespace
            }
            ESCAPE => {
                while bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    at += 1;
                }
                if at == start + 1
                    && let Some(symbol) = source[at..].chars().next()
                {
                    at += symbol.len_utf8();
                }
                let name = names.intern(&source[start..at]);
                let class = names.class(name);
                if class.has(Class::TOKENIZE) {
                    let token = Token {
                        kind: TokenKind::Command,
                        span: Span { start, end: at },
                    };
                    if let Some(end) = lexed.special_command(
                        source,
                        names,
                        tokens,
                        mode,
                        token,
                        class,
                        &mut brace_depth,
                    ) {
                        at = end;
                        continue;
                    }
                }
                let token = tokens.len() as u32;
                lexed.commands.push(CommandToken {
                    token,
                    name,
                    scope: 0,
                });
                lexed.marks.push(token);
                TokenKind::Command
            }
            PERCENT => {
                at = comment_end(bytes, at);
                TokenKind::Comment
            }
            mark @ (BRACKET | OPEN | CLOSE | MATH) => {
                lexed.marks.push(tokens.len() as u32);
                match mark {
                    BRACKET => TokenKind::Text,
                    OPEN => {
                        brace_depth += 1;
                        TokenKind::OpenBrace
                    }
                    CLOSE => {
                        brace_depth = brace_depth.saturating_sub(1);
                        TokenKind::CloseBrace
                    }
                    _ => TokenKind::MathShift,
                }
            }
            _ => match byte {
                b'&' => TokenKind::Alignment,
                b'#' => TokenKind::Parameter,
                b'^' => TokenKind::Superscript,
                b'_' => TokenKind::Subscript,
                _ => TokenKind::Active,
            },
        };
        tokens.push(Token {
            kind,
            span: Span { start, end: at },
        });
    }
    lexed
}

impl Lexed {
    /// Tokenize a command that reads its following source differently. Returns
    /// where to continue, or None when it is an ordinary command here.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn special_command(
        &mut self,
        source: &str,
        names: &mut Names,
        tokens: &mut Vec<Token>,
        mode: TokenizeMode,
        token: Token,
        class: Class,
        brace_depth: &mut usize,
    ) -> Option<usize> {
        // Both operands are read as tokens, even when one spells \verb,
        // \begin, a math delimiter, or another definition primitive.
        if class.has(Class::LET) {
            let (first, target, value) =
                let_declaration(source, token, tokens, &self.operands, *brace_depth)?;
            let declaration = Span {
                start: token.span.start,
                end: value.end,
            };
            self.operands.record(declaration, first, target.name, value);
            self.append(source, names, tokens, declaration);
            return Some(value.end);
        }
        if class.has(Class::CUSTOM_VERBATIM) {
            self.has_custom_verbatim = true;
            return None;
        }
        match mode {
            TokenizeMode::Raw => {
                self.candidates.push(token);
                return None;
            }
            TokenizeMode::Scan(scan) if scan.skips(token.span.start) => return None,
            _ => {}
        }
        if class.has(Class::INLINE_VERBATIM) {
            let (end, closed) = valid_inline_verbatim(source, token, token_text(source, token))?;
            self.push(source, names, tokens, token);
            if token.span.end < end {
                let text = Token {
                    kind: TokenKind::Text,
                    span: Span {
                        start: token.span.end,
                        end,
                    },
                };
                self.push(source, names, tokens, text);
            }
            self.regions.push(VerbatimRegion::Inline {
                span: Span {
                    start: token.span.start,
                    end,
                },
                closed,
            });
            return Some(end);
        }
        let (name_span, begin_end) = literal_argument_span(source, token.span.end)?;
        let name = &source[name_span.start..name_span.end];
        let is_verbatim = match mode {
            TokenizeMode::Scan(scan) => scan.is_verbatim_environment(name),
            _ => is_verbatim_environment(name),
        };
        if !is_verbatim {
            return None;
        }
        let before = tokens.len();
        let end =
            self.append_verbatim_environment(source, names, tokens, token, name_span, begin_end);
        // The markers' braces balance unless the environment is not closed,
        // and the body is one text token.
        for token in &tokens[before..] {
            match token.kind {
                TokenKind::OpenBrace => *brace_depth += 1,
                TokenKind::CloseBrace => *brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
        }
        Some(end)
    }
}
