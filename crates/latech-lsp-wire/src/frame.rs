use std::fmt;
use std::io::{self, BufReader, Read, Write};

/// Fixed stack bound, independent of caller configuration.
pub const MAX_HEADER_LINE: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameLimits {
    /// Counts ASCII header bytes including every CRLF and final blank line.
    pub max_header_bytes: usize,
    /// Includes the terminating CRLF; must not exceed MAX_HEADER_LINE.
    pub max_header_line_bytes: usize,
    pub max_headers: usize,
    pub max_body_bytes: usize,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            max_header_bytes: 32 * 1024,
            max_header_line_bytes: MAX_HEADER_LINE,
            max_headers: 64,
            max_body_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameErrorKind {
    Io(io::ErrorKind),
    InvalidLimit,
    HeaderLimit,
    LineLimit,
    HeaderCount,
    InvalidHeader,
    MissingLength,
    DuplicateLength,
    InvalidLength,
    BodyLimit,
    DuplicateContentType,
    UnsupportedContentType,
    UnsupportedCharset,
    TruncatedHeader,
    TruncatedBody,
    AllocationFailed,
    Terminated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameError {
    pub kind: FrameErrorKind,
}

impl FrameError {
    fn new(kind: FrameErrorKind) -> Self {
        Self { kind }
    }
}
impl fmt::Display for FrameError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "LSP framing failure: {:?}", self.kind)
    }
}
impl std::error::Error for FrameError {}
impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        Self::new(FrameErrorKind::Io(error.kind()))
    }
}

/// A fixed 8 KiB read-ahead buffer plus an 8 KiB stack header line. No header
/// grows a heap buffer. Body allocation happens only after all headers validate.
pub struct FrameReader<R> {
    reader: BufReader<R>,
    limits: FrameLimits,
    terminated: bool,
}

impl<R: Read> FrameReader<R> {
    pub fn new(reader: R, limits: FrameLimits) -> Result<Self, FrameError> {
        if limits.max_header_line_bytes > MAX_HEADER_LINE
            || limits.max_header_line_bytes < 2
            || limits.max_header_bytes < 2
        {
            return Err(FrameError::new(FrameErrorKind::InvalidLimit));
        }
        Ok(Self {
            reader: BufReader::with_capacity(8192, reader),
            limits,
            terminated: false,
        })
    }

