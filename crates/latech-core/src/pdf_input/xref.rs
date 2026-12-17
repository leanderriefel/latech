use super::filters;
use super::syntax::{Dictionary, SourceRef, Syntax, Value, whitespace};
use super::{Budget, PdfResult};
use crate::PdfVersion;
use crate::deflate::InflateScratch;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, btree_map::Entry as OffsetEntry};
use std::ops::Range;
use std::rc::Rc;

const MAX_XREF_ENTRIES: usize = 262_144;
const MAX_XREF_SECTIONS: usize = 1024;
const MAX_STREAM_MEMBERS: usize = 65_536;
const MAX_REFERENCE_DEPTH: usize = 64;

#[derive(Clone, Copy)]
enum Entry {
    Free,
    Plain { offset: usize, generation: u16 },
    Packed { stream: u32, index: usize },
}

/// Xref rows in ascending object order.
#[derive(Clone, Default)]
struct Index(Vec<(u32, Entry)>);

impl Index {
    fn position(&self, number: u32) -> Option<usize> {
        let rows = &self.0;
        // Most files number their objects without gaps.
        let guess = number.checked_sub(rows.first()?.0)? as usize;
        if rows.get(guess).is_some_and(|row| row.0 == number) {
            return Some(guess);
        }
        rows.binary_search_by_key(&number, |row| row.0).ok()
    }

    fn get(&self, number: u32) -> Option<Entry> {
        self.position(number).map(|at| self.0[at].1)
    }
}

/// One section's rows. Files normally list them in order, so stragglers wait
/// in a tree until the section is complete.
#[derive(Default)]
struct Rows {
    ordered: Vec<(u32, Entry)>,
    stragglers: BTreeMap<u32, Entry>,
}

impl Rows {
    fn insert(&mut self, number: u32, entry: Entry) -> PdfResult<()> {
        let fresh = if self.ordered.last().is_none_or(|row| row.0 < number) {
            self.ordered.push((number, entry));
            true
        } else {
            self.ordered
                .binary_search_by_key(&number, |row| row.0)
                .is_err()
                && self.stragglers.insert(number, entry).is_none()
        };
        if fresh {
            Ok(())
        } else {
            Err(format!("duplicate PDF xref entry for object {number}"))
        }
    }

