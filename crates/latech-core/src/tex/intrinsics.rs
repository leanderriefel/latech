//! Native equivalents of a few macros that dominate drawing-heavy documents.
//!
//! PGF reads every number through a character-by-character expression parser
//! and every option through a chain of small list macros. Both run as ordinary
//! TeX, at some hundred macro calls per number. When the command loop reaches
//! one of these entry points, the engine can compute the same final state
//! directly.
//!
//! The rules that keep this invisible:
//!
//! * An entry point is recognized by the content of its definition and of every
//!   macro its supported path can reach, never by name alone. A different
//!   package version or a local redefinition runs as ordinary TeX.
//! * Nothing is changed until the whole input is known to be supported. Any
//!   other input runs the original definition from its first token.
//! * Tracing, `\globaldefs`, a pending `\afterassignment`, and alignment
//!   scanning can observe the intermediate steps, so they disable all of this.

use super::{
    BodyItem, CatCode, CompileError, InputFrame, Key, Macro, MacroArguments, Meaning, Origin,
    Primitive, TexEngine, TexToken, TexTokenKind, TraceLevel,
    dimensions::{self, RegisterKind},
    parameters,
};
use std::collections::HashSet;
use std::fmt::Write;
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Intrinsic {
    MathParse,
    KeyList,
    KeyItem,
    NextChar,
    ChangeCase,
}

const ENTRY_POINTS: [(&str, Intrinsic); 6] = [
    ("pgfmathparse", Intrinsic::MathParse),
    ("pgfkeys@parse", Intrinsic::KeyList),
    ("pgfkeys@@normal", Intrinsic::KeyItem),
    ("@ifnextchar", Intrinsic::NextChar),
    ("kernel@ifnextchar", Intrinsic::NextChar),
    ("__text_change_case:nnnn", Intrinsic::ChangeCase),
];

/// The interned entry points among the names seen so far.
struct EntryPoints {
    ids: [u32; ENTRY_POINTS.len()],
    names_seen: usize,
}

impl Default for EntryPoints {
    fn default() -> Self {
        Self {
            ids: [u32::MAX; ENTRY_POINTS.len()],
            names_seen: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    entries: EntryPoints,
    math: Library,
    font: Library,
    key_list: Library,
    keys: Library,
    next_char: Library,
    change_case: Library,
    exclusions: Exclusions,
    no_tokens: Rc<[TexTokenKind]>,
}

/// The definitions an entry point relies on, and whether they are the known ones.
#[derive(Default)]
struct Library {
    pins: Vec<(Key, Option<Meaning>)>,
    known: bool,
    /// A changed definition that made a known library unknown.
    rejected: Option<(Key, Option<Meaning>)>,
    attempts: u8,
}

/// Whether any word was ever excluded from case changes, by names seen so far.
#[derive(Default)]
struct Exclusions {
    names_seen: usize,
    found: bool,
}

/// Local redefinitions can alternate. Stop checking when they never settle.
const MAX_ATTEMPTS: u8 = 64;

struct Source {
    fingerprint: u64,
    roots: &'static [&'static str],
    /// Names reached from the roots whose meaning either varies during use, is
    /// checked separately, or belongs to a branch that is never taken natively.
    open: &'static [&'static str],
}

const MATH: Source = Source {
    fingerprint: 0xb02b_552f_901e_30d2,
    roots: &[
        "pgfmathparse",
        "pgfmathneg@",
        "pgfkeysvalueof",
        "pgfmath@operation@neg@precedence",
        "pgfmath@operation@neg@arity",
        "pgfmath@operator@@",
        "pgfmath@operation@@@precedence",
        "pgfmath@operation@@@postfix",
        "pgfmath@token@specials@@",
        "pgfmath@token@numeric@.",
        "pgfmath@token@numeric@0",
        "pgfmath@token@numeric@1",
        "pgfmath@token@numeric@2",
        "pgfmath@token@numeric@3",
        "pgfmath@token@numeric@4",
        "pgfmath@token@numeric@5",
        "pgfmath@token@numeric@6",
        "pgfmath@token@numeric@7",
        "pgfmath@token@numeric@8",
        "pgfmath@token@numeric@9",
        "pgfmath@token@unit@pt",
        "pgfmath@token@unit@cm",
        "pgfmath@token@unit@mm",
        "pgfmath@token@unit@in",
        "pgfmath@token@unit@bp",
        "pgfmath@token@unit@pc",
    ],
    open: &[
        "ifpgfmathfloat",
        "ifpgfmathmathunitsdeclared",
        "ifpgfmathunitsdeclared",
        "ifpgfmath@dimen@",
        "ifpgfmath@octalparsing",
        "ifpgfmath@quickparse",
        "pgfmath@@function",
        "pgfmath@@operand",
        "pgfmath@@operator",
        "pgfmath@base",
        "pgfmath@bgroup@strip@last",
        "pgfmath@bgroup@stripped",
        "pgfmath@bgroup@test",
        "pgfmath@calc@depthof",
        "pgfmath@calc@heightof",
        "pgfmath@calc@maxof",
        "pgfmath@calc@minof",
        "pgfmath@calc@ratio",
        "pgfmath@calc@real",
        "pgfmath@calc@widthof",
        "pgfmath@char@quote",
        "pgfmath@count",
        "pgfmath@dimen",
        "pgfmath@error",
        "pgfmath@expression",
        "pgfmath@function",
        "pgfmath@next",
        "pgfmath@number",
        "pgfmath@operand@a",
        "pgfmath@operand@b",
        "pgfmath@operator",
        "pgfmath@parse@base",
        "pgfmath@parse@dimexpr",
        "pgfmath@parse@exponent",
        "pgfmath@parse@function",
        "pgfmath@parse@muexpr",
        "pgfmath@parse@next",
        "pgfmath@parse@numexpr",
        "pgfmath@qparse@operand",
        "pgfmath@selectfont",
        "pgfmath@stack@operand",
        "pgfmath@stack@operand@top",
        "pgfmath@stack@operation",
        "pgfmath@stack@operation@last",
        "pgfmath@stack@operation@top",
        "pgfmath@stack@top",
        "pgfmath@temp",
        "pgfmath@token",
        "pgfmath@token@let",
        "pgfmath@token@next",
        "pgfmath@x",
        "pgfmathbasetobase",
        "pgfmathfloatparsenumber",
        "pgfmathpostparse",
        "pgfmathresult",
        // Only `\protect` is redefined for the expansion, and it is not supported.
        "protect",
        "restore@protect",
        "@@protect",
        "@unexpandable@protect",
        "depthof",
        "heightof",
        "maxof",
        "minof",
        "ratio",
        "real",
        "widthof",
    ],
};

const KEYS: Source = Source {
    fingerprint: 0xb2df_0807_eaa3_9aae,
    roots: &["pgfkeys@@normal", "pgfkeys@case@three@handleall"],
    open: &[
        "pgfkeys@parse",
        "ifpgfkeysaddeddefaultpath",
        "pgf@marshal",
        "pgfeov",
        "pgfkeys@case@three",
        "pgfkeys@code",
        "pgfkeys@pathtoks",
        "pgfkeys@possibleslash",
        "pgfkeys@possiblespace",
        "pgfkeys@stop",
        "pgfkeys@temp",
        "pgfkeys@temptoks",
        "pgfkeyscurrentkey",
        "pgfkeyscurrentkeyRAW",
        "pgfkeyscurrentname",
        "pgfkeyscurrentvalue",
        "pgfkeysdefaultpath",
    ],
};

const KEY_LIST: Source = Source {
    fingerprint: 0xe56c_c854_5daf_329d,
    roots: &["pgfkeys@parse"],
    open: &[
        "ifpgfkeys@syntax@handlers",
        "pgfkeys@@normal",
        "pgfkeys@possiblerelax",
        "pgfkeys@syntax@handlers",
    ],
};