    /// None is clean EOF before any header byte. Any other EOF is truncation.
    /// A framing failure poisons this reader; resynchronization is not attempted.
    pub fn read_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.terminated {
            return Err(FrameError::new(FrameErrorKind::Terminated));
        }
        let result = self.read_one();
        if result.is_err() || matches!(result, Ok(None)) {
            self.terminated = true;
        }
        result
    }

    fn byte(&mut self) -> Result<Option<u8>, FrameError> {
        let mut byte = [0];
        loop {
            match self.reader.read(&mut byte) {
                Ok(0) => return Ok(None),
                Ok(_) => return Ok(Some(byte[0])),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn read_one(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        let mut line = [0u8; MAX_HEADER_LINE];
        let mut total = 0usize;
        let mut count = 0usize;
        let mut length = None;
        let mut content_type = false;
        loop {
            let mut used = 0usize;
            loop {
                if total >= self.limits.max_header_bytes {
                    return Err(FrameError::new(FrameErrorKind::HeaderLimit));
                }
                if used >= self.limits.max_header_line_bytes {
                    return Err(FrameError::new(FrameErrorKind::LineLimit));
                }
                let Some(byte) = self.byte()? else {
                    return if total == 0 {
                        Ok(None)
                    } else {
                        Err(FrameError::new(FrameErrorKind::TruncatedHeader))
                    };
                };
                line[used] = byte;
                used += 1;
                total += 1;
                if byte == b'\n' {
                    if used < 2 || line[used - 2] != b'\r' {
                        return Err(FrameError::new(FrameErrorKind::InvalidHeader));
                    }
                    break;
                }
                if byte != b'\r' && byte != b'\t' && !(0x20..=0x7e).contains(&byte) {
                    return Err(FrameError::new(FrameErrorKind::InvalidHeader));
                }
                if used >= 2 && line[used - 2] == b'\r' {
                    return Err(FrameError::new(FrameErrorKind::InvalidHeader));
                }
            }
            if used == 2 {
                break;
            }
            if count >= self.limits.max_headers {
                return Err(FrameError::new(FrameErrorKind::HeaderCount));
            }
            count += 1;
            let text = std::str::from_utf8(&line[..used - 2])
                .map_err(|_| FrameError::new(FrameErrorKind::InvalidHeader))?;
            let Some((name, value)) = text.split_once(':') else {
                return Err(FrameError::new(FrameErrorKind::InvalidHeader));
            };
            if name.is_empty() || !name.bytes().all(token) {
                return Err(FrameError::new(FrameErrorKind::InvalidHeader));
            }
            let value = value.trim_matches([' ', '\t']);
            if name.eq_ignore_ascii_case("Content-Length") {
                if length.is_some() {
                    return Err(FrameError::new(FrameErrorKind::DuplicateLength));
                }
                if value.is_empty() {
                    return Err(FrameError::new(FrameErrorKind::InvalidLength));
                }
                let mut number = 0usize;
                for digit in value.bytes() {
                    if !digit.is_ascii_digit() {
                        return Err(FrameError::new(FrameErrorKind::InvalidLength));
                    }
                    number = number
                        .checked_mul(10)
                        .and_then(|number| number.checked_add(usize::from(digit - b'0')))
                        .ok_or_else(|| FrameError::new(FrameErrorKind::InvalidLength))?;
                }
                if number > self.limits.max_body_bytes {
                    return Err(FrameError::new(FrameErrorKind::BodyLimit));
                }
                length = Some(number);
            } else if name.eq_ignore_ascii_case("Content-Type") {
                if content_type {
                    return Err(FrameError::new(FrameErrorKind::DuplicateContentType));
                }
                content_type = true;
                check_content_type(value)?;
            }
        }
        let length = length.ok_or_else(|| FrameError::new(FrameErrorKind::MissingLength))?;
        let mut body = Vec::new();
        body.try_reserve_exact(length)
            .map_err(|_| FrameError::new(FrameErrorKind::AllocationFailed))?;
        body.resize(length, 0);
        let mut used = 0;
        while used < length {
            match self.reader.read(&mut body[used..]) {
                Ok(0) => return Err(FrameError::new(FrameErrorKind::TruncatedBody)),
                Ok(count) => used += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Some(body))
    }
}

fn token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

fn check_content_type(text: &str) -> Result<(), FrameError> {
    let mut parts = text.split(';');
    let media = parts.next().unwrap_or("").trim();
    if !media.eq_ignore_ascii_case("application/vscode-jsonrpc")
        && !media.eq_ignore_ascii_case("application/json")
    {
        return Err(FrameError::new(FrameErrorKind::UnsupportedContentType));
    }
    let mut charset = false;
    for part in parts {
        let Some((name, value)) = part.trim().split_once('=') else {
            return Err(FrameError::new(FrameErrorKind::UnsupportedContentType));
        };
        if !name.trim().eq_ignore_ascii_case("charset") || charset {
            return Err(FrameError::new(FrameErrorKind::UnsupportedContentType));
        }
        charset = true;
        let value = value.trim();
        let value = if value.starts_with('"') && value.ends_with('"') && value.len() >= 2 {
            &value[1..value.len() - 1]
        } else {
            value
        };
        if !value.eq_ignore_ascii_case("utf-8") && !value.eq_ignore_ascii_case("utf8") {
            return Err(FrameError::new(FrameErrorKind::UnsupportedCharset));
        }
    }
    Ok(())
}

/// A single owner must serialize all writes. Transport provides that owner in
/// its writer thread. Other stdout writers/logging are outside its guarantees.
pub struct FrameWriter<W> {
    writer: W,
    max_body_bytes: usize,
    terminated: bool,
}

impl<W: Write> FrameWriter<W> {
    pub fn new(writer: W, max_body_bytes: usize) -> Self {
        Self {
            writer,
            max_body_bytes,
            terminated: false,
        }
    }
    /// Writes raw framing bytes; use `prepare`/transport for validated JSON bodies.
    pub fn write_frame(&mut self, body: &[u8]) -> Result<(), FrameError> {
        if self.terminated {
            return Err(FrameError::new(FrameErrorKind::Terminated));
        }
        if body.len() > self.max_body_bytes {
            return Err(FrameError::new(FrameErrorKind::BodyLimit));
        }
        let result = (|| -> io::Result<()> {
            write!(self.writer, "Content-Length: {}\r\n\r\n", body.len())?;
            self.writer.write_all(body)?;
            self.writer.flush()
        })();
        if result.is_err() {
            self.terminated = true;
        }
        result.map_err(Into::into)
    }
}
