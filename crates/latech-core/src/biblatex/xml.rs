//! Bounded XML reader for BibLaTeX control files.

const MAX_DEPTH: usize = 128;
const MAX_NODES: usize = 200_000;

#[derive(Debug)]
pub(super) struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Node>,
    pub start: usize,
    pub end: usize,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn local(&self) -> &str {
        local_name(&self.name)
    }

    pub fn child(&self, local: &str) -> Option<&Node> {
        self.children.iter().find(|node| node.local() == local)
    }

    pub fn children_named<'a>(&'a self, local: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children
            .iter()
            .filter(move |node| node.local() == local)
    }
}

pub(super) fn local_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

#[derive(Debug)]
pub(super) struct Error {
    pub start: usize,
    pub end: usize,
    pub message: String,
}

pub(super) fn parse(bytes: &[u8], label: &str) -> Result<Node, Error> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|error| Error {
        start: error.valid_up_to(),
        end: (error.valid_up_to() + 1).min(bytes.len()),
        message: format!("{label} is not UTF-8 XML"),
    })?;
    let mut parser = Parser {
        bytes,
        text,
        offset: 0,
        nodes: 0,
    };
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    while parser.offset < bytes.len() {
        if parser.peek() == Some(b'<') {
            if parser.starts(b"<!--") {
                parser.comment()?;
            } else if parser.starts(b"<?") {
                parser.processing_instruction()?;
            } else if parser.starts(b"<![CDATA[") && !stack.is_empty() {
                parser.cdata(&mut stack)?;
            } else if parser.starts(b"<!") {
                parser.declaration()?;
            } else if parser.starts(b"</") {
                parser.close_tag(&mut stack, &mut root)?;
            } else {
                parser.open_tag(&mut stack, &mut root)?;
            }
        } else {
            let start = parser.offset;
            let end = parser.find(b'<').unwrap_or(bytes.len());
            let raw = &text[start..end];
            parser.offset = end;
            let decoded = decode_entities(raw, start)?;
            if !decoded.trim().is_empty() && stack.is_empty() {
                return Err(Error {
                    start,
                    end,
                    message: "text outside the XML root element".into(),
                });
            }
            if let Some(node) = stack.last_mut() {
                node.text.push_str(&decoded);
            }
        }
    }
    if let Some(node) = stack.last() {
        return Err(Error {
            start: node.start,
            end: bytes.len(),
            message: format!("unclosed XML element {}", node.name),
        });
    }
    root.ok_or_else(|| Error {
        start: 0,
        end: bytes.len().min(1),
        message: "XML document has no root element".into(),
    })
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    offset: usize,
    nodes: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.offset).copied()
    }

    fn starts(&self, pattern: &[u8]) -> bool {
        self.bytes[self.offset..].starts_with(pattern)
    }

    fn find(&self, byte: u8) -> Option<usize> {
        self.bytes[self.offset..]
            .iter()
            .position(|&candidate| candidate == byte)
            .map(|relative| self.offset + relative)
    }

    fn skip_space(&mut self) {
        while self
            .peek()
            .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.offset += 1;
        }
    }

    fn error(&self, message: impl Into<String>) -> Error {
        Error {
            start: self.offset.min(self.bytes.len()),
            end: (self.offset + 1).min(self.bytes.len()),
            message: message.into(),
        }
    }

    fn comment(&mut self) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 4;
        let Some(end) = self.text[self.offset..].find("-->") else {
            return Err(Error {
                start,
                end: self.bytes.len(),
                message: "unclosed XML comment".into(),
            });
        };
        self.offset += end + 3;
        Ok(())
    }

    fn processing_instruction(&mut self) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 2;
        let Some(end) = self.text[self.offset..].find("?>") else {
            return Err(Error {
                start,
                end: self.bytes.len(),
                message: "unclosed XML processing instruction".into(),
            });
        };
        self.offset += end + 2;
        Ok(())
    }

    fn declaration(&mut self) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 2;
        let Some(end) = self.text[self.offset..].find('>') else {
            return Err(Error {
                start,
                end: self.bytes.len(),
                message: "unclosed XML declaration".into(),
            });
        };
        self.offset += end + 1;
        Ok(())
    }

    fn cdata(&mut self, stack: &mut [Node]) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 9;
        let Some(end) = self.text[self.offset..].find("]]>") else {
            return Err(Error {
                start,
                end: self.bytes.len(),
                message: "unclosed XML CDATA section".into(),
            });
        };
        let value = &self.text[self.offset..self.offset + end];
        if let Some(node) = stack.last_mut() {
            node.text.push_str(value);
        }
        self.offset += end + 3;
        Ok(())
    }

    fn name(&mut self) -> Result<String, Error> {
        let start = self.offset;
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'=') {
                break;
            }
            self.offset += 1;
        }
        if self.offset == start {
            return Err(self.error("expected XML name"));
        }
        Ok(self.text[start..self.offset].to_owned())
    }

    fn open_tag(&mut self, stack: &mut Vec<Node>, root: &mut Option<Node>) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 1;
        let name = self.name()?;
        let mut attrs = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                Some(b'/') => {
                    self.offset += 1;
                    self.expect(b'>')?;
                    let node = self.node(name, attrs, start, self.offset)?;
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_some() {
                        return Err(Error {
                            start,
                            end: self.offset,
                            message: "multiple XML root elements".into(),
                        });
                    } else {
                        *root = Some(node);
                    }
                    return Ok(());
                }
                Some(b'>') => {
                    self.offset += 1;
                    if stack.len() >= MAX_DEPTH {
                        return Err(Error {
                            start,
                            end: self.offset,
                            message: "XML nesting depth exceeded".into(),
                        });
                    }
                    let node = self.node(name, attrs, start, self.offset)?;
                    stack.push(node);
                    return Ok(());
                }
                None => return Err(self.error("unclosed XML start tag")),
                _ => {
                    let key = self.name()?;
                    self.skip_space();
                    self.expect(b'=')?;
                    self.skip_space();
                    let quote = match self.peek() {
                        Some(b @ (b'"' | b'\'')) => {
                            self.offset += 1;
                            b
                        }
                        _ => return Err(self.error("XML attribute value must be quoted")),
                    };
                    let value_start = self.offset;
                    while let Some(byte) = self.peek() {
                        if byte == quote {
                            break;
                        }
                        self.offset += 1;
                    }
                    if self.peek() != Some(quote) {
                        return Err(self.error("unclosed XML attribute value"));
                    }
                    let raw = &self.text[value_start..self.offset];
                    self.offset += 1;
                    let value = decode_entities(raw, value_start)?;
                    if attrs.len() >= 256 {
                        return Err(Error {
                            start: value_start,
                            end: self.offset,
                            message: "too many XML attributes".into(),
                        });
                    }
                    attrs.push((key, value));
                }
            }
        }
    }

    fn node(
        &mut self,
        name: String,
        attrs: Vec<(String, String)>,
        start: usize,
        end: usize,
    ) -> Result<Node, Error> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(Error {
                start,
                end,
                message: "XML node limit exceeded".into(),
            });
        }
        Ok(Node {
            name,
            attrs,
            text: String::new(),
            children: Vec::new(),
            start,
            end,
        })
    }

    fn close_tag(&mut self, stack: &mut Vec<Node>, root: &mut Option<Node>) -> Result<(), Error> {
        let start = self.offset;
        self.offset += 2;
        let name = self.name()?;
        self.skip_space();
        self.expect(b'>')?;
        let Some(mut node) = stack.pop() else {
            return Err(Error {
                start,
                end: self.offset,
                message: format!("unexpected closing XML tag {name}"),
            });
        };
        if node.name != name {
            return Err(Error {
                start,
                end: self.offset,
                message: format!("mismatched XML tags {} and {name}", node.name),
            });
        }
        node.end = self.offset;
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        } else if root.is_some() {
            return Err(Error {
                start,
                end: self.offset,
                message: "multiple XML root elements".into(),
            });
        } else {
            *root = Some(node);
        }
        Ok(())
    }

    fn expect(&mut self, byte: u8) -> Result<(), Error> {
        if self.peek() == Some(byte) {
            self.offset += 1;
            Ok(())
        } else {
            Err(self.error(format!("expected XML character {:?}", byte as char)))
        }
    }
}

