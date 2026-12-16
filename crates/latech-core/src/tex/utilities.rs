//! Expandable string and file utilities.
//!
//! Token strings use TeX's current escape character, control-word separators,
//! and literal parameter printing. Physical classic-byte input retains its
//! byte-valued characters; host file names use the provider's UTF-8 interface.

use super::{
    CatCode, Key, MAX_BINARY_INPUT_FILES, Meaning, MissingNumber, Primitive, TexEngine, TexToken,
    TexTokenKind, diagnostics::IntegerRangeError, pdfmatch,
};
use crate::{BinarySource, CompileError, Origin};
use std::cmp::Ordering;

mod md5;
pub(super) use md5::FileDigests;

const MAX_STRING_BYTES: usize = 1024 * 1024;
const MAX_FILENAME_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Filesize,
    Strcmp,
    Md5,
    ColorStackInit,
    PageRef,
    Match,
    LastMatch,
    LeftMarginKern,
    RightMarginKern,
    EscapeString,
    EscapeName,
    EscapeHex,
    UnescapeHex,
}

#[derive(Clone)]
pub(super) struct PdfMatch {
    subject: Vec<u8>,
    captures: Vec<Option<(usize, usize)>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StringArgument {
    Utility,
    Md5,
}

impl TexEngine<'_> {
    pub(super) fn register_utility_primitives(&mut self) {
        for (name, command) in [
            ("pdffilesize", Command::Filesize),
            ("filesize", Command::Filesize),
            ("pdfstrcmp", Command::Strcmp),
            ("strcmp", Command::Strcmp),
            ("pdfmdfivesum", Command::Md5),
            ("mdfivesum", Command::Md5),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Utility(command)),
            );
        }
    }

    pub(super) fn expand_utility(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::ColorStackInit => self.expand_color_stack_init(origin),
            Command::PageRef => self.expand_pdf_page_ref(origin),
            Command::LeftMarginKern | Command::RightMarginKern => {
                let index = self.read_box_index(origin)?;
                let width =
                    self.box_margin_kern(index, command == Command::LeftMarginKern, origin)?;
                let number = match width {
                    Some(width) => super::dimensions::print_scaled(width),
                    None => "0".to_owned(),
                };
                self.utility_text(&format!("{number}pt"), origin)
            }
            Command::Md5 => self.expand_md5(origin),
            Command::Match => self.expand_pdf_match(origin),
            Command::LastMatch => self.expand_pdf_last_match(origin),
            Command::EscapeString
            | Command::EscapeName
            | Command::EscapeHex
            | Command::UnescapeHex => self.expand_pdf_string_conversion(command, origin),
            Command::Strcmp => {
                let first = self.utility_string(origin, StringArgument::Utility)?;
                let second = self.utility_string(origin, StringArgument::Utility)?;
                self.push_decimal(
                    match first.as_bytes().cmp(second.as_bytes()) {
                        Ordering::Less => -1,
                        Ordering::Equal => 0,
                        Ordering::Greater => 1,
                    },
                    origin,
                )
            }
            Command::Filesize => {
                let first = self.utility_string(origin, StringArgument::Utility)?;
                // The reference file lookup strips quotes, even unmatched or
                // internal ones; spaces retain their literal significance.
                let name = self.host_filename(first.replace('"', ""), origin)?;
                if name.len() > MAX_FILENAME_BYTES || name.contains('\0') {
                    return Err(self.source_map.error(
                        origin,
                        "file metadata name must contain no NUL and be at most 4096 bytes",
                    ));
                }
                let mut candidates = Vec::with_capacity(2);
                if !name.is_empty() {
                    candidates.push(name.clone());
                }
                if name.is_empty()
                    || !name
                        .rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|part| part.contains('.'))
                {
                    candidates.push(format!("{name}.tex"));
                }
                for name in candidates {
                    if let Some(size) = self.staged_output_size(&name, origin)? {
                        return self.utility_text(&size.to_string(), origin);
                    }
                    let root = &self.source_map.sources[self.source_map.main_source].path;
                    let captured_path = self
                        .provider
                        .as_mut()
                        .and_then(|provider| provider.output_path(root, &name).ok());
                    let captured = captured_path.and_then(|path| {
                        self.source_map
                            .sources
                            .iter()
                            .rev()
                            .find(|source| source.path == path)
                            .map(|source| crate::BinaryFileInfo {
                                path,
                                byte_len: source.span.end - source.span.start,
                            })
                    });
                    let info = if captured.is_some() {
                        captured
                    } else {
                        match self.provider.as_mut() {
                            Some(provider) => provider
                                .file_size(root, &name)
                                .map_err(|message| self.source_map.error(origin, message))?,
                            None => None,
                        }
                    };
                    if let Some(info) = info {
                        if !self
                            .source_map
                            .binary_sources
                            .iter()
                            .any(|source| source.path == info.path)
                        {
                            if self.source_map.binary_sources.len() >= MAX_BINARY_INPUT_FILES {
                                return Err(self
                                    .source_map
                                    .error(origin, "binary input file count exceeded"));
                            }
                            self.source_map
                                .metadata_sources
                                .push(self.source_map.binary_sources.len());
                            self.source_map.binary_sources.push(BinarySource {
                                path: info.path,
                                byte_len: info.byte_len,
                                loaded_from: origin,
                            });
                        }
                        return self.utility_text(&info.byte_len.to_string(), origin);
                    }
                }
                // A nonexistent file contributes no tokens, unlike an empty
                // file, whose actual byte length expands to the digit zero.
                Ok(())
            }
        }
    }

    fn expanded_whatsit_bytes(
        &mut self,
        origin: Origin,
        context: &str,
    ) -> Result<Vec<u8>, CompileError> {
        let tokens = self.scan_braced_whatsit_tokens(origin, context, MAX_STRING_BYTES)?;
        self.whatsit_bytes(&tokens, origin)
    }

    fn expand_pdf_match(&mut self, origin: Origin) -> Result<(), CompileError> {
        let icase = self.scan_keyword("icase", origin, |_| true)?;
        // pdfTeX counts the whole match as slot zero. Negative counts restore the default.
        let slots = if self.scan_keyword("subcount", origin, |_| true)? {
            usize::try_from(self.scan_integer(origin, MissingNumber::Recover)?).unwrap_or(10)
        } else {
            10
        };
        let pattern = self.expanded_whatsit_bytes(origin, "\\pdfmatch")?;
        let subject = self.expanded_whatsit_bytes(origin, "\\pdfmatch")?;
        let result = match pdfmatch::find(&pattern, &subject, icase, slots) {
            Ok(found) => {
                self.last_pdf_match = found.map(|captures| PdfMatch { subject, captures });
                i64::from(self.last_pdf_match.is_some())
            }
            Err(reason) if reason.starts_with("unsupported") => {
                return Err(self
                    .source_map
                    .error(origin, format!("\\pdfmatch: {reason}")));
            }
            Err(reason) => {
                // A failed compilation leaves the previous captures intact.
                self.queue_execution_warning(origin, format!("\\pdfmatch: {reason}"))?;
                -1
            }
        };
        self.push_decimal(result, origin)
    }

    fn expand_pdf_last_match(&mut self, origin: Origin) -> Result<(), CompileError> {
        let number = self.scan_integer(origin, MissingNumber::Recover)?;
        let index = if let Ok(index) = usize::try_from(number) {
            index
        } else {
            self.recover_integer_range_error(IntegerRangeError::MatchNumber(number), origin)?;
            0
        };
        let capture = self.last_pdf_match.as_ref().and_then(|matched| {
            let (start, end) = matched.captures.get(index).copied().flatten()?;
            Some((start as i64, &matched.subject[start..end]))
        });
        let (offset, text) = capture.unwrap_or((-1, &[]));
        let tokens = byte_tokens(
            format!("{offset}->").bytes().chain(text.iter().copied()),
            origin,
        );
        self.push_replay(tokens, false, origin)
    }

    fn expand_pdf_string_conversion(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let context = match command {
            Command::EscapeString => "\\pdfescapestring",
            Command::EscapeName => "\\pdfescapename",
            Command::EscapeHex => "\\pdfescapehex",
            Command::UnescapeHex => "\\pdfunescapehex",
            _ => unreachable!("not a PDF string conversion"),
        };
        let input = self.expanded_whatsit_bytes(origin, context)?;
        let output = match command {
            Command::EscapeString => escape_pdf_string(&input),
            Command::EscapeName => escape_pdf_name(&input),
            Command::EscapeHex => escape_hex(&input),
            Command::UnescapeHex => unescape_hex(&input),
            _ => unreachable!("not a PDF string conversion"),
        };
        if output.len() > MAX_STRING_BYTES {
            return Err(self
                .source_map
                .error(origin, "utility string exceeds 1 MiB"));
        }
        let tokens = byte_tokens(output, origin);
        self.push_replay(tokens, false, origin)
    }

    fn utility_text(&mut self, text: &str, origin: Origin) -> Result<(), CompileError> {
        self.push_replay(
            text.chars()
                .map(|ch| TexToken {
                    kind: TexTokenKind::Character(ch, CatCode::Other),
                    origin,
                })
                .collect(),
            false,
            origin,
        )
    }

    fn utility_string(
        &mut self,
        origin: Origin,
        argument: StringArgument,
    ) -> Result<String, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.utility_string_inner(origin, argument)
        })
    }

    fn utility_string_inner(
        &mut self,
        origin: Origin,
        argument: StringArgument,
    ) -> Result<String, CompileError> {
        let first = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing braced string argument")
            })?;
            if argument != StringArgument::Md5
                || !matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                break token;
            }
        };
        if !matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.source_map.error(
                first.origin,
                "utility string argument must begin with a group",
            ));
        }
        let tokens = self.collect_live_expanded_list_limited(
            origin,
            true,
            "utility string expansion",
            MAX_STRING_BYTES,
        )?;
        let escape_code = self.integer_parameters[0];
        let unicode_md5 =
            argument == StringArgument::Md5 && self.input_mode == super::TexInputMode::Unicode;
        let escape = if unicode_md5 {
            u32::try_from(escape_code).ok().and_then(char::from_u32)
        } else {
            u8::try_from(escape_code).ok().map(char::from)
        };
        let classic_md5 =
            argument == StringArgument::Md5 && self.input_mode == super::TexInputMode::ClassicBytes;
        let mut text = String::new();
        let mut bytes = 0;
        for token in tokens {
            let start = text.len();
            self.append_write_token_with_escape(&mut text, token.kind, true, true, escape);
            bytes += if classic_md5 {
                text[start..].chars().count()
            } else {
                text.len() - start
            };
            if bytes > MAX_STRING_BYTES {
                return Err(self
                    .source_map
                    .error(origin, "utility string exceeds 1 MiB"));
            }
        }
        Ok(text)
    }
}

