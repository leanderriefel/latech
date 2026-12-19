//! Native execution services for the source-level LaTeX kernel.
//!
//! Class and package bodies remain ordinary, lazy TeX input. This module only
//! owns the resource/option lifecycle; it never scans ahead through their code.

use super::format_io::{Decoder, Encoder, MAX_COLLECTION, Result as FormatResult};
use super::input_transcript::Boundary;
use super::*;

const MAX_RESOURCES: usize = 256;
const MAX_OPTIONS: usize = 256;
const MAX_HOOK_TOKENS: usize = 65_536;
const MAX_WARNINGS: usize = 256;
const MAX_INITIALIZATION_WARNINGS: usize = 4_096;
const MAX_LOG_WRITES: usize = 4_096;
const MAX_NOTICE_BYTES: usize = 16 * 1024 * 1024;
const WRITE_LOG_PREFIX: &str = "TeX write (log): ";
const KERNEL_DATE: u32 = 20261013;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    DocumentClass,
    LoadClass,
    LoadClassWithOptions,
    UsePackage,
    RequirePackage,
    RequirePackageWithOptions,
    ProvidesClass,
    ProvidesPackage,
    ProvidesFile,
    NeedsTeXFormat,
    PassOptionsToClass,
    PassOptionsToPackage,
    DeclareOption,
    ExecuteOptions,
    ProcessOptions,
    OptionNotUsed,
    SetCurrentOption,
    AtEndOfClass,
    AtEndOfPackage,
    AtBeginDocument,
    AtEndDocument,
    IfClassLoaded,
    IfPackageLoaded,
    IfClassWith,
    IfPackageWith,
    IfClassLater,
    IfPackageLater,
    OptionList,
    PackageError,
    ClassError,
    GenericError,
    PackageWarning,
    ClassWarning,
    GenericWarning,
    PackageInfo,
    ClassInfo,
    GenericInfo,
}