    fn finish(mut self) -> Index {
        if !self.stragglers.is_empty() {
            self.ordered.extend(self.stragglers);
            self.ordered.sort_by_key(|row| row.0);
        }
        Index(self.ordered)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Blob {
    bytes: Rc<[u8]>,
    range: Range<usize>,
}

impl Blob {
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self {
            range: 0..bytes.len(),
            bytes: bytes.into(),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[self.range.clone()]
    }
}

pub(super) struct Object {
    pub value: Value,
    pub stream: Option<Blob>,
}

impl Object {
    pub fn dictionary(&self) -> PdfResult<&Dictionary<SourceRef>> {
        self.value
            .dictionary()
            .ok_or("expected a PDF dictionary".into())
    }
}

#[derive(Default)]
struct InflateScratchCache(Option<Box<InflateScratch>>);

impl Clone for InflateScratchCache {
    fn clone(&self) -> Self {
        Self(None)
    }
}

impl InflateScratchCache {
    fn take(&mut self) -> Box<InflateScratch> {
        self.0
            .take()
            .unwrap_or_else(|| Box::new(InflateScratch::new()))
    }

    fn put(&mut self, scratch: Box<InflateScratch>) {
        self.0 = Some(scratch);
    }
}

#[derive(Clone)]
pub(super) struct Objects {
    bytes: Rc<[u8]>,
    index: Index,
    /// Parsed objects at their index positions.
    objects: Vec<Option<Rc<Object>>>,
    streams: HashMap<SourceRef, Rc<ObjectStream>>,
    /// Decoded page contents, or only their validation when nothing read them.
    content: HashMap<SourceRef, Option<Blob>>,
    loading: Vec<SourceRef>,
    scratch: InflateScratchCache,
}

impl Objects {
    pub fn open(bytes: Rc<[u8]>, budget: &mut Budget) -> PdfResult<(Self, SourceRef, PdfVersion)> {
        let header = bytes.get(..8).ok_or("missing PDF header")?;
        if !matches!(bytes.get(8), Some(b'\r' | b'\n')) || !header.starts_with(b"%PDF-") {
            return Err("invalid PDF header at byte 0".into());
        }
        let version = PdfVersion::parse(&header[5..])?;
        let (index, root, scratch) = read_index(&bytes, budget)?;
        Ok((
            Self {
                bytes,
                objects: vec![None; index.0.len()],
                index,
                streams: HashMap::new(),
                content: HashMap::new(),
                loading: Vec::new(),
                scratch,
            },
            root,
            version,
        ))
    }

    pub fn required(&mut self, reference: SourceRef, budget: &mut Budget) -> PdfResult<Rc<Object>> {
        self.get(reference, budget)?
            .ok_or_else(|| object_error(reference, "missing or free PDF object"))
    }

    pub fn resolve(&mut self, value: &Value, budget: &mut Budget) -> PdfResult<Value> {
        let Value::Ref(reference) = value else {
            return Ok(value.clone());
        };
        let Some((reference, object)) = self.target(*reference, budget)? else {
            return Ok(Value::Null);
        };
        if object.stream.is_some() {
            return Err(object_error(reference, "unexpected stream in a PDF value"));
        }
        Ok(object.value.clone())
    }

    pub fn target(
        &mut self,
        mut reference: SourceRef,
        budget: &mut Budget,
    ) -> PdfResult<Option<(SourceRef, Rc<Object>)>> {
        let mut chain = Vec::new();
        loop {
            if chain.len() == MAX_REFERENCE_DEPTH || chain.contains(&reference) {
                return Err(object_error(
                    reference,
                    "cyclic or over-deep PDF reference chain",
                ));
            }
            let Some(object) = self.get(reference, budget)? else {
                return Ok(None);
            };
            let Value::Ref(next) = object.value else {
                return Ok(Some((reference, object)));
            };
            chain.push(reference);
            reference = next;
        }
    }

    pub fn stream_filters(
        &mut self,
        dictionary: &Dictionary<SourceRef>,
        budget: &mut Budget,
    ) -> PdfResult<Vec<filters::Filter>> {
        filters::filters(dictionary, |value| self.resolve(value, budget))
    }

    pub fn decode_content(
        &mut self,
        reference: SourceRef,
        object: &Object,
        budget: &mut Budget,
    ) -> PdfResult<Blob> {
        let mut charged = Budget::default();
        let budget = match self.content.get(&reference) {
            Some(Some(content)) => return Ok(content.clone()),
            // The validating pass already charged the job for these bytes.
            Some(None) => &mut charged,
            None => budget,
        };
        let content = match self.decode_stream(object, budget)? {
            (stream, Cow::Borrowed(_)) => stream.clone(),
            (_, Cow::Owned(bytes)) => Blob::from_bytes(bytes),
        };
        self.content.insert(reference, Some(content.clone()));
        Ok(content)
    }

    /// Check that a page content stream decodes without keeping its bytes.
    pub fn validate_content(
        &mut self,
        reference: SourceRef,
        object: &Object,
        filters: &[filters::Filter],
        budget: &mut Budget,
    ) -> PdfResult<()> {
        if !self.content.contains_key(&reference) {
            let stream = object
                .stream
                .as_ref()
                .ok_or("expected PDF page content stream")?;
            let mut scratch = self.scratch.take();
            let result = filters::validate(
                stream.bytes(),
                filters,
                budget,
                &mut scratch,
                |value, budget| self.resolve(value, budget),
            );
            self.scratch.put(scratch);
            result?;
            budget.retain(size_of::<SourceRef>() + size_of::<Blob>())?;
            self.content.insert(reference, None);
        }
        Ok(())
    }

    fn decode_stream<'a>(
        &mut self,
        object: &'a Object,
        budget: &mut Budget,
    ) -> PdfResult<(&'a Blob, Cow<'a, [u8]>)> {
        let stream = object
            .stream
            .as_ref()
            .ok_or("expected PDF page content stream")?;
        let decoded = self.decode(stream, object.dictionary()?, budget)?;
        budget.retain(size_of::<SourceRef>() + size_of::<Blob>())?;
        Ok((stream, decoded))
    }

    fn decode<'a>(
        &mut self,
        stream: &'a Blob,
        dictionary: &Dictionary<SourceRef>,
        budget: &mut Budget,
    ) -> PdfResult<Cow<'a, [u8]>> {
        let filters = self.stream_filters(dictionary, budget)?;
        let mut scratch = self.scratch.take();
        let result = filters::decode(
            stream.bytes(),
            &filters,
            None,
            budget,
            &mut scratch,
            |value, budget| self.resolve(value, budget),
        );
        self.scratch.put(scratch);
        result
    }

    fn get(&mut self, reference: SourceRef, budget: &mut Budget) -> PdfResult<Option<Rc<Object>>> {
        let Some(position) = self.index.position(reference.number) else {
            return Ok(None);
        };
        let entry = match self.index.0[position].1 {
            entry @ Entry::Plain { generation, .. } if generation == reference.generation => entry,
            entry @ Entry::Packed { .. } if reference.generation == 0 => entry,
            _ => return Ok(None),
        };
        if let Some(object) = &self.objects[position] {
            return Ok(Some(Rc::clone(object)));
        }
        if self.loading.len() == MAX_REFERENCE_DEPTH || self.loading.contains(&reference) {
            return Err(object_error(
                reference,
                "cyclic or over-deep PDF stream dependency",
            ));
        }
        self.loading.push(reference);
        let object = match entry {
            Entry::Plain { offset, .. } => self.plain_object(reference, offset, budget),
            Entry::Packed { stream, index } => self.packed_object(reference, stream, index, budget),
            Entry::Free => unreachable!("checked PDF xref entry"),
        };
        self.loading.pop();
        let object = Rc::new(object.map_err(|error| object_error(reference, error))?);
        budget.retain(size_of::<Object>() + size_of::<SourceRef>() * 2)?;
        self.objects[position] = Some(Rc::clone(&object));
        Ok(Some(object))
    }

    fn plain_object(
        &mut self,
        reference: SourceRef,
        offset: usize,
        budget: &mut Budget,
    ) -> PdfResult<Object> {
        let bytes = Rc::clone(&self.bytes);
        let mut syntax = Syntax::new(&bytes, offset);
        if object_header(&mut syntax)? != reference {
            return Err(syntax.error("PDF object header does not match its xref entry"));
        }
        let value = syntax.value(budget)?;
        let stream = if syntax.matches_keyword(b"stream") {
            let dictionary = value.dictionary().ok_or("PDF stream needs a dictionary")?;
            filters::check_local(dictionary)?;
            let length = dictionary
                .get(b"Length")
                .ok_or("missing PDF stream /Length")?;
            let length = self
                .resolve(length, budget)?
                .integer()
                .and_then(|length| usize::try_from(length).ok())
                .ok_or("invalid PDF stream /Length")?;
            let range = stream_range(&mut syntax, length)?;
            Some(Blob {
                bytes: Rc::clone(&bytes),
                range,
            })
        } else {
            None
        };
        if !syntax.matches_keyword(b"endobj") {
            return Err(syntax.error("expected PDF endobj"));
        }
        Ok(Object { value, stream })
    }

    fn packed_object(
        &mut self,
        reference: SourceRef,
        number: u32,
        index: usize,
        budget: &mut Budget,
    ) -> PdfResult<Object> {
        let stream_ref = SourceRef {
            number,
            generation: 0,
        };
        let stream = if let Some(stream) = self.streams.get(&stream_ref) {
            Rc::clone(stream)
        } else {
            if !matches!(
                self.index.get(number),
                Some(Entry::Plain { generation: 0, .. })
            ) {
                return Err(format!(
                    "missing or non-standalone PDF object stream {number} 0"
                ));
            }
            let stream = Rc::new(self.object_stream(stream_ref, budget)?);
            self.streams.insert(stream_ref, Rc::clone(&stream));
            stream
        };
        let member = stream
            .members
            .get(index)
            .filter(|member| member.number == reference.number)
            .ok_or_else(|| {
                format!("PDF object stream {number} index {index} does not match xref")
            })?;
        let end = stream
            .members
            .get(index + 1)
            .map_or(stream.data.len(), |next| next.offset);
        let mut syntax = Syntax::new(&stream.data[..end], member.offset);
        let value = syntax.value(budget)?;
        if !syntax.at_end() {
            return Err(syntax.error(format_args!(
                "trailing data in PDF object stream {number} member"
            )));
        }
        Ok(Object {
            value,
            stream: None,
        })
    }

    fn object_stream(
        &mut self,
        reference: SourceRef,
        budget: &mut Budget,
    ) -> PdfResult<ObjectStream> {
        let object = self.required(reference, budget)?;
        let dictionary = object.dictionary()?;
        if !dictionary.is_name(b"Type", b"ObjStm") {
            return Err(object_error(reference, "expected /Type /ObjStm"));
        }
        let stream = object
            .stream
            .as_ref()
            .ok_or("missing PDF object stream payload")?;
        let count = integer(dictionary, b"N")?;
        let first = integer(dictionary, b"First")?;
        if !(1..=MAX_STREAM_MEMBERS).contains(&count) {
            return Err(object_error(
                reference,
                "PDF object stream member count out of range",
            ));
        }
        let data = self.decode(stream, dictionary, budget)?.into_owned();
        let header = data
            .get(..first)
            .ok_or("PDF object stream /First out of range")?;
        budget.retain(count * (size_of::<Member>() + size_of::<u32>()))?;
        let mut syntax = Syntax::new(header, 0);
        let mut members = Vec::with_capacity(count);
        let parsed = parse_members(&mut syntax, first, data.len(), count, &mut members);
        // A repeated number precedes any later malformed entry.
        let mut numbers: Vec<_> = members.iter().map(|member| member.number).collect();
        numbers.sort_unstable();
        let unique = numbers.windows(2).all(|pair| pair[0] != pair[1]);
        if !unique || !parsed? {
            return Err(object_error(
                reference,
                "duplicate PDF object stream number or unordered member offset",
            ));
        }
        if !syntax.at_end() {
            return Err(object_error(
                reference,
                "extra bytes in PDF object stream header",
            ));
        }
        Ok(ObjectStream {
            data,
            members: members.into_boxed_slice(),
        })
    }
}