/// The font a drawing's `em` refers to. PGF reselects it before each number.
const FONT: Source = Source {
    fingerprint: 0x0cd1_e4ca_8354_9d6c,
    roots: &["pgfmath@selectfont", "selectfont "],
    open: &[
        "@forced@seriesfalse",
        "UseHook",
        "baselinestretch",
        "delayed@f@adjustment",
        "delayed@merge@font@series",
        "delayed@merge@font@shape",
        "enc@update",
        "f@baselineskip",
        "f@encoding",
        "f@family",
        "f@linespread",
        "f@series",
        "f@series@saved",
        "f@shape",
        "f@shape@saved",
        "f@size",
        "font@name",
        "maybe@load@fontshape",
        "merge@font@series",
        "merge@font@series@without@substitution",
        "merge@font@shape",
        "merge@font@shape@without@substitution",
        "pickup@font",
        "protect",
        "set@fontsize",
        "size@update",
    ],
};

const NEXT_CHAR: Source = Source {
    fingerprint: 0x1a89_1011_3d7b_e6b6,
    roots: &["@ifnextchar"],
    open: &[
        "@let@token",
        "reserved@a",
        "reserved@b",
        "reserved@c",
        "reserved@d",
    ],
};

/// expl3's case changer, as `\MakeUppercase` in running heads calls it. Only its
/// path for ASCII text is taken natively.
const CHANGE_CASE: Source = Source {
    fingerprint: 0xb327_cecc_a8a2_0fc4,
    roots: &[
        "__text_change_case:nnnn",
        "__text_change_case_custom_upper:nnnn",
        "__text_change_case_custom_lower:nnnn",
        "__text_change_case_codepoint_upper:nnnn",
        "__text_change_case_codepoint_lower:nnnn",
        "__text_change_case_letterlike_upper:nnnN",
        "__text_change_case_letterlike_lower:nnnN",
        "__text_change_case_next_upper:nnn",
        "__text_change_case_next_lower:nnn",
    ],
    open: &[
        "l_text_expand_exclude_tl",
        "l_text_case_exclude_arg_tl",
        "l_text_math_arg_tl",
        "l_text_accents_tl",
        "l_text_letterlike_tl",
        "(",
        ")",
        "UTFviii@two@octets",
        "UTFviii@three@octets",
        "UTFviii@four@octets",
        "active@prefix",
        "@x@protect",
        "x@protect",
        "protect",
        "text_case_switch:nnnn",
        "msg_expandable_error:nnn",
        "msg_expandable_error:nnnnnn",
        "ensuremath",
        "fmtname",
        "@protected@testopt",
        "@current@cmd",
        "@changed@cmd",
    ],
};

/// FNV-1a. The input is a fixed set of macro texts, not data to defend against.
struct Fingerprint(u64);

impl Fingerprint {
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        // Separate adjacent fields.
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// Bounds for inputs that are worth recognizing. Anything longer is not a number.
const MAX_EXPRESSION_TOKENS: usize = 48;
const MAX_EXPRESSION_NESTING: usize = 8;

enum Parsed {
    /// The digits are the result.
    Digits(std::ops::Range<usize>),
    Scaled {
        value: i64,
        units: bool,
        /// Whether the value depends on the selected font.
        relative: bool,
    },
}

impl TexEngine<'_> {
    /// Run an entry point natively. `false` leaves the input untouched.
    #[inline]
    pub(super) fn run_intrinsic(
        &mut self,
        name: u32,
        definition: &Rc<Macro>,
        args: &MacroArguments,
        call: Origin,
        trace: u32,
    ) -> Result<bool, CompileError> {
        if self.intrinsics.entries.names_seen != self.source_map.names.len() {
            self.find_entry_points();
        }
        let ids = &self.intrinsics.entries.ids;
        let Some(entry) = ids.iter().position(|&id| id == name) else {
            return Ok(false);
        };
        if !self.intrinsics_unobserved() {
            return Ok(false);
        }
        let origin = Origin {
            expansion: Some(trace),
            ..call
        };
        match ENTRY_POINTS[entry].1 {
            Intrinsic::MathParse => self.native_math_parse(definition, origin),
            Intrinsic::KeyList => self.native_key_list(definition, origin),
            Intrinsic::KeyItem => self.native_key_item(definition, args, origin),
            Intrinsic::NextChar => self.native_next_char(definition, args, origin),
            Intrinsic::ChangeCase => self.native_change_case(definition, args, origin),
        }
    }

    /// Names are only ever added, so each one is compared once.
    fn find_entry_points(&mut self) {
        let names = &self.source_map.names;
        let entries = &mut self.intrinsics.entries;
        if entries.names_seen == 0 {
            entries.ids =
                ENTRY_POINTS.map(|(name, _)| self.name_ids.get(name).copied().unwrap_or(u32::MAX));
        } else {
            for id in entries.names_seen..names.len() {
                let name = names[id].as_str();
                if let Some(at) = ENTRY_POINTS.iter().position(|&(entry, _)| entry == name) {
                    entries.ids[at] = id as u32;
                }
            }
        }
        entries.names_seen = names.len();
    }

    fn intrinsics_unobserved(&self) -> bool {
        self.lookahead.is_none()
            && !self.callbacks.assignment_pending()
            && self.command_trace == TraceLevel::Off
            && self.scanner_context.is_none()
            && self.effective_global(true)
            && !self.effective_global(false)
            && !self.alignment_active()
            && !self.alignment_display_waiting()
            && [
                parameters::TRACING_MACROS,
                parameters::TRACING_ASSIGNS,
                parameters::TRACING_GROUPS,
                parameters::TRACING_IFS,
                parameters::TRACING_RESTORES,
            ]
            .into_iter()
            .all(|index| self.count_value(index) <= 0)
    }

    fn library_known(
        &mut self,
        select: fn(&mut State) -> &mut Library,
        source: &Source,
        entry: &Rc<Macro>,
    ) -> bool {
        let mut library = std::mem::take(select(&mut self.intrinsics));
        let known = self.check_library(&mut library, source, entry);
        *select(&mut self.intrinsics) = library;
        known
    }

    fn check_library(&self, library: &mut Library, source: &Source, entry: &Rc<Macro>) -> bool {
        let differs = |(key, pinned): &(Key, Option<Meaning>)| {
            let now = self.bindings.get(key);
            match pinned {
                Some(pinned) => !pinned.same_equivalent(now),
                None => !matches!(now, None | Some(Meaning::Undefined)),
            }
        };
        // The first pin is the entry point itself.
        let changed = match library.pins.first() {
            Some((_, Some(Meaning::Macro(pinned)))) if Rc::ptr_eq(pinned, entry) => {
                match library.pins.iter().position(differs) {
                    None => return library.known,
                    Some(at) => at,
                }
            }
            _ => 0,
        };
        // A mode switch redefines the same names each time. Look at them first,
        // and do not study a rejected definition again.
        if library.known && changed > 1 {
            library.pins.swap(1, changed);
        }
        if library
            .rejected
            .as_ref()
            .is_some_and(|rejected| !differs(rejected))
            || library.attempts == MAX_ATTEMPTS
        {
            return false;
        }
        library.attempts += 1;
        let (fingerprint, pins) = self.fingerprint(source);
        let known = fingerprint == source.fingerprint
            && matches!(pins.first(), Some((_, Some(Meaning::Macro(root))))
                if Rc::ptr_eq(root, entry));
        if known || !library.known {
            library.pins = pins;
            library.known = known;
            library.rejected = None;
        } else {
            library.rejected = library
                .pins
                .get(changed.min(1))
                .map(|(key, _)| (*key, self.bindings.get(key).cloned()));
        }
        known
    }

