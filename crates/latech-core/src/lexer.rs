use crate::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Text,
    Whitespace,
    Comment,
    Command,
    OpenBrace,
    CloseBrace,
    MathShift,
    Alignment,
    Parameter,
    Superscript,
    Subscript,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Allocation-free scanner with ordinary LaTeX category assumptions.
/// A future engine must tokenize dynamically using the active TeX catcode table.
pub struct Lexer<'a> {
    source: &'a str,
    offset: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source, offset: 0 }
    }

    pub(crate) fn seek(&mut self, offset: usize) {
        debug_assert!(offset <= self.source.len());
        self.offset = offset;
    }
}

fn special(byte: u8) -> bool {
    matches!(
        byte,
        b'\\' | b'%' | b'{' | b'}' | b'$' | b'&' | b'#' | b'^' | b'_' | b'~'
    ) || byte.is_ascii_whitespace()
}

impl Iterator for Lexer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.source.as_bytes();
        let start = self.offset;
        let &byte = bytes.get(start)?;
        self.offset += 1;

        let kind = match byte {
            b'\\' => {
                if bytes.get(self.offset).is_some_and(u8::is_ascii_alphabetic) {
                    while bytes.get(self.offset).is_some_and(u8::is_ascii_alphabetic) {
                        self.offset += 1;
                    }
                } else if let Some(symbol) = self.source[self.offset..].chars().next() {
                    self.offset += symbol.len_utf8();
                }
                TokenKind::Command
            }
            b'%' => {
                while bytes
                    .get(self.offset)
                    .is_some_and(|b| !matches!(b, b'\r' | b'\n'))
                {
                    self.offset += 1;
                }
                TokenKind::Comment
            }
            b'{' => TokenKind::OpenBrace,
            b'}' => TokenKind::CloseBrace,
            b'$' => TokenKind::MathShift,
            b'&' => TokenKind::Alignment,
            b'#' => TokenKind::Parameter,
            b'^' => TokenKind::Superscript,
            b'_' => TokenKind::Subscript,
            b'~' => TokenKind::Active,
            b if b.is_ascii_whitespace() => {
                while bytes.get(self.offset).is_some_and(u8::is_ascii_whitespace) {
                    self.offset += 1;
                }
                TokenKind::Whitespace
            }
            _ => {
                while bytes.get(self.offset).is_some_and(|&b| !special(b)) {
                    self.offset += 1;
                }
                TokenKind::Text
            }
        };

        Some(Token {
            kind,
            span: Span {
                start,
                end: self.offset,
            },
        })
    }
}
