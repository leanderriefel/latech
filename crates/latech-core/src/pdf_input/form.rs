use super::page::{PageGeometry, PageRecord, SourceGroup};
use super::syntax::{Dictionary, Entry, SourceRef, Value, separator};
use super::xref::{Blob, Objects, object_error};
use super::{Budget, PageRequest, PdfResult};
use crate::PdfVersion;
use std::collections::HashMap;
use std::rc::Rc;

const MAX_FORM_OBJECTS: usize = 65_536;
const FORM: ImportSlot = ImportSlot(0);
const SLOT_CHARGE: usize = size_of::<SourceRef>() * 2 + size_of::<ImportSlot>();
// Each page pays for its own copy of an object, including bodies it shares.
const OBJECT_CHARGE: usize = size_of::<(Option<SourceRef>, usize, Dictionary<ImportSlot>, Blob)>();

/// A validated, closed PDF page Form and its referenced objects.
#[derive(Debug)]
pub struct PdfPageImage {
    snapshot: Rc<()>,
    version: PdfVersion,
    geometry: PageGeometry,
    source_group: Option<ImportSlot>,
    objects: Box<[ImportObject]>,
    links: Box<[ImportSlot]>,
}

impl PdfPageImage {
    pub fn geometry(&self) -> &PageGeometry {
        &self.geometry
    }

    /// The effective version declared by the PDF containing this page.
    pub fn version(&self) -> PdfVersion {
        self.version
    }

    /// Whether a PDF that embeds this Form must declare PDF 2.0.
    pub fn requires_pdf_2_0(&self) -> bool {
        self.version == PdfVersion::V2_0
    }

    pub fn form_slot(&self) -> ImportSlot {
        FORM
    }

    pub fn source_group_slot(&self) -> Option<ImportSlot> {
        self.source_group
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = ImportObjectView<'_>> {
        let snapshot = Rc::as_ptr(&self.snapshot);
        self.objects
            .iter()
            .enumerate()
            .map(move |(index, object)| ImportObjectView {
                slot: ImportSlot(index),
                object,
                links: &self.links[object.first_link..],
                snapshot,
            })
    }
}

/// A dense object index local to one imported page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImportSlot(usize);

impl ImportSlot {
    pub fn index(self) -> usize {
        self.0
    }
}

/// The identity of a source object within its immutable input snapshot.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct ImportObjectKey {
    snapshot: *const (),
    reference: SourceRef,
}

pub struct ImportObjectView<'a> {
    slot: ImportSlot,
    object: &'a ImportObject,
    links: &'a [ImportSlot],
    snapshot: *const (),
}

pub enum EncodedBody<'a> {
    Plain,
    Stream(&'a [u8]),
}

impl<'a> ImportObjectView<'a> {
    pub fn slot(&self) -> ImportSlot {
        self.slot
    }

    pub fn source_identity(&self) -> Option<ImportObjectKey> {
        self.object.reference.map(|reference| ImportObjectKey {
            snapshot: self.snapshot,
            reference,
        })
    }

    pub fn encode(
        self,
        destinations: &[u32],
        output: &mut Vec<u8>,
    ) -> Result<EncodedBody<'a>, String> {
        let body = &self.object.body;
        output
            .try_reserve(body.encoded_size)
            .map_err(|_| "could not allocate encoded PDF import object")?;
        let resolve = |link: &Link| {
            destinations
                .get(self.links[link.0].index())
                .copied()
                .filter(|&id| id != 0)
                .ok_or_else(|| "missing destination ID for imported PDF object".to_owned())
        };
        match &body.content {
            ImportContent::Plain(value) => {
                encode_value(value, resolve, output)?;
                output.push(b'\n');
                Ok(EncodedBody::Plain)
            }
            ImportContent::Stream { dictionary, bytes } => {
                encode_entries(dictionary, resolve, output)?;
                Ok(EncodedBody::Stream(bytes.bytes()))
            }
        }
    }
}

#[derive(Debug)]
struct ImportObject {
    reference: Option<SourceRef>,
    first_link: usize,
    body: Rc<ImportBody>,
}

/// The position of a reference within its object's run of page links.
#[derive(Debug)]
struct Link(usize);

/// A validated object body, independent of the page that reached it.
#[derive(Debug)]
struct ImportBody {
    encoded_size: usize,
    content: ImportContent,
    /// Indices into [`ImportSources`], one per link.
    sources: Box<[usize]>,
    retained: usize,
}

#[derive(Debug)]
enum ImportContent {
    Plain(Value<Link>),
    Stream {
        dictionary: Dictionary<Link>,
        bytes: Blob,
    },
}

