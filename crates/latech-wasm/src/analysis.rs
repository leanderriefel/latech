//! Packed editor analysis with a raw source upload and a retained syntax tree.
//!
//! The host writes UTF-8 source text into the buffer from
//! `latech_analysis_input`, then calls `latech_execute_analysis_v3`. A success
//! leaves `u32` words behind `latech_analysis_words_ptr`, one UTF-8 string blob
//! in the ordinary output buffer and the syntax nodes behind
//! `latech_analysis_nodes_ptr`. Kinds are indices into the tables from
//! `latech_analysis_tables`, which never change for a module.
//!
//! Nodes are the engine's own [`Node`] words, so handing them over costs one
//! copy on the host. The children of a node are the nodes that name it as
//! their parent, in order.
//!
//! Commands, symbols and environments are named by an index into a table that
//! the host keeps between calls. A response only adds the spellings that the
//! host does not have yet. The host passes the epoch and size of its table,
//! and starts over when the first new spelling has index zero.
//!
//! Words start with the header fields in [`Header`], followed by:
//! * tokens: end byte shifted left by four, or'ed with the kind. Each token
//!   starts where the previous one ended;
//! * diagnostics: location, severity (1 for errors), code string, message string;
//! * symbols: location, kind, name, scope, target, level, label of the scope;
//! * strings: UTF-16 lengths of consecutive pieces of the string blob. The new
//!   names come first, then the strings of the diagnostics.
//!
//! A location is a byte span and two UTF-16 positions. `u32::MAX` stands for a
//! missing parent, target or position.

use latech_core::{
    LintPolicy, Node, Severity, Span, SymbolKind, SyntaxSnapshot, TokenKind, math_commands,
};

use crate::lines::Lines;
use crate::{MAX_INPUT, MAX_OUTPUT, STATE, State, Value, array, begin_request, record, string};

const NONE: u32 = u32::MAX;
/// Larger trees are released by the next request instead of waiting for an edit.
const MAX_RETAINED_NODES: usize = 1 << 18;

const FLAG_TOKENS: u32 = 1;
const FLAG_OMIT_NODES: u32 = 2;
const LINT_SHIFT: u32 = 2;
const FLAG_OMIT_SYMBOLS: u32 = 1 << 31;
const _: () = assert!(LINT_SHIFT as usize + 2 * LintPolicy::CODES.len() <= 31);

const UNAVAILABLE: u32 = 0;
const PACKED: u32 = 1;
const INPUT_LIMIT: u32 = 2;

const TOKEN_KINDS: [TokenKind; 12] = [
    TokenKind::Text,
    TokenKind::Whitespace,
    TokenKind::Comment,
    TokenKind::Command,
    TokenKind::OpenBrace,
    TokenKind::CloseBrace,
    TokenKind::MathShift,
    TokenKind::Alignment,
    TokenKind::Parameter,
    TokenKind::Superscript,
    TokenKind::Subscript,
    TokenKind::Active,
];
const SYMBOL_KINDS: [SymbolKind; 7] = [
    SymbolKind::MacroDefinition,
    SymbolKind::MacroReference,
    SymbolKind::EnvironmentDefinition,
    SymbolKind::EnvironmentReference,
    SymbolKind::LabelDefinition,
    SymbolKind::LabelReference,
    SymbolKind::Section,
];
/// The spellings a host has, as of its last response.
pub(super) struct KnownNames {
    epoch: u32,
    count: u32,
}

#[derive(Default)]
pub(super) struct Analyzer {
    input: Vec<u8>,
    snapshot: Option<SyntaxSnapshot>,
    words: Vec<u32>,
    /// Changes whenever names get new indices. Zero is never used.
    epoch: u32,
    generation: u32,
}

impl Analyzer {
    /// Release a result that is too large to keep until the next edit.
    pub(super) fn release_large(&mut self) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|tree| tree.nodes.len() > MAX_RETAINED_NODES)
        {
            self.snapshot = None;
        }
    }
}

#[derive(Default)]
struct Header {
    root: usize,
    nodes: usize,
    tokens: usize,
    diagnostics: usize,
    symbols: usize,
    strings: usize,
    epoch: usize,
    first_name: usize,
    names: usize,
}

impl Header {
    fn words(&self) -> [u32; 9] {
        [
            self.root,
            self.nodes,
            self.tokens,
            self.diagnostics,
            self.symbols,
            self.strings,
            self.epoch,
            self.first_name,
            self.names,
        ]
        .map(|count| count as u32)
    }
}

