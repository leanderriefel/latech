//! Global, source-loaded Liang patterns and explicit hyphenation exceptions.
//!
//! INITEX scans these commands live with get_x_token, not scan_toks: protected
//! macros expand here and character categories remain significant. A sparse
//! sorted-edge trie retains integer weights and immutable definition origins.
//! Paragraph eligibility and font-aware reconstitution have separate owners.

use super::characters::LowercaseSnapshot;
use super::diagnostics::{HyphenationExceptionError, PatternError};
use super::format_io::{Decoder, Encoder, MAX_NATIVE_FORMAT_BYTES};
use super::parameters::{LANGUAGE, SAVING_HYPH_CODES};
use super::{CatCode, Key, Meaning, MissingNumber, Primitive, TexEngine, TexTokenKind};
use crate::{CompileError, Origin};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::mem::size_of;
use std::rc::Rc;

const MAX_WORD: usize = 63;
const MAX_TRIE_NODES: usize = 1_000_000;
const MAX_EXCEPTIONS: usize = 100_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Patterns,
    Exceptions,
}

/// A candidate byte boundary and the immutable source that selected it.
#[derive(Clone, Copy, Debug)]
pub struct HyphenationPoint {
    pub offset: usize,
    pub origin: Origin,
}

// Keep short pattern digits in the space of the original Vec header.
const INLINE_DIGITS: usize = size_of::<Vec<u8>>() - 2;

#[derive(Clone)]
enum PatternDigits {
    Inline { len: u8, bytes: [u8; INLINE_DIGITS] },
    Long(Box<[u8]>),
}

impl PatternDigits {
    fn inline(values: &[u8]) -> Option<Self> {
        let mut bytes = [0; INLINE_DIGITS];
        bytes.get_mut(..values.len())?.copy_from_slice(values);
        Some(Self::Inline {
            len: values.len() as u8,
            bytes,
        })
    }

    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { len, bytes } => &bytes[..usize::from(*len)],
            Self::Long(bytes) => bytes,
        }
    }
}

#[derive(Clone)]
struct Weights {
    values: PatternDigits,
    origin: Origin,
}

type Edge = (char, u32);

#[derive(Clone, Default)]
struct Node<E = Vec<Edge>> {
    edges: E,
    weights: Option<Weights>,
}

#[derive(Clone)]
enum Trie {
    Building(Vec<Node>),
    // A decoded trie is immutable. Each node stores its exclusive edge end.
    Decoded {
        nodes: Vec<Node<u32>>,
        edges: Vec<Edge>,
        dense: Rc<OnceCell<Option<DenseEdges>>>,
    },
}

// A bounded ASCII transition cache for decoded nodes with wide edge lists.
// Pattern tries keep their single- or few-edge nodes on the sorted-edge path.
#[derive(Clone)]
struct DenseEdges {
    slots: Vec<u32>,
    entries: Vec<u32>,
}

impl DenseEdges {
    fn new(nodes: &[Node<u32>], edges: &[Edge]) -> Option<Self> {
        if nodes.len() > 65_536 {
            return None;
        }
        let mut slots = vec![u32::MAX; nodes.len()];
        let mut entries = Vec::new();
        for (node_index, node) in nodes.iter().enumerate() {
            let end = node.edges as usize;
            let start = if node_index == 0 {
                0
            } else {
                nodes[node_index - 1].edges as usize
            };
            if end - start <= 8 {
                continue;
            }
            let slot = entries.len() / 128;
            if slot >= 256 {
                break;
            }
            slots[node_index] = slot as u32;
            entries.resize(entries.len() + 128, 0);
            for &(character, child) in &edges[start..end] {
                let code = character as u32;
                if code < 128 {
                    entries[slot * 128 + code as usize] = child + 1;
                }
            }
        }
        (!entries.is_empty()).then_some(Self { slots, entries })
    }
}

impl Trie {
    fn len(&self) -> usize {
        match self {
            Self::Building(nodes) => nodes.len(),
            Self::Decoded { nodes, .. } => nodes.len(),
        }
    }

    fn edges(&self, index: usize) -> &[Edge] {
        match self {
            Self::Building(nodes) => &nodes[index].edges,
            Self::Decoded { nodes, edges, .. } => {
                let start = if index == 0 {
                    0
                } else {
                    nodes[index - 1].edges
                };
                &edges[start as usize..nodes[index].edges as usize]
            }
        }
    }

