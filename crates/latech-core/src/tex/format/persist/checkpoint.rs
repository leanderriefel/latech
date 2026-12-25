//! A continuation has a live job clock, input cursor, notices and work already
//! charged to the job. Only the retained tables share the format codec.
use super::*;
use crate::tex::bindings::{Seed, TimeWatch};
use crate::tex::format_io::OpcodeOrder;
use crate::tex::preamble::line_end;
use crate::{JobClock, TexLogMessage, TexPreamble, TraceNote};
use std::collections::HashSet;

const MAGIC: &[u8; 8] = b"LTCHK\0\r\n";
const VERSION: u32 = 5;
const PROFILE: u32 = 1;
const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Capture<'a> {
    pub format: &'a TexFormat,
    pub prefix: usize,
    pub changes: bool,
}

pub(super) struct Restore<'a> {
    pub format: &'a TexFormat,
    pub source: &'a InputSnapshot,
    pub prefix: usize,
    old_len: usize,
    pub definitions: DefinitionIndex,
}

impl Restore<'_> {
    // Replace the trimmed provenance snapshot as we decode. Relocating every
    // later origin here keeps file IDs, byte budgets and generated spans exact.
    pub fn install(&mut self, d: &mut Decoder<'_>, span: &mut Span) -> Result<(), String> {
        self.old_len = span
            .end
            .checked_sub(span.start)
            .ok_or("invalid main span")?;
        if self.old_len < self.prefix || self.old_len > MAX_INPUT_BYTES {
            return d.fail("invalid main length");
        }
        let end = span
            .start
            .checked_add(self.source.text.len())
            .ok_or("main span overflow")?;
        d.replacement = Some((
            Span {
                start: span.start + self.prefix,
                end: span.end,
            },
            end,
        ));
        span.end = end;
        Ok(())
    }

    pub fn adjust_bytes(&self, bytes: usize) -> Result<usize, String> {
        bytes
            .checked_sub(self.old_len)
            .and_then(|n| n.checked_add(self.source.text.len()))
            .filter(|_| bytes <= MAX_INPUT_BYTES)
            .ok_or("checkpoint input budget".into())
    }
}

impl TexFormat {
    /// Bind a job to the complete validated format envelope, including its
    /// capture profile. A just-captured stock kernel has no stored ID yet.
    pub fn checkpoint_identity(&self) -> Result<String, String> {
        if let Some(identity) = self.stored_identity() {
            return Ok(identity);
        }
        let bytes = self.to_bytes()?;
        let (metadata, _) =
            envelope::read(&bytes, envelope::LoadIntent::Replay, MAX_DECODE_ALLOCATION)?;
        metadata.identity().ok_or("missing format identity".into())
    }
}

impl TexPreamble {
    /// Includes the payload checksum, for binding the host journal to this entry.
    pub const CHECKPOINT_HEADER_BYTES: usize = envelope::HEADER_BYTES;

    /// Save a portable subset of the captured job. The host must bind these
    /// bytes to the exact format, options, path and ordered input observations.
    pub fn checkpoint_bytes(&self, format: &TexFormat) -> Result<Vec<u8>, String> {
        let mut bytes = self.encode(format, false)?;
        let length = bytes.len() as u64;
        bytes[48..56].copy_from_slice(&length.to_le_bytes());
        let hash = envelope::checksum(
            &bytes[..envelope::CHECKSUM_OFFSET],
            &bytes[envelope::HEADER_BYTES..],
        );
        bytes[envelope::CHECKSUM_OFFSET..envelope::HEADER_BYTES].copy_from_slice(&hash);
        Ok(bytes)
    }