impl ImportContent {
    fn encoded_size(&self) -> usize {
        match self {
            Self::Plain(value) => value_size(value) + 1,
            Self::Stream { dictionary, .. } => entries_size(dictionary),
        }
    }

    fn stream_size(&self) -> usize {
        match self {
            Self::Plain(_) => 0,
            Self::Stream { bytes, .. } => bytes.bytes().len(),
        }
    }
}

/// Source objects reached from any imported page of one input.
#[derive(Clone, Default)]
pub(super) struct ImportSources {
    indices: HashMap<SourceRef, usize>,
    entries: Vec<ImportSource>,
    page: usize,
}

#[derive(Clone)]
struct ImportSource {
    reference: SourceRef,
    body: Option<Rc<ImportBody>>,
    /// The latest page to reach this source, and its slot there.
    page: usize,
    slot: ImportSlot,
}

impl ImportSources {
    fn index(&mut self, reference: SourceRef) -> usize {
        *self.indices.entry(reference).or_insert_with(|| {
            self.entries.push(ImportSource {
                reference,
                body: None,
                page: 0,
                slot: FORM,
            });
            self.entries.len() - 1
        })
    }
}

pub(super) fn freeze(
    snapshot: Rc<()>,
    version: PdfVersion,
    record: &PageRecord,
    request: PageRequest,
    objects: &mut Objects,
    sources: &mut ImportSources,
    budget: &mut Budget,
) -> PdfResult<PdfPageImage> {
    let geometry = record.geometry(request.page_box, objects, budget)?;
    let resources = record.resources(objects, budget)?;
    let group = record.group(&resources, objects, budget)?;
    let content = record.content(objects, budget)?;
    let direct_group = matches!(group, Some(SourceGroup::Direct(_))).then_some(ImportSlot(1));
    sources.page += 1;
    let mut import = Closure {
        objects,
        sources,
        budget,
        first_source: 1 + usize::from(direct_group.is_some()),
        pending: Vec::new(),
        links: Vec::new(),
        first_link: 0,
        referenced: Vec::new(),
        frozen: Vec::new(),
    };
    let source_group = match &group {
        Some(SourceGroup::Reference(reference)) => {
            let source = import.sources.index(*reference);
            Some(import.slot(source)?)
        }
        _ => direct_group,
    };

    let mut entries = vec![
        entry(b"Type", name(b"XObject")),
        entry(b"Subtype", name(b"Form")),
        entry(b"FormType", Value::Integer(1)),
        entry(b"Resources", import.value(&resources)?),
    ];
    for (key, value) in geometry.form_entries() {
        entries.push(entry(key, import.value(&value)?));
    }
    for (key, value) in [
        (b"Filter".as_slice(), content.filter),
        (b"DecodeParms", content.parameters),
    ] {
        if let Some(value) = value {
            entries.push(entry(key, import.value(&value)?));
        }
    }
    if let Some(interpolate) = request.attributes.interpolate {
        entries.push(entry(b"Interpolate", Value::Bool(interpolate)));
    }
    if let Some(slot) = source_group {
        entries.push(entry(b"Group", Value::Ref(import.link(slot))));
    } else if request.attributes.transparency {
        entries.push(entry(
            b"Group",
            Value::Dict(Dictionary::from_ordered(vec![
                entry(b"I", Value::Bool(false)),
                entry(b"K", Value::Bool(false)),
                entry(b"S", name(b"Transparency")),
            ])),
        ));
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    import.push_generated(ImportContent::Stream {
        dictionary: Dictionary::from_ordered(entries),
        bytes: content.bytes,
    })?;
    if let Some(SourceGroup::Direct(dictionary)) = group {
        let dictionary = import.dictionary(&dictionary, false)?;
        import.push_generated(ImportContent::Plain(Value::Dict(dictionary)))?;
    }
    import.finish()?;
    let objects = import.frozen.into();
    let links = import.links.into();
    Ok(PdfPageImage {
        snapshot,
        version,
        geometry,
        source_group,
        objects,
        links,
    })
}

fn entry(key: &[u8], value: Value<Link>) -> Entry<Link> {
    (Rc::from(key), value)
}

fn name(bytes: &[u8]) -> Value<Link> {
    Value::Name(Rc::from(bytes))
}

struct Closure<'a> {
    objects: &'a mut Objects,
    sources: &'a mut ImportSources,
    budget: &'a mut Budget,
    first_source: usize,
    pending: Vec<usize>,
    links: Vec<ImportSlot>,
    first_link: usize,
    referenced: Vec<usize>,
    frozen: Vec<ImportObject>,
}

