//! Compact execution messages.
//!
//! Most notes of a job repeat a few places in the format and in packages. The
//! compact form sends each distinct place and text once and refers to it by
//! index. It still charges the size of the full form against output limits.

use std::collections::HashMap;

use latech_core::{CompileError, SourceMap, Span};

use crate::engine::RangeIndexes;
use crate::{
    CompactResponse, JsonResult, SPAN_MEMBERS, Value, decimal_digits, json_string_bytes, record,
    span_bytes, string,
};

pub(super) struct PackedMessages {
    /// For each message the place, the text, the number of notes and, for each
    /// of them, a place and a text.
    pub warnings: Value,
    pub recovered_errors: Value,
    pub log_messages: Value,
    pub tables: Value,
}

/// The size of the full JSON for something.
#[derive(Clone, Copy, Default)]
struct Size {
    bytes: u64,
    nodes: u64,
}

impl Size {
    fn add(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.nodes += other.nodes;
    }
}

/// A flat array of numbers or strings, and its serialized size.
#[derive(Default)]
struct Items {
    values: Vec<Value>,
    bytes: u64,
}

impl Items {
    fn push(&mut self, value: usize) {
        self.values.push(value.into());
        self.bytes += decimal_digits(value) as u64 + 1;
    }

    fn size(&self) -> Size {
        Size {
            // One comma less than the values.
            bytes: 2 + self.bytes.saturating_sub(1),
            nodes: 1 + self.values.len() as u64,
        }
    }
}

/// Whether a place has a UTF-16 range.
const NO_RANGE: usize = 0;
const UNKNOWN_RANGE: usize = 1;
const KNOWN_RANGE: usize = 2;

struct Packer<'a, 'b> {
    map: &'a SourceMap,
    indexes: &'b mut RangeIndexes<'a>,
    /// The size covers the members, each with a comma, without braces.
    places: HashMap<(usize, usize), (usize, Size)>,
    place_items: Items,
    texts: HashMap<&'a str, (usize, Size)>,
    text_items: Items,
    path_bytes: HashMap<usize, usize>,
}