    fn encode(&self, format: &TexFormat, changes: bool) -> Result<Vec<u8>, String> {
        let s = &self.0;
        if !s.checkpoint_ready()
            || s.source_index != format.source_map.sources.len()
            || s.input_mode != format.input_mode
            || s.code_limits() != format.code_limits()
        {
            return Err("unsupported checkpoint boundary".into());
        }
        let prefix = line_end(s.source.as_bytes(), s.cursor).ok_or("invalid cursor")?;
        let mut w = Encoder::with_byte_limit(LIMIT);
        w.raw(MAGIC)?;
        w.u32(VERSION)?;
        w.u32(PROFILE)?;
        w.raw(TexFormat::producer_id().as_bytes())?;
        w.u64(0)?;
        w.u32(0)?;
        w.raw(&[0; 16])?;
        if !changes {
            w.string(&format.checkpoint_identity()?)?;
        }
        s.runtime.write_clock(&mut w, s)?;
        w.usize(s.token_budget)?;
        w.usize(s.cursor)?;
        w.usize(prefix)?;
        w.bool(prefix == s.source.len())?;
        w.bool(s.source.is_utf8())?;
        w.u8(match s.line_state {
            LineState::NewLine => 0,
            LineState::MidLine => 1,
            LineState::SkipBlanks => 2,
        })?;
        w.bool(s.synthetic_endline_consumed)?;
        w.bool(s.input_line.is_some())?;
        if let Some(line) = s.input_line {
            w.usize(line.end)?;
            w.usize(line.raw_end)?;
            w.usize(line.next)?;
            w.u16(line.endline.map_or(256, |c| c as u16))?;
        }
        let mut map = s.source_map.clone();
        let warnings = std::mem::take(&mut map.warnings);
        let logs = std::mem::take(&mut map.log_messages);
        let tables = TexFormat {
            metadata: envelope::Metadata::captured(),
            input_mode: s.input_mode,
            characters: s.characters.clone(),
            fonts: s.fonts.clone(),
            pdf_glyphs: s.pdf_glyphs.clone(),
            boxes: s.boxes.clone(),
            hyphenation: s.hyphenation.clone(),
            integer_parameters: s.integer_parameters,
            primitive_labels: s.primitive_labels.clone(),
            measurements: s.measurements.clone(),
            latex: s.latex.clone_for_preamble(),
            ascii_catcodes: s.ascii_catcodes,
            unicode_catcodes: s.unicode_catcodes.clone(),
            source_map: map,
            name_ids: s.name_ids.clone(),
            bindings: s.bindings.clone(),
            counts: s.counts.clone(),
            next_count: s.next_count,
            toks: s.toks.clone(),
            next_toks: s.next_toks,
            conditional_relax: s.conditional_relax,
            frozen_protection: s.frozen_protection,
            alignment_controls: s.alignments.frozen,
            runtime: s.runtime.format_job(),
            dump_origin: s.source_map.main_origin(),
            initialization_tokens: s.raw_tokens,
            input_bytes: s.input_bytes,
        };
        tables.encode_state(
            &mut w,
            Some(Capture {
                format,
                prefix,
                changes,
            }),
        )?;
        w.usize(s.frames.len())?;
        for frame in &s.frames {
            let InputFrame::BackedUp { token, frozen } = frame else {
                return Err("unsupported input frame".into());
            };
            w.token(*token)?;
            w.bool(*frozen)?;
        }
        s.end_of_file.write_checkpoint(&mut w)?;
        s.latex.encode_notices(&mut w)?;
        w.usize(warnings.len())?;
        for error in &warnings {
            write_error(&mut w, error)?;
        }
        w.usize(logs.len())?;
        for log in &logs {
            w.usize(log.notice_index)?;
            write_error(&mut w, &log.diagnostic)?;
        }
        s.runtime.write_random(&mut w)?;
        w.u32(s.measurements.last_glue_id.get())?;
        w.i64(s.boxes.last_badness)?;
        w.bool(s.boxes.has_direction_nodes)?;
        for value in [
            s.boxes.node_work,
            s.unproductive_expansions,
            s.diagnostic_reports,
            s.diagnostic_bytes,
        ] {
            w.usize(value)?;
        }
        w.i64(s.page.prevdepth)?;
        w.i64(s.page.dead_cycles)?;
        s.page.builder.write_checkpoint(&mut w)?;
        for traces in [&s.page.special_traces, &s.streams.captured_traces] {
            let mut ids = traces.iter().copied().collect::<Vec<_>>();
            ids.sort_unstable();
            w.usize(ids.len())?;
            for id in ids {
                w.u32(id)?;
            }
        }
        w.bool(s.last_pdf_match.is_some())?;
        if let Some(m) = &s.last_pdf_match {
            w.bytes(&m.subject)?;
            w.usize(m.captures.len())?;
            for range in &m.captures {
                w.bool(range.is_some())?;
                if let Some((a, b)) = range {
                    w.usize(*a)?;
                    w.usize(*b)?;
                }
            }
        }
        w.bool(s.output_lock.is_some())?;
        if let Some(lock) = &s.output_lock {
            lock.encode(&mut w)?;
        }
        w.bool(s.pdf_info.is_some())?;
        if let Some(info) = &s.pdf_info {
            info.encode_checkpoint(&mut w)?;
        }
        w.bool(s.pdf_trailer_seed.is_some())?;
        if let Some(seed) = &s.pdf_trailer_seed {
            w.bytes(seed)?;
        }
        s.images.write_checkpoint(&mut w)?;
        for n in s.pdf_input_budget.checkpoint() {
            w.usize(n)?;
        }
        Ok(w.finish())
    }

