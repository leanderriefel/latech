//! URI spelling and local-path rules used by the editor and compile commands.

use std::{
    fmt, fs,
    net::Ipv6Addr,
    path::{Path, PathBuf},
    str::FromStr,
};

use latech_json::Value;

use crate::json::ToJson;

/// An owned, validated URI reference. Identity preserves the client's spelling.
/// Relative references remain accepted, as they were by the previous URI type;
/// converting a file URI to a local path applies additional checks below.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Uri(String);

impl Uri {
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn from_string(raw: String) -> Result<Self, UriError> {
        parts(&raw)?;
        Ok(Self(raw))
    }
}

impl FromStr for Uri {
    type Err = UriError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        parts(raw)?;
        Ok(Self(raw.to_owned()))
    }
}

impl ToJson for Uri {
    fn to_json(&self) -> Value {
        Value::String(self.0.clone())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UriErrorKind {
    TooLong,
    Scheme,
    Character,
    Escape,
    Authority,
    IpLiteral,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UriError {
    kind: UriErrorKind,
    offset: usize,
}

impl UriError {
    const fn new(kind: UriErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}

impl fmt::Display for UriError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self.kind {
            UriErrorKind::TooLong => "URI is too long",
            UriErrorKind::Scheme => "invalid URI scheme",
            UriErrorKind::Character => "invalid URI character",
            UriErrorKind::Escape => "invalid URI percent escape",
            UriErrorKind::Authority => "invalid URI authority",
            UriErrorKind::IpLiteral => "invalid URI IP literal",
        };
        write!(out, "{message} at byte {}", self.offset)
    }
}

impl std::error::Error for UriError {}

struct Parts<'a> {
    scheme: Option<&'a str>,
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn parts(raw: &str) -> Result<Parts<'_>, UriError> {
    // The previous parser bounded URI lengths to a signed 32-bit byte count.
    if raw.len() > i32::MAX as usize {
        return Err(UriError::new(UriErrorKind::TooLong, 0));
    }
    let (before_fragment, fragment) = match raw.split_once('#') {
        Some((head, fragment)) => (head, Some(fragment)),
        None => (raw, None),
    };
    let (hierarchy, query) = match before_fragment.split_once('?') {
        Some((head, query)) => (head, Some(query)),
        None => (before_fragment, None),
    };

    // A colon in the first path segment denotes a scheme. Relative first
    // segments cannot contain a colon, even when that prefix is not a scheme.
    let first_slash = hierarchy.find('/').unwrap_or(hierarchy.len());
    let scheme_end = hierarchy.find(':').filter(|end| *end < first_slash);
    let (scheme, rest, rest_offset) = if let Some(end) = scheme_end {
        let scheme = &hierarchy[..end];
        if !scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            || !scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        {
            return Err(UriError::new(UriErrorKind::Scheme, 0));
        }
        (Some(scheme), &hierarchy[end + 1..], end + 1)
    } else {
        (None, hierarchy, 0)
    };

    let (authority, path, path_offset) = if let Some(without_slashes) = rest.strip_prefix("//") {
        let end = without_slashes.find('/').unwrap_or(without_slashes.len());
        let authority = &without_slashes[..end];
        validate_authority(authority, rest_offset + 2)?;
        (
            Some(authority),
            &without_slashes[end..],
            rest_offset + 2 + end,
        )
    } else {
        (None, rest, rest_offset)
    };
    validate_component(path, path_offset, |byte| pchar(byte) || byte == b'/')?;
    if let Some(query) = query {
        validate_component(query, hierarchy.len() + 1, |byte| {
            pchar(byte) || matches!(byte, b'/' | b'?')
        })?;
    }
    if let Some(fragment) = fragment {
        validate_component(fragment, before_fragment.len() + 1, |byte| {
            pchar(byte) || matches!(byte, b'/' | b'?')
        })?;
    }
    Ok(Parts {
        scheme,
        authority,
        path,
        query,
        fragment,
    })
}

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn sub_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
    )
}

fn pchar(byte: u8) -> bool {
    unreserved(byte) || sub_delimiter(byte) || matches!(byte, b':' | b'@')
}

fn validate_component(
    text: &str,
    offset: usize,
    allowed: impl Fn(u8) -> bool,
) -> Result<(), UriError> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if byte == b'%' {
            if !bytes.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                || !bytes.get(at + 2).is_some_and(u8::is_ascii_hexdigit)
            {
                return Err(UriError::new(UriErrorKind::Escape, offset + at));
            }
            at += 3;
        } else if allowed(byte) {
            at += 1;
        } else {
            return Err(UriError::new(UriErrorKind::Character, offset + at));
        }
    }
    Ok(())
}

