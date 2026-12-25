//! Job metadata and an explicit, unformatted initialization profile.
use super::{
    CatCode, Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind,
    bindings::{Seed, TimeWatch},
    diagnostics::ErrorRecovery,
    parameters::{
        Command as ParameterCommand, PDF_ADJUST_SPACING, PDF_FORCE_PAGEBOX, PDF_GEN_TO_UNICODE,
        PDF_INCLUSION_ERRORLEVEL, PDF_MOVE_CHARS, PDF_OPTION_ALWAYS_USE_PDFPAGEBOX,
        PDF_OPTION_PDF_INCLUSION_ERRORLEVEL, PDF_PAGE_ATTR, PDF_PAGE_RESOURCES, PDF_PAGEBOX,
        PDF_PAGES_ATTR, PDF_PROTRUDE_CHARS, PDF_PX_DIMEN, PDF_SUPPRESS_WARNING_PAGE_GROUP,
    },
};
use crate::{CompileError, Origin};

mod random;

/// Numeric character and register bounds, independent of source decoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TexCodeLimits {
    /// Unicode where supported and registers 0 through 32767.
    #[default]
    Native,
    /// TeX82 character and register codes 0 through 255.
    Tex82,
    /// e-TeX character codes 0 through 255 and registers 0 through 32767.
    Etex,
}

impl TexCodeLimits {
    pub(super) const fn max_register_index(self) -> u16 {
        match self {
            Self::Tex82 => 255,
            Self::Native | Self::Etex => 32_767,
        }
    }

    pub(super) const fn byte_character_codes(self) -> bool {
        matches!(self, Self::Tex82 | Self::Etex)
    }
}

/// Global TeX interaction state. The host chooses whether to recover errors.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TexInteractionMode {
    Batch = 0,
    Nonstop = 1,
    Scroll = 2,
    #[default]
    ErrorStop = 3,
}

