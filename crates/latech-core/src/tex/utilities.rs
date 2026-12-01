//! Expandable string comparison and raw file metadata, without engine spoofing.
//!
//! Token strings use TeX's current escape character, control-word separators,
//! and literal parameter printing. Physical classic-byte input retains its
//! byte-valued characters; host file names use the provider's UTF-8 interface.

use super::{CatCode, Key, MAX_INPUT_FILES, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{BinarySource, CompileError, Origin};
use std::cmp::Ordering;

const MAX_STRING_BYTES: usize = 1024 * 1024;
const MAX_FILENAME_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Filesize,
    Strcmp,
}

impl TexEngine<'_> {
    pub(super) fn register_utility_primitives(&mut self) {
        for (name, command) in [
            ("pdffilesize", Command::Filesize),
            ("filesize", Command::Filesize),
            ("pdfstrcmp", Command::Strcmp),
            ("strcmp", Command::Strcmp),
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
        let first = self.utility_string(origin)?;
        match command {
            Command::Strcmp => {
                let second = self.utility_string(origin)?;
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
                        return self.utility_number(size, origin);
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
                            if self.source_map.binary_sources.len() >= MAX_INPUT_FILES {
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
                        return self.utility_number(info.byte_len, origin);
                    }
                }
                // A nonexistent file contributes no tokens, unlike an empty
                // file, whose actual byte length expands to the digit zero.
                Ok(())
            }
        }
    }

    fn utility_number(&mut self, size: usize, origin: Origin) -> Result<(), CompileError> {
        self.push_replay(
            size.to_string()
                .chars()
                .map(|ch| TexToken {
                    kind: TexTokenKind::Character(ch, CatCode::Other),
                    origin,
                })
                .collect(),
            false,
            origin,
        )
    }

    fn utility_string(&mut self, origin: Origin) -> Result<String, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.utility_string_inner(origin)
        })
    }

    fn utility_string_inner(&mut self, origin: Origin) -> Result<String, CompileError> {
        let first = self.next_nonspace_expanded()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing braced string argument")
        })?;
        if !matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.source_map.error(
                first.origin,
                "utility string argument must begin with a group",
            ));
        }
        let tokens = self.collect_live_expanded_list(origin, true, "utility string expansion")?;
        let mut text = String::new();
        for token in tokens {
            // String-pool conversion retains control characters; the human
            // diagnostic printer's ^^ escapes must not alter comparison data.
            text.push_str(&self.converted_write_token(token.kind, true, true));
            if text.len() > MAX_STRING_BYTES {
                return Err(self
                    .source_map
                    .error(origin, "utility string exceeds 1 MiB"));
            }
        }
        Ok(text)
    }
}