impl Command {
    pub(super) fn expandable(self) -> bool {
        matches!(
            self,
            Self::IfClassLoaded
                | Self::IfPackageLoaded
                | Self::IfClassLater
                | Self::IfPackageLater
                | Self::OptionList
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Kind {
    Class,
    Package,
}

impl Kind {
    fn extension(self) -> &'static str {
        match self {
            Self::Class => "cls",
            Self::Package => "sty",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Package => "package",
        }
    }
}

#[derive(Clone)]
struct OptionHandler {
    name: String,
    body: Vec<TexToken>,
}

#[derive(Clone)]
struct Resource {
    kind: Kind,
    name: String,
    options: Vec<String>,
    declarations: Vec<OptionHandler>,
    default: Option<Vec<TexToken>>,
    end_hook: Vec<TexToken>,
    saved_context: Vec<(Key, Option<Meaning>)>,
    saved_current_option: String,
    saved_at_catcode: CatCode,
    requested_date: Option<u32>,
    supplied_date: Option<u32>,
    supplied: bool,
    processed: bool,
    options_forwarded: bool,
    finishing: bool,
    loaded: bool,
    document_class: bool,
    origin: Origin,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) enabled: bool,
    optional_scan_depth: usize,
    resources: Vec<Resource>,
    resource_ids: HashMap<(Kind, String), usize>,
    current: Vec<usize>,
    passed: HashMap<(Kind, String), Vec<String>>,
    class_options: Vec<String>,
    unused_global: Vec<String>,
    begin_document: Vec<TexToken>,
    end_document: Vec<TexToken>,
    document_class: Option<String>,
    document_started: bool,
    document_ended: bool,
    current_option: String,
    notices: ExecutionNotices,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NoticeKind {
    Warning,
    Terminal,
    LogOnly,
    Input(u8),
}

#[derive(Clone)]
pub(super) struct QueuedNotice {
    pub(super) kind: NoticeKind,
    pub(super) origin: Origin,
    pub(super) diagnostic: CompileError,
}

#[derive(Clone, Default)]
struct ExecutionNotices {
    pending: Vec<QueuedNotice>,
    drained: usize,
    warnings: usize,
    log_writes: usize,
    bytes: usize,
    inline_open: bool,
}

impl ExecutionNotices {
    fn push(
        &mut self,
        kind: NoticeKind,
        source_map: &SourceMap,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        let diagnostic = source_map.error(origin, message);
        let bytes = size_of::<QueuedNotice>()
            + diagnostic.message.capacity()
            + diagnostic.notes.capacity() * size_of::<crate::TraceNote>()
            + diagnostic
                .notes
                .iter()
                .map(|note| note.message.capacity())
                .sum::<usize>();
        if bytes > MAX_NOTICE_BYTES - self.bytes {
            return Err(CompileError {
                message: "TeX execution notices exceed the 16 MiB job budget".into(),
                ..diagnostic
            });
        }
        self.pending
            .try_reserve(1)
            .map_err(|_| source_map.error(origin, "could not allocate TeX execution notices"))?;
        self.pending.push(QueuedNotice {
            kind,
            origin,
            diagnostic,
        });
        self.bytes += bytes;
        self.inline_open = false;
        Ok(())
    }

    fn push_inline(
        &mut self,
        source_map: &SourceMap,
        origin: Origin,
        text: String,
    ) -> Result<(), CompileError> {
        self.push(
            NoticeKind::LogOnly,
            source_map,
            origin,
            format!("{WRITE_LOG_PREFIX}{text}"),
        )?;
        self.inline_open = true;
        Ok(())
    }

    fn append_inline(
        &mut self,
        source_map: &SourceMap,
        origin: Origin,
        text: &str,
    ) -> Result<(), CompileError> {
        let Some(last) = self.pending.last_mut() else {
            return self.push_inline(source_map, origin, text.to_owned());
        };
        if text.len() > MAX_NOTICE_BYTES - self.bytes {
            return Err(
                source_map.error(origin, "TeX execution notices exceed the 16 MiB job budget")
            );
        }
        last.diagnostic
            .message
            .try_reserve(text.len())
            .map_err(|_| source_map.error(origin, "could not allocate TeX execution notices"))?;
        last.diagnostic.message.push_str(text);
        self.bytes += text.len();
        Ok(())
    }

    fn push_input(
        &mut self,
        source_map: &SourceMap,
        origin: Origin,
        boundary: Boundary<'_>,
        interaction: u8,
        line_width: usize,
    ) -> Result<(), CompileError> {
        let kind = NoticeKind::Input(interaction);
        let prefix = if interaction == crate::TexInteractionMode::Batch as u8 {
            "TeX input (log): "
        } else {
            "TeX input: "
        };
        if self.inline_open
            && let Some(last) = self.pending.last_mut()
        {
            let content = last
                .diagnostic
                .message
                .strip_prefix(WRITE_LOG_PREFIX)
                .unwrap_or(&last.diagnostic.message);
            let column = content
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count();
            let (punctuation, name) = boundary.parts(column);
            let appended = punctuation.len() + name.chars().count();
            if column + appended <= line_width && appended <= MAX_NOTICE_BYTES - self.bytes {
                last.diagnostic.message.try_reserve(appended).map_err(|_| {
                    source_map.error(origin, "could not allocate TeX execution notices")
                })?;
                last.diagnostic.message.push_str(punctuation);
                last.diagnostic.message.push_str(name);
                self.bytes += appended;
                if matches!(boundary, Boundary::Close | Boundary::EndJob) {
                    self.inline_open = false;
                }
                return Ok(());
            }
            self.inline_open = false;
        }
        let count = self.drained + self.pending.len();
        if source_map
            .recovered_errors
            .last()
            .is_none_or(|error| error.after_notices != count)
            && let Some(last) = self.pending.last_mut().filter(|notice| notice.kind == kind)
        {
            let text = &mut last.diagnostic.message;
            let column = text[prefix.len()..]
                .rsplit('\n')
                .next()
                .expect("input trace has at least one line")
                .chars()
                .count();
            let (punctuation, name) = boundary.parts(column);
            if column + punctuation.len() + name.chars().count() <= line_width
                && punctuation.len() + name.len() <= text.capacity() - text.len()
            {
                text.push_str(punctuation);
                text.push_str(name);
                return Ok(());
            }
        }

        // Reserve room for appending the remainder of the current printed line.
        let mut text = String::new();
        boundary.write_line(&mut text, line_width);
        let mut message = String::with_capacity(prefix.len() + text.len() + line_width * 4);
        message.push_str(prefix);
        message.push_str(&text);
        self.push(kind, source_map, origin, message)
    }

    fn push_warning(
        &mut self,
        initialization: bool,
        source_map: &SourceMap,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        let limit = if initialization {
            MAX_INITIALIZATION_WARNINGS
        } else {
            MAX_WARNINGS
        };
        if self.warnings >= limit {
            return Err(source_map.error(
                origin,
                format!("LaTeX warning/info count exceeds {limit} per run"),
            ));
        }
        self.push(NoticeKind::Warning, source_map, origin, message)?;
        self.warnings += 1;
        Ok(())
    }

    fn push_log_write(
        &mut self,
        source_map: &SourceMap,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        if self.log_writes >= MAX_LOG_WRITES {
            return Err(source_map.error(
                origin,
                format!("TeX log-only write count exceeds {MAX_LOG_WRITES} per run"),
            ));
        }
        self.push(NoticeKind::LogOnly, source_map, origin, message)?;
        self.log_writes += 1;
        Ok(())
    }
}

impl State {
    pub(super) fn clone_for_preamble(&self) -> Self {
        let mut state = self.clone_for_format();
        state.notices = self.notices.clone();
        // push_input joins file names while there is space on the last log line.
        if let Some(last) = state.notices.pending.last_mut()
            && matches!(last.kind, NoticeKind::Input(_))
        {
            let capacity = self
                .notices
                .pending
                .last()
                .unwrap()
                .diagnostic
                .message
                .capacity();
            let text = &mut last.diagnostic.message;
            text.reserve_exact(capacity - text.len());
        }
        state
    }

    pub(super) fn notice_count(&self) -> usize {
        self.notices.drained + self.notices.pending.len()
    }

    pub(super) fn close_shipout_notice(&mut self, count: usize, closing: &str) -> bool {
        if self.notice_count() != count {
            return false;
        }
        let Some(last) = self.notices.pending.last_mut() else {
            return false;
        };
        // The opening notice was charged for the entire bracketed number.
        last.diagnostic.message.push_str(closing);
        true
    }

    pub(super) fn drained_notice_count(&self) -> usize {
        self.notices.drained
    }

    pub(super) fn take_notices(&mut self) -> Vec<QueuedNotice> {
        let notices = std::mem::take(&mut self.notices.pending);
        self.notices.drained += notices.len();
        self.notices.inline_open = false;
        notices
    }

    /// Loaded resources, option state and future document hooks are part of a
    /// prepared format. A resource execution stack and this job's notices are
    /// not. The caller rejects active loading/document execution first.
    pub(super) fn clone_for_format(&self) -> Self {
        Self {
            enabled: self.enabled,
            optional_scan_depth: 0,
            resources: self.resources.clone(),
            resource_ids: self.resource_ids.clone(),
            current: Vec::new(),
            passed: self.passed.clone(),
            class_options: self.class_options.clone(),
            unused_global: self.unused_global.clone(),
            begin_document: self.begin_document.clone(),
            end_document: self.end_document.clone(),
            document_class: self.document_class.clone(),
            document_started: false,
            document_ended: false,
            current_option: self.current_option.clone(),
            notices: ExecutionNotices::default(),
        }
    }

    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        if self.optional_scan_depth != 0 || !self.current.is_empty() {
            Some("cannot capture a format during native class or package loading")
        } else if self.document_started || self.document_ended {
            Some("cannot capture a format after native document execution has begun")
        } else {
            None
        }
    }

    /// Encode the same retained state as `clone_for_format`. Job-local stacks,
    /// document execution flags and notices have no representation on disk.
    pub(super) fn encode_format(&self, e: &mut Encoder) -> FormatResult<()> {
        self.validate_format_metadata()?;
        e.bool(self.enabled)?;
        e.usize(self.resources.len())?;
        for resource in &self.resources {
            resource.encode_format(e)?;
        }
        // Resource order provides a stable ordering for this inverse index.
        e.usize(self.resource_ids.len())?;
        for (id, resource) in self.resources.iter().enumerate() {
            resource.kind.encode_format(e)?;
            encode_format_text(e, &resource.name, FormatText::ResourceName)?;
            e.usize(id)?;
        }
        if self.passed.len() > MAX_RESOURCES {
            return Err("native LaTeX passed-option resource count exceeds 256".into());
        }
        let mut passed = Vec::new();
        passed
            .try_reserve_exact(self.passed.len())
            .map_err(|_| "could not allocate native LaTeX passed-option order")?;
        passed.extend(self.passed.iter());
        passed.sort_unstable_by(|(left, _), (right, _)| {
            left.0
                .format_tag()
                .cmp(&right.0.format_tag())
                .then_with(|| left.1.cmp(&right.1))
        });
        e.usize(passed.len())?;
        for ((kind, name), options) in passed {
            kind.encode_format(e)?;
            encode_format_text(e, name, FormatText::ResourceName)?;
            encode_format_strings(e, options, MAX_OPTIONS, FormatText::Option)?;
        }
        encode_format_strings(e, &self.class_options, MAX_OPTIONS, FormatText::Option)?;
        // OptionNotUsed can retain additional CurrentOption values; unlike
        // requested option lists, this collection has no 256-entry limit.
        encode_format_strings(
            e,
            &self.unused_global,
            MAX_COLLECTION,
            FormatText::UnusedOption,
        )?;
        encode_format_tokens(e, &self.begin_document)?;
        encode_format_tokens(e, &self.end_document)?;
        e.bool(self.document_class.is_some())?;
        if let Some(name) = &self.document_class {
            encode_format_text(e, name, FormatText::ResourceName)?;
        }
        encode_format_text(e, &self.current_option, FormatText::Argument)
    }

    pub(super) fn decode_format(d: &mut Decoder<'_>) -> FormatResult<Self> {
        let enabled = d.bool()?;
        let count = d.count(MAX_RESOURCES, 79)?;
        let mut resources = d.vector(count)?;
        for _ in 0..count {
            let resource = Resource::decode_format(d)?;
            if resources.iter().any(|existing: &Resource| {
                existing.kind == resource.kind && existing.name == resource.name
            }) {
                return d.fail("duplicate native LaTeX resource");
            }
            resources.push(resource);
        }
        let count = d.count(MAX_RESOURCES, 17)?;
        if count != resources.len() {
            return d.fail("inconsistent native LaTeX resource index length");
        }
        let mut resource_ids = decode_format_map(d, count)?;
        for _ in 0..count {
            let key = (
                Kind::decode_format(d)?,
                decode_format_text(d, FormatText::ResourceName)?,
            );
            let id = d.usize()?;
            if resources
                .get(id)
                .is_none_or(|resource| resource.kind != key.0 || resource.name != key.1)
            {
                return d.fail("inconsistent native LaTeX resource ID");
            }
            if resource_ids.insert(key, id).is_some() {
                return d.fail("duplicate native LaTeX resource index key");
            }
        }
        let count = d.count(MAX_RESOURCES, 17)?;
        let mut passed = decode_format_map(d, count)?;
        for _ in 0..count {
            let key = (
                Kind::decode_format(d)?,
                decode_format_text(d, FormatText::ResourceName)?,
            );
            let options = decode_format_strings(d, MAX_OPTIONS, FormatText::Option)?;
            if passed.insert(key, options).is_some() {
                return d.fail("duplicate native LaTeX passed-option key");
            }
        }
        let class_options = decode_format_strings(d, MAX_OPTIONS, FormatText::Option)?;
        let unused_global = decode_format_strings(d, MAX_COLLECTION, FormatText::UnusedOption)?;
        let begin_document = decode_format_tokens(d)?;
        let end_document = decode_format_tokens(d)?;
        let document_class = if d.bool()? {
            Some(decode_format_text(d, FormatText::ResourceName)?)
        } else {
            None
        };
        let current_option = decode_format_text(d, FormatText::Argument)?;
        let state = Self {
            enabled,
            resources,
            resource_ids,
            passed,
            class_options,
            unused_global,
            begin_document,
            end_document,
            document_class,
            current_option,
            ..Self::default()
        };
        if let Err(message) = state.validate_format_metadata() {
            return d.fail(&message);
        }
        Ok(state)
    }

    fn validate_format_metadata(&self) -> FormatResult<()> {
        if let Some(message) = self.format_boundary_error() {
            return Err(message.into());
        }
        if self.resources.len() > MAX_RESOURCES || self.resource_ids.len() != self.resources.len() {
            return Err("inconsistent native LaTeX resource index length".into());
        }
        for (id, resource) in self.resources.iter().enumerate() {
            if !self.resource_ids.iter().any(|((kind, name), mapped_id)| {
                *kind == resource.kind && *name == resource.name && *mapped_id == id
            }) {
                return Err("inconsistent native LaTeX resource ID".into());
            }
        }
        let mut document_classes = self
            .resources
            .iter()
            .filter(|resource| resource.document_class);
        match (&self.document_class, document_classes.next()) {
            (None, None) if self.class_options.is_empty() => {}
            (Some(name), Some(resource))
                if resource.kind == Kind::Class
                    && *name == resource.name
                    && self.class_options == resource.options => {}
            _ => return Err("inconsistent native LaTeX document class".into()),
        }
        if document_classes.next().is_some() {
            return Err("multiple native LaTeX document classes".into());
        }
        Ok(())
    }
}

impl Kind {
    fn format_tag(self) -> u8 {
        match self {
            Self::Class => 0,
            Self::Package => 1,
        }
    }

    fn encode_format(self, e: &mut Encoder) -> FormatResult<()> {
        e.u8(self.format_tag())
    }