impl Closure<'_> {
    fn slot(&mut self, source: usize) -> PdfResult<ImportSlot> {
        let page = self.sources.page;
        let entry = &mut self.sources.entries[source];
        if entry.page != page {
            let index = self.first_source + self.pending.len();
            if index == MAX_FORM_OBJECTS {
                return Err("PDF page import object count exceeded".into());
            }
            self.budget.retain(SLOT_CHARGE)?;
            self.pending.push(source);
            entry.page = page;
            entry.slot = ImportSlot(index);
        }
        Ok(entry.slot)
    }

    fn link(&mut self, slot: ImportSlot) -> Link {
        self.links.push(slot);
        Link(self.links.len() - 1 - self.first_link)
    }

    fn finish(&mut self) -> PdfResult<()> {
        let mut cursor = 0;
        while let Some(&source) = self.pending.get(cursor) {
            let reference = self.sources.entries[source].reference;
            let body = self
                .source_body(source, reference)
                .map_err(|error| object_error(reference, error))?;
            self.push(Some(reference), body)?;
            cursor += 1;
        }
        Ok(())
    }

    fn source_body(&mut self, source: usize, reference: SourceRef) -> PdfResult<Rc<ImportBody>> {
        if let Some(body) = self.shared_body(source)? {
            return Ok(body);
        }
        let object = self.objects.required(reference, self.budget)?;
        if object.stream.is_some() {
            self.objects
                .stream_filters(object.dictionary()?, self.budget)?;
        }
        let retained = self.budget.retained;
        let pending = self.pending.len();
        let content = match &object.stream {
            Some(bytes) => ImportContent::Stream {
                dictionary: self.dictionary(object.dictionary()?, true)?,
                bytes: bytes.clone(),
            },
            None => ImportContent::Plain(self.value(&object.value)?),
        };
        let slots = SLOT_CHARGE * (self.pending.len() - pending);
        let body = Rc::new(ImportBody {
            encoded_size: content.encoded_size(),
            content,
            sources: std::mem::take(&mut self.referenced).into(),
            retained: self.budget.retained - retained - slots,
        });
        self.sources.entries[source].body = Some(Rc::clone(&body));
        Ok(body)
    }

    /// Link an already converted body to this page. Near a limit, convert it
    /// again so the failing charge and its diagnostic stay the same.
    fn shared_body(&mut self, source: usize) -> PdfResult<Option<Rc<ImportBody>>> {
        let Some(body) = self.sources.entries[source].body.clone() else {
            return Ok(None);
        };
        let slots = body.sources.len();
        if self.first_source + self.pending.len() + slots > MAX_FORM_OBJECTS
            || !self.budget.can_retain(body.retained + SLOT_CHARGE * slots)
        {
            return Ok(None);
        }
        self.budget.retain(body.retained)?;
        for &target in &body.sources {
            let slot = self.slot(target)?;
            self.links.push(slot);
        }
        Ok(Some(body))
    }

    fn value(&mut self, value: &Value) -> PdfResult<Value<Link>> {
        self.budget.retain(size_of::<Value<ImportSlot>>())?;
        Ok(match value {
            Value::Null => Value::Null,
            Value::Bool(value) => Value::Bool(*value),
            Value::Integer(value) => Value::Integer(*value),
            Value::Real(value) => Value::Real(Rc::clone(value)),
            Value::Name(value) => Value::Name(Rc::clone(value)),
            Value::String(value) => Value::String(Rc::clone(value)),
            Value::Array(values) => {
                let mut items = Vec::with_capacity(values.len());
                for value in values.iter() {
                    items.push(self.value(value)?);
                }
                Value::Array(items.into())
            }
            Value::Dict(dictionary) => Value::Dict(self.dictionary(dictionary, false)?),
            Value::Ref(reference) => {
                let source = self.sources.index(*reference);
                let slot = self.slot(source)?;
                self.referenced.push(source);
                Value::Ref(self.link(slot))
            }
        })
    }

    fn dictionary(
        &mut self,
        dictionary: &Dictionary<SourceRef>,
        stream: bool,
    ) -> PdfResult<Dictionary<Link>> {
        check_paint_dictionary(dictionary, stream)?;
        let mut entries = Vec::with_capacity(dictionary.entries().len());
        for (key, value) in dictionary.entries() {
            if stream && key.as_ref() == b"Length" {
                continue;
            }
            self.budget.retain(size_of::<Rc<[u8]>>())?;
            entries.push((Rc::clone(key), self.value(value)?));
        }
        Ok(Dictionary::from_ordered(entries))
    }

    fn push_generated(&mut self, content: ImportContent) -> PdfResult<()> {
        self.referenced.clear();
        let body = Rc::new(ImportBody {
            encoded_size: content.encoded_size(),
            content,
            sources: Box::default(),
            retained: 0,
        });
        self.push(None, body)
    }

    fn push(&mut self, reference: Option<SourceRef>, body: Rc<ImportBody>) -> PdfResult<()> {
        self.budget.retain(OBJECT_CHARGE)?;
        self.budget
            .expand(body.encoded_size + body.content.stream_size())?;
        self.frozen.push(ImportObject {
            reference,
            first_link: self.first_link,
            body,
        });
        self.first_link = self.links.len();
        Ok(())
    }
}