/// Reserve source storage for up to `length` bytes and return its address, or
/// zero when the source cannot be uploaded this way.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_analysis_input(length: u32) -> usize {
    STATE.with(|state| {
        let input = &mut state.borrow_mut().analyzer.input;
        let length = length as usize;
        if length > MAX_INPUT {
            return 0;
        }
        if input.len() < length {
            if input.try_reserve_exact(length - input.len()).is_err() {
                return 0;
            }
            input.resize(length, 0);
        }
        input.as_ptr() as usize
    })
}

/// Analyze the first `length` uploaded bytes. `request_bytes` is the size of
/// the equivalent JSON request with an empty source, for its input limit.
/// Flag 1 returns tokens and flag 2 leaves out nodes. Each following pair of
/// bits overrides one rule of `LintPolicy::CODES`: off, warning or error.
/// Bit 31 leaves out symbols. Older v3 modules reject it as an unknown rule
/// and request the JSON fallback.
/// Returns 1 for a packed result and 2 when the request exceeds its limit.
/// The last two arguments describe the host's table of names.
/// Zero asks the host to repeat the request through the JSON ABI, which owns
/// error responses and the exact output limit.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_execute_analysis_v3(
    length: u32,
    flags: u32,
    request_bytes: u32,
    names_epoch: u32,
    names_count: u32,
) -> u32 {
    let known = KnownNames {
        epoch: names_epoch,
        count: names_count,
    };
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        begin_request(&mut state);
        execute(
            &mut state,
            length as usize,
            flags,
            request_bytes as usize,
            known,
        )
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_analysis_words_ptr() -> usize {
    STATE.with(|state| state.borrow().analyzer.words.as_ptr() as usize)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_analysis_words_len() -> u32 {
    STATE.with(|state| state.borrow().analyzer.words.len() as u32)
}

/// Address of the nodes of the last packed analysis, until the next request.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_analysis_nodes_ptr() -> usize {
    STATE.with(|state| {
        let state = state.borrow();
        let snapshot = state.analyzer.snapshot.as_ref();
        snapshot.map_or(0, |tree| tree.nodes.as_ptr() as usize)
    })
}

/// Write the kind names and native math commands as an ordinary JSON response.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn latech_analysis_tables() -> u32 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        begin_request(&mut state);
        let tables = (|| {
            let nodes = Node::LABELS.map(|kind| Ok(Value::String(format!("{kind:?}"))));
            let nodes = array(nodes)?;
            let tokens = array(TOKEN_KINDS.map(|kind| string(&format!("{kind:?}"))))?;
            let symbols = SYMBOL_KINDS.map(|kind| string(&format!("{kind:?}")));
            record([
                ("ok", Value::Bool(true)),
                (
                    "result",
                    record([
                        ("mathCommands", array(math_commands().map(string))?),
                        ("nodes", nodes),
                        ("symbols", array(symbols)?),
                        ("tokens", tokens),
                    ])?,
                ),
            ])
        })();
        u32::from(crate::save_output(&mut state, tables))
    })
}

fn execute(
    state: &mut State,
    length: usize,
    flags: u32,
    request_bytes: usize,
    known: KnownNames,
) -> u32 {
    let State {
        analyzer, output, ..
    } = state;
    analyzer.words.clear();
    let Some(source) = analyzer
        .input
        .get(..length)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    else {
        return UNAVAILABLE;
    };
    if exceeds_input_limit(source, request_bytes) {
        return INPUT_LIMIT;
    }
    let Some(lint) = lint_policy((flags & !FLAG_OMIT_SYMBOLS) >> LINT_SHIFT) else {
        return UNAVAILABLE;
    };
    let fresh = analyzer.snapshot.is_none();
    let tree = match &mut analyzer.snapshot {
        Some(snapshot) => {
            snapshot.reparse(source.into());
            snapshot
        }
        empty => empty.insert(SyntaxSnapshot::new(source.into())),
    };
    let generation = tree.names().generation();
    if fresh || analyzer.generation != generation {
        analyzer.generation = generation;
        analyzer.epoch = analyzer.epoch.wrapping_add(1).max(1);
    }
    let first_name = if known.epoch == analyzer.epoch {
        (known.count as usize).min(tree.names().iter().len())
    } else {
        0
    };
    let mut packer = Packer {
        words: &mut analyzer.words,
        strings: Strings::new(output),
        json_bytes: RESPONSE_BYTES,
    };
    let header = Header {
        root: tree.root,
        epoch: analyzer.epoch as usize,
        first_name,
        ..Header::default()
    };
    let packed = packer.tree(tree, source, lint, flags, header);
    if packed.is_none() {
        analyzer.words = Vec::new();
        analyzer.snapshot = None;
        output.clear();
        return UNAVAILABLE;
    }
    PACKED
}