fn validate_authority(authority: &str, offset: usize) -> Result<(), UriError> {
    let (host_port, host_offset) = if let Some(at) = authority.find('@') {
        validate_component(&authority[..at], offset, |byte| {
            unreserved(byte) || sub_delimiter(byte) || byte == b':'
        })?;
        (&authority[at + 1..], offset + at + 1)
    } else {
        (authority, offset)
    };
    let port = if let Some(literal) = host_port.strip_prefix('[') {
        let Some(end) = literal.find(']') else {
            return Err(UriError::new(UriErrorKind::IpLiteral, host_offset));
        };
        // The previous dependency's enabled feature set accepted IPv6, without
        // IPvFuture or scoped-address extensions.
        if literal[..end].parse::<Ipv6Addr>().is_err() {
            return Err(UriError::new(UriErrorKind::IpLiteral, host_offset));
        }
        let tail = &literal[end + 1..];
        if tail.is_empty() {
            None
        } else if let Some(port) = tail.strip_prefix(':') {
            Some((port, host_offset + end + 3))
        } else {
            return Err(UriError::new(
                UriErrorKind::Authority,
                host_offset + end + 2,
            ));
        }
    } else {
        let (host, port) = match host_port.split_once(':') {
            Some((host, port)) => (host, Some((port, host_offset + host.len() + 1))),
            None => (host_port, None),
        };
        validate_component(host, host_offset, |byte| {
            unreserved(byte) || sub_delimiter(byte)
        })?;
        port
    };
    if let Some((port, offset)) = port
        && let Some(at) = port.bytes().position(|byte| !byte.is_ascii_digit())
    {
        return Err(UriError::new(UriErrorKind::Authority, offset + at));
    }
    Ok(())
}

fn percent_decode_path(encoded: &str) -> Result<String, String> {
    let mut decoded = Vec::with_capacity(encoded.len());
    let mut bytes = encoded.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digit = |byte: u8| -> Option<u8> {
                match byte {
                    b'0'..=b'9' => Some(byte - b'0'),
                    b'a'..=b'f' => Some(byte - b'a' + 10),
                    b'A'..=b'F' => Some(byte - b'A' + 10),
                    _ => None,
                }
            };
            let high =
                digit(bytes.next().ok_or("incomplete URI escape")?).ok_or("invalid URI escape")?;
            let low =
                digit(bytes.next().ok_or("incomplete URI escape")?).ok_or("invalid URI escape")?;
            decoded.push((high << 4) | low);
        } else {
            decoded.push(byte);
        }
    }
    let path = String::from_utf8(decoded).map_err(|_| "file URI path is not UTF-8")?;
    if path.contains('\0') {
        return Err("file URI contains NUL".into());
    }
    Ok(path)
}

pub(super) fn file_uri_path(raw: &str) -> Result<PathBuf, String> {
    let uri = parts(raw).map_err(|error| format!("invalid file URI: {error}"))?;
    if !uri
        .scheme
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file"))
    {
        return Err("expected a file URI".into());
    }
    if uri.authority.is_some_and(|authority| {
        !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost")
    }) {
        return Err("remote file URI authorities are unsupported".into());
    }
    if uri.query.is_some() || uri.fragment.is_some() {
        return Err("file URI cannot have a query or fragment".into());
    }
    let decoded = percent_decode_path(uri.path)?;
    #[cfg(windows)]
    let local = if decoded.as_bytes().first() == Some(&b'/')
        && decoded.as_bytes().get(2) == Some(&b':')
        && decoded
            .as_bytes()
            .get(1)
            .is_some_and(u8::is_ascii_alphabetic)
    {
        &decoded[1..]
    } else {
        &decoded
    };
    #[cfg(not(windows))]
    let local = decoded.as_str();
    let path = PathBuf::from(local);
    if !path.is_absolute() {
        return Err("file URI does not name an absolute path".into());
    }
    Ok(path)
}

pub(super) fn output_path(raw: &str) -> Result<PathBuf, String> {
    let path = if raw
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("file:"))
    {
        file_uri_path(raw)?
    } else {
        PathBuf::from(raw)
    };
    if !path.is_absolute() {
        return Err("output must be an absolute path or file URI".into());
    }
    Ok(path)
}

pub(super) fn same_path(input: &Path, output: &Path) -> bool {
    if input == output {
        return true;
    }
    if let (Ok(input), Ok(output)) = (fs::canonicalize(input), fs::canonicalize(output)) {
        return input == output;
    }
    // An open editor buffer need not exist on disk. Resolve the parent
    // directories so spelling differences and `..` cannot bypass this guard.
    let (Some(input_parent), Some(output_parent), Some(input_name), Some(output_name)) = (
        input.parent(),
        output.parent(),
        input.file_name(),
        output.file_name(),
    ) else {
        return false;
    };
    let (Ok(input_parent), Ok(output_parent)) = (
        fs::canonicalize(input_parent),
        fs::canonicalize(output_parent),
    ) else {
        return false;
    };
    #[cfg(windows)]
    {
        input_parent
            .to_string_lossy()
            .eq_ignore_ascii_case(&output_parent.to_string_lossy())
            && input_name
                .to_string_lossy()
                .eq_ignore_ascii_case(&output_name.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        input_parent == output_parent && input_name == output_name
    }
}

pub(super) fn output_uri(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    #[cfg(windows)]
    let text = if let Some(unc) = text.strip_prefix("//?/UNC/") {
        format!("//{unc}")
    } else if let Some(local) = text.strip_prefix("//?/") {
        local.to_owned()
    } else {
        text
    };
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    if encoded.starts_with("//") {
        format!("file:{encoded}")
    } else if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}