    fn weights(&self, index: usize) -> Option<&Weights> {
        match self {
            Self::Building(nodes) => nodes[index].weights.as_ref(),
            Self::Decoded { nodes, .. } => nodes[index].weights.as_ref(),
        }
    }

    fn building(&mut self) -> &mut Vec<Node> {
        match self {
            Self::Building(nodes) => nodes,
            Self::Decoded { .. } => unreachable!("patterns are frozen after decoding"),
        }
    }
}

#[derive(Clone)]
struct Exception {
    positions: Vec<usize>,
    origin: Origin,
}

#[derive(Clone)]
pub(super) struct State {
    // Pattern construction ends at dump. Jobs can still redefine exceptions.
    trie: Rc<Trie>,
    exceptions: HashMap<(u8, Vec<char>), Exception>,
    saved_codes: BTreeMap<u8, Rc<LowercaseSnapshot>>,
    patterns: usize,
    patterns_frozen: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            trie: Rc::new(Trie::Building(vec![Node::default()])),
            exceptions: HashMap::new(),
            saved_codes: BTreeMap::new(),
            patterns: 0,
            patterns_frozen: false,
        }
    }
}

impl State {
    pub(super) fn freeze_patterns(&mut self) {
        self.patterns_frozen = true;
    }

    pub(super) fn encode_format(&self, e: &mut Encoder) -> super::format_io::Result<()> {
        e.usize(self.trie.len())?;
        for index in 0..self.trie.len() {
            let edges = self.trie.edges(index);
            e.usize(edges.len())?;
            for &(character, child) in edges {
                e.char(character)?;
                e.usize(child as usize)?;
            }
            let weights = self.trie.weights(index);
            e.bool(weights.is_some())?;
            if let Some(weights) = weights {
                e.bytes(weights.values.as_slice())?;
                e.origin(weights.origin)?;
            }
        }
        let mut entries: Vec<_> = self.exceptions.iter().collect();
        entries.sort_unstable_by(|&(left, _), &(right, _)| left.cmp(right));
        e.usize(entries.len())?;
        for ((language, word), exception) in entries {
            e.u8(*language)?;
            e.usize(word.len())?;
            for &character in word {
                e.char(character)?;
            }
            e.usize(exception.positions.len())?;
            for &position in &exception.positions {
                e.usize(position)?;
            }
            e.origin(exception.origin)?;
        }
        e.usize(self.patterns)?;
        self.encode_saved_codes(e)
    }

    fn encode_saved_codes(&self, e: &mut Encoder) -> super::format_io::Result<()> {
        e.usize(self.saved_codes.len())?;
        for (&language, codes) in &self.saved_codes {
            e.u8(language)?;
            codes.encode_format(e)?;
        }
        Ok(())
    }