/// Match the request length check of the JSON ABI without building the JSON.
/// Hosts escape quotes, backslashes and C0 controls the way JSON.stringify does.
fn exceeds_input_limit(source: &str, request_bytes: usize) -> bool {
    const MAX_ESCAPE: usize = 6;
    if source.len() * MAX_ESCAPE + request_bytes <= MAX_INPUT {
        return false;
    }
    let escapes: usize = source
        .bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 1,
            0..=31 => MAX_ESCAPE - 1,
            _ => 0,
        })
        .sum();
    source.len() + escapes + request_bytes > MAX_INPUT
}

fn lint_policy(mut levels: u32) -> Option<LintPolicy> {
    let mut policy = LintPolicy::default();
    for code in LintPolicy::CODES {
        let level = match levels & 3 {
            1 => Some("off"),
            2 => Some("warning"),
            3 => Some("error"),
            _ => None,
        };
        if let Some(level) = level {
            policy.set(code, level).ok()?;
        }
        levels >>= 2;
    }
    (levels == 0).then_some(policy)
}

// Upper bounds for one item of the full JSON response. Source offsets, indices
// and positions have at most seven digits under the 1 MiB input limit. A string
// byte takes at most six bytes in JSON.
const RESPONSE_BYTES: usize = 1 << 16;
const NODE_BYTES: usize = 160;
const TOKEN_BYTES: usize = 72;
const LOCATED_BYTES: usize = 320;
const STRING_BYTE: usize = 6;

struct Packer<'a> {
    words: &'a mut Vec<u32>,
    strings: Strings<'a>,
    json_bytes: usize,
}

impl Packer<'_> {
    /// Returns None when allocation fails or the JSON response could be too large.
    fn tree(
        &mut self,
        tree: &SyntaxSnapshot,
        source: &str,
        lint: LintPolicy,
        flags: u32,
        mut header: Header,
    ) -> Option<()> {
        self.reserve(header.words().len())?;
        self.words.extend(header.words());
        if flags & FLAG_OMIT_NODES == 0 {
            header.nodes = tree.nodes.len();
            // Every environment node has its name in the source.
            self.charge(NODE_BYTES * tree.nodes.len() + STRING_BYTE * source.len())?;
        }
        let symbols = if flags & FLAG_OMIT_SYMBOLS == 0 {
            &tree.symbols[..]
        } else {
            &[]
        };
        // The next request can collect any names omitted here by sending
        // the size of the table it actually received.
        if header.nodes != 0 || !symbols.is_empty() {
            for name in tree.names().iter().skip(header.first_name) {
                self.strings.insert(name);
            }
        }
        header.names = self.strings.units.len();
        if flags & FLAG_TOKENS != 0 {
            header.tokens = tree.tokens.len();
            self.charge(TOKEN_BYTES * header.tokens)?;
            self.reserve(header.tokens)?;
            let mut end = 0;
            for token in &tree.tokens {
                if token.span.start != end {
                    return None;
                }
                end = token.span.end;
                self.words.push((end as u32) << 4 | token.kind as u32);
            }
        }
        let mut lines = None;
        for diagnostic in &tree.diagnostics {
            let Some(severity) = lint.severity(diagnostic) else {
                continue;
            };
            header.diagnostics += 1;
            self.charge(LOCATED_BYTES + STRING_BYTE * diagnostic.message.len())?;
            self.reserve(9)?;
            let [start, end, line, character, end_line, end_character] = location(
                lines.get_or_insert_with(|| Lines::new(source)),
                diagnostic.span,
            );
            self.words.extend_from_slice(&[
                start,
                end,
                line,
                character,
                end_line,
                end_character,
                u32::from(severity == Severity::Error),
                self.strings.insert(diagnostic.code),
                self.strings.insert(&diagnostic.message),
            ]);
        }
        header.symbols = symbols.len();
        self.reserve(12 * symbols.len())?;
        for symbol in symbols {
            self.charge(LOCATED_BYTES + STRING_BYTE * symbol.name.len())?;
            let scope = tree.nodes.get(symbol.scope)?;
            let [start, end, line, character, end_line, end_character] =
                location(lines.get_or_insert_with(|| Lines::new(source)), symbol.span);
            self.words.extend_from_slice(&[
                start,
                end,
                line,
                character,
                end_line,
                end_character,
                symbol.kind as u32,
                symbol.name_id,
                symbol.scope as u32,
                symbol.target.map_or(NONE, |target| target as u32),
                u32::from(symbol.level),
                scope.label(),
            ]);
        }
        header.strings = self.strings.units.len();
        self.reserve(header.strings)?;
        self.words.extend_from_slice(&self.strings.units);
        for (word, count) in self.words.iter_mut().zip(header.words()) {
            *word = count;
        }
        Some(())
    }

    fn reserve(&mut self, additional: usize) -> Option<()> {
        self.words.try_reserve(additional).ok()
    }

    fn charge(&mut self, bytes: usize) -> Option<()> {
        self.json_bytes += bytes;
        (self.json_bytes < MAX_OUTPUT).then_some(())
    }
}

