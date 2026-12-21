//! Typed, scoped format parameters for the unformatted initialization profile.
//!
//! These are genuine storage locations, distinct from user registers. They are
//! exposed during initialization and in restored source formats. Their page
//! builder consumes page settings; native article layout cannot consume arbitrary
//! TeX paragraph/page/math parameters. Token-list
//! hooks and output-machine counters are registered by their execution owners.
//!
//! Defaults follow TeX82 WEB's INITEX equivalence-table initialization:
//! zero everywhere except tolerance=10000, mag=1000, hangafter=1, and
//! maxdeadcycles=25. Clock/escape/endline values have their own owners.
//! Reference: https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/tex.web

use super::dimensions::RegisterKind;
use super::{Key, Meaning, Primitive, TexEngine, TexToken};
use crate::CompileError;

const INTEGER_BASE: u16 = 41000;
const DIMENSION_BASE: u16 = 42000;
const GLUE_BASE: u16 = 43000;
const MUGLUE_BASE: u16 = 44000;
pub(super) const OUTPUT_ROUTINE: u16 = 45007;
pub(super) const PDF_PAGE_RESOURCES: u16 = 45008;
pub(super) const PDF_PAGE_ATTR: u16 = 45009;
pub(super) const PDF_PAGES_ATTR: u16 = 45010;
pub(super) const SPLIT_MAX_DEPTH: u16 = DIMENSION_BASE + 5;
pub(super) const SPLIT_TOP_SKIP: u16 = GlueParameter::SplitTop.index();
pub(super) const MAG: u16 = INTEGER_BASE + 17;
pub(super) const DEFAULT_MAG: i64 = 1000;
pub(super) const LANGUAGE: u16 = INTEGER_BASE + 30;
pub(super) const TRACING_COMMANDS: u16 = INTEGER_BASE + 28;
pub(super) const TRACING_RESTORES: u16 = INTEGER_BASE + 29;
pub(super) const ERROR_CONTEXT_LINES: u16 = INTEGER_BASE + 35;
pub(super) const TRACING_ASSIGNS: u16 = INTEGER_BASE + 45;
pub(super) const TRACING_GROUPS: u16 = INTEGER_BASE + 46;
pub(super) const TRACING_IFS: u16 = INTEGER_BASE + 47;
pub(super) const TRACING_SCAN_TOKENS: u16 = INTEGER_BASE + 48;
pub(super) const TRACING_NESTING: u16 = INTEGER_BASE + 49;
pub(super) const IGNORE_PRIMITIVE_ERROR: u16 = INTEGER_BASE + 50;
pub(super) const PDF_IMAGE_RESOLUTION: u16 = INTEGER_BASE + 51;
pub(super) const PDF_OUTPUT: u16 = INTEGER_BASE + 52;
pub(super) const SAVING_HYPH_CODES: u16 = INTEGER_BASE + 53;
pub(super) const PDF_MINOR_VERSION: u16 = INTEGER_BASE + 54;
pub(super) const PDF_OBJ_COMPRESS_LEVEL: u16 = INTEGER_BASE + 55;
pub(super) const PDF_COMPRESS_LEVEL: u16 = INTEGER_BASE + 56;
pub(super) const PDF_DECIMAL_DIGITS: u16 = INTEGER_BASE + 57;
pub(super) const PDF_PK_RESOLUTION: u16 = INTEGER_BASE + 58;
pub(super) const SAVING_VDISCARDS: u16 = INTEGER_BASE + 59;
pub(super) const LAST_LINE_FIT: u16 = INTEGER_BASE + 60;
pub(super) const TEXXET_STATE: u16 = INTEGER_BASE + 61;
pub(super) const PRE_DISPLAY_DIRECTION: u16 = INTEGER_BASE + 62;
pub(super) const PDF_ADJUST_SPACING: u16 = INTEGER_BASE + 63;
pub(super) const PDF_PROTRUDE_CHARS: u16 = INTEGER_BASE + 64;
pub(super) const PDF_GEN_TO_UNICODE: u16 = INTEGER_BASE + 65;
pub(super) const PAR_TOKEN_CONTEXT: u16 = INTEGER_BASE + 66;
pub(super) const PDF_MAJOR_VERSION: u16 = INTEGER_BASE + 67;
pub(super) const PDF_SUPPRESS_WARNING_DUP_DEST: u16 = INTEGER_BASE + 68;
pub(super) const PDF_SUPPRESS_PTEX_INFO: u16 = INTEGER_BASE + 69;
pub(super) const PDF_PAGEBOX: u16 = INTEGER_BASE + 70;
pub(super) const PDF_FORCE_PAGEBOX: u16 = INTEGER_BASE + 71;
pub(super) const PDF_OPTION_ALWAYS_USE_PDFPAGEBOX: u16 = INTEGER_BASE + 72;
pub(super) const PDF_INCLUSION_ERRORLEVEL: u16 = INTEGER_BASE + 73;
pub(super) const PDF_OPTION_PDF_INCLUSION_ERRORLEVEL: u16 = INTEGER_BASE + 74;
pub(super) const PDF_SUPPRESS_WARNING_PAGE_GROUP: u16 = INTEGER_BASE + 75;
pub(super) const PDF_MOVE_CHARS: u16 = INTEGER_BASE + 76;
pub(super) const DEFAULT_PK_DPI: i64 = 72;
pub(super) const DEFAULT_PDF_DECIMAL_DIGITS: i64 = 3;
pub(super) const DEFAULT_PDF_COMPRESS_LEVEL: i64 = 9;
pub(super) const DEFAULT_PDF_MAJOR_VERSION: i64 = 1;
pub(super) const DEFAULT_PDF_MINOR_VERSION: i64 = 4;
pub(super) const H_OFFSET: u16 = DIMENSION_BASE + 13;
pub(super) const V_OFFSET: u16 = DIMENSION_BASE + 14;
pub(super) const PDF_PAGE_WIDTH: u16 = DIMENSION_BASE + 16;
pub(super) const PDF_PAGE_HEIGHT: u16 = DIMENSION_BASE + 17;
pub(super) const PDF_H_ORIGIN: u16 = DIMENSION_BASE + 18;
pub(super) const PDF_V_ORIGIN: u16 = DIMENSION_BASE + 19;
pub(super) const PDF_LINK_MARGIN: u16 = DIMENSION_BASE + 20;
pub(super) const PDF_DEST_MARGIN: u16 = DIMENSION_BASE + 21;
pub(super) const PDF_THREAD_MARGIN: u16 = DIMENSION_BASE + 22;
pub(super) const PDF_PX_DIMEN: u16 = DIMENSION_BASE + 23;
pub(super) const DEFAULT_PDF_PX_DIMEN: i64 = 65_782;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Integer(u16),
    Measurement(RegisterKind, u16),
    Tokens(u16),
}