    fn fingerprint(&self, source: &Source) -> (u64, Vec<(Key, Option<Meaning>)>) {
        let mut hash = Fingerprint(0xcbf2_9ce4_8422_2325);
        let mut pins = Vec::new();
        let mut seen = HashSet::new();
        let mut queue = Vec::new();
        for name in source.roots {
            match self.name_ids.get(*name) {
                Some(&id) => {
                    if seen.insert(id) {
                        queue.push(id);
                    }
                }
                None => return (0, Vec::new()),
            }
        }
        let mut next = 0;
        while let Some(&id) = queue.get(next) {
            next += 1;
            let name = self.name(id);
            hash.bytes(name.as_bytes());
            if source.open.contains(&name) {
                continue;
            }
            let key = Key::Control(id);
            let meaning = self.bindings.get(&key);
            pins.push((key, meaning.cloned()));
            match meaning {
                None | Some(Meaning::Undefined) => hash.bytes(b"undefined"),
                Some(Meaning::Macro(definition)) => {
                    self.fingerprint_macro(&mut hash, definition);
                    let mut reach = |kind: TexTokenKind| {
                        if let TexTokenKind::Control(id) = kind
                            && seen.insert(id)
                        {
                            queue.push(id);
                        }
                    };
                    definition.prefix.iter().copied().for_each(&mut reach);
                    for delimiter in &definition.delimiters {
                        delimiter.iter().copied().for_each(&mut reach);
                    }
                    // A name after a backquote is a character constant.
                    let mut quoted = false;
                    for item in definition.body.iter() {
                        let BodyItem::Token(token) = item else {
                            quoted = false;
                            continue;
                        };
                        if !quoted {
                            reach(token.kind);
                        }
                        quoted = token.kind == TexTokenKind::Character('`', CatCode::Other);
                    }
                }
                Some(Meaning::Primitive(primitive)) => {
                    hash.bytes(b"primitive");
                    let label = self.primitive_labels.iter().find(|(p, _)| p == primitive);
                    hash.bytes(label.map_or("", |(_, id)| self.name(*id)).as_bytes());
                }
                Some(Meaning::Token(kind)) => {
                    hash.bytes(b"token");
                    self.fingerprint_token(&mut hash, *kind);
                }
                // Register numbers depend on load order. The pin fixes the register.
                Some(Meaning::CountRegister(_)) => hash.bytes(b"count"),
                Some(Meaning::TokenRegister(_)) => hash.bytes(b"toks"),
                Some(Meaning::MeasurementRegister(kind, _)) => hash.bytes(kind.name().as_bytes()),
                Some(Meaning::MathCharacter(_)) => hash.bytes(b"mathchar"),
                Some(Meaning::CharacterCode(_)) => hash.bytes(b"char"),
                Some(Meaning::Font(_)) => hash.bytes(b"font"),
            }
        }
        (hash.0, pins)
    }

    fn fingerprint_macro(&self, hash: &mut Fingerprint, definition: &Macro) {
        let Macro {
            protected,
            outer,
            params,
            optional_default,
            prefix,
            delimiters,
            long,
            body,
            ..
        } = definition;
        hash.bytes(&[
            u8::from(*protected),
            u8::from(*outer),
            u8::from(*long),
            u8::from(optional_default.is_some()),
            *params,
        ]);
        for &kind in prefix.iter() {
            self.fingerprint_token(hash, kind);
        }
        for delimiter in delimiters {
            hash.bytes(b"parameter");
            for &kind in delimiter.iter() {
                self.fingerprint_token(hash, kind);
            }
        }
        hash.bytes(b"body");
        for item in body.iter() {
            match item {
                BodyItem::Token(token) => self.fingerprint_token(hash, token.kind),
                BodyItem::Parameter(index) => hash.bytes(&[b'#', *index]),
            }
        }
    }

    fn fingerprint_token(&self, hash: &mut Fingerprint, kind: TexTokenKind) {
        match kind {
            TexTokenKind::Control(id) => {
                hash.bytes(b"\\");
                hash.bytes(self.name(id).as_bytes());
            }
            TexTokenKind::Character(ch, code) => {
                hash.bytes(&u32::from(ch).to_le_bytes());
                hash.bytes(&[code as u8]);
            }
            TexTokenKind::Space => hash.bytes(b"space"),
            TexTokenKind::Active(ch) => {
                hash.bytes(b"active");
                hash.bytes(&u32::from(ch).to_le_bytes());
            }
            _ => hash.bytes(b"other"),
        }
    }

    fn named_meaning(&self, name: &str) -> Option<&Meaning> {
        let id = self.name_ids.get(name)?;
        self.bindings
            .get(&Key::Control(*id))
            .filter(|meaning| !matches!(meaning, Meaning::Undefined))
    }

    fn named_primitive(&self, name: &str, primitive: Primitive) -> bool {
        matches!(self.named_meaning(name), Some(&Meaning::Primitive(p)) if p == primitive)
    }

    /// The meaning `\def` or `\edef` gives a name for this parameterless text.
    fn plain_macro(&self, body: Vec<BodyItem>, origin: Origin) -> Meaning {
        Meaning::Macro(Rc::new(Macro {
            protected: false,
            outer: false,
            params: 0,
            parameter_chars: ['#'; 9],
            optional_default: None,
            prefix: Rc::clone(&self.intrinsics.no_tokens),
            delimiters: Vec::new(),
            long: false,
            used_parameters: 0,
            body: body.into(),
            definition: origin,
        }))
    }

    fn assign_named(
        &mut self,
        name: &str,
        meaning: Meaning,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let key = Key::Control(self.intern(name));
        self.assign_meaning(key, meaning, global, origin)
    }

    /// `\pgfmathparse{<expression>}` for a plain number or a signed dimension.
    fn native_math_parse(
        &mut self,
        definition: &Rc<Macro>,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let mut group = Vec::with_capacity(MAX_EXPRESSION_TOKENS);
        let Some(end) = self.group_ahead(&mut group) else {
            return Ok(false);
        };
        let mut tokens = Vec::with_capacity(MAX_EXPRESSION_TOKENS);
        if self
            .flatten(group.iter().copied().map(Some), 0, &mut tokens)
            .is_none()
        {
            return Ok(false);
        }
        let Some(parsed) = self.parse_expression(&tokens) else {
            return Ok(false);
        };
        let relative = matches!(parsed, Parsed::Scaled { relative: true, .. });
        if !self.named_primitive("ifpgfmathfloat", Primitive::Iffalse)
            || !self.named_primitive("pgfmathpostparse", Primitive::Relax)
            || !self.library_known(|state| &mut state.math, &MATH, definition)
        {
            return Ok(false);
        }
        if relative {
            let Some(Meaning::Macro(select)) = self.named_meaning("pgfmath@selectfont") else {
                return Ok(false);
            };
            let select = Rc::clone(select);
            if !self.library_known(|state| &mut state.font, &FONT, &select) {
                return Ok(false);
            }
        }
        self.skip_group_ahead(end);
        let (result, units) = match parsed {
            Parsed::Digits(range) => (
                tokens[range].iter().copied().map(BodyItem::Token).collect(),
                false,
            ),
            Parsed::Scaled { value, units, .. } => (
                dimensions::print_scaled(value)
                    .chars()
                    .map(|ch| {
                        BodyItem::Token(TexToken {
                            kind: TexTokenKind::Character(ch, CatCode::Other),
                            origin,
                        })
                    })
                    .collect(),
                units,
            ),
        };
        let flag = |set| {
            Meaning::Primitive(if set {
                Primitive::Iftrue
            } else {
                Primitive::Iffalse
            })
        };
        self.assign_named("ifpgfmathunitsdeclared", flag(units), true, origin)?;
        self.assign_named("ifpgfmathmathunitsdeclared", flag(false), true, origin)?;
        let result = self.plain_macro(result, origin);
        self.assign_named("pgfmathresult", result, false, origin)?;
        let ignore = self.intern("ignorespaces");
        self.push_replay(
            vec![TexToken {
                kind: TexTokenKind::Control(ignore),
                origin,
            }],
            false,
            origin,
        )?;
        Ok(true)
    }

