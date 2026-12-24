use super::{InputProvider, TexEngine};

/// A continuation of one source job at the end of its preamble. The same
/// root snapshot, options, job clock and execution budgets apply to each pass.
/// The host must revalidate all earlier input requests before resuming.
pub struct TexPreamble(pub(super) Box<TexEngine<'static>>);

impl TexPreamble {
    /// Resume with this pass's provider. If cancellation is required, install
    /// its callback on the returned engine before executing another token.
    pub fn resume<'a>(&self, provider: &'a mut dyn InputProvider) -> TexEngine<'a> {
        self.0
            .fork_preamble(Some(provider))
            .expect("validated preamble")
    }
}

/// A safe boundary in the interpreter loop. The host can skip the copy
/// when an earlier input could not be recorded.
pub struct PreamblePoint<'engine, 'job>(pub(super) &'engine TexEngine<'job>);

impl PreamblePoint<'_, '_> {
    pub fn capture(self) -> Option<TexPreamble> {
        self.0.checkpoint_preamble()
    }
}

pub(super) struct Capture<'a> {
    pub offset: usize,
    pub save: Box<dyn FnOnce(PreamblePoint<'_, 'a>) + 'a>,
}

impl<'a> TexEngine<'a> {
    /// Try to capture at the next main control boundary at or past this
    /// root byte offset. The offset is a scheduling hint only. The scanner
    /// continues normally and may read past it or never reach it.
    pub fn capture_preamble_at(
        &mut self,
        offset: usize,
        save: impl FnOnce(PreamblePoint<'_, 'a>) + 'a,
    ) {
        self.preamble = Some(Capture {
            offset,
            save: Box::new(save),
        });
    }
}

impl TexEngine<'_> {
    fn checkpoint_preamble(&self) -> Option<TexPreamble> {
        if self.source_index != self.source_map.main_source
            || self.source_map.main_source().is_none()
            || self.pseudo_input.is_some()
            || !self.boxes.paragraphs.enabled
            || self.boxes.format_boundary_error().is_some()
            || self.latex.format_boundary_error().is_some()
            || self.page.output_active
            || !self.shipped_pages().is_empty()
            || !self.alignment_tails.is_empty()
            || self.streams.read_context.is_some()
            || self.in_output_expansion()
            || self.scanner_context.is_some()
            || self.expanded_token_depth != 0
            || self.definition_scanner_depth != 0
            || self.number_depth != 0
            || self.pdf_save_pos.position() != [0, 0]
            || !self.source_map.recovered_errors.is_empty()
        {
            return None;
        }
        Some(TexPreamble(Box::new(self.fork_preamble(None)?)))
    }

    fn fork_preamble<'a>(
        &self,
        provider: Option<&'a mut dyn InputProvider>,
    ) -> Option<TexEngine<'a>> {
        Some(TexEngine {
            alignments: self.alignments.clone_for_preamble()?,
            alignment_tails: Default::default(),
            math: self.math.clone_for_preamble()?,
            callbacks: self.callbacks.clone(),
            end_of_file: self.end_of_file.clone(),
            input_nesting: Default::default(),
            provenance: self.provenance.clone(),
            runtime: self.runtime.clone_for_preamble()?,
            characters: self.characters.clone(),
            streams: self.streams.clone(),
            md5_digests: self.md5_digests.clone(),
            last_pdf_match: self.last_pdf_match.clone(),
            fonts: self.fonts.clone(),
            boxes: self.boxes.clone(),
            marks: self.marks.clone(),
            page: self.page.clone(),
            output_lock: self.output_lock.clone(),
            pdf_catalog: self.pdf_catalog.clone(),
            pdf_info: self.pdf_info.clone(),
            pdf_trailer_seed: self.pdf_trailer_seed.clone(),
            pdf_glyphs: self.pdf_glyphs.clone(),
            pdf_save_pos: self.pdf_save_pos,
            pdf_no_builtin_to_unicode: self.pdf_no_builtin_to_unicode.clone(),
            pdf_input_budget: self.pdf_input_budget.clone(),
            images: self.images.clone(),
            hyphenation: self.hyphenation.clone(),
            integer_parameters: self.integer_parameters,
            primitive_labels: self.primitive_labels.clone(),
            scanner_context: self.scanner_context,
            definition_preview: self.definition_preview.clone(),
            definition_scanner_depth: self.definition_scanner_depth,
            literal_collection: self.literal_collection,
            measurements: self.measurements.clone(),
            latex: self.latex.clone_for_preamble(),
            source: self.source.clone(),
            input_mode: self.input_mode,
            input_mode_locked: self.input_mode_locked,
            provider,
            source_index: self.source_index,
            source_base: self.source_base,
            source_limit: self.source_limit,
            synthetic_endline_consumed: self.synthetic_endline_consumed,
            input_line: self.input_line,
            pseudo_input: None,
            input_bytes: self.input_bytes,
            scanning_input_name: self.scanning_input_name,
            scanning_csname: self.scanning_csname,
            cursor: self.cursor,
            line_state: self.line_state,
            ascii_catcodes: self.ascii_catcodes,
            unicode_catcodes: self.unicode_catcodes.clone(),
            source_map: self.source_map.clone(),
            name_ids: self.name_ids.clone(),
            par_control_id: self.par_control_id,
            name_buffer: String::new(),
            preamble: None,
            bindings: self.bindings.clone(),
            counts: self.counts.clone(),
            next_count: self.next_count,
            toks: self.toks.clone(),
            next_toks: self.next_toks,
            definition_depth: self.definition_depth,
            expanded_token_depth: self.expanded_token_depth,
            frames: self.frames.clone(),
            empty_argument: self.empty_argument.clone(),
            argument_buffer: self.argument_buffer.clone(),
            short_arguments: Default::default(),
            intrinsics: Default::default(),
            lookahead: self.lookahead,
            lookahead_frozen: self.lookahead_frozen,
            raw_frozen: self.raw_frozen,
            raw_noexpand: self.raw_noexpand,
            converted_alias: self.converted_alias,
            diagnostic_frame: self.diagnostic_frame.clone(),
            diagnostic_backup: self.diagnostic_backup,
            control_contexts: self.control_contexts.clone(),
            diagnostic_reports: self.diagnostic_reports,
            diagnostic_bytes: self.diagnostic_bytes,
            expand_after_depth: self.expand_after_depth,
            number_depth: self.number_depth,
            groups: self.groups.clone(),
            conditionals: self.conditionals.clone(),
            command_trace: self.command_trace,
            last_trace_mode: self.last_trace_mode,
            conditional_relax: self.conditional_relax,
            frozen_protection: self.frozen_protection,
            saves: self.saves.clone(),
            raw_tokens: self.raw_tokens,
            token_budget: self.token_budget,
            next_token_check: self.token_budget,
            cancellation: None,
            unproductive_expansions: self.unproductive_expansions,
        })
    }
}