    fn decode_format(d: &mut Decoder<'_>) -> FormatResult<Self> {
        match d.u8()? {
            0 => Ok(Self::Class),
            1 => Ok(Self::Package),
            _ => d.fail("invalid native LaTeX resource kind"),
        }
    }
}

impl Resource {
    fn encode_format(&self, e: &mut Encoder) -> FormatResult<()> {
        self.validate_format_metadata()?;
        self.kind.encode_format(e)?;
        encode_format_text(e, &self.name, FormatText::ResourceName)?;
        encode_format_strings(e, &self.options, MAX_OPTIONS, FormatText::Option)?;
        e.usize(self.declarations.len())?;
        for handler in &self.declarations {
            encode_format_text(e, &handler.name, FormatText::DeclaredOption)?;
            encode_format_tokens(e, &handler.body)?;
        }
        e.bool(self.default.is_some())?;
        if let Some(tokens) = &self.default {
            encode_format_tokens(e, tokens)?;
        }
        encode_format_tokens(e, &self.end_hook)?;
        e.usize(self.saved_context.len())?;
        for (key, meaning) in &self.saved_context {
            e.key(*key)?;
            e.bool(meaning.is_some())?;
            if let Some(meaning) = meaning {
                e.meaning(meaning)?;
            }
        }
        encode_format_text(e, &self.saved_current_option, FormatText::Argument)?;
        e.u8(self.saved_at_catcode as u8)?;
        encode_format_date(e, self.requested_date)?;
        encode_format_date(e, self.supplied_date)?;
        e.bool(self.supplied)?;
        e.bool(self.processed)?;
        e.bool(self.options_forwarded)?;
        e.bool(self.finishing)?;
        e.bool(self.loaded)?;
        e.bool(self.document_class)?;
        e.origin(self.origin)
    }

    fn decode_format(d: &mut Decoder<'_>) -> FormatResult<Self> {
        let kind = Kind::decode_format(d)?;
        let name = decode_format_text(d, FormatText::ResourceName)?;
        let options = decode_format_strings(d, MAX_OPTIONS, FormatText::Option)?;
        let count = d.count(MAX_OPTIONS, 16)?;
        let mut declarations = d.vector(count)?;
        for _ in 0..count {
            let name = decode_format_text(d, FormatText::DeclaredOption)?;
            if declarations
                .iter()
                .any(|handler: &OptionHandler| handler.name == name)
            {
                return d.fail("duplicate native LaTeX option declaration");
            }
            declarations.push(OptionHandler {
                name,
                body: decode_format_tokens(d)?,
            });
        }
        let default = if d.bool()? {
            Some(decode_format_tokens(d)?)
        } else {
            None
        };
        let end_hook = decode_format_tokens(d)?;
        let count = d.count(4, 1)?;
        let mut saved_context = d.vector(count)?;
        for _ in 0..count {
            let key = d.key()?;
            if saved_context
                .iter()
                .any(|(existing, _): &(Key, Option<Meaning>)| *existing == key)
            {
                return d.fail("duplicate native LaTeX saved-context key");
            }
            let meaning = if d.bool()? { Some(d.meaning()?) } else { None };
            saved_context.push((key, meaning));
        }
        let saved_current_option = decode_format_text(d, FormatText::Argument)?;
        let saved_at_catcode = CatCode::from_number(u32::from(d.u8()?))
            .ok_or("native format contains an invalid saved LaTeX category code")?;
        let resource = Self {
            kind,
            name,
            options,
            declarations,
            default,
            end_hook,
            saved_context,
            saved_current_option,
            saved_at_catcode,
            requested_date: decode_format_date(d)?,
            supplied_date: decode_format_date(d)?,
            supplied: d.bool()?,
            processed: d.bool()?,
            options_forwarded: d.bool()?,
            finishing: d.bool()?,
            loaded: d.bool()?,
            document_class: d.bool()?,
            origin: d.origin()?,
        };
        if let Err(message) = resource.validate_format_metadata() {
            return d.fail(&message);
        }
        Ok(resource)
    }

    fn validate_format_metadata(&self) -> FormatResult<()> {
        if !self.loaded || !self.finishing {
            return Err("native LaTeX format contains an active resource".into());
        }
        if self.document_class && self.kind != Kind::Class
            || self.supplied_date.is_some() && !self.supplied
            || self.kind == Kind::Package
                && !self.processed
                && !self.options_forwarded
                && !self.options.is_empty()
        {
            return Err("inconsistent native LaTeX resource state".into());
        }
        if self.declarations.len() > MAX_OPTIONS || self.saved_context.len() > 4 {
            return Err("excessive native LaTeX resource context or declarations".into());
        }
        for (index, handler) in self.declarations.iter().enumerate() {
            if self.declarations[..index]
                .iter()
                .any(|existing| existing.name == handler.name)
            {
                return Err("duplicate native LaTeX option declaration".into());
            }
        }
        for (index, (key, _)) in self.saved_context.iter().enumerate() {
            if self.saved_context[..index]
                .iter()
                .any(|(existing, _)| existing == key)
            {
                return Err("duplicate native LaTeX saved-context key".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum FormatText {
    ResourceName,
    Option,
    DeclaredOption,
    UnusedOption,
    Argument,
}

impl FormatText {
    fn max_bytes(self) -> usize {
        match self {
            Self::ResourceName | Self::Option => 4096,
            Self::DeclaredOption | Self::UnusedOption | Self::Argument => 16_384,
        }
    }

    fn valid(self, value: &str) -> bool {
        value.len() <= self.max_bytes()
            && value.trim() == value
            && (matches!(self, Self::Argument) || !value.is_empty())
            && match self {
                Self::ResourceName => !value
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, ',' | '[' | ']' | '{' | '}')),
                Self::Option | Self::DeclaredOption => !value.contains(','),
                Self::UnusedOption | Self::Argument => true,
            }
    }
}

fn encode_format_text(e: &mut Encoder, value: &str, kind: FormatText) -> FormatResult<()> {
    if !kind.valid(value) {
        return Err("invalid native LaTeX resource or option text".into());
    }
    e.string(value)
}

fn decode_format_text(d: &mut Decoder<'_>, kind: FormatText) -> FormatResult<String> {
    // Bound the wire slice before allocating, rather than reading a potentially
    // 256 MiB String and checking its native argument limit afterwards.
    let bytes = d.bytes(kind.max_bytes())?;
    let value =
        std::str::from_utf8(bytes).map_err(|_| "native LaTeX format contains invalid UTF-8")?;
    if !kind.valid(value) {
        return d.fail("invalid native LaTeX resource or option text");
    }
    d.claim(value.len())?;
    let mut result = String::new();
    result
        .try_reserve_exact(value.len())
        .map_err(|_| "could not allocate native LaTeX resource or option text")?;
    result.push_str(value);
    Ok(result)
}

fn encode_format_strings(
    e: &mut Encoder,
    values: &[String],
    maximum: usize,
    kind: FormatText,
) -> FormatResult<()> {
    if values.len() > maximum {
        return Err("native LaTeX option collection exceeds its limit".into());
    }
    let mut sorted = Vec::new();
    sorted
        .try_reserve_exact(values.len())
        .map_err(|_| "could not allocate native LaTeX option validation")?;
    sorted.extend(values.iter().map(String::as_str));
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("duplicate native LaTeX option".into());
    }
    e.usize(values.len())?;
    for value in values {
        encode_format_text(e, value, kind)?;
    }
    Ok(())
}

fn decode_format_strings(
    d: &mut Decoder<'_>,
    maximum: usize,
    kind: FormatText,
) -> FormatResult<Vec<String>> {
    let count = d.count(maximum, 8)?;
    let mut values = d.vector(count)?;
    for _ in 0..count {
        values.push(decode_format_text(d, kind)?);
    }
    let mut sorted = d.vector(count)?;
    sorted.extend(values.iter().map(String::as_str));
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return d.fail("duplicate native LaTeX option");
    }
    Ok(values)
}

fn encode_format_tokens(e: &mut Encoder, tokens: &[TexToken]) -> FormatResult<()> {
    if tokens.len() > MAX_HOOK_TOKENS {
        return Err("native LaTeX hook or handler exceeds 65536 tokens".into());
    }
    e.usize(tokens.len())?;
    for &token in tokens {
        e.token(token)?;
    }
    Ok(())
}

fn decode_format_tokens(d: &mut Decoder<'_>) -> FormatResult<Vec<TexToken>> {
    let count = d.count(MAX_HOOK_TOKENS, 21)?;
    let mut tokens = d.vector(count)?;
    for _ in 0..count {
        tokens.push(d.token()?);
    }
    Ok(tokens)
}

fn decode_format_map<K: Eq + std::hash::Hash, V>(
    d: &mut Decoder<'_>,
    count: usize,
) -> FormatResult<HashMap<K, V>> {
    // Include bucket metadata, spare capacity and the minimum bucket allocation.
    let bytes = std::mem::size_of::<(K, V)>()
        .checked_add(std::mem::size_of::<usize>())
        .and_then(|size| {
            count
                .checked_add(2)
                .and_then(|count| size.checked_mul(count))
        })
        .and_then(|size| size.checked_mul(2))
        .ok_or("native LaTeX format map allocation overflow")?;
    d.claim(bytes)?;
    let mut values = HashMap::new();
    values
        .try_reserve(count)
        .map_err(|_| "could not allocate native LaTeX format map")?;
    Ok(values)
}

fn encode_format_date(e: &mut Encoder, value: Option<u32>) -> FormatResult<()> {
    e.bool(value.is_some())?;
    if let Some(value) = value {
        if !valid_format_date(value) {
            return Err("invalid native LaTeX version date".into());
        }
        e.u32(value)?;
    }
    Ok(())
}

fn decode_format_date(d: &mut Decoder<'_>) -> FormatResult<Option<u32>> {
    if !d.bool()? {
        return Ok(None);
    }
    let value = d.u32()?;
    if !valid_format_date(value) {
        return d.fail("invalid native LaTeX version date");
    }
    Ok(Some(value))
}

fn valid_format_date(value: u32) -> bool {
    let year = value / 10000;
    let month = value / 100 % 100;
    let day = value % 100;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=9999).contains(&year) && day != 0 && day <= last
}

impl TexEngine<'_> {
    pub(super) fn queue_image_warning(
        &mut self,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        self.latex
            .notices
            .push(NoticeKind::Warning, &self.source_map, origin, message)
    }