struct Member {
    number: u32,
    offset: usize,
}

/// Read `count` header entries. False means an unordered offset.
fn parse_members(
    syntax: &mut Syntax<'_>,
    first: usize,
    length: usize,
    count: usize,
    members: &mut Vec<Member>,
) -> PdfResult<bool> {
    for entry in 0..count {
        let number = positive_object_number(syntax.unsigned("PDF object stream object number")?)?;
        let relative = syntax.unsigned("PDF object stream object offset")?;
        let offset = usize::try_from(relative)
            .ok()
            .and_then(|offset| first.checked_add(offset))
            .filter(|&offset| offset < length)
            .ok_or("PDF object stream member offset out of range")?;
        if (entry == 0 && relative != 0) || members.last().is_some_and(|last| last.offset >= offset)
        {
            return Ok(false);
        }
        members.push(Member { number, offset });
    }
    Ok(true)
}

struct ObjectStream {
    data: Vec<u8>,
    members: Box<[Member]>,
}

pub(super) fn object_error(reference: SourceRef, reason: impl std::fmt::Display) -> String {
    format!(
        "PDF object {} {}: {reason}",
        reference.number, reference.generation
    )
}

fn start_xref(bytes: &[u8]) -> PdfResult<usize> {
    let end = bytes
        .iter()
        .rposition(|&byte| !whitespace(byte))
        .map_or(0, |index| index + 1);
    let eof = bytes[..end]
        .strip_suffix(b"%%EOF")
        .ok_or("missing final PDF %%EOF")?;
    let marker = eof
        .windows(b"startxref".len())
        .rposition(|window| window == b"startxref")
        .ok_or("missing PDF startxref")?;
    let mut syntax = Syntax::new(eof, marker);
    if !syntax.exact_keyword(b"startxref") {
        return Err(syntax.error("invalid PDF startxref"));
    }
    let offset = syntax.unsigned("PDF startxref offset")?;
    let offset = usize::try_from(offset)
        .ok()
        .filter(|&offset| offset < marker && offset > 8)
        .ok_or_else(|| syntax.error("PDF startxref offset out of range"))?;
    if !syntax.at_end() {
        return Err(syntax.error("unexpected data after PDF startxref offset"));
    }
    Ok(offset)
}

