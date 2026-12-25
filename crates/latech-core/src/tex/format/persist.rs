//! Exact, portable native snapshots. Host file lookup and publication policy
//! deliberately stay outside this codec.
use super::super::format_io::{Decoder, Encoder, MAX_DECODE_ALLOCATION};
use super::*;
use crate::{
    BinarySource, ExpansionTrace, ExpansionTraces, RawSourceSnapshot, SourceFile,
    source::{DefinitionIndex, MAX_FORMAT_TRACE_ENTRIES},
};

mod checkpoint;

// Native snapshots start directly with the input mode (0 or 1). Profile 3
// prefixes that byte only when capture selected narrower numeric bounds.
const TEX82_LIMITS_TAG: u8 = 2;
const ETEX_LIMITS_TAG: u8 = 3;

fn has_par_token_name(labels: &[(Primitive, u32)]) -> bool {
    labels
        .iter()
        .any(|&(primitive, _)| primitive == Primitive::Runtime(runtime::Command::ParTokenName))
}

impl TexFormat {
    /// Identifies the current kernel producer for host-managed format caches.
    /// Explicit snapshots can still be read from older compatible producers.
    pub fn producer_id() -> &'static str {
        env!("LATECH_NATIVE_FORMAT_PRODUCER")
    }

    /// Encode the snapshot with its original capture provenance and its
    /// selected replay profile, using the current native wire version.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        self.to_bytes_with_limit(super::super::format_io::MAX_NATIVE_FORMAT_BYTES)
    }

    /// Enforce a host's smaller transport budget during encoding.
    pub fn to_bytes_with_limit(&self, limit: usize) -> Result<Vec<u8>, String> {
        let mut writer = Encoder::with_byte_limit(limit);
        writer.raw(&[0; envelope::HEADER_BYTES])?;
        self.encode_state(&mut writer, None)?;
        let mut bytes = writer.finish();
        self.metadata.write(&mut bytes);
        Ok(bytes)
    }

    /// Restore a bounded native format, rejecting incompatible profiles,
    /// malformed graphs and corrupt or trailing bytes. Loading runs no source.
    /// The caller decides when changed dependencies require a fresh capture.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::from_bytes_with_allocation_limit(bytes, MAX_DECODE_ALLOCATION)
    }

    /// Restore a format under a caller's tighter decoded allocation budget.
    pub fn from_bytes_with_allocation_limit(
        bytes: &[u8],
        allocation_limit: usize,
    ) -> Result<Self, String> {
        Self::read_bytes(bytes, envelope::LoadIntent::Replay, allocation_limit)
    }

    /// Reuse eligible profile 2 initialization state under current replay
    /// semantics. The snapshot keeps its capture profile and producer.
    /// This operation validates the stored state without running TeX.
    /// Later jobs can behave differently from jobs run under profile 2.
    pub fn upgrade_replay_from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::read_bytes(bytes, envelope::LoadIntent::Upgrade, MAX_DECODE_ALLOCATION)
    }

    fn read_bytes(
        bytes: &[u8],
        intent: envelope::LoadIntent,
        allocation_limit: usize,
    ) -> Result<Self, String> {
        let (metadata, mut reader) = envelope::read(bytes, intent, allocation_limit)?;
        let mut format = Self::decode_state(&mut reader, metadata, None)?;
        reader.finish()?;
        format.source_map.expansions.freeze_format();
        Ok(format)
    }

    /// Opaque identity of the validated file used to restore this snapshot.
    /// A snapshot captured in memory has no stored identity.
    pub fn stored_identity(&self) -> Option<String> {
        self.metadata.identity()
    }

    fn encode_state(
        &self,
        writer: &mut Encoder,
        checkpoint: Option<checkpoint::Capture<'_>>,
    ) -> Result<(), String> {
        match (self.metadata.capture_profile(), self.code_limits()) {
            (_, TexCodeLimits::Native) => {}
            (CaptureProfile::Profile3, TexCodeLimits::Tex82) => writer.u8(TEX82_LIMITS_TAG)?,
            (CaptureProfile::Profile3, TexCodeLimits::Etex) => writer.u8(ETEX_LIMITS_TAG)?,
            (CaptureProfile::Profile2, _) => {
                return Err("profile 2 requires native code limits".into());
            }
        }
        writer.u8(match self.input_mode {
            TexInputMode::Unicode => 0,
            TexInputMode::ClassicBytes => 1,
        })?;
        // Set when only the changes since this format matter.
        let base = checkpoint.filter(|c| c.changes).map(|c| c.format);
        write_source_map(writer, &self.source_map, checkpoint)?;
        // Fonts establish the ID space used by tokens, meanings and box glyphs.
        self.fonts
            .encode_format(base.map(|base| &base.fonts), writer)?;
        self.characters.encode_format(writer)?;
        self.measurements.encode_format(writer)?;
        match base {
            Some(base) => self.hyphenation.encode_changes(&base.hyphenation, writer)?,
            None => self.hyphenation.encode_format(writer)?,
        }
        self.boxes.encode_format(writer)?;
        self.latex.encode_format(writer)?;
        for &value in &self.integer_parameters {
            writer.i64(value)?;
        }
        writer.usize(self.primitive_labels.len())?;
        for &(primitive, name) in &self.primitive_labels {
            writer.primitive(primitive)?;
            writer.u32(name)?;
        }
        for &code in &self.ascii_catcodes {
            writer.u8(code as u8)?;
        }
        let mut categories: Vec<_> = self.unicode_catcodes.iter().collect();
        categories.sort_unstable_by_key(|(ch, _)| **ch);
        writer.usize(categories.len())?;
        for (&ch, &code) in categories {
            writer.char(ch)?;
            writer.u8(code as u8)?;
        }
        // Frozen control IDs are excluded from the public name interner.
        // A new one always extends the names of the source map as well.
        let mut names: Vec<_> = match base {
            Some(_) => Vec::new(),
            None => self.name_ids.iter().collect(),
        };
        names.sort_unstable_by_key(|(_, id)| **id);
        writer.usize(names.len())?;
        for (name, &id) in names {
            writer.string(name)?;
            writer.u32(id)?;
        }
        if has_par_token_name(&self.primitive_labels) {
            writer.bool(self.boxes.paragraphs.token_name.is_some())?;
            if let Some(key) = self.boxes.paragraphs.token_name {
                writer.key(key)?;
            }
        }
        match base {
            Some(base) => self.bindings.encode_changes(&base.bindings, writer)?,
            None => self.bindings.encode_format(writer)?,
        }
        let mut counts: Vec<_> = self
            .counts
            .iter()
            .filter(|(index, _)| !(40020..=40023).contains(index))
            .collect();
        counts.sort_unstable_by_key(|(index, _)| *index);
        writer.usize(counts.len())?;
        for (index, value) in counts {
            writer.u16(index)?;
            writer.i64(value)?;
        }
        writer.u16(self.next_count)?;
        let mut tokens: Vec<_> = self.toks.iter().collect();
        tokens.sort_unstable_by_key(|(index, _)| **index);
        writer.usize(tokens.len())?;
        for (&index, value) in tokens {
            writer.u16(index)?;
            if let Some(base) = base {
                let old = base.toks.get(&index);
                let same = old.is_some_and(|old| std::rc::Rc::ptr_eq(old, value));
                writer.bool(same)?;
                if same {
                    continue;
                }
            }
            writer.tokens(value)?;
        }
        writer.u16(self.next_toks)?;
        for id in [
            self.conditional_relax,
            self.alignment_controls.preamble_marker,
            self.alignment_controls.end_template,
        ] {
            writer.bool(id.is_some())?;
            if let Some(id) = id {
                writer.u32(id)?;
            }
        }
        writer.u8(self.runtime.format_interaction_mode())?;
        writer.origin(self.dump_origin)?;
        writer.usize(self.initialization_tokens)?;
        writer.usize(self.input_bytes)?;
        self.boxes.paragraphs.encode_penalties(
            writer,
            &self.primitive_labels,
            &self.source_map.names,
            self.metadata.capture_profile(),
        )?;
        self.pdf_glyphs.encode_format(
            base.map(|base| &base.pdf_glyphs),
            writer,
            &self.primitive_labels,
        )
    }

    fn decode_state(
        reader: &mut Decoder<'_>,
        metadata: envelope::Metadata,
        mut checkpoint: Option<&mut checkpoint::Restore<'_>>,
    ) -> Result<Self, String> {
        let capture = metadata.capture_profile();
        let (limits, input_tag) = match (capture, reader.u8()?) {
            (CaptureProfile::Profile3, TEX82_LIMITS_TAG) => (TexCodeLimits::Tex82, reader.u8()?),
            (CaptureProfile::Profile3, ETEX_LIMITS_TAG) => (TexCodeLimits::Etex, reader.u8()?),
            (_, tag) => (TexCodeLimits::Native, tag),
        };
        let input_mode = match input_tag {
            0 => TexInputMode::Unicode,
            1 => TexInputMode::ClassicBytes,
            _ => return reader.fail("unknown stored input character mode"),
        };
        reader.set_code_limits(limits);
        read_source_map(reader, checkpoint.as_deref_mut())?;
        if input_mode == TexInputMode::Unicode && !reader.source_map.raw_sources.is_empty() {
            return reader.fail("Unicode format contains a raw source snapshot");
        }
        let fonts = fonts::State::decode_format(reader, capture)?;
        let characters = characters::State::decode_format(reader)?;
        let measurements = dimensions::State::decode_format(reader)?;
        let hyphenation = hyphenation::State::decode_format(reader)?;
        let mut boxes = boxes::State::decode_format(reader, capture)?;
        let latex = latex::State::decode_format(reader)?;
        let mut integer_parameters = [0; 6];
        for value in &mut integer_parameters {
            *value = read_integer(reader)?;
        }
        let count = reader.count(4096, 8)?;
        let mut primitive_labels = reader.vector(count)?;
        for _ in 0..count {
            primitive_labels.push(reader.primitive_label()?);
        }
        let mut ascii_catcodes = [CatCode::Other; 128];
        for code in &mut ascii_catcodes {
            *code = read_category(reader)?;
        }
        let count = reader.count(0x11_0000, 5)?;
        let mut unicode_catcodes = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let ch = reader.character_code()?;
            if ch.is_ascii() || previous.is_some_and(|previous| ch <= previous) {
                return reader.fail("unordered, duplicate or ASCII Unicode category entry");
            }
            previous = Some(ch);
            unicode_catcodes.insert(ch, read_category(reader)?);
        }
        let count = reader.count(reader.source_map.names.len(), 12)?;
        let mut name_ids = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let name = reader.string_slice()?;
            reader.claim(name.len() + 2 * std::mem::size_of::<usize>())?;
            let id = reader.name_id()?;
            if previous.is_some_and(|previous| id <= previous)
                || reader.source_map.names[id as usize] != name
                || name_ids.insert(Rc::<str>::from(name), id).is_some()
            {
                return reader.fail("inconsistent control-sequence interner");
            }
            previous = Some(id);
        }
        if has_par_token_name(&primitive_labels) && reader.bool()? {
            let key = reader.key()?;
            if let Key::Control(id) = key
                && name_ids.get(reader.source_map.names[id as usize].as_str()) != Some(&id)
            {
                return reader.fail("invalid paragraph control sequence");
            }
            boxes.paragraphs.token_name = Some(key);
        }
        let bindings = bindings::Bindings::decode_format(reader)?;
        reader.validate_primitive_labels(input_mode)?;
        let count = reader.count(65_536, 10)?;
        let mut counts = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let index = reader.u16()?;
            // Only registered parameters may use the private slots above user
            // registers. Native payloads retain their original map encoding.
            if limits != TexCodeLimits::Native
                && index > limits.max_register_index()
                && !primitive_labels.iter().any(|&(primitive, _)| {
                    matches!(primitive, Primitive::Parameter(command) if command.integer_index() == Some(index))
                })
            {
                return reader.fail("invalid count register index");
            }
            if (40020..=40023).contains(&index)
                || previous.is_some_and(|previous| index <= previous)
            {
                return reader.fail("unordered, duplicate or volatile count register");
            }
            previous = Some(index);
            counts.insert(index, read_integer(reader)?);
        }
        let counts = counts::Counts::from_map(counts);
        let next_count = read_allocator(reader)?;
        let count = reader.count(65_536, 6)?;
        let mut toks = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let index = reader.u16()?;
            if limits != TexCodeLimits::Native
                && index > limits.max_register_index()
                && !primitive_labels
                    .iter()
                    .any(|&(primitive, _)| match primitive {
                        Primitive::Parameter(command) => command.token_index() == Some(index),
                        Primitive::Box(command) => command.token_parameter() == Some(index),
                        _ => false,
                    })
            {
                return reader.fail("invalid token register index");
            }
            if previous.is_some_and(|previous| index <= previous) {
                return reader.fail("unordered or duplicate token register");
            }
            previous = Some(index);
            toks.insert(index, reader.tokens()?);
        }
        let next_toks = read_allocator(reader)?;
        let mut frozen_ids = [None; 3];
        for id in &mut frozen_ids {
            if reader.bool()? {
                *id = Some(reader.name_id()?);
            }
        }
        let [conditional_relax, preamble_marker, end_template] = frozen_ids;
        if let Some(id) = conditional_relax
            && (reader.source_map.names[id as usize] != "relax"
                || !matches!(
                    bindings.get(&Key::Control(id)),
                    Some(Meaning::Primitive(Primitive::Relax))
                )
                || name_ids.get("relax") == Some(&id))
        {
            return reader.fail("invalid frozen conditional relax identity");
        }
        // The extra frozen identities are optional and absent from the
        // public interner. No new fields are needed in older snapshots.
        let private_id = |name: &str| {
            let public = name_ids.get(name).copied();
            reader
                .source_map
                .names
                .iter()
                .enumerate()
                .find_map(|(i, entry)| {
                    let id = i as u32;
                    (entry == name && Some(id) != public).then_some(id)
                })
        };
        let mut frozen_count = frozen_ids.iter().flatten().count();
        let endv = if name_ids.len() + frozen_count < reader.source_map.names.len() {
            private_id(alignments::ENDV_NAME)
        } else {
            None
        };
        for (id, name, primitive) in [
            (endv, alignments::ENDV_NAME, alignments::ENDV),
            (
                preamble_marker,
                alignments::PREAMBLE_MARKER_NAME,
                Primitive::Relax,
            ),
            (
                end_template,
                alignments::END_TEMPLATE_NAME,
                alignments::END_TEMPLATE,
            ),
        ] {
            if let Some(id) = id
                && (reader.source_map.names[id as usize] != name
                    || !matches!(
                        bindings.get(&Key::Control(id)),
                        Some(Meaning::Primitive(value)) if *value == primitive
                    )
                    || name_ids.get(name) == Some(&id)
                    || primitive_labels.iter().any(|&(_, label)| label == id))
            {
                return reader.fail("invalid frozen alignment control identity");
            }
        }
        frozen_count += usize::from(endv.is_some());
        let frozen_protection =
            if name_ids.len() + frozen_count + 1 == reader.source_map.names.len() {
                let id =
                    private_id(FROZEN_PROTECTION_NAME).ok_or("invalid frozen definition target")?;
                if primitive_labels.iter().any(|&(_, label)| label == id) {
                    return reader.fail("primitive label uses frozen definition target");
                }
                Some(id)
            } else if name_ids.len() + frozen_count != reader.source_map.names.len() {
                return reader.fail("source name is missing from its public interner");
            } else {
                None
            };
        let runtime = runtime::State::from_format(reader.u8()?, limits)
            .ok_or("native format has an invalid interaction mode")?;
        let dump_origin = reader.origin()?;
        let initialization_tokens = reader.usize()?;
        if initialization_tokens == 0 || initialization_tokens > MAX_EXECUTION_TOKEN_BUDGET {
            return reader.fail("invalid initialization token count");
        }
        let mut input_bytes = reader.usize()?;
        if let Some(resume) = checkpoint {
            input_bytes = resume.adjust_bytes(input_bytes)?;
        }
        let actual_bytes = reader
            .source_map
            .sources
            .iter()
            .try_fold(0usize, |total, file| {
                total.checked_add(file.span.end - file.span.start)
            })
            .and_then(|total| {
                reader
                    .source_map
                    .binary_sources
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !reader.source_map.metadata_sources.contains(index))
                    .try_fold(total, |total, (_, file)| total.checked_add(file.byte_len))
            });
        if input_bytes > MAX_INPUT_BYTES || Some(input_bytes) != actual_bytes {
            return reader.fail("format source byte accounting is inconsistent");
        }
        boxes
            .paragraphs
            .decode_penalties(reader, &primitive_labels, capture)?;
        let pdf_glyphs = pdf_glyphs::Mappings::decode_format(reader, &primitive_labels)?;
        Ok(Self {
            metadata,
            input_mode,
            characters,
            fonts,
            pdf_glyphs,
            boxes,
            hyphenation,
            integer_parameters,
            primitive_labels,
            measurements,
            latex,
            ascii_catcodes,
            unicode_catcodes,
            source_map: std::mem::take(&mut reader.source_map),
            name_ids: reader.snapshot(name_ids)?,
            bindings,
            counts,
            next_count,
            toks,
            next_toks,
            conditional_relax,
            frozen_protection,
            alignment_controls: alignments::FrozenControls {
                preamble_marker,
                end_template,
                endv,
            },
            runtime,
            dump_origin,
            initialization_tokens,
            input_bytes,
        })
    }
}

