use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

use latech_core::{Token, TokenKind};
use latech_json::View;

use crate::Revision;

pub(super) const DELTA_METHOD: &str = "textDocument/semanticTokens/full/delta";

const MAX_CACHED_RESULTS: usize = 64;
const MAX_CACHED_VALUES: usize = 8 * 1024 * 1024 / size_of::<u32>();
// A one-edit delta needs up to 18 nodes beyond its integer values, including
// the JSON-RPC envelope, object keys, result ID, and edit metadata.
const DELTA_METADATA_NODES: usize = 18;

pub(super) struct Cache {
    snapshots: VecDeque<Snapshot>,
    value_count: usize,
    max_result_values: usize,
    max_output_nodes: usize,
    next_result_id: u64,
}

struct Snapshot {
    document: Weak<()>,
    version: i32,
    result_id: String,
    data: Box<[u32]>,
    layout: Option<Layout>,
}

impl Cache {
    pub(super) fn new(max_output_nodes: usize) -> Self {
        Self {
            snapshots: VecDeque::new(),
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
        // The instance changes on reopen or disk reload even when the version matches.
        let identity = Arc::downgrade(&document.semantic_token_identity);
        let previous = previous_result_id.and_then(|id| {
            self.snapshots
                .iter()
                .find(|snapshot| snapshot.document.ptr_eq(&identity) && snapshot.result_id == id)
        });
        if let Some(current) = self.snapshots.iter().rev().find(|snapshot| {
            snapshot.document.ptr_eq(&identity) && snapshot.version == document.version
        }) {
            return Ok(current.reply(previous, prepare));
        }

        let prior = self
            .snapshots
            .back()
            .filter(|snapshot| snapshot.document.ptr_eq(&identity))
            .and_then(|snapshot| {
                snapshot
                    .layout
                    .as_ref()
                    .map(|layout| (snapshot.data.as_ref(), layout))
            });
        let (data, layout) = encode(document, cancelled, self.max_output_nodes, prior)?;
        if data.len() > self.max_result_values {
            return Ok(prepare(View::Object(&[("data", View::U32Array(&data))])));
        }
        let current = Snapshot {
            document: identity,
            version: document.version,
            result_id: self.next_result_id.to_string(),
            data: data.into_boxed_slice(),
            layout,
        };
        self.next_result_id += 1;
        let reply = current.reply(previous, prepare);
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
        if let Some(previous) = self.snapshots.back_mut() {
            previous.layout = None;
        }
        self.snapshots.push_back(snapshot);
    }
}

impl Snapshot {
    fn reply<T>(&self, previous: Option<&Self>, prepare: impl FnOnce(View<'_>) -> T) -> T {
        let id = ("resultId", View::String(&self.result_id));
        let Some(previous) = previous else {
            return prepare(View::Object(&[("data", View::U32Array(&self.data)), id]));
        };
        let edit = (previous.result_id != self.result_id)
            .then(|| Edit::between(&previous.data, &self.data))
            .flatten();
        let delta =
            |edits: &[View<'_>]| prepare(View::Object(&[("edits", View::Array(edits)), id]));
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
    fn between(previous: &[u32], current: &'a [u32]) -> Option<Self> {
        let start = common_prefix(previous, current);
        let (previous, current) = (&previous[start..], &current[start..]);
        if previous.is_empty() && current.is_empty() {
            return None;
        }
        let suffix = common_suffix(previous, current);
        Some(Self {
            start,
            delete_count: previous.len() - suffix,
            data: &current[..current.len() - suffix],
        })
    }
}

fn common_prefix<T: Eq>(a: &[T], b: &[T]) -> usize {
    let chunks = a
        .chunks_exact(64)
        .zip(b.chunks_exact(64))
        .take_while(|(a, b)| a == b)
        .count();
    let start = chunks * 64;
    start
        + a[start..]
            .iter()
            .zip(&b[start..])
            .take_while(|(a, b)| a == b)
            .count()
}

fn common_suffix<T: Eq>(a: &[T], b: &[T]) -> usize {
    let chunks = a
        .rchunks_exact(64)
        .zip(b.rchunks_exact(64))
        .take_while(|(a, b)| a == b)
        .count();
    let end = chunks * 64;
    end + a[..a.len() - end]
        .iter()
        .rev()
        .zip(b[..b.len() - end].iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceToken {
    start: u32,
    end: u32,
    kind: u32,
}

struct Layout {
    text: Arc<str>,
    tokens: Vec<SourceToken>,
}

impl Layout {
    // Match both bytes and parser output. An edit can change how verbatim
    // regions elsewhere in the document are tokenized.
    fn reusable(&self, old: &Self) -> (usize, usize) {
        let prefix = common_prefix(self.text.as_bytes(), old.text.as_bytes());
        let start = self
            .tokens
            .iter()
            .zip(&old.tokens)
            .take_while(|(a, b)| (a.end as usize) < prefix && a == b)
            .count();
        let suffix = common_suffix(
            &self.text.as_bytes()[prefix..],
            &old.text.as_bytes()[prefix..],
        );
        let new_base = (self.text.len() - suffix) as u32;
        let old_base = (old.text.len() - suffix) as u32;
        let matched = self
            .tokens
            .iter()
            .rev()
            .zip(old.tokens.iter().rev())
            .take_while(|(a, b)| {
                a.start > new_base
                    && b.start > old_base
                    && a.kind == b.kind
                    && a.start - new_base == b.start - old_base
                    && a.end - new_base == b.end - old_base
            })
            .count();
        // Recompute the first matching token: its position is relative to the
        // preceding emitted token, which may have changed.
        (start, matched.saturating_sub(1))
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

fn encode(
    document: &Revision,
    cancelled: &impl Fn() -> bool,
    max_nodes: usize,
    prior: Option<(&[u32], &Layout)>,
) -> Result<(Vec<u32>, Option<Layout>), &'static str> {
    const MAX_LAYOUT_BYTES: usize = 2 * 1024 * 1024;
    let tokens = &document.syntax.tokens;
    let raw = tokens
        .iter()
        .take_while(|_| !cancelled())
        .filter_map(semantic_token);
    let mut data = Vec::new();
    if document.text.len() + tokens.len() * size_of::<SourceToken>() > MAX_LAYOUT_BYTES {
        encode_spans(document, cancelled, max_nodes, &mut data, 0, raw)?;
        return Ok((data, None));
    }

    let mut spans = Vec::with_capacity(tokens.len());
    spans.extend(raw);
    if cancelled() {
        return Err("Document request cancelled");
    }
    let layout = Layout {
        text: Arc::clone(&document.text),
        tokens: spans,
    };
    let (previous, start, suffix) = prior.map_or((&[][..], 0, 0), |(data, old)| {
        let (start, suffix) = layout.reusable(old);
        (data, start, suffix)
    });
    let count = layout.tokens.len();
    data.reserve((5 * count).min(max_nodes));
    data.extend_from_slice(&previous[..5 * start]);
    let prior_start = start.checked_sub(1).map_or(0, |i| layout.tokens[i].start);
    let middle = &layout.tokens[start..count - suffix];
    encode_spans(
        document,
        cancelled,
        max_nodes,
        &mut data,
        prior_start,
        middle.iter().copied(),
    )?;
    if data.len() + 5 * suffix > max_nodes {
        return Err("Semantic tokens exceed the LSP output limit");
    }
    data.extend_from_slice(&previous[previous.len() - 5 * suffix..]);
    // Multiline commands are skipped, so their indices cannot address five-word records.
    let layout = (data.len() == 5 * count).then_some(layout);
    Ok((data, layout))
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
    let mut previous_length = 0;
    for token in tokens {
        let start = token.start as usize;
        let end = token.end as usize;
        if cancelled() {
            return Err("Document request cancelled");
        }
        // Raw tokens are contiguous and ordered. Count each UTF-16 span once,
        // even on long generated lines with many math delimiters.
        while document
            .line_starts
            .get(line + 1)
            .is_some_and(|&offset| offset <= start)
        {
            line += 1;
            cursor = document.line_starts[line];
            previous_length = 0;
        }
        if document
            .line_starts
            .get(line + 1)
            .is_some_and(|&offset| offset <= end)
        {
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
}