impl Command {
    pub(super) fn integer_index(self) -> Option<u16> {
        match self {
            Self::Integer(index) => Some(index),
            _ => None,
        }
    }

    pub(super) fn measurement_reference(self) -> Option<(RegisterKind, u16)> {
        match self {
            Self::Measurement(kind, index) => Some((kind, index)),
            _ => None,
        }
    }

    pub(super) fn token_index(self) -> Option<u16> {
        match self {
            Self::Tokens(index) => Some(index),
            _ => None,
        }
    }
}

const INTEGER_NAMES: &[&str] = &[
    "pretolerance",
    "tolerance",
    "linepenalty",
    "hyphenpenalty",
    "exhyphenpenalty",
    "clubpenalty",
    "widowpenalty",
    "displaywidowpenalty",
    "brokenpenalty",
    "binoppenalty",
    "relpenalty",
    "predisplaypenalty",
    "postdisplaypenalty",
    "interlinepenalty",
    "doublehyphendemerits",
    "finalhyphendemerits",
    "adjdemerits",
    "mag",
    "delimiterfactor",
    "looseness",
    "pausing",
    "tracingonline",
    "tracingmacros",
    "tracingstats",
    "tracingparagraphs",
    "tracingpages",
    "tracingoutput",
    "tracinglostchars",
    "tracingcommands",
    "tracingrestores",
    "language",
    "uchyph",
    "lefthyphenmin",
    "righthyphenmin",
    "holdinginserts",
    "errorcontextlines",
    "hangafter",
    "floatingpenalty",
    "outputpenalty",
    "maxdeadcycles",
    "fam",
    "showboxbreadth",
    "showboxdepth",
    "hbadness",
    "vbadness",
    "tracingassigns",
    "tracinggroups",
    "tracingifs",
    "tracingscantokens",
    "tracingnesting",
];