    /// Reuse an in-memory point of this format at another job clock. The host
    /// checks the edited source and file reads separately. Failure leaves the
    /// point untouched and lets the host try an earlier one.
    pub fn with_job_clock(
        &self,
        format: &TexFormat,
        source: &InputSnapshot,
        old: JobClock,
        current: JobClock,
    ) -> Option<Self> {
        let mut copy = PreamblePoint(&self.0).capture_in_body()?;
        let job = &mut copy.0;
        job.refresh_clock_registers(old, current)?;
        if !job.read_creation_date() || old == current {
            return Some(copy);
        }
        let previous = job.unobserved_startup_date()?.to_owned();
        if previous != old.pdf_date() {
            return None;
        }
        let time = old.time() != current.time()
            && matches!(job.bindings.time_watch(), TimeWatch::Watching(..));
        format
            .check_startup(source, old, current, time, job.token_budget)
            .ok()?;
        if time {
            let seed = match job.bindings.time_watch() {
                TimeWatch::Watching(_, Seed::Derived(id)) => {
                    job.refresh_random_seed(id, old, current)?;
                    Seed::Derived(id)
                }
                TimeWatch::Watching(_, Seed::Absent) => Seed::Absent,
                _ => return None,
            };
            let ids = refresh_time(job, old, current).ok()?;
            job.bindings.set_time_watch(TimeWatch::Watching(ids, seed));
        }
        let date = current.pdf_date();
        let id = refresh_date(job, &previous, &date)?;
        job.bindings.watch(id);
        job.runtime.stored_date = Some(date);
        Some(copy)
    }