fn read_integer(reader: &mut Decoder<'_>) -> Result<i64, String> {
    // Internal dimensions and box aggregates can reach these stores without
    // passing the literal scanner's narrower MAX_TEX_INTEGER conversion.
    reader.i64()
}

fn read_allocator(reader: &mut Decoder<'_>) -> Result<u16, String> {
    let value = reader.u16()?;
    if !(10..=reader.code_limits().max_register_index() + 1).contains(&value) {
        return reader.fail("invalid register allocator cursor");
    }
    Ok(value)
}

fn read_category(reader: &mut Decoder<'_>) -> Result<CatCode, String> {
    CatCode::from_number(u32::from(reader.u8()?))
        .ok_or_else(|| "native format contains an invalid category code".into())
}

fn write_indices(writer: &mut Encoder, values: &[usize]) -> Result<(), String> {
    writer.usize(values.len())?;
    for &value in values {
        writer.usize(value)?;
    }
    Ok(())
}

fn read_indices(
    reader: &mut Decoder<'_>,
    limit: usize,
    item_limit: usize,
) -> Result<Vec<usize>, String> {
    let count = reader.count(limit.min(item_limit), 8)?;
    let mut values = reader.vector(count)?;
    for _ in 0..count {
        let value = reader.usize()?;
        if value >= limit || values.contains(&value) {
            return reader.fail("invalid or duplicate source role index");
        }
        values.push(value);
    }
    Ok(values)
}