impl TexInteractionMode {
    fn from_tex_value(value: i64) -> Option<Self> {
        match value {
            0 => Some(Self::Batch),
            1 => Some(Self::Nonstop),
            2 => Some(Self::Scroll),
            3 => Some(Self::ErrorStop),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Year,
    Month,
    Day,
    Time,
    Jobname,
    Creationdate,
    Shellescape,
    Randomseed,
    Setrandomseed,
    ParTokenName,
    Uniformdeviate,
    Etexversion,
    Etexrevision,
    Pdftexversion,
    Pdftexrevision,
    Pdftexbanner,
    PdfLastXPos,
    PdfLastYPos,
    PdfCatalog,
    PdfInfo,
    PdfMapFile,
    PdfTrailerId,
    PdfGlyphToUnicode,
    PdfFontAttr,
    PdfNoBuiltinToUnicode,
    PdfFontSize,
    PdfIncludeChars,
    Currentgrouplevel,
    Currentgrouptype,
    Currentiflevel,
    Currentiftype,
    Currentifbranch,
    Interactionmode,
    Batchmode,
    Nonstopmode,
    Scrollmode,
    Errorstopmode,
    End,
    Dump,
}
pub(super) const PDFTEX_IDENTITY: [(&str, Primitive); 3] = [
    ("pdftexversion", Primitive::Runtime(Command::Pdftexversion)),
    (
        "pdftexrevision",
        Primitive::Runtime(Command::Pdftexrevision),
    ),
    ("pdftexbanner", Primitive::Runtime(Command::Pdftexbanner)),
];
const PDFTEX_COMPARISONS: [(&str, Primitive); 2] = [
    ("ifpdfabsnum", Primitive::Ifpdfabsnum),
    ("ifpdfabsdim", Primitive::Ifpdfabsdim),
];
const PDFTEX_FORMS: [(&str, Primitive); 3] = [
    (
        "pdfxform",
        Primitive::Image(super::images::Command::RegisterForm),
    ),
    (
        "pdfrefxform",
        Primitive::Image(super::images::Command::ReferenceForm),
    ),
    (
        "pdflastxform",
        Primitive::Image(super::images::Command::Integer(
            super::images::ImageInteger::LastForm,
        )),
    ),
];
const PDFTEX_OBJECTS: [(&str, Primitive); 5] = [
    (
        "pdfobj",
        Primitive::Image(super::images::Command::RegisterObject),
    ),
    (
        "pdfrefobj",
        Primitive::Image(super::images::Command::ReferenceObject),
    ),
    (
        "pdflastobj",
        Primitive::Image(super::images::Command::Integer(
            super::images::ImageInteger::LastObject,
        )),
    ),
    (
        "pdfpageresources",
        Primitive::Parameter(ParameterCommand::Tokens(PDF_PAGE_RESOURCES)),
    ),
    (
        "pdfpageattr",
        Primitive::Parameter(ParameterCommand::Tokens(PDF_PAGE_ATTR)),
    ),
];

const PDFTEX_UTILITIES: [(&str, Primitive); 4] = [
    (
        "leftmarginkern",
        Primitive::Utility(super::utilities::Command::LeftMarginKern),
    ),
    (
        "rightmarginkern",
        Primitive::Utility(super::utilities::Command::RightMarginKern),
    ),
    (
        "pdfmatch",
        Primitive::Utility(super::utilities::Command::Match),
    ),
    (
        "pdflastmatch",
        Primitive::Utility(super::utilities::Command::LastMatch),
    ),
];

const PDFTEX_MICROTYPE_PARAMETERS: [(&str, Primitive); 2] = [
    (
        "pdfadjustspacing",
        Primitive::Parameter(ParameterCommand::Integer(PDF_ADJUST_SPACING)),
    ),
    (
        "pdfprotrudechars",
        Primitive::Parameter(ParameterCommand::Integer(PDF_PROTRUDE_CHARS)),
    ),
];

const PDFTEX_UNICODE: [(&str, Primitive); 2] = [
    (
        "pdfglyphtounicode",
        Primitive::Runtime(Command::PdfGlyphToUnicode),
    ),
    (
        "pdfgentounicode",
        Primitive::Parameter(ParameterCommand::Integer(PDF_GEN_TO_UNICODE)),
    ),
];

const PDFTEX_PARAGRAPH_COMMANDS: [(&str, Primitive); 2] = [
    (
        "partokencontext",
        Primitive::Parameter(ParameterCommand::Integer(
            super::parameters::PAR_TOKEN_CONTEXT,
        )),
    ),
    ("partokenname", Primitive::Runtime(Command::ParTokenName)),
];

const PDFTEX_PAGES_ATTR: [(&str, Primitive); 1] = [(
    "pdfpagesattr",
    Primitive::Parameter(ParameterCommand::Tokens(PDF_PAGES_ATTR)),
)];

const PDFTEX_IMAGE_GEOMETRY: [(&str, Primitive); 2] = [
    (
        "pdfpagebox",
        Primitive::Parameter(ParameterCommand::Integer(PDF_PAGEBOX)),
    ),
    (
        "pdfpxdimen",
        Primitive::Parameter(ParameterCommand::Measurement(
            super::dimensions::RegisterKind::Dimen,
            PDF_PX_DIMEN,
        )),
    ),
];

const PDFTEX_OBSOLETE_PAGEBOX: [(&str, Primitive); 2] = [
    (
        "pdfforcepagebox",
        Primitive::Parameter(ParameterCommand::Integer(PDF_FORCE_PAGEBOX)),
    ),
    (
        "pdfoptionalwaysusepdfpagebox",
        Primitive::Parameter(ParameterCommand::Integer(PDF_OPTION_ALWAYS_USE_PDFPAGEBOX)),
    ),
];

const PDFTEX_INCLUSION: [(&str, Primitive); 3] = [
    (
        "pdfinclusionerrorlevel",
        Primitive::Parameter(ParameterCommand::Integer(PDF_INCLUSION_ERRORLEVEL)),
    ),
    (
        "pdfoptionpdfinclusionerrorlevel",
        Primitive::Parameter(ParameterCommand::Integer(
            PDF_OPTION_PDF_INCLUSION_ERRORLEVEL,
        )),
    ),
    (
        "pdfsuppresswarningpagegroup",
        Primitive::Parameter(ParameterCommand::Integer(PDF_SUPPRESS_WARNING_PAGE_GROUP)),
    ),
];

const PDFTEX_FONT_CONTROLS: [(&str, Primitive); 3] = [
    ("pdffontsize", Primitive::Runtime(Command::PdfFontSize)),
    (
        "pdfmovechars",
        Primitive::Parameter(ParameterCommand::Integer(PDF_MOVE_CHARS)),
    ),
    (
        "pdfincludechars",
        Primitive::Runtime(Command::PdfIncludeChars),
    ),
];

const PDFTEX_POSITION: [(&str, Primitive); 3] = [
    (
        super::pdf_savepos::Command::SavePos.name(),
        Primitive::PdfSavePos(super::pdf_savepos::Command::SavePos),
    ),
    ("pdflastxpos", Primitive::Runtime(Command::PdfLastXPos)),
    ("pdflastypos", Primitive::Runtime(Command::PdfLastYPos)),
];

const PDFTEX_STRING_CONVERSIONS: [(&str, Primitive); 4] = [
    (
        "pdfescapestring",
        Primitive::Utility(super::utilities::Command::EscapeString),
    ),
    (
        "pdfescapename",
        Primitive::Utility(super::utilities::Command::EscapeName),
    ),
    (
        "pdfescapehex",
        Primitive::Utility(super::utilities::Command::EscapeHex),
    ),
    (
        "pdfunescapehex",
        Primitive::Utility(super::utilities::Command::UnescapeHex),
    ),
];

pub(super) const PDFTEX_EXTENSIONS: [&[(&str, Primitive)]; 20] = [
    &PDFTEX_COMPARISONS,
    &PDFTEX_FORMS,
    &PDFTEX_OBJECTS,
    &PDFTEX_UTILITIES,
    &super::fonts::PDFTEX_FONT_COMMANDS,
    &PDFTEX_MICROTYPE_PARAMETERS,
    &PDFTEX_UNICODE,
    &PDFTEX_PARAGRAPH_COMMANDS,
    &[("pdffontattr", Primitive::Runtime(Command::PdfFontAttr))],
    &[(
        "pdfnobuiltintounicode",
        Primitive::Runtime(Command::PdfNoBuiltinToUnicode),
    )],
    &[
        (
            "pdflastlink",
            Primitive::Image(super::images::Command::Integer(
                super::images::ImageInteger::LastLink,
            )),
        ),
        (
            "pdflastannot",
            Primitive::Image(super::images::Command::Integer(
                super::images::ImageInteger::LastAnnot,
            )),
        ),
    ],
    &super::pdf_links::PDFTEX_RUNNING_LINKS,
    &[(
        "pdfpageref",
        Primitive::Utility(super::utilities::Command::PageRef),
    )],
    &PDFTEX_STRING_CONVERSIONS,
    &PDFTEX_PAGES_ATTR,
    &PDFTEX_POSITION,
    &PDFTEX_IMAGE_GEOMETRY,
    &PDFTEX_OBSOLETE_PAGEBOX,
    &PDFTEX_INCLUSION,
    &PDFTEX_FONT_CONTROLS,
];

pub(super) fn pdftex_primitives() -> impl Iterator<Item = (&'static str, Primitive)> {
    PDFTEX_IDENTITY
        .into_iter()
        .chain(PDFTEX_EXTENSIONS.into_iter().flatten().copied())
}

impl Command {
    pub(super) fn parameter(self) -> Option<u16> {
        match self {
            Self::Year => Some(40020),
            Self::Month => Some(40021),
            Self::Day => Some(40022),
            Self::Time => Some(40023),
            _ => None,
        }
    }
    pub(super) fn expandable(self) -> bool {
        matches!(
            self,
            Self::Jobname
                | Self::Creationdate
                | Self::Etexrevision
                | Self::Pdftexrevision
                | Self::Pdftexbanner
                | Self::Uniformdeviate
                | Self::PdfFontSize
        )
    }
    pub(super) fn assignment(self) -> bool {
        self.parameter().is_some()
            || self == Self::Interactionmode
            || self.selected_interaction().is_some()
    }
    pub(super) fn executable_in_math(self) -> bool {
        self.assignment()
            || matches!(
                self,
                Self::Setrandomseed
                    | Self::ParTokenName
                    | Self::PdfCatalog
                    | Self::PdfInfo
                    | Self::PdfMapFile
                    | Self::PdfTrailerId
                    | Self::PdfGlyphToUnicode
                    | Self::PdfFontAttr
                    | Self::PdfNoBuiltinToUnicode
                    | Self::PdfIncludeChars
            )
    }
    pub(super) fn last_item_query(self) -> bool {
        matches!(
            self,
            Self::Shellescape
                | Self::Randomseed
                | Self::Etexversion
                | Self::Pdftexversion
                | Self::PdfLastXPos
                | Self::PdfLastYPos
                | Self::Currentgrouplevel
                | Self::Currentgrouptype
                | Self::Currentiflevel
                | Self::Currentiftype
                | Self::Currentifbranch
        )
    }
    fn selected_interaction(self) -> Option<TexInteractionMode> {
        match self {
            Self::Batchmode => Some(TexInteractionMode::Batch),
            Self::Nonstopmode => Some(TexInteractionMode::Nonstop),
            Self::Scrollmode => Some(TexInteractionMode::Scroll),
            Self::Errorstopmode => Some(TexInteractionMode::ErrorStop),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Startup {
    Inactive,
    Watch,
    Probe,
}

pub(super) struct State {
    pub(super) initialization: bool,
    pub(super) finished: bool,
    /// The explicit article bootstrap has Unicode character conveniences and
    /// bundled input fallbacks which must never leak into a source format.
    pub(super) native_bootstrap: bool,
    pub(super) capture_format: bool,
    pub(super) dump_origin: Option<Origin>,
    pub(super) stop_token: Option<TexToken>,
    // TeX keeps the mode outside eqtb, so neither groups nor globaldefs restore it.
    interaction_mode: TexInteractionMode,
    pub(super) code_limits: TexCodeLimits,
    pub(super) max_print_line: usize,
    pub(super) error_recovery: Option<ErrorRecovery>,
    // This timestamp is job metadata, independent from mutable TeX registers.
    // The creation date retains the precision and zone supplied by the host.
    creation_date: String,
    read_creation_date: bool,
    pub(super) startup: Startup,
    pub(super) stored_date: Option<String>,
    observed_clock: std::cell::Cell<u8>,
    clock_values: [i64; 4],
    random: random::JobRandom,
}
impl Default for State {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let since_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        let since_epoch = std::time::Duration::ZERO;
        let (clock_values, creation_date) = job_time(since_epoch.as_secs());
        let seed = i64::from(since_epoch.subsec_micros()) * 1_000
            + (since_epoch.as_secs() % 1_000_000) as i64;
        Self {
            initialization: false,
            finished: false,
            native_bootstrap: true,
            capture_format: false,
            dump_origin: None,
            stop_token: None,
            interaction_mode: TexInteractionMode::default(),
            code_limits: TexCodeLimits::default(),
            max_print_line: 79,
            error_recovery: None,
            creation_date,
            read_creation_date: false,
            startup: Startup::Inactive,
            stored_date: None,
            observed_clock: Default::default(),
            clock_values,
            random: random::JobRandom::with_seed(seed),
        }
    }
}
impl State {
    pub(super) fn format_interaction_mode(&self) -> u8 {
        self.interaction_mode as u8
    }

    pub(super) fn from_format(interaction_mode: u8, code_limits: TexCodeLimits) -> Option<Self> {
        Some(Self {
            native_bootstrap: false,
            interaction_mode: TexInteractionMode::from_tex_value(i64::from(interaction_mode))?,
            code_limits,
            ..Self::default()
        })
    }

    pub(super) fn active_error_recovery(&self) -> Option<ErrorRecovery> {
        self.error_recovery
            .filter(|_| self.interaction_mode != TexInteractionMode::ErrorStop)
    }

    pub(super) fn job_clock_values(&self) -> [(u16, i64); 4] {
        std::array::from_fn(|offset| (40020 + offset as u16, self.clock_values[offset]))
    }

    pub(super) fn clone_for_preamble(&self) -> Option<Self> {
        if self.initialization || self.native_bootstrap || self.finished {
            return None;
        }
        Some(Self {
            initialization: self.initialization,
            finished: self.finished,
            native_bootstrap: self.native_bootstrap,
            capture_format: self.capture_format,
            dump_origin: self.dump_origin,
            stop_token: self.stop_token,
            interaction_mode: self.interaction_mode,
            code_limits: self.code_limits,
            max_print_line: self.max_print_line,
            error_recovery: self.error_recovery,
            creation_date: self.creation_date.clone(),
            read_creation_date: self.read_creation_date,
            startup: Startup::Inactive,
            stored_date: self.stored_date.clone(),
            observed_clock: self.observed_clock.clone(),
            clock_values: self.clock_values,
            random: self.random.clone_for_preamble(|| Self::default().random)?,
        })
    }

    pub(super) fn format_job(&self) -> Self {
        Self {
            native_bootstrap: false,
            interaction_mode: self.interaction_mode,
            code_limits: self.code_limits,
            max_print_line: self.max_print_line,
            ..Self::default()
        }
    }
}
impl TexEngine<'_> {
    /// Select numeric code bounds before initialization starts. Jobs restored
    /// from a format inherit the limits chosen at capture.
    pub fn set_code_limits(&mut self, limits: TexCodeLimits) -> Result<(), &'static str> {
        if !self.runtime.initialization || self.raw_tokens != 0 || self.runtime.finished {
            return Err("select TeX code limits before executing initialization source");
        }
        self.runtime.code_limits = limits;
        Ok(())
    }

    pub fn code_limits(&self) -> TexCodeLimits {
        self.runtime.code_limits
    }

    /// Configure TeX's maximum printed line width before execution. The
    /// default is 79 columns; values match TeX's lower bound and remain
    /// bounded so diagnostics cannot request unbounded formatting work.
    pub fn set_max_print_line(&mut self, width: usize) -> Result<(), &'static str> {
        if !(60..=1_000_000).contains(&width) {
            return Err("max_print_line must be between 60 and 1000000");
        }
        self.runtime.max_print_line = width;
        Ok(())
    }

    pub(super) fn max_print_line(&self) -> usize {
        self.runtime.max_print_line
    }

    pub(super) fn max_register_index(&self) -> u16 {
        self.code_limits().max_register_index()
    }

    pub(super) fn byte_character_codes(&self) -> bool {
        self.code_limits().byte_character_codes()
    }

    /// Opt in before execution to continue in a live noninteractive mode
    /// after a well-formed `\errmessage`, an out-of-range value for
    /// `\mathchar`, `\mathchardef`, or `\font ... scaled`, a missing register
    /// index in a shorthand definition, a glue order above `filll`,
    /// a missing operand for `\number` or `\romannumeral`, a standalone last-item
    /// or read-only runtime query, or an out-of-range file stream index. It uses insertion class
    /// zero for a missing or invalid class and supplies a missing opening
    /// brace for an insertion or adjustment. It also recovers a horizontal box
    /// in an insertion class, infinite shrink on an insertion skip, or an occupied
    /// box 255 before page output or after an output routine. It reports and
    /// saturates an out-of-range scanned dimension. It uses zero for a missing
    /// dimension number and assumes `pt` or `mu` for an invalid unit. It
    /// assumes one mu equals one point when glue units are mixed. It scans
    /// and ignores a second infix fraction in the same math list.
    /// It deletes a math list
    /// with insufficient math fonts and recovers a missing second math shift
    /// after a display. It discards an extra closing brace at the outer level
    /// of a formula and uses the digit `0` for an improper
    /// alphabetic constant. Before an outer display alignment, it can
    /// close explicit groups and discard a preceding formula. It can recover
    /// a missing box number in `\setbox`, an improper `\setbox`, a missing or
    /// invalid box specification for `\setbox`, `\shipout`, shifts and
    /// leaders, or missing `$$` after a display alignment, and `\eqno` or
    /// `\leqno` outside math.
    /// It substitutes a null delimiter for a missing one and ignores an
    /// unmatched `\right` or `\middle` in the outer math list.
    /// It inserts missing math group terminators, repairs malformed alignment
    /// templates, and treats an extra alignment tab as a row ending.
    /// It recovers malformed definition targets and macro parameter numbers,
    /// invalid assignment prefixes, missing font identifiers, and invalid
    /// removals from the outer page. It handles invalid input characters,
    /// undefined source controls and extra group closers. It backs up a
    /// forbidden outer token in a register assignment, a skipped branch,
    /// an alignment preamble, a definition or an argument. It backs up a
    /// paragraph ending that interrupts a non-long macro argument.
    /// It saturates oversized integer literals and leaves registers unchanged
    /// on multiplication overflow or division by zero.
    /// It inserts missing math shifts during typesetting, closes restricted
    /// horizontal boxes before vertical commands, and discards misplaced
    /// horizontal rules or leaders without a suitable skip. It recovers a
    /// missing `to` after `\vsplit` and leaves a horizontal operand intact.
    /// It supplies missing comparison operators, ignores extra conditional
    /// delimiters and recovers malformed `\csname` boundaries. Missing opening
    /// braces for boxes and messages keep the unexpected token as input.
    /// Invalid font parameter reads yield zero and writes consume the value.
    /// It makes infinite paragraph and page glue shrinkage finite.
    /// It recovers missing file stream indices and read delimiters. Outer
    /// commands and incomplete groups at EOF stay inside the numbered read.
    /// It inserts a paragraph token before an extra argument-closing brace.
    /// It rejects oversized pages before any of their deferred writes run.
    /// The 100-error limit resets on paragraph completion. Diagnostic counts
    /// and the output byte budget span the whole job.
    /// It uses nullfont when a TeX metric is missing or malformed and uses 10pt
    /// after an invalid font at-size.
    /// During initialization, this also recovers
    /// from bad `\patterns` tokens, nonletters, duplicates, and late loads.
    /// A snapshot retains its interaction value without retaining host opt-in.
    pub fn enable_error_recovery(&mut self, mode: TexInteractionMode) -> Result<(), &'static str> {
        if self.raw_tokens != 0 || self.runtime.finished {
            return Err("error recovery must be configured before executing source");
        }
        self.runtime.interaction_mode = mode;
        self.runtime.error_recovery = Some(ErrorRecovery::default());
        Ok(())
    }

