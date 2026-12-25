use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

use latech_core::{Token, TokenKind};
use latech_json::View;

use crate::{Revision, common_prefix_checked, common_suffix_checked};

pub(super) const DELTA_METHOD: &str = "textDocument/semanticTokens/full/delta";

const CANCELLED: &str = "Document request cancelled";

const MAX_CACHED_RESULTS: usize = 64;
const MAX_CACHED_VALUES: usize = 8 * 1024 * 1024 / size_of::<u32>();
// A one-edit delta needs up to 18 nodes beyond its integer values, including
// the JSON-RPC envelope, object keys, result ID, and edit metadata.
const DELTA_METADATA_NODES: usize = 18;

pub(super) struct Cache {
    snapshots: VecDeque<Snapshot>,
    layout: Option<Layout>,
    value_count: usize,
    max_result_values: usize,
    max_output_nodes: usize,
    next_result_id: u64,
}

struct Snapshot {
    document: Weak<()>,
    version: i32,
    result_id: String,
    data: Data,
}

enum Data {
    Full(Box<[u32]>),
    Undo {
        len: usize,
        start: usize,
        words: Box<[u32]>,
    },
}

impl Data {
    fn full(&self) -> &[u32] {
        let Self::Full(words) = self else {
            unreachable!("historical token data must be restored before comparison")
        };
        words
    }

    fn len(&self) -> usize {
        match self {
            Self::Full(words) => words.len(),
            Self::Undo { len, .. } => *len,
        }
    }
}

impl Cache {
    pub(super) fn new(max_output_nodes: usize) -> Self {
        Self {
            snapshots: VecDeque::new(),
            layout: None,
            value_count: 0,
            max_output_nodes,
            max_result_values: max_output_nodes
                .saturating_sub(DELTA_METADATA_NODES)
                .min(MAX_CACHED_VALUES),
            next_result_id: 0,
        }
    }

    pub(super) fn result<T>(
        &mut self,
        document: &Revision,
        previous_result_id: Option<&str>,
        cancelled: &impl Fn() -> bool,
        prepare: impl FnOnce(View<'_>) -> T,
    ) -> Result<T, &'static str> {
        if cancelled() {
            return Err(CANCELLED);
        }
        // The instance changes on reopen or disk reload even when the version matches.
        let identity = Arc::downgrade(&document.semantic_token_identity);
        let previous = previous_result_id.and_then(|id| {
            self.snapshots.iter().position(|snapshot| {
                snapshot.document.ptr_eq(&identity) && snapshot.result_id == id
            })
        });
        let current = self.snapshots.iter().rposition(|snapshot| {
            snapshot.document.ptr_eq(&identity) && snapshot.version == document.version
        });
        if let (Some(from), Some(to)) = (previous, current)
            && from + 1 < to
            && let Data::Full(data) = &self.snapshots[to].data
            && let Some(range) = self.undo_window(from, to, data.len())
        {
            // Equal-length edits leave both sides of their union untouched.
            let mut original = data[range.clone()].to_vec();
            for snapshot in self.snapshots.range(from..to).rev() {
                if let Data::Undo { start, words, .. } = &snapshot.data {
                    let offset = start - range.start;
                    original[offset..offset + words.len()].copy_from_slice(words);
                }
            }
            if cancelled() {
                return Err(CANCELLED);
            }
            let mut edit = Edit::between(&original, &data[range.clone()], cancelled)?;
            if let Some(edit) = &mut edit {
                edit.start += range.start;
            }
            return Self::delta(&self.snapshots[to].result_id, edit, cancelled, prepare);
        }
        if let Some(index) = previous
            && index + 1 != current.unwrap_or(self.snapshots.len())
        {
            self.restore(index);
        }
        if let Some(index) = current {
            self.restore(index);
            if cancelled() {
                return Err(CANCELLED);
            }
            let current = &self.snapshots[index];
            return self.reply(
                index,
                &current.result_id,
                current.data.full(),
                previous,
                cancelled,
                prepare,
            );
        }

        let prior = self
            .snapshots
            .back()
            .filter(|s| s.document.ptr_eq(&identity))
            .and_then(|_| self.layout.take());
        let (change, layout) = encode(document, cancelled, self.max_output_nodes, prior)?;
        if cancelled() {
            return Err(CANCELLED);
        }
        let adjacent = previous.is_some_and(|index| index + 1 == self.snapshots.len())
            && change.start + change.words.len() + change.suffix <= self.max_result_values;
        let data = change.apply(self.snapshots.back_mut(), adjacent, cancelled)?;
        if data.len() > self.max_result_values {
            if cancelled() {
                return Err(CANCELLED);
            }
            return Ok(prepare(View::Object(&[("data", View::U32Array(&data))])));
        }
        let result_id = self.next_result_id.to_string();
        let reply = self.reply(
            self.snapshots.len(),
            &result_id,
            &data,
            previous,
            cancelled,
            prepare,
        )?;
        self.layout = layout;
        let current = Snapshot {
            document: identity,
            version: document.version,
            result_id,
            data: Data::Full(data),
        };
        self.next_result_id += 1;
        self.insert(current);
        Ok(reply)
    }