    pub(super) fn queue_transcript_text(
        &mut self,
        origin: Origin,
        command: &str,
        text: &str,
    ) -> Result<(), CompileError> {
        // Deferred writes use the interaction mode at shipout.
        if self.byte_character_codes()
            && self.runtime.format_interaction_mode() == crate::TexInteractionMode::Batch as u8
        {
            self.queue_log_diagnostic(origin, format!("TeX {command} (log): {text}"))
        } else {
            self.queue_terminal_output(origin, format!("TeX {command}: {text}"))
        }
    }

    pub(super) fn queue_terminal_output(
        &mut self,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        self.latex
            .notices
            .push(NoticeKind::Terminal, &self.source_map, origin, message)
    }

    pub(super) fn queue_log_write(
        &mut self,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        self.latex
            .notices
            .push_log_write(&self.source_map, origin, message)
    }

    pub(super) fn queue_log_diagnostic(
        &mut self,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        self.latex
            .notices
            .push(NoticeKind::LogOnly, &self.source_map, origin, message)
    }

    pub(super) fn queue_inline_fragment(
        &mut self,
        origin: Origin,
        text: &str,
    ) -> Result<(), CompileError> {
        if self.latex.notices.inline_open && !self.latex.notices.pending.is_empty() {
            self.latex
                .notices
                .append_inline(&self.source_map, origin, text)
        } else {
            self.latex
                .notices
                .push_inline(&self.source_map, origin, text.to_owned())
        }
    }

    pub(super) fn queue_input_boundary(
        &mut self,
        origin: Origin,
        boundary: Boundary<'_>,
    ) -> Result<(), CompileError> {
        self.latex.notices.push_input(
            &self.source_map,
            origin,
            boundary,
            self.runtime.format_interaction_mode(),
            self.runtime.max_print_line,
        )
    }

    pub(super) fn queue_execution_warning(
        &mut self,
        origin: Origin,
        message: String,
    ) -> Result<(), CompileError> {
        self.latex.notices.push_warning(
            self.runtime.initialization,
            &self.source_map,
            origin,
            message,
        )
    }

    /// Optional-argument lookahead must stop at the resource EOF callback. An
    /// argument scanner cannot finish the surrounding command's own resource.
    pub(super) fn latex_callback_deferred(&mut self) -> bool {
        if self.latex.optional_scan_depth != 0 {
            self.set_catcode('@', CatCode::Letter);
            true
        } else {
            false
        }
    }

    /// Execute the bundled source kernel at the beginning of an article build.
    /// Raw token/expansion consumers deliberately remain unbootstrapped.
    pub fn enable_latex(&mut self) -> Result<(), CompileError> {
        if self.latex.enabled {
            return Err(self.source_map.error(
                self.source_map.main_origin(),
                "native LaTeX kernel initialized twice",
            ));
        }
        self.latex.enabled = true;
        let origin = Origin {
            span: Span {
                start: self.source_base,
                end: self.source_base,
            },
            expansion: None,
        };
        self.input_package("latech-kernel.ltx", origin)
    }

    pub(super) fn register_latex_primitives(&mut self) {
        use Command::*;
        for (name, command) in [
            ("documentclass", DocumentClass),
            ("LoadClass", LoadClass),
            ("LoadClassWithOptions", LoadClassWithOptions),
            ("usepackage", UsePackage),
            ("RequirePackage", RequirePackage),
            ("RequirePackageWithOptions", RequirePackageWithOptions),
            ("ProvidesClass", ProvidesClass),
            ("ProvidesPackage", ProvidesPackage),
            ("ProvidesFile", ProvidesFile),
            ("NeedsTeXFormat", NeedsTeXFormat),
            ("PassOptionsToClass", PassOptionsToClass),
            ("PassOptionsToPackage", PassOptionsToPackage),
            ("DeclareOption", DeclareOption),
            ("ExecuteOptions", ExecuteOptions),
            ("ProcessOptions", ProcessOptions),
            ("OptionNotUsed", OptionNotUsed),
            ("AtEndOfClass", AtEndOfClass),
            ("AtEndOfPackage", AtEndOfPackage),
            ("AtBeginDocument", AtBeginDocument),
            ("AtEndDocument", AtEndDocument),
            ("@ifclassloaded", IfClassLoaded),
            ("@ifpackageloaded", IfPackageLoaded),
            ("@ifclasswith", IfClassWith),
            ("@ifpackagewith", IfPackageWith),
            ("@ifclasslater", IfClassLater),
            ("@ifpackagelater", IfPackageLater),
            ("IfClassLoadedTF", IfClassLoaded),
            ("IfPackageLoadedTF", IfPackageLoaded),
            ("IfClassLoadedWithOptionsTF", IfClassWith),
            ("IfPackageLoadedWithOptionsTF", IfPackageWith),
            ("IfClassAtLeastTF", IfClassLater),
            ("IfPackageAtLeastTF", IfPackageLater),
            ("@ptionlist", OptionList),
            ("PackageError", PackageError),
            ("ClassError", ClassError),
            ("GenericError", GenericError),
            ("PackageWarning", PackageWarning),
            ("PackageWarningNoLine", PackageWarning),
            ("ClassWarning", ClassWarning),
            ("ClassWarningNoLine", ClassWarning),
            ("GenericWarning", GenericWarning),
            ("PackageInfo", PackageInfo),
            ("ClassInfo", ClassInfo),
            ("GenericInfo", GenericInfo),
        ] {
            // The source kernel aliases the public API to these private names.
            // Public names are installed too for raw engine/expand consumers.
            let private = format!("latech@{name}");
            for registered in [name, private.as_str()] {
                let id = self.intern(registered);
                self.bindings.insert(
                    Key::Control(id),
                    Meaning::Primitive(Primitive::Latex(command)),
                );
            }
        }
        let id = self.intern("latech@setcurrentoption");
        self.bindings.insert(
            Key::Control(id),
            Meaning::Primitive(Primitive::Latex(SetCurrentOption)),
        );
    }