    /// An automatic read stays observable even after an explicit reseed.
    pub fn read_automatic_seed(&self) -> bool {
        self.runtime.random.read_automatic_seed()
    }

    /// The timestamp includes seconds, unlike the four civil clock registers.
    pub fn read_creation_date(&self) -> bool {
        self.runtime.read_creation_date
    }

    /// Track whether a creation date stored by the format is ever consulted
    /// after startup. Cross-clock reuse also requires checking both startups.
    pub fn watch_startup_date(&mut self) {
        if self.raw_tokens == 0 && !self.frames.is_empty() {
            self.runtime.startup = Startup::Watch;
        }
    }

    pub(super) fn finish_startup(&mut self) -> bool {
        if std::mem::replace(&mut self.runtime.startup, Startup::Inactive) == Startup::Probe {
            return true;
        }
        if self.cursor == 0
            && self.runtime.read_creation_date
            && let Some(&id) = self.name_ids.get("c_sys_timestamp_str")
        {
            if self.has_startup_time()
                && let Some(ids) = self.time_constants(self.runtime.clock_values[3])
            {
                self.runtime
                    .observed_clock
                    .set(self.runtime.observed_clock.get() & !TIME);
                self.bindings
                    .set_time_watch(TimeWatch::Watching(ids, Seed::Absent));
            }
            self.bindings.watch(id);
            self.runtime.stored_date = Some(self.runtime.creation_date.clone());
        }
        false
    }