    /// Restore only after replaying this prefix's journal against a fresh
    /// provider. The binary callback returns bytes already validated there.
    pub fn restore_checkpoint(
        bytes: &[u8],
        format: &TexFormat,
        source: &InputSnapshot,
        clock: JobClock,
        token_budget: usize,
        binary: impl Fn(&str) -> Option<Rc<[u8]>>,
    ) -> Result<Self, String> {
        if bytes.len() > LIMIT {
            return Err("oversized checkpoint".into());
        }
        let mut d = Decoder::new(bytes, OpcodeOrder::Durable);
        if d.raw(8)? != MAGIC
            || d.u32()? != VERSION
            || d.u32()? != PROFILE
            || d.raw(32)? != TexFormat::producer_id().as_bytes()
            || d.usize()? != bytes.len()
            || d.u32()? != 0
        {
            return d.fail("invalid checkpoint header");
        }
        let checksum = d.raw(16)?;
        if d.string_slice()? != format.checkpoint_identity()? {
            return d.fail("changed format identity");
        }
        let observed = runtime::Clock::decode(&mut d, clock)?;
        if d.usize()? != token_budget {
            return d.fail("changed token budget");
        }
        let cursor = d.usize()?;
        let prefix = d.usize()?;
        if line_end(source.text.as_bytes(), cursor) != Some(prefix)
            || (d.bool()? && source.text.len() != prefix)
            || d.bool()? != source.text.is_utf8()
        {
            return d.fail("changed checkpoint line");
        }
        if checksum
            != envelope::checksum(
                &bytes[..envelope::CHECKSUM_OFFSET],
                &bytes[envelope::HEADER_BYTES..],
            )
        {
            return d.fail("corrupt checkpoint");
        }
        let line_state = match d.u8()? {
            0 => LineState::NewLine,
            1 => LineState::MidLine,
            2 => LineState::SkipBlanks,
            _ => return d.fail("invalid line state"),
        };
        let synthetic_endline_consumed = d.bool()?;
        let input_line = if d.bool()? {
            let (end, raw_end, next) = (d.usize()?, d.usize()?, d.usize()?);
            if end > raw_end
                || raw_end > next
                || next > prefix
                || cursor > next
                || next - raw_end > 2
            {
                return d.fail("invalid input line");
            }
            let endline = match d.u16()? {
                256 => None,
                n => Some(char::from(u8::try_from(n).map_err(|_| "invalid endline")?)),
            };
            Some(InputLine {
                end,
                raw_end,
                next,
                endline,
                control_edits: None,
            })
        } else {
            None
        };
        let mut restore = Restore {
            format,
            source,
            prefix,
            old_len: 0,
            definitions: Default::default(),
        };
        let t =
            TexFormat::decode_state(&mut d, envelope::Metadata::captured(), Some(&mut restore))?;
        if t.input_mode != format.input_mode
            || t.code_limits() != format.code_limits()
            || t.source_map.binary_main != format.source_map.binary_sources.len()
            || t.source_map.main_origin() != t.dump_origin
        {
            return d.fail("wrong checkpoint profile");
        }
        let mut s = TexEngine::empty_job(source.text.clone(), t.runtime);
        s.raw_tokens = t.initialization_tokens;
        s.set_execution_token_budget(token_budget)?;
        s.input_bytes = t.input_bytes;
        s.input_mode = t.input_mode;
        s.input_mode_locked = true;
        s.source_index = t.source_map.main_source;
        s.source_base = t.dump_origin.span.start;
        s.cursor = cursor;
        s.line_state = line_state;
        s.synthetic_endline_consumed = synthetic_endline_consumed;
        s.input_line = input_line;
        s.provenance.definitions = restore.definitions;
        s.characters = t.characters;
        s.fonts = t.fonts;
        s.pdf_glyphs = t.pdf_glyphs;
        s.boxes = t.boxes;
        s.boxes.paragraphs.enabled = true;
        s.hyphenation = t.hyphenation;
        s.integer_parameters = t.integer_parameters;
        s.primitive_labels = t.primitive_labels;
        s.measurements = t.measurements;
        s.latex = t.latex;
        s.ascii_catcodes = t.ascii_catcodes;
        s.unicode_catcodes = t.unicode_catcodes;
        s.name_ids = t.name_ids;
        s.par_control_id = s.name_ids.get("par").copied();
        s.bindings = t.bindings;
        s.counts = t.counts;
        observed.install(&mut s, clock);
        s.command_trace = TraceLevel::from(s.count_value(parameters::TRACING_COMMANDS));
        s.next_count = t.next_count;
        s.toks = t.toks;
        s.next_toks = t.next_toks;
        s.conditional_relax = t.conditional_relax;
        s.frozen_protection = t.frozen_protection;
        s.alignments.frozen = t.alignment_controls;
        d.source_map = t.source_map;
        let frames = d.count(64, 22)?;
        s.frames = d.vector(frames)?;
        for _ in 0..frames {
            s.frames.push(InputFrame::BackedUp {
                token: d.token()?,
                frozen: d.bool()?,
            });
        }
        s.end_of_file.read_checkpoint(&mut d)?;
        s.latex.decode_notices(&mut d)?;
        let count = d.count(65536, 36)?;
        d.source_map.warnings = d.vector(count)?;
        for _ in 0..count {
            let error = read_error(&mut d)?;
            d.source_map.warnings.push(error);
        }
        let count = d.count(65536, 44)?;
        d.source_map.log_messages = d.vector(count)?;
        for _ in 0..count {
            let notice_index = d.usize()?;
            if notice_index >= s.latex.notice_count() {
                return d.fail("invalid notice index");
            }
            let diagnostic = read_error(&mut d)?;
            d.source_map.log_messages.push(TexLogMessage {
                notice_index,
                diagnostic,
            });
        }
        s.runtime.read_random(&mut d)?;
        let id = d.u32()?;
        if id < s.measurements.last_glue_id.get() {
            return d.fail("invalid glue allocation cursor");
        }
        s.measurements.last_glue_id = std::num::NonZeroU32::new(id).ok_or("invalid glue cursor")?;
        s.boxes.last_badness = d.i64()?;
        s.boxes.has_direction_nodes = d.bool()?;
        s.boxes.node_work = d.usize()?;
        s.unproductive_expansions = d.usize()?;
        s.diagnostic_reports = d.usize()?;
        s.diagnostic_bytes = d.usize()?;
        if s.boxes.node_work > boxes::MAX_NODE_WORK
            || s.unproductive_expansions > MAX_UNPRODUCTIVE_EXPANSIONS
            || s.diagnostic_reports > s.raw_tokens
            || s.diagnostic_bytes > 16 * 1024 * 1024
        {
            return d.fail("invalid work counters");
        }
        s.page.prevdepth = d.i64()?;
        s.page.dead_cycles = d.i64()?;
        s.page.builder.read_checkpoint(&mut d)?;
        s.page.special_traces = read_traces(&mut d)?;
        s.streams.captured_traces = read_traces(&mut d)?;
        if d.bool()? {
            let data = d.bytes(1024 * 1024)?;
            d.claim(data.len())?;
            let subject = data.to_vec();
            let count = d.count(65536, 1)?;
            let mut captures = d.vector(count)?;
            for _ in 0..count {
                captures.push(if d.bool()? {
                    let (a, b) = (d.usize()?, d.usize()?);
                    if a > b || b > subject.len() {
                        return d.fail("invalid PDF match");
                    }
                    Some((a, b))
                } else {
                    None
                });
            }
            s.last_pdf_match = Some(utilities::PdfMatch { subject, captures });
        }
        if d.bool()? {
            s.output_lock = Some(pdf_output::OutputLock::decode(&mut d)?);
        }
        if d.bool()? {
            s.pdf_info = Some(Box::new(crate::PdfInfo::decode_checkpoint(&mut d)?));
        }
        s.pdf_trailer_seed = if d.bool()? {
            let seed = d.bytes(crate::tex::pdf_output::MAX_PDF_TRAILER_SEED_BYTES)?;
            d.claim(seed.len())?;
            Some(seed.to_vec())
        } else {
            None
        };
        s.images
            .read_checkpoint(&mut d, &mut s.pdf_input_budget, &binary)?;
        s.pdf_input_budget
            .restore_checkpoint([d.usize()?, d.usize()?, d.usize()?, d.usize()?])?;
        d.finish()?;
        s.source_map = std::mem::take(&mut d.source_map);
        drop(d);
        if !s.checkpoint_ready() {
            return Err("invalid restored state".into());
        }
        if let Some(previous) = observed.stored {
            let current = clock.pdf_date();
            let old = if previous == current {
                clock
            } else {
                utc_clock(&previous)
                    .filter(|_| current.ends_with('Z'))
                    .ok_or("changed creation date")?
            };
            if previous != current {
                format.check_startup(source, old, clock, observed.refresh_time, token_budget)?;
            }
            if observed.refresh_time {
                let ids = refresh_time(&mut s, old, clock)?;
                let mut seed = Seed::Absent;
                if let Some(id) = observed.seed.map(std::num::NonZeroU32::get) {
                    s.refresh_random_seed(id, old, clock)
                        .ok_or("changed random seed")?;
                    seed = Seed::Derived(id);
                }
                s.bindings.set_time_watch(TimeWatch::Watching(ids, seed));
            }
            let id = refresh_date(&mut s, &previous, &current).ok_or("invalid timestamp macro")?;
            s.bindings.watch(id);
            s.runtime.stored_date = Some(previous);
        }
        Ok(Self(Box::new(s)))
    }
}