    pub(super) fn execute_latex(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        use Command::*;
        match command {
            DocumentClass
            | LoadClass
            | LoadClassWithOptions
            | UsePackage
            | RequirePackage
            | RequirePackageWithOptions => self.latex_load(command, origin),
            ProvidesClass | ProvidesPackage | ProvidesFile => self.latex_provides(command, origin),
            NeedsTeXFormat => {
                self.latex_require_preamble(origin)?;
                let format = self.latex_text_argument(origin)?;
                if format != "LaTeX2e" {
                    return Err(self.source_map.error(
                        origin,
                        format!(
                            "unsupported TeX format '{format}'; this native kernel requires LaTeX2e"
                        ),
                    ));
                }
                if let Some(date) = self.latex_optional_text(origin)? {
                    let date = self.latex_date(&date, origin)?;
                    if date > KERNEL_DATE {
                        return Err(self.source_map.error(
                            origin,
                            "requested LaTeX kernel date is newer than this native kernel",
                        ));
                    }
                }
                Ok(())
            }
            PassOptionsToClass | PassOptionsToPackage => {
                self.latex_require_preamble(origin)?;
                let options_text = self.latex_text_argument(origin)?;
                let options = self.latex_options(&options_text, origin)?;
                let name = self.latex_text_argument(origin)?;
                let kind = if command == PassOptionsToClass {
                    Kind::Class
                } else {
                    Kind::Package
                };
                self.latex_validate_name(&name, origin)?;
                let key = (kind, name.clone());
                if !self.latex.passed.contains_key(&key) && self.latex.passed.len() >= MAX_RESOURCES
                {
                    return Err(self
                        .source_map
                        .error(origin, "passed-option resource count exceeds 256"));
                }
                if let Some(&resource) = self.latex.resource_ids.get(&key)
                    && options
                        .iter()
                        .any(|option| !self.latex.resources[resource].options.contains(option))
                {
                    return Err(self.source_map.error(
                        origin,
                        format!("option clash for already loaded {} '{name}'", kind.label()),
                    ));
                }
                let passed = self.latex.passed.entry(key).or_default();
                for option in options {
                    if !passed.contains(&option) {
                        passed.push(option);
                    }
                }
                if passed.len() > MAX_OPTIONS {
                    return Err(self
                        .source_map
                        .error(origin, "passed option count exceeds 256"));
                }
                Ok(())
            }
            DeclareOption => self.latex_declare_option(origin),
            ExecuteOptions => self.latex_execute_options(origin),
            ProcessOptions => self.latex_process_options(origin),
            SetCurrentOption => {
                let option = self.latex_text_argument(origin)?;
                self.latex.current_option.clone_from(&option);
                self.latex_context_macro("CurrentOption", &option, origin);
                Ok(())
            }
            OptionNotUsed => {
                let current = self.latex_current(origin)?;
                if self.latex.resources[current].kind == Kind::Class {
                    let option = self.latex.current_option.clone();
                    if !option.is_empty() && !self.latex.unused_global.contains(&option) {
                        self.latex.unused_global.push(option);
                    }
                    Ok(())
                } else {
                    Err(self.source_map.error(
                        origin,
                        format!(
                            "unknown option '{}' for package '{}'",
                            self.latex.current_option, self.latex.resources[current].name
                        ),
                    ))
                }
            }
            AtEndOfClass | AtEndOfPackage => {
                let current = self.latex_current(origin)?;
                // LaTeX makes these aliases of the same current-resource hook.
                if self.latex.resources[current].finishing {
                    return Err(self.source_map.error(
                        origin,
                        "cannot add an end hook while that resource is finishing",
                    ));
                }
                let body = self.latex_body_argument(origin)?;
                self.latex_append_resource_hook(current, body, origin)
            }
            AtBeginDocument | AtEndDocument => {
                if command == AtBeginDocument && self.latex.document_started
                    || self.latex.document_ended
                {
                    return Err(self
                        .source_map
                        .error(origin, "document hook registered after its execution point"));
                }
                let body = self.latex_body_argument(origin)?;
                let hook = if command == AtBeginDocument {
                    &mut self.latex.begin_document
                } else {
                    &mut self.latex.end_document
                };
                if hook.len() + body.len() > MAX_HOOK_TOKENS {
                    return Err(self
                        .source_map
                        .error(origin, "document hook token count exceeds 65536"));
                }
                hook.extend(body);
                Ok(())
            }
            IfClassLoaded | IfPackageLoaded | IfClassWith | IfPackageWith | IfClassLater
            | IfPackageLater => self.latex_query(command, origin),
            OptionList => {
                let filename = self.latex_text_argument(origin)?;
                let (kind, name) = if let Some(name) = filename.strip_suffix(".cls") {
                    (Kind::Class, name)
                } else if let Some(name) = filename.strip_suffix(".sty") {
                    (Kind::Package, name)
                } else {
                    return Err(self.source_map.error(
                        origin,
                        "option-list lookup requires a .cls or .sty resource name",
                    ));
                };
                let options = self
                    .latex
                    .resource_ids
                    .get(&(kind, name.to_owned()))
                    .map(|&id| self.latex.resources[id].options.join(","))
                    .unwrap_or_default();
                let tokens = self.latex_text_tokens(&options, origin);
                self.push_replay(tokens, false, origin)
            }
            PackageError | ClassError | GenericError | PackageWarning | ClassWarning
            | GenericWarning | PackageInfo | ClassInfo | GenericInfo => {
                self.latex_message(command, origin)
            }
        }
    }

    /// Queue a standard document hook at the frontend's actual environment
    /// boundary. The hook's TeX code executes before the frontend continues.
    pub fn queue_latex_hook(&mut self, name: &str, origin: Origin) -> Result<(), CompileError> {
        let tokens = match name {
            "begindocument" | "AtBeginDocument" => {
                if self.latex.document_started {
                    return Err(self
                        .source_map
                        .error(origin, "document begin hook executed twice"));
                }
                self.latex.document_started = true;
                if !self.latex.unused_global.is_empty() {
                    self.latex.notices.push_warning(
                        self.runtime.initialization,
                        &self.source_map,
                        origin,
                        format!(
                            "unused global option(s): {}",
                            self.latex.unused_global.join(", ")
                        ),
                    )?;
                }
                std::mem::take(&mut self.latex.begin_document)
            }
            "enddocument" | "AtEndDocument" => {
                if !self.latex.document_started || self.latex.document_ended {
                    return Err(self
                        .source_map
                        .error(origin, "document end hook executed out of order"));
                }
                self.latex.document_ended = true;
                std::mem::take(&mut self.latex.end_document)
            }
            _ => {
                return Err(self
                    .source_map
                    .error(origin, format!("unknown native LaTeX hook '{name}'")));
            }
        };
        self.push_replay(tokens, false, origin)
    }

    /// Drain the legacy nonfatal transcript, including log-only writes, with
    /// their physical and expansion origins.
    pub fn take_latex_warnings(&mut self) -> Vec<(Origin, String)> {
        self.latex
            .take_notices()
            .into_iter()
            .map(|notice| (notice.origin, notice.diagnostic.message))
            .collect()
    }

    #[cold]
    #[inline(never)]
    pub(super) fn finish_latex(
        &mut self,
        resource: usize,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.check_native_callback_boundary(origin, "class/package finalization")?;
        if self.latex.current.last().copied() != Some(resource) {
            return Err(self.source_map.error(
                origin,
                "class/package execution stack did not restore its loading context",
            ));
        }
        if !self.latex.resources[resource].finishing {
            self.latex.resources[resource].finishing = true;
            let hook = std::mem::take(&mut self.latex.resources[resource].end_hook);
            if !hook.is_empty() {
                self.set_catcode('@', CatCode::Letter);
                self.latex_stage_lookahead();
                self.frames
                    .push(InputFrame::LatexReturn { resource, origin });
                return self.push_replay(hook, false, origin);
            }
        }
        let entry = &mut self.latex.resources[resource];
        if entry.kind == Kind::Package
            && !entry.processed
            && !entry.options_forwarded
            && !entry.options.is_empty()
        {
            return Err(self.source_map.error(
                entry.origin,
                format!(
                    "unknown unprocessed option(s) '{}' for package '{}'",
                    entry.options.join(", "),
                    entry.name
                ),
            ));
        }
        if let Some(requested) = entry.requested_date
            && entry
                .supplied_date
                .is_none_or(|supplied| supplied < requested)
        {
            self.latex.notices.push_warning(
                self.runtime.initialization,
                &self.source_map,
                entry.origin,
                format!(
                    "requested {} '{}' dated {}; source supplies {}",
                    entry.kind.label(),
                    entry.name,
                    format_date(requested),
                    entry
                        .supplied_date
                        .map(format_date)
                        .unwrap_or_else(|| "no version date".to_owned())
                ),
            )?;
        }
        let marker = entry.document_class;
        let saved_current_option = std::mem::take(&mut entry.saved_current_option);
        let saved_at_catcode = entry.saved_at_catcode;
        entry.loaded = true;
        let saved = std::mem::take(&mut entry.saved_context);
        self.latex.current.pop();
        for (key, meaning) in saved {
            if let Some(meaning) = meaning {
                self.bindings.insert(key, meaning);
            } else {
                self.bindings.remove(&key);
            }
        }
        self.latex.current_option = saved_current_option;
        self.set_catcode('@', saved_at_catcode);
        if marker {
            let id = self.intern("latech@classloaded");
            self.push_replay(
                vec![TexToken {
                    kind: TexTokenKind::Control(id),
                    origin,
                }],
                false,
                origin,
            )?;
        }
        Ok(())
    }

    fn latex_require_preamble(&self, origin: Origin) -> Result<(), CompileError> {
        if self.latex.document_started {
            Err(self.source_map.error(
                origin,
                "LaTeX preamble-only command used after \\begin{document}",
            ))
        } else {
            Ok(())
        }
    }

    fn latex_current(&self, origin: Origin) -> Result<usize, CompileError> {
        self.latex.current.last().copied().ok_or_else(|| {
            self.source_map.error(
                origin,
                "LaTeX option/resource command used outside a class or package",
            )
        })
    }

    fn latex_stage_lookahead(&mut self) {
        if let Some(pending) = self.lookahead.take() {
            self.frames.push(InputFrame::Replay {
                tokens: Rc::from([pending]),
                index: 0,
                frozen: self.lookahead_frozen,
            });
        }
    }