enum XrefKind {
    Table,
    Stream(SourceRef),
}

struct XrefSection {
    offset: usize,
    size: u64,
    kind: XrefKind,
    trailer: Dictionary<SourceRef>,
    entries: Index,
    /// Rows of an /XRefStm stream, searched after `entries`.
    supplement: Index,
}

struct Companion {
    reference: SourceRef,
    size: u64,
    stream_entry: Option<Entry>,
    table_entry: Option<Entry>,
}

struct XrefReader<'a> {
    bytes: &'a [u8],
    budget: &'a mut Budget,
    offsets: HashSet<usize>,
    rows: usize,
    scratch: InflateScratchCache,
}

fn read_index(
    bytes: &[u8],
    budget: &mut Budget,
) -> PdfResult<(Index, SourceRef, InflateScratchCache)> {
    let mut reader = XrefReader {
        bytes,
        budget,
        offsets: HashSet::new(),
        rows: 0,
        scratch: InflateScratchCache::default(),
    };
    let mut companions = BTreeMap::new();
    let mut current = reader.read_revision(start_xref(bytes)?, &mut companions)?;
    let Some(Value::Ref(root)) = current.trailer.get(b"Root") else {
        return Err(format!(
            "expected a PDF trailer /Root reference at byte {}",
            current.offset
        ));
    };
    let root = *root;
    let mut rows = Vec::new();
    loop {
        let previous = current.pointer(b"Prev", bytes.len())?;
        append_older(&mut rows, current.entries);
        append_older(&mut rows, current.supplement);
        let Some(previous) = previous else {
            break;
        };
        let older = reader.read_revision(previous, &mut companions)?;
        if older.size > current.size {
            return Err(format!(
                "PDF xref /Size decreases after the section at byte {previous}"
            ));
        }
        current = older;
    }
    for (offset, companion) in companions {
        check_stream_entry(
            companion.reference,
            offset,
            companion.table_entry.or(companion.stream_entry),
        )?;
    }
    // The stable sort keeps the newest row of each object first.
    rows.sort_by_key(|row| row.0);
    rows.dedup_by_key(|row| row.0);
    Ok((Index(rows), root, reader.scratch))
}