fn read_traces(d: &mut Decoder<'_>) -> Result<HashSet<u32>, String> {
    let count = d.count(d.source_map.expansions.len(), 4)?;
    d.claim(count * 16)?;
    let mut ids = HashSet::with_capacity(count);
    for _ in 0..count {
        let id = d.u32()?;
        if id as usize >= d.source_map.expansions.len() || !ids.insert(id) {
            return d.fail("invalid saved trace");
        }
    }
    Ok(ids)
}

fn write_error(w: &mut Encoder, error: &CompileError) -> Result<(), String> {
    w.origin(Origin {
        span: error.span,
        expansion: None,
    })?;
    w.string(&error.message)?;
    w.usize(error.notes.len())?;
    for note in &error.notes {
        w.origin(Origin {
            span: note.span,
            expansion: None,
        })?;
        w.string(&note.message)?;
    }
    Ok(())
}

fn read_error(d: &mut Decoder<'_>) -> Result<CompileError, String> {
    let span = d.origin()?.span;
    let message = d.string()?;
    let count = d.count(65536, 28)?;
    let mut notes = d.vector(count)?;
    for _ in 0..count {
        notes.push(TraceNote {
            span: d.origin()?.span,
            message: d.string()?,
        });
    }
    Ok(CompileError {
        span,
        message,
        notes,
    })
}