    fn insert(&mut self, snapshot: Snapshot) {
        self.snapshots.retain(|candidate| {
            let live = candidate.document.strong_count() != 0;
            if !live {
                self.value_count -= candidate.data.len();
            }
            live
        });
        let value_count = snapshot.data.len();
        while self.snapshots.len() == MAX_CACHED_RESULTS
            || self.value_count + value_count > MAX_CACHED_VALUES
        {
            let evicted = self.snapshots.pop_front().expect("nonempty token cache");
            self.value_count -= evicted.data.len();
        }
        self.value_count += value_count;
        self.snapshots.push_back(snapshot);
    }

    fn undo_window(&self, from: usize, to: usize, len: usize) -> Option<std::ops::Range<usize>> {
        let mut start = len;
        let mut end = 0;
        for snapshot in self.snapshots.range(from..to) {
            let Data::Undo {
                len: old_len,
                start: at,
                words,
            } = &snapshot.data
            else {
                return None;
            };
            if *old_len != len {
                return None;
            }
            start = start.min(*at);
            end = end.max(at + words.len());
        }
        Some(start..end)
    }

    // An undo record depends only on the next snapshot of the same document.
    // Eviction drops a prefix or an entire closed document. Charge each record
    // its original length so compression never changes which IDs are available.
    fn restore(&mut self, index: usize) {
        if matches!(self.snapshots[index].data, Data::Full(_)) {
            return;
        }
        let (end, words) = self
            .snapshots
            .iter()
            .enumerate()
            .skip(index)
            .find_map(|(i, s)| match &s.data {
                Data::Full(words) => Some((i, words)),
                Data::Undo { .. } => None,
            })
            .expect("latest token result is complete");
        let mut data = words.to_vec();
        for snapshot in self.snapshots.range(index..end).rev() {
            if let Data::Undo { len, start, words } = &snapshot.data {
                let replaced = data.len() + words.len() - len;
                replace(&mut data, *start, replaced, words);
            }
        }
        self.snapshots[index].data = Data::Full(data.into_boxed_slice());
    }

    fn reply<T>(
        &self,
        current: usize,
        id: &str,
        data: &[u32],
        previous: Option<usize>,
        cancelled: &impl Fn() -> bool,
        prepare: impl FnOnce(View<'_>) -> T,
    ) -> Result<T, &'static str> {
        if cancelled() {
            return Err(CANCELLED);
        }
        let Some(index) = previous else {
            return Ok(prepare(View::Object(&[
                ("data", View::U32Array(data)),
                ("resultId", View::String(id)),
            ])));
        };
        let edit = if index == current {
            None
        } else if index + 1 == current
            && let Data::Undo { len, start, words } = &self.snapshots[index].data
        {
            let inserted = data.len() + words.len() - len;
            (inserted != 0 || !words.is_empty()).then(|| Edit {
                start: *start,
                delete_count: words.len(),
                data: &data[*start..*start + inserted],
            })
        } else {
            Edit::between(self.snapshots[index].data.full(), data, cancelled)?
        };
        Self::delta(id, edit, cancelled, prepare)
    }