    fn latex_body_argument(&mut self, origin: Origin) -> Result<Vec<TexToken>, CompileError> {
        let first = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing braced LaTeX argument")
        })?;
        if !matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(first.origin, "expected braced LaTeX argument"));
        }
        self.read_body(first.origin)
    }

    fn latex_text_argument(&mut self, origin: Origin) -> Result<String, CompileError> {
        let body = self.latex_body_argument(origin)?;
        self.latex_expand_text(body, origin)
    }

    fn latex_expand_text(
        &mut self,
        body: Vec<TexToken>,
        origin: Origin,
    ) -> Result<String, CompileError> {
        let body = self.expand_definition(body, origin)?;
        let mut text = String::new();
        for token in body {
            match token.kind {
                TexTokenKind::Space => text.push(' '),
                TexTokenKind::Character(
                    ch,
                    CatCode::Letter | CatCode::Other | CatCode::Subscript,
                ) => text.push(ch),
                _ => {
                    return Err(self.source_map.error(
                        token.origin,
                        "LaTeX resource/option argument must expand to plain characters",
                    ));
                }
            }
            if text.len() > 16_384 {
                return Err(self
                    .source_map
                    .error(origin, "LaTeX resource/option argument exceeds 16384 bytes"));
            }
        }
        Ok(text.trim().to_owned())
    }

    fn latex_optional_text(&mut self, origin: Origin) -> Result<Option<String>, CompileError> {
        self.latex.optional_scan_depth += 1;
        let result = self.latex_optional_text_inner(origin);
        self.latex.optional_scan_depth -= 1;
        result
    }

    fn latex_optional_text_inner(
        &mut self,
        origin: Origin,
    ) -> Result<Option<String>, CompileError> {
        let Some(first) = self.next_nonspace_raw()? else {
            return Ok(None);
        };
        if !matches!(first.kind, TexTokenKind::Character('[', CatCode::Other)) {
            self.unread(first);
            return Ok(None);
        }
        let body = self.scan_delimited_argument(
            origin,
            &[TexTokenKind::Character(']', CatCode::Other)],
            true,
        )?;
        self.latex_expand_text(body.as_ref().to_vec(), origin)
            .map(Some)
    }

    fn latex_options(&self, text: &str, origin: Origin) -> Result<Vec<String>, CompileError> {
        let mut options = Vec::new();
        for item in text.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            // Key/value options are text at this layer. A package may declare
            // them literally; an unsupported key parser remains an undefined
            // command instead of silently accepting it.
            if item.len() > 4096 {
                return Err(self
                    .source_map
                    .error(origin, "individual LaTeX option exceeds 4096 bytes"));
            }
            if !options.iter().any(|existing| existing == item) {
                options.push(item.to_owned());
            }
            if options.len() > MAX_OPTIONS {
                return Err(self
                    .source_map
                    .error(origin, "LaTeX option count exceeds 256"));
            }
        }
        Ok(options)
    }

    fn latex_validate_name(&self, name: &str, origin: Origin) -> Result<(), CompileError> {
        if name.is_empty()
            || name.len() > 4096
            || name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, ',' | '[' | ']' | '{' | '}'))
        {
            Err(self.source_map.error(
                origin,
                "LaTeX resource name must be a nonempty plain filename of at most 4096 bytes",
            ))
        } else {
            Ok(())
        }
    }

    fn latex_date(&self, date: &str, origin: Origin) -> Result<u32, CompileError> {
        parse_date(date).ok_or_else(|| self.source_map.error(origin, "LaTeX version date must be YYYY/MM/DD or YYYY-MM-DD; rollback/version ranges are unsupported"))
    }

    fn latex_text_tokens(&self, text: &str, origin: Origin) -> Vec<TexToken> {
        text.chars()
            .map(|ch| TexToken {
                kind: if ch == ' ' {
                    TexTokenKind::Space
                } else {
                    TexTokenKind::Character(ch, CatCode::Other)
                },
                origin,
            })
            .collect()
    }

    fn latex_context_macro(&mut self, name: &str, text: &str, origin: Origin) {
        let id = self.intern(name);
        let body: Vec<_> = self
            .latex_text_tokens(text, origin)
            .into_iter()
            .map(BodyItem::Token)
            .collect();
        self.bindings.insert(
            Key::Control(id),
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
                body: body.into(),
                definition: origin,
            })),
        );
    }

    fn latex_load(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        use Command::*;
        if !self.latex.current.is_empty() && !self.latex.current_option.is_empty() {
            return Err(self.source_map.error(origin, "\\RequirePackage or \\LoadClass used while executing an option handler; pass options here and load the resource after \\ProcessOptions"));
        }
        let kind = if matches!(command, DocumentClass | LoadClass | LoadClassWithOptions) {
            Kind::Class
        } else {
            Kind::Package
        };
        self.latex_require_preamble(origin)?;
        if command == UsePackage && self.latex.document_class.is_none() {
            return Err(self.source_map.error(origin, "\\usepackage used before \\documentclass; use \\RequirePackage for a pre-class dependency"));
        }
        if command == DocumentClass && self.latex.document_class.is_some() {
            return Err(self
                .source_map
                .error(origin, "a document may load its document class only once"));
        }
        if matches!(command, LoadClass | LoadClassWithOptions) {
            let current = self.latex_current(origin)?;
            if self.latex.resources[current].kind != Kind::Class {
                return Err(self
                    .source_map
                    .error(origin, "\\LoadClass is only valid while executing a class"));
            }
        }
        let mut options = if matches!(command, LoadClassWithOptions | RequirePackageWithOptions) {
            let current = self.latex_current(origin)?;
            if command == RequirePackageWithOptions {
                self.latex.resources[current].options_forwarded = true;
            }
            self.latex.resources[current].options.clone()
        } else {
            let options = self.latex_optional_text(origin)?.unwrap_or_default();
            self.latex_options(&options, origin)?
        };
        let names = self.latex_text_argument(origin)?;
        let requested_date = self
            .latex_optional_text(origin)?
            .map(|date| self.latex_date(&date, origin))
            .transpose()?;
        let names: Vec<_> = names.split(',').map(str::trim).collect();
        if names.is_empty()
            || names.len() > MAX_RESOURCES
            || kind == Kind::Class && names.len() != 1
        {
            return Err(self.source_map.error(
                origin,
                "a class requires one filename; package lists permit at most 256 filenames",
            ));
        }
        for name in &names {
            self.latex_validate_name(name, origin)?;
        }
        // Remaining requests are ordinary tokens beneath the first resource.
        // This retains nested input and macro ordering without another parser.
        if names.len() > 1 {
            let mut continuation = Vec::new();
            for name in &names[1..] {
                let id = self.intern("RequirePackage");
                continuation.push(TexToken {
                    kind: TexTokenKind::Control(id),
                    origin,
                });
                self.latex_append_brackets(&mut continuation, &options.join(","), origin);
                self.latex_append_braces(&mut continuation, name, origin);
                if let Some(date) = requested_date {
                    self.latex_append_brackets(&mut continuation, &format_date(date), origin);
                }
            }
            self.push_replay(continuation, false, origin)?;
        }
        let name = names[0].to_owned();
        let key = (kind, name.clone());
        // WithOptions replaces the target's pending options with the current
        // resource's list; options passed separately to that target are ignored.
        if !matches!(command, LoadClassWithOptions | RequirePackageWithOptions)
            && let Some(passed) = self.latex.passed.get(&key)
        {
            let mut merged = passed.clone();
            for option in options {
                if !merged.contains(&option) {
                    merged.push(option);
                }
            }
            options = merged;
        }
        if options.len() > MAX_OPTIONS {
            return Err(self
                .source_map
                .error(origin, "combined LaTeX option count exceeds 256"));
        }
        if let Some(&id) = self.latex.resource_ids.get(&key) {
            let existing = &self.latex.resources[id];
            if !existing.loaded && !existing.supplied {
                return Err(self.source_map.error(
                    origin,
                    format!("recursive load of {} '{name}'", kind.label()),
                ));
            }
            if options
                .iter()
                .any(|option| !existing.options.contains(option))
            {
                return Err(self.source_map.error(
                    origin,
                    format!("option clash for {} '{name}'", kind.label()),
                ));
            }
            if requested_date.is_some_and(|date| {
                existing
                    .supplied_date
                    .is_none_or(|supplied| supplied < date)
            }) {
                self.latex.notices.push_warning(
                    self.runtime.initialization,
                    &self.source_map,
                    origin,
                    format!(
                        "already loaded {} '{name}' is older than requested {}",
                        kind.label(),
                        format_date(requested_date.expect("checked"))
                    ),
                )?;
            }
            return Ok(());
        }
        if self.latex.resources.len() >= MAX_RESOURCES {
            return Err(self
                .source_map
                .error(origin, "LaTeX resource count exceeds 256"));
        }
        if command == DocumentClass {
            self.latex.document_class = Some(name.clone());
            self.latex.class_options = options.clone();
            self.latex.unused_global = options.clone();
            let class_options = options.join(",");
            self.latex_context_macro("@classoptionslist", &class_options, origin);
            self.latex_context_macro("@raw@classoptionslist", &class_options, origin);
        }
        let mut saved_context = Vec::new();
        for contextual in ["@currname", "@currext", "@curroptions", "CurrentOption"] {
            let id = self.intern(contextual);
            saved_context.push((
                Key::Control(id),
                self.bindings.get(&Key::Control(id)).cloned(),
            ));
        }
        self.latex_context_macro("@currname", &name, origin);
        self.latex_context_macro("@currext", kind.extension(), origin);
        self.latex_context_macro("@curroptions", &options.join(","), origin);
        self.latex_context_macro("CurrentOption", "", origin);
        let resource = self.latex.resources.len();
        let saved_current_option = std::mem::take(&mut self.latex.current_option);
        let saved_at_catcode = self.catcode('@');
        self.latex.resources.push(Resource {
            kind,
            name: name.clone(),
            options,
            declarations: Vec::new(),
            default: None,
            end_hook: Vec::new(),
            saved_context,
            saved_current_option,
            saved_at_catcode,
            requested_date,
            supplied_date: None,
            supplied: false,
            processed: false,
            options_forwarded: false,
            finishing: false,
            loaded: false,
            document_class: command == DocumentClass,
            origin,
        });
        self.latex.resource_ids.insert(key, resource);
        self.latex.current.push(resource);
        // open_input stages lookahead above its File frame. Stage it first so
        // our return callback sits between that parent token and the new file.
        self.latex_stage_lookahead();
        if self.frames.len() + 2 > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "LaTeX resource expansion depth exceeded"));
        }
        self.frames
            .push(InputFrame::LatexReturn { resource, origin });
        self.input_package(&format!("{name}.{}", kind.extension()), origin)
    }

    fn latex_append_braces(&self, tokens: &mut Vec<TexToken>, text: &str, origin: Origin) {
        tokens.push(TexToken {
            kind: TexTokenKind::Character('{', CatCode::BeginGroup),
            origin,
        });
        tokens.extend(self.latex_text_tokens(text, origin));
        tokens.push(TexToken {
            kind: TexTokenKind::Character('}', CatCode::EndGroup),
            origin,
        });
    }

    fn latex_append_brackets(&self, tokens: &mut Vec<TexToken>, text: &str, origin: Origin) {
        tokens.push(TexToken {
            kind: TexTokenKind::Character('[', CatCode::Other),
            origin,
        });
        tokens.extend(self.latex_text_tokens(text, origin));
        tokens.push(TexToken {
            kind: TexTokenKind::Character(']', CatCode::Other),
            origin,
        });
    }

    fn latex_provides(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        if command != Command::ProvidesFile {
            self.latex_require_preamble(origin)?;
        }
        let name = self.latex_text_argument(origin)?;
        self.latex_validate_name(&name, origin)?;
        let metadata = self.latex_optional_text(origin)?;
        let date = match metadata
            .as_deref()
            .and_then(|metadata| metadata.split_whitespace().next())
        {
            Some(prefix) if prefix.as_bytes().first().is_some_and(u8::is_ascii_digit) => {
                Some(self.latex_date(prefix, origin)?)
            }
            _ => None,
        };
        if command != Command::ProvidesFile {
            let current = self.latex_current(origin)?;
            let resource = &mut self.latex.resources[current];
            if resource.name != name {
                self.latex.notices.push_warning(
                    self.runtime.initialization,
                    &self.source_map,
                    origin,
                    format!(
                        "requested {} '{}' but the source provides '{name}'",
                        resource.kind.label(),
                        resource.name
                    ),
                )?;
            }
            if resource.supplied {
                return Err(self
                    .source_map
                    .error(origin, "resource metadata declared more than once"));
            }
            resource.supplied = true;
            resource.supplied_date = date;
        }
        // Kernel compatibility queries often inspect the standard ver@ entry.
        let filename = if command == Command::ProvidesFile {
            name
        } else {
            let current = self.latex_current(origin)?;
            format!(
                "{}.{}",
                self.latex.resources[current].name,
                self.latex.resources[current].kind.extension()
            )
        };
        self.latex_context_macro(
            &format!("ver@{filename}"),
            metadata.as_deref().unwrap_or(""),
            origin,
        );
        Ok(())
    }

    fn latex_declare_option(&mut self, origin: Origin) -> Result<(), CompileError> {
        let current = self.latex_current(origin)?;
        if self.latex.resources[current].processed {
            return Err(self
                .source_map
                .error(origin, "\\DeclareOption used after \\ProcessOptions"));
        }
        let first = self
            .next_nonspace_raw()?
            .ok_or_else(|| self.source_map.error(origin, "missing option declaration"))?;
        let default = matches!(first.kind, TexTokenKind::Character('*', CatCode::Other));
        let name = if default {
            None
        } else {
            self.unread(first);
            Some(self.latex_text_argument(origin)?)
        };
        let body = self.latex_body_argument(origin)?;
        let entry = &mut self.latex.resources[current];
        if body.len() > MAX_HOOK_TOKENS {
            return Err(self
                .source_map
                .error(origin, "option handler exceeds 65536 tokens"));
        }
        if let Some(name) = name {
            if name.is_empty() || name.contains(',') {
                return Err(self
                    .source_map
                    .error(origin, "\\DeclareOption requires a single nonempty option"));
            }
            if let Some(existing) = entry
                .declarations
                .iter_mut()
                .find(|handler| handler.name == name)
            {
                existing.body = body;
            } else {
                if entry.declarations.len() >= MAX_OPTIONS {
                    return Err(self
                        .source_map
                        .error(origin, "declared option count exceeds 256"));
                }
                entry.declarations.push(OptionHandler { name, body });
            }
        } else {
            entry.default = Some(body);
        }
        Ok(())
    }

    fn latex_execute_options(&mut self, origin: Origin) -> Result<(), CompileError> {
        let current = self.latex_current(origin)?;
        if self.latex.resources[current].processed {
            return Err(self
                .source_map
                .error(origin, "\\ExecuteOptions used after \\ProcessOptions"));
        }
        let text = self.latex_text_argument(origin)?;
        let options = self.latex_options(&text, origin)?;
        let mut work = Vec::new();
        for option in options {
            let body = self.latex.resources[current]
                .declarations
                .iter()
                .find(|handler| handler.name == option)
                .map(|handler| handler.body.clone())
                .ok_or_else(|| {
                    self.source_map.error(
                        origin,
                        format!("\\ExecuteOptions names undeclared option '{option}'"),
                    )
                })?;
            work.push((option, body));
        }
        self.latex_queue_options(work, origin)
    }

    fn latex_process_options(&mut self, origin: Origin) -> Result<(), CompileError> {
        let current = self.latex_current(origin)?;
        if self.latex.resources[current].processed {
            return Err(self.source_map.error(
                origin,
                "\\ProcessOptions executed more than once for a resource",
            ));
        }
        self.latex.optional_scan_depth += 1;
        let next = self.next_nonspace_raw();
        self.latex.optional_scan_depth -= 1;
        let next = next?;
        let starred = next.is_some_and(|token| {
            matches!(token.kind, TexTokenKind::Character('*', CatCode::Other))
        });
        if let Some(next) = next
            && !starred
        {
            self.unread(next);
        }
        self.latex.resources[current].processed = true;
        let resource = &self.latex.resources[current];
        let mut active = Vec::new();
        if resource.kind == Kind::Package {
            // Global options apply only when this package declares them.
            for option in &self.latex.class_options {
                if resource
                    .declarations
                    .iter()
                    .any(|handler| handler.name == *option)
                {
                    active.push(option.clone());
                }
            }
        }
        for option in &resource.options {
            if !active.contains(option) {
                active.push(option.clone());
            }
        }
        let mut work = Vec::new();
        if !starred {
            for handler in &resource.declarations {
                if active.contains(&handler.name) {
                    work.push((handler.name.clone(), handler.body.clone()));
                }
            }
        }
        for option in &active {
            if let Some(handler) = resource
                .declarations
                .iter()
                .find(|handler| handler.name == *option)
            {
                if starred {
                    work.push((option.clone(), handler.body.clone()));
                }
            } else if let Some(default) = &resource.default {
                work.push((option.clone(), default.clone()));
            } else if resource.kind == Kind::Class {
                // Class options may be consumed by packages later.
            } else {
                return Err(self.source_map.error(
                    origin,
                    format!("unknown option '{option}' for package '{}'", resource.name),
                ));
            }
        }
        for (option, _) in &work {
            self.latex.unused_global.retain(|unused| unused != option);
        }
        self.latex_queue_options(work, origin)
    }

    fn latex_queue_options(
        &mut self,
        work: Vec<(String, Vec<TexToken>)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let set_option = self.intern("latech@setcurrentoption");
        let mut tokens = Vec::new();
        for (option, body) in work {
            if tokens.len() + body.len() + option.chars().count() + 3 > MAX_HOOK_TOKENS {
                return Err(self
                    .source_map
                    .error(origin, "option execution exceeds 65536 queued tokens"));
            }
            tokens.push(TexToken {
                kind: TexTokenKind::Control(set_option),
                origin,
            });
            self.latex_append_braces(&mut tokens, &option, origin);
            tokens.extend(body);
        }
        // The options section ends with an empty CurrentOption, as in LaTeX.
        // It is also the explicit lifecycle boundary which permits subsequent
        // class/package loads after the queued handler bodies have executed.
        if !tokens.is_empty() {
            tokens.push(TexToken {
                kind: TexTokenKind::Control(set_option),
                origin,
            });
            self.latex_append_braces(&mut tokens, "", origin);
        }
        self.push_replay(tokens, false, origin)
    }

    fn latex_append_resource_hook(
        &mut self,
        resource: usize,
        body: Vec<TexToken>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let hook = &mut self.latex.resources[resource].end_hook;
        if hook.len() + body.len() > MAX_HOOK_TOKENS {
            return Err(self
                .source_map
                .error(origin, "resource end hook token count exceeds 65536"));
        }
        hook.extend(body);
        Ok(())
    }

    fn latex_query(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        let name = self.latex_text_argument(origin)?;
        let kind = if matches!(
            command,
            Command::IfClassLoaded | Command::IfClassWith | Command::IfClassLater
        ) {
            Kind::Class
        } else {
            Kind::Package
        };
        let requested = if matches!(
            command,
            Command::IfClassWith
                | Command::IfPackageWith
                | Command::IfClassLater
                | Command::IfPackageLater
        ) {
            Some(self.latex_text_argument(origin)?)
        } else {
            None
        };
        let branch_true = self.latex_body_argument(origin)?;
        let branch_false = self.latex_body_argument(origin)?;
        let resource = self
            .latex
            .resource_ids
            .get(&(kind, name))
            .map(|&id| &self.latex.resources[id]);
        let loaded = resource.is_some_and(|resource| resource.loaded || resource.supplied);
        let selected = if matches!(command, Command::IfClassWith | Command::IfPackageWith) {
            let options =
                self.latex_options(requested.as_deref().expect("query argument read"), origin)?;
            loaded
                && resource.is_some_and(|resource| {
                    options
                        .iter()
                        .all(|option| resource.options.contains(option))
                })
        } else if matches!(command, Command::IfClassLater | Command::IfPackageLater) {
            let date =
                self.latex_date(requested.as_deref().expect("query argument read"), origin)?;
            loaded
                && resource.is_some_and(|resource| {
                    resource
                        .supplied_date
                        .is_some_and(|supplied| supplied >= date)
                })
        } else {
            loaded
        };
        self.push_replay(
            if selected { branch_true } else { branch_false },
            false,
            origin,
        )
    }

    fn latex_message(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        use Command::*;
        let label = self.latex_message_argument(origin)?;
        let message = self.latex_message_argument(origin)?;
        let error = matches!(command, PackageError | ClassError | GenericError);
        let prefix = if matches!(command, PackageError | PackageWarning | PackageInfo) {
            format!("Package {label}")
        } else if matches!(command, ClassError | ClassWarning | ClassInfo) {
            format!("Class {label}")
        } else {
            label
        };
        if error {
            let _help = self.latex_message_argument(origin)?;
            // GenericError has a separate help/continuation argument.
            if command == GenericError {
                let _continuation = self.latex_message_argument(origin)?;
            }
            Err(self
                .source_map
                .error(origin, format!("{prefix} error: {message}")))
        } else {
            let level = if matches!(command, PackageInfo | ClassInfo | GenericInfo) {
                "info"
            } else {
                "warning"
            };
            self.latex.notices.push_warning(
                self.runtime.initialization,
                &self.source_map,
                origin,
                format!("{prefix} {level}: {message}"),
            )
        }
    }

    fn latex_message_argument(&mut self, origin: Origin) -> Result<String, CompileError> {
        let body = self.latex_body_argument(origin)?;
        let body = self.collect_expanded_list(body, origin, true, "LaTeX message expansion")?;
        let mut message = String::new();
        for token in body {
            match token.kind {
                TexTokenKind::MathCharacter(value) => {
                    message.push_str(&format!("\\mathchar\"{value:X}"))
                }
                TexTokenKind::Space => message.push(' '),
                TexTokenKind::Character(ch, _) | TexTokenKind::Active(ch) => message.push(ch),
                TexTokenKind::Control(id) if self.name(id) == "MessageBreak" => message.push('\n'),
                TexTokenKind::Font(id) => {
                    message.push('\\');
                    message.push_str(self.font_identifier(id));
                }
                TexTokenKind::Control(id) => {
                    message.push('\\');
                    message.push_str(self.name(id));
                }
            }
            if message.len() > 16_384 {
                return Err(self
                    .source_map
                    .error(origin, "LaTeX diagnostic argument exceeds 16384 bytes"));
            }
        }
        Ok(message.trim().to_owned())
    }
}

