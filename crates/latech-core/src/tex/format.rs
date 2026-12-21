//! Reusable, immutable source formats. No external TeX process or native article
//! bootstrap participates in restoration. Native persisted bytes are versioned
//! separately from host filesystem lookup and publication policy.

use super::*;

mod envelope;
mod persist;

const EVERY_JOB_INDEX: u16 = 45000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CaptureProfile {
    Profile2 = 2,
    Profile3 = 3,
}

/// A source-executed INITEX snapshot captured at an explicitly enabled `dump`.
///
/// Each job owns mutable registers, meanings and execution stacks. Immutable
/// macro bodies, source bytes, control names and stored box trees use job-local
/// `Rc` sharing. The name index and font parameters detach on the first write.
/// Saved origins retain their original offsets; new job files are appended.
/// This type is an in-process format, not a TeX Live `.fmt` file codec.
pub struct TexFormat {
    metadata: envelope::Metadata,
    input_mode: TexInputMode,
    characters: characters::State,
    fonts: fonts::State,
    pdf_glyphs: pdf_glyphs::Mappings,
    boxes: boxes::State,
    hyphenation: hyphenation::State,
    integer_parameters: [i64; 6],
    primitive_labels: Vec<(Primitive, u32)>,
    measurements: dimensions::State,
    latex: latex::State,
    ascii_catcodes: [CatCode; 128],
    unicode_catcodes: HashMap<char, CatCode>,
    source_map: SourceMap,
    name_ids: Rc<HashMap<Rc<str>, u32>>,
    bindings: bindings::Bindings,
    counts: counts::Counts,
    next_count: u16,
    toks: RegisterMap<u16, Rc<[TexToken]>>,
    next_toks: u16,
    conditional_relax: Option<u32>,
    frozen_protection: Option<u32>,
    alignment_controls: alignments::FrozenControls,
    runtime: runtime::State,
    dump_origin: Origin,
    initialization_tokens: usize,
    input_bytes: usize,
}

impl TexFormat {
    pub fn input_mode(&self) -> TexInputMode {
        self.input_mode
    }

    pub fn code_limits(&self) -> TexCodeLimits {
        self.runtime.code_limits
    }

    pub fn source_map(&self) -> &SourceMap {
        &self.source_map
    }

    pub fn dump_origin(&self) -> Origin {
        self.dump_origin
    }

    pub fn initialization_token_count(&self) -> usize {
        self.initialization_tokens
    }