    pub(super) fn time_constants(&self, time: i64) -> Option<[u32; 2]> {
        let ids = [
            *self.name_ids.get("c_sys_minute_int")?,
            *self.name_ids.get("c_sys_hour_int")?,
        ];
        for (id, value) in ids.into_iter().zip([time % 60, time / 60]) {
            if !matches!(self.bindings.get(&Key::Control(id)), Some(Meaning::MathCharacter(n)) if i64::from(*n) == value)
            {
                return None;
            }
        }
        Some(ids)
    }

    fn clock_mask(&self) -> u8 {
        self.runtime.observed_clock.get()
            | match self.bindings.time_watch() {
                TimeWatch::Observed | TimeWatch::Watching(_, Seed::Pending) => TIME,
                TimeWatch::Watching(_, Seed::Derived(id))
                    if self
                        .random_seed_value(id, self.runtime.clock_values)
                        .is_none() =>
                {
                    TIME
                }
                _ => 0,
            }
    }

    /// PGF derives its generator seed from the job time while it loads. The
    /// result can be recomputed for another minute if this exact file text ran
    /// with its ordinary meanings and nothing else consumed the time.
    fn starts_random_seed(&self) -> Option<[u32; 2]> {
        let TimeWatch::Watching(ids, Seed::Absent) = self.bindings.time_watch() else {
            return None;
        };
        let clock = self.runtime.clock_values;
        let start = self.cursor.checked_sub(SEED_READ.len())?;
        let text = self.source.as_bytes().get(start..)?;
        let plain = |name: &str, primitive| {
            let id = self.name_ids.get(name)?;
            matches!(self.bindings.get(&Key::Control(*id)), Some(Meaning::Primitive(p)) if *p == primitive)
                .then_some(())
        };
        plain("begingroup", Primitive::Begingroup)?;
        plain("multiply", Primitive::Multiply)?;
        plain("year", Primitive::Runtime(Command::Year))?;
        plain("ifnum", Primitive::Ifnum)?;
        plain("fi", Primitive::Fi)?;
        plain("xdef", Primitive::Xdef)?;
        plain("the", Primitive::The)?;
        plain("endgroup", Primitive::Endgroup)?;
        let counter = self.name_ids.get("c@pgfmath@counta")?;
        let ordinary = [
            ('\\', CatCode::Escape),
            ('{', CatCode::BeginGroup),
            ('}', CatCode::EndGroup),
            ('%', CatCode::Comment),
            ('@', CatCode::Letter),
            ('=', CatCode::Other),
            ('0', CatCode::Other),
            ('1', CatCode::Other),
        ];
        let ready = text.starts_with(SEED_READ)
            && text[SEED_READ.len()..].starts_with(SEED_REST)
            && self.runtime.observed_clock.get() & TIME == 0
            && self.count_value(40020) == clock[0]
            && clock[0] * clock[3] > 0
            && matches!(self.bindings.get(&Key::Control(*counter)), Some(Meaning::CountRegister(n)) if *n < 40_000)
            && ordinary.iter().all(|&(ch, cat)| self.catcode(ch) == cat)
            && self.count_value(super::parameters::TRACING_ASSIGNS) <= 0
            && self.command_trace == super::command_tracing::TraceLevel::Off
            && self
                .name_ids
                .get(SEED_NAME)
                .is_none_or(|id| self.bindings.get(&Key::Control(*id)).is_none());
        ready.then_some(ids)
    }

