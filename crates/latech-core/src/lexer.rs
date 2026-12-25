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
}

/// First line break at or after `at`.
pub(crate) fn comment_end(bytes: &[u8], at: usize) -> usize {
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

const KINDS: [TokenKind; 256] = {
    let mut kinds = [TokenKind::Text; 256];
    let mut i = 0;
    while i < 128 {
        kinds[i] = match i as u8 {
            b'\\' => TokenKind::Command,
            b'%' => TokenKind::Comment,
            b'{' => TokenKind::OpenBrace,
            b'}' => TokenKind::CloseBrace,
            b'$' => TokenKind::MathShift,
            b'&' => TokenKind::Alignment,
            b'#' => TokenKind::Parameter,
            b'^' => TokenKind::Superscript,
            b'_' => TokenKind::Subscript,
            b'~' => TokenKind::Active,
            b if b.is_ascii_whitespace() => TokenKind::Whitespace,
            _ => TokenKind::Text,
        };
        i += 1;
    }
    kinds
};

impl Iterator for Lexer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.source.as_bytes();
        let start = self.offset;
        let &byte = bytes.get(start)?;
        self.offset += 1;

        let kind = KINDS[byte as usize];
        match kind {
            TokenKind::Command => {
                while bytes.get(self.offset).is_some_and(u8::is_ascii_alphabetic) {
                    self.offset += 1;
                }
                if self.offset == start + 1
                    && let Some(symbol) = self.source[self.offset..].chars().next()
                {
                    self.offset += symbol.len_utf8();
                }
            }
            TokenKind::Comment => self.offset = comment_end(bytes, self.offset),
            TokenKind::Text | TokenKind::Whitespace => {
                while bytes
                    .get(self.offset)
                    .is_some_and(|&b| KINDS[b as usize] == kind)
                {
                    self.offset += 1;
                }
            }
            _ => {}
        }

        Some(Token {
            kind,
            span: Span {
                start,
                end: self.offset,
            },
        })
    }
}
