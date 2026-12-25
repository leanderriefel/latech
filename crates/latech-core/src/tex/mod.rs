//! A deliberately bounded, lazy TeX tokenizer and macro executor.
//!
//! Source characters are tokenized only when requested. Macro definitions and
//! arguments retain their already-tokenized category codes. Unsupported
//! execution syntax is reported explicitly rather than silently discarded.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use crate::{CompileError, InputProvider, InputSnapshot, Origin, SourceMap, SourceText, Span};

mod alignment_tails;
mod alignments;
mod bindings;
pub(crate) mod boxes;
mod callbacks;
mod characters;
mod command_tracing;
use command_tracing::TraceLevel;
mod conditionals;
mod counts;
mod diagnostics;
mod end_of_file;
mod error_help;
pub(crate) use characters::NativeMathCapture;
pub(crate) mod dimensions;
pub use dimensions::{DEFAULT_PDF_ORIGIN_SP, Magnification};
mod expansion;
mod expressions;
mod fonts;
pub use fonts::{TexFontSnapshot, TexFontSource};
mod format;
pub use format::TexFormat;
pub(crate) mod format_io;
pub use format_io::MAX_NATIVE_FORMAT_BYTES;
mod frozen;
mod generated_input;
mod hyphenation;
pub use hyphenation::HyphenationPoint;
mod display_math;
mod images;
mod indexed;
mod input_nesting;
mod input_transcript;
mod insertions;
mod intrinsics;
mod latex;
pub(crate) mod leaders;
mod line_break;
mod list_diagnostics;
mod marks;
mod math_execution;
mod math_list;
mod outer;
mod page;
mod page_break;
mod pdf_catalog;
mod pdf_fonts;
mod pdf_glyphs;
mod pdf_graphics;
mod pdf_links;
pub use pdf_graphics::{
    PdfColor, PdfDeviceColor, PdfGraphicsOperation, PdfLiteral, PdfLiteralMode, PdfLiteralOp,
    PdfTransform,
};
pub use pdf_links::{PdfDestinationView, PdfStructureDestinationTarget, ShippedPdfMark};
mod paragraph;
mod paragraph_hyphenation;
pub use page::ShippedPage;
pub use paragraph::ParagraphStatistics;
pub use specials::ShippedSpecial;
mod parameters;
mod pdf_objects;
pub use pdf_objects::ShippedPdfObject;
mod pdf_output;
pub use pdf_output::{PdfObjectCompression, PdfStreamCompression, PdfTrailerId, TexOutputMode};
mod pdf_savepos;
mod pdfmatch;
pub(crate) mod plain_math;
mod preamble;
pub use preamble::{PreamblePoint, TexPreamble};
mod primitives;
mod provenance;
mod pseudo_input;
mod raw_runs;
mod reconstitution;
mod register_map;
mod restore_trace;
mod runtime;
pub use runtime::{TexCodeLimits, TexInteractionMode};
mod scoping;
use register_map::RegisterMap;
use scoping::{SavedKey, SavedValue};
mod shipout;
pub use shipout::{
    PdfInterwordSpaces, ShippedForm, ShippedGlyphComponent, ShippedItem, ShippedLayoutError,
};
mod specials;
mod stack_diagnostics;
use stack_diagnostics::{GroupEntry, GroupTrace};
mod streams;
mod text_accent;
mod text_runs;
mod token_lists;
mod utilities;
mod vertical_break;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpansionMode {
    Normal,
    /// The command loop asks for the next command to run.
    Execute,
    StopAtProtected,
}

/// Maximum nested replacement/argument frames. Tail expansion is separately
/// bounded by `MAX_UNPRODUCTIVE_EXPANSIONS`.
pub const MAX_EXPANSION_DEPTH: usize = 128;
const MAX_REUSABLE_ARGUMENT_TOKENS: usize = 256;
const MAX_REUSABLE_NAME_BYTES: usize = 1024;
/// Maximum raw tokens consumed during one engine run.
pub const MAX_TOKEN_BUDGET: usize = 2_000_000;
const CANCELLATION_INTERVAL: usize = 1024;
/// Initialization constructs a format through millions of ordinary macro
/// expansions before any document token can be delivered. Keep that work
/// bounded independently of the interactive document execution profile.
pub const MAX_INITIALIZATION_TOKEN_BUDGET: usize = 64_000_000;
/// Maximum explicit job budget; the normal document/initialization defaults
/// remain separate. Other memory, input and recursion bounds still apply.
pub const MAX_EXECUTION_TOKEN_BUDGET: usize = 1_024_000_000;
/// Stop expansion cycles which never deliver a token to an execution scanner.
pub const MAX_UNPRODUCTIVE_EXPANSIONS: usize = 4_096;
const MAX_TEX_INTEGER: i64 = 2_147_483_647;

// TeX advances the register directly, without scanning the sum as a
// literal or passing it through the bounded multiply/divide routine.
fn register_sum(left: i64, right: i64) -> Option<i64> {
    i32::try_from(left.checked_add(right)?).ok().map(i64::from)
}

#[derive(Default)]
struct IntegerDigits {
    value: i64,
    overflowed: bool,
}

impl IntegerDigits {
    fn push(
        &mut self,
        engine: &mut TexEngine<'_>,
        radix: i64,
        digit: i64,
        origin: Origin,
    ) -> Result<(), CompileError> {
        // A 31-bit magnitude times even the largest radix fits in i64.
        // On overflow TeX reports the first offending digit, then keeps
        // scanning through macros and the optional terminating space.
        let next = self.value * radix + digit;
        if next <= MAX_TEX_INTEGER {
            self.value = next;
        } else if !self.overflowed {
            engine.report_number_too_big(origin)?;
            self.value = MAX_TEX_INTEGER;
            self.overflowed = true;
        }
        Ok(())
    }
}

const FROZEN_PROTECTION_NAME: &str = "inaccessible";
pub const MAX_INPUT_DEPTH: usize = 32;
// Stock LaTeX formats can retain hundreds of language and kernel inputs.
// The separate source byte and active nesting budgets also apply.
pub const MAX_INPUT_FILES: usize = 4_096;
const MAX_BINARY_INPUT_FILES: usize = 256;
// Even an empty pseudo-file retains source identity for EOF and diagnostics.
// Its separate count bound keeps these snapshots off the host file budget.
const MAX_PSEUDO_INPUTS: usize = 4096;
const MAX_INPUT_SNAPSHOTS: usize = MAX_INPUT_FILES + MAX_PSEUDO_INPUTS;
pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

/// How immutable physical source snapshots enter the execution tokenizer.
/// This affects physical input, not already-tokenized macro bodies or `char`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TexInputMode {
    /// Read Unicode scalar values, as used by the native article frontend.
    #[default]
    Unicode,
    /// Read each physical byte as a classic TeX character 0..255, including
    /// non-UTF-8 snapshots supplied through the explicit source-input API.
    ClassicBytes,
}

impl TexInputMode {
    fn characters(self, text: &str) -> impl Iterator<Item = char> {
        let unicode = (self == Self::Unicode).then(|| text.chars());
        let bytes = (self == Self::ClassicBytes).then(|| text.bytes());
        unicode
            .into_iter()
            .flatten()
            .chain(bytes.into_iter().flatten().map(char::from))
    }
}

/// TeX's category numbers, including categories this article profile rejects.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatCode {
    Escape = 0,
    BeginGroup = 1,
    EndGroup = 2,
    MathShift = 3,
    AlignmentTab = 4,
    EndOfLine = 5,
    Parameter = 6,
    Superscript = 7,
    Subscript = 8,
    Ignored = 9,
    Space = 10,
    Letter = 11,
    Other = 12,
    Active = 13,
    Comment = 14,
    Invalid = 15,
}