    /// The quad of the font `\selectfont` would select, when it only has to look
    /// that font up.
    fn selected_quad(&self) -> Option<i64> {
        let text = |name: &str| match self.named_meaning(name) {
            Some(Meaning::Macro(definition)) if definition.params == 0 => Some(definition),
            _ => None,
        };
        let kinds = |name: &str| {
            let definition = text(name)?;
            let kinds = definition.body.iter().map(|item| match item {
                BodyItem::Token(token) => Some(token.kind),
                BodyItem::Parameter(_) => None,
            });
            Some((definition.long, kinds.collect::<Option<Vec<_>>>()?))
        };
        // The hook lists its code as macros, which are empty without any.
        let idle = |body: &[BodyItem]| {
            body.iter().all(|item| match item {
                BodyItem::Token(TexToken {
                    kind: TexTokenKind::Control(id),
                    ..
                }) => match self.bindings.get(&Key::Control(*id)) {
                    Some(Meaning::Macro(code)) => plain(code) && code.body.is_empty(),
                    _ => false,
                },
                _ => false,
            })
        };
        let hook = match self.named_meaning("__hook selectfont") {
            Some(Meaning::Macro(hook)) => plain(hook) && idle(&hook.body),
            Some(_) => false,
            None => true,
        };
        if !hook
            || !self.named_primitive("protect", Primitive::Relax)
            || kinds("f@linespread")? != kinds("baselinestretch")?
            || !kinds("delayed@f@adjustment")?.1.is_empty()
        {
            return None;
        }
        let mut tokens = Vec::with_capacity(32);
        for (index, part) in ["f@encoding", "f@family", "f@series", "f@shape", "f@size"]
            .into_iter()
            .enumerate()
        {
            if index != 0 {
                tokens.push(TexToken {
                    kind: TexTokenKind::Character('/', CatCode::Other),
                    origin: self.source_map.main_origin(),
                });
            }
            self.flatten_name(text(part)?.tokens(), 0, &mut tokens)?;
        }
        let mut name = String::with_capacity(32);
        push_name(&mut name, &tokens)?;
        let Some(&Meaning::Font(font)) = self.named_meaning(&name) else {
            return None;
        };
        // Selecting also records the name globally. It must already be current.
        let current = kinds("font@name")?.1;
        let [TexTokenKind::Control(id)] = *current else {
            return None;
        };
        (self.name(id) == name).then(|| self.font_quad(font))
    }