    /// The digits of an untouched seed, if they match this clock.
    fn random_seed_value(&self, id: u32, [year, _, _, time]: [i64; 4]) -> Option<String> {
        let digits = (year * time).to_string();
        // Skip `get` here. The host's inspection is not a use by the document.
        let Some(Meaning::Macro(definition)) = self.bindings.peek(id) else {
            return None;
        };
        let matches = self.name_ids.get(SEED_NAME) == Some(&id)
            && definition.params == 0
            && !definition.protected
            && !definition.outer
            && !definition.long
            && definition.prefix.is_empty()
            && definition.optional_default.is_none()
            && definition.body.len() == digits.len()
            && definition.body.iter().zip(digits.chars()).all(|(item, digit)| {
                matches!(item, super::BodyItem::Token(token) if token.kind == TexTokenKind::Character(digit, CatCode::Other))
            });
        matches.then_some(digits)
    }

    /// Move a verified seed to another minute without changing token counts.
    pub(super) fn refresh_random_seed(
        &mut self,
        id: u32,
        old: crate::JobClock,
        current: crate::JobClock,
    ) -> Option<()> {
        let registers = |clock: crate::JobClock| [clock.year(), 0, 0, clock.time()];
        let previous = self.random_seed_value(id, registers(old))?;
        let value = (current.year() * current.time()).to_string();
        if current.time() == 0 || value.len() != previous.len() {
            return None;
        }
        self.replace_macro_text(id, &previous, &value)
    }

    /// Initial values of year, month, day and time required by this pass.
    /// Isolated startup effects require separate checkpoint verification.
    pub fn observed_clock_registers(&self) -> [Option<i64>; 4] {
        let mask = self.clock_mask();
        std::array::from_fn(|i| (mask & (1 << i) != 0).then_some(self.runtime.clock_values[i]))
    }

    /// The timestamp of the startup that established the untouched binding.
    pub fn unobserved_startup_date(&self) -> Option<&str> {
        self.bindings.watched()?;
        self.runtime.stored_date.as_deref()
    }

    pub(super) fn refresh_clock_registers(
        &mut self,
        previous: crate::JobClock,
        clock: crate::JobClock,
    ) -> Option<()> {
        if self.runtime.creation_date != previous.pdf_date() {
            return None;
        }
        let values = [clock.year(), clock.month(), clock.day(), clock.time()];
        let observed = self.clock_mask();
        for (i, ((index, old), new)) in self
            .runtime
            .job_clock_values()
            .into_iter()
            .zip(values)
            .enumerate()
        {
            if old != new {
                if observed & (1 << i) != 0 || self.count_value(index) != old {
                    return None;
                }
                self.counts.insert(index, new);
            }
        }
        self.runtime.clock_values = values;
        self.runtime.creation_date = clock.pdf_date();
        Some(())
    }