pub(super) const TRACING_ONLINE: u16 = INTEGER_BASE + 21;
pub(super) const TRACING_MACROS: u16 = INTEGER_BASE + 22;
pub(super) const TRACING_PARAGRAPHS: u16 = INTEGER_BASE + 24;
pub(super) const TRACING_PAGES: u16 = INTEGER_BASE + 25;
pub(super) const TRACING_OUTPUT: u16 = INTEGER_BASE + 26;
pub(super) const TRACING_LOST_CHARS: u16 = INTEGER_BASE + 27;
pub(super) const SHOW_BOX_BREADTH: u16 = INTEGER_BASE + 41;
pub(super) const SHOW_BOX_DEPTH: u16 = INTEGER_BASE + 42;
pub(super) const H_BADNESS: u16 = INTEGER_BASE + 43;
pub(super) const V_BADNESS: u16 = INTEGER_BASE + 44;
pub(super) const V_FUZZ: u16 = 40000;
pub(super) const H_FUZZ: u16 = 40001;

// The first five existing parameters keep their established indices because
// restricted list packing already consumes these locations directly.
const DIMENSION_SPECS: &[(&str, u16)] = &[
    ("lineskiplimit", 40012),
    ("boxmaxdepth", 40013),
    ("hfuzz", H_FUZZ),
    ("vfuzz", V_FUZZ),
    ("overfullrule", 40002),
    ("parindent", DIMENSION_BASE),
    ("mathsurround", DIMENSION_BASE + 1),
    ("hsize", DIMENSION_BASE + 2),
    ("vsize", DIMENSION_BASE + 3),
    ("maxdepth", DIMENSION_BASE + 4),
    ("splitmaxdepth", SPLIT_MAX_DEPTH),
    ("delimitershortfall", DIMENSION_BASE + 6),
    ("nulldelimiterspace", DIMENSION_BASE + 7),
    ("scriptspace", DIMENSION_BASE + 8),
    ("predisplaysize", DIMENSION_BASE + 9),
    ("displaywidth", DIMENSION_BASE + 10),
    ("displayindent", DIMENSION_BASE + 11),
    ("hangindent", DIMENSION_BASE + 12),
    ("hoffset", DIMENSION_BASE + 13),
    ("voffset", DIMENSION_BASE + 14),
    ("emergencystretch", DIMENSION_BASE + 15),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub(crate) enum GlueParameter {
    Baseline = 40010,
    Line = 40011,
    Space = 40014,
    ExtraSpace = 40015,
    Paragraph = GLUE_BASE,
    AboveDisplay = GLUE_BASE + 1,
    BelowDisplay = GLUE_BASE + 2,
    AboveDisplayShort = GLUE_BASE + 3,
    BelowDisplayShort = GLUE_BASE + 4,
    Left = GLUE_BASE + 5,
    Right = GLUE_BASE + 6,
    Top = GLUE_BASE + 7,
    SplitTop = GLUE_BASE + 8,
    Tab = GLUE_BASE + 9,
    ParagraphFill = GLUE_BASE + 10,
    ThinMu = MUGLUE_BASE,
    MediumMu = MUGLUE_BASE + 1,
    ThickMu = MUGLUE_BASE + 2,
}

const GLUE_SPECS: &[(&str, GlueParameter)] = &[
    ("lineskip", GlueParameter::Line),
    ("baselineskip", GlueParameter::Baseline),
    ("spaceskip", GlueParameter::Space),
    ("xspaceskip", GlueParameter::ExtraSpace),
    ("parskip", GlueParameter::Paragraph),
    ("abovedisplayskip", GlueParameter::AboveDisplay),
    ("belowdisplayskip", GlueParameter::BelowDisplay),
    ("abovedisplayshortskip", GlueParameter::AboveDisplayShort),
    ("belowdisplayshortskip", GlueParameter::BelowDisplayShort),
    ("leftskip", GlueParameter::Left),
    ("rightskip", GlueParameter::Right),
    ("topskip", GlueParameter::Top),
    ("splittopskip", GlueParameter::SplitTop),
    ("tabskip", GlueParameter::Tab),
    ("parfillskip", GlueParameter::ParagraphFill),
];
const MUGLUE_SPECS: &[(&str, GlueParameter)] = &[
    ("thinmuskip", GlueParameter::ThinMu),
    ("medmuskip", GlueParameter::MediumMu),
    ("thickmuskip", GlueParameter::ThickMu),
];

pub(super) const TAB_SKIP: u16 = GlueParameter::Tab.index();

impl GlueParameter {
    pub(super) const fn index(self) -> u16 {
        self as u16
    }

    pub(super) fn from_index(index: u16) -> Option<Self> {
        GLUE_SPECS
            .iter()
            .chain(MUGLUE_SPECS)
            .find_map(|&(_, parameter)| (parameter.index() == index).then_some(parameter))
    }

    pub(super) fn name(self) -> &'static str {
        GLUE_SPECS
            .iter()
            .chain(MUGLUE_SPECS)
            .find_map(|&(name, parameter)| (parameter == self).then_some(name))
            .expect("named glue parameter")
    }
}

