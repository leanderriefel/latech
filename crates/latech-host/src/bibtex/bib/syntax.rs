use super::super::{Failure, InputFile, Location, ScanResult, horizontal_space};

pub(super) struct Scanner<'a> {
    input: &'a InputFile,
    offset: usize,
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
        Self { input, offset: 0 }
    }

    pub(super) fn next_record(&mut self) -> bool {
        let Some(next) = self.input.bytes[self.offset..]
            .iter()
            .position(|&byte| byte == b'@')
        else {
            return false;
        };
        self.offset += next + 1;
        true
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

    pub(super) fn open_record(&mut self) -> ScanResult<u8> {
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

    pub(super) fn atom(&mut self, close: u8) -> ScanResult<Atom<'a>> {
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

    pub(super) fn another_atom(&mut self) -> ScanResult<bool> {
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

    fn token(&self, start: usize, end: usize) -> Token<'a> {
        Token {
            bytes: &self.input.bytes[start..end],
            location: self.input.location(start, end),
        }
    }

    fn error(&self, message: impl Into<String>) -> Failure {
        let end = (self.offset + 1).min(self.input.bytes.len());
        Failure::syntax(self.input.location(self.offset, end), message)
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
        self.input.bytes.get(self.offset).copied()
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