    pub fn set_job_clock(&mut self, clock: crate::JobClock) {
        self.runtime.stored_date = None;
        self.runtime.clock_values = [clock.year(), clock.month(), clock.day(), clock.time()];
        self.runtime.creation_date = clock.pdf_date();
        self.counts.extend(self.runtime.job_clock_values());
    }
    pub(super) fn register_runtime_primitives(&mut self) {
        for (name, command) in [
            ("year", Command::Year),
            ("month", Command::Month),
            ("day", Command::Day),
            ("time", Command::Time),
            ("jobname", Command::Jobname),
            ("pdfcreationdate", Command::Creationdate),
            ("creationdate", Command::Creationdate),
            ("pdfshellescape", Command::Shellescape),
            ("shellescape", Command::Shellescape),
            ("pdfrandomseed", Command::Randomseed),
            ("randomseed", Command::Randomseed),
            ("pdfsetrandomseed", Command::Setrandomseed),
            ("setrandomseed", Command::Setrandomseed),
            ("pdfuniformdeviate", Command::Uniformdeviate),
            ("uniformdeviate", Command::Uniformdeviate),
            ("eTeXversion", Command::Etexversion),
            ("eTeXrevision", Command::Etexrevision),
            ("currentgrouplevel", Command::Currentgrouplevel),
            ("currentgrouptype", Command::Currentgrouptype),
            ("currentiflevel", Command::Currentiflevel),
            ("currentiftype", Command::Currentiftype),
            ("currentifbranch", Command::Currentifbranch),
            ("interactionmode", Command::Interactionmode),
            ("batchmode", Command::Batchmode),
            ("nonstopmode", Command::Nonstopmode),
            ("scrollmode", Command::Scrollmode),
            ("errorstopmode", Command::Errorstopmode),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Runtime(command)),
            );
        }
        self.counts.extend(self.runtime.job_clock_values());
    }
    pub(super) fn configure_initialization(&mut self) {
        self.runtime.initialization = true;
        self.runtime.native_bootstrap = false;
        self.set_execution_token_budget(super::MAX_INITIALIZATION_TOKEN_BUDGET)
            .expect("valid initialization budget");
        self.ascii_catcodes = [CatCode::Other; 128];
        for c in b'A'..=b'Z' {
            self.ascii_catcodes[c as usize] = CatCode::Letter;
        }
        for c in b'a'..=b'z' {
            self.ascii_catcodes[c as usize] = CatCode::Letter;
        }
        for (c, cat) in [
            (b'\\', CatCode::Escape),
            (b'%', CatCode::Comment),
            (b'\r', CatCode::EndOfLine),
            (b' ', CatCode::Space),
            (0, CatCode::Ignored),
            (127, CatCode::Invalid),
        ] {
            self.ascii_catcodes[c as usize] = cat;
        }
        self.measurements.em = 0;
        self.measurements.ex = 0;
        self.measurements.ex_known = true;
        let names = &self.source_map.names;
        self.bindings.retain(|key, meaning| {
            let Key::Control(id) = key else {
                return false;
            };
            let name = &names[*id as usize];
            if name.starts_with("latech@")
                || matches!(
                    name.as_str(),
                    "\r" | "newcount"
                        | "newif"
                        | "newtoks"
                        | "newdimen"
                        | "newskip"
                        | "newmuskip"
                        | "newlength"
                        | "newbox"
                        | "newcounter"
                        | "setcounter"
                        | "addtocounter"
                        | "stepcounter"
                        | "value"
                        | "arabic"
                        | "roman"
                        | "Roman"
                        | "alph"
                        | "Alph"
                )
            {
                return false;
            }
            match meaning {
                Meaning::Token(_) => matches!(name.as_str(), "par" | " "),
                Meaning::Primitive(
                    Primitive::Latex(_)
                    | Primitive::Newcommand
                    | Primitive::Renewcommand
                    | Primitive::Providecommand
                    | Primitive::Newenvironment
                    | Primitive::Renewenvironment
                    | Primitive::Newcount
                    | Primitive::Include
                    | Primitive::Makeatletter
                    | Primitive::Makeatother,
                ) => false,
                _ => true,
            }
        });
        self.register_initialization_parameters();
        self.register_hyphenation_primitives();
        self.register_initialization_mode_primitives();
        self.register_page_primitives();
        self.register_image_primitives();
        self.register_pdf_graphics_primitives();
        self.register_pdf_link_primitives();
        self.register_source_primitive("pdfcatalog", Primitive::Runtime(Command::PdfCatalog));
        self.register_source_primitive("pdfinfo", Primitive::Runtime(Command::PdfInfo));
        self.register_source_primitive("pdfmapfile", Primitive::Runtime(Command::PdfMapFile));
        self.register_source_primitive("pdftrailerid", Primitive::Runtime(Command::PdfTrailerId));
        self.register_paragraph_primitives();
        self.register_discretionary_primitives();
        self.register_source_primitive("end", Primitive::Runtime(Command::End));
        self.register_source_primitive("dump", Primitive::Runtime(Command::Dump));
    }

    fn register_source_primitive(&mut self, name: &str, primitive: Primitive) {
        let id = self.intern(name);
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(primitive));
        self.primitive_labels.push((primitive, id));
    }

    /// Make the pdfTeX 1.40.29 compatibility target visible to source packages.
    /// Packages decide on a driver during initialization. The ordinary format
    /// bindings retain that decision, including aliases and redefinitions.
    pub fn enable_pdftex_compatibility(&mut self) -> Result<(), &'static str> {
        if !self.runtime.initialization || self.raw_tokens != 0 || self.runtime.finished {
            return Err("select pdfTeX compatibility before executing initialization source");
        }
        if self.input_mode != super::TexInputMode::ClassicBytes {
            return Err("pdfTeX compatibility requires classic-byte input");
        }
        if self.input_mode_locked {
            return Ok(());
        }
        self.input_mode_locked = true;
        for (name, primitive) in pdftex_primitives() {
            self.register_source_primitive(name, primitive);
        }
        Ok(())
    }

    pub fn pdftex_compatibility_enabled(&self) -> bool {
        // The validated labels survive aliases, redefinitions and format replay.
        self.primitive_labels
            .iter()
            .rev()
            .any(|&(primitive, _)| primitive == Primitive::Runtime(Command::Pdftexversion))
    }

    pub(super) fn runtime_integer(&self, command: Command) -> Option<i64> {
        match command {
            Command::Etexversion => Some(2),
            Command::Pdftexversion => Some(140),
            Command::PdfLastXPos => Some(self.pdf_save_pos.position()[0]),
            Command::PdfLastYPos => Some(self.pdf_save_pos.position()[1]),
            Command::Currentgrouplevel => Some(self.group_depth() as i64),
            Command::Currentgrouptype => Some(
                self.groups
                    .last()
                    .map_or(0, |group| i64::from(group.entry.source_type())),
            ),
            Command::Currentiflevel => Some(self.conditionals.len() as i64),
            Command::Currentiftype => Some(
                self.conditionals
                    .last()
                    .map_or(0, |conditional| i64::from(conditional.type_code)),
            ),
            Command::Currentifbranch => Some(self.conditionals.last().map_or(0, |conditional| {
                if conditional.pending {
                    0
                } else if conditional.in_else {
                    -1
                } else {
                    1
                }
            })),
            Command::Interactionmode => Some(self.runtime.interaction_mode as i64),
            Command::Shellescape => Some(0),
            Command::Randomseed => Some(self.runtime.random.seed()),
            _ => command.parameter().map(|index| {
                if command == Command::Time
                    && let Some(ids) = self.starts_random_seed()
                {
                    self.bindings
                        .set_time_watch(TimeWatch::Watching(ids, Seed::Pending));
                } else {
                    self.runtime.observe_clock(index);
                }
                self.count_value(index)
            }),
        }
    }
    pub(super) fn execute_runtime(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        if let Some(index) = command.parameter() {
            return self.assign_count(index, global, origin);
        }
        if let Some(mode) = command.selected_interaction() {
            self.runtime.interaction_mode = mode;
            return Ok(());
        }
        match command {
            Command::ParTokenName => {
                if global {
                    return Err(self
                        .source_map
                        .error(origin, "global prefix cannot precede \\partokenname"));
                }
                // pdfTeX consumes exactly one unexpanded token, even a space.
                // Only a control sequence (including an active character) changes the name.
                let token = self.next_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing token after \\partokenname")
                })?;
                if matches!(
                    token.kind,
                    TexTokenKind::Control(_) | TexTokenKind::Active(_)
                ) {
                    self.boxes.paragraphs.token_name =
                        Some(self.target_key(token, "\\partokenname")?);
                }
                Ok(())
            }
            Command::Setrandomseed => {
                let seed = self.read_integer(origin)?;
                self.runtime.random.reseed(seed);
                Ok(())
            }
            Command::Interactionmode => {
                self.consume_optional_equals()?;
                let value = self.read_integer(origin)?;
                if let Some(mode) = TexInteractionMode::from_tex_value(value) {
                    self.runtime.interaction_mode = mode;
                    Ok(())
                } else {
                    self.recover_integer_range_error(
                        super::diagnostics::IntegerRangeError::InteractionMode(value),
                        origin,
                    )
                }
            }
            Command::PdfCatalog => self.execute_pdf_catalog(origin),
            Command::PdfInfo => self.execute_pdf_info(origin),
            Command::PdfMapFile => self.execute_pdf_map_file(origin),
            Command::PdfTrailerId => self.execute_pdf_trailer_id(origin),
            Command::PdfGlyphToUnicode => self.execute_pdf_glyph_to_unicode(origin),
            Command::PdfFontAttr => self.execute_pdf_font_attr(origin),
            Command::PdfNoBuiltinToUnicode => self.execute_pdf_no_builtin_to_unicode(origin),
            Command::PdfIncludeChars => self.execute_pdf_include_chars(origin),
            Command::End => {
                if !self.end_source_pages(origin)? {
                    return Ok(());
                }
                self.finish_pdf_output(origin)?;
                self.trace_input_end_job()?;
                // The final output routine and deferred writes may change
                // which groups and conditionals remain open. Report them with
                // TeX's job-end cleanup diagnostics instead of failing.
                self.report_unfinished_job(origin)?;
                self.runtime.finished = true;
                Ok(())
            }
            Command::Dump => {
                if !self.end_source_pages(origin)? {
                    return Ok(());
                }
                // TeX reports unfinished groups and conditionals before the
                // dump error. Open conditionals are dropped by the format.
                self.report_unfinished_job(origin)?;
                if !self.groups.is_empty() {
                    return Err(self
                        .source_map
                        .error(origin, "You can't dump inside a group"));
                }
                if !self.runtime.initialization || !self.runtime.capture_format {
                    return Err(self.source_map.error(
                        origin,
                        "\\dump requires explicitly enabled format capture and host-selected format output",
                    ));
                }
                self.check_format_boundary(origin)?;
                self.trace_input_end_job()?;
                self.hyphenation.freeze_patterns();
                self.runtime.dump_origin = Some(origin);
                self.runtime.finished = true;
                Ok(())
            }
            _ => Err(self.source_map.error(
                origin,
                "job metadata value requires an integer or expansion context",
            )),
        }
    }
    pub(super) fn expand_runtime(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let text = match command {
            Command::Uniformdeviate => {
                let bound = self.read_integer(origin)?;
                let value = self.runtime.random.uniform(bound);
                return self.push_decimal(value, origin);
            }
            Command::Creationdate => {
                self.runtime.stored_date = None;
                self.runtime.read_creation_date = true;
                self.runtime.creation_date.clone()
            }
            // This identifies the e-TeX language target, including the 2.6
            // directional paragraph and hyphenation behavior. It belongs to
            // the executing engine, independently of the format's capture date.
            Command::Etexrevision => ".6".to_owned(),
            Command::Pdftexrevision => "29".to_owned(),
            Command::Pdftexbanner => crate::PdfInfo::BANNER.to_owned(),
            Command::PdfFontSize => {
                let id = self.read_font_identity(origin)?;
                if id == 0 {
                    return Err(self
                        .source_map
                        .error(origin, r"\pdffontsize: invalid font identifier"));
                }
                let size = self
                    .font_snapshot(id)
                    .ok_or_else(|| {
                        self.source_map
                            .error(origin, r"\pdffontsize: invalid font identifier")
                    })?
                    .size_sp;
                format!("{}pt", super::dimensions::print_scaled(size))
            }
            Command::Jobname => {
                let path = &self.source_map.sources[self.source_map.main_source].path;
                let file = path.rsplit(['/', '\\']).next().unwrap_or("texput");
                let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
                // Web2C quotes the stem independently so \jobname.aux scans as one name.
                if stem.contains(' ') {
                    format!("\"{stem}\"")
                } else {
                    stem.to_owned()
                }
            }
            _ => unreachable!("runtime command must be expandable"),
        };
        self.push_replay(
            self.input_mode
                .characters(&text)
                .map(|c| TexToken {
                    kind: if c == ' ' {
                        TexTokenKind::Space
                    } else {
                        TexTokenKind::Character(c, CatCode::Other)
                    },
                    origin,
                })
                .collect(),
            false,
            origin,
        )
    }
}