impl CatCode {
    fn from_number(value: u32) -> Option<Self> {
        Some(match value {
            0 => Self::Escape,
            1 => Self::BeginGroup,
            2 => Self::EndGroup,
            3 => Self::MathShift,
            4 => Self::AlignmentTab,
            5 => Self::EndOfLine,
            6 => Self::Parameter,
            7 => Self::Superscript,
            8 => Self::Subscript,
            9 => Self::Ignored,
            10 => Self::Space,
            11 => Self::Letter,
            12 => Self::Other,
            13 => Self::Active,
            14 => Self::Comment,
            15 => Self::Invalid,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TexTokenKind {
    Character(char, CatCode),
    Space,
    Control(u32),
    Active(char),
    /// An internal font identifier, stable if its source alias is redefined.
    Font(u16),
    MathCharacter(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TexToken {
    pub kind: TexTokenKind,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Key {
    Control(u32),
    Active(char),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Primitive {
    Callback(callbacks::Command),
    Utility(utilities::Command),
    Parameter(parameters::Command),
    Runtime(runtime::Command),
    Character(characters::Command),
    Stream(streams::Command),
    Font(fonts::Command),
    Math(math_execution::Command),
    Box(boxes::Command),
    Page(page::Command),
    Image(images::Command),
    PdfGraphics(pdf_graphics::Command),
    PdfLink(pdf_links::Command),
    PdfSavePos(pdf_savepos::Command),
    Mark(marks::Command),
    Insertion(insertions::Command),
    Alignment(alignments::Command),
    Hyphenation(hyphenation::Command),
    Expansion(expansion::Command),
    Protected,
    Dimension(dimensions::Command),
    Latex(latex::Command),
    Extra(primitives::Command),
    Def,
    Gdef,
    Edef,
    Xdef,
    Long,
    Outer,
    Newcommand,
    Renewcommand,
    Providecommand,
    Newenvironment,
    Renewenvironment,
    Let,
    Catcode,
    Global,
    Begingroup,
    Endgroup,
    Relax,
    ExplicitSpace,
    /// Private let-snapshotted relax with TeX's no_expand_flag=257.
    NoexpandRelax,
    Noexpand,
    Expandafter,
    Csname,
    Endcsname,
    Iftrue,
    Unless,
    Iffalse,
    Ifdefined,
    Ifcsname,
    Iffontchar,
    Ifincsname,
    Ifpdfabsnum,
    Ifpdfabsdim,
    Ifx,
    Ifnum,
    If,
    Ifcat,
    Ifodd,
    Ifcase,
    Or,
    Else,
    Fi,
    Count,
    Newcount,
    The,
    Number,
    Advance,
    Multiply,
    Divide,
    Input,
    Endinput,
    Scantokens,
    Include,
    Makeatletter,
    Makeatother,
}

impl Primitive {
    fn requires_vertical_mode(self) -> bool {
        use boxes::Command;
        matches!(
            self,
            Self::Runtime(runtime::Command::End | runtime::Command::Dump)
                | Self::Box(
                    Command::Vskip
                        | Command::Vfil
                        | Command::Vfill
                        | Command::Vss
                        | Command::Vfilneg
                        | Command::Hrule
                        | Command::Unvbox
                        | Command::Unvcopy
                        | Command::Pagediscards
                        | Command::Splitdiscards
                )
        )
    }

    fn is_last_item_query(self) -> bool {
        if let Self::Dimension(command) = self {
            return command.is_last_item_query();
        }
        if let Self::Runtime(command) = self {
            return command.last_item_query();
        }
        matches!(
            self,
            Self::Box(boxes::Command::Badness | boxes::Command::ParshapeQuery(_))
                | Self::Extra(primitives::Command::Numexpr)
                | Self::Font(
                    fonts::Command::Fontcharwd
                        | fonts::Command::Fontcharht
                        | fonts::Command::Fontchardp
                        | fonts::Command::Fontcharic
                )
                | Self::Image(images::Command::Integer(_))
                | Self::Stream(streams::Command::Inputlineno)
                | Self::Page(
                    page::Command::Lastpenalty
                        | page::Command::Lastkern
                        | page::Command::Lastskip
                        | page::Command::Lastnodetype
                )
        )
    }
}

#[derive(Clone)]
enum Meaning {
    MathCharacter(u16),
    Font(u16),
    Primitive(Primitive),
    Macro(Rc<Macro>),
    /// A `\let` value, or an article builtin. Returned without a second
    /// meaning lookup, so it snapshots its source even after redefinition.
    Token(TexTokenKind),
    CountRegister(u16),
    CharacterCode(u32),
    TokenRegister(u16),
    MeasurementRegister(dimensions::RegisterKind, u16),
    Undefined,
}

#[derive(Clone, Copy)]
enum Dispatch {
    Frozen,
    Emit,
    Primitive(Primitive),
    MathCharacter(u16),
    CharacterCode(u32),
    Font(u16),
    CountRegister(u16),
    TokenRegister(u16),
    MeasurementRegister(dimensions::RegisterKind, u16),
}

#[derive(Clone)]
struct Macro {
    protected: bool,
    outer: bool,
    parameter_chars: [char; 9],
    params: u8,
    used_parameters: u16,
    optional_default: Option<Rc<[TexToken]>>,
    prefix: Rc<[TexTokenKind]>,
    delimiters: Vec<Rc<[TexTokenKind]>>,
    long: bool,
    body: Rc<[BodyItem]>,
    definition: Origin,
}

impl Macro {
    fn parameter_usage(body: &[BodyItem]) -> u16 {
        body.iter().fold(0, |used, item| match item {
            BodyItem::Parameter(parameter) => used | (1 << parameter),
            BodyItem::Token(_) => used,
        })
    }
}

#[derive(Clone, Copy)]
enum BodyItem {
    Token(TexToken),
    Parameter(u8),
}

#[derive(Clone)]
enum MacroArguments {
    Inline([Option<Rc<[TexToken]>>; 2]),
    Many(Box<[Rc<[TexToken]>]>),
}

enum ArgumentError {
    Fatal(CompileError),
    Prefix(Origin),
    Paragraph {
        token: TexToken,
        preview: Vec<TexToken>,
    },
}

impl From<CompileError> for ArgumentError {
    fn from(error: CompileError) -> Self {
        Self::Fatal(error)
    }
}

impl From<Box<CompileError>> for ArgumentError {
    fn from(error: Box<CompileError>) -> Self {
        Self::Fatal(*error)
    }
}

impl ArgumentError {
    fn strict(self, engine: &TexEngine<'_>) -> CompileError {
        match self {
            Self::Fatal(error) => error,
            Self::Prefix(origin) => engine
                .source_map
                .error(origin, "macro parameter-text prefix does not match"),
            Self::Paragraph { token, .. } => engine
                .source_map
                .error(token.origin, "paragraph token in a non-long macro argument"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SingleTokenContext {
    Reread(TexToken),
    Inserted(TexToken),
}

#[derive(Clone)]
struct FileFrame {
    source: SourceText,
    cursor: usize,
    limit: usize,
    base: usize,
    source_index: usize,
    line_state: LineState,
    restore_at_catcode: Option<CatCode>,
    synthetic_endline_consumed: bool,
    input_line: Option<InputLine>,
    pseudo_input: Option<Box<pseudo_input::Input>>,
}

#[derive(Clone)]
struct AlignmentTemplateFrame {
    alignment: u64,
    tokens: Rc<[TexToken]>,
    index: usize,
    prefix: bool,
    trace: u32,
    end: u32,
    emitted_end: bool,
    origin: Origin,
}

#[derive(Clone)]
enum InputFrame {
    LatexReturn {
        resource: usize,
        origin: Origin,
    },
    File(Box<FileFrame>),
    Body {
        key: Key,
        definition: Rc<Macro>,
        index: u32,
        args: [Option<Rc<[TexToken]>>; 2],
        trace: u32,
    },
    BodyMany {
        key: Key,
        definition: Rc<Macro>,
        index: u32,
        args: Box<[Rc<[TexToken]>]>,
        trace: u32,
    },
    Argument {
        tokens: Rc<[TexToken]>,
        index: usize,
        trace: u32,
        parent: Option<ArgumentParent>,
    },
    Replay {
        tokens: Rc<[TexToken]>,
        index: usize,
        frozen: bool,
    },
    TokenList {
        source: diagnostics::TokenListSource,
        tokens: Rc<[TexToken]>,
        index: usize,
    },
    Write {
        tokens: Rc<[TexToken]>,
        index: usize,
    },
    EndWrite(streams::WriteEnd),
    BackedList {
        tokens: Rc<[TexToken]>,
        index: usize,
    },
    AlignmentTemplate(Box<AlignmentTemplateFrame>),
    Noexpand {
        token: TexToken,
    },
    /// A token reinserted by TeX's back_input operation.
    BackedUp {
        token: TexToken,
        frozen: bool,
    },
    Boundary,
    CloseFrontendGroup {
        origin: Origin,
        expected_depth: usize,
    },
    OutputEnd {
        origin: Origin,
    },
}

const _: () = assert!(std::mem::size_of::<InputFrame>() <= 64);
const _: () = assert!(std::mem::size_of::<Option<InputFrame>>() <= 64);

enum FrameStep {
    Token {
        token: TexToken,
        frozen: bool,
        finished: bool,
    },
    Pop,
    Resume,
    End,
}

impl FrameStep {
    fn list_token(tokens: &[TexToken], index: &mut usize, frozen: bool) -> Self {
        let Some(token) = tokens.get(*index) else {
            return Self::Pop;
        };
        *index += 1;
        Self::Token {
            token: *token,
            frozen,
            finished: *index == tokens.len(),
        }
    }
}

#[inline(always)]
fn direct_frame_kind(kind: TexTokenKind) -> bool {
    matches!(
        kind,
        TexTokenKind::Character(_, _)
            | TexTokenKind::Space
            | TexTokenKind::Font(_)
            | TexTokenKind::MathCharacter(_)
    )
}

#[derive(Clone)]
struct ArgumentParent {
    definition: Rc<Macro>,
    key: Key,
}

#[derive(Clone, Copy)]
enum LineState {
    NewLine,
    MidLine,
    SkipBlanks,
}

struct InputChar {
    ch: char,
    cat: CatCode,
    span: Span,
    synthetic: bool,
}

#[derive(Clone, Copy)]
struct InputLine {
    control_edits: Option<u8>,
    end: usize,
    raw_end: usize,
    next: usize,
    endline: Option<char>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum GroupKind {
    Brace,
    Explicit,
    Frontend,
    Output,
    MathShift,
    MathGroup,
    MathLeft,
    Insert,
    MathChoice,
    Alignment,
    NoAlign,
}

#[derive(Clone)]
struct Conditional {
    origin: Origin,
    start: streams::InputLineCheckpoint,
    /// e-TeX's one-based conditional code, negated for `\unless`.
    type_code: i8,
    /// TeX's if_code limit: operands are still being scanned.
    pending: bool,
    in_else: bool,
    test: Primitive,
}

#[derive(Clone)]
struct Group {
    kind: GroupKind,
    entry: GroupEntry,
    start: streams::InputLineCheckpoint,
    origin: Origin,
    saves: scoping::GroupBoundary,
    after: Vec<TexToken>,
}

/// Lazy source snapshots and scoped execution state. File access is supplied by
/// the caller, so the same engine works with disk and browser project files.
pub struct TexEngine<'a> {
    alignments: alignments::State,
    alignment_tails: alignment_tails::State,
    math: math_execution::State,
    callbacks: callbacks::State,
    end_of_file: end_of_file::State,
    input_nesting: input_nesting::State,
    provenance: provenance::State,
    runtime: runtime::State,
    characters: characters::State,
    streams: streams::State,
    md5_digests: utilities::FileDigests,
    last_pdf_match: Option<utilities::PdfMatch>,
    fonts: fonts::State,
    boxes: boxes::State,
    marks: marks::State,
    page: page::State,
    output_lock: Option<pdf_output::OutputLock>,
    pdf_catalog: Option<Box<crate::pdf_catalog::PdfCatalog>>,
    pdf_info: Option<Box<crate::PdfInfo>>,
    pdf_trailer_seed: Option<Vec<u8>>,
    pdf_glyphs: pdf_glyphs::Mappings,
    pdf_save_pos: pdf_savepos::State,
    pdf_no_builtin_to_unicode: BTreeSet<u16>,
    pdf_input_budget: crate::pdf_input::Budget,
    images: images::State,
    hyphenation: hyphenation::State,
    integer_parameters: [i64; 6],
    primitive_labels: Vec<(Primitive, u32)>,
    scanner_context: Option<outer::ScannerContext>,
    name_buffer: String,
    definition_preview: Vec<expansion::DisplayToken>,
    definition_scanner_depth: usize,
    literal_collection: bool,
    measurements: dimensions::State,
    latex: latex::State,
    source: SourceText,
    input_mode: TexInputMode,
    input_mode_locked: bool,
    provider: Option<&'a mut dyn InputProvider>,
    preamble: Option<preamble::Capture<'a>>,
    source_index: usize,
    source_base: usize,
    source_limit: usize,
    synthetic_endline_consumed: bool,
    input_line: Option<InputLine>,
    pseudo_input: Option<Box<pseudo_input::Input>>,
    input_bytes: usize,
    scanning_input_name: bool,
    scanning_csname: bool,
    cursor: usize,
    line_state: LineState,
    ascii_catcodes: [CatCode; 128],
    unicode_catcodes: HashMap<char, CatCode>,
    source_map: SourceMap,
    name_ids: Rc<HashMap<Rc<str>, u32>>,
    par_control_id: Option<u32>,
    bindings: bindings::Bindings,
    counts: counts::Counts,
    next_count: u16,
    toks: RegisterMap<u16, Rc<[TexToken]>>,
    next_toks: u16,
    definition_depth: usize,
    expanded_token_depth: usize,
    frames: Vec<InputFrame>,
    empty_argument: Rc<[TexToken]>,
    argument_buffer: Vec<TexToken>,
    intrinsics: intrinsics::State,
    short_arguments: [[Option<Rc<[TexToken]>>; 2]; 8],
    lookahead: Option<TexToken>,
    lookahead_frozen: bool,
    raw_frozen: bool,
    raw_noexpand: bool,
    converted_alias: Option<(TexToken, TexTokenKind)>,
    /// Last completed token frame, retained only until the next raw read for
    /// diagnostic context. It is not pending execution or saved format state.
    diagnostic_frame: Option<InputFrame>,
    diagnostic_backup: Option<SingleTokenContext>,
    control_contexts: Vec<diagnostics::ControlContext>,
    diagnostic_reports: usize,
    diagnostic_bytes: usize,
    expand_after_depth: usize,
    number_depth: usize,
    groups: Vec<Group>,
    conditionals: Vec<Conditional>,
    command_trace: TraceLevel,
    last_trace_mode: Option<boxes::SemanticMode>,
    conditional_relax: Option<u32>,
    frozen_protection: Option<u32>,
    saves: scoping::SaveStack,
    raw_tokens: usize,
    token_budget: usize,
    next_token_check: usize,
    cancellation: Option<&'a dyn Fn() -> bool>,
    unproductive_expansions: usize,
}

impl<'a> TexEngine<'a> {
    pub fn new(source: &'a str) -> Self {
        Self::from_source_text(SourceText::utf8(source))
    }

    fn empty_job(source: SourceText, runtime: runtime::State) -> Self {
        let source_len = source.len();
        Self {
            alignments: alignments::State::default(),
            alignment_tails: alignment_tails::State::default(),
            math: math_execution::State::default(),
            callbacks: callbacks::State::default(),
            end_of_file: end_of_file::State::default(),
            input_nesting: input_nesting::State::default(),
            provenance: provenance::State::default(),
            runtime,
            characters: characters::State::default(),
            streams: streams::State::default(),
            md5_digests: utilities::FileDigests::default(),
            last_pdf_match: None,
            fonts: fonts::State::default(),
            boxes: boxes::State::default(),
            marks: marks::State::default(),
            page: page::State::default(),
            output_lock: None,
            pdf_catalog: None,
            pdf_info: None,
            pdf_trailer_seed: None,
            pdf_glyphs: pdf_glyphs::Mappings::default(),
            pdf_save_pos: pdf_savepos::State::default(),
            pdf_no_builtin_to_unicode: BTreeSet::new(),
            pdf_input_budget: crate::pdf_input::Budget::default(),
            images: images::State::default(),
            hyphenation: hyphenation::State::default(),
            integer_parameters: [92, 0, 13, 45, -1, 0],
            primitive_labels: Vec::new(),
            scanner_context: None,
            name_buffer: String::new(),
            definition_preview: Vec::new(),
            definition_scanner_depth: 0,
            literal_collection: false,
            measurements: dimensions::State::default(),
            latex: latex::State::default(),
            source,
            input_mode: TexInputMode::Unicode,
            input_mode_locked: false,
            provider: None,
            preamble: None,
            source_index: 0,
            source_base: 0,
            source_limit: source_len,
            synthetic_endline_consumed: false,
            input_line: None,
            pseudo_input: None,
            input_bytes: source_len,
            scanning_input_name: false,
            scanning_csname: false,
            cursor: 0,
            line_state: LineState::NewLine,
            ascii_catcodes: default_ascii_catcodes(),
            unicode_catcodes: HashMap::new(),
            source_map: SourceMap::default(),
            name_ids: Rc::default(),
            par_control_id: None,
            bindings: bindings::Bindings::default(),
            counts: counts::Counts::new(),
            next_count: 10,
            toks: RegisterMap::default(),
            next_toks: 10,
            definition_depth: 0,
            expanded_token_depth: 0,
            frames: Vec::new(),
            empty_argument: Rc::from([]),
            argument_buffer: Vec::new(),
            short_arguments: Default::default(),
            intrinsics: Default::default(),
            lookahead: None,
            lookahead_frozen: false,
            raw_frozen: false,
            raw_noexpand: false,
            converted_alias: None,
            diagnostic_frame: None,
            diagnostic_backup: None,
            control_contexts: Vec::new(),
            diagnostic_reports: 0,
            diagnostic_bytes: 0,
            expand_after_depth: 0,
            number_depth: 0,
            groups: Vec::new(),
            conditionals: Vec::new(),
            command_trace: TraceLevel::Off,
            last_trace_mode: None,
            conditional_relax: None,
            frozen_protection: None,
            saves: scoping::SaveStack::default(),
            raw_tokens: 0,
            token_budget: MAX_TOKEN_BUDGET,
            next_token_check: MAX_TOKEN_BUDGET,
            cancellation: None,
            unproductive_expansions: 0,
        }
    }

    fn from_source_text(source: SourceText) -> Self {
        // Bootstrap names, bindings and parameter defaults are identical for
        // every source. Clone one copy-on-write template, keeping clocks and
        // random state on the constructing engine.
        #[derive(Clone)]
        struct Bootstrap {
            names: crate::ControlNames,
            name_ids: Rc<HashMap<Rc<str>, u32>>,
            bindings: bindings::Bindings,
            counts: counts::Counts,
            primitive_labels: Vec<(Primitive, u32)>,
            measurements: dimensions::State,
        }
        thread_local! {
            static BOOTSTRAP: std::cell::RefCell<Option<Bootstrap>> = const { std::cell::RefCell::new(None) };
        }
        let Bootstrap {
            names,
            name_ids,
            bindings,
            counts,
            primitive_labels,
            measurements,
        } = BOOTSTRAP.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                let engine = Self::from_source_text_uncached(SourceText::utf8(""));
                let mut names = engine.source_map.names;
                let shared = plain_math::bootstrap_names();
                if names.len() == shared.len() && names.starts_with(&shared) {
                    names = shared;
                }
                *slot = Some(Bootstrap {
                    names,
                    name_ids: engine.name_ids,
                    bindings: engine.bindings,
                    counts: engine.counts,
                    primitive_labels: engine.primitive_labels,
                    measurements: engine.measurements,
                });
            }
            slot.as_ref().expect("bootstrap initialized").clone()
        });
        let mut engine = Self::empty_job(source, runtime::State::default());
        engine.source_map.push_source(
            "<memory>".into(),
            engine.source.clone(),
            Span {
                start: 0,
                end: engine.source.len(),
            },
            None,
        );
        engine.source_map.names = names;
        engine.name_ids = name_ids;
        engine.par_control_id = engine.name_ids.get("par").copied();
        engine.bindings = bindings;
        engine.counts = counts;
        engine.counts.extend(engine.runtime.job_clock_values());
        engine.primitive_labels = primitive_labels;
        engine.measurements = measurements;
        engine.integer_parameters[3] = 0;
        engine.integer_parameters[4] = 0;
        engine.integer_parameters[5] = 0;
        engine
    }

    fn from_source_text_uncached(source: SourceText) -> Self {
        let mut engine = Self::empty_job(source, runtime::State::default());
        engine.source_map.push_source(
            "<memory>".into(),
            engine.source.clone(),
            Span {
                start: 0,
                end: engine.source.len(),
            },
            None,
        );
        for (name, primitive) in [
            ("def", Primitive::Def),
            ("gdef", Primitive::Gdef),
            ("edef", Primitive::Edef),
            ("xdef", Primitive::Xdef),
            ("long", Primitive::Long),
            ("outer", Primitive::Outer),
            ("protected", Primitive::Protected),
            ("newcommand", Primitive::Newcommand),
            ("renewcommand", Primitive::Renewcommand),
            ("providecommand", Primitive::Providecommand),
            ("newenvironment", Primitive::Newenvironment),
            ("renewenvironment", Primitive::Renewenvironment),
            ("let", Primitive::Let),
            ("catcode", Primitive::Catcode),
            ("global", Primitive::Global),
            ("begingroup", Primitive::Begingroup),
            ("endgroup", Primitive::Endgroup),
            ("relax", Primitive::Relax),
            (" ", Primitive::ExplicitSpace),
            ("noexpand", Primitive::Noexpand),
            ("expandafter", Primitive::Expandafter),
            ("csname", Primitive::Csname),
            ("endcsname", Primitive::Endcsname),
            ("iftrue", Primitive::Iftrue),
            ("unless", Primitive::Unless),
            ("iffalse", Primitive::Iffalse),
            ("ifdefined", Primitive::Ifdefined),
            ("ifcsname", Primitive::Ifcsname),
            ("iffontchar", Primitive::Iffontchar),
            ("ifincsname", Primitive::Ifincsname),
            ("ifx", Primitive::Ifx),
            ("ifnum", Primitive::Ifnum),
            ("if", Primitive::If),
            ("ifcat", Primitive::Ifcat),
            ("ifodd", Primitive::Ifodd),
            ("ifcase", Primitive::Ifcase),
            ("or", Primitive::Or),
            ("else", Primitive::Else),
            ("fi", Primitive::Fi),
            ("count", Primitive::Count),
            ("newcount", Primitive::Newcount),
            ("the", Primitive::The),
            ("number", Primitive::Number),
            ("advance", Primitive::Advance),
            ("multiply", Primitive::Multiply),
            ("divide", Primitive::Divide),
            ("input", Primitive::Input),
            ("endinput", Primitive::Endinput),
            ("scantokens", Primitive::Scantokens),
            ("include", Primitive::Include),
            ("makeatletter", Primitive::Makeatletter),
            ("makeatother", Primitive::Makeatother),
        ] {
            let id = engine.intern(name);
            engine
                .bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
        }
        for name in [
            "documentclass",
            "begin",
            "end",
            "par",
            "newpage",
            "smallskip",
            "medskip",
            "bigskip",
            "%",
            "$",
            "#",
            "&",
            "_",
            "{",
            "}",
            "textbackslash",
            "textasciitilde",
            "textasciicircum",
            "title",
            "author",
            "date",
            "maketitle",
            "section",
            "subsection",
            "subsubsection",
            "paragraph",
            "textbf",
            "textit",
            "emph",
            "textrm",
            "texttt",
            "textsf",
            "textnormal",
            "centering",
            "noindent",
            "label",
            "ref",
            "eqref",
            "pageref",
            "item",
            "hline",
            "multicolumn",
            "frac",
            "sqrt",
            "quad",
            "qquad",
            "cdot",
            "times",
            "leq",
            "geq",
            "neq",
            "alpha",
            "beta",
            "gamma",
            "delta",
            "epsilon",
            "theta",
            "lambda",
            "mu",
            "pi",
            "sigma",
            "phi",
            "omega",
            "sum",
            "int",
            "left",
            "right",
            "(",
            ")",
            "[",
            "]",
            "includegraphics",
            "usepackage",
            "RequirePackage",
            "ProvidesPackage",
            "NeedsTeXFormat",
            "bibliography",
            "cite",
            "tableofcontents",
            "bfseries",
            "itshape",
            "normalfont",
            "normalsize",
            "tiny",
            "small",
            "large",
            "Large",
            "huge",
            "today",
            "vspace",
            "hspace",
            "linebreak",
            "newline",
            "\\",
            "mathrm",
            "mathit",
            "text",
            "operatorname",
            "Gamma",
            "Delta",
            "Theta",
            "Lambda",
            "Pi",
            "Sigma",
            "Phi",
            "Omega",
            "approx",
            "infty",
            "pm",
            "mp",
            "to",
            "rightarrow",
            "leftarrow",
            "in",
            "notin",
            "subset",
            "cup",
            "cap",
            "prod",
            "partial",
            "nabla",
            "ldots",
            "dots",
            "le",
            "ge",
            "ne",
            ",",
            ":",
            ";",
            "!",
            "|",
        ] {
            let id = engine.intern(name);
            engine
                .bindings
                .insert(Key::Control(id), Meaning::Token(TexTokenKind::Control(id)));
        }
        for name in crate::math::command_names() {
            let id = engine.intern(name);
            if engine.bindings.get(&Key::Control(id)).is_none() {
                engine
                    .bindings
                    .insert(Key::Control(id), Meaning::Token(TexTokenKind::Control(id)));
            }
        }
        // Only the plain/article bootstrap gives \^^M a space meaning.
        let endline_id = engine.intern("\r");
        engine.bindings.insert(
            Key::Control(endline_id),
            Meaning::Primitive(Primitive::ExplicitSpace),
        );
        engine
            .bindings
            .insert(Key::Active('~'), Meaning::Token(TexTokenKind::Active('~')));
        // Native rendering operations live below the source-executed kernel and
        // classes. Public definitions may wrap or replace them without recursion.
        for name in [
            "title",
            "author",
            "date",
            "maketitle",
            "section",
            "subsection",
            "subsubsection",
            "textbf",
            "textit",
            "emph",
            "textrm",
            "textnormal",
            "bfseries",
            "itshape",
            "normalfont",
            "normalsize",
            "tiny",
            "small",
            "large",
            "Large",
            "huge",
            "centering",
            "noindent",
            "label",
            "ref",
            "eqref",
            "begin",
            "end",
        ] {
            let target = engine.intern(name);
            let alias = engine.intern(&format!("latech@native@{name}"));
            engine.bindings.insert(
                Key::Control(alias),
                Meaning::Token(TexTokenKind::Control(target)),
            );
        }
        engine.register_latex_primitives();
        engine.register_extra_primitives();
        engine.register_dimension_primitives();
        engine.register_expansion_primitives();
        engine.register_font_primitives();
        engine.register_math_primitives();
        engine.register_box_primitives();
        engine.register_mark_primitives();
        engine.register_insertion_primitives();
        engine.register_alignment_primitives();
        engine.register_box_split_parameters();
        engine.register_character_primitives();
        engine.register_stream_primitives();
        engine.register_runtime_primitives();
        engine.register_utility_primitives();
        engine.register_callback_primitives();
        engine.register_end_of_file_parameter();
        engine.register_pseudo_input_parameter();
        engine.register_error_help_parameter();
        engine.register_tracing_parameters();
        let space_token = engine.intern("latech@spacetoken");
        engine.bindings.insert(
            Key::Control(space_token),
            Meaning::Token(TexTokenKind::Space),
        );
        for name in [
            "newcommand",
            "renewcommand",
            "providecommand",
            "newenvironment",
            "renewenvironment",
        ] {
            let id = engine.intern(name);
            let alias = engine.intern(&format!("latech@{name}"));
            let meaning = engine.bindings[&Key::Control(id)].clone();
            engine.bindings.insert(Key::Control(alias), meaning);
        }
        // Only commands of the same family can be equal.
        let mut families: HashMap<_, Vec<Primitive>> = HashMap::new();
        for (id, name) in engine.source_map.names.iter().enumerate() {
            if !name.starts_with("latech@")
                && let Some(Meaning::Primitive(primitive)) =
                    engine.bindings.get(&Key::Control(id as u32))
            {
                let labelled = families
                    .entry(std::mem::discriminant(primitive))
                    .or_default();
                if !labelled.contains(primitive) {
                    labelled.push(*primitive);
                    engine.primitive_labels.push((*primitive, id as u32));
                }
            }
        }
        engine
    }

    pub fn with_provider(source: &'a str, path: &str, provider: &'a mut dyn InputProvider) -> Self {
        let mut engine = Self::new(source);
        if let Some(clock) = provider.job_clock() {
            engine.set_job_clock(clock);
        }
        engine.source_map.sources[engine.source_map.main_source].path = path.to_owned();
        engine.provider = Some(provider);
        engine
    }

    pub fn name(&self, id: u32) -> &str {
        &self.source_map.names[id as usize]
    }

    pub fn input_mode(&self) -> TexInputMode {
        self.input_mode
    }

    /// Select physical input decoding before execution. Restored formats fix
    /// this mode for their jobs, including inputs and numbered read streams.
    pub fn set_input_mode(&mut self, mode: TexInputMode) -> Result<(), &'static str> {
        if mode == TexInputMode::Unicode && !self.source.is_utf8() {
            return Err("Unicode input requires a valid UTF-8 source snapshot");
        }
        if mode == self.input_mode {
            return Ok(());
        }
        if self.input_mode_locked {
            return Err(if self.runtime.initialization {
                "input mode is fixed by pdfTeX compatibility"
            } else {
                "input mode is fixed by the restored format"
            });
        }
        if self.raw_tokens != 0
            || self.cursor != 0
            || !self.frames.is_empty()
            || self.lookahead.is_some()
            || self.runtime.finished
        {
            return Err("input mode must be selected before executing source");
        }
        self.input_mode = mode;
        Ok(())
    }

    /// Start without a preloaded article/plain format. Syntax categories must be assigned by source.
    pub fn new_initialization(source: &'a str) -> Self {
        let mut engine = Self::new(source);
        engine.configure_initialization();
        engine
    }
    pub fn initialization_with_provider(
        source: &'a str,
        path: &str,
        provider: &'a mut dyn InputProvider,
    ) -> Self {
        let mut engine = Self::with_provider(source, path, provider);
        engine.configure_initialization();
        engine
    }

    /// Begin from physical bytes supplied by a host. Raw snapshots require an
    /// explicit classic-byte mode; their display is never used for execution.
    pub fn initialization_with_source(
        source: InputSnapshot,
        mode: TexInputMode,
        provider: &'a mut dyn InputProvider,
    ) -> Result<Self, CompileError> {
        let mut engine = Self::from_source_text(source.text);
        engine.source_map.sources[0].path = source.path;
        if engine.source.len() > MAX_INPUT_BYTES {
            return Err(engine.source_map.error(
                engine.source_map.main_origin(),
                "input source byte budget exceeded",
            ));
        }
        if mode == TexInputMode::Unicode && !engine.source.is_utf8() {
            return Err(engine.source_map.error(
                engine.source_map.main_origin(),
                "Unicode input requires a valid UTF-8 source snapshot",
            ));
        }
        if let Some(clock) = provider.job_clock() {
            engine.set_job_clock(clock);
        }
        engine.provider = Some(provider);
        engine.input_mode = mode;
        engine.configure_initialization();
        Ok(engine)
    }

    pub fn source_map(&self) -> &SourceMap {
        &self.source_map
    }

    /// Raw execution steps consumed so far, including replayed macro tokens.
    pub fn execution_token_count(&self) -> usize {
        self.raw_tokens
    }

    /// The finite execution budget of this engine's selected profile.
    pub fn execution_token_budget(&self) -> usize {
        self.token_budget
    }

    /// Set a finite job budget without weakening input/storage/depth guards.
    /// This supports explicitly requested large format construction workloads.
    pub fn set_execution_token_budget(&mut self, tokens: usize) -> Result<(), &'static str> {
        if tokens == 0 || tokens > MAX_EXECUTION_TOKEN_BUDGET {
            return Err("execution token budget must be 1..1024000000");
        }
        if tokens < self.raw_tokens {
            return Err("execution token budget is below already consumed work");
        }
        self.token_budget = tokens;
        self.next_token_check = if self.cancellation.is_some() {
            self.next_token_check.min(tokens)
        } else {
            tokens
        };
        Ok(())
    }

    /// Poll the host during token execution. A cancelled job must be discarded.
    pub fn set_cancellation_check(&mut self, cancelled: &'a dyn Fn() -> bool) {
        self.cancellation = Some(cancelled);
        self.next_token_check = self.raw_tokens;
    }

    #[inline(never)]
    fn check_execution(&mut self, origin: Origin) -> Result<(), CompileError> {
        if self.raw_tokens > self.token_budget {
            return Err(self.source_map.error(origin, "TeX token budget exceeded"));
        }
        if self.cancellation.is_some_and(|cancelled| cancelled()) {
            return Err(self.source_map.error(origin, "TeX execution cancelled"));
        }
        self.next_token_check = self
            .token_budget
            .min(self.raw_tokens + CANCELLATION_INTERVAL - 1);
        Ok(())
    }

    pub fn into_source_map(self) -> SourceMap {
        let mut engine = self;
        engine.take_source_map()
    }

    pub fn take_source_map(&mut self) -> SourceMap {
        let generated = self.drain_stream_outputs();
        self.source_map.generated_files.extend(generated);
        let drained = self.latex.drained_notice_count();
        let notices = self.latex.take_notices();
        for error in &mut self.source_map.recovered_errors {
            error.after_notices = error.after_notices.saturating_sub(drained);
        }
        for notice in notices {
            match notice.kind {
                latex::NoticeKind::Warning | latex::NoticeKind::Terminal => {
                    self.source_map.warnings.push(notice.diagnostic)
                }
                latex::NoticeKind::LogOnly | latex::NoticeKind::Input(_) => {
                    self.source_map.push_log_message(notice.diagnostic);
                }
            }
        }
        self.provenance = provenance::State::default();
        std::mem::take(&mut self.source_map)
    }

    pub fn group_origin(&self) -> Option<Origin> {
        self.groups.last().map(|group| group.origin)
    }

    pub fn group_depth(&self) -> usize {
        self.groups.len()
    }

    pub(crate) fn queue_frontend_token(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let id = self.intern(name);
        self.push_replay(
            vec![TexToken {
                kind: TexTokenKind::Control(id),
                origin,
            }],
            false,
            origin,
        )
    }

    /// Open a scope owned by a frontend environment. This shares TeX's undo
    /// stack with brace groups and `\begingroup`, while requiring its own close.
    pub fn begin_frontend_group(&mut self, origin: Origin) {
        self.groups
            .push(self.new_group(GroupEntry::Frontend, origin));
    }

    pub fn end_frontend_group(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.end_group(GroupKind::Frontend, origin)
    }

    /// Queue a named macro before the unread TeX input. Native frontend
    /// environments use this for their optional user-defined opening code.
    pub fn invoke_frontend_macro(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        let Some(&id) = self.name_ids.get(name) else {
            return Ok(false);
        };
        if !matches!(
            self.bindings.get(&Key::Control(id)),
            Some(Meaning::Macro(_))
        ) {
            return Ok(false);
        }
        self.push_replay(
            vec![TexToken {
                kind: TexTokenKind::Control(id),
                origin,
            }],
            false,
            origin,
        )?;
        Ok(true)
    }

    /// Queue an environment's end macro, then close its frontend scope only
    /// after all replacement tokens and nested expansions have been consumed.
    pub fn end_frontend_environment(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.end_frontend_environment_at(name, origin, self.group_depth())
    }

    /// Queue an environment's end macro and close its frontend scope after its
    /// replacement has restored the group's original depth. This permits an
    /// end body to close nested native environments.
    pub fn end_frontend_environment_at(
        &mut self,
        name: &str,
        origin: Origin,
        expected_depth: usize,
    ) -> Result<(), CompileError> {
        let end_name = format!("end{name}");
        let Some(&id) = self.name_ids.get(end_name.as_str()) else {
            return Err(self.source_map.error(
                origin,
                format!("undefined environment end macro \\{end_name}"),
            ));
        };
        if !matches!(
            self.bindings.get(&Key::Control(id)),
            Some(Meaning::Macro(_))
        ) {
            return Err(self.source_map.error(
                origin,
                format!("environment end macro \\{end_name} is not a macro"),
            ));
        }
        let needed = 2 + usize::from(self.lookahead.is_some());
        if self.frames.len() + needed > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "macro expansion depth exceeded"));
        }
        self.back_up_lookahead();
        self.frames.push(InputFrame::CloseFrontendGroup {
            origin,
            expected_depth,
        });
        self.frames.push(InputFrame::Replay {
            tokens: Rc::from([TexToken {
                kind: TexTokenKind::Control(id),
                origin,
            }]),
            index: 0,
            frozen: false,
        });
        Ok(())
    }

    /// Read and execute until an article-facing token or EOF is reached.
    #[allow(clippy::should_implement_trait)] // The fallible API is part of the frontend contract.
    pub fn next(&mut self) -> Result<Option<TexToken>, CompileError> {
        self.next_with_explicit_groups(false)
    }

    pub(crate) fn next_with_explicit_groups(
        &mut self,
        keep_groups: bool,
    ) -> Result<Option<TexToken>, CompileError> {
        loop {
            if self.runtime.finished {
                return Ok(None);
            }
            if self.runtime.startup != runtime::Startup::Inactive
                && self.frames.is_empty()
                && self.finish_startup()
            {
                return Ok(None);
            }
            if let Some(request) = &self.preamble
                && self.source_index == self.source_map.main_source
                && self.cursor >= request.offset
            {
                let mut capture = self.preamble.take().expect("pending preamble");
                if let Some(next) = (capture.save)(PreamblePoint(self)) {
                    capture.offset = next;
                    self.preamble = Some(capture);
                }
            }
            self.run_page_builder()?;
            // Other horizontal lists return their characters to the box reader.
            if self.in_source_paragraph() || self.alignment_active() {
                self.run_text()?;
            }
            let Some((token, action)) = self.next_expanded_token_in(ExpansionMode::Execute)? else {
                if let Some(group) = self.groups.last() {
                    return Err(self.source_map.error(group.origin, "unclosed TeX group"));
                }
                if let Some(conditional) = self.conditionals.last() {
                    return Err(self
                        .source_map
                        .error(conditional.origin, "unclosed TeX conditional"));
                }
                if self.source_pages_pending() {
                    return Err(self.source_map.error(self.source_map.main_origin(),"source job ended with pending page material; terminate through the TeX end primitive"));
                }
                if self.in_source_paragraph() {
                    return Err(self.source_map.error(self.source_map.main_origin(), "source job ended during a paragraph; terminate through the TeX end primitive"));
                }
                self.finish_dvi_magnification(self.source_map.main_origin())?;
                self.finish_pdf_output(self.source_map.main_origin())?;
                return Ok(None);
            };
            let frozen = matches!(action, Dispatch::Frozen);
            // TeX's fin_align scans trailing assignments and $$ outside main_control.
            if self.command_trace >= TraceLevel::Execution && !self.alignment_display_waiting() {
                self.trace_executed_command(token)?;
            }
            if self.raw_noexpand {
                // The token's temporary command is relax257. Its original
                // control identity is retained for scanners and saved lists.
                self.box_execution_boundary(token.origin)?;
                continue;
            }
            if self.prepare_alignment_token(token, frozen)? {
                continue;
            }
            if matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup))
                && self.groups.last().map(|group| group.kind) == Some(GroupKind::Explicit)
            {
                self.box_execution_boundary(token.origin)?;
                let recovery = self.runtime.active_error_recovery();
                self.report_extra_explicit_group_brace(recovery, token.origin)?;
                self.alignment_increment_brace_depth();
                continue;
            }
            let typesets = self.typesets_paragraphs_here();
            let in_math = self.in_source_math();
            let in_list = typesets || self.in_box_builder() || in_math;
            if matches!(action, Dispatch::Primitive(p) if p.is_last_item_query()) {
                self.box_execution_boundary(token.origin)?;
                self.report_illegal_mode_or_error(token)?;
                continue;
            }
            if let Some(recovery) = self.runtime.active_error_recovery()
                && in_list
                && matches!(token.kind, TexTokenKind::Character(_, CatCode::Parameter))
            {
                self.box_execution_boundary(token.origin)?;
                self.report_illegal_mode(token, recovery)?;
                continue;
            }
            if in_list
                && matches!(
                    token.kind,
                    TexTokenKind::Character(_, CatCode::AlignmentTab)
                )
            {
                self.recover_alignment_delimiter(token)?;
                continue;
            }
            if let Dispatch::Primitive(Primitive::Alignment(command)) = action {
                if command == alignments::Command::Halign
                    && (self.recover_display_alignment_group(token)?
                        || self.head_for_vertical_mode(token, Primitive::Alignment(command))?)
                {
                    continue;
                }
                if command == alignments::Command::Valign
                    && !in_math
                    && typesets
                    && self
                        .boxes
                        .active
                        .last()
                        .is_none_or(|builder| builder.kind != boxes::BoxKind::Horizontal)
                {
                    // WEB's vertical-mode valign case backs up the primitive
                    // and runs new_graf(true), including everypar, first.
                    self.back_input(token)?;
                    self.execute_paragraph_command(boxes::Command::Indent, token.origin, false)?;
                    continue;
                }
                self.execute_alignment_command(command, token)?;
                continue;
            }
            if self.prepare_source_math_token(token, frozen)? {
                continue;
            }
            if self.prepare_source_paragraph_token(token, frozen)? {
                continue;
            }
            let origin = token.origin;
            let mut output = token;
            match action {
                Dispatch::Primitive(primitive) => match primitive {
                    Primitive::Math(math_execution::Command::Nonscript) => {
                        return Err(self.source_map.error(origin, "Missing $ inserted"));
                    }
                    Primitive::ExplicitSpace => {
                        output.kind = TexTokenKind::Control(self.intern(" "))
                    }
                    Primitive::Math(math_execution::Command::Choice) => {
                        output.kind = TexTokenKind::Control(self.intern("mathchoice"));
                    }
                    Primitive::Extra(primitives::Command::Char) => {
                        let value = self.read_integer(origin)?;
                        output.kind = TexTokenKind::Character(
                            self.extra_character(value, origin)?,
                            CatCode::Other,
                        );
                    }
                    Primitive::Box(command)
                        if command.executable()
                            && self.execute_paragraph_primitive_here(command) =>
                    {
                        self.check_native_primitive_callback(primitive, origin)?;
                        self.execute_box(command, token, false)?;
                        self.complete_primitive_assignment(primitive)?;
                        continue;
                    }
                    Primitive::Image(command) => {
                        self.box_execution_boundary(origin)?;
                        self.execute_image(command, origin)?;
                        continue;
                    }
                    Primitive::Endcsname => {
                        self.recover_extra_delimiter(primitive, origin, "unexpected \\endcsname")?;
                        continue;
                    }
                    Primitive::Stream(command) if !command.executable() => {}
                    Primitive::Mark(command) if command.expandable() => {}
                    Primitive::Expansion(command) if !command.internal_integer() => {}
                    Primitive::Dimension(command) if !command.executable() => {}
                    Primitive::Extra(command) if !command.executable() => {}
                    Primitive::Callback(_)
                    | Primitive::Parameter(_)
                    | Primitive::Runtime(_)
                    | Primitive::Page(_)
                    | Primitive::PdfLink(_)
                    | Primitive::PdfGraphics(_)
                    | Primitive::PdfSavePos(_)
                    | Primitive::Character(_)
                    | Primitive::Stream(_)
                    | Primitive::Font(_)
                    | Primitive::Insertion(_)
                    | Primitive::Mark(_)
                    | Primitive::Hyphenation(_)
                    | Primitive::Expansion(_)
                    | Primitive::Dimension(_)
                    | Primitive::Latex(_)
                    | Primitive::Extra(_)
                    | Primitive::Def
                    | Primitive::Gdef
                    | Primitive::Edef
                    | Primitive::Xdef
                    | Primitive::Long
                    | Primitive::Outer
                    | Primitive::Protected
                    | Primitive::Newcommand
                    | Primitive::Renewcommand
                    | Primitive::Providecommand
                    | Primitive::Newenvironment
                    | Primitive::Renewenvironment
                    | Primitive::Let
                    | Primitive::Catcode
                    | Primitive::Global
                    | Primitive::Begingroup
                    | Primitive::Endgroup
                    | Primitive::Relax
                    | Primitive::NoexpandRelax
                    | Primitive::Count
                    | Primitive::Newcount
                    | Primitive::Advance
                    | Primitive::Multiply
                    | Primitive::Divide
                    | Primitive::Include
                    | Primitive::Makeatletter
                    | Primitive::Makeatother => {
                        if matches!(
                            primitive,
                            Primitive::Runtime(runtime::Command::End | runtime::Command::Dump)
                        ) {
                            if matches!(self.semantic_mode(), boxes::SemanticMode::InternalVertical)
                            {
                                self.report_illegal_mode_or_error(token)?;
                                continue;
                            }
                            self.runtime.stop_token = Some(token);
                        }
                        self.execute_primitive(primitive, token, false)?;
                        if keep_groups {
                            let group = match primitive {
                                Primitive::Begingroup => Some("begingroup"),
                                Primitive::Endgroup => Some("endgroup"),
                                _ => None,
                            };
                            if let Some(name) = group {
                                return Ok(Some(TexToken {
                                    kind: TexTokenKind::Control(self.intern(name)),
                                    origin,
                                }));
                            }
                        }
                        continue;
                    }
                    _ => {}
                },
                Dispatch::MathCharacter(value) => output.kind = TexTokenKind::MathCharacter(value),
                Dispatch::CharacterCode(code) => {
                    output.kind = TexTokenKind::Character(
                        char::from_u32(code).expect("validated character code"),
                        CatCode::Other,
                    );
                }
                Dispatch::Font(id) => {
                    self.box_execution_boundary(origin)?;
                    self.select_font(id, false, origin)?;
                    self.complete_font_assignment()?;
                    continue;
                }
                Dispatch::CountRegister(index) => {
                    self.box_execution_boundary(origin)?;
                    self.assign_count(index, false, origin)?;
                    self.complete_assignment()?;
                    continue;
                }
                Dispatch::TokenRegister(index) => {
                    self.box_execution_boundary(origin)?;
                    self.assign_toks(index, false, token)?;
                    self.complete_assignment()?;
                    continue;
                }
                Dispatch::MeasurementRegister(kind, index) => {
                    self.box_execution_boundary(origin)?;
                    self.assign_measurement(kind, index, false, origin)?;
                    self.complete_assignment()?;
                    continue;
                }
                Dispatch::Emit | Dispatch::Frozen => {}
            }
            if (!frozen || keep_groups)
                && let TexTokenKind::Control(id) = output.kind
            {
                let name = self.name(id);
                // Group markers were returned by execution above. An unresolved
                // control with the same spelling cannot also be a marker.
                if keep_groups && matches!(name, "begingroup" | "endgroup") {
                    return Err(self.source_map.error(
                        token.origin,
                        format!("unsupported mathematical command \\{name}"),
                    ));
                }
                if !frozen && (matches!(name, "protected" | "unless") || name.starts_with("if")) {
                    return Err(self
                        .source_map
                        .error(token.origin, format!("unsupported TeX primitive \\{name}")));
                }
            }
            if let Some(token) = self.emit_token(output)? {
                return Ok(Some(token));
            }
        }
    }

    /// Validate the unread tail after `\end{document}` without executing it.
    /// A physical blank line may already have become a `\par` token.
    pub fn finish_document(&mut self) -> Result<(), CompileError> {
        self.disable_end_of_file_hooks();
        while let Some(token) = self.next_raw()? {
            match token.kind {
                TexTokenKind::Space => {}
                kind if self.is_paragraph_token(kind)
                    && token.origin.expansion.is_none()
                    && (token.origin.span.start == token.origin.span.end
                        || self.source_map.source_slice(token.origin.span).is_some_and(
                            |tail| tail.starts_with('\n') || tail.starts_with('\r'),
                        )) => {}
                _ => {
                    return Err(self
                        .source_map
                        .error(token.origin, "unexpected content after \\end{document}"));
                }
            }
        }
        if let Some(conditional) = self.conditionals.last() {
            return Err(self
                .source_map
                .error(conditional.origin, "unclosed TeX conditional"));
        }
        if let Some(group) = self.groups.last() {
            return Err(self.source_map.error(group.origin, "unclosed TeX group"));
        }
        Ok(())
    }

    fn emit_token(&mut self, token: TexToken) -> Result<Option<TexToken>, CompileError> {
        if self.in_source_math() && self.prepare_source_math_token(token, false)? {
            return Ok(None);
        }
        self.check_native_frontend_callback(token)?;
        if self.consume_alignment_group_close(token)? {
            return Ok(None);
        }
        if self.finish_paragraph_before_group_close(token)? {
            return Ok(None);
        }
        if matches!(token.kind, TexTokenKind::Control(id) if self.name(id)=="par") {
            self.request_page_build();
        }
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => {
                self.box_execution_boundary(token.origin)?;
                self.begin_group(GroupEntry::Brace, token.origin)?;
            }
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                self.box_execution_boundary(token.origin)?;
                let kind = if self
                    .groups
                    .last()
                    .is_some_and(|group| group.kind == GroupKind::Insert)
                {
                    GroupKind::Insert
                } else {
                    GroupKind::Brace
                };
                if self.groups.is_empty() {
                    let recovery = self.runtime.active_error_recovery();
                    self.report_extra_group_close(GroupKind::Brace, recovery, token.origin)?;
                    return Ok(None);
                }
                self.end_group(kind, token.origin)?;
            }
            _ => {}
        }
        self.unproductive_expansions = 0;
        if self.consume_source_paragraph_token(token)? {
            return Ok(None);
        }
        if self.alignment_active()
            && !matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::BeginGroup | CatCode::EndGroup)
            )
        {
            self.consume_restricted_list_token(token)?;
            return Ok(None);
        }
        Ok(Some(token))
    }

    fn execute_primitive(
        &mut self,
        primitive: Primitive,
        target: TexToken,
        global: bool,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        self.check_native_primitive_callback(primitive, origin)?;
        self.box_execution_boundary(origin)?;
        let result = match primitive {
            Primitive::Callback(command) => self.execute_callback(command, origin),
            Primitive::Parameter(command) => self.execute_parameter(command, target, global),
            Primitive::Runtime(command) => self.execute_runtime(command, origin, global),
            Primitive::Character(command) => self.execute_character(command, origin, global),
            Primitive::Stream(command) => self.execute_stream(command, origin, global),
            Primitive::Font(command) => self.execute_font(command, origin, global),
            Primitive::Box(command) => self.execute_box(command, target, global),
            Primitive::Page(command) => self.execute_page(command, origin),
            Primitive::PdfGraphics(command) => self.execute_pdf_graphics(command, origin),
            Primitive::PdfLink(command) => self.execute_pdf_link(command, origin),
            Primitive::PdfSavePos(command) => self.execute_pdf_savepos(command, origin),
            Primitive::Mark(command) => self.execute_mark(command, origin),
            Primitive::Insertion(command) => self.execute_insertion(command, target),
            Primitive::Alignment(command) => self.execute_alignment_command(command, target),
            Primitive::Hyphenation(command) => self.execute_hyphenation(command, origin),
            Primitive::Expansion(command) => {
                self.assign_expansion_parameter(command, global, origin)
            }
            Primitive::Protected => {
                self.prefixed_assignment_flags(global, false, true, false, origin)
            }
            Primitive::Dimension(command) => self.execute_dimension(command, origin, global),
            Primitive::Latex(command) => {
                if global {
                    return Err(self.source_map.error(
                        origin,
                        "global prefix is not valid for a class/package command",
                    ));
                }
                self.execute_latex(command, origin)
            }
            Primitive::Extra(command) => self.execute_extra(command, target, global),
            Primitive::Def | Primitive::Gdef | Primitive::Edef | Primitive::Xdef => self.define(
                global || matches!(primitive, Primitive::Gdef | Primitive::Xdef),
                matches!(primitive, Primitive::Edef | Primitive::Xdef),
                false,
                false,
                false,
                origin,
            ),
            Primitive::Long => self.prefixed_assignment(global, true, origin),
            Primitive::Outer => self.prefixed_assignment_flags(global, false, false, true, origin),
            Primitive::Newcommand | Primitive::Renewcommand | Primitive::Providecommand => {
                self.latex_define(primitive, origin)
            }
            Primitive::Newenvironment | Primitive::Renewenvironment => {
                self.latex_environment(primitive, origin)
            }
            Primitive::Let => self.assign_let(global, origin),
            Primitive::Catcode => self.assign_catcode(global, origin),
            Primitive::Count => {
                let index = self.read_count_index(origin)?;
                self.assign_count(index, global, origin)
            }
            Primitive::Newcount => self.new_count(origin),
            Primitive::Advance | Primitive::Multiply | Primitive::Divide => {
                self.arithmetic(primitive, global, origin)
            }
            Primitive::Global => self.prefixed_assignment(true, false, origin),
            Primitive::Begingroup => self.begin_group(GroupEntry::Explicit, origin),
            Primitive::Endgroup => {
                if self.groups.is_empty() {
                    let recovery = self.runtime.active_error_recovery();
                    self.report_extra_group_close(GroupKind::Explicit, recovery, origin)
                } else if self.recover_group_close(target, Some(GroupKind::Explicit))? {
                    Ok(())
                } else {
                    self.end_group(GroupKind::Explicit, origin)
                }
            }
            Primitive::Relax | Primitive::NoexpandRelax => Ok(()),
            Primitive::Include => self.execute_input(origin, true),
            Primitive::Makeatletter | Primitive::Makeatother => self.assign_catcode_value(
                '@',
                if primitive == Primitive::Makeatletter {
                    CatCode::Letter
                } else {
                    CatCode::Other
                },
                false,
                origin,
            ),
            _ => Err(self
                .source_map
                .error(origin, "expansion primitive used as an assignment")),
        };
        result?;
        self.complete_primitive_assignment(primitive)
    }

    fn read_filename(&mut self, origin: Origin, context: &str) -> Result<String, CompileError> {
        self.scan_filename(|engine| engine.read_filename_inner(origin, context))
    }

    fn read_filename_inner(
        &mut self,
        origin: Origin,
        context: &str,
    ) -> Result<String, CompileError> {
        const LIMIT: usize = 4096;
        let first = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, format!("missing {context}")))?;
        let mut name = String::new();
        if matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            // Web2C expands a balanced token list and prints it with spaces enabled.
            let tokens = self.collect_live_expanded_list_limited(origin, true, context, LIMIT)?;
            for token in tokens {
                self.append_write_token(&mut name, token.kind, true, true);
                if name.len() > LIMIT {
                    return Err(self
                        .source_map
                        .error(origin, format!("{context} exceeds {LIMIT} bytes")));
                }
            }
            name.retain(|ch| ch != '"');
        } else {
            let mut quoted = false;
            let mut current = Some(first);
            while let Some(token) = current {
                let ch = match token.kind {
                    TexTokenKind::Character(ch, _) => ch,
                    TexTokenKind::Space => ' ',
                    _ => {
                        self.unread(token);
                        break;
                    }
                };
                match ch {
                    '"' => quoted = !quoted,
                    ' ' if !quoted || self.filename_line_ended() => break,
                    _ => name.push(ch),
                }
                if name.len() > LIMIT {
                    return Err(self
                        .source_map
                        .error(origin, format!("{context} exceeds {LIMIT} bytes")));
                }
                current = self.next_expanded_token()?.map(|(token, _)| token);
            }
        }
        if name.is_empty() || name.contains('\0') {
            return Err(self.source_map.error(
                origin,
                format!("{context} must be nonempty and contain no NUL"),
            ));
        }
        self.host_filename(name, origin)
    }

    // A physical endline terminates a quoted name. Spaces from token lists do not.
    fn filename_line_ended(&self) -> bool {
        self.synthetic_endline_consumed
            && self.diagnostic_backup.is_none()
            && self.diagnostic_frame.is_none()
            && matches!(self.frames.last(), None | Some(InputFrame::File(_)))
    }

    fn host_filename(&self, name: String, origin: Origin) -> Result<String, CompileError> {
        if self.input_mode == TexInputMode::Unicode {
            return Ok(name);
        }
        let bytes = name
            .chars()
            .map(|ch| u8::try_from(ch as u32))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                self.source_map.error(
                    origin,
                    "classic byte filename contains a non-byte character",
                )
            })?;
        String::from_utf8(bytes).map_err(|_| {
            self.source_map.error(
                origin,
                "classic byte filename is not valid UTF-8 for this host",
            )
        })
    }

    fn scan_filename<T>(
        &mut self,
        scan: impl FnOnce(&mut Self) -> Result<T, CompileError>,
    ) -> Result<T, CompileError> {
        let saved = std::mem::replace(&mut self.scanning_input_name, true);
        let result = scan(self);
        self.scanning_input_name = saved;
        result
    }

    fn expand_input(&mut self, token: TexToken) -> Result<(), CompileError> {
        if self.scanning_input_name {
            // WEB name_in_progress leaves the next input command behind a
            // frozen relax. The file just scanned may redefine that command.
            let relax = self.delay_with_relax(token)?;
            return self.push_replay(vec![relax], false, token.origin);
        }
        self.execute_input(token.origin, false)
    }

    fn execute_input(&mut self, origin: Origin, include: bool) -> Result<(), CompileError> {
        let name = self.read_filename(origin, "input filename")?;
        self.open_input(&name, origin, include)
    }

    /// Load a host-selected file at the current execution position, preserving
    /// the lazy tokenizer and scoped state. Used by the frontend package loader.
    pub fn input_file(&mut self, name: &str, origin: Origin) -> Result<(), CompileError> {
        self.open_input(name, origin, false)
    }

    /// Package source is scanned with `@` as a letter; the caller's category is
    /// restored when that source closes, without grouping package definitions.
    pub fn input_package(&mut self, name: &str, origin: Origin) -> Result<(), CompileError> {
        self.open_input(name, origin, false)?;
        let saved = self.catcode('@');
        let Some(InputFrame::File(file)) = self.frames.last_mut() else {
            unreachable!("package input adds a file frame")
        };
        file.restore_at_catcode = Some(saved);
        self.set_catcode('@', CatCode::Letter);
        Ok(())
    }

    /// Defer additional package requests until the current file has finished.
    /// The frontend calls this before opening the first package in a list.
    pub fn queue_packages(&mut self, names: &[&str], origin: Origin) -> Result<(), CompileError> {
        let command = self.intern("RequirePackage");
        let mut tokens = Vec::new();
        for name in names {
            if name.is_empty() || name.len() > 4096 {
                return Err(self
                    .source_map
                    .error(origin, "package name must contain 1..4096 bytes"));
            }
            tokens.push(TexToken {
                kind: TexTokenKind::Control(command),
                origin,
            });
            tokens.push(TexToken {
                kind: TexTokenKind::Character('{', CatCode::BeginGroup),
                origin,
            });
            tokens.extend(name.chars().map(|ch| TexToken {
                kind: TexTokenKind::Character(ch, CatCode::Other),
                origin,
            }));
            tokens.push(TexToken {
                kind: TexTokenKind::Character('}', CatCode::EndGroup),
                origin,
            });
        }
        self.push_replay(tokens, false, origin)
    }

    fn open_input(
        &mut self,
        name: &str,
        origin: Origin,
        include: bool,
    ) -> Result<(), CompileError> {
        self.check_input_depth(origin)?;
        self.check_file_snapshot_capacity(origin)?;
        let staged = if name == "latech-kernel.ltx" && self.runtime.native_bootstrap {
            None
        } else {
            self.load_generated_input(name, origin)?
        };
        let generated = staged.is_some();
        let current_path = &self.source_map.sources[self.physical_source_index()].path;
        // Embedded runtime sources have no host directory. Their dependencies
        // resolve against the root project rather than an invented local path.
        let parent = if current_path.starts_with("latech:") {
            &self.source_map.sources[self.source_map.main_source].path
        } else {
            current_path
        };
        let native = self
            .runtime
            .native_bootstrap
            .then(|| builtin_input(name))
            .flatten();
        let loaded = match (name, native, staged) {
            (_, _, Some(source)) => source.into(),
            // The native article profile deliberately pins its own bootstrap.
            ("latech-kernel.ltx", Some(source), None) => source.into(),
            (_, native, None) => {
                match self
                    .provider
                    .as_mut()
                    .map(|provider| match self.input_mode {
                        TexInputMode::ClassicBytes => provider.try_load_source(parent, name),
                        TexInputMode::Unicode => provider
                            .try_load(parent, name)
                            .map(|source| source.map(Into::into)),
                    }) {
                    Some(Ok(Some(source))) => source,
                    Some(Err(message)) => return Err(self.source_map.error(origin, message)),
                    Some(Ok(None)) | None => native
                        .ok_or_else(|| {
                            self.source_map.error(
                                origin,
                                format!("input {name:?} was not found in the configured project"),
                            )
                        })?
                        .into(),
                }
            }
        };
        if loaded.path == *current_path || self.frames.iter().any(|frame| {
            matches!(frame, InputFrame::File(file) if file.pseudo_input.is_none() && self.source_map.sources[file.source_index].path == loaded.path)
        }) {
            return Err(self.source_map.error(origin, format!("input cycle involving '{}'", loaded.path)));
        }
        let page_break = include.then(|| TexToken {
            kind: TexTokenKind::Control(self.intern("newpage")),
            origin,
        });
        self.push_file_input(loaded, None, page_break, origin)?;
        if generated {
            self.source_map.generated_sources.push(self.source_index);
        }
        self.trace_input_open(origin)
    }

    fn check_input_depth(&self, origin: Origin) -> Result<(), CompileError> {
        if self
            .frames
            .iter()
            .filter(|frame| matches!(frame, InputFrame::File(_)))
            .count()
            >= MAX_INPUT_DEPTH
        {
            return Err(self
                .source_map
                .error(origin, "input nesting depth exceeded"));
        }
        Ok(())
    }

    fn check_file_snapshot_capacity(&self, origin: Origin) -> Result<(), CompileError> {
        if self.source_map.sources.len() - self.source_map.pseudo_sources.len() >= MAX_INPUT_FILES {
            return Err(self.source_map.error(origin, "input file count exceeded"));
        }
        Ok(())
    }

    fn physical_source_index(&self) -> usize {
        self.pseudo_input
            .as_ref()
            .map_or(self.source_index, |input| input.physical_source)
    }

    fn push_file_input(
        &mut self,
        loaded: InputSnapshot,
        pseudo_input: Option<Box<pseudo_input::Input>>,
        page_break: Option<TexToken>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if loaded.text.len() > MAX_INPUT_BYTES.saturating_sub(self.input_bytes) {
            return Err(self
                .source_map
                .error(origin, "input source byte budget exceeded"));
        }
        let needed =
            1 + usize::from(self.lookahead.is_some()) + 2 * usize::from(page_break.is_some());
        if self.frames.len() + needed > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "input expansion depth exceeded"));
        }
        // A pending parent token must remain behind the file frame, including
        // when a filename terminator was scanned from a macro replacement.
        self.back_up_lookahead();
        if let Some(token) = page_break {
            self.push_replay(vec![token], false, origin)?;
        }
        self.begin_input_scope(origin)?;
        self.frames.push(InputFrame::File(Box::new(FileFrame {
            source: self.source.clone(),
            cursor: self.cursor,
            limit: self.source_limit,
            base: self.source_base,
            source_index: self.source_index,
            line_state: self.line_state,
            restore_at_catcode: None,
            synthetic_endline_consumed: self.synthetic_endline_consumed,
            input_line: self.input_line,
            pseudo_input: std::mem::replace(&mut self.pseudo_input, pseudo_input),
        })));
        self.input_bytes += loaded.text.len();
        self.source_base = self.source_map.next_base();
        self.source_index = self.source_map.sources.len();
        self.source_limit = loaded.text.len();
        self.synthetic_endline_consumed = false;
        self.input_line = None;
        self.source_map.push_source(
            loaded.path,
            loaded.text.clone(),
            Span {
                start: self.source_base,
                end: self.source_base + loaded.text.len(),
            },
            Some(origin),
        );
        if self.pseudo_input.is_some() {
            self.source_map.pseudo_sources.push(self.source_index);
        }
        self.source = loaded.text;
        self.cursor = 0;
        self.line_state = LineState::NewLine;
        if let Some(token) = page_break {
            self.push_replay(vec![token], false, origin)?;
        }
        Ok(())
    }

    fn end_input(&mut self) {
        self.request_end_input();
    }

    fn prefixed_assignment(
        &mut self,
        global: bool,
        long: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.prefixed_assignment_flags(global, long, false, false, origin)
    }
    fn prefixed_assignment_flags(
        &mut self,
        mut global: bool,
        mut long: bool,
        mut protected: bool,
        mut outer: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let (next, primitive) = loop {
            let next = self.next_nonspace_nonrelax()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "expected assignment after prefix")
            })?;
            if self.command_trace >= TraceLevel::Prefixes {
                self.trace_executed_command(next)?;
            }
            match self.primitive_meaning(next.kind) {
                Some(Primitive::Global) => global = true,
                Some(Primitive::Long) => long = true,
                Some(Primitive::Outer) => outer = true,
                Some(Primitive::Protected) => protected = true,
                Some(
                    primitive @ (Primitive::Def
                    | Primitive::Gdef
                    | Primitive::Edef
                    | Primitive::Xdef),
                ) => {
                    self.define(
                        global || matches!(primitive, Primitive::Gdef | Primitive::Xdef),
                        matches!(primitive, Primitive::Edef | Primitive::Xdef),
                        long,
                        protected,
                        outer,
                        next.origin,
                    )?;
                    return self.complete_assignment();
                }
                primitive => break (next, primitive),
            }
        };
        let assignment = match primitive {
            // Opening and closing input streams are non-prefixable in TeX.
            Some(Primitive::Stream(streams::Command::Openin | streams::Command::Closein)) => false,
            Some(Primitive::Stream(command)) => command.assignment(),
            _ => self.starts_assignment(next.kind),
        };
        if !assignment || long || protected || outer {
            let unsupported = primitive.is_none()
                && matches!(
                    next.kind,
                    TexTokenKind::Control(_) | TexTokenKind::Active(_)
                )
                && !assignment
                && self.character_code(next.kind).is_none()
                && self.math_character_meaning(next.kind).is_none();
            let Some(recovery) = self
                .runtime
                .active_error_recovery()
                .filter(|_| !unsupported)
            else {
                let message = if primitive.is_some() {
                    "prefix must precede a supported definition or assignment"
                } else {
                    "prefix must precede an assignment"
                };
                return Err(self.source_map.error(next.origin, message));
            };
            if !assignment {
                self.unread(next);
                self.lookahead_frozen = false;
                self.diagnostic_frame = None;
                return self.report_invalid_prefix(
                    next,
                    diagnostics::PrefixError::NonAssignment,
                    protected,
                    recovery,
                );
            }
            self.report_invalid_prefix(
                next,
                diagnostics::PrefixError::DefinitionOnly,
                protected,
                recovery,
            )?;
        }
        if let Some(primitive) = primitive {
            return self.execute_primitive(primitive, next, global);
        }
        if let Some(id) = self.font_meaning(next.kind) {
            self.select_font(id, global, next.origin)?;
            return self.complete_font_assignment();
        }
        if let Some((kind, index)) = self.measurement_meaning(next.kind) {
            self.assign_measurement(kind, index, global, next.origin)?;
        } else if let Some(index) = self.count_meaning(next.kind) {
            self.assign_count(index, global, next.origin)?;
        } else if let Some(index) = self.tok_meaning(next.kind) {
            self.assign_toks(index, global, next)?;
        } else {
            return Err(self
                .source_map
                .error(next.origin, "prefix must precede an assignment"));
        }
        self.complete_assignment()
    }

    pub(super) fn collecting_definition_tokens(&self) -> bool {
        self.definition_depth != 0
            && self.expanded_token_depth == self.definition_scanner_depth
            && self.expand_after_depth == 0
    }
    fn next_expanded_token(&mut self) -> Result<Option<(TexToken, bool)>, Box<CompileError>> {
        Ok(self
            .next_expanded_token_in(ExpansionMode::Normal)?
            .map(|(token, action)| (token, matches!(action, Dispatch::Frozen))))
    }

    fn next_expanded_token_in(
        &mut self,
        mode: ExpansionMode,
    ) -> Result<Option<(TexToken, Dispatch)>, Box<CompileError>> {
        if self.expanded_token_depth >= MAX_EXPANSION_DEPTH {
            let at = self.source_base + self.cursor;
            return Err(self
                .source_map
                .error(
                    Origin {
                        span: Span { start: at, end: at },
                        expansion: None,
                    },
                    "nested expansion scanner depth exceeded",
                )
                .into());
        }
        if let Some(token) = self.next_direct_frame_token()? {
            return Ok(Some(token));
        }
        self.expanded_token_depth += 1;
        let result = self.next_expanded_token_inner(mode);
        self.expanded_token_depth -= 1;
        if matches!(result, Ok(Some(_))) {
            // An assignment or internal-value scanner consumes these tokens
            // too. Useful execution need not emit document text (INITEX builds
            // large tables entirely through assignments). Pure expansion
            // cycles remain bounded, as does total job work.
            self.unproductive_expansions = 0;
        }
        result
    }

    /// Emit a token already sitting in a replacement, argument or replay frame.
    /// These tokens cannot invoke a control-sequence binding, so scanning them
    /// through the generic raw-token dispatcher only repeats its bookkeeping.
    #[inline(always)]
    fn next_direct_frame_token(
        &mut self,
    ) -> Result<Option<(TexToken, Dispatch)>, Box<CompileError>> {
        if self.lookahead.is_some() || self.alignment_active() {
            return Ok(None);
        }
        let (token, frozen, finished) = match self.frames.last_mut() {
            Some(
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                }
                | InputFrame::BodyMany {
                    definition,
                    index,
                    trace,
                    ..
                },
            ) => {
                let at = *index as usize;
                let Some(&BodyItem::Token(mut token)) = definition.body.get(at) else {
                    return Ok(None);
                };
                if !direct_frame_kind(token.kind) {
                    return Ok(None);
                }
                *index += 1;
                token.origin.expansion = Some(*trace);
                (token, false, *index as usize == definition.body.len())
            }
            Some(InputFrame::Argument {
                tokens,
                index,
                trace,
                ..
            }) => {
                let Some(&token) = tokens.get(*index) else {
                    return Ok(None);
                };
                if !direct_frame_kind(token.kind) {
                    return Ok(None);
                }
                *index += 1;
                let mut token = token;
                token.origin.expansion = Some(*trace);
                (token, false, *index == tokens.len())
            }
            Some(InputFrame::Replay {
                tokens,
                index,
                frozen,
            }) => {
                let Some(&token) = tokens.get(*index) else {
                    return Ok(None);
                };
                if !direct_frame_kind(token.kind) {
                    return Ok(None);
                }
                let frozen = *frozen;
                *index += 1;
                (token, frozen, *index == tokens.len())
            }
            _ => return Ok(None),
        };
        self.converted_alias = None;
        self.raw_noexpand = false;
        self.diagnostic_backup = None;
        if finished {
            self.diagnostic_frame = self.frames.pop();
        } else {
            self.diagnostic_frame = None;
        }
        self.raw_frozen = frozen;
        self.raw_tokens += 1;
        if self.raw_tokens > self.next_token_check {
            self.check_execution(token.origin)?;
        }
        // Useful execution consumes these tokens, so reset the cycle guard
        // exactly as the generic expanded-token reader does on a returned token.
        self.unproductive_expansions = 0;
        let action = if frozen {
            Dispatch::Frozen
        } else {
            match token.kind {
                TexTokenKind::Font(id) => Dispatch::Font(id),
                TexTokenKind::MathCharacter(code) => Dispatch::MathCharacter(code),
                _ => Dispatch::Emit,
            }
        };
        Ok(Some((token, action)))
    }

    fn next_expanded_token_inner(
        &mut self,
        mode: ExpansionMode,
    ) -> Result<Option<(TexToken, Dispatch)>, Box<CompileError>> {
        loop {
            let raw = self.next_raw();
            let token = match raw {
                Ok(Some(ref token)) => token,
                Ok(None) => return Ok(None),
                Err(error) => return Err(error),
            };
            if self.raw_frozen || self.raw_noexpand {
                return Ok(Some((*token, Dispatch::Frozen)));
            }
            let key = match token.kind {
                TexTokenKind::Control(id) => Key::Control(id),
                TexTokenKind::Active(ch) => Key::Active(ch),
                TexTokenKind::Font(id) => return Ok(Some((*token, Dispatch::Font(id)))),
                TexTokenKind::MathCharacter(code) => {
                    return Ok(Some((*token, Dispatch::MathCharacter(code))));
                }
                _ => return Ok(Some((*token, Dispatch::Emit))),
            };
            if self.command_trace >= TraceLevel::Expansion {
                self.trace_expansion(*token, false)?;
            }
            match self.bindings.get(&key) {
                None | Some(Meaning::Undefined) => {
                    if !self.recover_undefined_control(token.origin)? {
                        return Ok(Some((*token, Dispatch::Emit)));
                    }
                }
                Some(Meaning::Macro(definition)) => {
                    if definition.protected
                        && (mode == ExpansionMode::StopAtProtected
                            || self.collecting_definition_tokens())
                    {
                        return Ok(Some((*token, Dispatch::Frozen)));
                    }
                    let execute = mode == ExpansionMode::Execute;
                    self.expand(key, token.origin, Rc::clone(definition), execute)?;
                }
                Some(&Meaning::Token(kind)) => {
                    // Saved token lists retain the control token so later
                    // rebinding remains visible.
                    if self.collecting_definition_tokens() {
                        return Ok(Some((*token, Dispatch::Frozen)));
                    }
                    self.converted_alias = Some((*token, kind));
                    return Ok(Some((
                        TexToken {
                            kind,
                            origin: token.origin,
                        },
                        Dispatch::Frozen,
                    )));
                }
                Some(&Meaning::Primitive(Primitive::Noexpand)) => {
                    self.push_noexpand(token.origin)?;
                }
                Some(&Meaning::Primitive(Primitive::Expandafter)) => {
                    self.expand_after(token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Csname)) => {
                    let result = self.scan_csname(token.origin)?;
                    self.push_backed_token(result)?;
                }
                Some(&Meaning::Primitive(Primitive::Unless)) => {
                    self.start_unless_conditional(token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Runtime(command))) if command.expandable() => {
                    self.expand_runtime(command, token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Utility(command))) => {
                    self.expand_utility(command, token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Mark(command))) if command.expandable() => {
                    self.expand_mark(command, token.origin)?
                }
                Some(&Meaning::Primitive(alignments::END_TEMPLATE)) => {
                    return Ok(Some((
                        self.expanded_alignment_end(token.origin)?,
                        Dispatch::Primitive(alignments::ENDV),
                    )));
                }
                Some(&Meaning::Primitive(Primitive::The)) => {
                    self.expand_the(token.origin)?;
                }
                Some(&Meaning::Primitive(Primitive::Latex(command))) if command.expandable() => {
                    self.execute_latex(command, token.origin)?;
                }
                Some(&Meaning::Primitive(Primitive::Extra(command))) if command.expandable() => {
                    self.expand_extra(command, token.origin)?;
                }
                Some(&Meaning::Primitive(Primitive::Expansion(command)))
                    if command.expandable() =>
                {
                    self.expand_conversion(command, token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Font(command))) if command.expandable() => {
                    self.expand_fontname(token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Number)) => {
                    self.expand_number(token.origin)?;
                }
                Some(&Meaning::Primitive(Primitive::Input)) => self.expand_input(*token)?,
                Some(&Meaning::Primitive(Primitive::Endinput)) => self.end_input(),
                Some(&Meaning::Primitive(Primitive::Scantokens)) => {
                    self.expand_scantokens(token.origin)?
                }
                Some(&Meaning::Primitive(primitive)) if conditionals::boolean_test(primitive) => {
                    self.start_conditional(primitive, token.origin)?
                }
                Some(&Meaning::Primitive(Primitive::Ifcase)) => self.start_case(token.origin)?,
                Some(&Meaning::Primitive(
                    delimiter @ (Primitive::Or | Primitive::Else | Primitive::Fi),
                )) => {
                    if let Some(relax) = self.expand_conditional_delimiter(delimiter, *token)? {
                        // This path returns the inserted token directly. If a number
                        // scanner backs it up, the next read gets its own context.
                        self.diagnostic_frame = None;
                        self.diagnostic_backup = Some(SingleTokenContext::Inserted(relax));
                        return Ok(Some((relax, Dispatch::Primitive(Primitive::Relax))));
                    }
                }
                Some(&Meaning::Primitive(command)) => {
                    return Ok(Some((*token, Dispatch::Primitive(command))));
                }
                Some(&Meaning::MathCharacter(value)) => {
                    return Ok(Some((*token, Dispatch::MathCharacter(value))));
                }
                Some(&Meaning::CharacterCode(code)) => {
                    return Ok(Some((*token, Dispatch::CharacterCode(code))));
                }
                Some(&Meaning::Font(id)) => return Ok(Some((*token, Dispatch::Font(id)))),
                Some(&Meaning::CountRegister(index)) => {
                    return Ok(Some((*token, Dispatch::CountRegister(index))));
                }
                Some(&Meaning::TokenRegister(index)) => {
                    return Ok(Some((*token, Dispatch::TokenRegister(index))));
                }
                Some(&Meaning::MeasurementRegister(kind, index)) => {
                    return Ok(Some((*token, Dispatch::MeasurementRegister(kind, index))));
                }
            }
        }
    }

    fn push_replay(
        &mut self,
        tokens: Vec<TexToken>,
        frozen: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if tokens.is_empty() {
            return Ok(());
        }
        self.finish_depleted_frames()?;
        self.prepare_replay(origin)?;
        self.frames.push(InputFrame::Replay {
            tokens: tokens.into(),
            index: 0,
            frozen,
        });
        Ok(())
    }

    fn back_up_lookahead(&mut self) {
        if let Some(token) = self.lookahead.take() {
            self.frames.push(InputFrame::BackedUp {
                token,
                frozen: self.lookahead_frozen,
            });
        }
    }

    fn prepare_replay(&mut self, origin: Origin) -> Result<(), CompileError> {
        let needed = 1 + usize::from(self.lookahead.is_some());
        if self.frames.len() + needed > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "macro expansion depth exceeded"));
        }
        self.back_up_lookahead();
        Ok(())
    }

    fn expand_after(&mut self, origin: Origin) -> Result<(), CompileError> {
        let saved_depth = self.expand_after_depth;
        let result = self.expand_after_inner(origin);
        self.expand_after_depth = saved_depth;
        result
    }

    fn back_list(&mut self, mut tokens: Vec<TexToken>, origin: Origin) -> Result<(), CompileError> {
        // TeX drops exhausted input before backing up a token list.
        self.diagnostic_backup = None;
        self.diagnostic_frame = None;
        if tokens.len() == 1 {
            return self.back_input(tokens[0]);
        }
        self.finish_depleted_frames()?;
        self.prepare_replay(origin)?;
        for token in tokens.iter_mut().rev() {
            *token = self.alignment_back_token(*token);
        }
        self.frames.push(InputFrame::BackedList {
            tokens: tokens.into(),
            index: 0,
        });
        Ok(())
    }

    fn back_input(&mut self, token: TexToken) -> Result<(), CompileError> {
        // WEB back_input discards exhausted lists, including an empty
        // replacement left by expandafter, but not a closing v_template.
        self.finish_depleted_frames()?;
        self.prepare_replay(token.origin)?;
        let token = self.alignment_back_token(token);
        self.push_backed_token(token)
    }

    fn expand_after_inner(&mut self, mut origin: Origin) -> Result<(), CompileError> {
        let mut deferred = Vec::new();
        let (first, second, binding) = loop {
            if self.expand_after_depth >= MAX_EXPANSION_DEPTH {
                return Err(self
                    .source_map
                    .error(origin, "\\expandafter nesting depth exceeded"));
            }
            self.expand_after_depth += 1;
            let first = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing first token after \\expandafter")
            })?;
            let second = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing second token after \\expandafter")
            })?;
            let key = match second.kind {
                TexTokenKind::Control(id) => Some(Key::Control(id)),
                TexTokenKind::Active(ch) => Some(Key::Active(ch)),
                _ => None,
            };
            if self.command_trace >= TraceLevel::Expansion && !self.raw_noexpand {
                self.trace_expansion(second, false)?;
            }
            let binding = key.map(|key| (key, self.current_raw_meaning(second.kind)));
            let Some((_, Meaning::Primitive(Primitive::Expandafter))) = binding else {
                break (first, second, binding);
            };
            deferred.push(first);
            origin = second.origin;
        };
        match binding {
            Some((_, Meaning::Undefined)) if self.recover_undefined_control(second.origin)? => {}
            Some((key, Meaning::Macro(definition))) => {
                self.expand(key, second.origin, definition, false)?
            }
            Some((_, Meaning::Primitive(Primitive::Noexpand))) => {
                self.push_noexpand(second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Csname))) => {
                let result = self.scan_csname(second.origin)?;
                self.push_backed_token(result)?;
            }
            Some((_, Meaning::Primitive(Primitive::Unless))) => {
                self.start_unless_conditional(second.origin)?
            }
            Some((_, Meaning::Primitive(alignments::END_TEMPLATE))) => {
                let expanded = self.expanded_alignment_end(second.origin)?;
                self.push_backed_token(expanded)?;
            }
            Some((_, Meaning::Primitive(Primitive::The))) => {
                self.expand_the(second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Utility(command)))) => {
                self.expand_utility(command, second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Mark(command)))) if command.expandable() => {
                self.expand_mark(command, second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Runtime(command)))) if command.expandable() => {
                self.expand_runtime(command, second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Font(command)))) if command.expandable() => {
                self.expand_fontname(second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Latex(command)))) if command.expandable() => {
                self.execute_latex(command, second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Extra(command)))) if command.expandable() => {
                self.expand_extra(command, second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Expansion(command))))
                if command.expandable() =>
            {
                self.expand_conversion(command, second.origin)?
            }
            Some((_, Meaning::Primitive(Primitive::Number))) => {
                self.expand_number(second.origin)?;
            }
            Some((_, Meaning::Primitive(Primitive::Input))) => self.expand_input(second)?,
            Some((_, Meaning::Primitive(Primitive::Endinput))) => self.end_input(),
            Some((_, Meaning::Primitive(Primitive::Scantokens))) => {
                self.expand_scantokens(second.origin)?
            }
            Some((_, Meaning::Primitive(Primitive::Ifcase))) => self.start_case(second.origin)?,
            Some((
                _,
                Meaning::Primitive(delimiter @ (Primitive::Or | Primitive::Else | Primitive::Fi)),
            )) => {
                if let Some(relax) = self.expand_conditional_delimiter(delimiter, second)? {
                    self.push_replay(vec![relax], false, second.origin)?;
                }
            }
            Some((_, Meaning::Primitive(primitive))) if conditionals::boolean_test(primitive) => {
                self.start_conditional(primitive, second.origin)?
            }
            _ => self.back_input(second)?,
        }
        self.back_input(first)?;
        for token in deferred.into_iter().rev() {
            self.back_input(token)?;
        }
        Ok(())
    }

    fn scan_csname(&mut self, origin: Origin) -> Result<TexToken, CompileError> {
        let name = self.scan_csname_text(origin)?;
        let id = self.intern_scanned_name(name);
        let key = Key::Control(id);
        if matches!(self.bindings.get(&key), None | Some(Meaning::Undefined)) {
            self.assign_meaning(key, Meaning::Primitive(Primitive::Relax), false, origin)?;
        }
        Ok(TexToken {
            kind: TexTokenKind::Control(id),
            origin,
        })
    }

    fn push_backed_token(&mut self, token: TexToken) -> Result<(), CompileError> {
        self.finish_depleted_frames()?;
        if self.frames.len() >= MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(token.origin, "macro expansion depth exceeded"));
        }
        self.frames.push(InputFrame::BackedUp {
            token,
            frozen: false,
        });
        Ok(())
    }

    fn scan_csname_text(&mut self, origin: Origin) -> Result<String, CompileError> {
        let previous = self.scanning_csname;
        self.scanning_csname = true;
        let result = self.scan_csname_contents(origin);
        self.scanning_csname = previous;
        result
    }

    fn scan_csname_contents(&mut self, origin: Origin) -> Result<String, CompileError> {
        // Expansion can scan another name before this one is complete.
        let mut name = std::mem::take(&mut self.name_buffer);
        loop {
            let (token, frozen) = self
                .next_expanded_token()?
                .ok_or_else(|| self.source_map.error(origin, "missing \\endcsname"))?;
            match self.original_token_alias(token).unwrap_or(token).kind {
                TexTokenKind::Character(ch, _) => name.push(ch),
                TexTokenKind::Space => name.push(' '),
                TexTokenKind::Control(_)
                | TexTokenKind::Active(_)
                | TexTokenKind::Font(_)
                | TexTokenKind::MathCharacter(_) => {
                    if frozen || self.primitive_meaning(token.kind) != Some(Primitive::Endcsname) {
                        self.recover_missing_endcsname(token)?;
                    }
                    break;
                }
            }
        }
        Ok(name)
    }

    fn start_conditional(
        &mut self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.start_conditional_reversed(primitive, origin, false)
    }

    fn push_conditional(
        &mut self,
        primitive: Primitive,
        origin: Origin,
        reversed: bool,
    ) -> Result<usize, CompileError> {
        if self.conditionals.len() >= MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "conditional nesting depth exceeded"));
        }
        // A comparison operand can start another conditional and leave its
        // branch open. Save this node before expanding those operands, just
        // as TeX saves cond_ptr before evaluating a test.
        let saved = self.conditionals.len();
        self.conditionals.push(Conditional {
            origin,
            start: self.input_line_checkpoint(),
            type_code: conditionals::conditional_type_code(primitive, reversed)
                .expect("pushed a conditional primitive"),
            pending: true,
            in_else: false,
            test: primitive,
        });
        self.trace_conditional(primitive, origin)?;
        Ok(saved)
    }

    fn start_conditional_reversed(
        &mut self,
        primitive: Primitive,
        origin: Origin,
        reversed: bool,
    ) -> Result<(), CompileError> {
        let saved = self.push_conditional(primitive, origin, reversed)?;
        let result = match primitive {
            Primitive::Iftrue => true,
            Primitive::Iffalse => false,
            Primitive::Ifincsname => self.scanning_csname,
            Primitive::Iffontchar => self.font_character_condition(origin)?,
            Primitive::Ifcsname => {
                let name = self.scan_csname_text(origin)?;
                let id = self.name_ids.get(name.as_str()).copied();
                self.recycle_name_buffer(name);
                id.and_then(|id| self.bindings.get(&Key::Control(id)))
                    .is_some_and(|meaning| !matches!(meaning, Meaning::Undefined))
            }
            Primitive::Ifdefined => {
                let token = self.next_raw_normal()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing token after \\ifdefined")
                })?;
                let binding = match token.kind {
                    TexTokenKind::Control(id) => self.bindings.get(&Key::Control(id)),
                    TexTokenKind::Active(ch) => self.bindings.get(&Key::Active(ch)),
                    _ => None,
                };
                self.raw_noexpand
                    || binding.map_or(
                        !matches!(
                            token.kind,
                            TexTokenKind::Control(_) | TexTokenKind::Active(_)
                        ),
                        |meaning| !matches!(meaning, Meaning::Undefined),
                    )
            }
            Primitive::Ifx => {
                let first = self.next_raw_normal()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing first token after \\ifx")
                })?;
                let first_noexpand = self.raw_noexpand;
                let second = self.next_raw_normal()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing second token after \\ifx")
                })?;
                self.ifx_equal(first.kind, first_noexpand, second.kind, self.raw_noexpand)
            }
            Primitive::If | Primitive::Ifcat => {
                let first = self.next_expanded_token()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing first conditional token")
                })?;
                let first_noexpand = self.raw_noexpand;
                let second = self.next_expanded_token()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing second conditional token")
                })?;
                let second_noexpand = self.raw_noexpand;
                // Character commands compare their character/category; other
                // unexpandable controls share TeX's non-character sentinel.
                let value = |(token, frozen): (TexToken, bool), noexpand: bool| {
                    let key = match token.kind {
                        TexTokenKind::Control(id) => Some(Key::Control(id)),
                        TexTokenKind::Active(ch) => Some(Key::Active(ch)),
                        _ => None,
                    };
                    if !frozen
                        && key.is_some_and(|key| {
                            matches!(self.bindings.get(&key), None | Some(Meaning::Undefined))
                        })
                    {
                        return Err(self.source_map.error(
                            token.origin,
                            "undefined control sequence in character conditional",
                        ));
                    }
                    Ok(match token.kind {
                        TexTokenKind::Character(ch, category) => (Some(ch), Some(category)),
                        TexTokenKind::Active(ch) if noexpand => (Some(ch), Some(CatCode::Active)),
                        TexTokenKind::Space => (Some(' '), Some(CatCode::Space)),
                        _ => (None, None),
                    })
                };
                let (left, left_category) = value(first, first_noexpand)?;
                let (right, right_category) = value(second, second_noexpand)?;
                if primitive == Primitive::If {
                    left == right
                } else {
                    left_category == right_category
                }
            }
            Primitive::Ifodd => self.scan_integer(origin)? % 2 != 0,
            Primitive::Dimension(dimensions::Command::Ifdim) => {
                self.compare_operands(conditionals::Comparison::Dimension, origin)?
            }
            Primitive::Stream(streams::Command::Ifeof) => self.stream_condition(origin)?,
            Primitive::Box(command) if command.conditional() => {
                self.box_condition(command, origin)?
            }
            Primitive::Ifnum => self.compare_operands(conditionals::Comparison::Integer, origin)?,
            Primitive::Ifpdfabsnum => {
                self.compare_operands(conditionals::Comparison::AbsoluteInteger, origin)?
            }
            Primitive::Ifpdfabsdim => {
                self.compare_operands(conditionals::Comparison::AbsoluteDimension, origin)?
            }
            _ => unreachable!(),
        };
        self.finish_conditional_comparison(saved, origin)?;
        if self.command_trace >= TraceLevel::Expansion {
            self.report_traced_diagnostic(format!("{{{}}}", result != reversed), false, origin)?;
        }
        if result == reversed {
            loop {
                let (delimiter, at) = self.pass_conditional_text(origin)?;
                if self.conditionals.len() == saved + 1 {
                    match delimiter {
                        Primitive::Else => self.conditionals[saved].in_else = true,
                        Primitive::Fi => {
                            self.pop_conditional(at)?;
                        }
                        Primitive::Or => {
                            self.recover_extra_delimiter(
                                delimiter,
                                at,
                                "unexpected \\or in a boolean conditional",
                            )?;
                            continue;
                        }
                        _ => unreachable!("conditional delimiter"),
                    }
                    break;
                } else if delimiter == Primitive::Fi {
                    // This is a child left open by operand expansion. Its
                    // else/or delimiters do not belong to the saved parent.
                    self.pop_conditional(at)?;
                }
            }
        }
        Ok(())
    }

    fn start_case(&mut self, origin: Origin) -> Result<(), CompileError> {
        let saved = self.push_conditional(Primitive::Ifcase, origin, false)?;
        let mut selected = self.scan_integer(origin)?;
        self.finish_conditional_comparison(saved, origin)?;
        if self.command_trace >= TraceLevel::Expansion {
            self.report_traced_diagnostic(format!("{{case {selected}}}"), false, origin)?;
        }
        if selected == 0 {
            return Ok(());
        }
        loop {
            let (delimiter, at) = self.pass_conditional_text(origin)?;
            if self.conditionals.len() != saved + 1 {
                if delimiter == Primitive::Fi {
                    self.pop_conditional(at)?;
                }
                continue;
            }
            match delimiter {
                Primitive::Fi => {
                    self.pop_conditional(at)?;
                    return Ok(());
                }
                Primitive::Else => {
                    self.conditionals[saved].in_else = true;
                    return Ok(());
                }
                Primitive::Or => {
                    if selected > 0 {
                        selected -= 1;
                    }
                    if selected == 0 {
                        return Ok(());
                    }
                }
                _ => unreachable!("conditional delimiter"),
            }
        }
    }

    fn finish_conditional_comparison(
        &mut self,
        saved: usize,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let conditional = self
            .conditionals
            .get_mut(saved)
            .filter(|conditional| conditional.origin == origin && conditional.pending)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "conditional comparison lost its saved stack node")
            })?;
        conditional.pending = false;
        Ok(())
    }

    fn delay_with_relax(&mut self, token: TexToken) -> Result<TexToken, CompileError> {
        let id = if let Some(id) = self.conditional_relax {
            id
        } else {
            let id = self.private_control_id("relax", token.origin)?;
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(Primitive::Relax));
            self.conditional_relax = Some(id);
            id
        };
        self.back_input(token)?;
        Ok(TexToken {
            kind: TexTokenKind::Control(id),
            origin: token.origin,
        })
    }

    /// TeX pass_text: skip syntactic children without expansion and return
    /// each delimiter at the current raw nesting level. Already-live children
    /// are handled separately by the caller's saved stack index.
    fn pass_conditional_text(
        &mut self,
        origin: Origin,
    ) -> Result<(Primitive, Origin), CompileError> {
        let start = self.input_line_checkpoint();
        self.scan_restricted(outer::ScannerStatus::Skipping(start), origin, |engine| {
            engine.pass_conditional_text_inner(origin)
        })
    }

    fn pass_conditional_text_inner(
        &mut self,
        origin: Origin,
    ) -> Result<(Primitive, Origin), CompileError> {
        let mut depth = 0_usize;
        loop {
            if let Some((delimiter, token_origin)) = self.walk_conditional_skip(&mut depth) {
                self.trace_conditional(delimiter, token_origin)?;
                return Ok((delimiter, token_origin));
            }
            let token = self
                .next_raw()?
                .ok_or_else(|| self.source_map.error(origin, "unclosed TeX conditional"))?;
            let meaning = if self.is_recovery_control(token.kind, "fi") {
                Some(Primitive::Fi)
            } else {
                // Passing over a token does not use its meaning.
                match token.kind {
                    TexTokenKind::Control(id) => {
                        self.bindings.conditional_primitive(Key::Control(id))
                    }
                    kind => self.primitive_meaning(kind),
                }
            };
            match meaning {
                Some(primitive) if conditionals::is_conditional(primitive) => {
                    depth += 1;
                    if depth > MAX_EXPANSION_DEPTH {
                        return Err(self
                            .source_map
                            .error(token.origin, "conditional nesting depth exceeded"));
                    }
                }
                Some(delimiter @ (Primitive::Else | Primitive::Or | Primitive::Fi))
                    if depth == 0 =>
                {
                    self.trace_conditional(delimiter, token.origin)?;
                    return Ok((delimiter, token.origin));
                }
                Some(Primitive::Fi) => depth -= 1,
                _ => {}
            }
        }
    }

    fn ifx_equal(
        &self,
        first: TexTokenKind,
        first_noexpand: bool,
        second: TexTokenKind,
        second_noexpand: bool,
    ) -> bool {
        let first_special = self.current_noexpand_relax(first, first_noexpand);
        let second_special = self.current_noexpand_relax(second, second_noexpand);
        if first_special || second_special {
            return first_special && second_special;
        }
        if let (Some(a), Some(b)) = (
            self.math_character_meaning(first),
            self.math_character_meaning(second),
        ) {
            return a == b;
        }
        if let (Some(a), Some(b)) = (self.font_meaning(first), self.font_meaning(second)) {
            return a == b;
        }
        let character_alias = |kind| {
            let key = match kind {
                TexTokenKind::Control(id) => Some(Key::Control(id)),
                TexTokenKind::Active(ch) => Some(Key::Active(ch)),
                _ => None,
            };
            match key.and_then(|key| self.bindings.get(&key)) {
                Some(Meaning::Token(
                    value @ (TexTokenKind::Character(_, _) | TexTokenKind::Space),
                )) => *value,
                _ => kind,
            }
        };
        let first = character_alias(first);
        let second = character_alias(second);
        let is_key = |kind| matches!(kind, TexTokenKind::Control(_) | TexTokenKind::Active(_));
        if !is_key(first) || !is_key(second) {
            return first == second;
        }
        let meaning = |kind| match kind {
            TexTokenKind::Control(id) => self.bindings.get(&Key::Control(id)),
            TexTokenKind::Active(ch) => self.bindings.get(&Key::Active(ch)),
            _ => None,
        };
        let first_meaning = meaning(first);
        let second_meaning = meaning(second);
        match (first_meaning, second_meaning) {
            (Some(Meaning::Primitive(a)), Some(Meaning::Primitive(b))) => a == b,
            (Some(Meaning::Macro(a)), Some(Meaning::Macro(b))) => {
                a.params == b.params
                    && a.parameter_chars[..usize::from(a.params)]
                        == b.parameter_chars[..usize::from(b.params)]
                    && match (&a.optional_default, &b.optional_default) {
                        (None, None) => true,
                        (Some(a), Some(b)) => {
                            a.len() == b.len()
                                && a.iter().zip(b.iter()).all(|(a, b)| a.kind == b.kind)
                        }
                        _ => false,
                    }
                    && a.long == b.long
                    && a.outer == b.outer
                    && a.protected == b.protected
                    && a.prefix == b.prefix
                    && a.delimiters == b.delimiters
                    && a.body.len() == b.body.len()
                    && a.body.iter().zip(b.body.iter()).all(|(a, b)| match (a, b) {
                        (BodyItem::Token(a), BodyItem::Token(b)) => a.kind == b.kind,
                        (BodyItem::Parameter(a), BodyItem::Parameter(b)) => a == b,
                        _ => false,
                    })
            }
            (Some(Meaning::Token(a)), Some(Meaning::Token(b))) => a == b,
            (Some(Meaning::CountRegister(a)), Some(Meaning::CountRegister(b))) => a == b,
            (Some(Meaning::CharacterCode(a)), Some(Meaning::CharacterCode(b))) => a == b,
            (Some(Meaning::TokenRegister(a)), Some(Meaning::TokenRegister(b))) => a == b,
            (
                Some(Meaning::MeasurementRegister(ak, a)),
                Some(Meaning::MeasurementRegister(bk, b)),
            ) => ak == bk && a == b,
            (None | Some(Meaning::Undefined), None | Some(Meaning::Undefined)) => true,
            (None | Some(Meaning::Undefined), _) | (_, None | Some(Meaning::Undefined)) => false,
            _ => false,
        }
    }

    fn next_nonspace_expanded(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        self.next_nonspace_expanded_in(ExpansionMode::Normal)
    }

    fn next_nonspace_expanded_in(
        &mut self,
        mode: ExpansionMode,
    ) -> Result<Option<TexToken>, Box<CompileError>> {
        loop {
            match self.next_expanded_token_in(mode)? {
                Some((
                    TexToken {
                        kind: TexTokenKind::Space,
                        ..
                    },
                    _,
                )) => {}
                other => return Ok(other.map(|(token, _)| token)),
            }
        }
    }

    fn next_nonspace_nonrelax(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        while let Some(token) = self.next_nonspace_expanded()? {
            if !self.raw_noexpand
                && !matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                return Ok(Some(token));
            }
        }
        Ok(None)
    }

    fn require_left_brace(&mut self, opening: TexToken) -> Result<(), CompileError> {
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            let Some(recovery) = self.runtime.active_error_recovery() else {
                return Err(self.source_map.error(opening.origin, "Missing { inserted"));
            };
            self.unread(opening);
            self.diagnostic_frame = None;
            self.report_missing_left_brace(recovery, opening.origin)?;
            self.alignment_increment_brace_depth();
        }
        Ok(())
    }

    fn read_integer(&mut self, origin: Origin) -> Result<i64, CompileError> {
        self.scan_integer(origin)
    }

    fn read_integer_signs(
        &mut self,
        origin: Origin,
    ) -> Result<(TexToken, TexTokenKind, bool), CompileError> {
        let mut token = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing integer"))?;
        let mut negative = false;
        let spelling = loop {
            let spelling = self.original_token_alias(token).unwrap_or(token).kind;
            match spelling {
                TexTokenKind::Character('-', CatCode::Other) => negative = !negative,
                TexTokenKind::Character('+', CatCode::Other) => {}
                _ => break spelling,
            }
            token = self
                .next_nonspace_expanded()?
                .ok_or_else(|| self.source_map.error(origin, "missing integer digits"))?;
        };
        Ok((token, spelling, negative))
    }

    fn read_integer_value(
        &mut self,
        origin: Origin,
        mut token: TexToken,
        spelling: TexTokenKind,
    ) -> Result<i64, CompileError> {
        if self.raw_noexpand {
            self.unread(token);
            self.report_missing_number_or_error(origin)?;
            return Ok(0);
        }
        if let Some((kind, value)) = self.internal_measurement(token, origin)? {
            return self.measurement_as_integer(kind, value, token.origin);
        }
        if let Some(value) = self.internal_integer(token)? {
            return Ok(value);
        }
        if matches!(spelling, TexTokenKind::Character('`', CatCode::Other)) {
            return Ok(i64::from(self.read_alphabetic_constant(origin)? as u32));
        }
        let radix = match spelling {
            TexTokenKind::Character('\'', CatCode::Other) => 8,
            TexTokenKind::Character('"', CatCode::Other) => 16,
            _ => 10,
        };
        if radix != 10 {
            token = self
                .next_expanded_token()?
                .ok_or_else(|| self.source_map.error(origin, "missing integer digits"))?
                .0;
        }
        let mut digits = IntegerDigits::default();
        let mut found = false;
        loop {
            // Digits match by token identity. A trailing space matches by meaning.
            let spelling = self.original_token_alias(token).unwrap_or(token).kind;
            let digit = match spelling {
                TexTokenKind::Character(ch @ '0'..='9', CatCode::Other) => ch.to_digit(radix),
                TexTokenKind::Character(ch @ 'A'..='F', CatCode::Other | CatCode::Letter)
                    if radix == 16 =>
                {
                    ch.to_digit(16)
                }
                _ => None,
            };
            let Some(digit) = digit else {
                if !found || token.kind != TexTokenKind::Space {
                    self.unread(token);
                }
                break;
            };
            found = true;
            digits.push(self, i64::from(radix), i64::from(digit), token.origin)?;
            let Some((next, _)) = self.next_expanded_token()? else {
                break;
            };
            token = next;
        }
        if !found {
            self.report_missing_number_or_error(origin)?;
            return Ok(0);
        }
        Ok(digits.value)
    }

    fn read_alphabetic_constant(&mut self, origin: Origin) -> Result<char, CompileError> {
        let token = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing character after backtick")
        })?;
        let character = match token.kind {
            TexTokenKind::Character(ch, _) | TexTokenKind::Active(ch) => ch,
            TexTokenKind::Space => ' ',
            TexTokenKind::Control(id) if self.name(id).chars().count() == 1 => {
                self.name(id).chars().next().expect("one character")
            }
            _ => {
                self.recover_improper_alphabetic_constant(token)?;
                return Ok('0');
            }
        };
        self.alignment_back_token(token);
        if let Some((next, _)) = self.next_expanded_token()?
            && next.kind != TexTokenKind::Space
        {
            self.unread(next);
        }
        Ok(character)
    }

    fn internal_integer(&mut self, token: TexToken) -> Result<Option<i64>, CompileError> {
        if let Some(value) = self.math_character_meaning(token.kind) {
            return Ok(Some(i64::from(value)));
        }
        let origin = token.origin;
        let primitive = self.primitive_meaning(token.kind);
        if let Some(primitive) = primitive
            && let Some(value) = self.indexed_integer(primitive, origin)?
        {
            return Ok(Some(value));
        }
        let value = match primitive {
            Some(Primitive::Runtime(command)) => return Ok(self.runtime_integer(command)),
            Some(Primitive::Stream(command)) => return Ok(self.stream_internal_integer(command)),
            Some(Primitive::Box(command)) if command.internal_integer() => {
                self.box_internal_integer(command, origin)?
            }
            Some(Primitive::Page(command)) if command.integer() => self.page_integer(command),
            Some(Primitive::Image(images::Command::Integer(integer))) => {
                self.images.integer(integer)
            }
            Some(Primitive::Extra(command)) if command.internal_integer() => {
                self.extra_integer_value(command, origin)?
            }
            Some(Primitive::Expansion(command)) if command.internal_integer() => {
                self.expansion_integer(command)
            }
            Some(Primitive::Dimension(command)) if command.internal_integer() => {
                self.dimension_integer_value(command, origin)?
            }
            _ => {
                if let Some(index) = self.count_meaning(token.kind) {
                    return Ok(Some(self.count_value(index)));
                }
                return Ok(self.character_code(token.kind).map(i64::from));
            }
        };
        Ok(Some(value))
    }

    fn character_code(&self, kind: TexTokenKind) -> Option<u32> {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::CharacterCode(value)) => Some(*value),
            _ => None,
        }
    }

    fn read_internal_integer(
        &mut self,
        token: TexToken,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        if self.count_meaning(token.kind).is_some()
            || self.math_character_meaning(token.kind).is_some()
            || matches!(self.primitive_meaning(token.kind),Some(Primitive::Runtime(command)) if self.runtime_integer(command).is_some())
            || self.character_code(token.kind).is_some()
            || matches!(
                self.primitive_meaning(token.kind),
                Some(Primitive::Count | Primitive::Catcode)
            )
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Extra(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Dimension(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Expansion(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Font(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Box(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Page(command)) if command.integer())
            || matches!(
                self.primitive_meaning(token.kind),
                Some(Primitive::Image(images::Command::Integer(_)))
            )
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Character(command)) if command.internal_integer())
            || matches!(self.primitive_meaning(token.kind), Some(Primitive::Stream(command)) if command.internal_integer())
        {
            let original = self.original_token_alias(token).unwrap_or(token);
            self.unread(token);
            let frame = self.diagnostic_frame.take();
            let value = self.read_integer(origin)?;
            if self.diagnostic_backup == Some(SingleTokenContext::Reread(original)) {
                // TeX reads the initial internal integer token directly.
                self.diagnostic_backup = None;
                self.diagnostic_frame = frame;
            }
            Ok(value)
        } else {
            self.recover_invalid_internal_quantity(token)?;
            Ok(0)
        }
    }

    fn count_meaning(&self, kind: TexTokenKind) -> Option<u16> {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::CountRegister(index)) => Some(*index),
            Some(Meaning::Primitive(Primitive::Parameter(command))) => command.integer_index(),
            Some(Meaning::Primitive(Primitive::Runtime(command))) => command.parameter(),
            _ => None,
        }
    }

    #[inline]
    fn count_value(&self, index: u16) -> i64 {
        let default = match index {
            parameters::PDF_MAJOR_VERSION => parameters::DEFAULT_PDF_MAJOR_VERSION,
            parameters::PDF_MINOR_VERSION => parameters::DEFAULT_PDF_MINOR_VERSION,
            parameters::PDF_COMPRESS_LEVEL => parameters::DEFAULT_PDF_COMPRESS_LEVEL,
            parameters::PDF_DECIMAL_DIGITS => parameters::DEFAULT_PDF_DECIMAL_DIGITS,
            _ => 0,
        };
        self.counts.get(&index).copied().unwrap_or(default)
    }

    fn read_count_index(&mut self, origin: Origin) -> Result<u16, CompileError> {
        self.scan_register_index(origin, indexed::COUNT_INDEX)
    }

    fn scan_register_index(
        &mut self,
        origin: Origin,
        label: &'static str,
    ) -> Result<u16, CompileError> {
        let value = self.scan_integer(origin)?;
        self.checked_register_index(value, origin, label)
    }

    fn checked_register_index(
        &mut self,
        value: i64,
        origin: Origin,
        label: &'static str,
    ) -> Result<u16, CompileError> {
        if (0..=i64::from(self.max_register_index())).contains(&value) {
            return Ok(value as u16);
        }
        self.recover_integer_range_error(
            diagnostics::IntegerRangeError::Register(value, label),
            origin,
        )?;
        Ok(0)
    }

    fn assign_count(
        &mut self,
        index: u16,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.consume_optional_equals()?;
        let value = self.scan_integer(origin)?;
        self.assign_count_value(index, value, global, origin)
    }

    fn assign_count_value(
        &mut self,
        index: u16,
        value: i64,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.set_count_value(index, value, self.effective_global(global), origin)
    }

    fn set_count_value(
        &mut self,
        index: u16,
        value: i64,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.assign_equivalent(
            SavedKey::Count(index),
            global,
            origin,
            value,
            |engine, &value| {
                let previous = engine.counts.get(&index).copied();
                let previous = if matches!(
                    index,
                    parameters::PDF_OUTPUT
                        | parameters::PDF_MAJOR_VERSION
                        | parameters::PDF_MINOR_VERSION
                        | parameters::PDF_COMPRESS_LEVEL
                        | parameters::PDF_DECIMAL_DIGITS
                        | parameters::PDF_GEN_TO_UNICODE
                ) {
                    previous
                } else {
                    Some(previous.unwrap_or_default())
                };
                (SavedValue::Count(index, previous), previous != Some(value))
            },
            |engine, value| {
                engine.store_count(index, value);
            },
        )
    }

    fn store_count(&mut self, index: u16, value: i64) {
        self.counts.insert(index, value);
        if index == parameters::TRACING_COMMANDS {
            self.command_trace = TraceLevel::from(value);
        }
    }

    fn new_count(&mut self, origin: Origin) -> Result<(), CompileError> {
        let target = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing target after \\newcount")
        })?;
        let key = self.target_key(target, "\\newcount")?;
        if self.next_count > self.max_register_index() {
            return Err(self
                .source_map
                .error(origin, "count register allocation exhausted"));
        }
        let index = self.next_count;
        self.next_count += 1;
        self.assign_meaning(key, Meaning::CountRegister(index), true, origin)?;
        self.counts.insert(index, 0);
        Ok(())
    }

    fn arithmetic(
        &mut self,
        primitive: Primitive,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let first = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing arithmetic register"))?;
        if let Some(register) = self.measurement_reference(first)? {
            return self.measurement_arithmetic(primitive, global, origin, register);
        }
        let index = if self.primitive_meaning(first.kind) == Some(Primitive::Count) {
            self.read_count_index(first.origin)?
        } else if let Some(index) = self.count_meaning(first.kind) {
            index
        } else {
            return self.recover_invalid_arithmetic_target(primitive, first);
        };
        self.measurement_keyword("by", origin)?;
        let operand = self.scan_integer(origin)?;
        let current = self.count_value(index);
        let value = match primitive {
            Primitive::Advance => {
                let value = register_sum(current, operand)
                    .ok_or_else(|| self.source_map.error(origin, "count arithmetic overflow"))?;
                self.assign_count_value(index, value, global, origin)?;
                return Ok(());
            }
            Primitive::Multiply => current.checked_mul(operand),
            Primitive::Divide => current.checked_div(operand),
            _ => unreachable!(),
        };
        let Some(value) =
            value.filter(|value| (-MAX_TEX_INTEGER..=MAX_TEX_INTEGER).contains(value))
        else {
            let message = if operand == 0 && primitive == Primitive::Divide {
                "division by zero in count arithmetic"
            } else {
                "count arithmetic overflow"
            };
            return self.recover_register_overflow(self.source_map.error(origin, message), origin);
        };
        self.assign_count_value(index, value, global, origin)
    }

    fn expand_number(&mut self, origin: Origin) -> Result<(), CompileError> {
        let value = self.scan_integer(origin)?;
        self.push_decimal(value, origin)
    }

    fn push_decimal(&mut self, value: i64, origin: Origin) -> Result<(), CompileError> {
        let tokens = value
            .to_string()
            .chars()
            .map(|ch| TexToken {
                kind: TexTokenKind::Character(ch, CatCode::Other),
                origin,
            })
            .collect();
        self.push_replay(tokens, false, origin)
    }

    #[inline]
    fn primitive_meaning(&self, kind: TexTokenKind) -> Option<Primitive> {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::Primitive(primitive)) => Some(*primitive),
            _ => None,
        }
    }

    fn define(
        &mut self,
        global: bool,
        expanded: bool,
        long: bool,
        protected: bool,
        outer: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let target = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "expected control sequence after \\def")
        })?;
        let key = self.definition_key(target, "\\def")?;
        let preview_start = self.definition_preview.len();
        let status = if self.runtime.active_error_recovery().is_some() {
            outer::ScannerStatus::DefiningMacro {
                owner: key,
                preview_start,
            }
        } else {
            outer::ScannerStatus::Defining
        };
        let result = self.scan_restricted(status, target.origin, |engine| {
            engine.define_replacement(
                key,
                target.origin,
                global,
                expanded,
                long,
                protected,
                outer,
                origin,
            )
        });
        self.definition_preview.truncate(preview_start);
        result
    }

    #[inline]
    fn parameter_marker(&self, kind: TexTokenKind) -> Option<char> {
        match kind {
            TexTokenKind::Character(ch, CatCode::Parameter) => Some(ch),
            // A frozen list copies control sequences verbatim, even aliases of #.
            TexTokenKind::Control(id) if !self.raw_frozen => self.bindings.parameter_alias(id),
            TexTokenKind::Active(ch) if !self.raw_frozen => {
                match self.bindings.get(&Key::Active(ch)) {
                    Some(Meaning::Token(TexTokenKind::Character(ch, CatCode::Parameter))) => {
                        Some(*ch)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn define_replacement(
        &mut self,
        key: Key,
        definition: Origin,
        global: bool,
        expanded: bool,
        long: bool,
        protected: bool,
        outer: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        use diagnostics::DefinitionError;
        use expansion::DisplayToken;

        let mut params = 0_u8;
        let mut parameter_chars = ['#'; 9];
        let mut delimiters = Vec::new();
        let mut prefix = Vec::new();
        let mut delimiter = Vec::new();
        let mut brace_delimiter = None;
        let has_body = loop {
            let token = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing replacement body for \\def")
            })?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => break true,
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                        self.source_map
                            .error(token.origin, "missing replacement body for \\def")
                    })?;
                    self.alignment_increment_brace_depth();
                    self.report_definition_error(
                        DefinitionError::MissingBrace,
                        recovery,
                        token.origin,
                    )?;
                    break false;
                }
                _ => {}
            }
            let Some(parameter_char) = self.parameter_marker(token.kind) else {
                self.record_definition_token(DisplayToken::Token(token.kind));
                delimiter.push(token.kind);
                continue;
            };
            let digit = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(token.origin, "expected sequential parameter number")
            })?;
            if matches!(digit.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                // TeX uses the opening brace as a delimiter and restores it after expansion.
                self.record_definition_token(DisplayToken::Token(digit.kind));
                delimiter.push(digit.kind);
                brace_delimiter = Some(digit);
                break true;
            }
            if params == 9
                || digit.kind != TexTokenKind::Character(char::from(b'1' + params), CatCode::Other)
            {
                let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                    self.source_map
                        .error(digit.origin, "macro parameters must be sequential #1..#9")
                })?;
                if params == 9 {
                    self.report_definition_error(
                        DefinitionError::TooManyParameters,
                        recovery,
                        digit.origin,
                    )?;
                    continue;
                }
                self.unread(digit);
                self.report_definition_error(
                    DefinitionError::Nonconsecutive,
                    recovery,
                    digit.origin,
                )?;
            }
            if params == 0 {
                prefix = std::mem::take(&mut delimiter);
            } else {
                delimiters.push(Rc::from(std::mem::take(&mut delimiter)));
            }
            self.record_definition_token(DisplayToken::Parameter(parameter_char, params));
            parameter_chars[usize::from(params)] = parameter_char;
            params += 1;
        };
        if params == 0 {
            prefix = delimiter;
        } else {
            delimiters.push(Rc::from(delimiter));
        }
        let mut body = if has_body {
            self.record_definition_token(DisplayToken::Arrow);
            let marker = parameter_chars[usize::from(params.saturating_sub(1))];
            self.read_replacement(origin, params, Some((key, marker)), expanded)?
        } else {
            Vec::new()
        };
        if let Some(brace) = brace_delimiter {
            body.push(BodyItem::Token(brace));
        }
        self.assign_meaning(
            key,
            Meaning::Macro(Rc::new(Macro {
                protected,
                outer,
                parameter_chars,
                params,
                optional_default: None,
                prefix: prefix.into(),
                delimiters,
                long,
                used_parameters: Macro::parameter_usage(&body),
                body: body.into(),
                definition,
            })),
            global,
            origin,
        )
    }

    fn read_body(&mut self, origin: Origin) -> Result<Vec<TexToken>, CompileError> {
        self.read_body_with_close(origin).map(|(body, _)| body)
    }

    fn read_body_with_close(
        &mut self,
        origin: Origin,
    ) -> Result<(Vec<TexToken>, TexToken), CompileError> {
        self.scan_balanced(origin, |engine| engine.read_body_with_close_inner(origin))
    }

    fn read_body_with_close_inner(
        &mut self,
        origin: Origin,
    ) -> Result<(Vec<TexToken>, TexToken), CompileError> {
        let mut body = Vec::new();
        let mut depth = 0_usize;
        loop {
            if let Some(close) = self.walk_balanced_body(&mut depth, &mut body) {
                return Ok((body, close));
            }
            let token = self.next_body_token(origin, false)?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => {
                    return Ok((body, token));
                }
                TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                _ => {}
            }
            body.push(token);
        }
    }

    fn scan_body(
        &mut self,
        origin: Origin,
        mut visit: impl FnMut(&Self, TexToken) -> Result<(), CompileError>,
    ) -> Result<TexToken, CompileError> {
        self.scan_body_tokens(origin, false, |engine, token, _| visit(engine, token))
    }

    #[inline(always)]
    fn next_body_token(
        &mut self,
        origin: Origin,
        expanded: bool,
    ) -> Result<TexToken, CompileError> {
        let token = if expanded {
            self.next_expanded_list_token("expanded definition")
        } else {
            self.next_raw()
        }?;
        token.ok_or_else(|| {
            let message = if expanded {
                "unclosed group in expanded definition"
            } else {
                "unclosed replacement body"
            };
            self.source_map.error(origin, message)
        })
    }

    fn scan_body_tokens(
        &mut self,
        origin: Origin,
        expanded: bool,
        mut visit: impl FnMut(&mut Self, TexToken, usize) -> Result<(), CompileError>,
    ) -> Result<TexToken, CompileError> {
        let mut depth = 0_usize;
        loop {
            let token = self.next_body_token(origin, expanded)?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => return Ok(token),
                TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                _ => {}
            }
            visit(self, token, depth)?;
        }
    }

    fn read_replacement(
        &mut self,
        origin: Origin,
        params: u8,
        target: Option<(Key, char)>,
        expanded: bool,
    ) -> Result<Vec<BodyItem>, CompileError> {
        use expansion::DisplayToken;
        let mut body = Vec::new();
        let visit = |engine: &mut Self, body: &mut Vec<BodyItem>, token: TexToken, depth| {
            if engine.parameter_marker(token.kind).is_none() {
                engine.record_definition_token(DisplayToken::Token(token.kind));
                body.push(BodyItem::Token(token));
                return Ok(());
            }
            let following = engine.next_body_token(origin, expanded)?;
            let item = match following.kind {
                kind if engine.parameter_marker(kind).is_some() => BodyItem::Token(following),
                TexTokenKind::Character(ch @ '1'..='9', CatCode::Other)
                    if ch as u8 - b'0' <= params =>
                {
                    BodyItem::Parameter(ch as u8 - b'1')
                }
                _ => {
                    let Some(((key, _), recovery)) =
                        target.zip(engine.runtime.active_error_recovery())
                    else {
                        if depth == 0
                            && matches!(
                                following.kind,
                                TexTokenKind::Character(_, CatCode::EndGroup)
                            )
                        {
                            return Err(engine
                                .source_map
                                .error(token.origin, "incomplete parameter in replacement body"));
                        }
                        return Err(engine.source_map.error(
                            following.origin,
                            "invalid or out-of-range replacement parameter",
                        ));
                    };
                    engine.unread(following);
                    engine.report_definition_error(
                        diagnostics::DefinitionError::IllegalParameter(key),
                        recovery,
                        following.origin,
                    )?;
                    BodyItem::Token(token)
                }
            };
            if let Some((_, marker)) = target {
                engine.record_definition_token(match item {
                    BodyItem::Token(token) => DisplayToken::Token(token.kind),
                    BodyItem::Parameter(index) => DisplayToken::Parameter(marker, index),
                });
            }
            body.push(item);
            Ok(())
        };
        if expanded {
            self.with_expanded_list(origin, false, |engine| {
                engine.scan_body_tokens(origin, true, |engine, token, depth| {
                    visit(engine, &mut body, token, depth)
                })
            })?;
        } else {
            self.scan_balanced(origin, |engine| {
                let mut depth = 0_usize;
                loop {
                    if !engine.recording_definition_preview()
                        && engine.walk_replacement_body(&mut depth, &mut body)
                    {
                        return Ok(());
                    }
                    let token = engine.next_body_token(origin, false)?;
                    match token.kind {
                        TexTokenKind::Character(_, CatCode::BeginGroup) => depth += 1,
                        TexTokenKind::Character(_, CatCode::EndGroup) if depth == 0 => {
                            return Ok(());
                        }
                        TexTokenKind::Character(_, CatCode::EndGroup) => depth -= 1,
                        _ => {}
                    }
                    visit(engine, &mut body, token, depth)?;
                }
            })?;
        }
        Ok(body)
    }

    pub(super) fn collect_expanded_list(
        &mut self,
        raw: Vec<TexToken>,
        origin: Origin,
        literal: bool,
        context: &str,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.expand_token_list(raw, origin, literal, true, context)
    }

    fn expand_definition(
        &mut self,
        raw: Vec<TexToken>,
        origin: Origin,
    ) -> Result<Vec<TexToken>, CompileError> {
        self.expand_token_list(raw, origin, true, false, "token-list expansion")
    }

    fn expand_token_list(
        &mut self,
        mut raw: Vec<TexToken>,
        origin: Origin,
        literal: bool,
        protect: bool,
        context: &str,
    ) -> Result<Vec<TexToken>, CompileError> {
        let frame_depth = self.frames.len();
        let pending = self.lookahead.take();
        let pending_frozen = self.lookahead_frozen;
        let previous_scanner = self.definition_scanner_depth;
        let previous_literal = self.literal_collection;
        let previous_after = self.expand_after_depth;
        self.expand_after_depth = 0;
        self.definition_depth += 1;
        self.definition_scanner_depth = if protect {
            self.expanded_token_depth + 1
        } else {
            0
        };
        self.literal_collection = literal;
        let alignment_state = self.alignment_begin_rescan();
        self.frames.push(InputFrame::Boundary);
        // TeX's expanded-list scanner still sees the argument's closing group.
        // In particular, an EOF hook or a trailing noexpand may consume that
        // token. Keep a closing sentinel behind the precollected raw body.
        raw.push(TexToken {
            kind: TexTokenKind::Character('}', CatCode::EndGroup),
            origin,
        });
        let result = self.scan_restricted(outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.push_replay(raw, false, origin)?;
            engine.scan_expanded_list_tokens(origin, context)
        });
        if result.is_ok() {
            // An expansion can close the group early. Its remaining tokens
            // belong to ordinary input, ahead of the original lookahead.
            self.frames.remove(frame_depth);
            if let Some(token) = pending {
                self.frames.insert(
                    frame_depth,
                    InputFrame::Replay {
                        tokens: Rc::from([token]),
                        index: 0,
                        frozen: pending_frozen,
                    },
                );
            }
        } else {
            self.alignment_restore_rescan(alignment_state);
            self.frames.truncate(frame_depth);
            self.lookahead = pending;
            self.lookahead_frozen = pending_frozen;
        }
        self.definition_scanner_depth = previous_scanner;
        self.literal_collection = previous_literal;
        self.expand_after_depth = previous_after;
        self.definition_depth -= 1;
        result
    }

    fn latex_define(&mut self, primitive: Primitive, origin: Origin) -> Result<(), CompileError> {
        let command = match primitive {
            Primitive::Newcommand => "\\newcommand",
            Primitive::Renewcommand => "\\renewcommand",
            Primitive::Providecommand => "\\providecommand",
            _ => unreachable!(),
        };
        let mut first = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, format!("expected target after {command}"))
        })?;
        let starred = matches!(first.kind, TexTokenKind::Character('*', CatCode::Other));
        if starred {
            first = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, format!("expected target after {command}*"))
            })?;
        }
        let target = if matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            let token = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(first.origin, "empty command name group")
            })?;
            let close = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(first.origin, "unclosed command name group")
            })?;
            if !matches!(close.kind, TexTokenKind::Character(_, CatCode::EndGroup)) {
                return Err(self.source_map.error(
                    close.origin,
                    "command name group must contain one control sequence",
                ));
            }
            token
        } else {
            first
        };
        let key = self.target_key(target, command)?;
        let mut count = 0_u8;
        let mut optional_default = None;
        let mut next = self
            .next_nonspace_raw()?
            .ok_or_else(|| self.source_map.error(origin, "missing replacement body"))?;
        if matches!(next.kind, TexTokenKind::Character('[', CatCode::Other)) {
            let number = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(next.origin, "missing command parameter count")
            })?;
            if let TexTokenKind::Character(ch @ '0'..='9', CatCode::Other) = number.kind {
                count = ch as u8 - b'0';
            } else {
                return Err(self
                    .source_map
                    .error(number.origin, "command parameter count must be 0..9"));
            }
            let close = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(number.origin, "unclosed parameter count")
            })?;
            if !matches!(close.kind, TexTokenKind::Character(']', CatCode::Other)) {
                return Err(self
                    .source_map
                    .error(close.origin, "command parameter count must be 0..9"));
            }
            next = self
                .next_nonspace_raw()?
                .ok_or_else(|| self.source_map.error(origin, "missing replacement body"))?;
            if matches!(next.kind, TexTokenKind::Character('[', CatCode::Other)) {
                if count == 0 {
                    return Err(self.source_map.error(
                        next.origin,
                        "an optional default requires at least one parameter",
                    ));
                }
                optional_default = Some(self.scan_delimited_argument(
                    origin,
                    &[TexTokenKind::Character(']', CatCode::Other)],
                    true,
                )?);
                next = self
                    .next_nonspace_raw()?
                    .ok_or_else(|| self.source_map.error(origin, "missing replacement body"))?;
            }
        }
        if !matches!(next.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(next.origin, "expected braced replacement body"));
        }
        let body = self.read_replacement(origin, count, None, false)?;
        let defined = self.bindings.get(&key).is_some_and(|meaning| {
            !matches!(
                meaning,
                Meaning::Undefined | Meaning::Primitive(Primitive::Relax)
            )
        });
        if primitive == Primitive::Newcommand && defined {
            return Err(self
                .source_map
                .error(target.origin, "\\newcommand target is already defined"));
        }
        if primitive == Primitive::Renewcommand && !defined {
            return Err(self
                .source_map
                .error(target.origin, "\\renewcommand target is undefined"));
        }
        if primitive == Primitive::Providecommand && defined {
            return Ok(());
        }
        self.assign_meaning(
            key,
            Meaning::Macro(Rc::new(Macro {
                protected: false,
                outer: false,
                params: count,
                parameter_chars: ['#'; 9],
                optional_default,
                prefix: Rc::from([]),
                delimiters: vec![Rc::from([]); count as usize],
                long: !starred,
                used_parameters: Macro::parameter_usage(&body),
                body: body.into(),
                definition: target.origin,
            })),
            false,
            origin,
        )
    }

    fn latex_environment(
        &mut self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let command = if primitive == Primitive::Newenvironment {
            "\\newenvironment"
        } else {
            "\\renewenvironment"
        };
        let mut start = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, format!("missing name after {command}"))
        })?;
        let starred = matches!(start.kind, TexTokenKind::Character('*', CatCode::Other));
        if starred {
            start = self
                .next_nonspace_raw()?
                .ok_or_else(|| self.source_map.error(origin, "missing environment name"))?;
        }
        if !matches!(start.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(start.origin, "expected braced environment name"));
        }
        let mut name = String::new();
        let mut name_origin = None;
        loop {
            let token = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(start.origin, "unclosed environment name")
            })?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::EndGroup) => break,
                TexTokenKind::Character(ch, CatCode::Letter | CatCode::Other) => {
                    name_origin.get_or_insert(token.origin);
                    name.push(ch);
                }
                _ => {
                    return Err(self.source_map.error(
                        token.origin,
                        "environment name must contain ordinary characters",
                    ));
                }
            }
        }
        if name.is_empty() {
            return Err(self
                .source_map
                .error(start.origin, "environment name cannot be empty"));
        }
        let definition = name_origin.expect("nonempty name has an origin");
        if name == "document" {
            return Err(self.source_map.error(
                definition,
                "document environment is reserved by the native frontend",
            ));
        }
        let mut count = 0_u8;
        let mut optional_default = None;
        let mut next = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing environment opening body")
        })?;
        if matches!(next.kind, TexTokenKind::Character('[', CatCode::Other)) {
            let number = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(next.origin, "missing environment parameter count")
            })?;
            if let TexTokenKind::Character(ch @ '0'..='9', CatCode::Other) = number.kind {
                count = ch as u8 - b'0';
            } else {
                return Err(self
                    .source_map
                    .error(number.origin, "environment parameter count must be 0..9"));
            }
            let close = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(number.origin, "unclosed environment parameter count")
            })?;
            if !matches!(close.kind, TexTokenKind::Character(']', CatCode::Other)) {
                return Err(self
                    .source_map
                    .error(close.origin, "environment parameter count must be 0..9"));
            }
            next = self.next_nonspace_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing environment opening body")
            })?;
            if matches!(next.kind, TexTokenKind::Character('[', CatCode::Other)) {
                if count == 0 {
                    return Err(self.source_map.error(
                        next.origin,
                        "an optional default requires at least one parameter",
                    ));
                }
                optional_default = Some(self.scan_delimited_argument(
                    origin,
                    &[TexTokenKind::Character(']', CatCode::Other)],
                    true,
                )?);
                next = self.next_nonspace_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing environment opening body")
                })?;
            }
        }
        if !matches!(next.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(next.origin, "expected braced environment opening body"));
        }
        let opening = self.read_replacement(origin, count, None, false)?;
        let end_start = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing environment closing body")
        })?;
        if !matches!(
            end_start.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self
                .source_map
                .error(end_start.origin, "expected braced environment closing body"));
        }
        let closing = self.read_replacement(origin, 0, None, false)?;
        let start_id = self.intern(&name);
        let end_name = format!("end{name}");
        let end_id = self.intern(&end_name);
        let start_key = Key::Control(start_id);
        let end_key = Key::Control(end_id);
        let is_defined = |meaning: Option<&Meaning>| {
            meaning.is_some_and(|meaning| !matches!(meaning, Meaning::Undefined))
        };
        let start_defined = is_defined(self.bindings.get(&start_key));
        let end_defined = is_defined(self.bindings.get(&end_key));
        if primitive == Primitive::Newenvironment && (start_defined || end_defined) {
            return Err(self
                .source_map
                .error(definition, "\\newenvironment target is already defined"));
        }
        if primitive == Primitive::Renewenvironment && (!start_defined || !end_defined) {
            return Err(self
                .source_map
                .error(definition, "\\renewenvironment target is undefined"));
        }
        self.assign_meaning(
            start_key,
            Meaning::Macro(Rc::new(Macro {
                protected: false,
                outer: false,
                params: count,
                parameter_chars: ['#'; 9],
                optional_default,
                prefix: Rc::from([]),
                delimiters: vec![Rc::from([]); count as usize],
                long: !starred,
                used_parameters: Macro::parameter_usage(&opening),
                body: opening.into(),
                definition,
            })),
            false,
            origin,
        )?;
        self.assign_meaning(
            end_key,
            Meaning::Macro(Rc::new(Macro {
                protected: false,
                outer: false,
                params: 0,
                parameter_chars: ['#'; 9],
                optional_default: None,
                prefix: Rc::from([]),
                delimiters: Vec::new(),
                long: false,
                used_parameters: Macro::parameter_usage(&closing),
                body: closing.into(),
                definition,
            })),
            false,
            origin,
        )
    }

    fn assign_let(&mut self, global: bool, origin: Origin) -> Result<(), CompileError> {
        let target = self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "expected control sequence after \\let")
        })?;
        let key = self.definition_key(target, "\\let")?;
        let mut value = self
            .next_nonspace_raw()?
            .ok_or_else(|| self.source_map.error(origin, "expected value for \\let"))?;
        if matches!(value.kind, TexTokenKind::Character('=', CatCode::Other)) {
            value = self.next_raw()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "expected value after = in \\let")
            })?;
            if value.kind == TexTokenKind::Space {
                value = self.next_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "expected value after = in \\let")
                })?;
            }
        }
        let meaning = self.current_raw_meaning(value.kind);
        self.assign_meaning(key, meaning, global, origin)
    }

    fn assign_catcode(&mut self, global: bool, origin: Origin) -> Result<(), CompileError> {
        let code = self.read_integer(origin)?;
        let character = self.extra_character(code, origin)?;
        self.consume_optional_equals()?;
        let value = self.read_integer(origin)?;
        let value = self.checked_code_value(characters::CodeTable::Category, value, origin)?;
        let catcode = CatCode::from_number(value as u32).expect("validated category number");
        self.assign_catcode_value(character, catcode, global, origin)
    }

    fn consume_optional_equals(&mut self) -> Result<(), CompileError> {
        if let Some(token) = self.next_nonspace_expanded()?
            && !matches!(
                self.original_token_alias(token).unwrap_or(token).kind,
                TexTokenKind::Character('=', CatCode::Other)
            )
        {
            self.unread(token);
        }
        Ok(())
    }

    fn expand(
        &mut self,
        key: Key,
        call: Origin,
        definition: Rc<Macro>,
        execute: bool,
    ) -> Result<(), CompileError> {
        self.unproductive_expansions += 1;
        if self.unproductive_expansions > MAX_UNPRODUCTIVE_EXPANSIONS {
            return Err(self
                .source_map
                .error(call, "macro expansion did not produce output"));
        }
        if self.frames.len() >= MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(call, "macro expansion depth exceeded"));
        }
        let name = match key {
            Key::Control(id) => id,
            Key::Active(ch) => self.intern(ch.encode_utf8(&mut [0; 4])),
        };
        let trace_macros = self.count_value(parameters::TRACING_MACROS) > 0;
        if trace_macros {
            self.trace_macro_call(key, &definition, call)?;
        }
        let args = if definition.params == 0 && definition.prefix.is_empty() {
            MacroArguments::Inline([None, None])
        } else {
            let status = outer::ScannerStatus::MacroArgument(key, outer::ArgumentState::Scanning);
            let args = self.scan_restricted(status, call, |engine| {
                match (
                    engine.scan_macro_arguments(&definition, call, trace_macros),
                    engine.runtime.active_error_recovery(),
                ) {
                    (Ok(args), _) => Ok(Some(args)),
                    (Err(ArgumentError::Prefix(origin)), Some(recovery)) => {
                        engine.report_macro_prefix_mismatch(key, recovery, origin)?;
                        Ok(None)
                    }
                    (Err(ArgumentError::Paragraph { token, preview }), Some(recovery)) => {
                        if engine.argument_state() == outer::ArgumentState::Interrupted {
                            return Ok(None);
                        }
                        engine.unread(token);
                        engine.diagnostic_frame = None;
                        engine.report_runaway_argument(key, &preview, recovery, token.origin)?;
                        Ok(None)
                    }
                    (Err(error), _) => Err(error.strict(engine)),
                }
            })?;
            let Some(args) = args else {
                return Ok(());
            };
            args
        };
        let trace = self.macro_expansion_trace(call, definition.definition, name)?;
        // WEB macro_call drops exhausted lists before feeding the replacement.
        self.finish_depleted_frames()?;
        // Optional-argument probing can leave the first following token unread.
        // Resume it after the replacement, never before the macro body.
        if self.frames.len() + 1 + usize::from(self.lookahead.is_some()) > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(call, "macro expansion depth exceeded"));
        }
        if execute && self.run_intrinsic(name, &definition, &args, call, trace)? {
            return Ok(());
        }
        self.back_up_lookahead();
        let frame = match args {
            MacroArguments::Inline(args) => InputFrame::Body {
                key,
                definition,
                index: 0,
                args,
                trace,
            },
            MacroArguments::Many(args) => InputFrame::BodyMany {
                key,
                definition,
                index: 0,
                args,
                trace,
            },
        };
        self.frames.push(frame);
        Ok(())
    }

    fn scan_macro_arguments(
        &mut self,
        definition: &Macro,
        call: Origin,
        trace_macros: bool,
    ) -> Result<MacroArguments, ArgumentError> {
        for expected in definition.prefix.iter() {
            let actual = self.next_argument_token(false, None, &[])?.ok_or_else(|| {
                self.source_map
                    .error(call, "missing macro parameter-text prefix")
            })?;
            if actual.kind != *expected {
                return Err(ArgumentError::Prefix(actual.origin));
            }
            if matches!(actual.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                // A final #{ is read again at the end of the replacement.
                self.alignment_back_token(actual);
            }
        }

        let mut scan = |parameter: usize| -> Result<_, ArgumentError> {
            let capture = trace_macros || definition.used_parameters & (1 << parameter) != 0;
            let delimiter = &definition.delimiters[parameter];
            let argument = if parameter == 0
                && let Some(default) = &definition.optional_default
            {
                match self.next_argument_token(true, None, &[])? {
                    Some(TexToken {
                        kind: TexTokenKind::Character('[', CatCode::Other),
                        ..
                    }) => self.collect_delimited_argument(
                        call,
                        &[TexTokenKind::Character(']', CatCode::Other)],
                        definition.long,
                        capture,
                    )?,
                    pending => {
                        if let Some(token) = pending {
                            self.unread(token);
                        }
                        Rc::clone(default)
                    }
                }
            } else if !delimiter.is_empty() {
                self.collect_delimited_argument(call, delimiter, definition.long, capture)?
            } else if capture {
                self.scan_argument_inner::<true>(call, definition.long)?
                    .expect("captured macro argument")
            } else {
                self.scan_argument_inner::<false>(call, definition.long)?;
                Rc::clone(&self.empty_argument)
            };
            if trace_macros {
                self.trace_macro_argument(definition, parameter, &argument, call)?;
            }
            Ok(argument)
        };
        let count = usize::from(definition.params);
        if definition.used_parameters == 0 {
            for parameter in 0..count {
                scan(parameter)?;
            }
            return Ok(MacroArguments::Inline([None, None]));
        }
        Ok(match count {
            1 => MacroArguments::Inline([Some(scan(0)?), None]),
            2 => MacroArguments::Inline([Some(scan(0)?), Some(scan(1)?)]),
            _ => {
                let mut arguments = Vec::with_capacity(count);
                for parameter in 0..count {
                    arguments.push(scan(parameter)?);
                }
                MacroArguments::Many(arguments.into_boxed_slice())
            }
        })
    }

    #[inline]
    fn capture_argument(&mut self, tokens: &[TexToken]) -> Rc<[TexToken]> {
        if tokens.is_empty() {
            return Rc::clone(&self.empty_argument);
        }
        // A live expansion or diagnostic frame keeps its tokens immutable.
        if let Some(slots) = self.short_arguments.get_mut(tokens.len() - 1) {
            for slot in slots {
                let Some(shared) = slot else {
                    return Rc::clone(slot.insert(Rc::from(tokens)));
                };
                if let Some(buffer) = Rc::get_mut(shared) {
                    buffer.copy_from_slice(tokens);
                    return Rc::clone(shared);
                }
            }
        }
        Rc::from(tokens)
    }

    fn collect_argument(
        &mut self,
        capture: bool,
        scan: impl FnOnce(
            &mut Self,
            &mut Vec<TexToken>,
        ) -> Result<std::ops::Range<usize>, ArgumentError>,
    ) -> Result<Rc<[TexToken]>, ArgumentError> {
        // Own the buffer across raw reads so a nested scan can use its own.
        let mut tokens = std::mem::take(&mut self.argument_buffer);
        let result = scan(self, &mut tokens).map(|range| {
            if capture {
                self.capture_argument(&tokens[range])
            } else {
                Rc::clone(&self.empty_argument)
            }
        });
        tokens.clear();
        if tokens.capacity() <= MAX_REUSABLE_ARGUMENT_TOKENS
            && tokens.capacity() > self.argument_buffer.capacity()
        {
            self.argument_buffer = tokens;
        }
        result
    }

    fn scan_argument(&mut self, call: Origin, long: bool) -> Result<Rc<[TexToken]>, CompileError> {
        self.scan_restricted(outer::ScannerStatus::Matching, call, |engine| {
            engine
                .scan_argument_inner::<true>(call, long)
                .map(|tokens| tokens.expect("captured macro argument"))
                .map_err(|error| error.strict(engine))
        })
    }

    #[inline(always)]
    fn next_argument_token(
        &mut self,
        skip_spaces: bool,
        opening: Option<TexToken>,
        partial: &[TexToken],
    ) -> Result<Option<TexToken>, Box<CompileError>> {
        loop {
            let token = if skip_spaces {
                self.next_nonspace_raw()?
            } else {
                self.next_raw()?
            };
            let Some(key) = self.take_forbidden_argument() else {
                return Ok(token);
            };
            let outer = token.expect("interrupted macro argument");
            self.recover_forbidden_argument(key, outer, opening, partial)?;
            if !skip_spaces {
                return Ok(Some(TexToken {
                    kind: TexTokenKind::Space,
                    origin: outer.origin,
                }));
            }
        }
    }

    fn scan_argument_inner<const CAPTURE: bool>(
        &mut self,
        call: Origin,
        long: bool,
    ) -> Result<Option<Rc<[TexToken]>>, ArgumentError> {
        let first = loop {
            let token = self.next_argument_token(true, None, &[])?.ok_or_else(|| {
                self.source_map
                    .error(call, "missing undelimited macro argument")
            })?;
            if !matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup)) {
                break token;
            }
            self.recover_extra_argument_brace(token, "unexpected closing group in macro argument")?;
        };
        self.check_argument_token(first, long, None, &[])?;
        if !matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Ok(CAPTURE.then(|| self.capture_argument(&[first])));
        }
        if CAPTURE {
            return self
                .collect_argument(true, |engine, tokens| {
                    engine.scan_grouped_argument::<true>(first, long, tokens)?;
                    Ok(0..tokens.len())
                })
                .map(Some);
        }
        self.scan_grouped_argument::<false>(first, long, &mut Vec::new())?;
        Ok(None)
    }

    fn scan_grouped_argument<const CAPTURE: bool>(
        &mut self,
        opening: TexToken,
        long: bool,
        tokens: &mut Vec<TexToken>,
    ) -> Result<(), ArgumentError> {
        let preview = !CAPTURE && self.runtime.active_error_recovery().is_some();
        let mut depth = 0_usize;
        loop {
            if self.walk_grouped_argument::<CAPTURE>(long, preview, &mut depth, tokens) {
                break;
            }
            let token = self
                .next_argument_token(false, Some(opening), tokens)?
                .ok_or_else(|| {
                    self.source_map
                        .error(opening.origin, "unclosed macro argument")
                })?;
            self.check_argument_token(token, long, Some((opening, depth + 1)), tokens)?;
            match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => {
                    depth += 1;
                }
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            if CAPTURE || (preview && tokens.len() < diagnostics::RUNAWAY_PREVIEW_TOKENS) {
                tokens.push(token);
            }
        }
        Ok(())
    }

    fn scan_delimited_argument(
        &mut self,
        call: Origin,
        delimiter: &[TexTokenKind],
        long: bool,
    ) -> Result<Rc<[TexToken]>, CompileError> {
        self.scan_restricted(outer::ScannerStatus::Matching, call, |engine| {
            engine
                .collect_delimited_argument(call, delimiter, long, true)
                .map_err(|error| error.strict(engine))
        })
    }

    fn collect_delimited_argument(
        &mut self,
        call: Origin,
        delimiter: &[TexTokenKind],
        long: bool,
        capture: bool,
    ) -> Result<Rc<[TexToken]>, ArgumentError> {
        self.collect_argument(capture, |engine, tokens| {
            engine.scan_delimited_argument_inner(call, delimiter, long, tokens)
        })
    }

    fn scan_delimited_argument_inner(
        &mut self,
        call: Origin,
        delimiter: &[TexTokenKind],
        long: bool,
        tokens: &mut Vec<TexToken>,
    ) -> Result<std::ops::Range<usize>, ArgumentError> {
        // Only unmatched input belongs to the argument. In particular, TeX
        // permits \par in a non-long macro's delimiter, and it also permits
        // a formerly matched \par when a partial delimiter is abandoned.
        // Keep a prefix length rather than rechecking every accumulated
        // suffix: repeated prefixes then take linear time, without storing
        // a second per-token top-level flag array.
        let track_group = |kind, depth: &mut usize, first_end: &mut Option<usize>, index| match kind
        {
            TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
            TexTokenKind::Character(_, CatCode::EndGroup) => {
                *depth -= 1;
                if *depth == 0 && first_end.is_none() {
                    *first_end = Some(index + 1);
                }
            }
            _ => {}
        };
        debug_assert!(!delimiter.is_empty());
        let mut short = [0_usize; 8];
        let mut long_prefixes;
        let prefixes = if delimiter.len() <= short.len() {
            &mut short[..delimiter.len()]
        } else {
            long_prefixes = vec![0_usize; delimiter.len()];
            long_prefixes.as_mut_slice()
        };
        if delimiter.len() > 1 {
            let mut prefix = 0;
            for index in 1..delimiter.len() {
                while prefix > 0 && delimiter[index] != delimiter[prefix] {
                    prefix = prefixes[prefix - 1];
                }
                if delimiter[index] == delimiter[prefix] {
                    prefix += 1;
                }
                prefixes[index] = prefix;
            }
        }
        let mut matched = 0_usize;
        let mut depth = 0_usize;
        let mut first_group_end = None;
        // A one-token delimiter other than #{ has no state left to settle.
        let single = delimiter.len() == 1
            && !matches!(
                delimiter[0],
                TexTokenKind::Character(_, CatCode::BeginGroup)
            );
        loop {
            if matched == 0
                && self.walk_delimited_argument(
                    delimiter[0],
                    single,
                    long,
                    &mut depth,
                    &mut first_group_end,
                    tokens,
                )
            {
                break;
            }
            let token = self
                .next_argument_token(false, None, &tokens[..tokens.len() - matched])?
                .ok_or_else(|| {
                    self.source_map
                        .error(call, "runaway delimited macro argument")
                })?;
            if depth == 0 {
                while matched > 0 && token.kind != delimiter[matched] {
                    matched = prefixes[matched - 1];
                }
                if token.kind == delimiter[matched] {
                    if matched + 1 == delimiter.len() {
                        if matches!(token.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                            self.alignment_back_token(token);
                        }
                        tokens.truncate(tokens.len() - matched);
                        break;
                    }
                    tokens.push(token);
                    matched += 1;
                    continue;
                }
            }
            if depth == 0 && matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup)) {
                self.recover_extra_argument_brace(
                    token,
                    "unexpected closing group in delimited macro argument",
                )?;
                continue;
            }
            self.check_argument_token(token, long, None, tokens)?;
            track_group(token.kind, &mut depth, &mut first_group_end, tokens.len());
            tokens.push(token);
        }
        // Strip braces only when a single group spans the whole argument.
        if first_group_end == Some(tokens.len())
            && matches!(
                tokens[0].kind,
                TexTokenKind::Character(_, CatCode::BeginGroup)
            )
        {
            Ok(1..tokens.len() - 1)
        } else {
            Ok(0..tokens.len())
        }
    }

    #[inline]
    fn check_argument_token(
        &mut self,
        token: TexToken,
        long: bool,
        group: Option<(TexToken, usize)>,
        tokens: &[TexToken],
    ) -> Result<(), ArgumentError> {
        // The runaway check compares the current paragraph token by identity.
        if self.argument_rejects_paragraph(long) && self.is_paragraph_token(token.kind) {
            return Err(self.runaway_argument(token, group, tokens));
        }
        Ok(())
    }

    #[inline]
    fn argument_rejects_paragraph(&self, long: bool) -> bool {
        !long || self.argument_state() != outer::ArgumentState::Scanning
    }

    #[cold]
    fn runaway_argument(
        &mut self,
        token: TexToken,
        group: Option<(TexToken, usize)>,
        tokens: &[TexToken],
    ) -> ArgumentError {
        if self.alignment_active() {
            if let Some((opening, depth)) = group {
                for _ in 0..depth {
                    self.alignment_back_token(opening);
                }
            } else {
                for &item in tokens {
                    self.alignment_back_token(item);
                }
            }
        }
        let preview = diagnostics::argument_preview(group.map(|(opening, _)| opening), tokens);
        ArgumentError::Paragraph { token, preview }
    }

    // TeX's get_r_token is specific to primitive definitions. Native helpers
    // validate their own targets without inserting a replacement.
    fn definition_key(&mut self, mut token: TexToken, command: &str) -> Result<Key, CompileError> {
        loop {
            let error = match self.target_key(token, command) {
                Ok(key) => return Ok(key),
                Err(error) => error,
            };
            let Some(recovery) = self.runtime.active_error_recovery() else {
                return Err(error);
            };
            let origin = token.origin;
            let id = if let Some(id) = self.frozen_protection {
                id
            } else {
                let id = self.private_control_id(FROZEN_PROTECTION_NAME, origin)?;
                self.frozen_protection = Some(id);
                id
            };
            self.diagnostic_backup = None;
            self.diagnostic_frame = None;
            // Only non-control tokens are put back. A font identifier from
            // \the is itself a frozen control sequence in TeX.
            if !matches!(token.kind, TexTokenKind::Control(_) | TexTokenKind::Font(_)) {
                let backed = self.alignment_back_token(token);
                self.push_backed_token(backed)?;
            }
            let replacement = TexToken {
                kind: TexTokenKind::Control(id),
                origin,
            };
            self.push_replay(vec![replacement], false, origin)?;
            self.report_missing_control_sequence(recovery, origin)?;
            token = self.next_nonspace_raw()?.ok_or(error)?;
        }
    }

    fn target_key(&self, token: TexToken, command: &str) -> Result<Key, CompileError> {
        match token.kind {
            TexTokenKind::Control(id) if Some(id) == self.conditional_relax => Err(self
                .source_map
                .error(token.origin, "cannot redefine TeX's frozen relax token")),
            TexTokenKind::Control(id)
                if Some(id) == self.alignments.frozen.preamble_marker
                    || Some(id) == self.alignments.frozen.end_template
                    || Some(id) == self.alignments.frozen.endv =>
            {
                Err(self
                    .source_map
                    .error(token.origin, "cannot redefine TeX's frozen alignment token"))
            }
            TexTokenKind::Control(id) => Ok(Key::Control(id)),
            TexTokenKind::Active(ch) => Ok(Key::Active(ch)),
            _ => Err(self.source_map.error(
                token.origin,
                format!("{command} target must be a control sequence or active character"),
            )),
        }
    }

    fn new_group(&self, entry: GroupEntry, origin: Origin) -> Group {
        Group {
            kind: entry.kind(),
            entry,
            start: self.input_line_checkpoint(),
            origin,
            saves: self.saves.boundary(),
            after: Vec::new(),
        }
    }

    fn begin_group(&mut self, entry: GroupEntry, origin: Origin) -> Result<(), CompileError> {
        let mut group = self.new_group(entry, origin);
        if self.count_value(parameters::TRACING_GROUPS) > 0 {
            group.start = self.resolve_trace_line(group.start);
            self.trace_group(&group, GroupTrace::Enter, origin)?;
        }
        self.groups.push(group);
        Ok(())
    }

    fn end_group(&mut self, kind: GroupKind, origin: Origin) -> Result<(), CompileError> {
        let Some(group) = self.groups.last() else {
            return Err(self.source_map.error(origin, "unmatched closing TeX group"));
        };
        let output = group.kind == GroupKind::Output && kind == GroupKind::Brace;
        if group.kind != kind && !output {
            return Err(self
                .source_map
                .error(origin, "mismatched TeX group closing token"));
        }
        let insertion = group.kind == GroupKind::Insert;
        if output {
            self.check_output_group_end(origin)?;
        }
        if insertion {
            self.capture_insertion_group_settings();
        }
        self.box_before_group_close();
        let group = self.groups.pop().expect("group presence checked");
        self.unsave(group.saves, origin)?;
        // A local assignment to tracinggroups has already reverted at group exit.
        if group.kind != GroupKind::Frontend && self.count_value(parameters::TRACING_GROUPS) > 0 {
            self.trace_group(&group, GroupTrace::Leave, origin)?;
        }
        self.check_group_input(&group, origin)?;
        if self.fonts.initialized {
            self.sync_font_measurements();
        }
        self.replay_after_group(group.after, origin)?;
        if output {
            self.finish_output_routine(origin)?;
        }
        Ok(())
    }

    fn assign_meaning(
        &mut self,
        key: Key,
        meaning: Meaning,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.assign_equivalent(
            SavedKey::Meaning(key),
            global,
            origin,
            meaning,
            |engine, meaning| {
                let previous = engine.bindings.get(&key);
                (
                    SavedValue::Meaning(key, previous.cloned()),
                    !meaning.same_equivalent(previous),
                )
            },
            |engine, meaning| {
                engine.bindings.insert(key, meaning);
            },
        )
    }

    fn assign_catcode_value(
        &mut self,
        ch: char,
        value: CatCode,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.assign_equivalent(
            SavedKey::Catcode(ch),
            global,
            origin,
            value,
            |engine, &value| {
                let previous = engine.catcode(ch);
                (SavedValue::Catcode(ch, previous), previous != value)
            },
            |engine, value| engine.set_catcode(ch, value),
        )
    }

    fn set_catcode(&mut self, ch: char, value: CatCode) {
        if ch.is_ascii() {
            self.ascii_catcodes[ch as usize] = value;
        } else if value
            == if self.runtime.native_bootstrap && self.input_mode == TexInputMode::Unicode {
                default_unicode_catcode(ch)
            } else {
                CatCode::Other
            }
        {
            self.unicode_catcodes.remove(&ch);
        } else {
            self.unicode_catcodes.insert(ch, value);
        }
    }

    #[inline]
    fn catcode(&self, ch: char) -> CatCode {
        if ch.is_ascii() {
            self.ascii_catcodes[ch as usize]
        } else {
            self.unicode_catcodes.get(&ch).copied().unwrap_or_else(|| {
                if self.runtime.native_bootstrap && self.input_mode == TexInputMode::Unicode {
                    default_unicode_catcode(ch)
                } else {
                    CatCode::Other
                }
            })
        }
    }

    // Frozen controls have printed names but no public entry for \csname.
    fn private_control_id(&mut self, name: &str, origin: Origin) -> Result<u32, CompileError> {
        let id = u32::try_from(self.source_map.names.len()).map_err(|_| {
            self.source_map
                .error(origin, "control sequence name limit exceeded")
        })?;
        self.source_map.names.push(name.to_owned());
        Ok(id)
    }

    fn intern(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.name_ids.get(name) {
            return id;
        }
        let id = u32::try_from(self.source_map.names.len()).expect("name limit exceeds u32");
        self.source_map.names.push(name.to_owned());
        Rc::make_mut(&mut self.name_ids).insert(Rc::from(name), id);
        if name == "par" {
            self.par_control_id = Some(id);
        }
        id
    }

    fn original_token_alias(&self, token: TexToken) -> Option<TexToken> {
        let (original, converted) = self.converted_alias?;
        (token.origin == original.origin && token.kind == converted).then_some(original)
    }

    fn restore_token_alias(&mut self, token: TexToken) -> TexToken {
        if let Some(original) = self.original_token_alias(token) {
            self.converted_alias = None;
            original
        } else {
            token
        }
    }

    fn unread(&mut self, token: TexToken) {
        debug_assert!(self.lookahead.is_none());
        let token = self.alignment_back_token(token);
        if self.scanning_input_name {
            // WEB back_input drops an exhausted list before backing up its
            // last token, including the frozen relax inserted before input.
            self.diagnostic_frame = None;
        }
        self.lookahead = Some(token);
        self.lookahead_frozen = self.raw_frozen;
        // This is TeX back_input: the original token is saved, while its
        // already consumed dont_expand marker is not restored.
        self.raw_noexpand = false;
    }

    fn next_nonspace_raw(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        loop {
            match self.next_raw()? {
                Some(TexToken {
                    kind: TexTokenKind::Space,
                    ..
                }) => {}
                other => return Ok(other),
            }
        }
    }

    fn next_raw(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        let result = self.next_raw_inner();
        if self.alignment_active()
            && let Ok(Some(token)) = result
        {
            return self.next_aligned_raw(token);
        }
        result
    }

    #[inline(never)]
    fn next_aligned_raw(
        &mut self,
        mut token: TexToken,
    ) -> Result<Option<TexToken>, Box<CompileError>> {
        while self.alignment_raw_token(token)? {
            let Some(next) = self.next_raw_inner()? else {
                return Ok(None);
            };
            token = next;
        }
        Ok(Some(token))
    }

    #[inline(always)]
    fn next_raw_inner(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        self.converted_alias = None;
        self.raw_noexpand = false;
        self.diagnostic_frame = None;
        self.diagnostic_backup = None;
        if let Some(mut token) = self.lookahead {
            self.lookahead = None;
            self.diagnostic_backup = Some(SingleTokenContext::Reread(token));
            self.raw_frozen = self.lookahead_frozen;
            self.check_outer_validity(&mut token)?;
            return Ok(Some(token));
        }
        let mut token = loop {
            let step = match self.frames.last_mut() {
                Some(
                    InputFrame::Body {
                        definition,
                        index,
                        trace,
                        ..
                    }
                    | InputFrame::BodyMany {
                        definition,
                        index,
                        trace,
                        ..
                    },
                ) => match definition.body.get(*index as usize) {
                    Some(&BodyItem::Token(mut token)) => {
                        *index += 1;
                        token.origin.expansion = Some(*trace);
                        FrameStep::Token {
                            token,
                            frozen: false,
                            finished: *index as usize == definition.body.len(),
                        }
                    }
                    Some(&BodyItem::Parameter(parameter)) => {
                        if let Some(token) = self.enter_macro_argument(parameter)? {
                            self.raw_frozen = false;
                            break token;
                        }
                        continue;
                    }
                    None => FrameStep::Pop,
                },
                Some(InputFrame::Argument {
                    tokens,
                    index,
                    trace,
                    ..
                }) => match tokens.get(*index).copied() {
                    Some(mut token) => {
                        *index += 1;
                        token.origin.expansion = Some(*trace);
                        FrameStep::Token {
                            token,
                            frozen: false,
                            finished: *index == tokens.len(),
                        }
                    }
                    None => FrameStep::Pop,
                },
                Some(InputFrame::Replay {
                    tokens,
                    index,
                    frozen,
                }) => FrameStep::list_token(tokens, index, *frozen),
                Some(InputFrame::File(_)) | None => {
                    let nested = !self.frames.is_empty();
                    self.raw_frozen = false;
                    if let Some(token) = self.scan_source()? {
                        break token;
                    }
                    if self.finish_raw_input(nested)? {
                        continue;
                    }
                    return Ok(None);
                }
                _ => self.next_input_frame()?,
            };
            match step {
                FrameStep::Token {
                    token,
                    frozen,
                    finished,
                } => {
                    if finished {
                        self.diagnostic_frame = self.frames.pop();
                    }
                    self.raw_frozen = frozen;
                    break token;
                }
                FrameStep::Pop => {
                    self.frames.pop();
                }
                FrameStep::Resume => {}
                FrameStep::End => return Ok(None),
            }
        };
        self.check_outer_validity(&mut token)?;
        self.raw_tokens += 1;
        if self.raw_tokens > self.next_token_check {
            self.check_execution(token.origin)?;
        }
        Ok(Some(token))
    }

    #[inline(never)]
    fn enter_macro_argument(
        &mut self,
        parameter: u8,
    ) -> Result<Option<TexToken>, Box<CompileError>> {
        let (tokens, trace, parent) = match self.frames.last_mut() {
            Some(InputFrame::Body {
                key,
                definition,
                index,
                args,
                trace,
            }) => {
                *index += 1;
                let tokens = Rc::clone(
                    args[parameter as usize]
                        .as_ref()
                        .expect("macro argument captured"),
                );
                let trace = *trace;
                let parent = (*index as usize == definition.body.len()).then(|| ArgumentParent {
                    definition: Rc::clone(definition),
                    key: *key,
                });
                (tokens, trace, parent)
            }
            Some(InputFrame::BodyMany {
                key,
                definition,
                index,
                args,
                trace,
            }) => {
                *index += 1;
                let tokens = Rc::clone(&args[parameter as usize]);
                let trace = *trace;
                let parent = (*index as usize == definition.body.len()).then(|| ArgumentParent {
                    definition: Rc::clone(definition),
                    key: *key,
                });
                (tokens, trace, parent)
            }
            _ => unreachable!(),
        };
        if parent.is_some() {
            self.frames.pop();
        }
        let Some(mut token) = tokens.first().copied() else {
            return Ok(None);
        };
        if self.frames.len() >= MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(
                    Origin {
                        span: Span {
                            start: self.source_base + self.cursor,
                            end: self.source_base + self.cursor,
                        },
                        expansion: Some(trace),
                    },
                    "macro expansion depth exceeded",
                )
                .into());
        }
        token.origin.expansion = Some(trace);
        let finished = tokens.len() == 1;
        let frame = InputFrame::Argument {
            tokens,
            index: 1,
            trace,
            parent,
        };
        if finished {
            self.diagnostic_frame = Some(frame);
        } else {
            self.frames.push(frame);
        }
        Ok(Some(token))
    }

    #[inline(never)]
    fn finish_raw_input(&mut self, nested: bool) -> Result<bool, Box<CompileError>> {
        if self.replay_end_of_file_hook()? {
            return Ok(true);
        }
        if !nested {
            self.check_scanner_file_end(None)?;
            return Ok(!self.frames.is_empty());
        }
        self.finish_input_scope()?;
        self.trace_input_eof()?;
        let end = self.source_base + self.source_limit;
        let Some(InputFrame::File(file)) = self.frames.pop() else {
            unreachable!()
        };
        let FileFrame {
            source,
            cursor,
            limit,
            base,
            source_index,
            line_state,
            restore_at_catcode,
            synthetic_endline_consumed,
            input_line,
            pseudo_input,
        } = *file;
        self.source = source;
        self.cursor = cursor;
        self.source_limit = limit;
        self.source_base = base;
        self.source_index = source_index;
        self.line_state = line_state;
        self.synthetic_endline_consumed = synthetic_endline_consumed;
        self.input_line = input_line;
        self.pseudo_input = pseudo_input;
        if let Some(category) = restore_at_catcode {
            self.set_catcode('@', category);
        }
        self.check_scanner_file_end(Some(end))?;
        Ok(true)
    }

    #[inline(never)]
    fn next_input_frame(&mut self) -> Result<FrameStep, Box<CompileError>> {
        let step = match self.frames.last_mut() {
            Some(InputFrame::Noexpand { token }) => {
                let token = *token;
                self.raw_noexpand = self.token_command_expandable(token.kind);
                FrameStep::Token {
                    token,
                    frozen: false,
                    finished: true,
                }
            }
            Some(InputFrame::BackedUp { token, frozen }) => FrameStep::Token {
                token: *token,
                frozen: *frozen,
                finished: true,
            },
            Some(InputFrame::Boundary) => FrameStep::End,
            Some(InputFrame::LatexReturn { resource, origin }) => {
                let (resource, origin) = (*resource, *origin);
                if self.latex_callback_deferred() {
                    return Ok(FrameStep::End);
                }
                self.frames.pop();
                self.finish_latex(resource, origin)?;
                FrameStep::Resume
            }
            Some(InputFrame::CloseFrontendGroup {
                origin,
                expected_depth,
            }) => {
                let (origin, expected_depth) = (*origin, *expected_depth);
                self.frames.pop();
                if self.group_depth() != expected_depth {
                    return Err(self
                        .source_map
                        .error(
                            origin,
                            "environment end body did not restore its group depth",
                        )
                        .into());
                }
                self.end_group(GroupKind::Frontend, origin)?;
                FrameStep::Resume
            }
            Some(InputFrame::OutputEnd { origin }) => {
                return Err(self
                    .source_map
                    .error(*origin, "output routine ended without closing its group")
                    .into());
            }
            Some(
                InputFrame::Body { .. }
                | InputFrame::BodyMany { .. }
                | InputFrame::Argument { .. }
                | InputFrame::Replay { .. }
                | InputFrame::File(_),
            )
            | None => unreachable!(),
            Some(
                InputFrame::TokenList { tokens, index, .. }
                | InputFrame::Write { tokens, index }
                | InputFrame::BackedList { tokens, index },
            ) => FrameStep::list_token(tokens, index, false),
            Some(InputFrame::EndWrite(streams::WriteEnd::Exhausted)) => FrameStep::Pop,
            Some(InputFrame::EndWrite(end)) => {
                let streams::WriteEnd::Closing(origin) = *end else {
                    return Ok(FrameStep::End);
                };
                *end = streams::WriteEnd::Marker;
                FrameStep::Token {
                    token: TexToken {
                        kind: TexTokenKind::Character('}', CatCode::EndGroup),
                        origin,
                    },
                    frozen: false,
                    finished: false,
                }
            }
            Some(InputFrame::AlignmentTemplate(template)) => {
                let AlignmentTemplateFrame {
                    alignment,
                    tokens,
                    index,
                    prefix,
                    trace,
                    end,
                    emitted_end,
                    origin,
                } = template.as_mut();
                match tokens.get(*index).copied() {
                    Some(mut token) => {
                        *index += 1;
                        token.origin.expansion = Some(*trace);
                        FrameStep::Token {
                            token,
                            frozen: false,
                            finished: false,
                        }
                    }
                    None if *prefix => {
                        let (id, origin) = (*alignment, *origin);
                        self.frames.pop();
                        self.finish_alignment_prefix(id, origin)?;
                        FrameStep::Resume
                    }
                    None if !*emitted_end => {
                        *emitted_end = true;
                        let mut origin = *origin;
                        origin.expansion = Some(*trace);
                        FrameStep::Token {
                            token: TexToken {
                                kind: TexTokenKind::Control(*end),
                                origin,
                            },
                            frozen: false,
                            finished: false,
                        }
                    }
                    // WEB end_token_list leaves align_state unchanged after
                    // a discarded v_template. Only do_endv can finish the cell.
                    None if self.runtime.active_error_recovery().is_some() => FrameStep::Pop,
                    None => {
                        return Err(self
                            .source_map
                            .error(
                                *origin,
                                "alignment end-template token was absorbed by another scanner",
                            )
                            .into());
                    }
                }
            }
        };
        Ok(step)
    }

    fn finish_depleted_frames(&mut self) -> Result<(), CompileError> {
        loop {
            if let Some(InputFrame::AlignmentTemplate(template)) = self.frames.last() {
                if template.prefix && template.index >= template.tokens.len() {
                    let (id, origin) = (template.alignment, template.origin);
                    self.frames.pop();
                    self.finish_alignment_prefix(id, origin)?;
                    continue;
                }
                break;
            }
            if self.frame_is_finished() {
                self.frames.pop();
            } else {
                break;
            }
        }
        Ok(())
    }

    fn frame_is_finished(&self) -> bool {
        match self.frames.last() {
            Some(
                InputFrame::Body {
                    definition, index, ..
                }
                | InputFrame::BodyMany {
                    definition, index, ..
                },
            ) => *index as usize == definition.body.len(),
            Some(InputFrame::Argument { tokens, index, .. }) => *index == tokens.len(),
            Some(
                InputFrame::Replay { tokens, index, .. }
                | InputFrame::TokenList { tokens, index, .. }
                | InputFrame::Write { tokens, index }
                | InputFrame::BackedList { tokens, index },
            ) => *index == tokens.len(),
            Some(InputFrame::AlignmentTemplate(_)) => false,
            Some(InputFrame::Boundary | InputFrame::EndWrite(_)) => false,
            Some(InputFrame::File(_)) => false,
            Some(InputFrame::CloseFrontendGroup { .. }) => false,
            Some(InputFrame::OutputEnd { .. }) => false,
            Some(InputFrame::LatexReturn { .. }) => false,
            Some(InputFrame::Noexpand { .. }) => false,
            Some(InputFrame::BackedUp { .. }) => false,
            None => false,
        }
    }

    fn scan_source(&mut self) -> Result<Option<TexToken>, Box<CompileError>> {
        loop {
            let Some(InputChar {
                ch,
                cat,
                span,
                synthetic: physical_endline,
            }) = self.take_input_char()
            else {
                return Ok(None);
            };
            let origin = Origin {
                span,
                expansion: None,
            };
            match cat {
                CatCode::Ignored => {
                    if physical_endline {
                        self.line_state = LineState::NewLine;
                    }
                }
                CatCode::Invalid => {
                    self.recover_invalid_input_character(origin)?;
                    if physical_endline {
                        self.line_state = LineState::NewLine;
                    }
                }
                CatCode::Comment => {
                    if !physical_endline {
                        self.discard_physical_line_tail();
                    }
                    self.line_state = LineState::NewLine;
                }
                CatCode::Space => {
                    let previous = self.line_state;
                    self.line_state = if physical_endline || matches!(previous, LineState::NewLine)
                    {
                        LineState::NewLine
                    } else {
                        LineState::SkipBlanks
                    };
                    if matches!(previous, LineState::MidLine) {
                        return Ok(Some(TexToken {
                            kind: TexTokenKind::Space,
                            origin,
                        }));
                    }
                }
                CatCode::EndOfLine => {
                    if !physical_endline {
                        // TeX's car_ret handler finishes the current physical
                        // input line, even when an ordinary character was
                        // assigned category 5.
                        self.discard_physical_line_tail();
                    }
                    let previous = self.line_state;
                    self.line_state = LineState::NewLine;
                    match previous {
                        LineState::NewLine => {
                            return Ok(Some(self.paragraph_token(origin)));
                        }
                        LineState::MidLine => {
                            return Ok(Some(TexToken {
                                kind: TexTokenKind::Space,
                                origin,
                            }));
                        }
                        LineState::SkipBlanks => {}
                    }
                }
                CatCode::Escape => return Ok(Some(self.scan_control(origin)?)),
                CatCode::Active => {
                    self.line_state = if physical_endline {
                        LineState::NewLine
                    } else {
                        LineState::MidLine
                    };
                    return Ok(Some(TexToken {
                        kind: TexTokenKind::Active(ch),
                        origin,
                    }));
                }
                _ => {
                    self.line_state = if physical_endline {
                        LineState::NewLine
                    } else {
                        LineState::MidLine
                    };
                    return Ok(Some(TexToken {
                        kind: TexTokenKind::Character(ch, cat),
                        origin,
                    }));
                }
            }
        }
    }

    fn intern_scanned_name(&mut self, name: String) -> u32 {
        let id = self.intern(&name);
        self.recycle_name_buffer(name);
        id
    }

    fn recycle_name_buffer(&mut self, mut name: String) {
        if name.capacity() <= MAX_REUSABLE_NAME_BYTES
            && name.capacity() > self.name_buffer.capacity()
        {
            name.clear();
            self.name_buffer = name;
        }
    }

    fn scan_control(&mut self, escape: Origin) -> Result<TexToken, CompileError> {
        let Some(first) = self.take_char() else {
            let id = self.intern("");
            return Ok(TexToken {
                kind: TexTokenKind::Control(id),
                origin: escape,
            });
        };
        if !first.synthetic && first.span.end - first.span.start > first.ch.len_utf8() {
            self.record_control_decoding(first.span, first.ch);
        }
        // Every nonletter names a control symbol, including ignored, comment
        // and invalid characters. A space skips blanks but keeps its identity.
        let mut name = std::mem::take(&mut self.name_buffer);
        name.push(first.ch);
        let mut crossed_line = first.synthetic;
        if first.cat == CatCode::Letter && !crossed_line {
            let line = self.input_line.expect("scanned a physical letter");
            for &byte in &self.source.as_bytes()[self.cursor..line.end] {
                if !byte.is_ascii() || self.ascii_catcodes[byte as usize] != CatCode::Letter {
                    break;
                }
                name.push(char::from(byte));
                self.cursor += 1;
            }
            while let Some(input) = self.decoded_char() {
                if !input.synthetic && input.span.end - input.span.start > input.ch.len_utf8() {
                    self.record_control_decoding(input.span, input.ch);
                }
                if input.cat != CatCode::Letter {
                    break;
                }
                self.advance_char(input.span, input.synthetic);
                name.push(input.ch);
                if input.synthetic {
                    crossed_line = true;
                    break;
                }
            }
        }
        self.line_state = if crossed_line {
            LineState::NewLine
        } else if matches!(first.cat, CatCode::Letter | CatCode::Space) {
            LineState::SkipBlanks
        } else {
            LineState::MidLine
        };
        let id = self.intern_scanned_name(name);
        Ok(TexToken {
            kind: TexTokenKind::Control(id),
            origin: Origin {
                span: Span {
                    start: escape.span.start,
                    end: self.source_base + self.cursor,
                },
                expansion: None,
            },
        })
    }

    /// Read a physical input character without category-aware rewriting.
    #[inline]
    fn physical_char_at(
        &self,
        cursor: usize,
        synthetic_consumed: bool,
    ) -> Option<(char, Span, bool)> {
        let line = self.input_line?;
        if cursor >= line.end {
            if cursor != line.end || synthetic_consumed {
                return None;
            }
            return Some((
                line.endline?,
                Span {
                    start: self.source_base + line.raw_end,
                    end: self.source_base + line.next,
                },
                true,
            ));
        }
        let byte = *self.source.as_bytes().get(cursor)?;
        let (ch, end) = if byte.is_ascii() || self.input_mode == TexInputMode::ClassicBytes {
            (char::from(byte), cursor + 1)
        } else {
            let ch = self
                .source
                .as_utf8()?
                .get(cursor..line.end)?
                .chars()
                .next()?;
            (ch, cursor + ch.len_utf8())
        };
        Some((
            ch,
            Span {
                start: self.source_base + cursor,
                end: self.source_base + end,
            },
            false,
        ))
    }

    /// Classic TeX ^^ decoding happens lazily, before assigning the resulting
    /// character's category. It also applies inside control sequence names.
    /// Repeated decoding consumes source bytes rather than rewriting a buffer.
    #[inline]
    fn decoded_char(&self) -> Option<InputChar> {
        let (ch, span, synthetic) =
            self.physical_char_at(self.cursor, self.synthetic_endline_consumed)?;
        let mut input = InputChar {
            ch,
            cat: self.catcode(ch),
            span,
            synthetic,
        };
        if input.cat == CatCode::Superscript && !synthetic {
            self.decode_superscript(&mut input);
        }
        Some(input)
    }

    fn decode_superscript(&self, input: &mut InputChar) {
        fn hex(c: char) -> Option<u32> {
            match c {
                '0'..='9' => Some(c as u32 - '0' as u32),
                'a'..='f' => Some(c as u32 - 'a' as u32 + 10),
                _ => None,
            }
        }
        loop {
            let at = input.span.end - self.source_base;
            let Some((second, second_span, second_synthetic)) = self.physical_char_at(at, false)
            else {
                break;
            };
            if second != input.ch || second_synthetic {
                break;
            }
            let Some((third, third_span, third_synthetic)) =
                self.physical_char_at(second_span.end - self.source_base, false)
            else {
                break;
            };
            if !third.is_ascii() {
                break;
            }
            let fourth = if !third_synthetic {
                self.physical_char_at(third_span.end - self.source_base, false)
            } else {
                None
            };
            if let (Some(high), Some((fourth, fourth_span, fourth_synthetic))) =
                (hex(third), fourth)
                && let Some(low) = hex(fourth)
            {
                input.ch =
                    char::from_u32(high * 16 + low).expect("byte character is a Unicode scalar");
                input.span.end = fourth_span.end;
                input.synthetic = fourth_synthetic;
            } else {
                input.ch =
                    char::from_u32((third as u32) ^ 64).expect("ASCII transformation is a scalar");
                input.span.end = third_span.end;
                input.synthetic = third_synthetic;
            }
            input.cat = self.catcode(input.ch);
            if input.cat != CatCode::Superscript || input.synthetic {
                break;
            }
        }
    }

    fn advance_char(&mut self, span: Span, synthetic: bool) {
        self.synthetic_endline_consumed |= synthetic;
        self.cursor = span.end - self.source_base;
    }

    fn take_input_char(&mut self) -> Option<InputChar> {
        loop {
            if self.input_line.is_none() && !self.prepare_input_line() {
                return None;
            }
            if let Some(character) = self.take_char() {
                return Some(character);
            }
            let line = self.input_line.take().expect("input line exists");
            if self.streams.read_context.is_none() {
                self.input_nesting
                    .note_line(line, self.pseudo_input.as_deref());
            }
            self.cursor = line.next;
            self.synthetic_endline_consumed = false;
            self.line_state = LineState::NewLine;
        }
    }

    /// Read the next physical line without tokenizing or consuming characters.
    /// Format restoration needs the first file line's fixed endlinechar before
    /// everyjob executes, just as ordinary input fixes it before main_control.
    fn prepare_input_line(&mut self) -> bool {
        if let Some(input) = &mut self.pseudo_input {
            input.line += 1;
            input.line_start = self.cursor;
        }
        if self.consume_forced_input_end() {
            self.source_limit = self.cursor;
            return false;
        }
        if self.cursor >= self.source_limit {
            return false;
        }
        let (raw_end, next) = if let Some(input) = &self.pseudo_input {
            input.line_bounds(
                &self.source,
                self.cursor,
                self.source_limit,
                self.input_mode,
            )
        } else {
            let bytes = &self.source.as_bytes()[self.cursor..self.source_limit];
            let raw_end = self.cursor
                + bytes
                    .iter()
                    .position(|b| matches!(b, b'\r' | b'\n'))
                    .unwrap_or(bytes.len());
            let next = raw_end
                + if raw_end == self.source_limit {
                    0
                } else if self.source.as_bytes()[raw_end] == b'\r'
                    && self.source.as_bytes().get(raw_end + 1) == Some(&b'\n')
                {
                    2
                } else {
                    1
                };
            (raw_end, next)
        };
        let mut end = raw_end;
        while end > self.cursor && self.source.as_bytes()[end - 1] == b' ' {
            end -= 1;
        }
        // TeX fixes endlinechar when this physical line is read. A
        // same-line assignment changes subsequent lines, not this one.
        let endline = u8::try_from(self.integer_parameters[2])
            .ok()
            .map(char::from);
        self.input_line = Some(InputLine {
            control_edits: None,
            end,
            raw_end,
            next,
            endline,
        });
        self.synthetic_endline_consumed = false;
        true
    }

    fn take_char(&mut self) -> Option<InputChar> {
        let input = self.decoded_char()?;
        self.advance_char(input.span, input.synthetic);
        Some(input)
    }

    fn discard_physical_line_tail(&mut self) {
        if let Some(line) = self.input_line {
            self.cursor = line.next;
            self.synthetic_endline_consumed = true;
        }
    }
}