fn append_older(rows: &mut Vec<(u32, Entry)>, Index(mut older): Index) {
    if rows.is_empty() {
        *rows = older;
    } else {
        rows.append(&mut older);
    }
}

fn check_stream_entry(reference: SourceRef, offset: usize, entry: Option<Entry>) -> PdfResult<()> {
    if matches!(entry, Some(Entry::Plain { offset: at, generation })
        if at == offset && generation == reference.generation)
    {
        Ok(())
    } else {
        Err(object_error(
            reference,
            format_args!("PDF xref stream at byte {offset} does not match its own entry"),
        ))
    }
}

impl XrefSection {
    fn pointer(&self, name: &[u8], file_len: usize) -> PdfResult<Option<usize>> {
        let Some(value) = self.trailer.get(name).and_then(Value::optional) else {
            return Ok(None);
        };
        let offset = value
            .integer()
            .and_then(|value| usize::try_from(value).ok())
            .filter(|&value| (9..file_len).contains(&value))
            .ok_or_else(|| {
                format!(
                    "invalid PDF xref /{} offset in the section at byte {}",
                    String::from_utf8_lossy(name),
                    self.offset
                )
            })?;
        Ok(Some(offset))
    }
}

impl XrefReader<'_> {
    fn read_revision(
        &mut self,
        offset: usize,
        companions: &mut BTreeMap<usize, Companion>,
    ) -> PdfResult<XrefSection> {
        let mut section = self.read_section(offset)?;
        match section.kind {
            XrefKind::Stream(reference) => {
                check_stream_entry(reference, offset, section.entries.get(reference.number))?;
            }
            XrefKind::Table => {
                if let Some(companion) = section.pointer(b"XRefStm", self.bytes.len())? {
                    self.attach_companion(&mut section, companion, companions.entry(companion))?;
                }
            }
        }
        Ok(section)
    }

    fn attach_companion(
        &mut self,
        section: &mut XrefSection,
        offset: usize,
        saved: OffsetEntry<'_, usize, Companion>,
    ) -> PdfResult<()> {
        let (companion, entries) = match saved {
            OffsetEntry::Occupied(saved) => (saved.into_mut(), None),
            OffsetEntry::Vacant(saved) => {
                let stream = self.read_section(offset)?;
                let XrefKind::Stream(reference) = stream.kind else {
                    return Err(format!(
                        "expected a PDF xref stream at byte {offset} from /XRefStm at byte {}",
                        section.offset
                    ));
                };
                self.budget
                    .retain(size_of::<usize>() + size_of::<Companion>())?;
                let companion = saved.insert(Companion {
                    reference,
                    size: stream.size,
                    stream_entry: stream.entries.get(reference.number),
                    table_entry: None,
                });
                (companion, Some(stream.entries))
            }
        };
        if companion.size > section.size {
            return Err(format!(
                "PDF xref stream /Size at byte {offset} exceeds the table /Size at byte {}",
                section.offset
            ));
        }
        // Incremental trailers can copy /XRefStm. The oldest linked table owns its index row.
        companion.table_entry = section.entries.get(companion.reference.number);
        if let Some(entries) = entries {
            section.supplement = entries;
        }
        Ok(())
    }

    fn read_section(&mut self, offset: usize) -> PdfResult<XrefSection> {
        if self.offsets.contains(&offset) {
            return Err(format!("cyclic PDF xref sections at byte {offset}"));
        }
        if self.offsets.len() == MAX_XREF_SECTIONS {
            return Err(format!("PDF xref section limit exceeded at byte {offset}"));
        }
        self.budget.retain(size_of::<usize>())?;
        self.offsets.insert(offset);
        let mut syntax = Syntax::new(self.bytes, offset);
        let mut entries = Rows::default();
        let (kind, trailer) = if syntax.exact_keyword(b"xref") {
            (
                XrefKind::Table,
                classic_index(&mut syntax, &mut entries, self)?,
            )
        } else {
            let (reference, trailer) = stream_index(&mut syntax, &mut entries, self)?;
            if trailer.get(b"XRefStm").and_then(Value::optional).is_some() {
                return Err(format!(
                    "PDF /XRefStm requires a classic xref trailer at byte {offset}"
                ));
            }
            (XrefKind::Stream(reference), trailer)
        };
        if trailer.get(b"Encrypt").and_then(Value::optional).is_some() {
            return Err(format!(
                "encrypted PDF input is unsupported at byte {offset}"
            ));
        }
        let size = xref_size(&trailer, offset)?;
        let entries = entries.finish();
        if entries
            .0
            .last()
            .is_some_and(|&(number, _)| u64::from(number) >= size)
        {
            return Err(format!("invalid PDF xref /Size at byte {offset}"));
        }
        Ok(XrefSection {
            offset,
            size,
            kind,
            trailer,
            entries,
            supplement: Index::default(),
        })
    }

    fn number_range(&mut self, first: u64, count: u64) -> PdfResult<Range<u64>> {
        if count > (MAX_XREF_ENTRIES - self.rows) as u64
            || first > u64::from(u32::MAX)
            || count > u64::from(u32::MAX) + 1 - first
        {
            return Err("PDF xref subsection range or entry limit exceeded".into());
        }
        self.budget
            .retain(count as usize * (size_of::<Entry>() + size_of::<u32>()))?;
        self.rows += count as usize;
        Ok(first..first + count)
    }
}