fn utc_clock(date: &str) -> Option<JobClock> {
    let field = |range: std::ops::Range<usize>| date.get(range)?.parse::<i64>().ok();
    let time = field(10..12)? * 60 + field(12..14)?;
    let clock = JobClock::new(field(2..6)?, field(6..8)?, field(8..10)?, time)
        .ok()?
        .with_seconds_and_offset(field(14..16)?, 0)
        .ok()?;
    (clock.pdf_date() == date).then_some(clock)
}

fn refresh_time(
    engine: &mut TexEngine<'_>,
    old: JobClock,
    current: JobClock,
) -> Result<[u32; 2], String> {
    let ids = engine
        .time_constants(old.time())
        .ok_or("invalid startup time constants")?;
    let time = current.time();
    for (id, value) in ids.into_iter().zip([time % 60, time / 60]) {
        engine
            .bindings
            .insert(Key::Control(id), Meaning::MathCharacter(value as u16));
    }
    Ok(ids)
}

fn refresh_date(engine: &mut TexEngine<'_>, previous: &str, current: &str) -> Option<u32> {
    let id = *engine.name_ids.get("c_sys_timestamp_str")?;
    engine.replace_macro_text(id, previous, current)?;
    Some(id)
}

impl TexEngine<'_> {
    /// Replace the plain characters of a macro and keep every token origin.
    pub(in crate::tex) fn replace_macro_text(
        &mut self,
        id: u32,
        previous: &str,
        current: &str,
    ) -> Option<()> {
        let key = Key::Control(id);
        let Meaning::Macro(mut definition) = self.bindings.remove(&key)? else {
            return None;
        };
        let value = Rc::make_mut(&mut definition);
        if value.params != 0
            || !value.prefix.is_empty()
            || value.body.len() != previous.len()
            || current.len() != previous.len()
        {
            return None;
        }
        for (item, (old, new)) in Rc::make_mut(&mut value.body)
            .iter_mut()
            .zip(previous.chars().zip(current.chars()))
        {
            let BodyItem::Token(token) = item else {
                return None;
            };
            if token.kind != TexTokenKind::Character(old, CatCode::Other) {
                return None;
            }
            token.kind = TexTokenKind::Character(new, CatCode::Other);
        }
        self.bindings.insert(key, Meaning::Macro(definition));
        Some(())
    }
}