    pub(super) fn decode_format(d: &mut Decoder<'_>) -> super::format_io::Result<Self> {
        let count = d.count(MAX_TRIE_NODES, 9)?;
        if count == 0 {
            return d.fail("hyphenation trie has no root");
        }
        // There are exactly count - 1 edges. The old node budget covers
        // both arrays. Keep charging the original per-node and per-edge sizes.
        const SPARE: usize = size_of::<Node>() - size_of::<Node<u32>>() - size_of::<Edge>();
        let mut nodes = d.vector(count)?;
        let mut edges = d.vector(count - 1)?;
        d.claim(count * SPARE + size_of::<Edge>())?;
        // Appended children always follow their parent. Retain that invariant
        // and one incoming edge per node, proving acyclicity without recursion.
        // Low seven bits hold depth; the other two flags retain leading and
        // trailing boundary markers for endpoint-weight validation.
        let mut paths = d.vector::<u16>(count)?;
        paths.resize(count, 0);
        let mut patterns = 0;
        for index in 0..count {
            if index != 0 && paths[index] == 0 {
                return d.fail("unreachable hyphenation trie node");
            }
            let depth = usize::from(paths[index] & 127);
            let edge_count = d.count(count - 1, 12)?;
            if (depth > MAX_WORD && edge_count != 0) || edge_count > count - index - 1 {
                return d.fail("hyphenation trie exceeds its word bound");
            }
            d.claim(edge_count * size_of::<(char, usize)>())?;
            let mut previous = None;
            for _ in 0..edge_count {
                let character = d.character_code()?;
                let child = d.usize()?;
                if previous.is_some_and(|previous| character <= previous)
                    || (index == 0 && character as u32 > 255)
                    || child <= index
                    || child >= count
                    || paths[child] != 0
                {
                    return d.fail("invalid, duplicate, or cyclic hyphenation edge");
                }
                paths[child] = (depth + 1) as u16
                    | if paths[index] & 128 != 0 || (depth == 1 && character == '\0') {
                        128
                    } else {
                        0
                    }
                    | if character == '\0' { 256 } else { 0 };
                edges.push((character, child as u32));
                previous = Some(character);
            }
            let weights = if d.bool()? {
                let values = d.bytes(MAX_WORD + 1)?;
                if depth < 2
                    || values.len() != depth
                    || !values.iter().any(|&value| value != 0)
                    || values.iter().any(|&value| value > 9)
                    || (paths[index] & 128 != 0 && values.first() != Some(&0))
                    || (paths[index] & 256 != 0 && values.last() != Some(&0))
                {
                    return d.fail("invalid hyphenation pattern weights");
                }
                let retained = if let Some(inline) = PatternDigits::inline(values) {
                    // Preserve the decoded byte budget for every pattern.
                    d.claim(values.len())?;
                    inline
                } else {
                    let mut digits = d.vector(values.len())?;
                    digits.extend_from_slice(values);
                    PatternDigits::Long(digits.into_boxed_slice())
                };
                let origin = d.origin()?;
                patterns += 1;
                Some(Weights {
                    values: retained,
                    origin,
                })
            } else {
                None
            };
            nodes.push(Node {
                edges: edges.len() as u32,
                weights,
            });
        }
        let count = d.count(MAX_EXCEPTIONS, 37)?;
        let buckets = if count == 0 {
            0
        } else {
            (count * 8)
                .div_ceil(7)
                .checked_next_power_of_two()
                .ok_or("hyphenation exception allocation overflow")?
                .max(4)
        };
        d.claim(buckets * (std::mem::size_of::<((u8, Vec<char>), Exception)>() + 1) + 16)?;
        let mut exceptions = HashMap::new();
        exceptions
            .try_reserve(count)
            .map_err(|_| "could not allocate hyphenation exceptions")?;
        for _ in 0..count {
            let language = d.u8()?;
            let word_count = d.count(MAX_WORD, 4)?;
            if word_count < 2 {
                return d.fail("hyphenation exception requires at least two characters");
            }
            let mut word = d.vector(word_count)?;
            for _ in 0..word_count {
                let character = d.character_code()?;
                if character == '\0' {
                    return d.fail("zero lowercase character in hyphenation exception");
                }
                word.push(character);
            }
            let position_count = d.count(MAX_WORD, 8)?;
            let mut positions = d.vector(position_count)?;
            let mut previous = None;
            for _ in 0..position_count {
                let position = d.usize()?;
                if position > word_count
                    || position >= MAX_WORD
                    || previous.is_some_and(|previous| position <= previous)
                {
                    return d.fail("invalid hyphenation exception position");
                }
                positions.push(position);
                previous = Some(position);
            }
            let origin = d.origin()?;
            if exceptions
                .insert((language, word), Exception { positions, origin })
                .is_some()
            {
                return d.fail("duplicate hyphenation exception");
            }
        }
        if d.usize()? != patterns {
            return d.fail("hyphenation pattern count does not match trie");
        }
        let saved_codes = Self::decode_saved_codes(d)?;
        Ok(Self {
            trie: Rc::new(Trie::Decoded {
                nodes,
                edges,
                dense: Rc::new(OnceCell::new()),
            }),
            exceptions,
            saved_codes,
            patterns,
            patterns_frozen: true,
        })
    }

