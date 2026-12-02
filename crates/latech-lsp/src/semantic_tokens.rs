use std::{
    collections::VecDeque,
    rc::{Rc, Weak},
};

use latech_core::TokenKind;
use latech_json::Value;

use crate::{Document, json::ToJson};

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
    next_result_id: u64,
}

struct Snapshot {
    document: Weak<()>,
    version: i32,
    result_id: String,
    data: Box<[u32]>,
}

impl Cache {
    pub(super) fn new(max_output_nodes: usize) -> Self {
        Self {
            snapshots: VecDeque::new(),
            value_count: 0,
            max_result_values: max_output_nodes
                .saturating_sub(DELTA_METADATA_NODES)
                .min(MAX_CACHED_VALUES),
            next_result_id: 0,
        }
    }

    pub(super) fn result(
        &mut self,
        document: &Document,
        previous_result_id: Option<&str>,
    ) -> Value {
        // The instance changes on reopen or disk reload even when the version matches.
        let identity = Rc::downgrade(&document.semantic_token_identity);
        let previous = previous_result_id.and_then(|id| {
            self.snapshots
                .iter()
                .find(|snapshot| snapshot.document.ptr_eq(&identity) && snapshot.result_id == id)
        });
        if let Some(current) = self.snapshots.iter().rev().find(|snapshot| {
            snapshot.document.ptr_eq(&identity) && snapshot.version == document.version
        }) {
            return current.reply(previous);
        }

        let data = encode(document);
        if data.len() > self.max_result_values {
            return json!({"data": data});
        }
        let current = Snapshot {
            document: identity,
            version: document.version,
            result_id: self.next_result_id.to_string(),
            data: data.into_boxed_slice(),
        };
        self.next_result_id += 1;
        let reply = current.reply(previous);
        self.insert(current);
        reply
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
}

impl Snapshot {
    fn reply(&self, previous: Option<&Self>) -> Value {
        let Some(previous) = previous else {
            return json!({"resultId": self.result_id, "data": self.data.as_ref()});
        };
        let mut edits = Vec::new();
        if previous.result_id != self.result_id
            && let Some(edit) = Edit::between(&previous.data, &self.data)
        {
            edits.push(edit);
        }
        json!({"resultId": self.result_id, "edits": edits})
    }
}

struct Edit<'a> {
    start: usize,
    delete_count: usize,
    data: &'a [u32],
}

impl<'a> Edit<'a> {
    fn between(previous: &[u32], current: &'a [u32]) -> Option<Self> {
        let start = previous
            .iter()
            .zip(current)
            .take_while(|(a, b)| a == b)
            .count();
        let (previous, current) = (&previous[start..], &current[start..]);
        if previous.is_empty() && current.is_empty() {
            return None;
        }
        let suffix = previous
            .iter()
            .rev()
            .zip(current.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Some(Self {
            start,
            delete_count: previous.len() - suffix,
            data: &current[..current.len() - suffix],
        })
    }
}

impl ToJson for Edit<'_> {
    fn to_json(&self) -> Value {
        if self.data.is_empty() {
            json!({"start": self.start, "deleteCount": self.delete_count})
        } else {
            json!({"start": self.start, "deleteCount": self.delete_count, "data": self.data})
        }
    }
}

fn encode(document: &Document) -> Vec<u32> {
    let mut data = Vec::<u32>::new();
    let (mut prior_line, mut prior_start) = (0, 0);
    for token in &document.syntax.tokens {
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
            TokenKind::Text | TokenKind::Whitespace => continue,
        };
        let (Some(start), Some(end)) = (
            document.position(token.span.start),
            document.position(token.span.end),
        ) else {
            continue;
        };
        if start.line != end.line || start.character == end.character {
            continue;
        }
        let line_delta = start.line - prior_line;
        let start_delta = if line_delta == 0 {
            start.character - prior_start
        } else {
            start.character
        };
        data.extend([
            line_delta,
            start_delta,
            end.character - start.character,
            kind,
            0,
        ]);
        prior_line = start.line;
        prior_start = start.character;
    }
    data
}