struct NoStartupInputs(std::cell::Cell<bool>);

impl InputProvider for NoStartupInputs {
    fn load(&mut self, _: &str, _: &str) -> Result<crate::InputSource, String> {
        self.0.set(true);
        Err("startup input".into())
    }
    fn load_binary(&mut self, _: &str, _: &str) -> Result<crate::BinaryInputSource, String> {
        self.0.set(true);
        Err("startup binary".into())
    }
    fn output_path(&mut self, _: &str, _: &str) -> Result<String, String> {
        self.0.set(true);
        Err("startup output".into())
    }
    fn managed_output(&mut self, _: &str) -> Result<bool, String> {
        self.0.set(true);
        Err("startup output".into())
    }
    fn managed_output_path(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
        self.0.set(true);
        Err("startup output".into())
    }
    fn same_output_identity(&self, _: &str, _: &str) -> bool {
        self.0.set(true);
        false
    }
}

impl TexFormat {
    fn check_startup(
        &self,
        source: &InputSnapshot,
        old: JobClock,
        current: JobClock,
        time: bool,
        budget: usize,
    ) -> Result<(), String> {
        // Both probes start from this format. Only their changes can differ.
        let changes = |at| startup(self, source, at, current, time, budget)?.encode(self, true);
        if changes(old)? != changes(current)? {
            return Err("changed startup state".into());
        }
        Ok(())
    }
}

fn startup(
    format: &TexFormat,
    source: &InputSnapshot,
    clock: JobClock,
    canonical: JobClock,
    normalize_time: bool,
    budget: usize,
) -> Result<TexPreamble, String> {
    let mut host = NoStartupInputs(false.into());
    let mut job = format
        .start_job_with_source(source.clone(), &mut host)
        .map_err(|e| e.message)?;
    job.set_job_clock(clock);
    job.set_execution_token_budget(budget.min(16384))?;
    job.enable_source_typesetting().map_err(|e| e.message)?;
    job.runtime.startup = runtime::Startup::Probe;
    if job.next().map_err(|e| e.message)?.is_some()
        || job.runtime.startup != runtime::Startup::Inactive
        || job.cursor != 0
        || !job.read_creation_date()
    {
        return Err("unsupported startup boundary".into());
    }
    // With no pending page work or lookahead, the next raw scan clears this frame.
    job.diagnostic_frame = None;
    if normalize_time {
        refresh_time(&mut job, clock, canonical)?;
        job.normalize_startup_time(canonical.time())?;
    }
    refresh_date(&mut job, &clock.pdf_date(), &canonical.pdf_date())
        .ok_or("unsupported startup date")?;
    job.runtime.normalize_date(canonical);
    let state = PreamblePoint(&job)
        .capture()
        .ok_or("unsupported startup state")?;
    drop(job);
    if host.0.get() {
        return Err("startup accessed host".into());
    }
    Ok(state)
}