fn parse_date(date: &str) -> Option<u32> {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || !matches!(bytes[4], b'/' | b'-') || bytes[7] != bytes[4] {
        return None;
    }
    for (index, byte) in bytes.iter().enumerate() {
        if index != 4 && index != 7 && !byte.is_ascii_digit() {
            return None;
        }
    }
    let year: u32 = date[..4].parse().ok()?;
    let month: u32 = date[5..7].parse().ok()?;
    let day: u32 = date[8..].parse().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if year == 0 || day == 0 || day > last {
        return None;
    }
    Some(year * 10000 + month * 100 + day)
}

fn format_date(date: u32) -> String {
    format!(
        "{:04}/{:02}/{:02}",
        date / 10000,
        date / 100 % 100,
        date % 100
    )
}

impl State {
    pub(super) fn encode_notices(&self, w: &mut Encoder) -> FormatResult<()> {
        let n = &self.notices;
        for value in [
            n.drained,
            n.warnings,
            n.log_writes,
            n.bytes,
            n.pending.len(),
        ] {
            w.usize(value)?;
        }
        for notice in &n.pending {
            w.u8(match notice.kind {
                NoticeKind::Warning => 0,
                NoticeKind::Terminal => 1,
                NoticeKind::LogOnly => 2,
                NoticeKind::Input(mode) => 3 + mode,
            })?;
            w.origin(notice.origin)?;
            let diagnostic = &notice.diagnostic;
            w.usize(diagnostic.message.capacity())?;
            w.string(&diagnostic.message)?;
            w.origin(Origin {
                span: diagnostic.span,
                expansion: None,
            })?;
            w.usize(diagnostic.notes.len())?;
            for note in &diagnostic.notes {
                w.origin(Origin {
                    span: note.span,
                    expansion: None,
                })?;
                w.string(&note.message)?;
            }
        }
        Ok(())
    }