    fn delta<T>(
        id: &str,
        edit: Option<Edit<'_>>,
        cancelled: &impl Fn() -> bool,
        prepare: impl FnOnce(View<'_>) -> T,
    ) -> Result<T, &'static str> {
        if cancelled() {
            return Err(CANCELLED);
        }
        let id = ("resultId", View::String(id));
        let delta = |edits: &[View<'_>]| {
            if cancelled() {
                return Err(CANCELLED);
            }
            Ok(prepare(View::Object(&[("edits", View::Array(edits)), id])))
        };
        let Some(edit) = edit else {
            return delta(&[]);
        };
        let fields = [
            ("data", View::U32Array(edit.data)),
            ("deleteCount", View::U32(edit.delete_count as u32)),
            ("start", View::U32(edit.start as u32)),
        ];
        delta(&[View::Object(&fields[usize::from(edit.data.is_empty())..])])
    }
}

struct Edit<'a> {
    start: usize,
    delete_count: usize,
    data: &'a [u32],
}

impl<'a> Edit<'a> {
    fn between(
        previous: &[u32],
        current: &'a [u32],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>, &'static str> {
        let start = common_prefix_checked(previous, current, cancelled).ok_or(CANCELLED)?;
        let (previous, current) = (&previous[start..], &current[start..]);
        if previous.is_empty() && current.is_empty() {
            return Ok(None);
        }
        let suffix = common_suffix_checked(previous, current, cancelled).ok_or(CANCELLED)?;
        Ok(Some(Self {
            start,
            delete_count: previous.len() - suffix,
            data: &current[..current.len() - suffix],
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceToken {
    start: u32,
    end: u32,
    kind: u32,
}

struct Layout {
    id: u64,
    independent: bool,
    text: Arc<str>,
    tokens: Vec<SourceToken>,
}

impl Layout {
    // Match source bytes and parser output. Verbatim changes can affect tokens
    // far beyond the edited text. Keep the matched prefix in its original buffer.
    fn refresh(
        &mut self,
        document: &Revision,
        cancelled: &impl Fn() -> bool,
    ) -> Option<(usize, usize)> {
        let text = &document.text;
        let (prefix, suffix) = document.unchanged_edges(self.id, &self.text, cancelled)?;
        self.id = document.id;
        let new_base = (text.len() - suffix) as u32;
        let old_base = (self.text.len() - suffix) as u32;
        let independent = document.syntax.has_independent_tokens();
        let was_independent = std::mem::replace(&mut self.independent, independent);
        if was_independent && independent {
            let (start, matched) = self.splice(
                &document.syntax.tokens,
                prefix as u32,
                old_base,
                new_base,
                cancelled,
            )?;
            self.text = Arc::clone(text);
            return Some((start, matched.saturating_sub(1)));
        }
        let raw = document.syntax.tokens.iter();
        let mut spans = raw
            .clone()
            .take_while(|_| !cancelled())
            .filter_map(semantic_token)
            .peekable();
        let mut start = 0;
        for old in &self.tokens {
            if old.end as usize >= prefix || spans.next_if_eq(old).is_none() {
                break;
            }
            start += 1;
        }
        let matched = raw
            .rev()
            .take_while(|_| !cancelled())
            .filter_map(semantic_token)
            .zip(self.tokens.iter().rev())
            .take_while(|(a, b)| {
                a.start > new_base
                    && b.start > old_base
                    && a.kind == b.kind
                    && a.start - new_base == b.start - old_base
                    && a.end - new_base == b.end - old_base
            })
            .count();
        if cancelled() {
            return None;
        }
        self.tokens.truncate(start);
        // The layout omits plain text. An extra raw token need not grow it.
        for span in spans {
            if self.tokens.len() == self.tokens.capacity() {
                self.tokens
                    .reserve_exact(document.syntax.tokens.len() - self.tokens.len());
            }
            self.tokens.push(span);
        }
        self.text = Arc::clone(text);
        // The first shared token is relative to a possibly different predecessor.
        Some((start, matched.saturating_sub(1)))
    }

    /// The first shared token boundary in the equal suffix synchronizes
    /// both lexers. A new comment or escape can swallow earlier boundaries.
    fn splice(
        &mut self,
        raw: &[Token],
        prefix: u32,
        old_base: u32,
        new_base: u32,
        cancelled: &impl Fn() -> bool,
    ) -> Option<(usize, usize)> {
        let start = self.tokens.partition_point(|token| token.end < prefix);
        let previous = self.tokens[..start].last().map_or(0, |token| token.end);
        let first = raw.partition_point(|token| token.span.start < previous as usize);
        let mut last = raw.partition_point(|token| token.span.start <= new_base as usize);
        let mut kept = self.tokens.partition_point(|token| token.start <= old_base);
        let shift = new_base.wrapping_sub(old_base);
        while let (Some(old), Some(new)) = (self.tokens.get(kept), raw.get(last)) {
            if cancelled() {
                return None;
            }
            match old.start.wrapping_add(shift).cmp(&(new.span.start as u32)) {
                std::cmp::Ordering::Equal => break,
                std::cmp::Ordering::Less => kept += 1,
                std::cmp::Ordering::Greater => last += 1,
            }
        }
        if kept == self.tokens.len() || last == raw.len() {
            kept = self.tokens.len();
            last = raw.len();
        }
        if shift != 0 {
            for block in self.tokens[kept..].chunks_mut(1024) {
                if cancelled() {
                    return None;
                }
                for token in block {
                    token.start = token.start.wrapping_add(shift);
                    token.end = token.end.wrapping_add(shift);
                }
            }
        }
        let matched = self.tokens.len() - kept;
        let middle = raw[first..last]
            .iter()
            .take_while(|_| !cancelled())
            .filter_map(semantic_token);
        self.tokens.splice(start..kept, middle);
        (!cancelled()).then_some((start, matched))
    }
}

fn semantic_token(token: &Token) -> Option<SourceToken> {
    let kind = match token.kind {
        TokenKind::Command => 0,
        TokenKind::Comment => 1,
        TokenKind::OpenBrace
        | TokenKind::CloseBrace
        | TokenKind::MathShift
        | TokenKind::Alignment
        | TokenKind::Superscript
        | TokenKind::Subscript
        | TokenKind::Active => 2,
        TokenKind::Parameter => 3,
        TokenKind::Text | TokenKind::Whitespace => return None,
    };
    Some(SourceToken {
        start: token.span.start as u32,
        end: token.span.end as u32,
        kind,
    })
}

fn replace(data: &mut Vec<u32>, start: usize, remove: usize, insert: &[u32]) {
    if remove == insert.len() {
        data[start..start + remove].copy_from_slice(insert);
    } else {
        data.reserve_exact(insert.len().saturating_sub(remove));
        data.splice(start..start + remove, insert.iter().copied());
    }
}

struct Change {
    start: usize,
    suffix: usize,
    words: Vec<u32>,
}

impl Change {
    fn apply(
        self,
        previous: Option<&mut Snapshot>,
        adjacent: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Box<[u32]>, &'static str> {
        if cancelled() {
            return Err(CANCELLED);
        }
        if self.start + self.suffix == 0 {
            return Ok(self.words.into_boxed_slice());
        }
        let previous = previous.expect("reused token layout");
        let Data::Full(old) = &mut previous.data else {
            unreachable!("the newest token snapshot is complete")
        };
        let end = old.len() - self.suffix;
        if adjacent {
            let window = &old[self.start..end];
            let edit = Edit::between(window, &self.words, cancelled)?;
            // When one window is a prefix of the other, repeated words in the
            // suffix can extend the common prefix. Compare full arrays below.
            if window.len() == self.words.len()
                || edit
                    .as_ref()
                    .is_some_and(|e| e.start < window.len().min(self.words.len()))
            {
                let mut data = std::mem::take(old).into_vec();
                let len = data.len();
                let mut start = self.start;
                let mut words = Box::<[u32]>::default();
                if let Some(edit) = edit {
                    start += edit.start;
                    words = Box::from(&data[start..start + edit.delete_count]);
                    replace(&mut data, start, edit.delete_count, edit.data);
                }
                previous.data = Data::Undo { len, start, words };
                return Ok(data.into_boxed_slice());
            }
        }
        let mut data = Vec::with_capacity(self.start + self.words.len() + self.suffix);
        data.extend_from_slice(&old[..self.start]);
        data.extend_from_slice(&self.words);
        data.extend_from_slice(&old[end..]);
        Ok(data.into_boxed_slice())
    }
}

fn encode(
    document: &Revision,
    cancelled: &impl Fn() -> bool,
    max_nodes: usize,
    prior: Option<Layout>,
) -> Result<(Change, Option<Layout>), &'static str> {
    const MAX_LAYOUT_BYTES: usize = 2 * 1024 * 1024;
    let tokens = &document.syntax.tokens;
    let raw = tokens
        .iter()
        .take_while(|_| !cancelled())
        .filter_map(semantic_token);
    let mut words = Vec::new();
    if document.text.len() + tokens.len() * size_of::<SourceToken>() > MAX_LAYOUT_BYTES {
        encode_spans(document, cancelled, max_nodes, &mut words, 0, raw)?;
        return Ok((
            Change {
                words,
                start: 0,
                suffix: 0,
            },
            None,
        ));
    }
    let (layout, start, suffix) = if let Some(mut old) = prior.filter(|old| {
        document.text.len() + old.tokens.capacity() * size_of::<SourceToken>() <= MAX_LAYOUT_BYTES
    }) {
        let (start, suffix) = old.refresh(document, cancelled).ok_or(CANCELLED)?;
        (old, start, suffix)
    } else {
        let mut spans = Vec::with_capacity(tokens.len());
        spans.extend(raw);
        (
            Layout {
                id: document.id,
                independent: document.syntax.has_independent_tokens(),
                text: Arc::clone(&document.text),
                tokens: spans,
            },
            0,
            0,
        )
    };
    if cancelled() {
        return Err(CANCELLED);
    }
    let count = layout.tokens.len();
    let prior_start = start.checked_sub(1).map_or(0, |i| layout.tokens[i].start);
    let middle = &layout.tokens[start..count - suffix];
    words.reserve((5 * middle.len()).min(max_nodes));
    encode_spans(
        document,
        cancelled,
        max_nodes - 5 * (start + suffix),
        &mut words,
        prior_start,
        middle.iter().take_while(|_| !cancelled()).copied(),
    )?;
    // Multiline commands are skipped, so their indices cannot address five-word records.
    let layout = (words.len() == 5 * middle.len()
        && document.text.len() + layout.tokens.capacity() * size_of::<SourceToken>()
            <= MAX_LAYOUT_BYTES)
        .then_some(layout);
    Ok((
        Change {
            start: 5 * start,
            suffix: 5 * suffix,
            words,
        },
        layout,
    ))
}

fn encode_spans(
    document: &Revision,
    cancelled: &impl Fn() -> bool,
    max_nodes: usize,
    data: &mut Vec<u32>,
    previous_start: u32,
    tokens: impl Iterator<Item = SourceToken>,
) -> Result<(), &'static str> {
    let mut cursor = previous_start as usize;
    let mut line = document
        .line_starts
        .partition_point(|&start| start <= cursor)
        - 1;
    let mut prior_line = line as u32;
    let next_line = |line: usize| {
        document
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(usize::MAX)
    };
    let mut boundary = next_line(line);
    let mut previous_length = 0;
    for token in tokens {
        let start = token.start as usize;
        let end = token.end as usize;
        // Both iterators check cancellation before yielding. Raw spans are
        // ordered, so keep the next line boundary until we reach it.
        let mut jumped = 0;
        while start >= boundary {
            if jumped % 256 == 0 && cancelled() {
                return Err(CANCELLED);
            }
            jumped += 1;
            line += 1;
            cursor = boundary;
            boundary = next_line(line);
            previous_length = 0;
        }
        if end >= boundary {
            continue;
        }
        let length = document.line_utf16_len(line, start, end) as u32;
        if length == 0 {
            continue;
        }
        if data.len() + 5 > max_nodes {
            return Err("Semantic tokens exceed the LSP output limit");
        }
        let line_delta = line as u32 - prior_line;
        let start_delta = previous_length + document.line_utf16_len(line, cursor, start) as u32;
        data.extend([line_delta, start_delta, length, token.kind, 0]);
        cursor = end;
        previous_length = length;
        prior_line = line as u32;
    }
    if cancelled() {
        return Err("Document request cancelled");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use latech_json::Value;

    fn decode(view: View<'_>) -> Value {
        let body = view.serialize(Default::default()).unwrap();
        latech_json::parse(&body, Default::default()).unwrap()
    }

    #[test]
    fn dense_full_and_delta_bodies_match_owned_json() {
        let n = 4_000;
        let mut doc = Document::new("😀\\a\r\n".repeat(n), 1);
        let mut cache = Cache::new(latech_json::OutputLimit::default().max_nodes);
        let bytes = |view: View<'_>| view.serialize(Default::default()).unwrap();
        let mut data = [1u32, 2, 2, 0, 0].repeat(n);
        data[0] = 0;
        let expected = json!({"data": data, "resultId": "0"});
        for previous in [None, Some("unknown")] {
            assert_eq!(
                cache.result(&doc, previous, &|| false, bytes).unwrap(),
                latech_json::serialize(&expected, Default::default()).unwrap()
            );
        }
        let mut replace = |text, version, previous| {
            let change = crate::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text,
            };
            assert!(crate::apply_changes(
                &mut doc,
                version,
                &[change],
                crate::MAX_DOCUMENT_BYTES
            ));
            cache
                .result(&doc, Some(previous), &|| false, bytes)
                .unwrap()
        };
        let mut updated = [1u32, 1, 4, 0, 0].repeat(n);
        updated[0] = 0;
        let expected = json!({"resultId":"1", "edits":[{"start":1,"deleteCount":data.len()-3,"data": &updated[1..updated.len()-2]}]});
        assert_eq!(
            replace("β\\xyz\r\n".repeat(n), 2, "0"),
            latech_json::serialize(&expected, Default::default()).unwrap()
        );
        assert_eq!(
            replace(String::new(), 3, "1"),
            br#"{"edits":[{"deleteCount":20000,"start":0}],"resultId":"2"}"#
        );
    }

    #[test]
    fn inserted_and_removed_tokens_keep_the_longest_matching_prefix() {
        let mut cache = Cache::new(1024);
        let source = "\\a\n\\b\n\\c\n\\d\n";
        let mut doc = Document::new(source.into(), 1);
        cache.result(&doc, None, &|| false, decode).unwrap();
        let mut edit = |version, text: &str, previous| {
            let change = crate::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: text.into(),
            };
            assert!(crate::apply_changes(
                &mut doc,
                version,
                &[change],
                crate::MAX_DOCUMENT_BYTES
            ));
            cache
                .result(&doc, Some(previous), &|| false, decode)
                .unwrap()
        };
        assert_eq!(
            edit(2, "\\a\n\\xyz\n\\b\n\\c\n\\d\n", "0"),
            json!({"resultId":"1","edits":[{"start":7,"deleteCount":0,"data":[4,0,0,1,0]}]})
        );
        assert_eq!(
            edit(3, source, "1"),
            json!({"resultId":"2","edits":[{"start":7,"deleteCount":5}]})
        );
        assert_eq!(
            edit(4, "\\a\n\\x\n\\b\n\\c\n\\d\n", "2"),
            json!({"resultId":"3","edits":[{"start":20,"deleteCount":0,"data":[1,0,2,0,0]}]})
        );
        assert_eq!(
            cache.result(&doc, Some("0"), &|| false, decode).unwrap(),
            json!({"resultId":"3","edits":[{"start":20,"deleteCount":0,"data":[1,0,2,0,0]}]})
        );
    }

    #[test]
    fn old_ids_survive_overlapping_changes_and_expire_in_order() {
        let mut cache = Cache::new(1024);
        let mut doc = Document::new("😀\\a\r\nβ\\b\r\n😀\\c\r\n".into(), 1);
        let initial = cache.result(&doc, None, &|| false, decode).unwrap();
        let data = [0u32, 2, 2, 0, 0, 1, 1, 2, 0, 0, 1, 2, 2, 0, 0];
        assert_eq!(initial, json!({"data":data,"resultId":"0"}));
        for n in 1usize..=64 {
            let change = crate::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: format!(
                    "{}😀\\a\r\n{}β\\b\r\n😀\\c\r\n",
                    " ".repeat(n.div_ceil(2)),
                    " ".repeat(n / 2)
                ),
            };
            assert!(crate::apply_changes(
                &mut doc,
                n as i32 + 1,
                &[change],
                crate::MAX_DOCUMENT_BYTES
            ));
            let previous = (n - 1).to_string();
            let id = n.to_string();
            let (start, pos) = if n % 2 == 1 {
                (1, 2 + n.div_ceil(2))
            } else {
                (6, 1 + n / 2)
            };
            let expected =
                json!({"resultId":id, "edits":[{"start": start, "deleteCount":1, "data":[pos]}]});
            for _ in 0..2 {
                assert_eq!(
                    cache
                        .result(&doc, Some(&previous), &|| false, decode)
                        .unwrap(),
                    expected
                );
            }
        }
        let mut updated = data;
        updated[1] += 32;
        updated[6] += 32;
        assert_eq!(
            cache.result(&doc, Some("0"), &|| false, decode).unwrap(),
            json!({"resultId":"64","data":updated})
        );
        assert_eq!(
            cache.result(&doc, Some("1"), &|| false, decode).unwrap(),
            json!({"resultId":"64","edits":[{"start":1,"deleteCount":6,"data": &updated[1..7]}]})
        );
    }

    #[test]
    fn cancelled_and_oversized_requests_leave_the_previous_result_valid() {
        let doc = Document::new("😀\\a\r\n\\b".into(), 1);
        let mut cache = Cache::new(28);
        let first = cache.result(&doc, None, &|| false, decode).unwrap();
        assert_eq!(first, json!({"resultId":"0","data":[0,2,2,0,0,1,0,2,0,0]}));
        let other = Document::new("\\a\\b\\c\\d\\e\\f".into(), 1);
        assert_eq!(
            cache.result(&other, None, &|| true, decode),
            Err("Document request cancelled")
        );
        assert_eq!(
            cache.result(&other, None, &|| false, decode),
            Err("Semantic tokens exceed the LSP output limit")
        );
        assert_eq!(
            cache.result(&doc, Some("0"), &|| false, decode),
            Ok(json!({"resultId":"0","edits":[]}))
        );
        let reopened = Document::new("\\a".into(), 1);
        assert_eq!(
            cache.result(&reopened, Some("0"), &|| false, decode),
            Ok(json!({"resultId":"1","data":[0,0,2,0,0]}))
        );
    }

    #[test]
    fn cancellation_during_layout_refresh_and_delta_build_preserves_cache() {
        let source = "😀\\a\r\n".repeat(200);
        let mut doc = Document::new(source.clone(), 1);
        let mut cache = Cache::new(latech_json::OutputLimit::default().max_nodes);
        let full = cache.result(&doc, None, &|| false, decode).unwrap();
        let edit = |doc: &mut Document, version, text: &str| {
            let change = crate::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: text.into(),
            };
            assert!(crate::apply_changes(
                doc,
                version,
                &[change],
                crate::MAX_DOCUMENT_BYTES
            ));
        };
        edit(&mut doc, 2, &format!("{}extra\r\n", source));
        let calls = std::cell::Cell::new(0usize);
        let cancelled = || {
            let next = calls.get() + 1;
            calls.set(next);
            next > 5
        };
        assert_eq!(
            cache.result(&doc, Some("0"), &cancelled, decode),
            Err("Document request cancelled")
        );
        let delta = cache.result(&doc, Some("0"), &|| false, decode).unwrap();
        assert!(delta.get("edits").is_some());

        let mut baseline = Document::new(source, 1);
        let mut reference = Cache::new(latech_json::OutputLimit::default().max_nodes);
        assert_eq!(
            reference
                .result(&baseline, None, &|| false, decode)
                .unwrap(),
            full
        );
        let edited_source = format!("{}extra\r\n", baseline.text);
        assert!(crate::apply_changes(
            &mut baseline,
            2,
            &[crate::TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: edited_source,
            }],
            crate::MAX_DOCUMENT_BYTES
        ));
        assert_eq!(
            reference
                .result(&baseline, Some("0"), &|| false, decode)
                .unwrap(),
            delta
        );

        assert_eq!(
            cache.result(&doc, Some("1"), &|| true, decode),
            Err("Document request cancelled")
        );
        let cached = cache.result(&doc, Some("1"), &|| false, decode).unwrap();
        assert_eq!(cached.get("resultId").and_then(Value::as_str), Some("1"));
        assert_eq!(
            cache.result(&doc, Some("1"), &|| false, decode).unwrap(),
            cached
        );
    }
}