    /// Copy the braced group that starts the current frame, without reading it.
    /// Returns the frame position after its closing brace.
    fn group_ahead<'b>(&'b self, out: &mut Vec<TexToken>) -> Option<usize> {
        // `Some(true)` ends the group. `None` gives up.
        let mut depth = 0_usize;
        let mut take = |token: TexToken, own: bool| -> Option<bool> {
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => {
                    depth += 1;
                    if depth == 1 {
                        return own.then_some(false);
                    }
                }
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return own.then_some(true);
                    }
                }
                _ if depth == 0 => return None,
                _ => {}
            }
            (out.len() < MAX_EXPRESSION_TOKENS).then(|| out.push(token))?;
            Some(false)
        };
        let mut body =
            |items: &[BodyItem], index: u32, args: &dyn Fn(u8) -> Option<&'b [TexToken]>| {
                for (at, item) in items.iter().enumerate().skip(index as usize) {
                    match item {
                        BodyItem::Token(token) => {
                            if take(*token, true)? {
                                return Some(at + 1);
                            }
                        }
                        BodyItem::Parameter(index) => {
                            for &token in args(*index)? {
                                take(token, false)?;
                            }
                        }
                    }
                }
                None
            };
        match self.frames.last()? {
            InputFrame::Body {
                definition,
                index,
                args,
                ..
            } => body(&definition.body, *index, &|p| {
                args.get(usize::from(p))?.as_deref()
            }),
            InputFrame::BodyMany {
                definition,
                index,
                args,
                ..
            } => body(&definition.body, *index, &|p| {
                args.get(usize::from(p)).map(|arg| &**arg)
            }),
            InputFrame::Argument { tokens, index, .. }
            | InputFrame::TokenList { tokens, index, .. }
            | InputFrame::BackedList { tokens, index }
            | InputFrame::Replay {
                tokens,
                index,
                frozen: false,
            } => {
                for (at, &token) in tokens.iter().enumerate().skip(*index) {
                    if take(token, true)? {
                        return Some(at + 1);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn skip_group_ahead(&mut self, end: usize) {
        match self.frames.last_mut() {
            Some(InputFrame::Body { index, .. } | InputFrame::BodyMany { index, .. }) => {
                *index = end as u32;
            }
            Some(
                InputFrame::Argument { index, .. }
                | InputFrame::TokenList { index, .. }
                | InputFrame::BackedList { index, .. }
                | InputFrame::Replay { index, .. },
            ) => *index = end,
            _ => unreachable!("the group came from this frame"),
        }
    }

    /// Expand parameterless macros, key values and printed lengths into
    /// characters, spaces and length registers.
    fn flatten(
        &self,
        tokens: impl Iterator<Item = Option<TexToken>>,
        depth: usize,
        out: &mut Vec<TexToken>,
    ) -> Option<()> {
        if depth > MAX_EXPRESSION_NESTING {
            return None;
        }
        let mut tokens = tokens;
        while let Some(token) = tokens.next() {
            let token = token?;
            match token.kind {
                TexTokenKind::Space
                | TexTokenKind::Character(_, CatCode::Letter | CatCode::Other) => {}
                TexTokenKind::Control(id) => match self.bindings.get(&Key::Control(id))? {
                    Meaning::MeasurementRegister(RegisterKind::Dimen | RegisterKind::Skip, _) => {}
                    Meaning::Macro(definition) if plain(definition) => {
                        self.flatten(definition.tokens(), depth + 1, out)?;
                        continue;
                    }
                    Meaning::Macro(_) if self.name(id) == "pgfkeysvalueof" => {
                        let mut name = String::from("pgfk@");
                        let mut key = Vec::with_capacity(32);
                        let opening = tokens.next()??.kind;
                        if !matches!(opening, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                            return None;
                        }
                        loop {
                            let token = tokens.next()??;
                            match token.kind {
                                TexTokenKind::Character(_, CatCode::EndGroup) => break,
                                TexTokenKind::Control(_) => {
                                    self.flatten_name([Some(token)].into_iter(), depth, &mut key)?;
                                }
                                _ => key.push(token),
                            }
                        }
                        push_name(&mut name, &key)?;
                        match self.named_meaning(&name)? {
                            Meaning::Macro(value) if plain(value) => {
                                self.flatten(value.tokens(), depth + 1, out)?;
                            }
                            _ => return None,
                        }
                        continue;
                    }
                    Meaning::Primitive(Primitive::The) => {
                        let TexTokenKind::Control(register) = tokens.next()??.kind else {
                            return None;
                        };
                        let Some(&Meaning::MeasurementRegister(RegisterKind::Dimen, index)) =
                            self.bindings.get(&Key::Control(register))
                        else {
                            return None;
                        };
                        let width = self.measurement_value(RegisterKind::Dimen, index).width;
                        let printed = dimensions::print_scaled(width);
                        out.extend(printed.chars().chain("pt".chars()).map(|ch| TexToken {
                            kind: TexTokenKind::Character(ch, CatCode::Other),
                            origin: token.origin,
                        }));
                        continue;
                    }
                    _ => return None,
                },
                _ => return None,
            }
            if out.len() >= MAX_EXPRESSION_TOKENS {
                return None;
            }
            out.push(token);
        }
        Some(())
    }

    fn parse_expression(&self, tokens: &[TexToken]) -> Option<Parsed> {
        let digit = |token: &TexToken| match token.kind {
            TexTokenKind::Character(ch @ ('0'..='9' | '.'), CatCode::Other) => Some(ch),
            _ => None,
        };
        // PGF returns a run of digits and points as written.
        if tokens.iter().all(|token| digit(token).is_some()) {
            return Some(Parsed::Digits(0..tokens.len()));
        }
        let space = |token: &TexToken| token.kind == TexTokenKind::Space;
        let mut start = tokens.iter().take_while(|token| space(token)).count();
        let end = tokens.len() - tokens.iter().rev().take_while(|token| space(token)).count();
        if start >= end {
            return None;
        }
        let mut negative = false;
        if let TexTokenKind::Character(sign @ ('+' | '-'), CatCode::Other) = tokens[start].kind {
            negative = sign == '-';
            start += 1;
        }
        let digits = tokens[start..end].iter().map_while(digit).count();
        let number = &tokens[start..start + digits];
        let rest = &tokens[start + digits..end];
        let points = number
            .iter()
            .filter(|token| digit(token) == Some('.'))
            .count();
        if points > 1 || (digits > 0 && digits == points) {
            return None;
        }
        // Without a unit, a leading zero makes an integer octal.
        let coefficient = || {
            let mut chars = number.iter().filter_map(digit);
            let mut integer = 0_i64;
            for ch in chars.by_ref().take_while(|&ch| ch != '.') {
                integer = integer * 10 + i64::from(ch as u8 - b'0');
                if integer > 16_383 {
                    return None;
                }
            }
            let fraction = chars.map(|ch| ch as u8 - b'0').collect::<Vec<_>>();
            Some(integer * dimensions::UNITY + dimensions::decimal_fraction(&fraction))
        };
        let mut relative = false;
        let (value, units) = match *rest {
            [] => {
                if digits == 0 || (digits > 1 && points == 0 && digit(&number[0]) == Some('0')) {
                    return None;
                }
                if !negative {
                    return Some(Parsed::Digits(start..start + digits));
                }
                (coefficient()?, false)
            }
            [
                TexToken {
                    kind: TexTokenKind::Character(first, _),
                    ..
                },
                TexToken {
                    kind: TexTokenKind::Character(second, _),
                    ..
                },
            ] if digits > 0 => {
                relative = first == 'e';
                let (numerator, denominator) = match (first, second) {
                    ('e', 'm') => (self.selected_quad()?, dimensions::UNITY),
                    ('p', 't') => (1, 1),
                    ('c', 'm') => (7227, 254),
                    ('m', 'm') => (7227, 2540),
                    ('i', 'n') => (7227, 100),
                    ('b', 'p') => (7227, 7200),
                    ('p', 'c') => (12, 1),
                    _ => return None,
                };
                (coefficient()?.checked_mul(numerator)? / denominator, true)
            }
            [
                TexToken {
                    kind: TexTokenKind::Control(id),
                    ..
                },
            ] => {
                let Some(&Meaning::MeasurementRegister(kind, index)) =
                    self.bindings.get(&Key::Control(id))
                else {
                    return None;
                };
                let width = self.measurement_value(kind, index).width;
                let value = if digits == 0 {
                    width
                } else {
                    coefficient()?.checked_mul(width)? / dimensions::UNITY
                };
                (value, true)
            }
            _ => return None,
        };
        // Negation parses the printed value again, which must also be in range.
        if value.abs() > dimensions::MAX_DIMENSION {
            return None;
        }
        Some(Parsed::Scaled {
            value: if negative { -value } else { value },
            units,
            relative,
        })
    }

    /// `\pgfkeys@parse`: finish the list, or read one item and run it.
    fn native_key_list(
        &mut self,
        definition: &Rc<Macro>,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        if !self.named_primitive("ifpgfkeys@syntax@handlers", Primitive::Iffalse)
            || !self.library_known(|state| &mut state.key_list, &KEY_LIST, definition)
        {
            return Ok(false);
        }
        let (Some(&item), Some(&stop)) = (
            self.name_ids.get("pgfkeys@@normal"),
            self.name_ids.get("pgfkeys@mainstop"),
        ) else {
            return Ok(false);
        };
        let item = Key::Control(item);
        let Some(Meaning::Macro(read)) = self.bindings.get(&item) else {
            return Ok(false);
        };
        let read = Rc::clone(read);
        // Like `\futurelet`, look at the next token and put it back.
        let Some(token) = self.next_raw()? else {
            return Ok(false);
        };
        let plain = !self.raw_noexpand && !self.raw_frozen;
        let ends = token.kind == TexTokenKind::Control(stop);
        let next = self.current_raw_meaning(token.kind);
        if !plain || (!ends && next.same_equivalent(self.bindings.get(&Key::Control(stop)))) {
            self.back_input(token)?;
            return Ok(false);
        }
        self.assign_named("pgfkeys@possiblerelax", next, false, origin)?;
        if !ends {
            self.back_input(token)?;
            self.expand(item, origin, read, true)?;
        }
        Ok(true)
    }

    /// `\pgfkeys@@normal<key>=<value>,` up to the point where the key's own code
    /// takes over.
    fn native_key_item(
        &mut self,
        definition: &Rc<Macro>,
        args: &MacroArguments,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let MacroArguments::Inline([Some(item), None]) = args else {
            return Ok(false);
        };
        if !self.library_known(|state| &mut state.keys, &KEYS, definition) {
            return Ok(false);
        }
        let Some(&missing) = self.name_ids.get("pgfkeysnovalue") else {
            return Ok(false);
        };
        let missing = [TexToken {
            kind: TexTokenKind::Control(missing),
            origin,
        }];
        let (key_text, value_text) = match split_at_equals(item) {
            Some((key, rest)) => (key, split_at_equals(rest).map_or(rest, |(value, _)| value)),
            None => (&**item, &missing[..]),
        };
        let (key_text, value_text) = (unbraced(key_text), unbraced(value_text));
        let Some(plan) = self.plan_key(key_text, value_text, origin) else {
            return Ok(false);
        };
        let register = |engine: &Self, name| match engine.named_meaning(name) {
            Some(&Meaning::TokenRegister(index)) => Some(index),
            _ => None,
        };
        let (Some(scratch), Some(path_register)) = (
            register(self, "pgfkeys@temptoks"),
            register(self, "pgfkeys@pathtoks"),
        ) else {
            return Ok(false);
        };
        let first = |engine: &Self, tokens: &[TexToken]| match tokens.first() {
            Some(token) => engine.meaning_of(token.kind),
            None => engine
                .named_meaning("pgfkeys@stop")
                .cloned()
                .unwrap_or(Meaning::Undefined),
        };
        let body = |tokens: &[TexToken]| {
            tokens
                .iter()
                .copied()
                .map(BodyItem::Token)
                .collect::<Vec<_>>()
        };
        let slash = self.meaning_of(plan.typed[0].kind);
        let raw = self.plain_macro(body(&plan.typed), origin);
        let key = match &plan.key {
            Some(key) => self.plain_macro(body(key), origin),
            None => raw.clone(),
        };
        let space = first(self, value_text);
        let absolute = plan.key.is_none();
        self.assign_named("pgfkeys@possibleslash", slash, false, origin)?;
        self.assign_named(
            "ifpgfkeysaddeddefaultpath",
            Meaning::Primitive(if absolute {
                Primitive::Iffalse
            } else {
                Primitive::Iftrue
            }),
            false,
            origin,
        )?;
        self.assign_named("pgfkeyscurrentkeyRAW", raw, false, origin)?;
        self.assign_named("pgfkeyscurrentkey", key, false, origin)?;
        self.assign_named("pgfkeys@possiblespace", space, false, origin)?;
        self.assign_tok_value(scratch, plan.trimmed.into(), false, origin)?;
        self.assign_named("pgfkeyscurrentvalue", plan.value.clone(), false, origin)?;
        if let Some((path, name)) = plan.split {
            self.assign_tok_value(path_register, path.into(), false, origin)?;
            let empty = self.plain_macro(Vec::new(), origin);
            self.assign_named("pgfkeys@temp", empty, false, origin)?;
            let name = self.plain_macro(body(&name), origin);
            self.assign_named("pgfkeyscurrentname", name, false, origin)?;
        }
        let control = |id| TexToken {
            kind: TexTokenKind::Control(id),
            origin,
        };
        let mut rest = Vec::new();
        match plan.action {
            KeyAction::Store(id) => {
                self.assign_meaning(Key::Control(id), plan.value, false, origin)?;
            }
            KeyAction::Recall(id) => rest.push(control(id)),
            KeyAction::Call(code) => {
                self.assign_named("pgfkeys@code", code, false, origin)?;
                let code = self.intern("pgfkeys@code");
                let end = self.intern("pgfeov");
                let Meaning::Macro(value) = &plan.value else {
                    unreachable!("planned value is a macro");
                };
                rest.reserve(value.body.len() + 3);
                rest.push(control(code));
                rest.extend(value.body.iter().filter_map(|item| match item {
                    BodyItem::Token(token) => Some(*token),
                    BodyItem::Parameter(_) => None,
                }));
                rest.push(control(end));
            }
        }
        // The list continues once the key's code is done.
        rest.push(control(self.intern("pgfkeys@parse")));
        self.push_replay(rest, false, origin)?;
        Ok(true)
    }

    /// `\__text_change_case:nnnn{upper}{upper}{<language>}{<text>}` for ASCII text.
    fn native_change_case(
        &mut self,
        definition: &Rc<Macro>,
        args: &MacroArguments,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let MacroArguments::Many(args) = args else {
            return Ok(false);
        };
        let [case, rest, language, text] = &**args else {
            return Ok(false);
        };
        let word = |tokens: &[TexToken]| {
            let mut word = String::with_capacity(8);
            push_name(&mut word, tokens)?;
            word.bytes()
                .all(|byte| byte.is_ascii_alphabetic())
                .then_some(word)
        };
        let (Some(case), Some(rest), Some(language)) = (word(case), word(rest), word(language))
        else {
            return Ok(false);
        };
        if case != rest
            || !matches!(case.as_str(), "upper" | "lower")
            || self.integer_parameters[0] != i64::from(b'\\')
            || self.excluded_words()
            || !self.library_known(|state| &mut state.change_case, &CHANGE_CASE, definition)
        {
            return Ok(false);
        }
        // Languages with rules of their own define one of these.
        let special = [
            format!("__text_change_case_{case}_{language}:nnnnn"),
            format!("__text_change_case_{case}_{language}-x-:nnnnn"),
            format!("__text_change_case_boundary_{case}_{language}:Nnnnw"),
            format!("l__text_{case}case_special_{language}-x-_tl"),
        ];
        if special
            .iter()
            .any(|name| self.named_meaning(name).is_some())
        {
            return Ok(false);
        }
        let mut output = Vec::with_capacity(text.len());
        let mut name = String::with_capacity(48);
        let mut mapped = |characters: &[char]| {
            ["", &language].into_iter().any(|language| {
                name.clear();
                let _ = write!(name, "l__text_{case}case_");
                name.extend(characters);
                if !language.is_empty() {
                    let _ = write!(name, "_{language}");
                }
                name.push_str("_tl");
                self.named_meaning(&name).is_some()
            })
        };
        // Whether each ASCII character was checked for a mapping of its own.
        let mut checked = 0_u128;
        let mut rest = &**text;
        while let [token, tail @ ..] = rest {
            let mut token = *token;
            rest = tail;
            match &mut token.kind {
                TexTokenKind::Space => {}
                TexTokenKind::Character(ch, CatCode::Letter | CatCode::Other)
                    if ch.is_ascii() && !ch.is_ascii_control() =>
                {
                    let bit = 1 << (*ch as u32);
                    if checked & bit == 0 {
                        if mapped(&[*ch]) {
                            return Ok(false);
                        }
                        checked |= bit;
                    }
                    *ch = if case == "upper" {
                        ch.to_ascii_uppercase()
                    } else {
                        ch.to_ascii_lowercase()
                    };
                }
                TexTokenKind::Control(id) if self.unchanged_by_case(*id, &case) => {}
                TexTokenKind::Active(lead) if self.protected_active(*lead) => {
                    let lead = *lead;
                    let length = match lead {
                        '~' => 1,
                        '\u{c2}'..='\u{c5}' => 2,
                        '\u{e2}' => 3,
                        _ => return Ok(false),
                    };
                    let mut bytes = [lead; 3];
                    let Some((more, tail)) = tail.split_at_checked(length - 1) else {
                        return Ok(false);
                    };
                    for (byte, token) in bytes[1..].iter_mut().zip(more) {
                        match token.kind {
                            TexTokenKind::Active(ch @ '\u{80}'..='\u{bf}')
                                if self.protected_active(ch) =>
                            {
                                *byte = ch;
                            }
                            _ => return Ok(false),
                        }
                    }
                    let bytes = &bytes[..length];
                    let Some(changed) = change_utf8_case(bytes, case == "upper") else {
                        return Ok(false);
                    };
                    if mapped(bytes) {
                        return Ok(false);
                    }
                    let originals = std::iter::once(&token).chain(more);
                    output.extend(originals.zip(changed).map(|(token, byte)| TexToken {
                        kind: TexTokenKind::Active(byte),
                        ..*token
                    }));
                    rest = tail;
                    continue;
                }
                _ => return Ok(false),
            }
            output.push(token);
        }
        self.push_replay(output, false, origin)?;
        Ok(true)
    }

    /// expl3 keeps an active character in place when it is a protected macro.
    fn protected_active(&self, ch: char) -> bool {
        matches!(self.bindings.get(&Key::Active(ch)),
            Some(Meaning::Macro(definition)) if definition.protected)
    }

    fn excluded_words(&mut self) -> bool {
        let names = &self.source_map.names;
        let seen = &mut self.intrinsics.exclusions;
        if !seen.found {
            seen.found = (seen.names_seen..names.len()).any(|id| {
                let name = &names[id];
                name.starts_with("l__text_uppercase_exclude_")
                    || name.starts_with("l__text_lowercase_exclude_")
            });
            seen.names_seen = names.len();
        }
        seen.found
    }

    /// Whether a control token passes through a case change as it is. This only
    /// recognizes the control space, which numbered headings use.
    fn unchanged_by_case(&self, id: u32, case: &str) -> bool {
        self.name(id) == " "
            && matches!(
                self.bindings.get(&Key::Control(id)),
                Some(Meaning::Primitive(Primitive::ExplicitSpace))
            )
            && [
                "l__text_expand_\\ _tl".to_owned(),
                "l__text_case_\\ _tl".to_owned(),
                format!("c__text_{case}case_\\ _tl"),
            ]
            .iter()
            .all(|name| self.named_meaning(name).is_none())
            && [
                "l_text_math_delims_tl",
                "l_text_math_arg_tl",
                "l_text_expand_exclude_tl",
                "l_text_case_exclude_arg_tl",
                "l_text_accents_tl",
                "l_text_letterlike_tl",
            ]
            .into_iter()
            .all(|list| match self.named_meaning(list) {
                Some(Meaning::Macro(list)) => list.body.iter().all(|item| {
                    matches!(item, BodyItem::Token(token)
                    if token.kind != TexTokenKind::Control(id)
                        && !matches!(
                            self.meaning_of(token.kind),
                            Meaning::Primitive(Primitive::ExplicitSpace)
                        ))
                }),
                _ => false,
            })
    }

    /// `\@ifnextchar<token>{<yes>}{<no>}` before a token that is no macro.
    fn native_next_char(
        &mut self,
        definition: &Rc<Macro>,
        args: &MacroArguments,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let MacroArguments::Many(args) = args else {
            return Ok(false);
        };
        let [wanted, yes, no] = &**args else {
            return Ok(false);
        };
        let [
            TexToken {
                kind: wanted @ TexTokenKind::Character(..),
                ..
            },
        ] = **wanted
        else {
            return Ok(false);
        };
        if !self.library_known(|state| &mut state.next_char, &NEXT_CHAR, definition) {
            return Ok(false);
        }
        let (Some(yes_body), Some(no_body)) = (self.copied_body(yes), self.copied_body(no)) else {
            return Ok(false);
        };
        let mut space = None;
        let token = loop {
            let Some(token) = self.next_raw()? else {
                break None;
            };
            if token.kind != TexTokenKind::Space || self.raw_noexpand || self.raw_frozen {
                break Some(token);
            }
            space = Some(token);
        };
        let supported = token.filter(|_| !self.raw_noexpand && !self.raw_frozen);
        let next = supported.map(|token| self.current_raw_meaning(token.kind));
        let Some((token, next)) = supported
            .zip(next)
            .filter(|(_, next)| !matches!(next, Meaning::Token(TexTokenKind::Space)))
        else {
            // One space acts like the several that were read.
            let read = [space, token].into_iter().flatten().collect::<Vec<_>>();
            if !read.is_empty() {
                self.back_list(read, origin)?;
            }
            return Ok(false);
        };
        let found = matches!(next, Meaning::Token(kind) if kind == wanted);
        let Some(Meaning::Macro(test)) = self.named_meaning("@ifnch") else {
            unreachable!("the library pins this macro");
        };
        let test = Rc::clone(test);
        let ids =
            ["@ifnch", "reserved@a", "reserved@b", "reserved@c"].map(|name| self.intern(name));
        // Keep the locations and expansion notes of the original steps.
        let within = |body: &Macro, trace, id| {
            let token = body.body.iter().rev().find_map(|item| match item {
                BodyItem::Token(token) if token.kind == TexTokenKind::Control(id) => Some(token),
                _ => None,
            });
            Origin {
                expansion: Some(trace),
                ..token.expect("the pinned body names this macro").origin
            }
        };
        let trace = origin.expansion.expect("a macro call has a trace");
        let [test_id, yes_id, no_id, run_id] = ids;
        let yes = self.plain_macro(yes_body, within(definition, trace, yes_id));
        let no = self.plain_macro(no_body, within(definition, trace, no_id));
        self.assign_named("reserved@d", Meaning::Token(wanted), false, origin)?;
        self.assign_meaning(Key::Control(yes_id), yes.clone(), false, origin)?;
        self.assign_meaning(Key::Control(no_id), no.clone(), false, origin)?;
        self.assign_named("@let@token", next, false, origin)?;
        let chosen = if found { yes } else { no };
        self.assign_meaning(Key::Control(run_id), chosen.clone(), false, origin)?;
        self.back_input(token)?;
        let Meaning::Macro(chosen) = chosen else {
            unreachable!("both branches are macros");
        };
        let call = within(definition, trace, test_id);
        let trace = self.macro_expansion_trace(call, test.definition, test_id)?;
        let call = within(&test, trace, run_id);
        let trace = self.macro_expansion_trace(call, chosen.definition, run_id)?;
        self.prepare_replay(origin)?;
        self.frames.push(InputFrame::Body {
            key: Key::Control(run_id),
            definition: chosen,
            index: 0,
            args: [None, None],
            trace,
        });
        Ok(true)
    }

    /// The body `\def` stores for an argument, unless it has parameter tokens.
    fn copied_body(&self, tokens: &[TexToken]) -> Option<Vec<BodyItem>> {
        tokens
            .iter()
            .map(|&token| match token.kind {
                TexTokenKind::Character(_, CatCode::Parameter) | TexTokenKind::Active(_) => None,
                TexTokenKind::Control(id) if self.bindings.parameter_alias(id).is_some() => None,
                _ => Some(BodyItem::Token(token)),
            })
            .collect()
    }

    fn meaning_of(&self, kind: TexTokenKind) -> Meaning {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            TexTokenKind::Font(id) => return Meaning::Font(id),
            kind => return Meaning::Token(kind),
        };
        self.bindings
            .get(&key)
            .cloned()
            .unwrap_or(Meaning::Undefined)
    }

    /// Work out everything a key assignment does, or `None` when any part of it
    /// needs the original macros. Reads state only.
    fn plan_key(&self, key: &[TexToken], value: &[TexToken], origin: Origin) -> Option<KeyPlan> {
        let mut typed = Vec::with_capacity(key.len());
        self.flatten_name(trimmed(key).iter().copied().map(Some), 0, &mut typed)?;
        let relative = typed.first()?.kind != TexTokenKind::Character('/', CatCode::Other);
        let full = if relative {
            let mut full = Vec::with_capacity(typed.len() + 32);
            let Some(Meaning::Macro(path)) = self.named_meaning("pgfkeysdefaultpath") else {
                return None;
            };
            self.flatten_name(path.tokens(), 0, &mut full)?;
            full.extend_from_slice(&typed);
            Some(full)
        } else {
            None
        };
        let current = full.as_deref().unwrap_or(&typed);
        let mut name = String::with_capacity(96);
        name.push_str("pgfk@");
        push_name(&mut name, current)?;
        let key_len = name.len();
        let lookup = |name: &mut String, suffix: &str| {
            name.truncate(key_len);
            name.push_str(suffix);
            self.named_meaning(name).cloned()
        };

        let trimmed = trimmed(value).to_vec();
        let only = |body: &[BodyItem], name: &str| {
            matches!(body, [BodyItem::Token(TexToken { kind: TexTokenKind::Control(id), .. })]
                if self.name(*id) == name)
        };
        let mut given = self.plain_macro(
            trimmed.iter().copied().map(BodyItem::Token).collect(),
            origin,
        );
        let missing = |value: &Meaning, name: &str| match value {
            Meaning::Macro(value) => Some(only(&value.body, name)),
            _ => None,
        };
        if missing(&given, "pgfkeysnovalue")?
            && let Some(default) = lookup(&mut name, "/.@def")
        {
            given = default;
        }
        let Meaning::Macro(text) = &given else {
            return None;
        };
        if text.params != 0
            || !text.prefix.is_empty()
            || text.protected
            || text.outer
            || only(&text.body, "pgfkeysvaluerequired")
        {
            return None;
        }
        // `\ifx` also compares the prefixes, so only an ordinary macro is "no value".
        let missing_value = !text.long && only(&text.body, "pgfkeysnovalue");

        let callable = |code: Meaning| matches!(code, Meaning::Macro(_)).then_some(code);
        let mut split = None;
        let action = if let Some(code) = lookup(&mut name, "/.@cmd") {
            KeyAction::Call(callable(code)?)
        } else if lookup(&mut name, "").is_some() {
            name.truncate(key_len);
            let id = *self.name_ids.get(name.as_str())?;
            if missing_value {
                KeyAction::Recall(id)
            } else {
                KeyAction::Store(id)
            }
        } else {
            let (Some(Meaning::Macro(three)), Some(Meaning::Macro(all))) = (
                self.named_meaning("pgfkeys@case@three"),
                self.named_meaning("pgfkeys@case@three@handleall"),
            ) else {
                return None;
            };
            if !Rc::ptr_eq(three, all) {
                return None;
            }
            let is_slash =
                |token: &TexToken| token.kind == TexTokenKind::Character('/', CatCode::Other);
            let at = current.iter().rposition(is_slash)?;
            let (path, last) = (&current[..at], &current[at + 1..]);
            if last.is_empty()
                || !is_slash(&current[0])
                || path
                    .windows(2)
                    .any(|pair| is_slash(&pair[0]) && is_slash(&pair[1]))
                || path.last().is_some_and(is_slash)
            {
                return None;
            }
            let mut handler = String::with_capacity(64);
            handler.push_str("pgfk@/handlers/");
            push_name(&mut handler, last)?;
            handler.push_str("/.@cmd");
            let code = match self.named_meaning(&handler) {
                Some(code) => code.clone(),
                None => {
                    handler.clear();
                    handler.push_str("pgfk@");
                    push_name(&mut handler, path)?;
                    handler.push_str("/.unknown/.@cmd");
                    match self.named_meaning(&handler) {
                        Some(code) => code.clone(),
                        None => self.named_meaning("pgfk@/handlers/.unknown/.@cmd")?.clone(),
                    }
                }
            };
            split = Some((path.to_vec(), last.to_vec()));
            KeyAction::Call(callable(code)?)
        };
        Some(KeyPlan {
            typed,
            key: full,
            trimmed,
            value: given,
            split,
            action,
        })
    }

    /// Like `flatten`, for text that becomes part of a control sequence name.
    fn flatten_name(
        &self,
        tokens: impl Iterator<Item = Option<TexToken>>,
        depth: usize,
        out: &mut Vec<TexToken>,
    ) -> Option<()> {
        for token in tokens {
            let token = token?;
            match token.kind {
                TexTokenKind::Space
                | TexTokenKind::Character(_, CatCode::Letter | CatCode::Other) => out.push(token),
                TexTokenKind::Control(id) if depth < MAX_EXPRESSION_NESTING => {
                    let Meaning::Macro(definition) = self.bindings.get(&Key::Control(id))? else {
                        return None;
                    };
                    if !plain(definition) {
                        return None;
                    }
                    self.flatten_name(definition.tokens(), depth + 1, out)?;
                }
                _ => return None,
            }
        }
        Some(())
    }
}

impl Macro {
    /// The replacement text, with `None` in place of a parameter.
    fn tokens(&self) -> Box<dyn Iterator<Item = Option<TexToken>> + '_> {
        Box::new(self.body.iter().map(|item| match item {
            BodyItem::Token(token) => Some(*token),
            BodyItem::Parameter(_) => None,
        }))
    }
}

/// Whether expanding this macro only inserts its text.
fn plain(definition: &Macro) -> bool {
    definition.params == 0
        && definition.prefix.is_empty()
        && !definition.protected
        && !definition.outer
}

struct KeyPlan {
    /// The key as given, trimmed and expanded.
    typed: Vec<TexToken>,
    /// The key with the default path, when it was relative.
    key: Option<Vec<TexToken>>,
    trimmed: Vec<TexToken>,
    value: Meaning,
    split: Option<(Vec<TexToken>, Vec<TexToken>)>,
    action: KeyAction,
}

enum KeyAction {
    /// Run the key's code on the value.
    Call(Meaning),
    /// Store the value in the key's own macro.
    Store(u32),
    /// Expand the key's own macro.
    Recall(u32),
}

/// Change the case of one character given as active UTF-8 bytes. Supported are
/// the no-break space `~`, Latin letters up to U+017E and general punctuation.
/// Characters whose other case has another length or no simple mapping are not.
fn change_utf8_case(bytes: &[char], upper: bool) -> Option<[char; 3]> {
    let mut changed = ['\0'; 3];
    changed[..bytes.len()].copy_from_slice(bytes);
    let bits = |ch: char, mask: u32| ch as u32 & mask;
    match *bytes {
        ['~'] => {}
        [lead, last] => {
            let code = bits(lead, 0x1f) << 6 | bits(last, 0x3f);
            let ch = char::from_u32(code)?;
            // U+00AA, U+00BA and the signs have no case. U+0130, U+0131, U+0149
            // and U+017F have special ones, and U+00B5 becomes Greek.
            if matches!(code, 0xb5 | 0xdf | 0x130 | 0x131 | 0x149 | 0x17f) {
                return None;
            }
            let other = if upper {
                ch.to_uppercase().next()?
            } else {
                ch.to_lowercase().next()?
            } as u32;
            if !(0x80..0x800).contains(&other) {
                return None;
            }
            changed[0] = char::from_u32(0xc0 | other >> 6)?;
            changed[1] = char::from_u32(0x80 | other & 0x3f)?;
        }
        ['\u{e2}', '\u{80}', '\u{90}'..='\u{ba}'] => {}
        _ => return None,
    }
    Some(changed)
}

fn push_name(name: &mut String, tokens: &[TexToken]) -> Option<()> {
    for token in tokens {
        name.push(match token.kind {
            TexTokenKind::Character(ch, CatCode::Letter | CatCode::Other) => ch,
            TexTokenKind::Space => ' ',
            _ => return None,
        });
    }
    Some(())
}

/// `\pgfkeys@spdef`: drop one space at each end, then the braces that TeX's
/// delimited arguments drop on the way.
fn trimmed(tokens: &[TexToken]) -> &[TexToken] {
    let tokens = match tokens {
        [first, rest @ ..] if first.kind == TexTokenKind::Space => rest,
        tokens => tokens,
    };
    match tokens {
        [inner @ .., last] if last.kind == TexTokenKind::Space => unbraced(unbraced(inner)),
        tokens => unbraced(tokens),
    }
}

/// Split at the first `=` outside braces, as a delimited argument does.
fn split_at_equals(tokens: &[TexToken]) -> Option<(&[TexToken], &[TexToken])> {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => depth = depth.checked_sub(1)?,
            TexTokenKind::Character('=', CatCode::Other) if depth == 0 => {
                return Some((&tokens[..index], &tokens[index + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// Remove the outer braces when they enclose the whole list.
fn unbraced(tokens: &[TexToken]) -> &[TexToken] {
    let [first, inner @ .., last] = tokens else {
        return tokens;
    };
    if !matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup))
        || !matches!(last.kind, TexTokenKind::Character(_, CatCode::EndGroup))
    {
        return tokens;
    }
    let mut depth = 0_usize;
    for token in inner {
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => return tokens,
            TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
            _ => {}
        }
    }
    inner
}

#[cfg(test)]
mod tests {
    use super::super::{TexEngine, TexTokenKind};

    /// LaTeX's definitions, and calls whose results and leftovers show.
    const NEXT_CHAR: &str = r"\catcode`\@=11
\long\def\@ifnextchar#1#2#3{%
  \let\reserved@d=#1%
  \def\reserved@a{#2}%
  \def\reserved@b{#3}%
  \futurelet\@let@token\@ifnch}
\def\@ifnch{%
  \ifx\@let@token\@sptoken
    \let\reserved@c\@xifnch
  \else
    \ifx\@let@token\reserved@d
      \let\reserved@c\reserved@a
    \else
      \let\reserved@c\reserved@b
    \fi
  \fi
  \reserved@c}
\def\:{\let\@sptoken= } \:
\def\:{\@xifnch} \expandafter\def\: {\futurelet\@let@token\@ifnch}
\def\state{(\meaning\reserved@a;\meaning\reserved@b;\meaning\reserved@c;\meaning\reserved@d;\meaning\@let@token)}
\def\try{\@ifnextchar[{Y}{N}}\def\arg[#1]{<#1>}\def\end@{!}
\try[a]\state \try b\state \try   [c]\state \try{d}\state \try\end@\state \try\relax\state
\def\inner{\@ifnextchar[\arg{\arg[none]}}\inner[x]\inner y\inner\par
\def\body{\inner[z]\inner  [w]\inner}\body[after]\state
{\let\bracket=[\try\bracket\state}\state
\@ifnextchar\relax{Y}{N}\relax\state \@ifnextchar*{\def\f##1{##1}\f}{N}*{q}\state
\edef\expanded{\noexpand\try}\expanded[\state
\def\again{\@ifnextchar.{\again@}{;}}\def\again@.{+\again}\again.... .,";

    fn run(source: &str) -> (String, bool) {
        let mut engine = TexEngine::new(source);
        let mut out = String::new();
        while let Some(token) = engine.next().unwrap() {
            match token.kind {
                TexTokenKind::Character(ch, _) => out.push(ch),
                TexTokenKind::Space => out.push(' '),
                kind => out.push_str(&format!("{kind:?}")),
            }
        }
        (out, engine.intrinsics.next_char.known)
    }

    #[test]
    fn next_char_matches_its_ordinary_expansion() {
        let (native, known) = run(NEXT_CHAR);
        assert!(known, "LaTeX's definition was not recognized");
        // The same macros under another name run as ordinary TeX.
        let (ordinary, known) = run(&NEXT_CHAR.replace("@ifnextchar", "@ifnextcher"));
        assert!(!known);
        assert_eq!(native, ordinary);
        assert!(native.contains("+++++"), "{native}");
    }

    #[test]
    fn redefinitions_and_tracing_use_the_macros() {
        let changed = NEXT_CHAR.replace(r"\def\@ifnch{", r"\def\@ifnch{\relax");
        assert!(!run(&changed).1);
        let traced = NEXT_CHAR.replace(r"\def\try", r"\tracingassigns=1 \def\try");
        let (out, known) = run(&traced);
        assert!(!known);
        assert_eq!(out, run(NEXT_CHAR).0);
    }
}