impl crate::JobClock {
    /// One UTC timestamp for all passes of a multi-pass job.
    pub fn from_unix_seconds(seconds: u64) -> Result<Self, String> {
        let [year, month, day, time] = civil_time(seconds);
        Self::new(year, month, day, time)?.with_seconds_and_offset((seconds % 60) as i64, 0)
    }
}

fn civil_time(seconds: u64) -> [i64; 4] {
    let days = (seconds / 86400) as i64 + 719468;
    let era = days.div_euclid(146097);
    let doe = days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let time = (seconds % 86400 / 60) as i64;
    [year, month, day, time]
}

fn job_time(seconds: u64) -> ([i64; 4], String) {
    let [year, month, day, time] = civil_time(seconds);
    let creation_date = format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        time / 60,
        time % 60,
        seconds % 60,
    );
    ([year, month, day, time], creation_date)
}

const TIME: u8 = 1 << 3;

const SEED_NAME: &str = "pgfmath@rnd@z";
const SEED_READ: &[u8] = b"\\begingroup\n\\c@pgfmath@counta=\\time";
const SEED_REST: &[u8] = b"%\n\\multiply\\c@pgfmath@counta by\\year%\n\\ifnum\\c@pgfmath@counta=0\n  \\c@pgfmath@counta=1\n\\fi\n\\xdef\\pgfmath@rnd@z{\\the\\c@pgfmath@counta}% The seed.\n\\endgroup\n";

