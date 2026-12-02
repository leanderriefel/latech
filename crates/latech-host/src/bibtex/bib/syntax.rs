use std::{path::Path, sync::Arc};

use latech_core::Span;

use super::super::{Failure, InputFile, Location, ScanResult, horizontal_space};

pub(super) struct Scanner<'a> {
    path: &'a Arc<Path>,
    bytes: &'a [u8],
    offset: usize,
}

pub(super) enum RecordType<'a> {
    Comment,
    String,
    Preamble,
    Entry(Token<'a>),
}

pub(super) enum Record<'a> {
    Comment,
    String(u8),
    Preamble(u8),
    Entry { kind: Token<'a>, close: u8 },
}

pub(super) struct Token<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) location: Location,
}

pub(super) enum Atom<'a> {
    Text(Token<'a>),
    Macro(Token<'a>),
}

impl<'a> Scanner<'a> {
    pub(super) fn new(input: &'a InputFile) -> Self {
        Self::from_bytes(&input.path, &input.bytes)
    }

    pub(super) fn from_bytes(path: &'a Arc<Path>, bytes: &'a [u8]) -> Self {
        Self {
            path,
            bytes,
            offset: 0,
        }
    }

    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    pub(super) fn next_record(&mut self) -> bool {
        let Some(next) = self.bytes[self.offset..]
            .iter()
            .position(|&byte| byte == b'@')
        else {
            return false;
        };
        self.offset += next + 1;
        true
    }

    pub(super) fn record(&mut self) -> ScanResult<Record<'a>> {
        let kind = self.record_type()?;
        self.record_after_type(kind)
    }

    pub(super) fn record_type(&mut self) -> ScanResult<RecordType<'a>> {
        let kind = self.identifier(b"{(", "BIB record type")?;
        Ok(if kind.bytes.eq_ignore_ascii_case(b"comment") {
            RecordType::Comment
        } else if kind.bytes.eq_ignore_ascii_case(b"string") {
            RecordType::String
        } else if kind.bytes.eq_ignore_ascii_case(b"preamble") {
            RecordType::Preamble
        } else {
            RecordType::Entry(kind)
        })
    }

    pub(super) fn record_after_type(&mut self, kind: RecordType<'a>) -> ScanResult<Record<'a>> {
        Ok(match kind {
            RecordType::Comment => Record::Comment,
            RecordType::String => Record::String(self.open_record()?),
            RecordType::Preamble => Record::Preamble(self.open_record()?),
            RecordType::Entry(kind) => Record::Entry {
                kind,
                close: self.open_record()?,
            },
        })
    }

    pub(super) fn recover_line_record(
        &mut self,
        start: usize,
        replay_bytes: &mut usize,
    ) -> ScanResult<()> {
        // A malformed delimited value may have consumed the rest of the file.
        let mut line_start = false;
        for (relative, &byte) in self.bytes[start..self.offset].iter().enumerate() {
            if line_start && byte == b'@' {
                let position = start + relative;
                let replay = self.offset - position;
                if replay > *replay_bytes {
                    return Err(Failure::limit(
                        self.location(position, position + 1),
                        "bibliography index recovery limit exceeded",
                    ));
                }
                *replay_bytes -= replay;
                self.offset = position;
                break;
            }
            line_start = matches!(byte, b'\r' | b'\n') || (line_start && horizontal_space(byte));
        }
        Ok(())
    }

    pub(super) fn identifier(&mut self, delimiters: &[u8], kind: &str) -> ScanResult<Token<'a>> {
        self.skip_white();
        let start = self.offset;
        if !self
            .peek()
            .is_some_and(|byte| identifier_byte(byte) && !byte.is_ascii_digit())
        {
            return Err(self.error(format!("expected {kind}")));
        }
        self.advance_while(identifier_byte);
        if self
            .peek()
            .is_some_and(|byte| !white(byte) && !delimiters.contains(&byte))
        {
            return Err(self.error(format!("unexpected byte after {kind}")));
        }
        Ok(self.token(start, self.offset))
    }

    fn open_record(&mut self) -> ScanResult<u8> {
        self.skip_white();
        let close = match self.peek() {
            Some(b'{') => b'}',
            Some(b'(') => b')',
            _ => return Err(self.error("expected '{' or '(' after BIB record type")),
        };
        self.offset += 1;
        Ok(close)
    }

    pub(super) fn close_record(&mut self, close: u8) -> ScanResult<()> {
        self.expect(close, "expected closing delimiter in BIB command")
    }

    pub(super) fn equals(&mut self) -> ScanResult<()> {
        self.expect(b'=', "expected '=' before BIB value")
    }

    pub(super) fn key(&mut self, close: u8) -> ScanResult<Token<'a>> {
        self.skip_white();
        if self.peek().is_none() {
            return Err(self.error("expected BIB entry key"));
        }
        let start = self.offset;
        // A parenthesized entry can contain ')' in its key. A comma or
        // whitespace separates that key from the remaining entry.
        self.advance_while(|byte| !white(byte) && byte != b',' && (close != b'}' || byte != b'}'));
        Ok(self.token(start, self.offset))
    }

    pub(super) fn entry_body_starts(&mut self, close: u8) -> bool {
        self.skip_white();
        self.peek()
            .is_some_and(|byte| byte == b',' || byte == close)
    }

    pub(super) fn next_field(&mut self, close: u8) -> ScanResult<Option<Token<'a>>> {
        self.skip_white();
        if self.consume(close) {
            return Ok(None);
        }
        self.expect(b',', "expected ',' or closing delimiter in BIB entry")?;
        self.skip_white();
        if self.consume(close) {
            return Ok(None);
        }
        let field = self.identifier(b"=", "BIB field name")?;
        self.equals()?;
        Ok(Some(field))
    }

    pub(super) fn value_atoms(
        &mut self,
        close: u8,
        mut consume: impl FnMut(Atom<'a>) -> ScanResult<()>,
    ) -> ScanResult<()> {
        loop {
            consume(self.atom(close)?)?;
            if !self.another_atom()? {
                return Ok(());
            }
        }
    }

    fn atom(&mut self, close: u8) -> ScanResult<Atom<'a>> {
        self.skip_white();
        let start = self.offset;
        match self.peek() {
            Some(b'{') => self.delimited(b'}').map(Atom::Text),
            Some(b'"') => self.delimited(b'"').map(Atom::Text),
            Some(byte) if byte.is_ascii_digit() => {
                self.advance_while(|byte| byte.is_ascii_digit());
                Ok(Atom::Text(self.token(start, self.offset)))
            }
            Some(_) => self
                .identifier(&[b',', close, b'#'], "BIB value part")
                .map(Atom::Macro),
            None => Err(self.error("expected BIB value")),
        }
    }

    fn another_atom(&mut self) -> ScanResult<bool> {
        self.skip_white();
        if self.peek().is_none() {
            return Err(self.error("unexpected end of BIB file after value"));
        }
        Ok(self.consume(b'#'))
    }

    fn delimited(&mut self, close: u8) -> ScanResult<Token<'a>> {
        self.offset += 1;
        let start = self.offset;
        let mut depth = 0;
        while let Some(byte) = self.peek() {
            if depth == 0 && byte == close {
                let text = self.token(start, self.offset);
                self.offset += 1;
                return Ok(text);
            }
            match byte {
                b'{' => depth += 1,
                b'}' if depth == 0 => {
                    return Err(self
                        .error("unbalanced braces in quoted BIB value")
                        .classic("Unbalanced braces"));
                }
                b'}' => depth -= 1,
                _ => {}
            }
            self.offset += 1;
        }
        Err(self.error("unexpected end of BIB file in delimited value"))
    }

    pub(super) fn location(&self, start: usize, end: usize) -> Location {
        Location {
            path: Arc::clone(self.path),
            span: Span { start, end },
        }
    }

    fn token(&self, start: usize, end: usize) -> Token<'a> {
        Token {
            bytes: &self.bytes[start..end],
            location: self.location(start, end),
        }
    }

    fn error(&self, message: impl Into<String>) -> Failure {
        let end = (self.offset + 1).min(self.bytes.len());
        Failure::syntax(self.location(self.offset, end), message)
    }

    fn expect(&mut self, byte: u8, message: &str) -> ScanResult<()> {
        self.skip_white();
        if self.consume(byte) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.offset).copied()
    }

    fn skip_white(&mut self) {
        self.advance_while(white);
    }

    fn advance_while(&mut self, predicate: impl Fn(u8) -> bool) {
        while self.peek().is_some_and(&predicate) {
            self.offset += 1;
        }
    }
}

pub(super) fn white(byte: u8) -> bool {
    horizontal_space(byte) || matches!(byte, b'\r' | b'\n')
}

fn identifier_byte(byte: u8) -> bool {
    byte > b' '
        && !matches!(
            byte,
            b'"' | b'#' | b'%' | b'\'' | b'(' | b')' | b',' | b'=' | b'{' | b'}'
        )
}