    fn decode_saved_codes(
        d: &mut Decoder<'_>,
    ) -> super::format_io::Result<BTreeMap<u8, Rc<LowercaseSnapshot>>> {
        let count = d.count(256, 1 + 256 * size_of::<u32>() + size_of::<u64>())?;
        // Include Rc headers and the bounded language index.
        d.claim(count * (size_of::<LowercaseSnapshot>() + 128))?;
        let mut saved_codes = BTreeMap::new();
        let mut previous = None;
        for _ in 0..count {
            let language = d.u8()?;
            if previous.is_some_and(|previous| language <= previous) {
                return d.fail("invalid order or repeated language in saved hyphenation codes");
            }
            let codes = LowercaseSnapshot::decode_format(d)?;
            saved_codes.insert(language, Rc::new(codes));
            previous = Some(language);
        }
        Ok(saved_codes)
    }

    fn insert_edge(&mut self, parent: usize, character: char) -> Result<usize, &'static str> {
        let edges = self.trie.edges(parent);
        let slot = match edges.binary_search_by_key(&character, |&(character, _)| character) {
            Ok(index) => return Ok(edges[index].1 as usize),
            Err(index) => index,
        };
        if self.trie.len() >= MAX_TRIE_NODES {
            return Err("hyphenation trie node limit exceeded (1000000 nodes)");
        }
        let nodes = Rc::make_mut(&mut self.trie).building();
        nodes
            .try_reserve(1)
            .map_err(|_| "unable to allocate hyphenation trie node")?;
        nodes[parent]
            .edges
            .try_reserve(1)
            .map_err(|_| "unable to allocate hyphenation trie edge")?;
        let child = nodes.len();
        nodes.push(Node::default());
        nodes[parent].edges.insert(slot, (character, child as u32));
        Ok(child)
    }
}

pub(super) fn language(value: i64) -> u8 {
    if (1..=255).contains(&value) {
        value as u8
    } else {
        0
    }
}

#[inline]
fn find_edge(edges: &[Edge], character: char) -> Option<usize> {
    match edges {
        [] => None,
        &[(only, child)] => (only == character).then_some(child as usize),
        _ if edges.len() <= 8 => edges
            .iter()
            .find_map(|&(candidate, child)| (candidate == character).then_some(child as usize)),
        _ => edges
            .binary_search_by_key(&character, |&(candidate, _)| candidate)
            .ok()
            .map(|index| edges[index].1 as usize),
    }
}