/// Consecutive strings in one blob.
struct Strings<'a> {
    text: &'a mut Vec<u8>,
    units: Vec<u32>,
}

impl<'a> Strings<'a> {
    fn new(text: &'a mut Vec<u8>) -> Self {
        text.clear();
        Self {
            text,
            units: Vec::new(),
        }
    }

    fn insert(&mut self, value: &str) -> u32 {
        let id = self.units.len() as u32;
        self.text.extend_from_slice(value.as_bytes());
        let units = if value.is_ascii() {
            value.len()
        } else {
            value.encode_utf16().count()
        };
        self.units.push(units as u32);
        id
    }
}

fn location(lines: &mut Lines<'_>, span: Span) -> [u32; 6] {
    let [from, to] = lines.range(span).unwrap_or([(NONE, NONE); 2]);
    [
        span.start as u32,
        span.end as u32,
        from.0,
        from.1,
        to.0,
        to.1,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_tables_match_wire_indices() {
        for (index, kind) in TOKEN_KINDS.iter().enumerate() {
            assert_eq!(*kind as usize, index);
        }
        for (index, kind) in SYMBOL_KINDS.iter().enumerate() {
            assert_eq!(*kind as usize, index);
        }
        assert_eq!(TOKEN_KINDS[11], TokenKind::Active);
        assert_eq!(SYMBOL_KINDS[6], SymbolKind::Section);
    }

    #[test]
    fn input_limit_counts_json_escapes() {
        let request = 40;
        let plain = MAX_INPUT - request;
        assert!(!exceeds_input_limit(&"a".repeat(plain), request));
        assert!(exceeds_input_limit(&"a".repeat(plain + 1), request));
        assert!(!exceeds_input_limit(&"\n".repeat(plain / 2), request));
        assert!(exceeds_input_limit(&"\\".repeat(plain / 2 + 1), request));
        assert!(!exceeds_input_limit(&"\u{1}".repeat(plain / 6), request));
        assert!(exceeds_input_limit(&"\u{1}".repeat(plain / 6 + 1), request));
    }

    #[test]
    fn size_bounds_cover_the_full_json_response() {
        for source in [
            String::new(),
            "a ".repeat(400),
            "} ".repeat(90),
            "\\begin{q\"\u{1}}\\label{\u{2}}\\ref{\u{3}}\\end{x}".repeat(40),
            "\\newcommand\\foo{😀}\\foo\\foo\n\\section{é}".repeat(60),
        ] {
            let padded = format!("%{}\n{source}", "p".repeat(200_000));
            let tree = SyntaxSnapshot::new(padded.as_str().into());
            let mut words = Vec::new();
            let mut text = Vec::new();
            let mut packer = Packer {
                words: &mut words,
                strings: Strings::new(&mut text),
                json_bytes: RESPONSE_BYTES,
            };
            packer
                .tree(
                    &tree,
                    &padded,
                    LintPolicy::default(),
                    FLAG_TOKENS,
                    Header::default(),
                )
                .unwrap();
            let bound = packer.json_bytes;
            let (value, _) =
                crate::analyze_request(&padded, true, LintPolicy::default(), None).unwrap();
            let json = latech_json::serialize(&value, latech_json::OutputLimit::default()).unwrap();
            assert!(bound >= json.len(), "{bound} < {}", json.len());
        }
    }
}