    pub(super) fn decode_notices(&mut self, d: &mut Decoder<'_>) -> FormatResult<()> {
        let n = &mut self.notices;
        n.drained = d.usize()?;
        n.warnings = d.usize()?;
        n.log_writes = d.usize()?;
        n.bytes = d.usize()?;
        let limit = MAX_NOTICE_BYTES / size_of::<QueuedNotice>();
        if n.bytes > MAX_NOTICE_BYTES
            || n.warnings > MAX_WARNINGS
            || n.log_writes > MAX_LOG_WRITES
            || n.drained > limit
        {
            return d.fail("invalid notice budget");
        }
        let count = d.count(limit - n.drained, 57)?;
        n.pending = d.vector(count)?;
        for _ in 0..count {
            let kind = match d.u8()? {
                0 => NoticeKind::Warning,
                1 => NoticeKind::Terminal,
                2 => NoticeKind::LogOnly,
                tag @ 3..=6 => NoticeKind::Input(tag - 3),
                _ => return d.fail("unknown notice kind"),
            };
            let origin = d.origin()?;
            let capacity = d.usize()?;
            let text = d.string_slice()?;
            if capacity > MAX_NOTICE_BYTES || capacity < text.len() {
                return d.fail("invalid notice capacity");
            }
            if let NoticeKind::Input(mode) = kind {
                let prefix = if mode == 0 {
                    "TeX input (log): "
                } else {
                    "TeX input: "
                };
                if !text.starts_with(prefix) {
                    return d.fail("invalid input notice");
                }
            }
            d.claim(capacity)?;
            let mut message = String::with_capacity(capacity);
            message.push_str(text);
            let span = d.origin()?.span;
            let len = d.count(MAX_COLLECTION, 28)?;
            let mut notes = d.vector(len)?;
            for _ in 0..len {
                notes.push(crate::TraceNote {
                    span: d.origin()?.span,
                    message: d.string()?,
                });
            }
            n.pending.push(QueuedNotice {
                kind,
                origin,
                diagnostic: CompileError {
                    span,
                    message,
                    notes,
                },
            });
        }
        Ok(())
    }
}