impl TexEngine<'_> {
    pub(super) fn register_hyphenation_primitives(&mut self) {
        for (name, command) in [
            ("patterns", Command::Patterns),
            ("hyphenation", Command::Exceptions),
        ] {
            let id = self.intern(name);
            let primitive = Primitive::Hyphenation(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    /// Inspect storage without freezing the format's pattern construction.
    pub fn hyphenation_statistics(&self) -> (usize, usize, usize) {
        (
            self.hyphenation.patterns,
            self.hyphenation.trie.len(),
            self.hyphenation.exceptions.len(),
        )
    }

    pub(super) fn saved_lowercase_codes(&self, language: u8) -> Option<&LowercaseSnapshot> {
        self.hyphenation
            .patterns_frozen
            .then(|| self.hyphenation.saved_codes.get(&language))
            .flatten()
            .map(|codes| codes.as_ref())
    }

    pub(super) fn hyphenation_lowercase(&self, language: u8, character: char) -> Option<char> {
        if self.hyphenation.patterns_frozen
            && let Some(codes) = self.hyphenation.saved_codes.get(&language)
        {
            return codes.lowercase_code(character);
        }
        self.characters.lowercase_code(character)
    }

    fn save_hyphenation_codes(&mut self, language: u8, origin: Origin) -> Result<(), CompileError> {
        let retained_unicode_entries: usize = self
            .hyphenation
            .saved_codes
            .iter()
            .filter(|&(&saved_language, _)| saved_language != language)
            .map(|(_, codes)| codes.unicode_count())
            .sum();
        if retained_unicode_entries + self.characters.unicode_lowercase_count()
            > MAX_NATIVE_FORMAT_BYTES / (2 * size_of::<u32>())
        {
            return Err(self.source_map.error(
                origin,
                "saved hyphenation codes exceed the native format size limit",
            ));
        }
        let codes = self
            .characters
            .snapshot_lowercase()
            .map_err(|message| self.source_map.error(origin, message))?;
        self.hyphenation
            .saved_codes
            .insert(language, Rc::new(codes));
        Ok(())
    }

    /// Match already-lowercased letters with the language's active patterns.
    /// Emits TeX character-boundary positions and the source that selected each.
    pub(super) fn match_hyphenation_letters(
        &self,
        lang: u8,
        letters: &[char],
        left_minimum: usize,
        right_minimum: usize,
        mut emit: impl FnMut(usize, Origin),
    ) {
        let length = letters.len();
        let left = left_minimum.clamp(1, MAX_WORD);
        let right = right_minimum.clamp(1, MAX_WORD);
        if length < left + right {
            return;
        }
        let permitted = |position: usize| position >= left && length - position >= right;
        if !self.hyphenation.exceptions.is_empty() {
            let key = (lang, letters.to_vec());
            if let Some(exception) = self.hyphenation.exceptions.get(&key) {
                for &position in &exception.positions {
                    if permitted(position) {
                        emit(position, exception.origin);
                    }
                }
                return;
            }
        }
        let mut padded = ['\0'; MAX_WORD + 2];
        padded[1..=length].copy_from_slice(letters);
        let padded = &padded[..length + 2];
        let mut scores = [0_u8; MAX_WORD + 3];
        let mut weight_nodes = [0_u32; MAX_WORD + 3];
        match &*self.hyphenation.trie {
            Trie::Decoded {
                nodes,
                edges,
                dense,
            } => {
                let Some(root) = find_edge(&edges[..nodes[0].edges as usize], char::from(lang))
                else {
                    return;
                };
                let table = dense.get_or_init(|| DenseEdges::new(nodes, edges));
                for start in 0..padded.len() {
                    let mut node = root;
                    for &character in &padded[start..] {
                        let begin = if node == 0 {
                            0
                        } else {
                            nodes[node - 1].edges as usize
                        };
                        let end = nodes[node].edges as usize;
                        let next = if end - begin <= 8 {
                            find_edge(&edges[begin..end], character)
                        } else if let Some(table) = table.as_ref() {
                            let code = character as u32;
                            if code < 128 {
                                let slot = table.slots[node];
                                if slot != u32::MAX {
                                    let entry = table.entries[slot as usize * 128 + code as usize];
                                    if entry != 0 {
                                        Some(entry as usize - 1)
                                    } else {
                                        None
                                    }
                                } else {
                                    find_edge(&edges[begin..end], character)
                                }
                            } else {
                                find_edge(&edges[begin..end], character)
                            }
                        } else {
                            find_edge(&edges[begin..end], character)
                        };
                        let Some(child) = next else {
                            break;
                        };
                        node = child;
                        if let Some(weights) = nodes[node].weights.as_ref() {
                            for (offset, &weight) in weights.values.as_slice().iter().enumerate() {
                                if weight > scores[start + offset] {
                                    scores[start + offset] = weight;
                                    weight_nodes[start + offset] = node as u32;
                                }
                            }
                        }
                    }
                }
                for position in 0..=length {
                    if permitted(position) && scores[position + 1] % 2 == 1 {
                        let source = weight_nodes[position + 1];
                        let origin = nodes[source as usize]
                            .weights
                            .as_ref()
                            .expect("positive hyphen weight has a source")
                            .origin;
                        emit(position, origin);
                    }
                }
            }
            Trie::Building(nodes) => {
                let Some(root) = find_edge(&nodes[0].edges, char::from(lang)) else {
                    return;
                };
                for start in 0..padded.len() {
                    let mut node = root;
                    for &character in &padded[start..] {
                        let Some(child) = find_edge(&nodes[node].edges, character) else {
                            break;
                        };
                        node = child;
                        if let Some(weights) = nodes[node].weights.as_ref() {
                            for (offset, &weight) in weights.values.as_slice().iter().enumerate() {
                                if weight > scores[start + offset] {
                                    scores[start + offset] = weight;
                                    weight_nodes[start + offset] = node as u32;
                                }
                            }
                        }
                    }
                }
                for position in 0..=length {
                    if permitted(position) && scores[position + 1] % 2 == 1 {
                        let source = weight_nodes[position + 1];
                        let origin = nodes[source as usize]
                            .weights
                            .as_ref()
                            .expect("positive hyphen weight has a source")
                            .origin;
                        emit(position, origin);
                    }
                }
            }
        }
    }

    /// Match a letter word using the language's active hyphenation codes.
    /// This is a candidate query, not TeX's font/paragraph selection.
    /// Minima follow TeX's 1..63 normalization; results use original UTF-8 bytes.
    pub fn hyphenation_points(
        &self,
        language_value: i64,
        word: &str,
        left_minimum: usize,
        right_minimum: usize,
    ) -> Result<Vec<HyphenationPoint>, &'static str> {
        let lang = language(language_value);
        let codes = self
            .hyphenation
            .patterns_frozen
            .then(|| self.hyphenation.saved_codes.get(&lang))
            .flatten()
            .map(|codes| codes.as_ref());
        let mut letters = ['\0'; MAX_WORD];
        let mut boundaries = [0_usize; MAX_WORD + 1];
        let mut length = 0;
        for (offset, character) in word.char_indices() {
            if length == MAX_WORD {
                return Err("hyphenation candidate exceeds 63 characters");
            }
            let lowercase = match codes {
                Some(codes) => codes.lowercase_code(character),
                None => self.characters.lowercase_code(character),
            };
            let Some(lowercase) = lowercase else {
                return Err("hyphenation candidate contains a character with zero lccode");
            };
            boundaries[length] = offset;
            letters[length] = lowercase;
            length += 1;
        }
        boundaries[length] = word.len();
        let mut points = Vec::new();
        self.match_hyphenation_letters(
            lang,
            &letters[..length],
            left_minimum,
            right_minimum,
            |position, origin| {
                points.push(HyphenationPoint {
                    offset: boundaries[position],
                    origin,
                });
            },
        );
        Ok(points)
    }

    pub(super) fn execute_hyphenation(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if command == Command::Patterns {
            if !self.runtime.initialization {
                return Err(self.source_map.error(
                    origin,
                    "hyphenation patterns can only be loaded during initialization",
                ));
            }
            if self.hyphenation.patterns_frozen {
                self.recover_pattern_error(PatternError::TooLate, origin)?;
                return self.scan_restricted(
                    super::outer::ScannerStatus::Absorbing,
                    origin,
                    |engine| {
                        let opening = engine.read_hyphenation_opening(origin)?;
                        engine.scan_body(opening, |_, _| Ok(())).map(|_| ())
                    },
                );
            }
        }
        let lang = language(self.count_value(LANGUAGE));
        let opening = self.read_hyphenation_opening(origin)?;
        // Patterns select the language before scan_left_brace. Exceptions
        // select it afterward, since expandable opening tokens may change it.
        let lang = if command == Command::Exceptions {
            language(self.count_value(LANGUAGE))
        } else {
            lang
        };
        let mut letters = Vec::with_capacity(MAX_WORD);
        let mut values = vec![0_u8];
        let mut positions = 0_u64;
        let mut digit_sensed = false;
        let mut first = None;
        loop {
            let (token, _) = self
                .next_expanded_token()?
                .ok_or_else(|| self.source_map.error(opening, "unclosed hyphenation group"))?;
            if token.kind == TexTokenKind::Space
                || matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup))
            {
                let item_origin = first.unwrap_or(origin);
                match command {
                    Command::Patterns if !letters.is_empty() => {
                        self.insert_hyphenation_pattern(
                            lang,
                            &letters,
                            &mut values,
                            item_origin,
                            token.origin,
                        )?;
                    }
                    Command::Exceptions if letters.len() > 1 => {
                        if !self
                            .hyphenation
                            .exceptions
                            .contains_key(&(lang, letters.clone()))
                            && self.hyphenation.exceptions.len() >= MAX_EXCEPTIONS
                        {
                            return Err(self.source_map.error(
                                item_origin,
                                "hyphenation exception limit exceeded (100000 words)",
                            ));
                        }
                        self.hyphenation.exceptions.try_reserve(1).map_err(|_| {
                            self.source_map
                                .error(item_origin, "unable to allocate hyphenation exception")
                        })?;
                        self.hyphenation.exceptions.insert(
                            (lang, letters.clone()),
                            Exception {
                                positions: (0..=letters.len())
                                    .filter(|&position| positions & (1_u64 << position) != 0)
                                    .collect(),
                                origin: item_origin,
                            },
                        );
                    }
                    _ => {}
                }
                if token.kind != TexTokenKind::Space {
                    if command == Command::Patterns && self.count_value(SAVING_HYPH_CODES) > 0 {
                        self.save_hyphenation_codes(lang, token.origin)?;
                    }
                    return Ok(());
                }
                letters.clear();
                values.clear();
                values.push(0);
                positions = 0;
                digit_sensed = false;
                first = None;
                continue;
            }
            let character = match token.kind {
                TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) => character,
                _ if command == Command::Patterns => {
                    self.recover_pattern_error(PatternError::BadToken, token.origin)?;
                    continue;
                }
                _ => {
                    if let Some(code) = self.character_code(token.kind) {
                        char::from_u32(code).expect("validated character shorthand")
                    } else if self.primitive_meaning(token.kind)
                        == Some(Primitive::Extra(super::primitives::Command::Char))
                    {
                        let code = self.scan_integer(token.origin, MissingNumber::Recover)?;
                        self.extra_character(code, token.origin)?
                    } else {
                        self.recover_hyphenation_exception(
                            HyphenationExceptionError::BadToken,
                            token.origin,
                        )?;
                        continue;
                    }
                }
            };
            if command == Command::Exceptions && character == '-' {
                first.get_or_insert(token.origin);
                if letters.len() < MAX_WORD {
                    positions |= 1_u64 << letters.len();
                }
                continue;
            }
            if command == Command::Patterns && !digit_sensed && character.is_ascii_digit() {
                first.get_or_insert(token.origin);
                if letters.len() < MAX_WORD {
                    values[letters.len()] = character as u8 - b'0';
                    digit_sensed = true;
                }
                continue;
            }
            let code = if command == Command::Patterns {
                if character == '.' {
                    Some('\0')
                } else {
                    self.characters.lowercase_code(character)
                }
            } else {
                self.hyphenation_lowercase(lang, character)
            };
            let lowercase = match code {
                Some(lowercase) => lowercase,
                None if command == Command::Patterns => {
                    self.recover_pattern_error(PatternError::Nonletter, token.origin)?;
                    '\0'
                }
                None => {
                    self.recover_hyphenation_exception(
                        HyphenationExceptionError::Nonletter,
                        token.origin,
                    )?;
                    continue;
                }
            };
            first.get_or_insert(token.origin);
            // TeX consumes but truncates symbols after its 63-symbol bound.
            if letters.len() < MAX_WORD {
                letters.push(lowercase);
                values.push(0);
                digit_sensed = false;
            }
        }
    }

    fn read_hyphenation_opening(&mut self, origin: Origin) -> Result<Origin, CompileError> {
        loop {
            let token = self
                .next_nonspace_expanded()?
                .ok_or_else(|| self.source_map.error(origin, "missing hyphenation group"))?;
            if self.primitive_meaning(token.kind) == Some(Primitive::Relax)
                || self.current_noexpand_relax(token.kind, self.raw_noexpand)
            {
                continue;
            }
            self.require_left_brace(token, "hyphenation data requires a group")?;
            return Ok(token.origin);
        }
    }

    fn insert_hyphenation_pattern(
        &mut self,
        language: u8,
        letters: &[char],
        values: &mut [u8],
        origin: Origin,
        delimiter: Origin,
    ) -> Result<(), CompileError> {
        if letters.first() == Some(&'\0') {
            values[0] = 0;
        }
        if letters.last() == Some(&'\0') {
            values[letters.len()] = 0;
        }
        let mut node = 0;
        for character in std::iter::once(char::from(language)).chain(letters.iter().copied()) {
            node = self
                .hyphenation
                .insert_edge(node, character)
                .map_err(|message| self.source_map.error(origin, message))?;
        }
        let previous = self
            .hyphenation
            .trie
            .weights(node)
            .map(|weights| weights.origin);
        if let Some(previous) = previous {
            self.recover_pattern_error(PatternError::Duplicate { origin, previous }, delimiter)?;
        }
        let weights = values.iter().any(|&weight| weight != 0).then(|| Weights {
            values: PatternDigits::inline(values)
                .unwrap_or_else(|| PatternDigits::Long(values.into())),
            origin,
        });
        match (previous, weights.as_ref()) {
            (None, Some(_)) => self.hyphenation.patterns += 1,
            (Some(_), None) => self.hyphenation.patterns -= 1,
            _ => {}
        }
        Rc::make_mut(&mut self.hyphenation.trie).building()[node].weights = weights;
        Ok(())
    }
}