impl<'a> Packer<'a, '_> {
    /// Rows of a span, a source index plus one or zero without a source, a local span, a range state
    /// and the line and UTF-16 character of both ends.
    fn place(&mut self, span: Span) -> JsonResult<(usize, Size)> {
        if let Some(known) = self.places.get(&(span.start, span.end)) {
            return Ok(*known);
        }
        let member = |key: &str, bytes: usize, nodes: usize| Size {
            bytes: (key.len() + r#""":,"#.len() + bytes) as u64,
            nodes: 2 + nodes as u64,
        };
        let span_size = |key, span: Span| member(key, span_bytes(span.start, span.end), 4);
        const { assert!(SPAN_MEMBERS == 4) };
        let mut size = span_size("span", span);
        let mut row = [span.start, span.end, 0, 0, 0, NO_RANGE, 0, 0, 0, 0];
        if let Some((file, local)) = self.map.locate(span) {
            // `locate` found this last source that starts at or before the span.
            let sources = &self.map.sources;
            let index = sources.partition_point(|file| file.span.start <= span.start);
            row[2..5].copy_from_slice(&[index, local.start, local.end]);
            size.add(span_size("localSpan", local));
            let path_bytes = match self.path_bytes.get(&index) {
                Some(bytes) => *bytes,
                None => {
                    let bytes = json_string_bytes(&file.path)?;
                    self.path_bytes.insert(index, bytes);
                    bytes
                }
            };
            size.add(member("path", path_bytes, 0));
        }
        if let Some(range) = self.indexes.range(self.map, span) {
            row[5] = UNKNOWN_RANGE;
            let mut range_size = member("range", "null".len(), 0);
            if let Some(ends) = range {
                row[5] = KNOWN_RANGE;
                let ends = ends.map(|(line, unit)| [line as usize, unit as usize]);
                row[6..].copy_from_slice(ends.as_flattened());
                let digits: usize = row[6..].iter().map(|n| decimal_digits(*n)).sum();
                const POINT: usize = r#"{"character":,"line":}"#.len();
                range_size = member(
                    "range",
                    r#"{"end":,"start":}"#.len() + 2 * POINT + digits,
                    3 * 4,
                );
            }
            size.add(range_size);
        }
        let id = self.places.len();
        row.into_iter()
            .for_each(|value| self.place_items.push(value));
        self.places.insert((span.start, span.end), (id, size));
        Ok((id, size))
    }

    fn text(&mut self, text: &'a str) -> JsonResult<(usize, Size)> {
        if let Some(known) = self.texts.get(text) {
            return Ok(*known);
        }
        let bytes = json_string_bytes(text)? as u64;
        self.text_items.values.push(string(text)?);
        self.text_items.bytes += bytes + 1;
        let size = Size {
            bytes: r#""message":"#.len() as u64 + bytes,
            nodes: 2,
        };
        let known = (self.texts.len(), size);
        self.texts.insert(text, known);
        Ok(known)
    }

    /// Add a place and a text. Return the size of the object with both.
    fn note(&mut self, items: &mut Items, span: Span, text: &'a str) -> JsonResult<Size> {
        let (place, mut size) = self.place(span)?;
        let (text, text_size) = self.text(text)?;
        items.push(place);
        items.push(text);
        size.add(text_size);
        size.add(Size { bytes: 2, nodes: 1 });
        Ok(size)
    }

    fn list(
        &mut self,
        messages: impl Iterator<Item = &'a CompileError>,
    ) -> JsonResult<(Items, Size)> {
        let mut items = Items::default();
        let mut full = Size { bytes: 2, nodes: 1 };
        for (index, message) in messages.enumerate() {
            full.add(self.note(&mut items, message.span, &message.message)?);
            full.add(Size {
                bytes: r#","notes":[]"#.len() as u64 + u64::from(index != 0),
                nodes: 2,
            });
            items.push(message.notes.len());
            for (index, note) in message.notes.iter().enumerate() {
                full.add(self.note(&mut items, note.span, &note.message)?);
                full.bytes += u64::from(index != 0);
            }
        }
        Ok((items, full))
    }
}

/// Returns nothing if the full form is not larger.
pub(super) fn pack<'a>(
    map: &'a SourceMap,
    indexes: &mut RangeIndexes<'a>,
    response: &mut CompactResponse,
) -> JsonResult<Option<PackedMessages>> {
    let mut packer = Packer {
        map,
        indexes,
        places: HashMap::new(),
        place_items: Items::default(),
        texts: HashMap::new(),
        text_items: Items::default(),
        path_bytes: HashMap::new(),
    };
    let lists = [
        packer.list(map.warnings.iter())?,
        packer.list(map.recovered_errors.iter().map(|error| &error.diagnostic))?,
        packer.list(map.log_messages.iter().map(|log| &log.diagnostic))?,
    ];
    let mut full = Size::default();
    let mut packed = Size {
        bytes: r#","messageTables":{"places":,"texts":}"#.len() as u64,
        nodes: 4,
    };
    packed.add(packer.place_items.size());
    packed.add(packer.text_items.size());
    for (items, size) in &lists {
        packed.add(items.size());
        full.add(*size);
    }
    if packed.bytes >= full.bytes || packed.nodes >= full.nodes {
        return Ok(None);
    }
    let count = |full: u64, packed: u64| usize::try_from(full - packed).unwrap_or(usize::MAX);
    response.omitted_bytes = response
        .omitted_bytes
        .saturating_add(count(full.bytes, packed.bytes));
    response.omitted_nodes = response
        .omitted_nodes
        .saturating_add(count(full.nodes, packed.nodes));
    let [warnings, recovered_errors, log_messages] =
        lists.map(|(items, _)| Value::Array(items.values));
    Ok(Some(PackedMessages {
        warnings,
        recovered_errors,
        log_messages,
        tables: record([
            ("places", Value::Array(packer.place_items.values)),
            ("texts", Value::Array(packer.text_items.values)),
        ])?,
    }))
}