fn write_source_map(
    writer: &mut Encoder,
    map: &SourceMap,
    checkpoint: Option<checkpoint::Capture<'_>>,
) -> Result<(), String> {
    if !map.generated_files.is_empty()
        || !map.warnings.is_empty()
        || !map.log_messages.is_empty()
        || !map.recovered_errors.is_empty()
    {
        return Err("format snapshot contains transient outputs or diagnostics".into());
    }
    let base = checkpoint
        .filter(|c| c.changes)
        .map(|c| &c.format.source_map);
    if base.is_some_and(|base| !map.names.starts_with(&base.names)) {
        return Err("changed format names".into());
    }
    writer.usize(map.names.len())?;
    for name in map
        .names
        .iter()
        .skip(base.map_or(0, |base| base.names.len()))
    {
        writer.string(name)?;
    }
    writer.usize(map.sources.len())?;
    // Sources never change once a map holds them.
    let kept = base.map_or(0, |base| base.sources.len());
    for (index, file) in map.sources.iter().enumerate().skip(kept) {
        writer.string(&file.path)?;
        let source = map.source_text(index).ok_or("missing source snapshot")?;
        if let Some(c) = checkpoint.as_ref().filter(|_| index == map.main_source) {
            writer.bytes(&source.as_bytes()[..c.prefix])?;
        } else {
            writer.source_text(&source)?;
        }
        writer.usize(file.span.start)?;
        writer.usize(file.span.end)?;
        let origin_tag = match (map.is_pseudo_input(index), file.included_from) {
            (true, Some(_)) => 2,
            (false, Some(_)) => 1,
            (false, None) => 0,
            (true, None) => return Err("pseudo-file has no source call".into()),
        };
        writer.u8(origin_tag)?;
        if let Some(origin) = file.included_from {
            writer.origin(origin)?;
        }
    }
    writer.usize(map.main_source)?;
    let frozen = checkpoint.map_or(0, |c| c.format.source_map.expansions.len());
    writer.usize(
        map.expansions
            .len()
            .checked_sub(frozen)
            .ok_or("missing format provenance")?,
    )?;
    for trace in (frozen..map.expansions.len()).filter_map(|index| map.expansions.get(index)) {
        writer.origin(trace.call)?;
        writer.origin(trace.definition)?;
        writer.u32(trace.name)?;
    }
    writer.usize(map.binary_sources.len())?;
    for file in &map.binary_sources {
        writer.string(&file.path)?;
        writer.usize(file.byte_len)?;
        writer.origin(file.loaded_from)?;
    }
    writer.usize(map.binary_main)?;
    for indices in [
        &map.metadata_sources,
        &map.managed_metadata_sources,
        &map.stream_sources,
        &map.generated_sources,
        &map.managed_sources,
    ] {
        write_indices(writer, indices)?;
    }
    Ok(())
}