fn xref_size(trailer: &Dictionary<SourceRef>, offset: usize) -> PdfResult<u64> {
    trailer
        .get(b"Size")
        .and_then(Value::integer)
        .and_then(|value| u64::try_from(value).ok())
        .filter(|&value| (1..=u64::from(u32::MAX) + 1).contains(&value))
        .ok_or_else(|| format!("invalid PDF xref /Size at byte {offset}"))
}

fn classic_index(
    syntax: &mut Syntax<'_>,
    rows: &mut Rows,
    reader: &mut XrefReader<'_>,
) -> PdfResult<Dictionary<SourceRef>> {
    while !syntax.matches_keyword(b"trailer") {
        let first = syntax.unsigned("PDF xref subsection first object number")?;
        let count = syntax.unsigned("PDF xref subsection entry count")?;
        let range = reader.number_range(first, count)?;
        rows.ordered.reserve(count as usize);
        for number in range {
            let offset = syntax.unsigned("PDF xref object offset")?;
            let generation = generation(syntax.unsigned("PDF xref generation")?)?;
            let entry = match syntax.atom() {
                b"n" => plain_entry(number as u32, offset, generation, syntax.bytes)?,
                b"f" => Entry::Free,
                _ => return Err(syntax.error("invalid classic PDF xref entry")),
            };
            rows.insert(number as u32, entry)?;
        }
    }
    match syntax.value(reader.budget)? {
        Value::Dict(dictionary) => Ok(dictionary),
        _ => Err(syntax.error("expected a PDF trailer dictionary")),
    }
}

