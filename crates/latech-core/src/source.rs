mod expansions;
mod names;
pub use expansions::ExpansionTraces;
pub(crate) use expansions::{DefinitionIndex, MAX_FORMAT_TRACE_ENTRIES, MAX_TRACE_BYTES};
pub use names::ControlNames;

pub(crate) const SCANTOKENS_SOURCE_PREFIX: &str = "latech:scantokens/";

/// Half-open physical byte offsets into an unchanged source snapshot. Classic
/// input tokens can identify arbitrary bytes, including inside UTF-8 characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// Physical source bytes plus a link into an append-only macro invocation arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Origin {
    pub span: Span,
    pub expansion: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct ExpansionTrace {
    pub call: Origin,
    pub definition: Origin,
    pub name: u32,
}

/// One immutable file in a compilation's global byte-offset address space.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: String,
    /// Original UTF-8 text, or the escaped display of a raw source snapshot.
    /// SourceMap::source_bytes always returns the original physical input.
    pub text: std::rc::Rc<str>,
    pub span: Span,
    pub included_from: Option<Origin>,
}

#[derive(Debug, Clone)]
pub struct RawSourceSnapshot {
    pub source: usize,
    pub text: crate::SourceText,
}

/// A byte input or file-metadata dependency, with its physical source call.
/// SourceMap::metadata_sources distinguishes size-only probes from byte loads.
#[derive(Debug, Clone)]
pub struct BinarySource {
    pub path: String,
    pub byte_len: usize,
    pub loaded_from: Origin,
}

/// One binary dependency used only as a checksum input in the active job.
#[derive(Debug, Clone, Copy)]
pub struct ChecksumSource {
    pub index: usize,
    /// The provider allowed a staged replacement of this exact output.
    pub managed: bool,
}

/// Staged TeX text output. Hosts persist it only after a successful job.
#[derive(Debug, Clone)]
pub struct GeneratedFile {
    pub path: String,
    pub text: String,
    pub origin: Origin,
}

/// A recovered TeX error with its printed context, mapped to the source call.
#[derive(Debug, Clone)]
pub struct RecoveredTexError {
    pub diagnostic: CompileError,
    pub(crate) after_notices: usize,
}

/// A nonfatal TeX log entry, with execution provenance.
#[derive(Debug, Clone)]
pub struct TexLogMessage {
    pub diagnostic: CompileError,
    pub(crate) notice_index: usize,
}

/// How spans move when a [`SourceMap`] releases its reserved addresses.
#[derive(Debug, Clone, Copy)]
pub struct SpanShift {
    after: usize,
    by: usize,
}

impl SpanShift {
    pub fn span(self, span: &mut Span) {
        if span.start >= self.after {
            span.start -= self.by;
            span.end -= self.by;
        }
    }