impl TexEngine<'_> {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.groups.is_empty()
            && self.conditionals.is_empty()
            && self.saves.is_empty()
            && self.definition_depth == 0
            && !self.literal_collection
            && !self.scanning_input_name
            && self.last_trace_mode.is_none()
            && self.diagnostic_backup.is_none()
            && self.diagnostic_frame.is_none()
            && !self.raw_frozen
            && !self.lookahead_frozen
            && !self.raw_noexpand
            && self.converted_alias.is_none()
            && self
                .input_line
                .is_none_or(|line| line.control_edits.is_none())
            && self.runtime.stop_token.is_none()
            && self.runtime.error_recovery.is_none()
            && self.callbacks.checkpoint_ready()
            && self.marks.checkpoint_ready()
            && self.streams.checkpoint_ready()
            && self.page.checkpoint_ready()
            && self.boxes.checkpoint_ready()
            && self.math.checkpoint_ready()
            && self.alignments.checkpoint_ready()
            && self.measurements.checkpoint_ready()
            && self.fonts.checkpoint_ready()
            && self.end_of_file.checkpoint_ready(self.source_index)
            && !self.scanning_csname
            && self.frames.len() <= 64
            && self
                .frames
                .iter()
                .all(|frame| matches!(frame, super::InputFrame::BackedUp { .. }))
            && self.lookahead.is_none()
            && self.expand_after_depth == 0
            && self.argument_buffer.is_empty()
            && self.input_mode_locked
            && self.source_limit == self.source.len()
            && self.checksummed_file_inputs().next().is_none()
            && self.pdf_catalog.is_none()
            && self.pdf_save_pos.position() == [0, 0]
            && self.pdf_no_builtin_to_unicode.is_empty()
            && self.source_map.generated_files.is_empty()
            && self.source_map.checksum_sources.is_empty()
    }
}
