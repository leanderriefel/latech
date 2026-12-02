//! Exact, portable native snapshots. Host file lookup and publication policy
//! deliberately stay outside this codec.
use super::super::format_io::{Decoder, Encoder, MAX_COLLECTION, MAX_NATIVE_FORMAT_BYTES};
use super::*;
use crate::{
    BinarySource, ExpansionTrace, ExpansionTraces, RawSourceSnapshot, SourceFile,
    source::{DefinitionIndex, MAX_FORMAT_TRACE_ENTRIES},
};

const MAGIC: &[u8; 8] = b"LTFMT\0\r\n";
const VERSION: u32 = 4;
const HEADER_BYTES: usize = 8 + 4 + 32 + 8 + 16;
const ABI: &str = env!("LATECH_NATIVE_FORMAT_ABI");

impl TexFormat {
    /// Encode this captured source format for a later process of this exact
    /// engine revision. The bytes contain immutable source snapshots and TeX
    /// definitions, never a provider, filesystem grant or initialization output.
    /// This native format is distinct from a TeX Live `.fmt` memory image.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut writer = Encoder::new();
        self.encode_payload(&mut writer)?;
        let payload = writer.finish();
        if payload.len() > MAX_NATIVE_FORMAT_BYTES - HEADER_BYTES {
            return Err("native format exceeds 256 MiB".into());
        }
        let mut output = Encoder::new();
        output.raw(MAGIC)?;
        output.u32(VERSION)?;
        output.raw(ABI.as_bytes())?;
        output.usize(payload.len())?;
        output.raw(&checksum(&payload))?;
        output.raw(&payload)?;
        Ok(output.finish())
    }

    /// Restore a bounded native format, rejecting incompatible revisions,
    /// malformed graphs and corrupt or trailing bytes. No initialization source
    /// executes while loading. An explicit format is a frozen snapshot: callers
    /// are responsible for deciding when changed source dependencies require a
    /// new format; this function never selects or refreshes a filesystem cache.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_NATIVE_FORMAT_BYTES {
            return Err("native format exceeds 256 MiB".into());
        }
        let mut header = Decoder::new(bytes);
        if header.raw(8)? != MAGIC {
            return header.fail("unrecognized native format signature; TeX Live .fmt files require a separate importer");
        }
        if header.u32()? != VERSION {
            return header.fail("unsupported native format version");
        }
        if header.raw(32)? != ABI.as_bytes() {
            return header.fail("native format was built by a different engine revision; rebuild it from initialization source");
        }
        let length = header.usize()?;
        let expected = header.raw(16)?;
        if length != header.remaining() {
            return header.fail("native format payload length mismatch");
        }
        let payload = header.raw(length)?;
        if checksum(payload) != expected {
            return header.fail("native format checksum mismatch");
        }
        let mut reader = Decoder::new(payload);
        let format = Self::decode_payload(&mut reader)?;
        reader.finish()?;
        Ok(format)
    }

    fn encode_payload(&self, writer: &mut Encoder) -> Result<(), String> {
        writer.u8(match self.input_mode {
            TexInputMode::Unicode => 0,
            TexInputMode::ClassicBytes => 1,
        })?;
        write_source_map(writer, &self.source_map)?;
        // Fonts establish the ID space used by tokens, meanings and box glyphs.
        self.fonts.encode_format(writer)?;
        self.characters.encode_format(writer)?;
        self.measurements.encode_format(writer)?;
        self.hyphenation.encode_format(writer)?;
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
        let mut names: Vec<_> = self.name_ids.iter().collect();
        names.sort_unstable_by_key(|(_, id)| **id);
        writer.usize(names.len())?;
        for (name, &id) in names {
            writer.string(name)?;
            writer.u32(id)?;
        }
        self.bindings.encode_format(writer)?;
        let mut counts: Vec<_> = self
            .counts
            .iter()
            .filter(|(index, _)| !(40020..=40023).contains(*index))
            .collect();
        counts.sort_unstable_by_key(|(index, _)| **index);
        writer.usize(counts.len())?;
        for (&index, &value) in counts {
            writer.u16(index)?;
            writer.i64(value)?;
        }
        writer.u16(self.next_count)?;
        let mut tokens: Vec<_> = self.toks.iter().collect();
        tokens.sort_unstable_by_key(|(index, _)| **index);
        writer.usize(tokens.len())?;
        for (&index, value) in tokens {
            writer.u16(index)?;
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
        Ok(())
    }

    fn decode_payload(reader: &mut Decoder<'_>) -> Result<Self, String> {
        let input_mode = match reader.u8()? {
            0 => TexInputMode::Unicode,
            1 => TexInputMode::ClassicBytes,
            _ => return reader.fail("unknown stored input character mode"),
        };
        read_source_map(reader)?;
        if input_mode == TexInputMode::Unicode && !reader.source_map.raw_sources.is_empty() {
            return reader.fail("Unicode format contains a raw source snapshot");
        }
        let fonts = fonts::State::decode_format(reader)?;
        let characters = characters::State::decode_format(reader)?;
        let measurements = dimensions::State::decode_format(reader)?;
        let hyphenation = hyphenation::State::decode_format(reader)?;
        let boxes = boxes::State::decode_format(reader)?;
        let latex = latex::State::decode_format(reader)?;
        let mut integer_parameters = [0; 6];
        for value in &mut integer_parameters {
            *value = read_integer(reader)?;
        }
        let count = reader.count(4096, 8)?;
        let mut primitive_labels = reader.vector(count)?;
        for _ in 0..count {
            primitive_labels.push((reader.primitive()?, reader.name_id()?));
        }
        reader.validate_primitive_labels(&primitive_labels)?;
        let mut ascii_catcodes = [CatCode::Other; 128];
        for code in &mut ascii_catcodes {
            *code = read_category(reader)?;
        }
        let count = reader.count(0x11_0000, 5)?;
        let mut unicode_catcodes = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let ch = reader.char()?;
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
            let name = reader.string()?;
            let id = reader.name_id()?;
            if previous.is_some_and(|previous| id <= previous)
                || reader.source_map.names[id as usize] != name
                || name_ids.insert(name, id).is_some()
            {
                return reader.fail("inconsistent control-sequence interner");
            }
            previous = Some(id);
        }
        let bindings = bindings::Bindings::decode_format(reader)?;
        let count = reader.count(65_536, 10)?;
        let mut counts = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let index = reader.u16()?;
            if (40020..=40023).contains(&index)
                || previous.is_some_and(|previous| index <= previous)
            {
                return reader.fail("unordered, duplicate or volatile count register");
            }
            previous = Some(index);
            counts.insert(index, read_integer(reader)?);
        }
        let next_count = read_allocator(reader)?;
        let count = reader.count(65_536, 6)?;
        let mut toks = reader.map(count)?;
        let mut previous = None;
        for _ in 0..count {
            let index = reader.u16()?;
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
        for (id, name, primitive) in [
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
        let frozen_count = frozen_ids.iter().flatten().count();
        if name_ids.len() + frozen_count != reader.source_map.names.len() {
            return reader.fail("source name is missing from its public interner");
        }
        let runtime = runtime::State::from_format_interaction_mode(reader.u8()?)
            .ok_or("native format has an invalid interaction mode")?;
        let dump_origin = reader.origin()?;
        let initialization_tokens = reader.usize()?;
        if initialization_tokens == 0 || initialization_tokens > MAX_EXECUTION_TOKEN_BUDGET {
            return reader.fail("invalid initialization token count");
        }
        let input_bytes = reader.usize()?;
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
        Ok(Self {
            input_mode,
            characters,
            fonts,
            boxes,
            hyphenation,
            integer_parameters,
            primitive_labels,
            measurements,
            latex,
            ascii_catcodes,
            unicode_catcodes,
            source_map: std::mem::take(&mut reader.source_map),
            name_ids,
            bindings,
            counts,
            next_count,
            toks,
            next_toks,
            conditional_relax,
            alignment_controls: alignments::FrozenControls {
                preamble_marker,
                end_template,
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
    if !(10..=32768).contains(&value) {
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

fn write_source_map(writer: &mut Encoder, map: &SourceMap) -> Result<(), String> {
    if !map.generated_files.is_empty()
        || !map.warnings.is_empty()
        || !map.log_messages.is_empty()
        || !map.recovered_errors.is_empty()
    {
        return Err("format snapshot contains transient outputs or diagnostics".into());
    }
    writer.usize(map.names.len())?;
    for name in &map.names {
        writer.string(name)?;
    }
    writer.usize(map.sources.len())?;
    for (index, file) in map.sources.iter().enumerate() {
        writer.string(&file.path)?;
        let source = map.source_text(index).ok_or("missing source snapshot")?;
        writer.source_text(&source)?;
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
    writer.usize(map.expansions.len())?;
    for trace in map.expansions.iter() {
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

fn read_source_map(reader: &mut Decoder<'_>) -> Result<(), String> {
    let count = reader.count(MAX_COLLECTION, 8)?;
    let mut names = reader.vector(count)?;
    for _ in 0..count {
        names.push(reader.string()?);
    }
    reader.source_map.names = names;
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
        let snapshot = reader.source_text()?;
        let text = Rc::clone(snapshot.display_text());
        let physical_len = snapshot.len();
        let span = Span {
            start: reader.usize()?,
            end: reader.usize()?,
        };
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
    let count = reader.count(MAX_FORMAT_TRACE_ENTRIES, 44)?;
    let trace_bytes = ExpansionTraces::decode_budget(count);
    reader.claim(trace_bytes)?;
    let mut expansions = ExpansionTraces::with_capacity(count)?;
    {
        let mut definitions = DefinitionIndex::default();
        for index in 0..count {
            let call = reader.raw_origin()?;
            let definition = reader.raw_origin()?;
            let name = reader.name_id()?;
            if call.expansion.is_some_and(|id| id as usize >= index)
                || definition.expansion.is_some_and(|id| id as usize >= index)
            {
                return reader.fail("non-ancestral expansion provenance edge");
            }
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
    for trace in reader.source_map.expansions.iter() {
        reader.validate_origin(trace.call)?;
        reader.validate_origin(trace.definition)?;
    }
    Ok(())
}

/// An accidental-corruption check, not an authentication or trust signature.
fn checksum(bytes: &[u8]) -> [u8; 16] {
    let mut a = 0xcbf29ce484222325u64;
    let mut b = 0x84222325cbf29ce4u64;
    for &byte in bytes {
        a = (a ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        b = (b ^ u64::from(byte))
            .rotate_left(7)
            .wrapping_mul(0x9e3779b185ebca87);
    }
    let mut output = [0; 16];
    output[..8].copy_from_slice(&a.to_le_bytes());
    output[8..].copy_from_slice(&b.to_le_bytes());
    output
}
