//! TeX's numbered text streams. File writes are staged until the host accepts
//! a successful job; read tokenization uses the ordinary category-aware scanner.

use super::diagnostics::IntegerRangeError;
use super::token_lists::MAX_WHATSIT_TOKENS;
use super::{
    BodyItem, CatCode, InputFrame, InputLine, Key, LineState, MAX_INPUT_BYTES, Macro, Meaning,
    MissingNumber, Primitive, TexEngine, TexToken, TexTokenKind,
};
use crate::{CompileError, GeneratedFile, InputSnapshot, InputSource, Origin, SourceText, Span};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const MAX_READ_TOKENS: usize = 262_144;
const MAX_OUTPUT_FILES: usize = 256;
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

pub(super) enum WriteEnd {
    Closing(Origin),
    Marker,
    BackedUp,
    Exhausted,
}

pub(super) enum OutputExpansion<'a> {
    Write(&'a Rc<[TexToken]>),
    Special(&'a [TexToken]),
}

/// A contentless whatsit. Operands are scanned when the node is built; saved
/// write tokens are expanded only when that particular copy is shipped out.
#[derive(Clone, Debug)]
pub(crate) enum DeferredOutput {
    Open {
        index: u8,
        name: String,
        origin: Origin,
    },
    Write {
        index: i64,
        tokens: Rc<[TexToken]>,
        origin: Origin,
    },
    Close {
        index: u8,
        origin: Origin,
    },
}

pub(super) fn source_output_stream(index: i64) -> i64 {
    if index < 0 { 17 } else { index.min(16) }
}

impl DeferredOutput {
    pub(crate) fn origin(&self) -> Origin {
        match self {
            Self::Open { origin, .. } | Self::Write { origin, .. } | Self::Close { origin, .. } => {
                *origin
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Openin,
    Closein,
    Ifeof,
    Read,
    Readline,
    Immediate,
    Openout,
    Closeout,
    Write,
    Newlinechar,
    Inputlineno,
}

impl Command {
    pub(super) fn assignment(self) -> bool {
        matches!(
            self,
            Self::Openin | Self::Closein | Self::Read | Self::Readline | Self::Newlinechar
        )
    }

    pub(super) fn internal_integer(self) -> bool {
        matches!(self, Self::Newlinechar | Self::Inputlineno)
    }

    pub(super) fn executable(self) -> bool {
        !matches!(self, Self::Ifeof | Self::Inputlineno)
    }
}

struct ReadStream {
    source: usize,
    cursor: usize,
    eof: bool,
    staged_file: Option<usize>,
}

pub(super) struct ReadContext {
    pub(super) index: usize,
    pub(super) start: usize,
    pub(super) inserted_close: bool,
    pub(super) source: SourceText,
    pub(super) cursor: usize,
    pub(super) input_line: Option<InputLine>,
    pub(super) endline_consumed: bool,
    pub(super) pseudo_input: Option<Box<super::pseudo_input::Input>>,
}

struct OutputFile {
    path: String,
    text: String,
    origin: Origin,
}

#[derive(Default)]
pub(super) struct State {
    inputs: [Option<ReadStream>; 16],
    pub(super) read_context: Option<ReadContext>,
    outputs: [Option<usize>; 16],
    files: Vec<OutputFile>,
    file_ids: HashMap<String, usize>,
    bytes: usize,
    captured_traces: HashSet<u32>,
    trace_lines: HashMap<usize, (usize, i64)>,
    output_expansion_depth: usize,
}

/// Groups and conditionals can outlive their input files. Save the active line without
/// counting preceding lines on the normal expansion path.
#[derive(Clone, Copy)]
pub(super) enum InputLineCheckpoint {
    Physical { source: usize, end: usize },
    Known(i64),
}

impl TexEngine<'_> {
    /// Physical byte positions of open numbered reads, for job diagnostics.
    /// Positions identify immutable snapshots and do not perform more input.
    pub fn read_stream_positions(&self) -> impl Iterator<Item = (u8, &str, usize, bool)> {
        self.streams
            .inputs
            .iter()
            .enumerate()
            .filter_map(|(index, stream)| {
                stream.as_ref().map(|stream| {
                    (
                        index as u8,
                        self.source_map.sources[stream.source].path.as_str(),
                        stream.cursor,
                        stream.eof,
                    )
                })
            })
    }

    pub(super) fn staged_input_snapshot(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<InputSource>, CompileError> {
        Ok(self
            .closed_staged_output(name, origin)?
            .map(|file| InputSource {
                path: file.path.clone(),
                text: Rc::from(file.text.as_str()),
            }))
    }

    pub(super) fn staged_output_bytes(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<&[u8]>, CompileError> {
        Ok(self
            .closed_staged_output(name, origin)?
            .map(|file| file.text.as_bytes()))
    }

    fn closed_staged_output(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<&OutputFile>, CompileError> {
        let Some(index) = self.staged_output_index(name, origin) else {
            return Ok(None);
        };
        if self.streams.outputs.contains(&Some(index)) {
            return Err(self.source_map.error(
                origin,
                "input of a still-open output file is unsupported; close its output stream first",
            ));
        }
        Ok(Some(&self.streams.files[index]))
    }

    pub(super) fn staged_output_size(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<Option<usize>, CompileError> {
        Ok(self
            .staged_output_index(name, origin)
            .map(|file| self.streams.files[file].text.len()))
    }

    fn staged_output_index(&mut self, name: &str, origin: Origin) -> Option<usize> {
        if self.streams.files.is_empty() {
            return None;
        }
        let path = self.stream_output_path(name, origin).ok()?;
        self.streams.file_ids.get(&path).copied()
    }

    pub(super) fn register_stream_primitives(&mut self) {
        for (name, command) in [
            ("openin", Command::Openin),
            ("closein", Command::Closein),
            ("ifeof", Command::Ifeof),
            ("read", Command::Read),
            ("readline", Command::Readline),
            ("immediate", Command::Immediate),
            ("openout", Command::Openout),
            ("closeout", Command::Closeout),
            ("write", Command::Write),
            ("newlinechar", Command::Newlinechar),
            ("inputlineno", Command::Inputlineno),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Stream(command)),
            );
        }
    }

    pub(super) fn input_line_checkpoint(&self) -> InputLineCheckpoint {
        if let Some(input) = &self.pseudo_input {
            InputLineCheckpoint::Known(input.line as i64)
        } else if self.input_line.is_none() && self.synthetic_eof_line() {
            InputLineCheckpoint::Known(self.line_from(self.source_index, self.cursor, (0, 1)) + 1)
        } else {
            InputLineCheckpoint::Physical {
                source: self.source_index,
                end: self.input_line.map_or(self.cursor, |line| line.raw_end),
            }
        }
    }

    // Tracing can visit every group on a long input. Scan newly read bytes
    // once per source and keep the resolved line for the matching exit.
    pub(super) fn resolve_trace_line(
        &mut self,
        checkpoint: InputLineCheckpoint,
    ) -> InputLineCheckpoint {
        let InputLineCheckpoint::Physical { source, end } = checkpoint else {
            return checkpoint;
        };
        let start = self
            .streams
            .trace_lines
            .get(&source)
            .copied()
            .unwrap_or((0, 1));
        let line = self.line_from(source, end, start);
        self.streams.trace_lines.insert(source, (end, line));
        InputLineCheckpoint::Known(line)
    }

    pub(super) fn line_at_checkpoint(&self, checkpoint: InputLineCheckpoint) -> i64 {
        match checkpoint {
            InputLineCheckpoint::Known(number) => number,
            InputLineCheckpoint::Physical { source, end } => self.line_from(source, end, (0, 1)),
        }
    }

    // Stack entries are in opening order. Count each physical prefix just once,
    // even when one input file opens several groups across nested inputs.
    pub(super) fn stack_lines(
        &self,
        entries: impl Iterator<Item = InputLineCheckpoint>,
    ) -> Vec<i64> {
        let mut positions = HashMap::new();
        entries
            .map(|entry| match entry {
                InputLineCheckpoint::Known(number) => number,
                InputLineCheckpoint::Physical { source, end } => {
                    let position = positions.entry(source).or_insert((0, 1));
                    let line = self.line_from(source, end, *position);
                    *position = (end, line);
                    line
                }
            })
            .collect()
    }

    fn line_from(&self, source: usize, end: usize, (start, line): (usize, i64)) -> i64 {
        let input = if source == self.source_index {
            self.source.as_bytes()
        } else {
            self.source_map
                .source_bytes(self.source_map.sources[source].span)
                .expect("checkpoint refers to a complete source snapshot")
        };
        let (start, mut count) = if start <= end { (start, line) } else { (0, 1) };
        let start = start.min(input.len());
        let mut previous_cr = start > 0 && input[start - 1] == b'\r';
        for &byte in &input[start..end.min(input.len())] {
            if byte == b'\r' || (byte == b'\n' && !previous_cr) {
                count += 1;
            }
            previous_cr = byte == b'\r';
        }
        count
    }

    pub(super) fn stream_internal_integer(&self, command: Command) -> Option<i64> {
        match command {
            Command::Newlinechar => Some(self.integer_parameters[5]),
            Command::Inputlineno => Some(self.line_at_checkpoint(self.input_line_checkpoint())),
            _ => None,
        }
    }

    pub(super) fn stream_condition(&mut self, origin: Origin) -> Result<bool, CompileError> {
        let index = if self.runtime.native_bootstrap {
            usize::try_from(self.scan_integer(origin, MissingNumber::Recover)?)
                .ok()
                .filter(|&n| n < 16)
        } else {
            Some(self.stream_register(origin)?)
        };
        Ok(index
            .and_then(|n| self.streams.inputs[n].as_ref())
            .is_none_or(|stream| stream.eof))
    }

    pub(super) fn execute_stream(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        match command {
            Command::Openin => {
                let index = self.stream_register(origin)?;
                self.consume_optional_equals()?;
                let name = self.scan_filename(|engine| engine.stream_filename(origin))?;
                self.stream_open_input(index, &name, origin)
            }
            Command::Closein => {
                let index = self.stream_register(origin)?;
                self.streams.inputs[index] = None;
                Ok(())
            }
            Command::Read | Command::Readline => self.stream_read(command, origin, global),
            Command::Newlinechar => {
                self.consume_optional_equals()?;
                let value = self.scan_integer(origin, MissingNumber::Recover)?;
                self.set_integer_parameter(5, value, self.effective_global(global), origin)
            }
            Command::Immediate => {
                let Some((next, frozen)) = self.next_expanded_token()? else {
                    return Ok(());
                };
                match (!frozen)
                    .then(|| self.primitive_meaning(next.kind))
                    .flatten()
                {
                    Some(Primitive::Stream(
                        io @ (Command::Openout | Command::Closeout | Command::Write),
                    )) => self.stream_immediate_output(io, next.origin),
                    Some(Primitive::Image(super::images::Command::Register)) => Err(self
                        .source_map
                        .error(next.origin, "\\immediate\\pdfximage is unsupported")),
                    _ => {
                        self.unread(next);
                        self.lookahead_frozen = frozen;
                        Ok(())
                    }
                }
            }
            Command::Openout | Command::Closeout | Command::Write => {
                if self.runtime.native_bootstrap {
                    return Err(self.source_map.error(origin,
                        "deferred TeX file output requires the output routine; use \\immediate only when immediate execution is intended"));
                }
                let output = self.scan_output_node(command, origin, false)?;
                self.retain_output_provenance(&output)?;
                self.append_deferred_output(output, origin)
            }
            _ => Err(self
                .source_map
                .error(origin, "internal stream command used as an assignment")),
        }
    }

    fn stream_register(&mut self, origin: Origin) -> Result<usize, CompileError> {
        let index = self.scan_integer(origin, MissingNumber::Recover)?;
        if (0..16).contains(&index) {
            return Ok(index as usize);
        }
        if self.runtime.native_bootstrap {
            return Err(self
                .source_map
                .error(origin, "file stream number must be 0..15"));
        }
        self.recover_integer_range_error(IntegerRangeError::FileStream(index), origin)?;
        Ok(0)
    }

    fn stream_filename(&mut self, origin: Origin) -> Result<String, CompileError> {
        let first = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing stream filename"))?;
        let braced = matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup));
        let mut quoted = false;
        let mut text = String::new();
        let mut next = if braced {
            self.next_expanded_token()?.map(|(token, _)| token)
        } else {
            Some(first)
        };
        loop {
            let Some(token) = next else {
                if braced || quoted {
                    return Err(self.source_map.error(origin, "unclosed stream filename"));
                }
                break;
            };
            match token.kind {
                TexTokenKind::Character(_, CatCode::EndGroup) if braced && !quoted => break,
                TexTokenKind::Character('"', CatCode::Other) => quoted = !quoted,
                TexTokenKind::Space if !braced && !quoted => break,
                TexTokenKind::Space => text.push(' '),
                TexTokenKind::Character(
                    ch,
                    CatCode::Letter | CatCode::Other | CatCode::Subscript,
                ) if ch != '\0' => text.push(ch),
                _ if !braced && !quoted => {
                    self.unread(token);
                    break;
                }
                _ => {
                    return Err(self.source_map.error(
                        token.origin,
                        "stream filename must expand to plain characters",
                    ));
                }
            }
            if text.len() > 4096 {
                return Err(self
                    .source_map
                    .error(origin, "stream filename exceeds 4096 bytes"));
            }
            next = self.next_expanded_token()?.map(|(token, _)| token);
        }
        if text.is_empty() {
            return Err(self.source_map.error(origin, "empty stream filename"));
        }
        self.host_filename(text, origin)
    }

    fn stream_output_path(&mut self, name: &str, origin: Origin) -> Result<String, CompileError> {
        let root = &self.source_map.sources[self.source_map.main_source].path;
        if let Some(provider) = self.provider.as_mut() {
            provider
                .output_path(root, name)
                .map_err(|message| self.source_map.error(origin, message))
        } else {
            crate::MemoryFiles::normalize_path(name)
                .map_err(|message| self.source_map.error(origin, message))
        }
    }

    fn stream_source(
        &mut self,
        loaded: InputSnapshot,
        origin: Origin,
    ) -> Result<usize, CompileError> {
        let loaded_len = loaded.text.len();
        self.check_file_snapshot_capacity(origin)?;
        if loaded.text.len() > MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(self
                .source_map
                .error(origin, "input source byte budget exceeded"));
        }
        let base = self
            .source_map
            .sources
            .last()
            .map_or(0, |file| file.span.end + 1);
        let index = self.source_map.sources.len();
        self.input_bytes += loaded.text.len();
        self.source_map.push_source(
            loaded.path,
            loaded.text,
            Span {
                start: base,
                end: base + loaded_len,
            },
            Some(origin),
        );
        self.source_map.stream_sources.push(index);
        Ok(index)
    }

    fn stream_open_input(
        &mut self,
        index: usize,
        name: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.streams.inputs[index] = None;
        // A read-only provider need not implement the output-path capability.
        // Ask for an output identity only when there are staged files to find.
        let staged_file = if self.streams.files.is_empty() {
            None
        } else {
            let exact = self
                .stream_output_path(name, origin)
                .ok()
                .and_then(|path| self.streams.file_ids.get(&path).copied());
            exact.or_else(|| {
                name.rsplit(['/', '\\'])
                    .next()
                    .filter(|part| !part.contains('.'))
                    .and_then(|_| self.stream_output_path(&format!("{name}.tex"), origin).ok())
                    .and_then(|path| self.streams.file_ids.get(&path).copied())
            })
        };
        let loaded = if let Some(file) = staged_file {
            Some(InputSnapshot {
                path: self.streams.files[file].path.clone(),
                text: SourceText::utf8(self.streams.files[file].text.as_str()),
            })
        } else {
            let root = &self.source_map.sources[self.source_map.main_source].path;
            match self.provider.as_mut() {
                Some(provider) => match self.input_mode {
                    super::TexInputMode::ClassicBytes => provider.try_load_source(root, name),
                    super::TexInputMode::Unicode => provider
                        .try_load(root, name)
                        .map(|source| source.map(Into::into)),
                }
                .map_err(|message| self.source_map.error(origin, message))?,
                None => None,
            }
        };
        if let Some(loaded) = loaded {
            let source = self.stream_source(loaded, origin)?;
            self.streams.inputs[index] = Some(ReadStream {
                source,
                cursor: 0,
                eof: false,
                staged_file,
            });
        }
        Ok(())
    }

    fn stream_read(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        let index = self.scan_integer(origin, MissingNumber::Recover)?;
        if !self.measurement_keyword("to", origin)? {
            self.recover_read_missing_to(origin)?;
        }
        let target = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing read target control sequence")
        })?;
        let key = self.definition_key(target, "read")?;
        let index = usize::try_from(index)
            .ok()
            .filter(|&n| n < 16)
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "terminal reads are unavailable; open a file stream 0..15",
                )
            })?;
        let mut stream = self.streams.inputs[index].take().ok_or_else(|| {
            self.source_map.error(
                origin,
                "terminal read from a closed file stream is unavailable",
            )
        })?;
        if stream.eof {
            self.streams.inputs[index] = Some(stream);
            return Err(self
                .source_map
                .error(origin, "terminal read after file EOF is unavailable"));
        }
        // A staged file can grow while a read handle is open. Keep consumed
        // byte offsets, and record each changed snapshot for source identity.
        if let Some(file) = stream.staged_file {
            let output = &self.streams.files[file];
            if self.source_map.sources[stream.source].text.as_ref() != output.text {
                let loaded = InputSource {
                    path: output.path.clone(),
                    text: Rc::from(output.text.as_str()),
                };
                stream.source = self.stream_source(loaded.into(), origin)?;
            }
        }
        let result =
            self.scan_restricted(super::outer::ScannerStatus::Defining, origin, |engine| {
                engine.stream_read_tokens(
                    &mut stream,
                    index,
                    key,
                    command == Command::Readline,
                    origin,
                )
            });
        self.streams.inputs[index] = Some(stream);
        let tokens = result?;
        self.assign_meaning(
            key,
            Meaning::Macro(Rc::new(Macro {
                protected: false,
                outer: false,
                params: 0,
                used_parameters: 0,
                parameter_chars: ['#'; 9],
                optional_default: None,
                prefix: Rc::from([]),
                delimiters: Vec::new(),
                long: false,
                body: tokens
                    .into_iter()
                    .map(BodyItem::Token)
                    .collect::<Vec<_>>()
                    .into(),
                definition: target.origin,
            })),
            global,
            origin,
        )
    }

    fn stream_read_tokens(
        &mut self,
        stream: &mut ReadStream,
        index: usize,
        owner: Key,
        raw: bool,
        origin: Origin,
    ) -> Result<Vec<TexToken>, CompileError> {
        let file = &self.source_map.sources[stream.source];
        let text = self
            .source_map
            .source_text(stream.source)
            .expect("recorded stream source");
        let base = file.span.start;
        let mut tokens = Vec::new();
        let mut depth = 0_usize;
        let mut discarded = 0;
        loop {
            let at_eof = stream.cursor >= text.len();
            let start = stream.cursor.min(text.len());
            if self.input_mode == super::TexInputMode::Unicode
                && !text
                    .as_utf8()
                    .is_some_and(|text| text.is_char_boundary(start))
            {
                return Err(self.source_map.error(
                    origin,
                    "a rewritten stream left the read position inside a UTF-8 character",
                ));
            }
            let bytes = &text.as_bytes()[start.min(text.len())..];
            let raw_end = start
                + bytes
                    .iter()
                    .position(|byte| matches!(byte, b'\r' | b'\n'))
                    .unwrap_or(bytes.len());
            let next = raw_end
                + if raw_end == text.len() {
                    0
                } else if text.as_bytes()[raw_end] == b'\r'
                    && text.as_bytes().get(raw_end + 1) == Some(&b'\n')
                {
                    2
                } else {
                    1
                };
            let mut end = raw_end;
            while end > start && text.as_bytes()[end - 1] == b' ' {
                end -= 1;
            }
            let endline = u8::try_from(self.integer_parameters[2])
                .ok()
                .map(char::from);
            if raw {
                let mut cursor = start;
                while cursor < end {
                    let ch = match self.input_mode {
                        super::TexInputMode::Unicode => {
                            text.as_utf8().expect("Unicode source snapshot")[cursor..end]
                                .chars()
                                .next()
                                .expect("nonempty Unicode read line")
                        }
                        super::TexInputMode::ClassicBytes => char::from(text.as_bytes()[cursor]),
                    };
                    let next = cursor
                        + match self.input_mode {
                            super::TexInputMode::Unicode => ch.len_utf8(),
                            super::TexInputMode::ClassicBytes => 1,
                        };
                    if tokens.len() >= MAX_READ_TOKENS {
                        return Err(self.source_map.error(origin, "read token budget exceeded"));
                    }
                    tokens.push(TexToken {
                        kind: if ch == ' ' {
                            TexTokenKind::Space
                        } else {
                            TexTokenKind::Character(ch, CatCode::Other)
                        },
                        origin: Origin {
                            span: Span {
                                start: base + cursor,
                                end: base + next,
                            },
                            expansion: None,
                        },
                    });
                    cursor = next;
                }
                if let Some(ch) = endline {
                    tokens.push(TexToken {
                        kind: if ch == ' ' {
                            TexTokenKind::Space
                        } else {
                            TexTokenKind::Character(ch, CatCode::Other)
                        },
                        origin: Origin {
                            span: Span {
                                start: base + raw_end,
                                end: base + next,
                            },
                            expansion: None,
                        },
                    });
                }
            } else {
                self.streams.read_context = Some(ReadContext {
                    index,
                    start,
                    inserted_close: false,
                    source: std::mem::replace(&mut self.source, text.clone()),
                    cursor: self.cursor,
                    input_line: self.input_line,
                    endline_consumed: self.synthetic_endline_consumed,
                    pseudo_input: self.pseudo_input.take(),
                });
                let saved = (
                    self.source_base,
                    self.source_limit,
                    self.source_index,
                    self.line_state,
                );
                self.source_base = base;
                self.source_limit = next;
                self.source_index = stream.source;
                self.cursor = start;
                self.line_state = LineState::NewLine;
                self.synthetic_endline_consumed = false;
                self.input_line = Some(InputLine {
                    control_edits: None,
                    end,
                    raw_end,
                    next,
                    endline,
                });
                let scanned = (|| {
                    if at_eof
                        && depth > 0
                        && let Some(recovery) = self.runtime.active_error_recovery()
                    {
                        self.report_read_eof(&tokens, recovery, origin)?;
                        depth = 0;
                    }
                    while let Some(mut token) = self.scan_source()? {
                        if tokens.len() + discarded >= MAX_READ_TOKENS {
                            return Err(self
                                .source_map
                                .error(origin, "read token budget exceeded"));
                        }
                        if let Some(recovery) = self.runtime.active_error_recovery() {
                            if self.is_outer_command(token) {
                                self.report_forbidden_read(owner, &tokens, recovery, token.origin)?;
                                // TeX replaces the outer call with a space. The inserted
                                // brace belongs to the read, never to the calling input.
                                if discarded == 0 {
                                    tokens.push(TexToken {
                                        kind: TexTokenKind::Space,
                                        ..token
                                    });
                                } else {
                                    discarded += 1;
                                }
                                token.kind = TexTokenKind::Character('}', CatCode::EndGroup);
                            }
                        } else {
                            self.check_outer_validity(token)?;
                        }
                        if discarded != 0 {
                            discarded += 1;
                            continue;
                        }
                        match token.kind {
                            TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                            TexTokenKind::Character(_, CatCode::EndGroup)
                                if depth == 0 && self.runtime.active_error_recovery().is_some() =>
                            {
                                // Keep scanning the tail for invalid characters and outer calls.
                                discarded = 1;
                                continue;
                            }
                            TexTokenKind::Character(_, CatCode::EndGroup) => {
                                depth = depth.checked_sub(1).ok_or_else(|| {
                                    self.source_map
                                        .error(token.origin, "extra closing group in read stream")
                                })?
                            }
                            _ => {}
                        }
                        tokens.push(token);
                    }
                    Ok(())
                })();
                let parent = self.streams.read_context.take().expect("active read");
                self.source = parent.source;
                self.cursor = parent.cursor;
                self.input_line = parent.input_line;
                self.pseudo_input = parent.pseudo_input;
                (
                    self.source_base,
                    self.source_limit,
                    self.source_index,
                    self.line_state,
                ) = saved;
                self.synthetic_endline_consumed = parent.endline_consumed;
                scanned?;
            }
            stream.cursor = next;
            stream.eof = at_eof;
            let consumed = tokens.len() + discarded;
            if consumed > MAX_READ_TOKENS
                || consumed
                    > self
                        .execution_token_budget()
                        .saturating_sub(self.raw_tokens)
            {
                return Err(self.source_map.error(origin, "read token budget exceeded"));
            }
            if raw || depth == 0 {
                self.raw_tokens += consumed;
                return Ok(tokens);
            }
            if at_eof {
                let mut error = self
                    .source_map
                    .error(origin, "unclosed group at EOF in read stream");
                error.notes.push(crate::TraceNote {
                    span: Span {
                        start: base + text.len(),
                        end: base + text.len(),
                    },
                    message: "read stream ended here".into(),
                });
                return Err(error);
            }
        }
    }

    fn stream_immediate_output(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let output = self.scan_output_node(command, origin, true)?;
        self.execute_deferred_output(&output)
    }

    fn scan_output_node(
        &mut self,
        command: Command,
        origin: Origin,
        immediate: bool,
    ) -> Result<DeferredOutput, CompileError> {
        match command {
            Command::Openout => {
                let index = self.stream_register(origin)?;
                self.consume_optional_equals()?;
                let name = self.scan_filename(|engine| engine.stream_filename(origin))?;
                Ok(DeferredOutput::Open {
                    index: index as u8,
                    name,
                    origin,
                })
            }
            Command::Closeout => {
                let index = if self.runtime.native_bootstrap {
                    self.stream_register(origin)? as u8
                } else {
                    source_output_stream(self.scan_integer(origin, MissingNumber::Recover)?) as u8
                };
                Ok(DeferredOutput::Close { index, origin })
            }
            Command::Write => {
                let index = self.scan_integer(origin, MissingNumber::Recover)?;
                if immediate && index == 18 {
                    return Err(self
                        .source_map
                        .error(origin, "shell execution through \\write18 is unsupported"));
                }
                let tokens = self.scan_write_tokens(origin)?;
                Ok(DeferredOutput::Write {
                    index,
                    tokens,
                    origin,
                })
            }
            _ => unreachable!("output command"),
        }
    }

    fn scan_write_tokens(&mut self, origin: Origin) -> Result<Rc<[TexToken]>, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.scan_write_tokens_inner(origin)
        })
    }

    fn scan_write_tokens_inner(&mut self, origin: Origin) -> Result<Rc<[TexToken]>, CompileError> {
        let open = self
            .next_nonspace_nonrelax()?
            .ok_or_else(|| self.source_map.error(origin, "missing braced write text"))?;
        self.require_left_brace(open, "write text must begin with a group")?;
        self.collect_raw_whatsit_tokens(origin, "write text")
    }

    fn retain_output_provenance(&mut self, output: &DeferredOutput) -> Result<(), CompileError> {
        let (origin, tokens) = match output {
            DeferredOutput::Write { origin, tokens, .. } => (*origin, tokens.as_ref()),
            DeferredOutput::Open { origin, .. } | DeferredOutput::Close { origin, .. } => {
                (*origin, &[][..])
            }
        };
        for trace in std::iter::once(origin)
            .chain(tokens.iter().map(|token| token.origin))
            .filter_map(|origin| origin.expansion)
        {
            if !self.streams.captured_traces.contains(&trace) {
                self.streams.captured_traces.try_reserve(1).map_err(|_| {
                    self.source_map
                        .error(origin, "could not retain deferred output provenance")
                })?;
                self.streams.captured_traces.insert(trace);
            }
        }
        Ok(())
    }

    pub(super) fn streams_refer_to_trace(&self, trace: u32) -> bool {
        self.streams.captured_traces.contains(&trace)
    }

    /// Writes and deferred specials expand in mode zero, even inside an
    /// output routine or a surrounding box.
    pub(super) fn in_output_expansion(&self) -> bool {
        self.streams.output_expansion_depth != 0
    }

    pub(crate) fn execute_deferred_output(
        &mut self,
        output: &DeferredOutput,
    ) -> Result<(), CompileError> {
        match output {
            DeferredOutput::Open {
                index,
                name,
                origin,
            } => self.stream_open_output(*index as usize, name, *origin),
            DeferredOutput::Close { index, .. } => {
                if let Some(stream) = self.streams.outputs.get_mut(*index as usize) {
                    *stream = None;
                }
                Ok(())
            }
            DeferredOutput::Write {
                index,
                tokens,
                origin,
            } => self.stream_write_output(*index, tokens, *origin),
        }
    }

    fn stream_open_output(
        &mut self,
        index: usize,
        name: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if index >= self.streams.outputs.len() {
            return Err(self
                .source_map
                .error(origin, "file stream number must be 0..15"));
        }
        let default_name = name
            .rsplit(['/', '\\'])
            .next()
            .filter(|part| !part.contains('.'))
            .map(|_| format!("{name}.tex"));
        let name = default_name.as_deref().unwrap_or(name);
        let path = self.stream_output_path(name, origin)?;
        let inputs: Vec<_> = self
            .source_map
            .sources
            .iter()
            .enumerate()
            .filter_map(|(index, source)| {
                (source.path == path
                    && (index < self.source_map.main_source
                        || (!self.source_map.stream_sources.contains(&index)
                            && !self.source_map.generated_sources.contains(&index))))
                .then_some(index)
            })
            .collect();
        let file_queries: Vec<_> = self
            .source_map
            .binary_sources
            .iter()
            .enumerate()
            .filter_map(|(index, source)| {
                (source.path == path && self.source_map.is_binary_query(index)).then_some(index)
            })
            .collect();
        let protected = inputs
            .iter()
            .any(|&index| index <= self.source_map.main_source)
            || self
                .source_map
                .binary_sources
                .iter()
                .enumerate()
                .any(|(index, source)| {
                    source.path == path
                        && (index < self.source_map.binary_main
                            || !self.source_map.is_binary_query(index))
                });
        let has_input = !inputs.is_empty() || !file_queries.is_empty();
        let managed = if !has_input || protected || self.runtime.native_bootstrap {
            false
        } else {
            self.provider
                .as_mut()
                .map_or(Ok(false), |provider| provider.managed_output(&path))
                .map_err(|message| self.source_map.error(origin, message))?
        };
        if protected || (has_input && !managed) {
            return Err(self.source_map.error(
                origin,
                format!("output {path:?} would overwrite a compiler input"),
            ));
        }
        // Keep prior bytes and origins intact. The host may replace only this
        // declared artifact after the whole job succeeds; later input resolves
        // to an independent staged snapshot rather than mutating these sources.
        for source in inputs {
            if !self.source_map.managed_sources.contains(&source) {
                self.source_map.managed_sources.push(source);
            }
        }
        for source in file_queries {
            self.source_map.manage_binary_query(source);
        }
        self.streams.outputs[index] = None;
        let file = if let Some(&file) = self.streams.file_ids.get(&path) {
            if self.streams.outputs.contains(&Some(file)) {
                return Err(self.source_map.error(
                    origin,
                    "multiple output streams cannot simultaneously write the same file",
                ));
            }
            self.streams.bytes -= self.streams.files[file].text.len();
            self.streams.files[file].text.clear();
            self.streams.files[file].origin = origin;
            file
        } else {
            if self.streams.files.len() >= MAX_OUTPUT_FILES {
                return Err(self.source_map.error(origin, "output file count exceeded"));
            }
            self.streams.files.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate output file")
            })?;
            self.streams.file_ids.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate output file index")
            })?;
            let file = self.streams.files.len();
            self.streams.files.push(OutputFile {
                path: path.clone(),
                text: String::new(),
                origin,
            });
            self.streams.file_ids.insert(path, file);
            file
        };
        self.streams.outputs[index] = Some(file);
        Ok(())
    }

    pub(super) fn expand_output_tokens(
        &mut self,
        expansion: OutputExpansion<'_>,
        origin: Origin,
    ) -> Result<Vec<TexToken>, CompileError> {
        // A number scanner can already have backed up the final brace of
        // the output routine (e.g. after \shipout\box255). Its exhausted
        // list was popped before backup and must stay off the input stack.
        if self.lookahead.is_none() && matches!(expansion, OutputExpansion::Write(_)) {
            self.restore_exhausted_frame();
        }
        let frame_depth = self.frames.len();
        let pending = self.lookahead;
        let pending_frozen = self.lookahead_frozen;
        self.streams.output_expansion_depth += 1;
        let alignment_state = self.alignment_begin_rescan();
        let result =
            self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
                let context = match expansion {
                    OutputExpansion::Write(tokens) => {
                        engine.back_up_lookahead();
                        // Keep the synthetic closing brace and frozen endwrite
                        // separate from the saved text, as in TeX's write_out.
                        engine
                            .frames
                            .push(InputFrame::EndWrite(WriteEnd::Closing(origin)));
                        engine.prepare_replay(origin)?;
                        engine.frames.push(InputFrame::Write {
                            tokens: Rc::clone(tokens),
                            index: 0,
                        });
                        "write expansion"
                    }
                    OutputExpansion::Special(tokens) => {
                        engine.lookahead = None;
                        let mut raw = Vec::new();
                        raw.try_reserve_exact(tokens.len() + 1).map_err(|_| {
                            engine
                                .source_map
                                .error(origin, "could not allocate special shipout expansion")
                        })?;
                        raw.extend_from_slice(tokens);
                        raw.push(TexToken {
                            kind: TexTokenKind::Character('}', CatCode::EndGroup),
                            origin,
                        });
                        engine.frames.push(InputFrame::Boundary);
                        engine.push_replay(raw, false, origin)?;
                        "special shipout expansion"
                    }
                };
                let output = engine.collect_live_expanded_list_limited(
                    origin,
                    true,
                    context,
                    MAX_WHATSIT_TOKENS,
                )?;
                engine.scan_normal(|engine| {
                    if engine.next_raw()?.is_some() {
                        let recovery = engine
                            .runtime
                            .active_error_recovery()
                            .filter(|_| matches!(expansion, OutputExpansion::Write(_)))
                            .ok_or_else(|| {
                                engine
                                    .source_map
                                    .error(origin, format!("unbalanced group in {context}"))
                            })?;
                        engine.report_unbalanced_write(recovery, origin)?;
                        while engine.next_raw()?.is_some() {}
                    }
                    Ok(())
                })?;
                // After a backed-up marker, TeX leaves the original inserted
                // list visible to later writes until the next input token.
                if matches!(
                    engine.frames.last(),
                    Some(InputFrame::EndWrite(WriteEnd::BackedUp))
                ) {
                    engine.diagnostic_frame = Some(InputFrame::EndWrite(WriteEnd::Exhausted));
                }
                Ok(output)
            });
        self.frames.truncate(frame_depth);
        self.alignment_restore_rescan(alignment_state);
        self.lookahead = pending;
        self.lookahead_frozen = pending_frozen;
        self.streams.output_expansion_depth -= 1;
        result
    }

    fn stream_write_output(
        &mut self,
        index: i64,
        tokens: &Rc<[TexToken]>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if index == 18 {
            return Err(self
                .source_map
                .error(origin, "shell execution through \\write18 is unsupported"));
        }
        let index = if self.runtime.native_bootstrap {
            index
        } else {
            source_output_stream(index)
        };
        let expanded = self.expand_output_tokens(OutputExpansion::Write(tokens), origin)?;
        let mut text = String::new();
        for token in expanded {
            let converted = self.converted_write_token(token.kind, true, true);
            if converted.len() > MAX_OUTPUT_BYTES.saturating_sub(text.len()) {
                return Err(self.source_map.error(origin, "write text budget exceeded"));
            }
            text.try_reserve(converted.len()).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate write text")
            })?;
            text.push_str(&converted);
        }
        let newline = u8::try_from(self.integer_parameters[5])
            .ok()
            .map(char::from);
        let mut printed = String::new();
        printed
            .try_reserve(text.len().min(MAX_OUTPUT_BYTES))
            .map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate printed write text")
            })?;
        for ch in text.chars() {
            let mut encoded = [0_u8; 4];
            let piece = if Some(ch) == newline {
                "\n"
            } else if matches!(ch as u32, 0..=31 | 127) {
                encoded[..2].copy_from_slice(b"^^");
                encoded[2] = (ch as u8) ^ 64;
                std::str::from_utf8(&encoded[..3]).expect("ASCII control escape")
            } else if (!self.runtime.native_bootstrap
                || self.input_mode == super::TexInputMode::ClassicBytes)
                && (128..=255).contains(&(ch as u32))
            {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                encoded[..2].copy_from_slice(b"^^");
                encoded[2] = HEX[(ch as usize) >> 4];
                encoded[3] = HEX[(ch as usize) & 15];
                std::str::from_utf8(&encoded).expect("ASCII high-byte escape")
            } else {
                ch.encode_utf8(&mut encoded)
            };
            if piece.len() >= MAX_OUTPUT_BYTES.saturating_sub(printed.len()) {
                return Err(self.source_map.error(origin, "write text budget exceeded"));
            }
            printed.try_reserve(piece.len() + 1).map_err(|_| {
                self.source_map
                    .error(origin, "could not allocate printed write text")
            })?;
            printed.push_str(piece);
        }
        printed.push('\n');
        let file = usize::try_from(index)
            .ok()
            .filter(|&index| index < 16)
            .and_then(|index| self.streams.outputs[index]);
        if let Some(file) = file {
            if printed.len() > MAX_OUTPUT_BYTES.saturating_sub(self.streams.bytes) {
                return Err(self.source_map.error(origin, "output byte budget exceeded"));
            }
            self.streams.files[file]
                .text
                .try_reserve(printed.len())
                .map_err(|_| {
                    self.source_map
                        .error(origin, "could not allocate output text")
                })?;
            self.streams.bytes += printed.len();
            self.streams.files[file].text.push_str(&printed);
            Ok(())
        } else {
            let printed = printed.trim_end_matches('\n');
            if index < 0 || index == 17 {
                self.queue_log_write(origin, format!("TeX write (log): {printed}"))
            } else {
                self.queue_terminal_output(origin, format!("TeX write: {printed}"))
            }
        }
    }

    pub(super) fn drain_stream_outputs(&mut self) -> Vec<GeneratedFile> {
        self.streams.outputs.fill(None);
        self.streams.file_ids.clear();
        self.streams.bytes = 0;
        std::mem::take(&mut self.streams.files)
            .into_iter()
            .map(|file| GeneratedFile {
                path: file.path,
                text: file.text,
                origin: file.origin,
            })
            .collect()
    }
}