    /// Restore a new, independent job, including its one-time `everyjob` hook.
    /// Date/time is refreshed by the normal host clock rather than inherited
    /// from initialization. A provider can override that clock below.
    pub fn start_job<'a>(
        &self,
        source: &'a str,
        path: &str,
    ) -> Result<TexEngine<'a>, CompileError> {
        self.start_job_from_source(InputSnapshot {
            path: path.to_owned(),
            text: SourceText::utf8(source),
        })
    }

    pub fn start_job_from_source<'a>(
        &self,
        source: InputSnapshot,
    ) -> Result<TexEngine<'a>, CompileError> {
        if self.input_mode == TexInputMode::Unicode && !source.text.is_utf8() {
            return Err(self.source_map.error(
                self.dump_origin,
                "Unicode format requires a valid UTF-8 job snapshot",
            ));
        }
        let source_len = source.text.len();
        if self.source_map.sources.len() - self.source_map.pseudo_sources.len() >= MAX_INPUT_FILES {
            return Err(self.source_map.error(
                self.dump_origin,
                "format source count leaves no room for a new job",
            ));
        }
        if source_len > MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(self.source_map.error(
                self.dump_origin,
                "format and new job exceed the source byte budget",
            ));
        }
        let base = self
            .source_map
            .sources
            .last()
            .map_or(Some(0), |file| file.span.end.checked_add(1))
            .and_then(|base| base.checked_add(source_len).map(|end| (base, end)))
            .ok_or_else(|| {
                self.source_map
                    .error(self.dump_origin, "format source address space overflow")
            })?;
        let mut engine = TexEngine::empty_job(source.text, self.runtime.format_job());
        engine.input_mode = self.input_mode;
        engine.input_mode_locked = true;
        let clock = engine.runtime.job_clock_values();
        engine.characters = self.characters.clone();
        engine.fonts = self.fonts.clone_for_format();
        engine.pdf_glyphs = self.pdf_glyphs.clone();
        engine.boxes = self.boxes.clone_for_format();
        engine.hyphenation = self.hyphenation.clone();
        engine.integer_parameters = self.integer_parameters;
        engine.primitive_labels = self.primitive_labels.clone();
        engine.measurements = self.measurements.clone_for_format();
        engine.latex = self.latex.clone_for_format();
        engine.ascii_catcodes = self.ascii_catcodes;
        engine.unicode_catcodes = self.unicode_catcodes.clone();
        engine.source_map = self.source_map.clone();
        engine.source_map.binary_main = engine.source_map.binary_sources.len();
        engine.source_index = engine.source_map.sources.len();
        engine.source_map.main_source = engine.source_index;
        engine.source_base = base.0;
        engine.source_map.push_source(
            source.path,
            engine.source.clone(),
            Span {
                start: base.0,
                end: base.1,
            },
            None,
        );
        engine.input_bytes = self.input_bytes + source_len;
        engine.name_ids = self.name_ids.clone();
        engine.par_control_id = engine.name_ids.get("par").copied();
        engine.bindings = self.bindings.clone();
        engine.restore_missing_primitives();
        engine.counts = self.counts.clone();
        engine.counts.extend(clock);
        engine.command_trace = TraceLevel::from(engine.count_value(parameters::TRACING_COMMANDS));
        engine.next_count = self.next_count;
        engine.toks = self.toks.clone();
        engine.next_toks = self.next_toks;
        engine.conditional_relax = self.conditional_relax;
        engine.frozen_protection = self.frozen_protection;
        engine.alignments.frozen = self.alignment_controls;
        engine.prepare_input_line();
        engine.replay_every_job()?;
        Ok(engine)
    }

    pub fn start_job_with_provider<'a>(
        &self,
        source: &'a str,
        path: &str,
        provider: &'a mut dyn InputProvider,
    ) -> Result<TexEngine<'a>, CompileError> {
        let clock = provider.job_clock();
        let mut engine = self.start_job(source, path)?;
        if let Some(clock) = clock {
            engine.set_job_clock(clock);
        }
        engine.provider = Some(provider);
        Ok(engine)
    }

    pub fn start_job_with_source<'a>(
        &self,
        source: InputSnapshot,
        provider: &'a mut dyn InputProvider,
    ) -> Result<TexEngine<'a>, CompileError> {
        let clock = provider.job_clock();
        let mut engine = self.start_job_from_source(source)?;
        if let Some(clock) = clock {
            engine.set_job_clock(clock);
        }
        engine.provider = Some(provider);
        Ok(engine)
    }
}