fn stream_index(
    syntax: &mut Syntax<'_>,
    rows: &mut Rows,
    reader: &mut XrefReader<'_>,
) -> PdfResult<(SourceRef, Dictionary<SourceRef>)> {
    let stream_offset = syntax.offset;
    let reference = object_header(syntax)?;
    let Value::Dict(dictionary) = syntax.value(reader.budget)? else {
        return Err(syntax.error("expected a PDF xref stream dictionary"));
    };
    if !dictionary.is_name(b"Type", b"XRef") || !syntax.matches_keyword(b"stream") {
        return Err(syntax.error("expected a PDF xref stream"));
    }
    let size = xref_size(&dictionary, stream_offset)?;
    let length = integer(&dictionary, b"Length")?;
    let range = stream_range(syntax, length)?;
    if !syntax.matches_keyword(b"endobj") {
        return Err(syntax.error("expected PDF endobj after xref stream"));
    }
    let Some(Value::Array(widths)) = dictionary.get(b"W") else {
        return Err(syntax.error("invalid PDF xref /W"));
    };
    let [a, b, c] = widths.as_ref() else {
        return Err(syntax.error("PDF xref /W needs three column widths"));
    };
    let widths = [a, b, c].map(|value| {
        value
            .integer()
            .filter(|value| (0..=8).contains(value))
            .map(|value| value as usize)
    });
    let [Some(a), Some(b), Some(c)] = widths else {
        return Err(syntax.error("PDF xref field widths must be in 0..=8"));
    };
    let row_len = a + b + c;
    if row_len == 0 {
        return Err(syntax.error("PDF xref row cannot be empty"));
    }

    let default = [Value::Integer(0), Value::Integer(size as i64)];
    let ranges = match dictionary.get(b"Index").and_then(Value::optional) {
        None => &default,
        Some(Value::Array(values)) if !values.is_empty() && values.len() % 2 == 0 => {
            values.as_ref()
        }
        _ => return Err(syntax.error("invalid PDF xref /Index")),
    };
    let mut sections = Vec::new();
    let mut total = 0;
    for pair in ranges.chunks_exact(2) {
        let [first, count] = [nonnegative(&pair[0])?, nonnegative(&pair[1])?];
        let section = reader.number_range(first, count)?;
        if section.end > size {
            return Err(syntax.error("PDF xref /Index exceeds /Size"));
        }
        if sections
            .last()
            .is_some_and(|prior: &Range<u64>| prior.end > section.start)
        {
            return Err(syntax.error("PDF xref /Index ranges overlap or are out of order"));
        }
        total += count as usize;
        reader.budget.retain(size_of::<Range<u64>>())?;
        sections.push(section);
    }
    let filters = filters::filters(&dictionary, direct_xref_value)?;
    let mut scratch = reader.scratch.take();
    let decoded = filters::decode(
        &syntax.bytes[range],
        &filters,
        Some(total * row_len),
        reader.budget,
        &mut scratch,
        |value, _| direct_xref_value(value),
    );
    reader.scratch.put(scratch);
    let decoded = decoded.map_err(|error| object_error(reference, error))?;
    rows.ordered.reserve(total);
    for (number, fields) in sections
        .into_iter()
        .flatten()
        .zip(decoded.chunks_exact(row_len))
    {
        let number = number as u32;
        let field = |from: usize, to: usize| {
            fields[from..to]
                .iter()
                .fold(0_u64, |value, &byte| (value << 8) | u64::from(byte))
        };
        let kind = if a == 0 { 1 } else { field(0, a) };
        let first = field(a, a + b);
        let second = field(a + b, row_len);
        let entry = match kind {
            0 => {
                generation(second)?;
                Entry::Free
            }
            1 => plain_entry(number, first, generation(second)?, syntax.bytes)?,
            2 if number != 0 => Entry::Packed {
                stream: positive_object_number(first)?,
                index: usize::try_from(second)
                    .ok()
                    .filter(|&index| index < MAX_STREAM_MEMBERS)
                    .ok_or("PDF xref object stream index out of range")?,
            },
            _ => return Err(syntax.error(format_args!("unsupported PDF xref entry type {kind}"))),
        };
        rows.insert(number, entry)?;
    }
    Ok((reference, dictionary))
}