fn decode_entities(raw: &str, base: usize) -> Result<String, Error> {
    if !raw.contains('&') {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    let mut consumed = 0;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        consumed += index;
        let after = &rest[index + 1..];
        let Some(end) = after.find(';') else {
            return Err(Error {
                start: base + consumed,
                end: base + consumed + 1,
                message: "unterminated XML entity".into(),
            });
        };
        let entity = &after[..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            value if value.starts_with("#x") || value.starts_with("#X") => {
                let code = u32::from_str_radix(&value[2..], 16).map_err(|_| Error {
                    start: base + consumed,
                    end: base + consumed + end + 2,
                    message: "invalid hexadecimal XML character reference".into(),
                })?;
                let ch = char::from_u32(code).ok_or_else(|| Error {
                    start: base + consumed,
                    end: base + consumed + end + 2,
                    message: "invalid Unicode XML character reference".into(),
                })?;
                out.push(ch);
            }
            value if value.starts_with('#') => {
                let code = value[1..].parse::<u32>().map_err(|_| Error {
                    start: base + consumed,
                    end: base + consumed + end + 2,
                    message: "invalid decimal XML character reference".into(),
                })?;
                let ch = char::from_u32(code).ok_or_else(|| Error {
                    start: base + consumed,
                    end: base + consumed + end + 2,
                    message: "invalid Unicode XML character reference".into(),
                })?;
                out.push(ch);
            }
            other => {
                return Err(Error {
                    start: base + consumed,
                    end: base + consumed + end + 2,
                    message: format!("unknown XML entity &{other};"),
                });
            }
        }
        let skip = end + 2;
        consumed += skip;
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