impl TexEngine<'_> {
    /// Restricted vertical splitting consumes these parameters in both
    /// profiles. Their unformatted values are zero; the native source format
    /// establishes its own defaults through ordinary assignments.
    pub(super) fn register_box_split_parameters(&mut self) {
        for (name, kind, index) in [
            ("splitmaxdepth", RegisterKind::Dimen, SPLIT_MAX_DEPTH),
            ("splittopskip", RegisterKind::Skip, SPLIT_TOP_SKIP),
        ] {
            self.bind_parameter(name, Command::Measurement(kind, index));
        }
        self.bind_parameter(
            "ignoreprimitiveerror",
            Command::Integer(IGNORE_PRIMITIVE_ERROR),
        );
    }

    pub(super) fn register_tracing_parameters(&mut self) {
        self.bind_parameter("tracingonline", Command::Integer(TRACING_ONLINE));
        self.bind_parameter("tracingcommands", Command::Integer(TRACING_COMMANDS));
        self.bind_parameter("tracingrestores", Command::Integer(TRACING_RESTORES));
        self.bind_parameter("tracingassigns", Command::Integer(TRACING_ASSIGNS));
        self.bind_parameter("tracinggroups", Command::Integer(TRACING_GROUPS));
        self.bind_parameter("tracingifs", Command::Integer(TRACING_IFS));
        self.bind_parameter("tracingnesting", Command::Integer(TRACING_NESTING));
    }

    pub(super) fn register_pseudo_input_parameter(&mut self) {
        self.bind_parameter("tracingscantokens", Command::Integer(TRACING_SCAN_TOKENS));
    }

    pub(super) fn register_initialization_parameters(&mut self) {
        for (offset, &name) in INTEGER_NAMES.iter().enumerate() {
            let index = INTEGER_BASE + offset as u16;
            let value = match name {
                "tolerance" => 10000,
                "mag" => DEFAULT_MAG,
                "hangafter" => 1,
                "maxdeadcycles" => 25,
                _ => 0,
            };
            self.counts.insert(index, value);
            self.bind_parameter(name, Command::Integer(index));
        }
        self.bind_parameter("pdfimageresolution", Command::Integer(PDF_IMAGE_RESOLUTION));
        self.bind_parameter("pdfoutput", Command::Integer(PDF_OUTPUT));
        self.bind_parameter("savinghyphcodes", Command::Integer(SAVING_HYPH_CODES));
        self.bind_parameter("savingvdiscards", Command::Integer(SAVING_VDISCARDS));
        self.bind_parameter("TeXXeTstate", Command::Integer(TEXXET_STATE));
        self.bind_parameter(
            "predisplaydirection",
            Command::Integer(PRE_DISPLAY_DIRECTION),
        );
        self.bind_parameter("pdfmajorversion", Command::Integer(PDF_MAJOR_VERSION));
        self.bind_parameter("pdfminorversion", Command::Integer(PDF_MINOR_VERSION));
        self.bind_parameter(
            "pdfsuppresswarningdupdest",
            Command::Integer(PDF_SUPPRESS_WARNING_DUP_DEST),
        );
        self.bind_parameter(
            "pdfsuppressptexinfo",
            Command::Integer(PDF_SUPPRESS_PTEX_INFO),
        );
        self.bind_parameter(
            "pdfobjcompresslevel",
            Command::Integer(PDF_OBJ_COMPRESS_LEVEL),
        );
        self.bind_parameter("pdfcompresslevel", Command::Integer(PDF_COMPRESS_LEVEL));
        self.bind_parameter("pdfdecimaldigits", Command::Integer(PDF_DECIMAL_DIGITS));
        self.bind_parameter("pdfpkresolution", Command::Integer(PDF_PK_RESOLUTION));
        self.bind_parameter("lastlinefit", Command::Integer(LAST_LINE_FIT));
        for &(name, index) in DIMENSION_SPECS {
            self.clear_measurement(RegisterKind::Dimen, index);
            if index >= DIMENSION_BASE {
                self.bind_parameter(name, Command::Measurement(RegisterKind::Dimen, index));
            }
        }
        for &(name, parameter) in GLUE_SPECS {
            let index = parameter.index();
            self.clear_measurement(RegisterKind::Skip, index);
            if index >= GLUE_BASE {
                self.bind_parameter(name, Command::Measurement(RegisterKind::Skip, index));
            }
        }
        for (name, index) in [
            ("pdfpagewidth", PDF_PAGE_WIDTH),
            ("pdfpageheight", PDF_PAGE_HEIGHT),
            ("pdfhorigin", PDF_H_ORIGIN),
            ("pdfvorigin", PDF_V_ORIGIN),
            ("pdflinkmargin", PDF_LINK_MARGIN),
            ("pdfdestmargin", PDF_DEST_MARGIN),
            ("pdfthreadmargin", PDF_THREAD_MARGIN),
        ] {
            self.bind_parameter(name, Command::Measurement(RegisterKind::Dimen, index));
        }
        for &(name, parameter) in MUGLUE_SPECS {
            self.bind_parameter(
                name,
                Command::Measurement(RegisterKind::Muskip, parameter.index()),
            );
        }
        // These values are zero in INITEX; a format such as plain/LaTeX later
        // establishes 45, -1, and a preferred printing newline character.
        self.integer_parameters[3] = 0;
        self.integer_parameters[4] = 0;
        self.integer_parameters[5] = 0;
        // INITEX saves these lists rather than entering their associated modes.
        // Assignment/copy/\the use the ordinary scoped token-register machinery.
        // The document renderer must implement each consuming mode before
        // exposing its hook; storing a format list does not execute it.
        for (name, index) in [
            ("everyjob", 45000),
            ("everypar", 45003),
            ("everymath", 45004),
            ("everydisplay", 45005),
            ("everycr", 45006),
            ("output", OUTPUT_ROUTINE),
        ] {
            self.bind_parameter(name, Command::Tokens(index));
        }
    }

    fn bind_parameter(&mut self, name: &str, command: Command) {
        let id = self.intern(name);
        let primitive = Primitive::Parameter(command);
        self.bindings
            .insert(Key::Control(id), Meaning::Primitive(primitive));
        if !self
            .primitive_labels
            .iter()
            .any(|(value, _)| *value == primitive)
        {
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn execute_parameter(
        &mut self,
        command: Command,
        target: TexToken,
        global: bool,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        match command {
            Command::Integer(index) => self.assign_count(index, global, origin),
            Command::Measurement(kind, index) => {
                self.assign_measurement(kind, index, global, origin)
            }
            Command::Tokens(index) => self.assign_toks(index, global, target),
        }
    }
}