fn direct_xref_value(value: &Value) -> PdfResult<Value> {
    if matches!(value, Value::Ref(_)) {
        return Err("PDF xref stream bootstrap fields must be direct".into());
    }
    Ok(value.clone())
}

fn plain_entry(number: u32, offset: u64, generation: u16, bytes: &[u8]) -> PdfResult<Entry> {
    let offset = usize::try_from(offset)
        .ok()
        .filter(|&offset| offset > 8 && bytes.get(offset).is_some_and(u8::is_ascii_digit))
        .ok_or_else(|| format!("PDF xref offset out of range or invalid for object {number}"))?;
    if number == 0 {
        return Err("PDF object 0 must be free".into());
    }
    Ok(Entry::Plain { offset, generation })
}

fn positive_object_number(value: u64) -> PdfResult<u32> {
    u32::try_from(value)
        .ok()
        .filter(|&number| number != 0)
        .ok_or("PDF object number out of range".into())
}

fn generation(value: u64) -> PdfResult<u16> {
    u16::try_from(value).map_err(|_| "PDF generation out of range".into())
}

fn object_header(syntax: &mut Syntax<'_>) -> PdfResult<SourceRef> {
    let number = positive_object_number(syntax.unsigned("PDF object number")?)?;
    let generation = generation(syntax.unsigned("PDF object generation")?)?;
    if !syntax.matches_keyword(b"obj") {
        return Err(syntax.error("expected PDF obj"));
    }
    Ok(SourceRef { number, generation })
}

fn nonnegative(value: &Value) -> PdfResult<u64> {
    value
        .integer()
        .and_then(|value| u64::try_from(value).ok())
        .ok_or("expected a nonnegative direct PDF integer".into())
}

fn integer(dictionary: &Dictionary<SourceRef>, key: &[u8]) -> PdfResult<usize> {
    dictionary
        .get(key)
        .and_then(Value::integer)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| format!("invalid or missing PDF /{}", String::from_utf8_lossy(key)))
}

pub(super) fn stream_range(syntax: &mut Syntax<'_>, length: usize) -> PdfResult<Range<usize>> {
    let remaining = &syntax.bytes[syntax.offset..];
    let newline_len = if remaining.starts_with(b"\r\n") {
        2
    } else if remaining.starts_with(b"\n") {
        1
    } else {
        return Err(syntax.error("expected an end-of-line after PDF stream"));
    };
    let start = syntax.offset + newline_len;
    let end = start
        .checked_add(length)
        .filter(|&end| end <= syntax.bytes.len())
        .ok_or_else(|| syntax.error("PDF stream /Length exceeds source bytes"))?;
    syntax.offset = end;
    let after = &syntax.bytes[end..];
    if after.starts_with(b"\r\n") {
        syntax.offset += 2;
    } else if after.starts_with(b"\n") || after.starts_with(b"\r") {
        syntax.offset += 1;
    }
    if !syntax.exact_keyword(b"endstream") {
        return Err(syntax.error("PDF stream /Length does not reach endstream"));
    }
    Ok(start..end)
}