impl State {
    pub(super) fn observe_clock(&self, index: u16) {
        if (40020..=40023).contains(&index) {
            self.observed_clock
                .set(self.observed_clock.get() | (1 << (index - 40020)));
        }
    }

    pub(super) fn write_clock(
        &self,
        w: &mut super::format_io::Encoder,
        engine: &TexEngine<'_>,
    ) -> Result<(), String> {
        let mask = engine.clock_mask();
        w.bool(self.read_creation_date)?;
        if self.read_creation_date {
            w.string(&self.creation_date)?;
            let isolated = engine.unobserved_startup_date().is_some();
            w.bool(isolated)?;
            w.bool(
                isolated
                    && mask & TIME == 0
                    && matches!(engine.bindings.time_watch(), TimeWatch::Watching(..)),
            )?;
            w.u32(match engine.bindings.time_watch() {
                TimeWatch::Watching(_, Seed::Derived(id)) if isolated && mask & TIME == 0 => id,
                _ => 0,
            })?;
        }
        w.u8(mask)?;
        for (index, initial) in self.job_clock_values() {
            if mask & (1 << (index - 40020)) != 0 {
                w.i64(initial)?;
                w.i64(engine.count_value(index))?;
            } else if engine.count_value(index) != initial {
                return Err("untracked clock assignment".into());
            }
        }
        Ok(())
    }

    pub(super) fn write_random(&self, w: &mut super::format_io::Encoder) -> Result<(), String> {
        self.random.encode(w)
    }

    pub(super) fn read_random(
        &mut self,
        d: &mut super::format_io::Decoder<'_>,
    ) -> Result<(), String> {
        self.random.restore(d)
    }
}

pub(super) struct Clock {
    date: bool,
    pub(super) stored: Option<String>,
    pub(super) refresh_time: bool,
    pub(super) seed: Option<std::num::NonZeroU32>,
    mask: u8,
    values: [i64; 4],
}

impl Clock {
    pub(super) fn decode(
        d: &mut super::format_io::Decoder<'_>,
        clock: crate::JobClock,
    ) -> Result<Self, String> {
        let date = d.bool()?;
        let mut stored = None;
        let mut refresh_time = false;
        let mut seed = None;
        if date {
            let previous = d.string_slice()?;
            let isolated = d.bool()?;
            refresh_time = d.bool()?;
            seed = std::num::NonZeroU32::new(d.u32()?);
            if isolated && previous.len() <= 23 {
                stored = Some(previous.to_owned());
            } else if previous != clock.pdf_date() {
                return d.fail("changed creation date");
            }
        }
        let mask = d.u8()?;
        if mask > 15
            || (refresh_time && (stored.is_none() || mask & TIME != 0))
            || (seed.is_some() && (!refresh_time || mask & 1 == 0))
        {
            return d.fail("invalid clock register mask");
        }
        let mut values = [clock.year(), clock.month(), clock.day(), clock.time()];
        for (i, value) in values.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                if d.i64()? != *value {
                    return d.fail("changed job clock");
                }
                *value = d.i64()?;
            }
        }
        Ok(Self {
            date,
            stored,
            refresh_time,
            seed,
            mask,
            values,
        })
    }

    pub(super) fn install(&self, engine: &mut TexEngine<'_>, clock: crate::JobClock) {
        engine.set_job_clock(clock);
        engine.runtime.read_creation_date = self.date;
        engine.runtime.observed_clock.set(self.mask);
        engine.counts.extend((40020..=40023).zip(self.values));
    }
}

impl TexEngine<'_> {
    fn has_startup_time(&self) -> bool {
        self.runtime.observed_clock.get() & TIME != 0
            && self.count_value(40023) == self.runtime.clock_values[3]
    }

    pub(super) fn normalize_startup_time(&mut self, time: i64) -> Result<(), String> {
        if !self.has_startup_time() {
            return Err("unexpected startup time register".into());
        }
        self.runtime.clock_values[3] = time;
        self.counts.insert(40023, time);
        Ok(())
    }
}

impl State {
    pub(super) fn normalize_date(&mut self, clock: crate::JobClock) {
        self.creation_date = clock.pdf_date();
    }
}