impl TexEngine<'_> {
    fn restore_missing_primitives(&mut self) {
        use pdf_graphics::Command::{FakeSpace, InterwordSpace};
        use pdf_links::Command as PdfLinkCommand;

        self.restore_primitive("accent", Primitive::Character(characters::Command::Accent));
        self.restore_primitive(
            "pdfmajorversion",
            Primitive::Parameter(parameters::Command::Integer(parameters::PDF_MAJOR_VERSION)),
        );
        self.restore_primitive(
            "pdfsuppresswarningdupdest",
            Primitive::Parameter(parameters::Command::Integer(
                parameters::PDF_SUPPRESS_WARNING_DUP_DEST,
            )),
        );
        self.restore_primitive(
            "pdfsuppressptexinfo",
            Primitive::Parameter(parameters::Command::Integer(
                parameters::PDF_SUPPRESS_PTEX_INFO,
            )),
        );
        self.restore_primitive(
            "pdfmapfile",
            Primitive::Runtime(runtime::Command::PdfMapFile),
        );
        self.restore_primitive(
            "pdftrailerid",
            Primitive::Runtime(runtime::Command::PdfTrailerId),
        );
        self.restore_primitive(
            "pdfdestmargin",
            Primitive::Parameter(parameters::Command::Measurement(
                dimensions::RegisterKind::Dimen,
                parameters::PDF_DEST_MARGIN,
            )),
        );
        self.restore_primitive(
            "pdfthreadmargin",
            Primitive::Parameter(parameters::Command::Measurement(
                dimensions::RegisterKind::Dimen,
                parameters::PDF_THREAD_MARGIN,
            )),
        );
        for command in [
            PdfLinkCommand::Thread,
            PdfLinkCommand::StartThread,
            PdfLinkCommand::EndThread,
        ] {
            self.restore_primitive(command.name(), Primitive::PdfLink(command));
        }
        for command in [InterwordSpace(true), InterwordSpace(false), FakeSpace] {
            self.restore_primitive(command.name(), Primitive::PdfGraphics(command));
        }
        if self.pdftex_compatibility_enabled() {
            self.restore_primitive(
                "pdfpageref",
                Primitive::Utility(utilities::Command::PageRef),
            );
            self.restore_primitive(
                "pdfsavepos",
                Primitive::PdfSavePos(pdf_savepos::Command::SavePos),
            );
            self.restore_primitive(
                "pdflastxpos",
                Primitive::Runtime(runtime::Command::PdfLastXPos),
            );
            self.restore_primitive(
                "pdflastypos",
                Primitive::Runtime(runtime::Command::PdfLastYPos),
            );
            self.restore_primitive(
                "pdfpagebox",
                Primitive::Parameter(parameters::Command::Integer(parameters::PDF_PAGEBOX)),
            );
            self.restore_primitive(
                "pdfpxdimen",
                Primitive::Parameter(parameters::Command::Measurement(
                    dimensions::RegisterKind::Dimen,
                    parameters::PDF_PX_DIMEN,
                )),
            );
            self.restore_primitive(
                "pdfforcepagebox",
                Primitive::Parameter(parameters::Command::Integer(parameters::PDF_FORCE_PAGEBOX)),
            );
            self.restore_primitive(
                "pdfoptionalwaysusepdfpagebox",
                Primitive::Parameter(parameters::Command::Integer(
                    parameters::PDF_OPTION_ALWAYS_USE_PDFPAGEBOX,
                )),
            );
            self.restore_primitive(
                "pdfinclusionerrorlevel",
                Primitive::Parameter(parameters::Command::Integer(
                    parameters::PDF_INCLUSION_ERRORLEVEL,
                )),
            );
            self.restore_primitive(
                "pdfoptionpdfinclusionerrorlevel",
                Primitive::Parameter(parameters::Command::Integer(
                    parameters::PDF_OPTION_PDF_INCLUSION_ERRORLEVEL,
                )),
            );
            self.restore_primitive(
                "pdfsuppresswarningpagegroup",
                Primitive::Parameter(parameters::Command::Integer(
                    parameters::PDF_SUPPRESS_WARNING_PAGE_GROUP,
                )),
            );
            self.restore_primitive(
                "pdffontsize",
                Primitive::Runtime(runtime::Command::PdfFontSize),
            );
            self.restore_primitive(
                "pdfmovechars",
                Primitive::Parameter(parameters::Command::Integer(parameters::PDF_MOVE_CHARS)),
            );
            self.restore_primitive(
                "pdfincludechars",
                Primitive::Runtime(runtime::Command::PdfIncludeChars),
            );
        }
    }

    fn restore_primitive(&mut self, name: &str, primitive: Primitive) {
        // Labels survive even when initialization deliberately undefines a
        // primitive. Only a format predating its label needs a new binding.
        if self.primitive_labels.iter().any(|&(p, _)| p == primitive) {
            return;
        }
        let id = self.intern(name);
        if self.bindings.get(&Key::Control(id)).is_none() {
            self.primitive_labels.push((primitive, id));
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
        }
    }

    /// Opt in to terminating INITEX at `dump` and capturing an in-memory format.
    /// Ordinary INITEX still rejects unsupported persistent format output.
    pub fn enable_format_capture(&mut self) -> Result<(), &'static str> {
        if !self.runtime.initialization || self.raw_tokens != 0 || self.runtime.finished {
            return Err("format capture must be enabled before executing initialization source");
        }
        self.runtime.capture_format = true;
        Ok(())
    }

    /// INITEX may produce grouping and paragraph boundaries but no typeset material.
    pub fn initialization_output_allowed(&self, kind: TexTokenKind) -> bool {
        matches!(
            kind,
            TexTokenKind::Space
                | TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
        ) || self.is_paragraph_end_primitive(kind)
    }

    /// Drive a configured initialization job through its enabled dump boundary.
    /// Keep the engine available for diagnostics and staged writes on return.
    pub fn run_format_initialization(&mut self) -> Result<(), CompileError> {
        while let Some(token) = self.next()? {
            if !self.initialization_output_allowed(token.kind) {
                return Err(self.source_map.error(
                    token.origin,
                    "format initialization produced document output",
                ));
            }
        }
        Ok(())
    }

    /// Capture only after the actual primitive `dump` completed successfully.
    /// Staged outputs/messages are job results and never replay in later jobs.
    pub fn capture_format(&self) -> Result<TexFormat, CompileError> {
        if self.source_map.main_source().is_none() {
            return Err(self.source_map.error(
                self.source_map.main_origin(),
                "format provenance was already drained; capture before taking the source map",
            ));
        }
        let origin = self.runtime.dump_origin.ok_or_else(|| {
            self.source_map.error(
                self.source_map.main_origin(),
                "initialization did not finish with an enabled \\dump",
            )
        })?;
        self.check_format_boundary(origin)?;
        let mut source_map = self.source_map.clone();
        source_map.expansions.freeze_format();
        source_map.checksum_sources.clear();
        source_map.generated_files.clear();
        source_map.warnings.clear();
        source_map.log_messages.clear();
        source_map.recovered_errors.clear();
        let mut counts = self.counts.clone();
        counts.remove(&super::parameters::TEXXET_STATE);
        Ok(TexFormat {
            metadata: envelope::Metadata::captured(),
            input_mode: self.input_mode,
            characters: self.characters.clone(),
            fonts: self.fonts.clone_for_format(),
            pdf_glyphs: self.pdf_glyphs.clone(),
            boxes: self.snapshot_alignment_registers()?,
            hyphenation: self.hyphenation.clone(),
            integer_parameters: self.integer_parameters,
            primitive_labels: self.primitive_labels.clone(),
            measurements: self.measurements.clone_for_format(),
            latex: self.latex.clone_for_format(),
            ascii_catcodes: self.ascii_catcodes,
            unicode_catcodes: self.unicode_catcodes.clone(),
            source_map,
            name_ids: self.name_ids.clone(),
            bindings: self.bindings.clone(),
            counts,
            next_count: self.next_count,
            toks: self.toks.clone(),
            next_toks: self.next_toks,
            conditional_relax: self.conditional_relax,
            frozen_protection: self.frozen_protection,
            alignment_controls: self.alignments.frozen,
            runtime: self.runtime.format_job(),
            dump_origin: origin,
            initialization_tokens: self.raw_tokens,
            input_bytes: self.input_bytes,
        })
    }

    pub(super) fn check_format_boundary(&self, origin: Origin) -> Result<(), CompileError> {
        if let Some(message) = self.page.format_boundary_error() {
            return Err(self.source_map.error(origin, message));
        }
        if self
            .pdf_catalog
            .as_ref()
            .is_some_and(|catalog| catalog.metadata.is_some())
        {
            return Err(self.source_map.error(
                origin,
                "cannot capture a format containing a PDF catalog /Metadata reference",
            ));
        }
        if self.images.has_registrations() {
            return Err(self.source_map.error(
                origin,
                "cannot capture a format containing registered images, PDF forms or PDF objects",
            ));
        }
        if self.images.has_font_state() {
            return Err(self.source_map.error(
                origin,
                "cannot capture a format after PDF font use or character inclusion",
            ));
        }
        if !self.groups.is_empty() || !self.saves.is_empty() {
            return Err(self.source_map.error(
                origin,
                "cannot capture a format inside an unfinished group or conditional",
            ));
        }
        if self.definition_scanner_depth != 0
            || self.definition_depth != 0
            || self.expanded_token_depth != 0
            || self.literal_collection
            || self.number_depth != 0
            || self.scanning_input_name
        {
            return Err(self.source_map.error(
                origin,
                "cannot capture a format during token or operand scanning",
            ));
        }
        if let Some(message) = [
            self.fonts.format_boundary_error(),
            self.boxes.format_boundary_error(),
            self.measurements.format_boundary_error(),
            self.latex.format_boundary_error(),
        ]
        .into_iter()
        .flatten()
        .next()
        {
            return Err(self.source_map.error(origin, message));
        }
        Ok(())
    }

    fn replay_every_job(&mut self) -> Result<(), CompileError> {
        let hook = self.tok_value(EVERY_JOB_INDEX);
        let Some(first) = hook.first() else {
            return Ok(());
        };
        let call = self.source_map.main_origin();
        let source = diagnostics::TokenListSource::Parameter(EVERY_JOB_INDEX);
        self.trace_token_list(source, &hook, call)?;
        let name = self.intern("everyjob");
        let trace = self.record_expansion_trace(call, first.origin, name)?;
        let tokens = hook
            .iter()
            .copied()
            .map(|mut token| {
                token.origin.expansion = Some(trace);
                token
            })
            .collect();
        self.push_token_list(source, tokens, call)
    }
}
