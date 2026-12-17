use super::super::{Failure, InputFile, Location, ScanResult};

const MAX_STYLE_TOKENS: usize = 500_000;
const MAX_BLOCK_DEPTH: usize = 128;

pub(super) struct Parser<'a> {
    input: &'a InputFile,
    offset: usize,
    tokens: usize,
}

pub(super) struct Token<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) location: Location,
}

pub(super) enum Command<'a> {
    Entry {
        fields: Vec<Token<'a>>,
        integers: Vec<Token<'a>>,
        strings: Vec<Token<'a>>,
    },
    Function(Token<'a>, Vec<Expression<'a>>),
    Integers(Vec<Token<'a>>),
    Strings(Vec<Token<'a>>),
    Macro(Token<'a>, Token<'a>),
    Read,
    Execute(Token<'a>),
    Iterate(Token<'a>),
    Reverse(Token<'a>),
    Sort,
}

pub(super) struct Expression<'a> {
    pub(super) kind: ExpressionKind<'a>,
    pub(super) location: Location,
}

pub(super) enum ExpressionKind<'a> {
    Call(&'a [u8]),
    Reference(&'a [u8]),
    Integer(i32),
    String(&'a [u8]),
    Block(Vec<Expression<'a>>),
}

impl<'a> Parser<'a> {
    pub(super) fn new(input: &'a InputFile) -> Self {
        Self {
            input,
            offset: 0,
            tokens: 0,
        }
    }

    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    pub(super) fn command(&mut self) -> ScanResult<Option<(Command<'a>, Location)>> {
        self.skip();
        if self.peek().is_none() {
            return Ok(None);
        }
        let name = self.name()?;
        let command = match name.bytes.to_ascii_lowercase().as_slice() {
            b"entry" => Command::Entry {
                fields: self.names()?,
                integers: self.names()?,
                strings: self.names()?,
            },
            b"function" => {
                let name = self.one_name()?;
                Command::Function(name, self.block(0)?)
            }
            b"integers" => Command::Integers(self.names()?),
            b"strings" => Command::Strings(self.names()?),
            b"macro" => {
                let name = self.one_name()?;
                self.open()?;
                self.skip();
                let text = self.string()?;
                self.close()?;
                Command::Macro(name, text)
            }
            b"read" => Command::Read,
            b"execute" => Command::Execute(self.one_name()?),
            b"iterate" => Command::Iterate(self.one_name()?),
            b"reverse" => Command::Reverse(self.one_name()?),
            b"sort" => Command::Sort,
            _ => {
                const MAX_DIAGNOSTIC_NAME_BYTES: usize = 512;
                let prefix = &name.bytes[..name.bytes.len().min(MAX_DIAGNOSTIC_NAME_BYTES)];
                let shown = super::super::show(prefix);
                let message = if prefix.len() == name.bytes.len() {
                    format!("unknown BST command {shown:?}")
                } else {
                    format!(
                        "unknown BST command beginning with {shown:?} ({} bytes)",
                        name.bytes.len()
                    )
                };
                return Err(Failure::syntax(name.location, message));
            }
        };
        Ok(Some((command, name.location)))
    }

    fn names(&mut self) -> ScanResult<Vec<Token<'a>>> {
        self.open()?;
        let mut names = Vec::new();
        loop {
            self.skip();
            if self.consume(b'}') {
                return Ok(names);
            }
            names.push(self.name()?);
        }
    }

    fn one_name(&mut self) -> ScanResult<Token<'a>> {
        self.open()?;
        let name = self.name()?;
        self.close()?;
        Ok(name)
    }

    fn block(&mut self, depth: usize) -> ScanResult<Vec<Expression<'a>>> {
        if depth == MAX_BLOCK_DEPTH {
            return Err(Failure::limit(
                self.here(),
                "BST function nesting limit exceeded",
            ));
        }
        self.open()?;
        let mut expressions = Vec::new();
        loop {
            self.skip();
            if self.consume(b'}') {
                return Ok(expressions);
            }
            let start = self.offset;
            let kind = match self.peek() {
                Some(b'{') => ExpressionKind::Block(self.block(depth + 1)?),
                Some(b'"') => ExpressionKind::String(self.string()?.bytes),
                Some(b'#') => ExpressionKind::Integer(self.integer()?),
                Some(b'\'') => {
                    self.bump()?;
                    self.offset += 1;
                    ExpressionKind::Reference(self.function_name()?)
                }
                Some(_) => ExpressionKind::Call(self.function_name()?),
                None => return Err(self.error("unexpected end of BST file in function")),
            };
            expressions.push(Expression {
                kind,
                location: self.input.location(start, self.offset),
            });
        }
    }

    fn integer(&mut self) -> ScanResult<i32> {
        self.bump()?;
        self.offset += 1;
        let negative = self.consume(b'-');
        let mut value = 0i32;
        let start = self.offset;
        while let Some(digit @ b'0'..=b'9') = self.peek() {
            value = value.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
            self.offset += 1;
        }
        if self.offset == start || !self.literal_delimiter() {
            return Err(self.error("invalid BST integer literal"));
        }
        Ok(if negative {
            value.wrapping_neg()
        } else {
            value
        })
    }

    fn string(&mut self) -> ScanResult<Token<'a>> {
        self.bump()?;
        if !self.consume(b'"') {
            return Err(self.error("expected quoted BST string"));
        }
        let start = self.offset;
        while let Some(byte) = self.peek() {
            if byte == b'"' {
                let end = self.offset;
                self.offset += 1;
                if !self.literal_delimiter() {
                    return Err(self.error("unexpected byte after BST string literal"));
                }
                return Ok(self.token(start, end));
            }
            if matches!(byte, b'\r' | b'\n') {
                break;
            }
            self.offset += 1;
        }
        Err(self.error("unterminated BST string literal"))
    }

    fn name(&mut self) -> ScanResult<Token<'a>> {
        self.skip();
        self.name_at_cursor()
    }

    fn function_name(&mut self) -> ScanResult<&'a [u8]> {
        self.bump()?;
        let start = self.offset;
        while !self.literal_delimiter() {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error("expected BST function name"));
        }
        Ok(&self.input.bytes[start..self.offset])
    }

    fn name_at_cursor(&mut self) -> ScanResult<Token<'a>> {
        self.bump()?;
        let start = self.offset;
        while self.peek().is_some_and(identifier_byte) {
            self.offset += 1;
        }
        if start == self.offset || self.input.bytes[start].is_ascii_digit() {
            return Err(self.error("expected BST identifier"));
        }
        Ok(self.token(start, self.offset))
    }

    fn token(&self, start: usize, end: usize) -> Token<'a> {
        Token {
            bytes: &self.input.bytes[start..end],
            location: self.input.location(start, end),
        }
    }

    fn open(&mut self) -> ScanResult<()> {
        self.skip();
        self.bump()?;
        if self.consume(b'{') {
            Ok(())
        } else {
            Err(self.error("expected '{' in BST command"))
        }
    }

    fn close(&mut self) -> ScanResult<()> {
        self.skip();
        if self.consume(b'}') {
            Ok(())
        } else {
            Err(self.error("expected '}' in BST command"))
        }
    }

    fn bump(&mut self) -> ScanResult<()> {
        if self.tokens == MAX_STYLE_TOKENS {
            return Err(Failure::limit(self.here(), "BST token limit exceeded"));
        }
        self.tokens += 1;
        Ok(())
    }

    fn skip(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => self.offset += 1,
                b'%' => {
                    while self
                        .peek()
                        .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
                    {
                        self.offset += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn literal_delimiter(&self) -> bool {
        self.peek()
            .is_none_or(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'%' | b'}'))
    }

    fn peek(&self) -> Option<u8> {
        self.input.bytes.get(self.offset).copied()
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn error(&self, message: impl Into<String>) -> Failure {
        Failure::syntax(self.here(), message)
    }

    fn here(&self) -> Location {
        self.input
            .location(self.offset, (self.offset + 1).min(self.input.bytes.len()))
    }
}

fn identifier_byte(byte: u8) -> bool {
    byte > b' '
        && !matches!(
            byte,
            b'"' | b'#' | b'%' | b'\'' | b'(' | b')' | b',' | b'=' | b'{' | b'}'
        )
}