fn default_unicode_catcode(ch: char) -> CatCode {
    if ch.is_alphabetic() {
        CatCode::Letter
    } else {
        CatCode::Other
    }
}

/// A pinned, independently authored native runtime source, separate from
/// host file lookup and upstream LaTeX distribution sources.
pub fn builtin_input(name: &str) -> Option<crate::InputSource> {
    let text = match name {
        "latech-kernel.ltx" => include_str!("../../../../assets/latex/latech-kernel.ltx"),
        "article.cls" => include_str!("../../../../assets/latex/article.cls"),
        _ => return None,
    };
    Some(crate::InputSource {
        path: format!("latech:{name}"),
        text: Rc::from(text),
    })
}

fn default_ascii_catcodes() -> [CatCode; 128] {
    let mut codes = [CatCode::Other; 128];
    for ch in b'A'..=b'Z' {
        codes[ch as usize] = CatCode::Letter;
    }
    for ch in b'a'..=b'z' {
        codes[ch as usize] = CatCode::Letter;
    }
    codes[b'\\' as usize] = CatCode::Escape;
    codes[b'{' as usize] = CatCode::BeginGroup;
    codes[b'}' as usize] = CatCode::EndGroup;
    codes[b'$' as usize] = CatCode::MathShift;
    codes[b'&' as usize] = CatCode::AlignmentTab;
    codes[b'\r' as usize] = CatCode::EndOfLine;
    codes[b'#' as usize] = CatCode::Parameter;
    codes[b'^' as usize] = CatCode::Superscript;
    codes[b'_' as usize] = CatCode::Subscript;
    codes[0] = CatCode::Ignored;
    codes[b' ' as usize] = CatCode::Space;
    codes[b'\t' as usize] = CatCode::Space;
    codes[b'~' as usize] = CatCode::Active;
    codes[b'%' as usize] = CatCode::Comment;
    codes[127] = CatCode::Invalid;
    codes
}