fn check_paint_dictionary(dictionary: &Dictionary<SourceRef>, stream: bool) -> PdfResult<()> {
    if let Some(Value::Name(name)) = dictionary.get(b"Type")
        && matches!(
            name.as_ref(),
            b"Catalog"
                | b"Pages"
                | b"Page"
                | b"Annot"
                | b"Action"
                | b"Filespec"
                | b"EmbeddedFile"
                | b"ObjStm"
                | b"XRef"
                | b"OCG"
                | b"OCMD"
        )
    {
        return Err(format!(
            "unsupported PDF paint object /Type /{}",
            String::from_utf8_lossy(name)
        ));
    }
    if stream {
        if dictionary.is_name(b"Subtype", b"PS") {
            return Err("PDF PostScript XObjects are unsupported".into());
        }
        for key in [b"Ref".as_slice(), b"OC", b"OPI", b"Alternates"] {
            if dictionary.get(key).and_then(Value::optional).is_some() {
                return Err(format!(
                    "unsupported PDF paint stream feature /{}",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn entries_size<R>(dictionary: &Dictionary<R>) -> usize {
    entry_slice_size(dictionary.entries())
}

pub(super) fn entry_slice_size<R>(entries: &[Entry<R>]) -> usize {
    entries
        .iter()
        .map(|(key, value)| 3 + key.len() * 3 + value_size(value))
        .sum()
}

pub(super) fn value_size<R>(value: &Value<R>) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(_) => 5,
        Value::Integer(_) => 20,
        Value::Real(value) => value.len(),
        Value::Name(value) => 1 + value.len() * 3,
        Value::String(value) => 2 + value.len() * 2,
        Value::Array(values) => {
            2 + values
                .iter()
                .map(|value| 1 + value_size(value))
                .sum::<usize>()
        }
        Value::Dict(dictionary) => 5 + entries_size(dictionary),
        Value::Ref(_) => 14,
    }
}

pub(super) fn encode_entries<R>(
    dictionary: &Dictionary<R>,
    resolve: impl Fn(&R) -> PdfResult<u32> + Copy,
    out: &mut Vec<u8>,
) -> PdfResult<()> {
    encode_entry_slice(dictionary.entries(), resolve, out)
}

pub(super) fn encode_entry_slice<R>(
    entries: &[Entry<R>],
    resolve: impl Fn(&R) -> PdfResult<u32> + Copy,
    out: &mut Vec<u8>,
) -> PdfResult<()> {
    for (key, value) in entries {
        out.push(b' ');
        encode_name(key, out);
        out.push(b' ');
        encode_value(value, resolve, out)?;
    }
    Ok(())
}

pub(super) fn encode_value<R>(
    value: &Value<R>,
    resolve: impl Fn(&R) -> PdfResult<u32> + Copy,
    out: &mut Vec<u8>,
) -> PdfResult<()> {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Integer(value) => {
            if *value < 0 {
                out.push(b'-');
            }
            encode_decimal(value.unsigned_abs(), out);
        }
        Value::Real(value) => out.extend_from_slice(value),
        Value::Name(value) => encode_name(value, out),
        Value::String(value) => {
            out.push(b'<');
            for &byte in value.iter() {
                out.extend_from_slice(&hex_byte(byte));
            }
            out.push(b'>');
        }
        Value::Array(values) => {
            out.push(b'[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    out.push(b' ');
                }
                encode_value(value, resolve, out)?;
            }
            out.push(b']');
        }
        Value::Dict(dictionary) => {
            out.extend_from_slice(b"<<");
            encode_entries(dictionary, resolve, out)?;
            out.extend_from_slice(b" >>");
        }
        Value::Ref(slot) => {
            let id = resolve(slot)?;
            encode_decimal(u64::from(id), out);
            out.extend_from_slice(b" 0 R");
        }
    }
    Ok(())
}

fn encode_decimal(mut value: u64, out: &mut Vec<u8>) {
    let mut digits = [0; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[start..]);
}

fn encode_name(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'/');
    for &byte in bytes {
        if !(33..=126).contains(&byte) || separator(byte) || byte == b'#' {
            out.push(b'#');
            out.extend_from_slice(&hex_byte(byte));
        } else {
            out.push(byte);
        }
    }
}

fn hex_byte(byte: u8) -> [u8; 2] {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]
}