fn byte_tokens(bytes: impl IntoIterator<Item = u8>, origin: Origin) -> Vec<TexToken> {
    bytes
        .into_iter()
        .map(|byte| TexToken {
            kind: if byte == b' ' {
                TexTokenKind::Space
            } else {
                TexTokenKind::Character(char::from(byte), CatCode::Other)
            },
            origin,
        })
        .collect()
}

fn push_hex_byte(output: &mut Vec<u8>, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    output.push(HEX[usize::from(byte >> 4)]);
    output.push(HEX[usize::from(byte & 15)]);
}

fn escape_pdf_string(input: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    for &byte in input {
        if !(b'!'..=b'~').contains(&byte) {
            output.push(b'\\');
            output.push(b'0' + ((byte >> 6) & 7));
            output.push(b'0' + ((byte >> 3) & 7));
            output.push(b'0' + (byte & 7));
        } else {
            if matches!(byte, b'(' | b')' | b'\\') {
                output.push(b'\\');
            }
            output.push(byte);
        }
    }
    output
}

fn escape_pdf_name(input: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    for &byte in input {
        if byte == 0 {
            continue;
        }
        if (1..=32).contains(&byte)
            || byte >= 127
            || matches!(
                byte,
                b'#' | b'%' | b'(' | b')' | b'/' | b'<' | b'>' | b'[' | b']' | b'{' | b'}'
            )
        {
            output.push(b'#');
            push_hex_byte(&mut output, byte);
        } else {
            output.push(byte);
        }
    }
    output
}

fn escape_hex(input: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(input.len().saturating_mul(2));
    for &byte in input {
        push_hex_byte(&mut output, byte);
    }
    output
}

fn unescape_hex(input: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut high = None;
    for &byte in input {
        let Some(nibble) = (match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }) else {
            continue;
        };
        if let Some(high) = high.take() {
            output.push((high << 4) | nibble);
        } else {
            high = Some(nibble);
        }
    }
    if let Some(high) = high {
        output.push(high << 4);
    }
    output
}