fn read_source_map(
    reader: &mut Decoder<'_>,
    mut checkpoint: Option<&mut checkpoint::Restore<'_>>,
) -> Result<(), String> {
    reader.source_map.names = crate::ControlNames::decode(reader)?;
    let count = reader.count(MAX_INPUT_SNAPSHOTS, 29)?;
    if count == 0 {
        return reader.fail("native format has no source provenance");
    }
    let mut sources = reader.vector(count)?;
    let mut raw_sources = reader.vector(count)?;
    let mut pseudo_sources = reader.vector(count.min(MAX_PSEUDO_INPUTS))?;
    let mut base = 0usize;
    let mut total_bytes = 0usize;
    for index in 0..count {
        let path = reader.string()?;
        let main = checkpoint
            .as_ref()
            .is_some_and(|c| index == c.format.source_map.sources.len());
        let snapshot = if let Some(c) = checkpoint.as_ref().filter(|_| main) {
            if path != c.source.path
                || reader.bytes(MAX_INPUT_BYTES)? != &c.source.text.as_bytes()[..c.prefix]
            {
                return reader.fail("checkpoint source changed");
            }
            c.source.text.clone()
        } else {
            let original = checkpoint
                .as_ref()
                .and_then(|c| c.format.source_map.sources.get(index))
                .map(|file| &file.text);
            reader.source_text(original)?
        };
        let text = Rc::clone(snapshot.display_text());
        let physical_len = snapshot.len();
        let mut span = Span {
            start: reader.usize()?,
            end: reader.usize()?,
        };
        if let Some(c) = checkpoint.as_mut() {
            if main {
                c.install(reader, &mut span)?;
            } else {
                span = reader.relocate(span)?;
            }
        }
        total_bytes = total_bytes
            .checked_add(physical_len)
            .ok_or("native format source byte overflow")?;
        if total_bytes > MAX_INPUT_BYTES
            || span.start != base
            || span.end.checked_sub(span.start) != Some(physical_len)
        {
            return reader.fail("invalid immutable source span");
        }
        base = span
            .end
            .checked_add(1)
            .ok_or("native format source address overflow")?;
        let included_from = match reader.u8()? {
            0 => None,
            1 => Some(reader.raw_origin()?),
            2 => {
                if pseudo_sources.len() >= MAX_PSEUDO_INPUTS {
                    return reader.fail("native format exceeds the pseudo-file snapshot limit");
                }
                let origin = reader.raw_origin()?;
                if origin.span.end >= span.start {
                    return reader.fail("pseudo-file origin must precede its snapshot");
                }
                pseudo_sources.push(index);
                Some(origin)
            }
            _ => return reader.fail("invalid format source origin tag"),
        };
        if index + 1 - pseudo_sources.len() > MAX_INPUT_FILES {
            return reader.fail("native format exceeds the physical source snapshot limit");
        }
        sources.push(SourceFile {
            path,
            text,
            span,
            included_from,
        });
        if !snapshot.is_utf8() {
            raw_sources.push(RawSourceSnapshot {
                source: index,
                text: snapshot,
            });
        }
    }
    reader.source_map.sources = sources;
    reader.source_map.raw_sources = raw_sources;
    reader.source_map.pseudo_sources = pseudo_sources;
    let main_source = reader.usize()?;
    if main_source >= count || reader.source_map.is_pseudo_input(main_source) {
        return reader.fail("invalid format main source");
    }
    reader.source_map.main_source = main_source;
    let (count, trace_bytes, mut expansions) = if let Some(c) = checkpoint.as_ref() {
        if main_source != c.format.source_map.sources.len() {
            return reader.fail("invalid checkpoint root");
        }
        let count = reader.count(crate::source::MAX_TRACE_BYTES / 4, 44)?;
        reader.claim(crate::source::MAX_TRACE_BYTES)?;
        (
            count,
            crate::source::MAX_TRACE_BYTES,
            c.format.source_map.expansions.clone(),
        )
    } else {
        let count = reader.count(MAX_FORMAT_TRACE_ENTRIES, 44)?;
        let bytes = ExpansionTraces::decode_budget(count);
        reader.claim(bytes)?;
        (count, bytes, ExpansionTraces::with_capacity(count)?)
    };
    let mut valid_trace_spans = true;
    {
        let mut definitions = DefinitionIndex::default();
        for index in expansions.len()..expansions.len() + count {
            let call = reader.raw_origin()?;
            let definition = reader.raw_origin()?;
            let name = reader.name_id()?;
            if call.expansion.is_some_and(|id| id as usize >= index)
                || definition.expansion.is_some_and(|id| id as usize >= index)
            {
                return reader.fail("non-ancestral expansion provenance edge");
            }
            // Ancestry already bounds both parent IDs. Check spans before
            // packing, but report errors at the original source-map boundary.
            valid_trace_spans &=
                reader.valid_source_span(call.span) && reader.valid_source_span(definition.span);
            expansions.push(
                ExpansionTrace {
                    call,
                    definition,
                    name,
                },
                &mut definitions,
                trace_bytes,
            )?;
        }
        if let Some(c) = checkpoint {
            c.definitions = definitions;
        }
    }
    reader.source_map.expansions = expansions;
    let count = reader.count(2048, 36)?;
    let mut binary_sources = reader.vector(count)?;
    for _ in 0..count {
        binary_sources.push(BinarySource {
            path: reader.string()?,
            byte_len: reader.usize()?,
            loaded_from: reader.origin()?,
        });
    }
    reader.source_map.binary_sources = binary_sources;
    let binary_main = reader.usize()?;
    if binary_main > count {
        return reader.fail("invalid format binary-source boundary");
    }
    reader.source_map.binary_main = binary_main;
    reader.source_map.metadata_sources = read_indices(reader, count, count)?;
    reader.source_map.managed_metadata_sources = read_indices(reader, count, count)?;
    if reader
        .source_map
        .managed_metadata_sources
        .iter()
        .any(|id| !reader.source_map.metadata_sources.contains(id))
    {
        return reader.fail("managed metadata role is not metadata");
    }
    let count = reader.source_map.sources.len();
    reader.source_map.stream_sources = read_indices(reader, count, MAX_INPUT_FILES)?;
    reader.source_map.generated_sources = read_indices(reader, count, MAX_INPUT_FILES)?;
    reader.source_map.managed_sources = read_indices(reader, count, MAX_INPUT_FILES)?;
    if reader
        .source_map
        .stream_sources
        .iter()
        .chain(&reader.source_map.generated_sources)
        .chain(&reader.source_map.managed_sources)
        .any(|&index| reader.source_map.is_pseudo_input(index))
    {
        return reader.fail("native format assigns a physical source role to a pseudo-file");
    }
    for source in &reader.source_map.sources {
        if let Some(origin) = source.included_from {
            reader.validate_origin(origin)?;
        }
    }
    if !valid_trace_spans {
        return reader.fail("invalid source origin");
    }
    Ok(())
}