    pub fn error(self, error: &mut CompileError) {
        self.span(&mut error.span);
        for note in &mut error.notes {
            self.span(&mut note.span);
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct SourceMap {
    pub names: ControlNames,
    pub expansions: ExpansionTraces,
    pub sources: Vec<SourceFile>,
    /// Original non-UTF-8 snapshots, indexed by their ordinary source identity.
    /// The matching SourceFile.text is only their derived Unicode display.
    pub raw_sources: Vec<RawSourceSnapshot>,
    /// This job's main input. A resumed format keeps its existing source spans
    /// and appends the new main file rather than relocating saved origins.
    pub main_source: usize,
    /// Unused addresses after the main input, before the next source. A later
    /// job can continue a preamble there with a longer document.
    pub main_reserve: usize,
    pub binary_sources: Vec<BinarySource>,
    /// First binary dependency belonging to this job. Earlier entries were
    /// retained by a restored format and are always protected at publication.
    pub binary_main: usize,
    /// Binary-source indices recording only file metadata, without byte input.
    pub metadata_sources: Vec<usize>,
    /// Metadata-only dependencies explicitly authorized as managed job outputs.
    pub managed_metadata_sources: Vec<usize>,
    /// Checksummed byte inputs and their replacement eligibility for this job.
    /// Captured formats retain the binary provenance and drop this eligibility.
    pub checksum_sources: Vec<ChecksumSource>,
    /// Source snapshots read through streams rather than executed by input.
    pub stream_sources: Vec<usize>,
    /// Appended source indices of in-memory `\scantokens` files, in source order.
    pub pseudo_sources: Vec<usize>,
    /// Consumed immutable snapshots of this job's staged text outputs.
    /// These retain input provenance without protecting their output destination
    /// against a later auxiliary rewrite in the same job.
    pub generated_sources: Vec<usize>,
    /// Immutable earlier snapshots of explicitly declared managed job outputs.
    /// Hosts may replace their own generated destination, but these remain
    /// protected against collision with a primary PDF or an unrelated output.
    pub managed_sources: Vec<usize>,
    pub generated_files: Vec<GeneratedFile>,
    /// Nonfatal compiler diagnostics and terminal notices.
    pub warnings: Vec<CompileError>,
    /// Log writes and traces in execution order, with the same provenance as warnings.
    pub log_messages: Vec<TexLogMessage>,
    /// Recovered errors retained by an opted-in job, even if it later failed.
    pub recovered_errors: Vec<RecoveredTexError>,
}

impl SourceMap {
    /// Whether this dependency records a file query with no ordinary binary use.
    pub fn is_binary_query(&self, index: usize) -> bool {
        self.metadata_sources.contains(&index)
            || self
                .checksum_sources
                .iter()
                .any(|source| source.index == index)
    }

    /// Whether an exact staged output was authorized to replace this dependency.
    pub fn is_managed_binary_source(&self, index: usize) -> bool {
        (self.metadata_sources.contains(&index) && self.managed_metadata_sources.contains(&index))
            || self
                .checksum_sources
                .iter()
                .any(|source| source.index == index && source.managed)
    }

    pub(crate) fn mark_checksum_source(&mut self, index: usize) {
        self.protect_binary_source(index);
        self.checksum_sources.push(ChecksumSource {
            index,
            managed: false,
        });
    }

    pub(crate) fn manage_binary_query(&mut self, index: usize) {
        if let Some(checksum) = self
            .checksum_sources
            .iter_mut()
            .find(|source| source.index == index)
        {
            checksum.managed = true;
        } else if !self.managed_metadata_sources.contains(&index) {
            self.managed_metadata_sources.push(index);
        }
    }

    /// Change an existing dependency to a protected ordinary byte input.
    pub fn protect_binary_source(&mut self, index: usize) {
        self.metadata_sources.retain(|&source| source != index);
        self.managed_metadata_sources
            .retain(|&source| source != index);
        self.checksum_sources.retain(|source| source.index != index);
    }

    pub(crate) fn push_log_message(&mut self, diagnostic: CompileError) {
        self.log_messages.push(TexLogMessage {
            diagnostic,
            notice_index: self.warnings.len() + self.log_messages.len(),
        });
    }

    /// The ordered execution transcript, with log-only writes retaining the
    /// historical warning label for existing transcript readers.
    pub fn execution_diagnostics(&self) -> impl Iterator<Item = (crate::Severity, &CompileError)> {
        let mut warnings = self.warnings.iter();
        let mut logs = self.log_messages.iter().peekable();
        let mut errors = self.recovered_errors.iter().peekable();
        let mut notice_index = 0;
        std::iter::from_fn(move || {
            if errors
                .peek()
                .is_some_and(|error| error.after_notices <= notice_index)
            {
                return errors
                    .next()
                    .map(|error| (crate::Severity::Error, &error.diagnostic));
            }
            let notice = if logs
                .peek()
                .is_some_and(|log| log.notice_index == notice_index)
            {
                logs.next().map(|log| &log.diagnostic)
            } else {
                warnings.next()
            }?;
            notice_index += 1;
            Some((crate::Severity::Warning, notice))
        })
    }

    /// The current job's main input, independent of its global byte offset.
    pub fn main_source(&self) -> Option<&SourceFile> {
        self.sources.get(self.main_source)
    }

    /// Whether a file borrowed from this map is this job's main input.
    pub fn is_main_source(&self, file: &SourceFile) -> bool {
        self.main_source()
            .is_some_and(|main| std::ptr::eq(main, file))
    }

    /// A source anchor for frontend failures without an executed token.
    pub fn main_origin(&self) -> Origin {
        let start = self.main_source().map_or(0, |file| file.span.start);
        Origin {
            span: Span { start, end: start },
            expansion: None,
        }
    }

    /// Resolve a global span to a file and a physical byte span in that file.
    pub fn locate(&self, span: Span) -> Option<(&SourceFile, Span)> {
        let file = &self.sources[self.source_index(span)?];
        Some((
            file,
            Span {
                start: span.start - file.span.start,
                end: span.end - file.span.start,
            },
        ))
    }

    fn source_index(&self, span: Span) -> Option<usize> {
        let index = self
            .sources
            .partition_point(|file| file.span.start <= span.start)
            .checked_sub(1)?;
        (span.end >= span.start && span.end <= self.sources[index].span.end).then_some(index)
    }

    pub(crate) fn is_pseudo_input(&self, index: usize) -> bool {
        self.pseudo_sources.binary_search(&index).is_ok()
    }

    pub fn source_slice(&self, span: Span) -> Option<&str> {
        let (file, local) = self.locate(span)?;
        if self.raw_sources.is_empty() {
            return file.text.get(local.start..local.end);
        }
        let source = self
            .sources
            .partition_point(|item| item.span.start <= span.start)
            .checked_sub(1)?;
        if let Some(raw) = self.raw_sources.iter().find(|raw| raw.source == source) {
            std::str::from_utf8(raw.text.as_bytes().get(local.start..local.end)?).ok()
        } else {
            file.text.get(local.start..local.end)
        }
    }

    /// Exact physical bytes, including spans inside a UTF-8 character.
    pub fn source_bytes(&self, span: Span) -> Option<&[u8]> {
        let (file, local) = self.locate(span)?;
        if self.raw_sources.is_empty() {
            return file.text.as_bytes().get(local.start..local.end);
        }
        let source = self
            .sources
            .partition_point(|item| item.span.start <= span.start)
            .checked_sub(1)?;
        let bytes = self
            .raw_sources
            .iter()
            .find(|raw| raw.source == source)
            .map_or_else(|| file.text.as_bytes(), |raw| raw.text.as_bytes());
        bytes.get(local.start..local.end)
    }

    pub fn source_text(&self, source: usize) -> Option<crate::SourceText> {
        let file = self.sources.get(source)?;
        Some(
            self.raw_sources
                .iter()
                .find(|raw| raw.source == source)
                .map_or_else(
                    || crate::SourceText::utf8(std::rc::Rc::clone(&file.text)),
                    |raw| raw.text.clone(),
                ),
        )
    }

    /// Record a final staged output consumed by a renderer as generated input.
    pub fn snapshot_generated_file(
        &mut self,
        index: usize,
        included_from: Origin,
    ) -> std::rc::Rc<str> {
        let file = &self.generated_files[index];
        let text = std::rc::Rc::from(file.text.as_str());
        let start = self.next_base();
        let span = Span {
            start,
            end: start + file.text.len(),
        };
        let source = self.push_source(
            file.path.clone(),
            crate::SourceText::utf8(std::rc::Rc::clone(&text)),
            span,
            Some(included_from),
        );
        self.generated_sources.push(source);
        text
    }

    /// The address of the next source.
    pub(crate) fn next_base(&self) -> usize {
        let Some(last) = self.sources.last() else {
            return 0;
        };
        let reserve = if self.sources.len() == self.main_source + 1 {
            self.main_reserve
        } else {
            0
        };
        last.span.end + 1 + reserve
    }

    /// Give the unused addresses back, so that every later source follows the
    /// main input directly. Apply the result to spans stored outside the map.
    /// Only call this after execution. The engine cannot continue on this map.
    pub fn release_reserve(&mut self) -> SpanShift {
        let shift = SpanShift {
            after: self.main_source().map_or(0, |main| main.span.end + 1),
            by: std::mem::take(&mut self.main_reserve),
        };
        if shift.by == 0 {
            return shift;
        }
        self.expansions.shift(shift.after, shift.by);
        for file in &mut self.sources[self.main_source + 1..] {
            shift.span(&mut file.span);
            if let Some(origin) = &mut file.included_from {
                shift.span(&mut origin.span);
            }
        }
        for file in &mut self.binary_sources {
            shift.span(&mut file.loaded_from.span);
        }
        for file in &mut self.generated_files {
            shift.span(&mut file.origin.span);
        }
        let logs = self.log_messages.iter_mut().map(|log| &mut log.diagnostic);
        let recovered = self.recovered_errors.iter_mut();
        let recovered = recovered.map(|error| &mut error.diagnostic);
        for diagnostic in self.warnings.iter_mut().chain(logs).chain(recovered) {
            shift.error(diagnostic);
        }
        shift
    }

    /// Replace the text of the main input within its addresses.
    pub(crate) fn replace_main(&mut self, text: &crate::SourceText) -> Option<()> {
        let main = self.sources.get_mut(self.main_source)?;
        let end = main.span.start.checked_add(text.len())?;
        self.main_reserve = (main.span.end + self.main_reserve).checked_sub(end)?;
        main.span.end = end;
        main.text = std::rc::Rc::clone(text.display_text());
        Some(())
    }

    pub(crate) fn push_source(
        &mut self,
        path: String,
        text: crate::SourceText,
        span: Span,
        included_from: Option<Origin>,
    ) -> usize {
        let source = self.sources.len();
        self.sources.push(SourceFile {
            path,
            text: std::rc::Rc::clone(text.display_text()),
            span,
            included_from,
        });
        if !text.is_utf8() {
            self.raw_sources.push(RawSourceSnapshot { source, text });
        }
        source
    }

    /// Resolve a byte span for Unicode display without changing stored origins.
    /// Individual classic input bytes display over their enclosing character.
    pub fn locate_display(&self, span: Span) -> Option<(&SourceFile, Span)> {
        let (file, mut local) = self.locate(span)?;
        if !self.raw_sources.is_empty() {
            let source = self
                .sources
                .partition_point(|item| item.span.start <= span.start)
                .checked_sub(1)?;
            if let Some(raw) = self.raw_sources.iter().find(|raw| raw.source == source) {
                return Some((file, raw.text.display_span(local)?));
            }
        }
        while !file.text.is_char_boundary(local.start) {
            local.start -= 1;
        }
        while !file.text.is_char_boundary(local.end) {
            local.end += 1;
        }
        Some((file, local))
    }

    /// Attribute a failure to the outer source call, retaining physical and nested origins.
    pub fn error(&self, origin: Origin, message: impl Into<String>) -> CompileError {
        let mut call = origin;
        let mut notes = Vec::new();
        if origin.expansion.is_some() {
            notes.push(TraceNote {
                span: origin.span,
                message: "expanded token originated here".into(),
            });
        }
        for _ in 0..=self.expansions.len() + self.sources.len() {
            if let Some(trace) = call
                .expansion
                .and_then(|id| self.expansions.get(id as usize))
            {
                if notes.len() < 33 {
                    let name = self
                        .names
                        .get(trace.name as usize)
                        .map_or("<unknown>", String::as_str);
                    notes.push(TraceNote {
                        span: trace.definition.span,
                        message: format!("macro {name:?} defined here"),
                    });
                    notes.push(TraceNote {
                        span: trace.call.span,
                        message: format!("while expanding macro {name:?}"),
                    });
                }
                call = trace.call;
                continue;
            }
            if self.pseudo_sources.is_empty() {
                break;
            }
            let Some(index) = self
                .source_index(call.span)
                .filter(|&index| self.is_pseudo_input(index))
            else {
                break;
            };
            let file = &self.sources[index];
            let Some(input) = file
                .included_from
                .filter(|input| input.span.end < file.span.start)
            else {
                break;
            };
            if notes.len() < 33 {
                notes.push(TraceNote {
                    span: call.span,
                    message: "while scanning input produced by \\scantokens".into(),
                });
            }
            call = input;
        }
        CompileError {
            span: call.span,
            message: message.into(),
            notes,
        }
    }
}

/// A half-open UTF-8 display-text range and its source provenance.
#[derive(Debug, Clone, Copy)]
pub struct SourceRun {
    pub output: Span,
    pub origin: Origin,
    /// When true, source and output offsets correspond byte for byte.
    pub linear: bool,
}

impl SourceRun {
    pub fn origin_at(&self, offset: usize) -> Option<Origin> {
        if !(self.output.start..self.output.end).contains(&offset) {
            return None;
        }
        let mut origin = self.origin;
        if self.linear {
            origin.span.start += offset - self.output.start;
            origin.span.end = origin.span.start + 1;
        }
        Some(origin)
    }
}

/// LSP's default UTF-16 coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// Line starts and sparse UTF-16 offsets for one immutable source snapshot.
pub struct LineIndex<'a> {
    source: &'a str,
    starts: Vec<usize>,
    utf16: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    // A word every 256 bytes adds about 3% on 64-bit hosts. Round each
    // checkpoint down to a character boundary, including during lookup.
    const STRIDE: usize = 256;

    pub fn new(source: &'a str) -> Self {
        let mut starts = vec![0];
        let bytes = source.as_bytes();
        for (offset, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && bytes.get(offset + 1) != Some(&b'\n')) {
                starts.push(offset + 1);
            }
        }
        let mut utf16 = Vec::new();
        if !source.is_ascii() {
            utf16.reserve_exact(source.len() / Self::STRIDE + 1);
            let mut units = 0;
            let mut start = 0;
            for byte in (0..=source.len()).step_by(Self::STRIDE) {
                let end = source.floor_char_boundary(byte);
                units += source[start..end].encode_utf16().count();
                utf16.push(units);
                start = end;
            }
        }
        Self {
            source,
            starts,
            utf16,
        }
    }

    /// Allocated index storage, excluding the borrowed source text.
    pub fn storage_bytes(&self) -> usize {
        (self.starts.capacity() + self.utf16.capacity()) * std::mem::size_of::<usize>()
    }

    fn utf16_offset(&self, offset: usize) -> usize {
        let block = offset / Self::STRIDE;
        let start = self.source.floor_char_boundary(block * Self::STRIDE);
        self.utf16[block] + self.source[start..offset].encode_utf16().count()
    }

    /// Returns None for out-of-bounds offsets and offsets inside a UTF-8 character.
    pub fn position(&self, offset: usize) -> Option<Position> {
        if offset > self.source.len() || !self.source.is_char_boundary(offset) {
            return None;
        }
        let line = self.starts.partition_point(|&start| start <= offset) - 1;
        let start = self.starts[line];
        let character = if self.utf16.is_empty() {
            offset - start
        } else if offset - start <= Self::STRIDE {
            self.source[start..offset].encode_utf16().count()
        } else {
            self.utf16_offset(offset) - self.utf16_offset(start)
        };
        Some(Position {
            line: u32::try_from(line).ok()?,
            character: u32::try_from(character).ok()?,
        })
    }
}
use std::{error::Error, fmt};

#[derive(Debug, Clone)]
pub struct CompileError {
    pub span: Span,
    pub message: String,
    pub notes: Vec<TraceNote>,
}

#[derive(Debug, Clone)]
pub struct TraceNote {
    pub span: Span,
    pub message: String,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl Error for CompileError {}

impl From<Box<CompileError>> for CompileError {
    fn from(error: Box<CompileError>) -> Self {
        *error
    }
}
