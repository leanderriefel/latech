//! Native mathematical layout and semantic MathML from executed TeX tokens.
//! SVG, raster and article PDF share the same positioned mathematics.
mod accent;
mod arrow;
mod color;
mod commands;
mod layout;
mod markup;
mod stretch;
pub(crate) mod text;

pub use color::RgbColor;

use crate::{
    CatCode, CompileError, Font, FontOutlineFormat, Glyph, MathConstant, MathDirection, MathTable,
    Origin, SourceMap, SourceRun, Span, TexToken, TexTokenKind,
};
use commands::Command;
use layout::{Canvas, Layout, Run};
use markup::{Part, Tag, nest, nested_from};
use std::collections::BTreeMap;
use text::Text;

// Recursive boxes are deliberately capped below the Windows debug executable's
// small default stack, as well as the browser/WASM call stack.
const MAX_MATH_NESTING: usize = 32;
const MAX_STRETCH_PARTS: usize = 16_384;

#[derive(Debug, Clone)]
pub(crate) struct MathPiece {
    pub glyph_id: u16,
    pub range: Span,
    pub origin: Origin,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub italic: bool,
    pub bold: bool,
    pub assembled: bool,
    pub x_scale: f32,
    pub y_scale: f32,
    pub color: Option<RgbColor>,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct MathRule {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: Option<RgbColor>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct MathBox {
    pub text: String,
    pub sources: Vec<SourceRun>,
    pub pieces: Vec<MathPiece>,
    pub rules: Vec<MathRule>,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
}

impl MathBox {
    pub(crate) fn scaled(mut self, scale: f32) -> Self {
        self.width *= scale;
        self.height *= scale;
        self.depth *= scale;
        for piece in &mut self.pieces {
            piece.x *= scale;
            piece.y *= scale;
            piece.size *= scale;
        }
        for rule in &mut self.rules {
            rule.x *= scale;
            rule.y *= scale;
            rule.width *= scale;
            rule.height *= scale;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
    Space,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Limits {
    Never,
    Display,
    Always,
    Bracket(accent::Side),
}
#[derive(Clone, Copy)]
struct Atom {
    value: Layout,
    class: Class,
    limits: Limits,
    style: MathStyle,
}
impl Atom {
    fn new(value: Layout, class: Class) -> Self {
        Self {
            value,
            class,
            limits: Limits::Never,
            style: MathStyle::Text,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MathStyle {
    Display,
    Text,
    Script,
    ScriptScript,
}
impl MathStyle {
    const CHOICE_ORDER: [Self; 4] = [Self::Display, Self::Text, Self::Script, Self::ScriptScript];

    fn em(self) -> f32 {
        match self {
            Self::Display | Self::Text => 1.0,
            Self::Script => 0.7,
            Self::ScriptScript => 0.5,
        }
    }
    fn script(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }
    fn fraction(self) -> Self {
        match self {
            Self::Display => Self::Text,
            Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Normal,
    Roman,
    Italic,
    Bold,
    BoldItalic,
    DoubleStruck,
    Script,
    Fraktur,
    Sans,
    Mono,
}
impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Normal => "",
            Self::Roman => "normal",
            Self::Italic => "italic",
            Self::Bold => "bold",
            Self::BoldItalic => "bold-italic",
            Self::DoubleStruck => "double-struck",
            Self::Script => "script",
            Self::Fraktur => "fraktur",
            Self::Sans => "sans-serif",
            Self::Mono => "monospace",
        }
    }
    fn character(self, c: char) -> char {
        // Mathematical alphanumeric characters have intentional holes for
        // legacy Letterlike Symbols. Use their real glyphs rather than fake
        // serif/sans/script font substitutions.
        let replacement = match (self, c) {
            (Self::DoubleStruck, 'C') => Some('ℂ'),
            (Self::DoubleStruck, 'H') => Some('ℍ'),
            (Self::DoubleStruck, 'N') => Some('ℕ'),
            (Self::DoubleStruck, 'P') => Some('ℙ'),
            (Self::DoubleStruck, 'Q') => Some('ℚ'),
            (Self::DoubleStruck, 'R') => Some('ℝ'),
            (Self::DoubleStruck, 'Z') => Some('ℤ'),
            (Self::DoubleStruck, 'π') => Some('ℼ'),
            (Self::DoubleStruck, 'γ') => Some('ℽ'),
            (Self::DoubleStruck, 'Γ') => Some('ℾ'),
            (Self::DoubleStruck, 'Π') => Some('ℿ'),
            (Self::Script, 'B') => Some('ℬ'),
            (Self::Script, 'E') => Some('ℰ'),
            (Self::Script, 'F') => Some('ℱ'),
            (Self::Script, 'H') => Some('ℋ'),
            (Self::Script, 'I') => Some('ℐ'),
            (Self::Script, 'L') => Some('ℒ'),
            (Self::Script, 'M') => Some('ℳ'),
            (Self::Script, 'R') => Some('ℛ'),
            (Self::Script, 'e') => Some('ℯ'),
            (Self::Script, 'g') => Some('ℊ'),
            (Self::Script, 'o') => Some('ℴ'),
            (Self::Fraktur, 'C') => Some('ℭ'),
            (Self::Fraktur, 'H') => Some('ℌ'),
            (Self::Fraktur, 'I') => Some('ℑ'),
            (Self::Fraktur, 'R') => Some('ℜ'),
            (Self::Fraktur, 'Z') => Some('ℨ'),
            _ => None,
        };
        if let Some(c) = replacement {
            return c;
        }
        let bases = match self {
            Self::DoubleStruck => Some((0x1d538, 0x1d552, Some(0x1d7d8))),
            Self::Script => Some((0x1d49c, 0x1d4b6, None)),
            Self::Fraktur => Some((0x1d504, 0x1d51e, None)),
            Self::Sans => Some((0x1d5a0, 0x1d5ba, Some(0x1d7e2))),
            Self::Mono => Some((0x1d670, 0x1d68a, Some(0x1d7f6))),
            _ => None,
        };
        if let Some((upper, lower, digit)) = bases {
            let code = if c.is_ascii_uppercase() {
                Some(upper + u32::from(c) - u32::from('A'))
            } else if c.is_ascii_lowercase() {
                Some(lower + u32::from(c) - u32::from('a'))
            } else if c.is_ascii_digit() {
                digit.map(|base| base + u32::from(c) - u32::from('0'))
            } else {
                None
            };
            return code.and_then(char::from_u32).unwrap_or(c);
        }
        c
    }
}

// One registry drives both execution's opaque meanings and native math parsing.
// Values are real Unicode scalars; missing font glyphs remain explicit errors.
const SYMBOLS: &[(&str, char, Class)] = &[
    ("alpha", 'α', Class::Ord),
    ("beta", 'β', Class::Ord),
    ("gamma", 'γ', Class::Ord),
    ("delta", 'δ', Class::Ord),
    ("epsilon", 'ϵ', Class::Ord),
    ("varepsilon", 'ε', Class::Ord),
    ("zeta", 'ζ', Class::Ord),
    ("eta", 'η', Class::Ord),
    ("theta", 'θ', Class::Ord),
    ("vartheta", 'ϑ', Class::Ord),
    ("iota", 'ι', Class::Ord),
    ("kappa", 'κ', Class::Ord),
    ("varkappa", 'ϰ', Class::Ord),
    ("lambda", 'λ', Class::Ord),
    ("mu", 'μ', Class::Ord),
    ("nu", 'ν', Class::Ord),
    ("xi", 'ξ', Class::Ord),
    ("omicron", 'ο', Class::Ord),
    ("pi", 'π', Class::Ord),
    ("varpi", 'ϖ', Class::Ord),
    ("rho", 'ρ', Class::Ord),
    ("varrho", 'ϱ', Class::Ord),
    ("sigma", 'σ', Class::Ord),
    ("varsigma", 'ς', Class::Ord),
    ("tau", 'τ', Class::Ord),
    ("upsilon", 'υ', Class::Ord),
    ("phi", 'ϕ', Class::Ord),
    ("varphi", 'φ', Class::Ord),
    ("chi", 'χ', Class::Ord),
    ("psi", 'ψ', Class::Ord),
    ("omega", 'ω', Class::Ord),
    ("Gamma", 'Γ', Class::Ord),
    ("Delta", 'Δ', Class::Ord),
    ("Theta", 'Θ', Class::Ord),
    ("Lambda", 'Λ', Class::Ord),
    ("Xi", 'Ξ', Class::Ord),
    ("Pi", 'Π', Class::Ord),
    ("Sigma", 'Σ', Class::Ord),
    ("Upsilon", 'Υ', Class::Ord),
    ("Phi", 'Φ', Class::Ord),
    ("Psi", 'Ψ', Class::Ord),
    ("Omega", 'Ω', Class::Ord),
    ("aleph", 'ℵ', Class::Ord),
    ("beth", 'ℶ', Class::Ord),
    ("gimel", 'ℷ', Class::Ord),
    ("daleth", 'ℸ', Class::Ord),
    ("ell", 'ℓ', Class::Ord),
    ("hbar", 'ℏ', Class::Ord),
    ("hslash", 'ℏ', Class::Ord),
    ("imath", 'ı', Class::Ord),
    ("jmath", 'ȷ', Class::Ord),
    ("wp", '℘', Class::Ord),
    ("Re", 'ℜ', Class::Ord),
    ("Im", 'ℑ', Class::Ord),
    ("partial", '∂', Class::Ord),
    ("nabla", '∇', Class::Ord),
    ("infty", '∞', Class::Ord),
    ("emptyset", '∅', Class::Ord),
    ("varnothing", '∅', Class::Ord),
    ("forall", '∀', Class::Ord),
    ("exists", '∃', Class::Ord),
    ("nexists", '∄', Class::Ord),
    ("neg", '¬', Class::Ord),
    ("lnot", '¬', Class::Ord),
    ("top", '⊤', Class::Ord),
    ("bot", '⊥', Class::Ord),
    ("angle", '∠', Class::Ord),
    ("measuredangle", '∡', Class::Ord),
    ("sphericalangle", '∢', Class::Ord),
    ("triangle", '△', Class::Ord),
    ("square", '□', Class::Ord),
    ("Box", '□', Class::Ord),
    ("diamond", '⋄', Class::Bin),
    ("Diamond", '◇', Class::Ord),
    ("clubsuit", '♣', Class::Ord),
    ("diamondsuit", '♢', Class::Ord),
    ("heartsuit", '♡', Class::Ord),
    ("spadesuit", '♠', Class::Ord),
    ("flat", '♭', Class::Ord),
    ("natural", '♮', Class::Ord),
    ("sharp", '♯', Class::Ord),
    ("degree", '°', Class::Ord),
    ("prime", '′', Class::Ord),
    ("backprime", '‵', Class::Ord),
    ("surd", '√', Class::Ord),
    ("checkmark", '✓', Class::Ord),
    ("mho", '℧', Class::Ord),
    ("Finv", 'Ⅎ', Class::Ord),
    ("pm", '±', Class::Bin),
    ("mp", '∓', Class::Bin),
    ("times", '×', Class::Bin),
    ("div", '÷', Class::Bin),
    ("cdot", '⋅', Class::Bin),
    ("ast", '∗', Class::Bin),
    ("star", '⋆', Class::Bin),
    ("circ", '∘', Class::Bin),
    ("bullet", '∙', Class::Bin),
    ("oplus", '⊕', Class::Bin),
    ("ominus", '⊖', Class::Bin),
    ("otimes", '⊗', Class::Bin),
    ("oslash", '⊘', Class::Bin),
    ("odot", '⊙', Class::Bin),
    ("bigcirc", '◯', Class::Bin),
    ("dagger", '†', Class::Bin),
    ("ddagger", '‡', Class::Bin),
    ("amalg", '⨿', Class::Bin),
    ("cap", '∩', Class::Bin),
    ("cup", '∪', Class::Bin),
    ("uplus", '⊎', Class::Bin),
    ("sqcap", '⊓', Class::Bin),
    ("sqcup", '⊔', Class::Bin),
    ("vee", '∨', Class::Bin),
    ("lor", '∨', Class::Bin),
    ("wedge", '∧', Class::Bin),
    ("land", '∧', Class::Bin),
    ("setminus", '∖', Class::Bin),
    ("smallsetminus", '∖', Class::Bin),
    ("wr", '≀', Class::Bin),
    ("triangleleft", '◁', Class::Bin),
    ("triangleright", '▷', Class::Bin),
    ("lhd", '◁', Class::Bin),
    ("rhd", '▷', Class::Bin),
    ("unlhd", '⊴', Class::Bin),
    ("unrhd", '⊵', Class::Bin),
    ("leq", '≤', Class::Rel),
    ("le", '≤', Class::Rel),
    ("geq", '≥', Class::Rel),
    ("ge", '≥', Class::Rel),
    ("neq", '≠', Class::Rel),
    ("ne", '≠', Class::Rel),
    ("equiv", '≡', Class::Rel),
    ("sim", '∼', Class::Rel),
    ("simeq", '≃', Class::Rel),
    ("approx", '≈', Class::Rel),
    ("approxeq", '≊', Class::Rel),
    ("cong", '≅', Class::Rel),
    ("asymp", '≍', Class::Rel),
    ("propto", '∝', Class::Rel),
    ("doteq", '≐', Class::Rel),
    ("doteqdot", '≑', Class::Rel),
    ("triangleq", '≜', Class::Rel),
    ("ll", '≪', Class::Rel),
    ("gg", '≫', Class::Rel),
    ("lesssim", '≲', Class::Rel),
    ("gtrsim", '≳', Class::Rel),
    ("lessapprox", '⪅', Class::Rel),
    ("gtrapprox", '⪆', Class::Rel),
    ("prec", '≺', Class::Rel),
    ("succ", '≻', Class::Rel),
    ("preceq", '≼', Class::Rel),
    ("succeq", '≽', Class::Rel),
    ("subset", '⊂', Class::Rel),
    ("supset", '⊃', Class::Rel),
    ("subseteq", '⊆', Class::Rel),
    ("supseteq", '⊇', Class::Rel),
    ("subsetneq", '⊊', Class::Rel),
    ("supsetneq", '⊋', Class::Rel),
    ("sqsubset", '⊏', Class::Rel),
    ("sqsupset", '⊐', Class::Rel),
    ("sqsubseteq", '⊑', Class::Rel),
    ("sqsupseteq", '⊒', Class::Rel),
    ("in", '∈', Class::Rel),
    ("ni", '∋', Class::Rel),
    ("owns", '∋', Class::Rel),
    ("notin", '∉', Class::Rel),
    ("notni", '∌', Class::Rel),
    ("mid", '∣', Class::Rel),
    ("nmid", '∤', Class::Rel),
    ("parallel", '∥', Class::Rel),
    ("nparallel", '∦', Class::Rel),
    ("perp", '⊥', Class::Rel),
    ("vdash", '⊢', Class::Rel),
    ("dashv", '⊣', Class::Rel),
    ("models", '⊨', Class::Rel),
    ("vDash", '⊨', Class::Rel),
    ("Vdash", '⊩', Class::Rel),
    ("Vvdash", '⊪', Class::Rel),
    ("nleq", '≰', Class::Rel),
    ("ngeq", '≱', Class::Rel),
    ("nsim", '≁', Class::Rel),
    ("ncong", '≇', Class::Rel),
    ("nsubseteq", '⊈', Class::Rel),
    ("nsupseteq", '⊉', Class::Rel),
    ("smile", '⌣', Class::Rel),
    ("frown", '⌢', Class::Rel),
    ("bowtie", '⋈', Class::Rel),
    ("Join", '⋈', Class::Rel),
    ("to", '→', Class::Rel),
    ("rightarrow", '→', Class::Rel),
    ("leftarrow", '←', Class::Rel),
    ("leftrightarrow", '↔', Class::Rel),
    ("uparrow", '↑', Class::Rel),
    ("downarrow", '↓', Class::Rel),
    ("updownarrow", '↕', Class::Rel),
    ("Rightarrow", '⇒', Class::Rel),
    ("Leftarrow", '⇐', Class::Rel),
    ("Leftrightarrow", '⇔', Class::Rel),
    ("Uparrow", '⇑', Class::Rel),
    ("Downarrow", '⇓', Class::Rel),
    ("Updownarrow", '⇕', Class::Rel),
    ("mapsto", '↦', Class::Rel),
    ("hookrightarrow", '↪', Class::Rel),
    ("hookleftarrow", '↩', Class::Rel),
    ("nearrow", '↗', Class::Rel),
    ("searrow", '↘', Class::Rel),
    ("swarrow", '↙', Class::Rel),
    ("nwarrow", '↖', Class::Rel),
    ("leadsto", '⇝', Class::Rel),
    ("rightsquigarrow", '⇝', Class::Rel),
    ("longrightarrow", '⟶', Class::Rel),
    ("longleftarrow", '⟵', Class::Rel),
    ("longleftrightarrow", '⟷', Class::Rel),
    ("Longrightarrow", '⟹', Class::Rel),
    ("Longleftarrow", '⟸', Class::Rel),
    ("Longleftrightarrow", '⟺', Class::Rel),
    ("longmapsto", '⟼', Class::Rel),
    ("implies", '⟹', Class::Rel),
    ("impliedby", '⟸', Class::Rel),
    ("iff", '⟺', Class::Rel),
    ("rightharpoonup", '⇀', Class::Rel),
    ("rightharpoondown", '⇁', Class::Rel),
    ("leftharpoonup", '↼', Class::Rel),
    ("leftharpoondown", '↽', Class::Rel),
    ("rightleftharpoons", '⇌', Class::Rel),
    ("leftrightharpoons", '⇋', Class::Rel),
    ("twoheadrightarrow", '↠', Class::Rel),
    ("twoheadleftarrow", '↞', Class::Rel),
    ("rightrightarrows", '⇉', Class::Rel),
    ("leftleftarrows", '⇇', Class::Rel),
    ("rightleftarrows", '⇄', Class::Rel),
    ("leftrightarrows", '⇆', Class::Rel),
    ("nrightarrow", '↛', Class::Rel),
    ("nleftarrow", '↚', Class::Rel),
    ("nleftrightarrow", '↮', Class::Rel),
    ("sum", '∑', Class::Op),
    ("prod", '∏', Class::Op),
    ("coprod", '∐', Class::Op),
    ("bigcap", '⋂', Class::Op),
    ("bigcup", '⋃', Class::Op),
    ("bigvee", '⋁', Class::Op),
    ("bigwedge", '⋀', Class::Op),
    ("biguplus", '⨄', Class::Op),
    ("bigsqcup", '⨆', Class::Op),
    ("bigoplus", '⨁', Class::Op),
    ("bigotimes", '⨂', Class::Op),
    ("bigodot", '⨀', Class::Op),
    ("int", '∫', Class::Op),
    ("iint", '∬', Class::Op),
    ("iiint", '∭', Class::Op),
    ("oint", '∮', Class::Op),
    ("oiint", '∯', Class::Op),
    ("oiiint", '∰', Class::Op),
    ("intop", '∫', Class::Op),
    ("smallint", '∫', Class::Op),
    ("langle", '⟨', Class::Open),
    ("rangle", '⟩', Class::Close),
    ("lbrace", '{', Class::Open),
    ("rbrace", '}', Class::Close),
    ("{", '{', Class::Open),
    ("}", '}', Class::Close),
    ("lbrack", '[', Class::Open),
    ("rbrack", ']', Class::Close),
    ("lceil", '⌈', Class::Open),
    ("rceil", '⌉', Class::Close),
    ("lfloor", '⌊', Class::Open),
    ("rfloor", '⌋', Class::Close),
    ("lvert", '|', Class::Open),
    ("rvert", '|', Class::Close),
    ("lVert", '‖', Class::Open),
    ("rVert", '‖', Class::Close),
    ("vert", '|', Class::Ord),
    ("Vert", '‖', Class::Ord),
    ("|", '‖', Class::Ord),
    ("backslash", '\\', Class::Ord),
    ("ldots", '…', Class::Inner),
    ("dots", '…', Class::Inner),
    ("cdots", '⋯', Class::Inner),
    ("vdots", '⋮', Class::Ord),
    ("ddots", '⋱', Class::Ord),
    ("iddots", '⋰', Class::Ord),
    ("dotsc", '…', Class::Inner),
    ("dotsb", '⋯', Class::Inner),
    ("dotsm", '⋯', Class::Inner),
    ("dotsi", '⋯', Class::Inner),
    ("dotso", '…', Class::Inner),
    ("colon", ':', Class::Punct),
    ("ldotp", '.', Class::Punct),
    ("cdotp", '⋅', Class::Punct),
    ("&", '&', Class::Ord),
    ("%", '%', Class::Ord),
    ("#", '#', Class::Ord),
    ("$", '$', Class::Ord),
    ("_", '_', Class::Ord),
];
const OPERATORS: &[(&str, &str, bool)] = &[
    ("sin", "sin", false),
    ("cos", "cos", false),
    ("tan", "tan", false),
    ("cot", "cot", false),
    ("sec", "sec", false),
    ("csc", "csc", false),
    ("arcsin", "arcsin", false),
    ("arccos", "arccos", false),
    ("arctan", "arctan", false),
    ("sinh", "sinh", false),
    ("cosh", "cosh", false),
    ("tanh", "tanh", false),
    ("coth", "coth", false),
    ("log", "log", false),
    ("ln", "ln", false),
    ("lg", "lg", false),
    ("exp", "exp", false),
    ("arg", "arg", false),
    ("deg", "deg", false),
    ("det", "det", true),
    ("dim", "dim", false),
    ("gcd", "gcd", true),
    ("hom", "hom", false),
    ("ker", "ker", false),
    ("Pr", "Pr", true),
    ("lim", "lim", true),
    ("limsup", "lim sup", true),
    ("liminf", "lim inf", true),
    ("max", "max", true),
    ("min", "min", true),
    ("sup", "sup", true),
    ("inf", "inf", true),
    ("injlim", "inj lim", true),
    ("projlim", "proj lim", true),
];
const COMMANDS: &[&str] = &[
    "frac",
    "dfrac",
    "tfrac",
    "cfrac",
    "binom",
    "dbinom",
    "tbinom",
    "sqrt",
    "left",
    "right",
    "middle",
    "big",
    "Big",
    "bigg",
    "Bigg",
    "bigl",
    "Bigl",
    "biggl",
    "Biggl",
    "bigr",
    "Bigr",
    "biggr",
    "Biggr",
    "bigm",
    "Bigm",
    "biggm",
    "Biggm",
    "text",
    "textcolor",
    "color",
    "mbox",
    "operatorname",
    "mathrm",
    "mathit",
    "mathbf",
    "boldsymbol",
    "mathnormal",
    "mathbb",
    "mathcal",
    "mathscr",
    "mathfrak",
    "mathsf",
    "mathtt",
    "displaystyle",
    "textstyle",
    "scriptstyle",
    "scriptscriptstyle",
    "mathchoice",
    "limits",
    "nolimits",
    "displaylimits",
];
const LAYOUT_COMMANDS: &[&str] = &[
    "overset",
    "underset",
    "stackrel",
    "substack",
    "begin",
    "end",
    "\\",
    "cr",
    "not",
    "phantom",
    "hphantom",
    "vphantom",
    "smash",
    "boxed",
    "fbox",
    "hspace",
    "kern",
    "mkern",
    "mskip",
    "quad",
    "qquad",
    "enspace",
    "enskip",
    "thinspace",
    "negthinspace",
    "medspace",
    "thickspace",
    ",",
    ":",
    ";",
    "!",
    " ",
    "mathord",
    "mathop",
    "mathbin",
    "mathrel",
    "mathopen",
    "mathclose",
    "mathpunct",
    "mathinner",
];
pub(crate) fn command_names() -> impl Iterator<Item = &'static str> {
    SYMBOLS
        .iter()
        .map(|entry| entry.0)
        .chain(OPERATORS.iter().map(|entry| entry.0))
        .chain(COMMANDS.iter().copied())
        .chain(accent::COMMANDS.iter().map(|entry| entry.0))
        .chain(LAYOUT_COMMANDS.iter().copied())
        .chain(arrow::COMMANDS.iter().map(|entry| entry.0))
        .chain(accent::EXTENSIONS.iter().map(|entry| entry.0))
}

fn push_xml_char(output: &mut Text, c: char) {
    match c {
        '&' => output.push_str("&amp;"),
        '<' => output.push_str("&lt;"),
        '>' => output.push_str("&gt;"),
        '"' => output.push_str("&quot;"),
        '\'' => output.push_str("&apos;"),
        _ => output.push(c),
    }
}

pub(crate) fn escape_xml(text: &str) -> String {
    if !text.bytes().any(|byte| b"&<>\"'".contains(&byte)) {
        return text.to_owned();
    }
    let mut escaped = Text::with_capacity(text.len() + 32);
    for c in text.chars() {
        push_xml_char(&mut escaped, c);
    }
    escaped.finish()
}

fn class(c: char) -> Class {
    match c {
        'A'..='Z' | 'a'..='z' | '0'..='9' => Class::Ord,
        '+' | '−' | '-' | '*' | '×' | '÷' | '±' | '∓' | '⋅' | '∪' | '∩' => Class::Bin,
        '=' | '<' | '>' | ':' | '≤' | '≥' | '≠' | '≈' | '∈' | '∉' | '→' | '↔' => {
            Class::Rel
        }
        '(' | '[' | '{' | '⟨' | '⌊' | '⌈' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌋' | '⌉' => Class::Close,
        ',' | ';' => Class::Punct,
        '∑' | '∏' | '∐' | '∫' | '∬' | '∭' | '∮' | '∯' | '∰' | '⋂' | '⋃' | '⋀' | '⋁' | '⨁' | '⨂'
        | '⨀' | '⨄' | '⨆' => Class::Op,
        _ => commands::symbol_class(c),
    }
}
fn spacing(left: Class, right: Class, style: MathStyle) -> Option<(f32, &'static str)> {
    use Class::*;
    let thin = match style {
        MathStyle::Script => (1.0 / 6.0 * style.em(), "<mspace width=\"0.11667em\"/>"),
        MathStyle::ScriptScript => (1.0 / 6.0 * style.em(), "<mspace width=\"0.08333em\"/>"),
        _ => (1.0 / 6.0, "<mspace width=\"0.16667em\"/>"),
    };
    Some(match (left, right) {
        (Ord | Close | Inner, Op) | (Op, Ord | Op | Inner) => thin,
        _ if matches!(style, MathStyle::Script | MathStyle::ScriptScript) => return None,
        (Ord | Op | Close | Inner, Bin) | (Bin, Ord | Op | Open | Inner) => {
            (2.0 / 9.0, "<mspace width=\"0.22222em\"/>")
        }
        (Ord | Op | Close | Inner, Rel) | (Rel, Ord | Op | Open | Inner) => {
            (5.0 / 18.0, "<mspace width=\"0.27778em\"/>")
        }
        (Punct, Ord | Op | Rel | Open | Close | Punct | Inner)
        | (Ord | Close, Inner)
        | (Inner, Ord | Open | Punct | Inner) => thin,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum ColumnAlign {
    Left,
    Center,
    Right,
}

impl ColumnAlign {
    fn parse(c: char) -> Option<Self> {
        match c {
            'l' => Some(Self::Left),
            'c' => Some(Self::Center),
            'r' => Some(Self::Right),
            _ => None,
        }
    }
}

enum TableColumns {
    Matrix(ColumnAlign),
    Array(Vec<ColumnAlign>),
    Aligned,
    AlignedAt(usize),
    Cases,
    Single,
}

impl TableColumns {
    fn alignment(&self, index: usize) -> ColumnAlign {
        match self {
            Self::Matrix(alignment) => *alignment,
            Self::Array(columns) => columns[index],
            Self::Aligned | Self::AlignedAt(_) => {
                if index.is_multiple_of(2) {
                    ColumnAlign::Right
                } else {
                    ColumnAlign::Left
                }
            }
            Self::Cases => ColumnAlign::Left,
            Self::Single => ColumnAlign::Center,
        }
    }
}

struct MathEnvironment {
    columns: TableColumns,
    style: MathStyle,
    fences: (Option<char>, Option<char>),
}

#[derive(Clone, Copy)]
enum Stop {
    Eof,
    Group(Origin),
    Paired(Origin),
    Bracket(Origin, &'static str),
    Cell(Origin),
    Substack(Origin),
}
#[derive(Clone, Copy)]
struct MathContext {
    style: MathStyle,
    color: Option<RgbColor>,
}

#[derive(Clone, Copy)]
enum MathDeclaration {
    Color,
    BeginGroup,
    EndGroup,
}

fn token_name(token: TexToken, map: &SourceMap) -> Option<&str> {
    match token.kind {
        TexTokenKind::Control(id) => map.names.get(id as usize).map(String::as_str),
        _ => None,
    }
}

fn token_command(token: TexToken, map: &SourceMap) -> Command {
    token_name(token, map).map_or(Command::Other, commands::find)
}

pub(crate) fn is_explicit_group(token: TexToken, map: &SourceMap) -> bool {
    matches!(token_name(token, map), Some("begingroup" | "endgroup"))
}

fn omit_inert_groups(tokens: &[TexToken], map: &SourceMap) -> Vec<TexToken> {
    let mut groups = Vec::<(usize, bool)>::new();
    let mut visible = vec![true; tokens.len()];
    for (index, token) in tokens.iter().copied().enumerate() {
        let Command::Declaration(declaration) = token_command(token, map) else {
            continue;
        };
        match declaration {
            MathDeclaration::BeginGroup => groups.push((index, false)),
            MathDeclaration::EndGroup => {
                if let Some((start, false)) = groups.pop() {
                    visible[start] = false;
                    visible[index] = false;
                }
            }
            MathDeclaration::Color => {
                if let Some((_, has_color)) = groups.last_mut() {
                    *has_color = true;
                }
            }
        }
    }
    tokens
        .iter()
        .copied()
        .zip(visible)
        .filter_map(|(token, keep)| keep.then_some(token))
        .collect()
}

struct ExplicitGroup {
    origin: Origin,
    color: Option<RgbColor>,
    changed_paint: bool,
}

struct StretchRequest {
    semantic: char,
    preferred: char,
    origin: Origin,
    direction: MathDirection,
    target: f32,
    em: f32,
}

struct Parser<'a, 'f> {
    tokens: &'a [TexToken],
    cursor: usize,
    depth: usize,
    map: &'a SourceMap,
    // Unselected choices still parse, without looking up glyphs.
    font: Option<&'f Font<'f>>,
    math: Option<MathTable<'f>>,
    /// The mathematical axis above the baseline, for one em.
    axis: f32,
    remaining_stretch_parts: usize,
    style: MathStyle,
    variant: Variant,
    color: Option<RgbColor>,
    explicit_groups: Vec<ExplicitGroup>,
    // CFF has no glyf header bounds. Cache only its decoded ink bounds for this
    // expression, with the same aggregate point budget as the visual renderers.
    cff_bounds: BTreeMap<u16, [f32; 4]>,
    cff_points: usize,
    canvas: Canvas,
    /// Atoms of the open math lists. Each list owns the tail from its start.
    atoms: Vec<Atom>,
}
impl<'a, 'f> Parser<'a, 'f> {
    fn error(&self, origin: Origin, message: impl Into<String>) -> CompileError {
        self.map.error(origin, message)
    }
    fn name(&self, token: TexToken) -> Option<&'a str> {
        token_name(token, self.map)
    }
    fn command(&self, token: TexToken) -> Command {
        token_command(token, self.map)
    }
    fn skip_spaces(&mut self) {
        while self
            .tokens
            .get(self.cursor)
            .is_some_and(|t| t.kind == TexTokenKind::Space)
        {
            self.cursor += 1;
        }
    }
    fn peek_char(&self, c: char) -> bool {
        matches!(self.tokens.get(self.cursor).map(|t| t.kind), Some(TexTokenKind::Character(value, CatCode::Other)) if value == c)
    }
    fn missing(&self, message: &str) -> CompileError {
        self.tokens.last().map_or_else(
            || self.map.error(self.map.main_origin(), message),
            |token| self.error(token.origin, message),
        )
    }
    fn glyph_bounds(
        &mut self,
        font: &Font<'_>,
        id: u16,
        origin: Origin,
    ) -> Result<[f32; 4], CompileError> {
        if font.outline_format() == FontOutlineFormat::TrueType {
            return glyph_bounds(font, id)
                .ok_or_else(|| self.error(origin, "invalid TrueType mathematical glyph bounds"));
        }
        if let Some(bounds) = self.cff_bounds.get(&id) {
            return Ok(*bounds);
        }
        let glyph = font.cached_glyph(id).map_err(|message| {
            self.error(origin, format!("CFF mathematical glyph outline: {message}"))
        })?;
        let points = self.cff_points + glyph.points;
        if points > 2 * 1024 * 1024 {
            return Err(self.error(origin, "math CFF bounds outline point limit exceeded"));
        }
        let units = f32::from(font.units_per_em());
        let bounds = if glyph.empty {
            [0.0; 4]
        } else {
            glyph
                .ink_bounds()
                .ok_or_else(|| self.error(origin, "invalid CFF mathematical glyph bounds"))?
                .map(|value| value / units)
        };
        self.cff_bounds.insert(id, bounds);
        self.cff_points = points;
        Ok(bounds)
    }
    fn axis_height(&self) -> f32 {
        self.axis * self.style.em()
    }
    fn display_glyph(
        &mut self,
        font: &Font<'_>,
        glyph: Glyph,
        origin: Origin,
    ) -> Result<Glyph, CompileError> {
        let Some(math) = self.math else {
            return Ok(glyph);
        };
        let minimum = math.constants().display_operator_min_height();
        let Some(construction) = math
            .variants()
            .construction(glyph.id, MathDirection::Vertical)
        else {
            return Ok(glyph);
        };
        let Some(candidate) = construction.variants().min_by_key(|variant| {
            if variant.advance >= minimum {
                (false, variant.advance)
            } else {
                (true, u16::MAX - variant.advance)
            }
        }) else {
            return Ok(glyph);
        };
        if candidate.glyph_id == glyph.id {
            return Ok(glyph);
        }
        let base_extent = match construction
            .variants()
            .find(|variant| variant.glyph_id == glyph.id)
        {
            Some(base) => f32::from(base.advance),
            None => {
                let [_, bottom, _, top] = self.glyph_bounds(font, glyph.id, origin)?;
                (top - bottom) * f32::from(font.units_per_em())
            }
        };
        if base_extent >= f32::from(minimum.min(candidate.advance)) {
            return Ok(glyph);
        }
        font.glyph_by_id(candidate.glyph_id)
            .filter(|glyph| glyph.id != 0)
            .ok_or_else(|| self.error(origin, "invalid OpenType display operator glyph"))
    }

    fn glyph(
        &mut self,
        raw: char,
        origin: Origin,
        atom_class: Class,
    ) -> Result<Layout, CompileError> {
        let Some(font) = self.font else {
            return Ok(Layout::default());
        };
        if raw.is_control() || matches!(raw as u32, 0x300..=0x36f | 0x590..=0x8ff) {
            return Err(self.error(
                origin,
                "mathematical text requires unsupported normalization/shaping",
            ));
        }
        let alphabetic = raw.is_alphabetic();
        let c = self.variant.character(raw);
        if c == raw
            && raw.is_alphanumeric()
            && matches!(
                self.variant,
                Variant::DoubleStruck
                    | Variant::Script
                    | Variant::Fraktur
                    | Variant::Sans
                    | Variant::Mono
            )
        {
            return Err(self.error(
                origin,
                format!(
                    "{} mathematical alphabet has no native mapping for U+{:04X}",
                    self.variant.name(),
                    raw as u32
                ),
            ));
        }
        let Some(glyph) = font.glyph(c) else {
            if let Some(value) = self.constructed(c, origin, atom_class)? {
                return Ok(value);
            }
            return Err(self.error(
                origin,
                format!(
                    "font has no {}mathematical glyph U+{:04X}",
                    if self.variant.name().is_empty() {
                        String::new()
                    } else {
                        format!("{} ", self.variant.name())
                    },
                    c as u32
                ),
            ));
        };
        let glyph = if atom_class == Class::Op && self.style == MathStyle::Display {
            self.display_glyph(font, glyph, origin)?
        } else {
            glyph
        };
        let bounds = self.glyph_bounds(font, glyph.id, origin)?;
        let em = self.style.em();
        let italic = match self.variant {
            Variant::Italic | Variant::BoldItalic => alphabetic,
            Variant::Normal => {
                alphabetic
                    && !matches!(
                        raw,
                        'Γ' | 'Δ' | 'Θ' | 'Λ' | 'Ξ' | 'Π' | 'Σ' | 'Υ' | 'Φ' | 'Ψ' | 'Ω'
                    )
                    && atom_class == Class::Ord
            }
            _ => false,
        };
        let tag = if raw.is_ascii_digit() {
            Tag::Number
        } else if alphabetic && atom_class == Class::Ord {
            if italic {
                Tag::Identifier
            } else {
                Tag::UprightIdentifier
            }
        } else {
            Tag::Operator
        };
        let mut value = Layout {
            width: f32::from(glyph.advance) / f32::from(font.units_per_em()) * em,
            height: bounds[3].max(0.0) * em,
            depth: (-bounds[1]).max(0.0) * em,
            markup: Part::Token(tag, self.variant, raw),
            ..Layout::default()
        };
        self.run(&mut value, c, origin);
        let piece = MathPiece {
            italic,
            ..self.piece(glyph.id, origin, em)
        };
        self.canvas.push_piece(&mut value, piece);
        Ok(value)
    }
    fn run(&mut self, value: &mut Layout, character: char, origin: Origin) {
        // Boxes of unselected choices are dropped at any point, so they must
        // not occupy the canvas.
        if self.font.is_none() {
            return;
        }
        self.canvas.push_run(
            value,
            Run {
                character,
                second: None,
                origin,
            },
        );
    }
    /// An upright, unscaled glyph at its box's origin.
    fn piece(&self, glyph_id: u16, origin: Origin, size: f32) -> MathPiece {
        MathPiece {
            glyph_id,
            range: Span { start: 0, end: 0 },
            origin,
            x: 0.0,
            y: 0.0,
            size,
            italic: false,
            bold: matches!(self.variant, Variant::Bold | Variant::BoldItalic),
            assembled: false,
            x_scale: 1.0,
            y_scale: 1.0,
            color: self.color,
        }
    }
    fn rule(&mut self, value: &mut Layout, x: f32, y: f32, width: f32, height: f32) {
        if self.font.is_none() {
            return;
        }
        let color = self.color;
        self.canvas.push_rule(
            value,
            MathRule {
                x,
                y,
                width,
                height,
                color,
            },
        );
    }
    fn upright(&mut self, value: &Layout) {
        if let Some(piece) = self.canvas.pieces_mut(value).first_mut() {
            piece.italic = false;
        }
    }
    fn nest(&mut self, children: &[Part]) -> Part {
        nest(&mut self.canvas.parts, children)
    }
    fn styled(&mut self, style: MathStyle, body: Part) -> Part {
        self.nest(&[style.opening(), body, Part::Raw("</mstyle>")])
    }
    fn colored(&mut self, color: RgbColor, body: Part) -> Part {
        self.nest(&[Part::Color(color), body, Part::Raw("</mstyle>")])
    }
    fn constructed(
        &mut self,
        c: char,
        origin: Origin,
        atom_class: Class,
    ) -> Result<Option<Layout>, CompileError> {
        let em = self.style.em();
        let replacement = match c {
            '⟶' => Some(('→', 1.7)),
            '⟵' => Some(('←', 1.7)),
            '⟷' => Some(('↔', 1.7)),
            '⟹' => Some(('⇒', 1.7)),
            '⟸' => Some(('⇐', 1.7)),
            '⟺' => Some(('⇔', 1.7)),
            '⟼' => Some(('↦', 1.7)),
            '⋄' => Some(('◇', 0.8)),
            '◯' => Some(('○', 1.15)),
            '⋂' => Some(('∩', 1.0)),
            '⋃' => Some(('∪', 1.0)),
            '⋀' => Some(('∧', 1.0)),
            '⋁' => Some(('∨', 1.0)),
            '⨁' => Some(('⊕', 1.0)),
            '⨂' => Some(('⊗', 1.0)),
            '⨄' => Some(('⊎', 1.0)),
            '⨆' => Some(('⊔', 1.0)),
            '⨀' => Some(('⊙', 1.0)),
            '⨿' => Some(('∐', 1.0)),
            _ => None,
        };
        let mut value = if let Some((base, stretch)) = replacement {
            let body = self.glyph(base, origin, atom_class)?;
            let vertical = if matches!(c, '⋄' | '◯') {
                stretch
            } else {
                1.0
            };
            self.canvas.stretch(body, stretch, vertical)
        } else {
            match c {
                '⌈' | '⌉' | '⌊' | '⌋' | '⊓' | '⊔' | '⊏' | '⊐' => {
                    let fence = matches!(c, '⌈' | '⌉' | '⌊' | '⌋');
                    let width = em * if fence { 0.38 } else { 0.7 };
                    let height = em * if fence { 0.78 } else { 0.58 };
                    let depth = em * if fence { 0.2 } else { 0.08 };
                    let thickness = em * 0.04;
                    let marker = if matches!(c, '⌉' | '⌋' | '⊐') {
                        ']'
                    } else {
                        '['
                    };
                    let mut value = Layout {
                        width,
                        height,
                        depth,
                        ..Layout::default()
                    };
                    self.run(&mut value, marker, origin);
                    let left = matches!(c, '⌈' | '⌊' | '⊓' | '⊔' | '⊏');
                    let right = matches!(c, '⌉' | '⌋' | '⊓' | '⊔' | '⊐');
                    let upper = matches!(c, '⌈' | '⌉' | '⊓' | '⊏' | '⊐');
                    let lower = matches!(c, '⌊' | '⌋' | '⊔' | '⊏' | '⊐');
                    if left {
                        self.rule(&mut value, 0.0, -depth, thickness, height + depth);
                    }
                    if right {
                        let x = width - thickness;
                        self.rule(&mut value, x, -depth, thickness, height + depth);
                    }
                    if upper {
                        self.rule(&mut value, 0.0, height - thickness, width, thickness);
                    }
                    if lower {
                        self.rule(&mut value, 0.0, -depth, width, thickness);
                    }
                    value
                }
                '⊆' | '⊇' | '⊊' | '⊋' | '⊴' | '⊵' | '⊑' | '⊒' | '≃' | '≊' => {
                    let base = match c {
                        '⊆' | '⊊' => '⊂',
                        '⊇' | '⊋' => '⊃',
                        '⊴' => '◁',
                        '⊵' => '▷',
                        '⊑' => '⊏',
                        '⊒' => '⊐',
                        '≃' => '∼',
                        _ => '≈',
                    };
                    let body = self.glyph(base, origin, atom_class)?;
                    let width = body.width;
                    let y = -body.depth - em * 0.11;
                    let mut value = Layout {
                        width,
                        ..Layout::default()
                    };
                    self.canvas.place(&mut value, body, 0.0, 0.0);
                    self.rule(&mut value, width * 0.07, y, width * 0.86, em * 0.035);
                    value.depth = (-y).max(value.depth);
                    if matches!(c, '⊊' | '⊋') {
                        self.slash_rule(
                            &mut value,
                            width * 0.42,
                            y - em * 0.08,
                            width * 0.22,
                            em * 0.2,
                        );
                    }
                    value
                }
                '≐' | '≑' | '≜' => {
                    let body = self.glyph('=', origin, atom_class)?;
                    let mark = self.glyph(if c == '≜' { '△' } else { '∙' }, origin, Class::Ord)?;
                    let mark = self.canvas.scaled(mark, if c == '≜' { 0.42 } else { 0.5 });
                    let width = body.width.max(mark.width);
                    let bx = (width - body.width) / 2.0;
                    let x = (width - mark.width) / 2.0;
                    let y = body.height + em * 0.06 + mark.depth;
                    let mut value = Layout {
                        width,
                        ..Layout::default()
                    };
                    let (body, mark) = if c == '≑' {
                        let below = self.canvas.duplicate(mark);
                        let mut order = [below, body, mark];
                        self.canvas.arrange(&mut order);
                        let [below, body, mark] = order;
                        let below_y = -body.depth - em * 0.1 - below.height;
                        self.canvas.place(&mut value, below, x, below_y);
                        (body, mark)
                    } else {
                        (body, mark)
                    };
                    self.canvas.place(&mut value, body, bx, 0.0);
                    self.canvas.place(&mut value, mark, x, y);
                    value
                }
                '≲' | '≳' | '⪅' | '⪆' => {
                    let base = if matches!(c, '≲' | '⪅') { '<' } else { '>' };
                    let body = self.glyph(base, origin, Class::Rel)?;
                    let body = self.canvas.scaled(body, 0.9);
                    let below = if matches!(c, '⪅' | '⪆') {
                        '≈'
                    } else {
                        '∼'
                    };
                    let lower = self.glyph(below, origin, Class::Rel)?;
                    let lower = self.canvas.scaled(lower, 0.9);
                    let width = body.width.max(lower.width);
                    let bx = (width - body.width) / 2.0;
                    let lx = (width - lower.width) / 2.0;
                    let ly = -body.depth - em * 0.07 - lower.height;
                    let mut value = Layout {
                        width,
                        ..Layout::default()
                    };
                    self.canvas.place(&mut value, body, bx, em * 0.1);
                    self.canvas.place(&mut value, lower, lx, ly + em * 0.1);
                    value
                }
                '⊙' | '⊎' | '∯' | '∰' => {
                    let body_char = match c {
                        '⊙' => '○',
                        '⊎' => '∪',
                        '∯' => '∬',
                        _ => '∭',
                    };
                    let body = self.glyph(body_char, origin, atom_class)?;
                    let mark_char = match c {
                        '⊙' => '∙',
                        '⊎' => '+',
                        _ => '○',
                    };
                    let mark = self.glyph(mark_char, origin, Class::Ord)?;
                    let scale = if matches!(c, '∯' | '∰') {
                        0.48
                    } else {
                        0.42
                    };
                    let mark = self.canvas.scaled(mark, scale);
                    let width = body.width.max(mark.width);
                    let x = (width - mark.width) / 2.0;
                    let y = self.axis_height() - (mark.height - mark.depth) / 2.0;
                    let mut value = Layout {
                        width,
                        ..Layout::default()
                    };
                    self.canvas.place(&mut value, body, 0.0, 0.0);
                    self.canvas.place(&mut value, mark, x, y);
                    value
                }
                '⊨' | '⊩' | '⊪' => {
                    let count = if c == '⊨' {
                        1
                    } else if c == '⊩' {
                        2
                    } else {
                        3
                    };
                    let width = em * 0.8;
                    let height = em * 0.65;
                    let depth = em * 0.15;
                    let mut value = Layout {
                        width,
                        height,
                        depth,
                        ..Layout::default()
                    };
                    let run = Run {
                        character: '|',
                        second: Some('='),
                        origin,
                    };
                    self.canvas.push_run(&mut value, run);
                    for i in 0..count {
                        let x = em * 0.1 * i as f32;
                        self.rule(&mut value, x, -depth, em * 0.04, height + depth);
                    }
                    for i in 0..if c == '⊨' { 2 } else { 1 } {
                        self.rule(
                            &mut value,
                            em * 0.1 * (count - 1) as f32,
                            em * (0.2 + i as f32 * 0.14),
                            width - em * 0.1 * (count - 1) as f32,
                            em * 0.04,
                        );
                    }
                    value
                }
                '≇' | '⊈' | '⊉' => {
                    let base = match c {
                        '≇' => '≅',
                        '⊈' => '⊆',
                        _ => '⊇',
                    };
                    let mut value = self.glyph(base, origin, Class::Rel)?;
                    let width = value.width;
                    let bottom = -value.depth - em * 0.03;
                    let height = value.height + value.depth + em * 0.06;
                    self.slash_rule(&mut value, width * 0.25, bottom, width * 0.5, height);
                    value
                }
                '⇉' | '⇇' | '⇄' | '⇆' => {
                    let arrow = |left| if left { '←' } else { '→' };
                    let top = self.glyph(arrow(matches!(c, '⇇' | '⇆')), origin, Class::Rel)?;
                    let top = self.canvas.scaled(top, 0.85);
                    let bottom = self.glyph(arrow(matches!(c, '⇇' | '⇄')), origin, Class::Rel)?;
                    let bottom = self.canvas.scaled(bottom, 0.85);
                    let width = top.width.max(bottom.width);
                    let mut value = Layout {
                        width,
                        ..Layout::default()
                    };
                    self.canvas.place(&mut value, top, 0.0, em * 0.14);
                    self.canvas.place(&mut value, bottom, 0.0, -em * 0.14);
                    value
                }
                '⋱' | '⋰' => {
                    let mut value = Layout {
                        width: em * 0.8,
                        ..Layout::default()
                    };
                    for i in 0..3 {
                        let dot = self.glyph('.', origin, Class::Ord)?;
                        let x = em * (0.06 + 0.25 * i as f32);
                        let y = em
                            * (if c == '⋱' {
                                0.6 - i as f32 * 0.3
                            } else {
                                i as f32 * 0.3
                            });
                        self.canvas.place(&mut value, dot, x, y);
                    }
                    value
                }
                _ => return Ok(None),
            }
        };
        value.markup = Part::Token(Tag::Operator, Variant::Normal, c);
        Ok(Some(value))
    }
    fn slash_rule(&mut self, value: &mut Layout, x: f32, y: f32, width: f32, height: f32) {
        let steps = 64;
        let thickness = self.style.em() * 0.035;
        for i in 0..steps {
            self.rule(
                value,
                x + width * i as f32 / steps as f32,
                y + height * i as f32 / steps as f32,
                width / steps as f32 + thickness,
                height / steps as f32 + thickness,
            );
        }
        value.height = value.height.max(y + height + thickness);
        value.depth = value.depth.max(-y);
    }
    fn symbol(&mut self, c: char, origin: Origin, atom_class: Class) -> Result<Atom, CompileError> {
        let c = if c == '-' { '−' } else { c };
        let mut value = self.glyph(c, origin, atom_class)?;
        if atom_class == Class::Op {
            let integral = matches!(c, '∫' | '∬' | '∭' | '∮' | '∯' | '∰');
            if self.style == MathStyle::Display && self.math.is_none() {
                value = self.canvas.scaled(value, if integral { 1.65 } else { 1.4 });
            }
            let center = if let (Some(font), Some(_), [glyph]) =
                (self.font, self.math, self.canvas.pieces(&value))
            {
                let (id, size) = (glyph.glyph_id, glyph.size);
                let [_, bottom, _, top] = self.glyph_bounds(font, id, origin)?;
                (top + bottom) * size / 2.0
            } else {
                (value.height - value.depth) / 2.0
            };
            let shift = self.axis_height() - center;
            let markup = self.nest(&[
                Part::Raw("<mo largeop=\"true\" movablelimits=\""),
                Part::MovableLimits(!integral),
                Part::Raw("\" lspace=\"0em\" rspace=\"0em\">"),
                Part::Character(c),
                Part::Raw("</mo>"),
            ]);
            let mut centered = Layout {
                width: value.width,
                markup,
                ..Layout::default()
            };
            self.canvas.place(&mut centered, value, 0.0, shift);
            return Ok(Atom {
                value: centered,
                class: atom_class,
                limits: if integral {
                    Limits::Never
                } else {
                    Limits::Display
                },
                style: self.style,
            });
        }
        Ok(Atom::new(value, atom_class))
    }
    fn atom(&mut self) -> Result<Atom, CompileError> {
        self.atom_context(None)
    }
    fn atom_context(&mut self, group_floor: Option<usize>) -> Result<Atom, CompileError> {
        self.depth += 1;
        if self.depth > MAX_MATH_NESTING {
            self.depth -= 1;
            return Err(self.tokens.get(self.cursor).map_or_else(
                || self.missing("math nesting limit exceeded"),
                |token| self.error(token.origin, "math nesting limit exceeded"),
            ));
        }
        let style = self.style;
        let variant = self.variant;
        let color = self.color;
        let result = self.atom_inner(group_floor);
        self.style = style;
        self.variant = variant;
        self.color = color;
        self.depth -= 1;
        result
    }
    fn argument(&mut self) -> Result<Layout, CompileError> {
        Ok(self.atom()?.value)
    }
    fn argument_style(&mut self, style: MathStyle) -> Result<Layout, CompileError> {
        let previous = self.style;
        self.style = style;
        let result = self.argument();
        self.style = previous;
        result
    }
    fn number(
        &mut self,
        head: char,
        origin: Origin,
        group_floor: usize,
    ) -> Result<Atom, CompileError> {
        let mut value = self.glyph(head, origin, Class::Ord)?;
        let start = self.canvas.parts.len();
        let parts = &mut self.canvas.parts;
        parts.extend([Part::Raw("<mn>"), Part::Character(head)]);
        let mut dot = head == '.';
        while let Some(next) = self.adjacent_token(group_floor)? {
            let TexTokenKind::Character(c, CatCode::Other) = next.kind else {
                break;
            };
            if !c.is_ascii_digit() && (c != '.' || dot) {
                break;
            }
            dot |= c == '.';
            self.cursor += 1;
            let digit = self.glyph(c, next.origin, Class::Ord)?;
            self.canvas.append(&mut value, digit);
            self.canvas.parts.push(Part::Character(c));
        }
        self.canvas.parts.push(Part::Raw("</mn>"));
        value.markup = nested_from(&self.canvas.parts, start);
        Ok(Atom::new(value, Class::Ord))
    }
    fn decimal_tail(&self) -> bool {
        let mut tokens = self.tokens[self.cursor..].iter().copied().peekable();
        while let Some(token) = tokens.next() {
            if let TexTokenKind::Character(c, CatCode::Other) = token.kind {
                return c.is_ascii_digit();
            }
            match self.name(token) {
                Some("begingroup" | "endgroup") => {}
                Some("color") => {
                    // Color specials preserve spacing but separate script nuclei.
                    // The math list validates and applies this specification.
                    if !tokens.by_ref().any(|operand| {
                        matches!(operand.kind, TexTokenKind::Character(_, CatCode::EndGroup))
                    }) {
                        return false;
                    }
                    while tokens
                        .next_if(|next| next.kind == TexTokenKind::Space)
                        .is_some()
                    {}
                }
                _ => return false,
            }
        }
        false
    }
    fn atom_inner(&mut self, group_floor: Option<usize>) -> Result<Atom, CompileError> {
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.missing("missing math argument"))?;
        self.cursor += 1;
        match token.kind {
            TexTokenKind::Character(_, CatCode::BeginGroup) => {
                let value = self.sequence(Stop::Group(token.origin))?;
                self.cursor += 1;
                Ok(Atom::new(value, Class::Ord))
            }
            TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => {
                if let Some(group_floor) = group_floor
                    && (c.is_ascii_digit() || (c == '.' && self.decimal_tail()))
                {
                    self.number(c, token.origin, group_floor)
                } else {
                    self.symbol(c, token.origin, class(c))
                }
            }
            TexTokenKind::Control(_) => {
                let name = token_name(token, self.map).unwrap_or("");
                match commands::find(name) {
                    Command::Symbol(c, atom_class) => {
                        let mut atom = self.symbol(c, token.origin, atom_class)?;
                        if name == "intop" {
                            atom.limits = Limits::Display;
                        }
                        if name == "smallint" && self.style == MathStyle::Display {
                            atom.value = self.canvas.scaled(atom.value, 1.0 / 1.65);
                        }
                        return Ok(atom);
                    }
                    Command::Operator(text, limits) => {
                        return self.operator(text, token.origin, limits);
                    }
                    Command::Arrow(symbol) => return self.labeled_arrow(symbol, token.origin),
                    Command::Accent(side, mark) => return self.accent(side, mark, token.origin),
                    _ => {}
                }
                match name {
                    "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                        self.fraction(name, token.origin)
                    }
                    "sqrt" => self.radical(token.origin),
                    "mathchoice" => Err(self.error(
                        token.origin,
                        "\\mathchoice in a math argument requires a braced subformula",
                    )),
                    "left" => self.paired(token.origin),
                    "right" | "middle" => Err(self.error(
                        token.origin,
                        format!("\\{name} delimiter has no matching left"),
                    )),
                    "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl"
                    | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                        self.big_delimiter(name, token.origin)
                    }
                    "text" | "mbox" => Ok(Atom::new(self.text_argument(token.origin)?, Class::Ord)),
                    "textcolor" => {
                        let color = self.color_argument(token.origin)?;
                        self.color = Some(color);
                        let mut body = self.argument()?;
                        body.markup = self.colored(color, body.markup);
                        Ok(Atom::new(body, Class::Ord))
                    }
                    "color" => {
                        Err(self.error(token.origin, "math color declaration requires a math list"))
                    }
                    "operatorname" => {
                        self.skip_spaces();
                        let starred = self.peek_char('*');
                        if starred {
                            self.cursor += 1;
                        }
                        let mut value = self.text_argument(token.origin)?;
                        let start = self.canvas.parts.len();
                        self.canvas.parts.extend([
                            Part::Raw("<mo form=\"prefix\" movablelimits=\""),
                            Part::MovableLimits(starred),
                            Part::Raw("\" lspace=\"0em\" rspace=\"0em\">"),
                        ]);
                        self.push_text(&value);
                        self.canvas.parts.push(Part::Raw("</mo>"));
                        value.markup = nested_from(&self.canvas.parts, start);
                        Ok(Atom {
                            value,
                            class: Class::Op,
                            limits: if starred {
                                Limits::Display
                            } else {
                                Limits::Never
                            },
                            style: self.style,
                        })
                    }
                    "mathrm" | "mathit" | "mathbf" | "boldsymbol" | "mathnormal" | "mathbb"
                    | "mathcal" | "mathscr" | "mathfrak" | "mathsf" | "mathtt" => {
                        self.variant = match name {
                            "mathrm" => Variant::Roman,
                            "mathit" => Variant::Italic,
                            "mathbf" => Variant::Bold,
                            "boldsymbol" => Variant::BoldItalic,
                            "mathbb" => Variant::DoubleStruck,
                            "mathcal" | "mathscr" => Variant::Script,
                            "mathfrak" => Variant::Fraktur,
                            "mathsf" => Variant::Sans,
                            "mathtt" => Variant::Mono,
                            _ => Variant::Normal,
                        };
                        let mut body = self.argument()?;
                        if self.variant != Variant::Normal {
                            body.markup = self.nest(&[
                                Part::Raw("<mstyle mathvariant=\""),
                                Part::Raw(self.variant.name()),
                                Part::Raw("\">"),
                                body.markup,
                                Part::Raw("</mstyle>"),
                            ]);
                        }
                        Ok(Atom::new(body, Class::Ord))
                    }
                    "overset" | "underset" | "stackrel" => {
                        let script = self.argument_style(self.style.script())?;
                        let base = self.atom()?;
                        let value = if name == "underset" {
                            self.scripts(base.value, None, Some(script), true)
                        } else {
                            self.scripts(base.value, Some(script), None, true)
                        };
                        Ok(Atom::new(
                            value,
                            if name == "stackrel" {
                                Class::Rel
                            } else {
                                base.class
                            },
                        ))
                    }
                    "begin" => {
                        let environment = self.plain_argument(token.origin)?;
                        let value = self.environment(&environment, token.origin, false)?;
                        Ok(Atom::new(value, Class::Inner))
                    }
                    "substack" => {
                        self.skip_spaces();
                        let open =
                            self.tokens.get(self.cursor).copied().ok_or_else(|| {
                                self.error(token.origin, "missing substack argument")
                            })?;
                        if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                            return Err(
                                self.error(open.origin, "substack requires a braced argument")
                            );
                        }
                        self.cursor += 1;
                        self.style = MathStyle::Script;
                        Ok(Atom::new(
                            self.environment("substack", token.origin, true)?,
                            Class::Ord,
                        ))
                    }
                    "phantom" | "hphantom" | "vphantom" => {
                        let mut value = self.argument()?;
                        value.markup = self.nest(&[
                            Part::Raw("<mphantom>"),
                            value.markup,
                            Part::Raw("</mphantom>"),
                        ]);
                        self.canvas.erase_ink(&mut value);
                        if name == "hphantom" {
                            value.height = 0.0;
                            value.depth = 0.0;
                        }
                        if name == "vphantom" {
                            value.width = 0.0;
                        }
                        Ok(Atom::new(value, Class::Ord))
                    }
                    "smash" => self.smash(token.origin),
                    "boxed" => self.boxed(MathStyle::Display),
                    "fbox" => self.boxed(self.style),
                    "not" => self.negated(token.origin),
                    "mathord" | "mathop" | "mathbin" | "mathrel" | "mathopen" | "mathclose"
                    | "mathpunct" | "mathinner" => {
                        let mut atom = self.atom()?;
                        atom.class = match name {
                            "mathop" => Class::Op,
                            "mathbin" => Class::Bin,
                            "mathrel" => Class::Rel,
                            "mathopen" => Class::Open,
                            "mathclose" => Class::Close,
                            "mathpunct" => Class::Punct,
                            "mathinner" => Class::Inner,
                            _ => Class::Ord,
                        };
                        if atom.class == Class::Op {
                            atom.limits = Limits::Display;
                        }
                        Ok(atom)
                    }
                    "," | ":" | ";" | "!" | " " | "quad" | "qquad" | "enspace" | "enskip"
                    | "thinspace" | "negthinspace" | "medspace" | "thickspace" => {
                        let em = self.style.em();
                        let width = match name {
                            "!" | "negthinspace" => -1.0 / 6.0,
                            "," | "thinspace" => 1.0 / 6.0,
                            ":" | "medspace" => 2.0 / 9.0,
                            ";" | "thickspace" => 5.0 / 18.0,
                            "quad" => 1.0,
                            "qquad" => 2.0,
                            "enspace" | "enskip" => 0.5,
                            _ => 1.0 / 3.0,
                        } * em;
                        Ok(Atom::new(self.space(width, token.origin), Class::Space))
                    }
                    "hspace" | "kern" | "mkern" | "mskip" => {
                        let dimension = if name == "hspace" {
                            self.plain_argument(token.origin)?
                        } else {
                            self.dimension_tokens(token.origin)?
                        };
                        let width = self.dimension(&dimension, token.origin)?;
                        self.skip_spaces();
                        if name == "mskip" && (self.word_ahead("plus") || self.word_ahead("minus"))
                        {
                            return Err(self.error(
                                token.origin,
                                "stretchable mathematical glue is unsupported",
                            ));
                        }
                        Ok(Atom::new(self.space(width, token.origin), Class::Space))
                    }
                    "limits" | "nolimits" | "displaylimits" => {
                        Err(self.error(token.origin, "math limits modifier requires an operator"))
                    }
                    _ => Err(self.error(
                        token.origin,
                        format!("unsupported mathematical command \\{name}"),
                    )),
                }
            }
            _ => Err(self.error(token.origin, "expected a mathematical atom")),
        }
    }
    fn space(&mut self, width: f32, origin: Origin) -> Layout {
        let mut value = Layout {
            width,
            markup: Part::Space(width),
            ..Layout::default()
        };
        self.run(&mut value, '\u{a0}', origin);
        value
    }
    fn operator(
        &mut self,
        text: &'static str,
        origin: Origin,
        limits: bool,
    ) -> Result<Atom, CompileError> {
        let mut value = Layout::default();
        for c in text.chars() {
            let part = if c == ' ' {
                self.space(self.style.em() / 6.0, origin)
            } else {
                let glyph = self.glyph(c, origin, Class::Op)?;
                self.upright(&glyph);
                glyph
            };
            self.canvas.append(&mut value, part);
        }
        value.markup = self.nest(&[
            Part::Raw("<mo form=\"prefix\" movablelimits=\""),
            Part::MovableLimits(limits),
            Part::Raw("\" lspace=\"0em\" rspace=\"0em\">"),
            Part::Raw(text),
            Part::Raw("</mo>"),
        ]);
        Ok(Atom {
            value,
            class: Class::Op,
            limits: if limits {
                Limits::Display
            } else {
                Limits::Never
            },
            style: self.style,
        })
    }
    fn smash(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        self.skip_spaces();
        let (height, depth) = if self.peek_char('[') {
            self.cursor += 1;
            let (mut height, mut depth) = (false, false);
            loop {
                let token = self
                    .tokens
                    .get(self.cursor)
                    .copied()
                    .ok_or_else(|| self.error(origin, "unclosed smash option"))?;
                self.cursor += 1;
                match token.kind {
                    TexTokenKind::Character(']', CatCode::Other) => break,
                    TexTokenKind::Character('t', CatCode::Letter | CatCode::Other) => height = true,
                    TexTokenKind::Character('b', CatCode::Letter | CatCode::Other) => depth = true,
                    TexTokenKind::Space => {}
                    _ => return Err(self.error(token.origin, "smash option supports only t and b")),
                }
            }
            (height, depth)
        } else {
            (true, true)
        };
        let mut value = self.argument()?;
        if height {
            value.height = 0.0;
        }
        if depth {
            value.depth = 0.0;
        }
        // Suppress logical box extents only. Glyphs, rules, width, and their
        // source origins remain available to every shared painting backend.
        value.markup = self.nest(&[
            Part::Raw("<mpadded"),
            Part::Raw(if height { " height=\"0em\"" } else { "" }),
            Part::Raw(if depth { " depth=\"0em\"" } else { "" }),
            Part::Raw(">"),
            value.markup,
            Part::Raw("</mpadded>"),
        ]);
        Ok(Atom::new(value, Class::Ord))
    }
    fn continued_fraction_alignment(
        &mut self,
        origin: Origin,
    ) -> Result<ColumnAlign, CompileError> {
        let open = self
            .tokens
            .get(self.cursor)
            .map_or(origin, |token| token.origin);
        self.cursor += 1;
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(open, "unclosed continued-fraction alignment option"))?;
        let alignment = match token.kind {
            TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => ColumnAlign::parse(c),
            _ => None,
        }
        .ok_or_else(|| {
            self.error(
                token.origin,
                "continued-fraction alignment requires [l], [c] or [r]",
            )
        })?;
        self.cursor += 1;
        self.skip_spaces();
        let Some(close) = self.tokens.get(self.cursor).copied() else {
            return Err(self.error(open, "unclosed continued-fraction alignment option"));
        };
        if !matches!(close.kind, TexTokenKind::Character(']', CatCode::Other)) {
            return Err(self.error(
                close.origin,
                "continued-fraction alignment requires [l], [c] or [r]",
            ));
        }
        self.cursor += 1;
        Ok(alignment)
    }
    fn fraction(&mut self, name: &str, origin: Origin) -> Result<Atom, CompileError> {
        self.skip_spaces();
        let alignment = if name == "cfrac" && self.peek_char('[') {
            self.continued_fraction_alignment(origin)?
        } else {
            ColumnAlign::Center
        };
        if matches!(name, "dfrac" | "dbinom" | "cfrac") {
            self.style = MathStyle::Display;
        }
        if matches!(name, "tfrac" | "tbinom") {
            self.style = MathStyle::Text;
        }
        let em = self.style.em();
        let numerator = self.argument_style(self.style.fraction())?;
        let denominator = self.argument_style(self.style.fraction())?;
        let binomial = name.ends_with("binom");
        let display = self.style == MathStyle::Display;
        let width = numerator.width.max(denominator.width) + em * 0.24;
        let numalign = match alignment {
            ColumnAlign::Left => " numalign=\"left\"",
            ColumnAlign::Center => "",
            ColumnAlign::Right => " numalign=\"right\"",
        };
        let markup = self.nest(&[
            Part::Raw(if binomial {
                "<mfrac linethickness=\"0\""
            } else {
                "<mfrac"
            }),
            Part::Raw(numalign),
            Part::Raw(">"),
            numerator.markup,
            denominator.markup,
            Part::Raw("</mfrac>"),
        ]);
        let mut value = Layout {
            width,
            markup,
            ..Layout::default()
        };
        let axis = self.axis_height();
        let gap = em * if display { 0.16 } else { 0.1 };
        let ny = axis + gap + numerator.depth;
        let dy = axis - gap - denominator.height;
        let nx = match alignment {
            ColumnAlign::Left => 0.0,
            ColumnAlign::Center => (width - numerator.width) / 2.0,
            ColumnAlign::Right => width - numerator.width,
        };
        let dx = (width - denominator.width) / 2.0;
        self.canvas.place(&mut value, numerator, nx, ny);
        self.canvas.place(&mut value, denominator, dx, dy);
        if binomial {
            value = self.fenced(value, Some(('(', origin)), Some((')', origin)))?;
        } else {
            self.rule(
                &mut value,
                em * 0.03,
                axis - em * 0.0175,
                width - em * 0.06,
                em * 0.035,
            );
        }
        if name != "frac" && name != "binom" {
            value.markup = self.styled(self.style, value.markup);
        }
        Ok(Atom::new(value, Class::Inner))
    }
    fn optional_argument(
        &mut self,
        style: MathStyle,
        origin: Origin,
        unclosed: &'static str,
    ) -> Result<Option<Layout>, CompileError> {
        self.skip_spaces();
        if !self.peek_char('[') {
            return Ok(None);
        }
        self.cursor += 1;
        let previous = self.style;
        self.style = style;
        let result = self.sequence(Stop::Bracket(origin, unclosed));
        self.style = previous;
        let body = result?;
        self.cursor += 1;
        Ok(Some(body))
    }
    fn radical(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        let index = self.optional_argument(
            MathStyle::ScriptScript,
            origin,
            "unclosed mathematical root index",
        )?;
        let body = self.argument()?;
        let em = self.style.em();
        let mut root = self.glyph('√', origin, Class::Ord)?;
        self.upright(&root);
        let bar_y = body.height + em * 0.09;
        let bottom = -body.depth - em * 0.03;
        let root_extent = (root.height + root.depth).max(em * 0.1);
        root = self
            .canvas
            .stretch(root, 1.0, ((bar_y - bottom) / root_extent).max(1.0));
        let mut order = [root, body];
        self.canvas.arrange(&mut order);
        let [root, body] = order;
        let root_shift = bar_y - root.height;
        let index_width = index
            .as_ref()
            .map_or(0.0, |v| (v.width - root.width * 0.55).max(0.0));
        let root_width = root.width;
        let width = index_width + root_width + body.width + em * 0.08;
        let markup = match &index {
            None => self.nest(&[Part::Raw("<msqrt>"), body.markup, Part::Raw("</msqrt>")]),
            Some(index) => self.nest(&[
                Part::Raw("<mroot>"),
                body.markup,
                index.markup,
                Part::Raw("</mroot>"),
            ]),
        };
        let mut result = Layout {
            width,
            markup,
            ..Layout::default()
        };
        if let Some(index) = index {
            let x = (index_width + root_width * 0.56 - index.width).max(0.0);
            let y = bar_y * 0.55 + index.depth;
            self.canvas.place(&mut result, index, x, y);
        }
        self.canvas
            .place(&mut result, root, index_width, root_shift);
        self.canvas
            .place(&mut result, body, index_width + root_width, 0.0);
        self.rule(
            &mut result,
            index_width + root_width * 0.82,
            bar_y - em * 0.0175,
            width - index_width - root_width * 0.82,
            em * 0.035,
        );
        result.height = result.height.max(bar_y + em * 0.0175);
        Ok(Atom::new(result, Class::Ord))
    }
    fn delimiter(&mut self, origin: Origin) -> Result<Option<(char, Origin)>, CompileError> {
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing mathematical delimiter"))?;
        self.cursor += 1;
        let c = match token.kind {
            TexTokenKind::Character('.', CatCode::Other) => return Ok(None),
            TexTokenKind::Character(
                c @ ('(' | ')' | '[' | ']' | '|' | '/' | '<' | '>' | '⟨' | '⟩' | '⌊' | '⌋' | '⌈'
                | '⌉'),
                CatCode::Other,
            ) => match c {
                '<' => '⟨',
                '>' => '⟩',
                _ => c,
            },
            TexTokenKind::Control(_) => {
                let name = self.name(token).unwrap_or("");
                match commands::find(name) {
                    Command::Symbol(c, class)
                        if matches!(class, Class::Open | Class::Close)
                            || matches!(
                                c,
                                '|' | '‖' | '\\' | '↑' | '↓' | '↕' | '⇑' | '⇓' | '⇕'
                            ) =>
                    {
                        c
                    }
                    _ => {
                        return Err(self.error(
                            token.origin,
                            format!("unsupported mathematical delimiter \\{name}"),
                        ));
                    }
                }
            }
            _ => return Err(self.error(token.origin, "expected a mathematical delimiter")),
        };
        Ok(Some((c, token.origin)))
    }
    fn font_stretch(&mut self, request: StretchRequest) -> Result<Option<Layout>, CompileError> {
        let Some((font, math)) = self.font.zip(self.math) else {
            return Ok(None);
        };
        let StretchRequest {
            semantic,
            preferred,
            origin,
            direction,
            target,
            em,
        } = request;
        let base = font
            .glyph(preferred)
            .or_else(|| font.glyph(semantic))
            .ok_or_else(|| {
                self.error(
                    origin,
                    format!("font has no stretch glyph for U+{:04X}", semantic as u32),
                )
            })?;
        let units = f64::from(font.units_per_em());
        let scale = f64::from(em) / units;
        let target = stretch::required_design_units(target, scale).ok_or_else(|| {
            self.error(
                origin,
                "mathematical stretch size exceeds the design-unit range",
            )
        })?;
        let base_bounds = self.glyph_bounds(font, base.id, origin)?;
        let base_advance = match direction {
            MathDirection::Vertical => f64::from(base_bounds[3] - base_bounds[1]) * units,
            MathDirection::Horizontal if base.advance == 0 => {
                f64::from(base_bounds[2] - base_bounds[0]) * units
            }
            MathDirection::Horizontal => f64::from(base.advance),
        };
        let budget = self.remaining_stretch_parts;
        let plan = stretch::select(
            math.variants(),
            direction,
            stretch::StretchGlyph {
                glyph_id: base.id,
                advance: base_advance,
            },
            target,
            budget,
        )
        .map_err(|_| self.error(origin, "mathematical glyph assembly part limit exceeded"))?;

        let mut value = Layout::default();
        self.run(&mut value, semantic, origin);
        let from_design_units = |n: f64| (n * scale) as f32;
        let metrics = |parser: &mut Self, id| {
            let glyph = font
                .glyph_by_id(id)
                .filter(|glyph| glyph.id != 0)
                .ok_or_else(|| parser.error(origin, "invalid OpenType stretch glyph identifier"))?;
            let bounds = if id == base.id {
                base_bounds
            } else {
                parser.glyph_bounds(font, id, origin)?
            };
            Ok::<_, CompileError>((glyph, bounds.map(|coordinate| coordinate * em)))
        };

        match plan {
            stretch::StretchPlan::Glyph(selected) => {
                let (glyph, [left, bottom, right, top]) = metrics(self, selected.glyph_id)?;
                let width = from_design_units(f64::from(glyph.advance));
                let (x, y) = match direction {
                    MathDirection::Vertical => {
                        value.width = width;
                        (0.0, self.axis_height() - (top + bottom) / 2.0)
                    }
                    MathDirection::Horizontal if glyph.advance == 0 => {
                        let ink_width = right - left;
                        value.width = from_design_units(selected.advance).max(ink_width);
                        ((value.width - ink_width) / 2.0 - left, -bottom)
                    }
                    MathDirection::Horizontal => {
                        let start = left.min(0.0);
                        value.width =
                            width.max(from_design_units(selected.advance)).max(right) - start;
                        (-start, -bottom)
                    }
                };
                value.height = (top + y).max(0.0);
                value.depth = (-bottom - y).max(0.0);
                let piece = MathPiece {
                    x,
                    y,
                    ..self.piece(glyph.id, origin, em)
                };
                self.canvas.push_piece(&mut value, piece);
            }
            stretch::StretchPlan::Assembly(assembly) => {
                self.remaining_stretch_parts = budget - assembly.len();
                let advance = from_design_units(assembly.advance());
                let mut bottom = f32::INFINITY;
                let mut top = f32::NEG_INFINITY;
                let vertical = direction == MathDirection::Vertical;
                let shift = if vertical {
                    self.axis_height() - advance / 2.0
                } else {
                    0.0
                };
                if !vertical {
                    value.width = advance;
                }
                for (id, offset) in assembly.glyphs() {
                    let (glyph, [_, ink_bottom, _, ink_top]) = metrics(self, id)?;
                    let offset = from_design_units(offset);
                    let (x, y) = if vertical {
                        value.width = value.width.max(from_design_units(f64::from(glyph.advance)));
                        (0.0, shift + offset - ink_bottom)
                    } else {
                        (offset, 0.0)
                    };
                    bottom = bottom.min(ink_bottom + y);
                    top = top.max(ink_top + y);
                    let piece = MathPiece {
                        x,
                        y,
                        assembled: true,
                        ..self.piece(glyph.id, origin, em)
                    };
                    self.canvas.push_piece(&mut value, piece);
                }
                if vertical {
                    value.height = top.max(shift + advance).max(0.0);
                    value.depth = (-bottom).max(-shift).max(0.0);
                } else {
                    for piece in self.canvas.pieces_mut(&value) {
                        piece.y -= bottom;
                    }
                    value.height = top - bottom;
                }
            }
        }
        Ok(Some(value))
    }
    fn delimiter_box(
        &mut self,
        delimiter: Option<(char, Origin)>,
        height: f32,
        depth: f32,
        color: Option<RgbColor>,
    ) -> Result<Layout, CompileError> {
        let Some((c, origin)) = delimiter else {
            return Ok(Layout::default());
        };
        let axis = self.axis_height();
        let em = self.style.em();
        let extent = ((height - axis).max(depth + axis) * 2.0 + em * 0.12).max(em);
        let (value, y) = if let Some(value) = self.font_stretch(StretchRequest {
            semantic: c,
            preferred: c,
            origin,
            direction: MathDirection::Vertical,
            target: extent,
            em,
        })? {
            (value, 0.0)
        } else {
            let value = self.glyph(c, origin, class(c))?;
            let old_extent = (value.height + value.depth).max(0.1);
            let value = self
                .canvas
                .stretch(value, 1.0, (extent / old_extent).max(1.0));
            let y = axis - (value.height - value.depth) / 2.0;
            (value, y)
        };
        let mut markup = self.nest(&[
            Part::Raw(
                "<mo fence=\"true\" stretchy=\"true\" symmetric=\"true\" lspace=\"0em\" rspace=\"0em\">",
            ),
            Part::Character(c),
            Part::Raw("</mo>"),
        ]);
        if color != self.color {
            if let Some(color) = color {
                markup = self.colored(color, markup);
            }
            for piece in self.canvas.pieces_mut(&value) {
                piece.color = color;
            }
            for rule in self.canvas.rules_mut(&value) {
                rule.color = color;
            }
        }
        let mut result = Layout {
            width: value.width,
            markup,
            ..Layout::default()
        };
        self.canvas.place(&mut result, value, 0.0, y);
        Ok(result)
    }
    fn fenced(
        &mut self,
        body: Layout,
        left: Option<(char, Origin)>,
        right: Option<(char, Origin)>,
    ) -> Result<Layout, CompileError> {
        let left = self.delimiter_box(left, body.height, body.depth, self.color)?;
        let mut order = [left, body];
        self.canvas.arrange(&mut order);
        let [mut value, body] = order;
        let right = self.delimiter_box(right, body.height, body.depth, self.color)?;
        value.markup = self.nest(&[
            Part::Raw("<mrow>"),
            left.markup,
            body.markup,
            right.markup,
            Part::Raw("</mrow>"),
        ]);
        self.canvas.append(&mut value, body);
        self.canvas.append(&mut value, right);
        Ok(value)
    }
    fn paired(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        let left = self.delimiter(origin)?;
        let mut segments = Vec::new();
        let mut middles = Vec::new();
        let right;
        loop {
            let (segment, color) = self.sequence_with_end_color(Stop::Paired(origin))?;
            segments.push(segment);
            let token = self
                .tokens
                .get(self.cursor)
                .copied()
                .ok_or_else(|| self.error(origin, "left delimiter has no matching right"))?;
            self.cursor += 1;
            let delimiter = (self.delimiter(token.origin)?, color);
            if matches!(self.command(token), Command::Right) {
                right = delimiter;
                break;
            }
            middles.push(delimiter);
        }
        let height = segments.iter().map(|v| v.height).fold(0.0, f32::max);
        let depth = segments.iter().map(|v| v.depth).fold(0.0, f32::max);
        let gap = self.style.em() * 0.16;
        // The fences are measured after every segment, then all of them move
        // into reading order at once.
        let mut boxes = vec![self.delimiter_box(left, height, depth, self.color)?];
        for (index, segment) in segments.into_iter().enumerate() {
            if let Some(previous) = index.checked_sub(1) {
                let (delimiter, color) = middles[previous];
                boxes.push(self.delimiter_box(delimiter, height, depth, color)?);
            }
            boxes.push(segment);
        }
        boxes.push(self.delimiter_box(right.0, height, depth, right.1)?);
        self.canvas.arrange(&mut boxes);
        let start = self.canvas.parts.len();
        self.canvas.parts.push(Part::Raw("<mrow>"));
        self.canvas
            .parts
            .extend(boxes.iter().map(|item| item.markup));
        self.canvas.parts.push(Part::Raw("</mrow>"));
        let mut value = boxes[0];
        for (index, item) in boxes.into_iter().enumerate().skip(1) {
            // A middle fence sits between two gaps.
            let middle = index % 2 == 0 && index <= 2 * middles.len();
            if middle {
                value.width += gap;
            }
            self.canvas.append(&mut value, item);
            if middle {
                value.width += gap;
            }
        }
        value.markup = nested_from(&self.canvas.parts, start);
        Ok(Atom::new(value, Class::Inner))
    }
    fn big_delimiter(&mut self, name: &str, origin: Origin) -> Result<Atom, CompileError> {
        let delimiter = self.delimiter(origin)?;
        let factor = if name.starts_with("Bigg") {
            3.0
        } else if name.starts_with("bigg") {
            2.4
        } else if name.starts_with("Big") {
            1.8
        } else {
            1.2
        };
        let em = self.style.em();
        let axis = self.axis_height() / em;
        let value = self.delimiter_box(
            delimiter,
            em * (factor / 2.0 + axis),
            em * (factor / 2.0 - axis),
            self.color,
        )?;
        Ok(Atom::new(
            value,
            if name.ends_with('l') {
                Class::Open
            } else if name.ends_with('r') {
                Class::Close
            } else if name.ends_with('m') {
                Class::Rel
            } else {
                Class::Ord
            },
        ))
    }
    fn scripts(
        &mut self,
        base: Layout,
        upper: Option<Layout>,
        lower: Option<Layout>,
        limits: bool,
    ) -> Layout {
        let (opening, closing) = match (&upper, &lower, limits) {
            (None, None, _) => return base,
            (Some(_), Some(_), true) => ("<munderover>", "</munderover>"),
            (Some(_), None, true) => ("<mover>", "</mover>"),
            (None, Some(_), true) => ("<munder>", "</munder>"),
            (Some(_), Some(_), false) => ("<msubsup>", "</msubsup>"),
            (Some(_), None, false) => ("<msup>", "</msup>"),
            (None, Some(_), false) => ("<msub>", "</msub>"),
        };
        let absent = Layout::default();
        let markup = self.nest(&[
            Part::Raw(opening),
            base.markup,
            lower.unwrap_or(absent).markup,
            upper.unwrap_or(absent).markup,
            Part::Raw(closing),
        ]);
        let (has_upper, has_lower) = (upper.is_some(), lower.is_some());
        let mut order = [base, upper.unwrap_or(absent), lower.unwrap_or(absent)];
        self.canvas.arrange(&mut order);
        let [base, upper, lower] = order;
        let upper = has_upper.then_some(upper);
        let lower = has_lower.then_some(lower);
        let em = self.style.em();
        let base_width = base.width;
        let base_height = base.height;
        let base_depth = base.depth;
        let mut value = Layout {
            markup,
            ..Layout::default()
        };
        if limits {
            let width = base_width
                .max(upper.as_ref().map_or(0.0, |v| v.width))
                .max(lower.as_ref().map_or(0.0, |v| v.width));
            self.canvas
                .place(&mut value, base, (width - base_width) / 2.0, 0.0);
            if let Some(upper) = upper {
                let x = (width - upper.width) / 2.0;
                let y = base_height + em * 0.12 + upper.depth;
                self.canvas.place(&mut value, upper, x, y);
            }
            if let Some(lower) = lower {
                let x = (width - lower.width) / 2.0;
                let y = -base_depth - em * 0.12 - lower.height;
                self.canvas.place(&mut value, lower, x, y);
            }
            value.width = width;
        } else {
            let x = base_width + em * 0.035;
            let mut uy = (base_height - em * 0.2).max(em * 0.42);
            let mut ly = (-base_depth - em * 0.12).min(-em * 0.22);
            if let (Some(u), Some(l)) = (&upper, &lower) {
                let needed = em * 0.18 - ((uy - u.depth) - (ly + l.height));
                if needed > 0.0 {
                    uy += needed / 2.0;
                    ly -= needed / 2.0;
                }
            }
            let script_width = upper
                .as_ref()
                .map_or(0.0, |v| v.width)
                .max(lower.as_ref().map_or(0.0, |v| v.width));
            self.canvas.place(&mut value, base, 0.0, 0.0);
            if let Some(upper) = upper {
                self.canvas.place(&mut value, upper, x, uy);
            }
            if let Some(lower) = lower {
                self.canvas.place(&mut value, lower, x, ly);
            }
            value.width = x + script_width + em * 0.03;
        }
        value
    }
    fn text_argument(&mut self, origin: Origin) -> Result<Layout, CompileError> {
        self.variant = if matches!(self.variant, Variant::Bold | Variant::BoldItalic) {
            Variant::Bold
        } else {
            Variant::Roman
        };
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing mathematical text argument"))?;
        if !matches!(token.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.error(token.origin, "math text requires a braced argument"));
        }
        self.cursor += 1;
        let mut depth = 1;
        let mut value = Layout::default();
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            self.cursor += 1;
            let c = match token.kind {
                TexTokenKind::Character(_, CatCode::BeginGroup) => {
                    depth += 1;
                    if depth > MAX_MATH_NESTING {
                        return Err(self.error(token.origin, "math text nesting limit exceeded"));
                    }
                    continue;
                }
                TexTokenKind::Character(_, CatCode::EndGroup) => {
                    depth -= 1;
                    if depth == 0 {
                        let start = self.canvas.parts.len();
                        self.canvas.parts.push(Part::Raw("<mtext>"));
                        self.push_text(&value);
                        self.canvas.parts.push(Part::Raw("</mtext>"));
                        value.markup = nested_from(&self.canvas.parts, start);
                        return Ok(value);
                    }
                    continue;
                }
                TexTokenKind::Space => '\u{a0}',
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => c,
                TexTokenKind::Control(_) => match self.name(token).unwrap_or("") {
                    "%" => '%',
                    "$" => '$',
                    "#" => '#',
                    "&" => '&',
                    "_" => '_',
                    "{" => '{',
                    "}" => '}',
                    " " => '\u{a0}',
                    "textbackslash" => '\\',
                    "begingroup" | "endgroup" => continue,
                    _ => {
                        return Err(
                            self.error(token.origin, "unsupported command in mathematical text")
                        );
                    }
                },
                _ => return Err(self.error(token.origin, "unsupported token in mathematical text")),
            };
            let glyph = self.glyph(c, token.origin, Class::Ord)?;
            self.upright(&glyph);
            self.canvas.append(&mut value, glyph);
        }
        Err(self.error(origin, "unclosed mathematical text argument"))
    }
    /// Appends the text extracted from `value` as MathML characters.
    fn push_text(&mut self, value: &Layout) {
        for index in 0..self.canvas.runs(value).len() {
            let run = self.canvas.runs(value)[index];
            for c in std::iter::once(run.character).chain(run.second) {
                let c = if c == '\u{a0}' { ' ' } else { c };
                self.canvas.parts.push(Part::Character(c));
            }
        }
    }
    fn plain_argument(&mut self, origin: Origin) -> Result<String, CompileError> {
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing braced mathematical argument"))?;
        if !matches!(token.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.error(token.origin, "expected braced mathematical argument"));
        }
        self.cursor += 1;
        let mut value = String::new();
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            self.cursor += 1;
            match token.kind {
                TexTokenKind::Character(_, CatCode::EndGroup) => return Ok(value),
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => value.push(c),
                TexTokenKind::Space => value.push(' '),
                _ => {
                    return Err(self.error(
                        token.origin,
                        "this mathematical argument must contain plain characters",
                    ));
                }
            }
            if value.len() > 1024 {
                return Err(self.error(origin, "mathematical argument length limit exceeded"));
            }
        }
        Err(self.error(origin, "unclosed braced mathematical argument"))
    }
    fn dimension_tokens(&mut self, origin: Origin) -> Result<String, CompileError> {
        self.skip_spaces();
        let mut result = String::new();
        let mut letters = 0;
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            let TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) = token.kind else {
                break;
            };
            if c.is_ascii_alphabetic() {
                letters += 1;
            } else if !matches!(c, '+' | '-' | '.' | '0'..='9') || letters > 0 {
                break;
            }
            result.push(c);
            self.cursor += 1;
            if letters == 2 {
                return Ok(result);
            }
            if result.len() > 64 {
                return Err(self.error(origin, "mathematical dimension length limit exceeded"));
            }
        }
        Ok(result)
    }
    fn word_ahead(&self, word: &str) -> bool {
        let mut tokens = self.tokens[self.cursor..].iter();
        word.chars().all(|c| matches!(tokens.next().map(|t| t.kind), Some(TexTokenKind::Character(value, CatCode::Letter)) if value == c))
    }
    fn dimension(&self, dimension: &str, origin: Origin) -> Result<f32, CompileError> {
        let dimension = dimension.trim();
        if dimension.len() < 3 {
            return Err(self.error(origin, "math dimensions require em, ex, mu, or pt units"));
        }
        let split = dimension.len() - 2;
        let Some(number) = dimension.get(..split) else {
            return Err(self.error(origin, "invalid mathematical dimension"));
        };
        let amount: f32 = number
            .trim()
            .parse()
            .map_err(|_| self.error(origin, "invalid mathematical dimension"))?;
        let unit = match dimension.get(split..) {
            Some("em") => 1.0,
            Some("ex") => 0.45,
            Some("mu") => 1.0 / 18.0,
            Some("pt") => 0.1,
            _ => return Err(self.error(origin, "unsupported mathematical dimension unit")),
        };
        let result = amount * unit * self.style.em();
        if !result.is_finite() || result.abs() > 100.0 {
            return Err(self.error(origin, "math dimension must be finite and within 100 em"));
        }
        Ok(result)
    }
    fn boxed(&mut self, body_style: MathStyle) -> Result<Atom, CompileError> {
        let mut body = self.argument_style(body_style)?;
        if body_style != self.style {
            body.markup = self.styled(body_style, body.markup);
        }
        let em = self.style.em();
        let pad = em * 0.18;
        let width = body.width + pad * 2.0;
        let height = body.height + pad;
        let depth = body.depth + pad;
        let markup = self.nest(&[
            Part::Raw("<menclose notation=\"box\">"),
            body.markup,
            Part::Raw("</menclose>"),
        ]);
        let mut value = Layout {
            width,
            height,
            depth,
            markup,
            ..Layout::default()
        };
        self.canvas.place(&mut value, body, pad, 0.0);
        let thickness = em * 0.035;
        self.rule(&mut value, 0.0, height - thickness, width, thickness);
        self.rule(&mut value, 0.0, -depth, width, thickness);
        self.rule(&mut value, 0.0, -depth, thickness, height + depth);
        let right = width - thickness;
        self.rule(&mut value, right, -depth, thickness, height + depth);
        Ok(Atom::new(value, Class::Ord))
    }
    fn negated(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing negated relation"))?;
        let c = match token.kind {
            TexTokenKind::Character(c, CatCode::Other) => c,
            TexTokenKind::Control(_) => match self.command(token) {
                Command::Symbol(c, _) => c,
                _ => '\0',
            },
            _ => '\0',
        };
        let negated = match c {
            '=' => '≠',
            '<' => '≮',
            '>' => '≯',
            '≤' => '≰',
            '≥' => '≱',
            '∈' => '∉',
            '∋' => '∌',
            '⊂' => '⊄',
            '⊃' => '⊅',
            '⊆' => '⊈',
            '⊇' => '⊉',
            '∣' => '∤',
            '∥' => '∦',
            '≡' => '≢',
            '∼' => '≁',
            '≈' => '≉',
            '≅' => '≇',
            '→' => '↛',
            '←' => '↚',
            _ => {
                return Err(self.error(
                    origin,
                    "this negated relation has no supported precomposed glyph",
                ));
            }
        };
        self.cursor += 1;
        self.symbol(negated, origin, Class::Rel)
    }
    fn matrix_alignment(&mut self, origin: Origin) -> Result<ColumnAlign, CompileError> {
        if !self.peek_char('[') {
            return Ok(ColumnAlign::Center);
        }
        self.cursor += 1;
        self.skip_spaces();
        let token = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing matrix alignment"))?;
        let alignment = match token.kind {
            TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => ColumnAlign::parse(c),
            _ => None,
        }
        .ok_or_else(|| self.error(token.origin, "matrix alignment requires [l], [c] or [r]"))?;
        self.cursor += 1;
        self.skip_spaces();
        if !self.peek_char(']') {
            return Err(self.error(token.origin, "matrix alignment requires [l], [c] or [r]"));
        }
        self.cursor += 1;
        Ok(alignment)
    }

    fn math_environment(
        &mut self,
        name: &str,
        origin: Origin,
    ) -> Result<MathEnvironment, CompileError> {
        use TableColumns::*;
        self.skip_spaces();
        if matches!(
            name,
            "aligned" | "alignedat" | "gathered" | "array" | "darray"
        ) && self.peek_char('[')
        {
            return Err(self.error(
                origin,
                "optional math-environment vertical positioning is unsupported",
            ));
        }
        let (columns, style) = match name {
            "aligned" => (Aligned, MathStyle::Display),
            "alignedat" => {
                let count = self.plain_argument(origin)?;
                let count = count.trim();
                let pairs = count
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=64).contains(n) && count.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or_else(|| {
                        self.error(origin, "alignedat expects a column pair count from 1 to 64")
                    })?;
                (AlignedAt(2 * pairs), MathStyle::Display)
            }
            "gathered" => (Single, MathStyle::Display),
            "substack" => (Single, MathStyle::Script),
            "cases" | "dcases" | "rcases" | "drcases" => {
                let style = if name.starts_with('d') {
                    MathStyle::Display
                } else {
                    MathStyle::Text
                };
                let fences = if name.ends_with("rcases") {
                    (None, Some('}'))
                } else {
                    (Some('{'), None)
                };
                return Ok(MathEnvironment {
                    columns: Cases,
                    style,
                    fences,
                });
            }
            "array" | "darray" => {
                let specification = self.plain_argument(origin)?;
                let mut columns = Vec::new();
                for c in specification.chars().filter(|c| !c.is_whitespace()) {
                    columns.push(ColumnAlign::parse(c).ok_or_else(|| self.error(origin, "native math array columns support l, c and r; rules, inserts and paragraph columns are unsupported"))?);
                    if columns.len() > 128 {
                        return Err(self.error(origin, "math array column limit exceeded"));
                    }
                }
                if columns.is_empty() {
                    return Err(self.error(origin, "math array requires at least one column"));
                }
                let style = if name == "darray" {
                    MathStyle::Display
                } else {
                    MathStyle::Text
                };
                (Array(columns), style)
            }
            _ => {
                let unsupported = || {
                    self.error(
                        origin,
                        format!("unsupported mathematical environment {name:?}"),
                    )
                };
                let matrix = name.strip_suffix('*').unwrap_or(name);
                let prefix = matrix.strip_suffix("matrix").ok_or_else(unsupported)?;
                let (prefix, style) = match prefix.strip_suffix("small") {
                    Some(prefix) => (prefix, MathStyle::Script),
                    None => (prefix, MathStyle::Text),
                };
                let fences = match prefix {
                    "" => (None, None),
                    "p" => (Some('('), Some(')')),
                    "b" => (Some('['), Some(']')),
                    "B" => (Some('{'), Some('}')),
                    "v" => (Some('|'), Some('|')),
                    "V" => (Some('‖'), Some('‖')),
                    _ => return Err(unsupported()),
                };
                let alignment = if name.ends_with('*') {
                    self.matrix_alignment(origin)?
                } else {
                    ColumnAlign::Center
                };
                return Ok(MathEnvironment {
                    columns: Matrix(alignment),
                    style,
                    fences,
                });
            }
        };
        Ok(MathEnvironment {
            columns,
            style,
            fences: (None, None),
        })
    }

    fn environment(
        &mut self,
        name: &str,
        origin: Origin,
        substack: bool,
    ) -> Result<Layout, CompileError> {
        let surrounding_style = self.style;
        let MathEnvironment {
            columns: layout,
            style,
            fences,
        } = self.math_environment(name, origin)?;
        self.style = style;
        let mut cells = Vec::new();
        let mut rows = Vec::new();
        let mut row_gaps = Vec::new();
        let mut row_start = 0;
        loop {
            self.skip_spaces();
            let token = self
                .tokens
                .get(self.cursor)
                .copied()
                .ok_or_else(|| self.error(origin, "unclosed mathematical environment"))?;
            let stop = if substack {
                Stop::Substack(origin)
            } else {
                Stop::Cell(origin)
            };
            cells.push(self.sequence(stop)?);
            let filled = cells.len() - row_start;
            if cells.len() > 4096 || filled > 128 || rows.len() >= 256 {
                return Err(self.error(origin, "mathematical table size limit exceeded"));
            }
            let separator = self
                .tokens
                .get(self.cursor)
                .copied()
                .ok_or_else(|| self.error(origin, "unclosed mathematical environment"))?;
            if matches!(
                separator.kind,
                TexTokenKind::Character(_, CatCode::AlignmentTab)
            ) {
                let error = match &layout {
                    TableColumns::Single => Some("this math environment has one column"),
                    TableColumns::Array(columns) if filled == columns.len() => {
                        Some("math array row has more cells than declared columns")
                    }
                    TableColumns::AlignedAt(limit) if filled == *limit => {
                        Some("alignedat row exceeds its declared column pair count")
                    }
                    TableColumns::Cases if filled == 2 => {
                        Some("cases supports at most two columns")
                    }
                    _ => None,
                };
                if let Some(message) = error {
                    return Err(self.error(separator.origin, message));
                }
                self.cursor += 1;
                continue;
            }
            let close = (substack
                && matches!(
                    separator.kind,
                    TexTokenKind::Character(_, CatCode::EndGroup)
                ))
                || (!substack && matches!(self.command(separator), Command::EnvironmentEnd));
            if close {
                self.cursor += 1;
                if !substack {
                    let closing = self.plain_argument(separator.origin)?;
                    if closing != name {
                        return Err(self.error(separator.origin, format!("mismatched mathematical environment: expected {name:?}, got {closing:?}")));
                    }
                }
                // A final \\ does not create a spurious empty row.
                if filled == 1
                    && cells[row_start].is_blank()
                    && !rows.is_empty()
                    && token.origin == separator.origin
                {
                    self.canvas.erase_ink(&mut cells[row_start]);
                    cells.truncate(row_start);
                } else {
                    rows.push(row_start..cells.len());
                }
                break;
            }
            if !matches!(self.command(separator), Command::RowEnd) {
                return Err(self.error(
                    separator.origin,
                    "expected a mathematical row or cell separator",
                ));
            }
            self.cursor += 1;
            rows.push(row_start..cells.len());
            row_start = cells.len();
            self.skip_spaces();
            if self.peek_char('*') {
                return Err(self.error(
                    separator.origin,
                    "starred mathematical row breaks are unsupported",
                ));
            }
            let gap = if self.peek_char('[') {
                self.cursor += 1;
                let mut dimension = String::new();
                while let Some(t) = self.tokens.get(self.cursor).copied() {
                    if self.peek_char(']') {
                        break;
                    }
                    match t.kind {
                        TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) => {
                            dimension.push(c)
                        }
                        TexTokenKind::Space => dimension.push(' '),
                        _ => return Err(self.error(t.origin, "invalid mathematical row spacing")),
                    }
                    self.cursor += 1;
                    if dimension.len() > 64 {
                        return Err(self.error(
                            separator.origin,
                            "mathematical row spacing length limit exceeded",
                        ));
                    }
                }
                if !self.peek_char(']') {
                    return Err(self.error(separator.origin, "unclosed mathematical row spacing"));
                }
                self.cursor += 1;
                let gap = self.dimension(&dimension, separator.origin)?;
                if gap < 0.0 {
                    return Err(self.error(
                        separator.origin,
                        "negative mathematical row spacing is unsupported",
                    ));
                }
                gap
            } else {
                0.0
            };
            row_gaps.push(gap);
        }
        let columns = match &layout {
            TableColumns::Array(columns) => columns.len(),
            _ => rows.iter().map(ExactSizeIterator::len).max().unwrap_or(1),
        };
        let em = self.style.em();
        let compact = style == MathStyle::Script;
        let array = matches!(layout, TableColumns::Array(_));
        let spacing = |index: usize| match layout {
            TableColumns::Aligned | TableColumns::AlignedAt(_) if index % 2 == 1 => 0.28,
            TableColumns::Aligned => 1.5,
            TableColumns::AlignedAt(_) => 0.0,
            TableColumns::Array(_) => 1.0,
            _ if compact => 0.3,
            _ => 0.75,
        };
        let mut widths = vec![0.0_f32; columns];
        for row in &rows {
            for (i, cell) in cells[row.clone()].iter().enumerate() {
                widths[i] = widths[i].max(cell.width);
            }
        }
        let mut positions = Vec::with_capacity(columns);
        let outer_padding = if array { em * 0.5 } else { 0.0 };
        let mut width = outer_padding;
        for (i, col_width) in widths.iter().enumerate() {
            if i > 0 {
                width += em * spacing(i);
            }
            positions.push(width);
            width += col_width;
        }
        width += outer_padding;
        let mut offsets = Vec::with_capacity(rows.len());
        let mut top = 0.0;
        for (i, row) in rows.iter().enumerate() {
            let row = &cells[row.clone()];
            let h = row
                .iter()
                .map(|c| c.height)
                .fold(em * if compact { 0.55 } else { 0.72 }, f32::max);
            let d = row.iter().map(|c| c.depth).fold(em * 0.2, f32::max);
            offsets.push(top + h);
            top += h + d;
            if i + 1 < rows.len() {
                top +=
                    em * if compact { 0.12 } else { 0.3 } + row_gaps.get(i).copied().unwrap_or(0.0);
            }
        }
        let axis = self.axis_height();
        let baseline = top / 2.0 + axis;
        let mut value = Layout {
            width,
            height: baseline,
            depth: (top - baseline).max(0.0),
            ..Layout::default()
        };
        let start = self.canvas.parts.len();
        let parts = &mut self.canvas.parts;
        parts.extend([
            Part::Raw("<mtable columnspacing=\""),
            Part::Ems(match layout {
                TableColumns::Aligned | TableColumns::AlignedAt(_) => spacing(1),
                _ => em * spacing(1),
            }),
        ]);
        if matches!(layout, TableColumns::Aligned | TableColumns::AlignedAt(_)) {
            for index in 2..columns {
                parts.extend([Part::Raw(" "), Part::Ems(spacing(index))]);
            }
        }
        parts.push(Part::Raw(if compact {
            "\" rowspacing=\"0.12em\">"
        } else {
            "\" rowspacing=\"0.3em\">"
        }));
        for (row, offset) in rows.into_iter().zip(offsets) {
            self.canvas.parts.push(Part::Raw("<mtr>"));
            for (j, &cell) in cells[row].iter().enumerate() {
                let remaining = widths[j] - cell.width;
                let (opening, dx) = match layout.alignment(j) {
                    ColumnAlign::Right => (
                        "<mtd columnalign=\"right\" style=\"justify-items:right\">",
                        remaining,
                    ),
                    ColumnAlign::Left => (
                        "<mtd columnalign=\"left\" style=\"justify-items:left\">",
                        0.0,
                    ),
                    ColumnAlign::Center => (
                        "<mtd columnalign=\"center\" style=\"justify-items:center\">",
                        remaining / 2.0,
                    ),
                };
                self.canvas
                    .parts
                    .extend([Part::Raw(opening), cell.markup, Part::Raw("</mtd>")]);
                self.canvas
                    .place(&mut value, cell, positions[j] + dx, baseline - offset);
            }
            self.canvas.parts.push(Part::Raw("</mtr>"));
        }
        self.canvas.parts.push(Part::Raw("</mtable>"));
        value.markup = nested_from(&self.canvas.parts, start);
        if self.style != surrounding_style
            || compact
            || array
            || matches!(layout, TableColumns::Cases)
        {
            value.markup = self.styled(self.style, value.markup);
        }
        if fences.0.is_some() || fences.1.is_some() {
            value = self.fenced(
                value,
                fences.0.map(|c| (c, origin)),
                fences.1.map(|c| (c, origin)),
            )?;
        }
        Ok(value)
    }
    /// Joins the open list's atoms from `start` on into one box.
    fn compose(&mut self, start: usize) -> Layout {
        let mut previous = None;
        let mut index = start;
        while index < self.atoms.len() {
            let class = self.atoms[index].class;
            let mut next = index + 1;
            if class != Class::Space {
                while next < self.atoms.len() && self.atoms[next].class == Class::Space {
                    next += 1;
                }
                let binary = class == Class::Bin
                    && !matches!(
                        previous,
                        None | Some(
                            Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct
                        )
                    )
                    && !matches!(
                        self.atoms.get(next).map(|next| next.class),
                        None | Some(Class::Rel | Class::Close | Class::Punct)
                    );
                if class == Class::Bin && !binary {
                    self.atoms[index].class = Class::Ord;
                }
                previous = Some(self.atoms[index].class);
            }
            index = next;
        }
        let mut value = Layout::default();
        let markup = self.canvas.parts.len();
        self.canvas.parts.push(Part::Raw("<mrow>"));
        let mut previous = None;
        for atom in self.atoms.drain(start..) {
            if atom.class != Class::Space {
                if let Some(left) = previous
                    && let Some((gap, space)) = spacing(left, atom.class, atom.style)
                {
                    value.width += gap;
                    self.canvas.parts.push(Part::Raw(space));
                }
                previous = Some(atom.class);
            }
            self.canvas.parts.push(atom.value.markup);
            self.canvas.append(&mut value, atom.value);
        }
        value.width = value.width.max(0.0);
        self.canvas.parts.push(Part::Raw("</mrow>"));
        value.markup = nested_from(&self.canvas.parts, markup);
        value
    }
    fn math_choice(
        &mut self,
        origin: Origin,
        initial: MathContext,
        list: usize,
    ) -> Result<(), CompileError> {
        if self.depth >= MAX_MATH_NESTING {
            return Err(self.error(origin, "math nesting limit exceeded"));
        }
        let style = self.style;
        let font = self.font;
        let color = self.color;
        let mut selected_style = style;
        self.depth += 1;
        for branch in MathStyle::CHOICE_ORDER {
            self.skip_spaces();
            let open =
                self.tokens.get(self.cursor).copied().ok_or_else(|| {
                    self.error(origin, "math choice requires four braced branches")
                })?;
            if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                return Err(self.error(open.origin, "math choice branch requires an opening brace"));
            }
            self.cursor += 1;
            self.style = branch;
            self.color = color;
            let stop = Stop::Group(open.origin);
            if branch == style {
                self.font = font;
                // TeX splices these atoms into the enclosing list, so their
                // spacing classes and style declarations still apply there.
                self.sequence_atoms(stop, initial, list)?;
                selected_style = self.style;
            } else {
                self.font = None;
                let discarded = self.atoms.len();
                let parts = self.canvas.parts.len();
                self.sequence_atoms(
                    stop,
                    MathContext {
                        style: branch,
                        color,
                    },
                    discarded,
                )?;
                self.atoms.truncate(discarded);
                self.canvas.parts.truncate(parts);
            }
            self.cursor += 1;
        }
        self.depth -= 1;
        self.style = selected_style;
        self.font = font;
        self.color = color;
        Ok(())
    }

    fn sequence(&mut self, stop: Stop) -> Result<Layout, CompileError> {
        self.sequence_with_end_color(stop).map(|(value, _)| value)
    }

    fn sequence_with_end_color(
        &mut self,
        stop: Stop,
    ) -> Result<(Layout, Option<RgbColor>), CompileError> {
        let initial = MathContext {
            style: self.style,
            color: self.color,
        };
        let variant = self.variant;
        let list = self.atoms.len();
        let result = self.sequence_atoms(stop, initial, list);
        let end_color = self.color;
        self.style = initial.style;
        self.color = initial.color;
        self.variant = variant;
        result?;
        Ok((self.compose(list), end_color))
    }

    fn apply_declaration(
        &mut self,
        declaration: MathDeclaration,
        origin: Origin,
        group_floor: usize,
    ) -> Result<(), CompileError> {
        self.cursor += 1;
        match declaration {
            MathDeclaration::Color => {
                self.color = Some(self.color_argument(origin)?);
                if self.explicit_groups.len() > group_floor {
                    self.explicit_groups
                        .last_mut()
                        .expect("group presence checked")
                        .changed_paint = true;
                }
            }
            MathDeclaration::BeginGroup => self.explicit_groups.push(ExplicitGroup {
                origin,
                color: self.color,
                changed_paint: false,
            }),
            MathDeclaration::EndGroup => {
                if self.explicit_groups.len() == group_floor {
                    return Err(
                        self.error(origin, "explicit math group closes outside its math list")
                    );
                }
                self.color = self
                    .explicit_groups
                    .pop()
                    .expect("group presence checked")
                    .color;
            }
        }
        Ok(())
    }

    fn check_explicit_groups(&self, group_floor: usize) -> Result<(), CompileError> {
        if let Some(group) = self.explicit_groups.get(group_floor) {
            return Err(self.error(group.origin, "unclosed explicit math group"));
        }
        Ok(())
    }

    fn transparent_group(&self, command: Command, group_floor: usize) -> Option<MathDeclaration> {
        match command {
            Command::Declaration(MathDeclaration::BeginGroup) => Some(MathDeclaration::BeginGroup),
            Command::Declaration(MathDeclaration::EndGroup)
                if self.explicit_groups.len() > group_floor
                    && self
                        .explicit_groups
                        .last()
                        .is_some_and(|group| !group.changed_paint) =>
            {
                Some(MathDeclaration::EndGroup)
            }
            _ => None,
        }
    }

    fn adjacent_token(&mut self, group_floor: usize) -> Result<Option<TexToken>, CompileError> {
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            let Some(declaration) = self.transparent_group(self.command(token), group_floor) else {
                return Ok(Some(token));
            };
            self.apply_declaration(declaration, token.origin, group_floor)?;
        }
        Ok(None)
    }

    fn sequence_atoms(
        &mut self,
        stop: Stop,
        initial: MathContext,
        list: usize,
    ) -> Result<(), CompileError> {
        let group_floor = self.explicit_groups.len();
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            let command = self.command(token);
            let closing_group = matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup));
            let cell_separator = matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::AlignmentTab)
            ) || matches!(command, Command::RowEnd | Command::EnvironmentEnd);
            let matched = match stop {
                Stop::Eof => false,
                Stop::Group(_) => closing_group,
                Stop::Paired(_) => matches!(command, Command::Right | Command::Middle),
                Stop::Bracket(..) => self.peek_char(']'),
                Stop::Cell(_) => cell_separator,
                Stop::Substack(_) => cell_separator || closing_group,
            };
            if matched {
                return self.check_explicit_groups(group_floor);
            }
            if closing_group {
                return Err(self.error(token.origin, "unexpected closing math group"));
            }
            if token.kind == TexTokenKind::Space {
                self.cursor += 1;
                continue;
            }
            match command {
                Command::Declaration(declaration) => {
                    self.apply_declaration(declaration, token.origin, group_floor)?;
                    continue;
                }
                Command::Choice => {
                    self.cursor += 1;
                    self.math_choice(token.origin, initial, list)?;
                    continue;
                }
                Command::Style(style) => {
                    self.style = style;
                    self.cursor += 1;
                    continue;
                }
                _ => {}
            }
            let mut base = if matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::Superscript | CatCode::Subscript)
                    | TexTokenKind::Character('\'', CatCode::Other)
            ) {
                Atom::new(
                    Layout {
                        markup: Part::Raw("<mrow/>"),
                        ..Layout::default()
                    },
                    Class::Ord,
                )
            } else {
                self.atom_context(Some(group_floor))?
            };
            let mut upper: Option<Layout> = None;
            let mut lower: Option<Layout> = None;
            self.skip_spaces();
            while let Some(script) = self.tokens.get(self.cursor).copied() {
                let command = self.command(script);
                if let Some(declaration) = self.transparent_group(command, group_floor) {
                    self.apply_declaration(declaration, script.origin, group_floor)?;
                    self.skip_spaces();
                    continue;
                }
                if let Command::Limits(limits) = command {
                    if base.class != Class::Op && base.limits != Limits::Always {
                        return Err(
                            self.error(script.origin, "math limits modifier requires an operator")
                        );
                    }
                    base.limits = limits;
                    self.cursor += 1;
                    self.skip_spaces();
                    continue;
                }
                if self.peek_char('\'') {
                    if upper.is_some() {
                        return Err(self.error(script.origin, "duplicate math superscript"));
                    }
                    let mut primes = Layout::default();
                    let mut parts = vec![Part::Raw("<mrow>")];
                    let previous = self.style;
                    self.style = self.style.script();
                    while let Some(prime) = self.adjacent_token(group_floor)? {
                        if !matches!(prime.kind, TexTokenKind::Character('\'', CatCode::Other)) {
                            break;
                        }
                        self.cursor += 1;
                        let prime = self.glyph('′', prime.origin, Class::Ord)?;
                        parts.push(prime.markup);
                        self.canvas.append(&mut primes, prime);
                    }
                    self.style = previous;
                    parts.push(Part::Raw("</mrow>"));
                    primes.markup = self.nest(&parts);
                    upper = Some(primes);
                    self.skip_spaces();
                    continue;
                }
                let superscript = match script.kind {
                    TexTokenKind::Character(_, CatCode::Superscript) => true,
                    TexTokenKind::Character(_, CatCode::Subscript) => false,
                    _ => break,
                };
                self.cursor += 1;
                let slot = if superscript { &mut upper } else { &mut lower };
                if slot.is_some() {
                    return Err(self.error(script.origin, "duplicate math script"));
                }
                *slot = Some(self.argument_style(self.style.script())?);
                self.skip_spaces();
            }
            let limits = match base.limits {
                Limits::Never => false,
                Limits::Always => true,
                Limits::Display => self.style == MathStyle::Display,
                Limits::Bracket(accent::Side::Over) => lower.is_none(),
                Limits::Bracket(accent::Side::Under) => upper.is_none(),
            };
            if limits {
                base.value.markup = base.value.markup.with_fixed_limits();
            }
            base.value = self.scripts(base.value, upper, lower, limits);
            base.style = self.style;
            if self.style != initial.style {
                base.value.markup = self.styled(self.style, base.value.markup);
            }
            if self.color != initial.color
                && let Some(color) = self.color
            {
                base.value.markup = self.colored(color, base.value.markup);
            }
            self.atoms.push(base);
            if self.atoms.len() - list > 100_000 {
                return Err(self.error(token.origin, "mathematical atom limit exceeded"));
            }
        }
        self.check_explicit_groups(group_floor)?;
        match stop {
            Stop::Eof => Ok(()),
            Stop::Group(origin) => Err(self.error(origin, "unclosed mathematical group")),
            Stop::Paired(origin) => Err(self.error(origin, "left delimiter has no matching right")),
            Stop::Bracket(origin, message) => Err(self.error(origin, message)),
            Stop::Cell(origin) | Stop::Substack(origin) => {
                Err(self.error(origin, "unclosed mathematical environment"))
            }
        }
    }
}

pub(crate) fn glyph_bounds(font: &Font<'_>, id: u16) -> Option<[f32; 4]> {
    let glyph = font.glyph_data(id).ok()?;
    if glyph.is_empty() {
        return Some([0.0; 4]);
    }
    let mut bounds = [0.0; 4];
    for (i, bound) in bounds.iter_mut().enumerate() {
        *bound = f32::from(i16::from_be_bytes(
            glyph.get(2 + i * 2..4 + i * 2)?.try_into().ok()?,
        )) / f32::from(font.units_per_em());
    }
    if bounds[0] > bounds[2] || bounds[1] > bounds[3] {
        return None;
    }
    Some(bounds)
}

/// One laid-out expression, painted from the shared canvas.
pub(crate) struct Expression {
    canvas: Canvas,
    root: Layout,
}

impl Expression {
    pub fn width(&self) -> f32 {
        self.root.width
    }

    pub fn height(&self) -> f32 {
        self.root.height
    }

    pub fn depth(&self) -> f32 {
        self.root.depth
    }

    /// Pieces that share one source character have equal ranges.
    pub fn pieces(&self) -> &[MathPiece] {
        self.canvas.pieces(&self.root)
    }

    pub fn rules(&self) -> &[MathRule] {
        self.canvas.rules(&self.root)
    }

    pub fn first_origin(&self) -> Option<Origin> {
        self.canvas.runs(&self.root).first().map(|run| run.origin)
    }

    /// Writes the document element around the semantic markup and its source.
    pub fn mathml(&self, display: bool, escaped_source: &str) -> String {
        let mut output =
            Text::with_capacity(256 + 2 * escaped_source.len() + 12 * self.canvas.parts.len());
        output.push_str(if display {
            "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"block\"><semantics>"
        } else {
            "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"inline\"><semantics>"
        });
        self.root.markup.write(&self.canvas.parts, &mut output);
        output.push_str("<annotation encoding=\"application/x-tex\">");
        output.push_str(escaped_source);
        output.push_str("</annotation></semantics></math>");
        output.finish()
    }

    fn into_box(self) -> MathBox {
        let runs = self.canvas.runs(&self.root);
        let mut text = String::with_capacity(runs.len() * 2);
        let mut sources = Vec::with_capacity(runs.len());
        for run in runs {
            let start = text.len();
            text.push(run.character);
            text.extend(run.second);
            sources.push(SourceRun {
                output: Span {
                    start,
                    end: text.len(),
                },
                origin: run.origin,
                linear: false,
            });
        }
        let first_run = self.canvas.first_run(&self.root);
        let mut pieces = self.canvas.pieces(&self.root).to_vec();
        for piece in &mut pieces {
            piece.range = sources[piece.range.start - first_run].output;
        }
        MathBox {
            text,
            sources,
            pieces,
            rules: self.canvas.rules(&self.root).to_vec(),
            width: self.root.width,
            height: self.root.height,
            depth: self.root.depth,
        }
    }
}

pub(crate) fn parse(
    tokens: &[TexToken],
    map: &SourceMap,
    font: &Font<'_>,
    has_explicit_groups: bool,
) -> Result<MathBox, CompileError> {
    parse_with_display(tokens, map, font, false, has_explicit_groups)
}
pub(crate) fn parse_with_display(
    tokens: &[TexToken],
    map: &SourceMap,
    font: &Font<'_>,
    display: bool,
    has_explicit_groups: bool,
) -> Result<MathBox, CompileError> {
    lay_out(tokens, map, font, display, has_explicit_groups).map(Expression::into_box)
}
pub(crate) fn lay_out(
    tokens: &[TexToken],
    map: &SourceMap,
    font: &Font<'_>,
    display: bool,
    has_explicit_groups: bool,
) -> Result<Expression, CompileError> {
    let normalized = has_explicit_groups.then(|| omit_inert_groups(tokens, map));
    let tokens = normalized.as_deref().unwrap_or(tokens);
    let math = font.math().map_err(|error| {
        let origin = tokens
            .first()
            .map_or_else(|| map.main_origin(), |token| token.origin);
        map.error(origin, error.to_string())
    })?;
    let axis = math.map_or(0.25, |math| {
        f32::from(math.constants().get(MathConstant::AxisHeight)) / f32::from(font.units_per_em())
    });
    let mut parser = Parser {
        tokens,
        cursor: 0,
        depth: 0,
        map,
        font: Some(font),
        math,
        axis,
        remaining_stretch_parts: MAX_STRETCH_PARTS,
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        variant: Variant::Normal,
        color: None,
        explicit_groups: Vec::new(),
        cff_bounds: BTreeMap::new(),
        cff_points: 0,
        canvas: Canvas::with_capacity(tokens.len()),
        atoms: Vec::with_capacity(tokens.len().min(64)),
    };
    let mut value = parser.sequence(Stop::Eof)?;
    if value.is_blank()
        && (value.width > 0.0 || value.height > 0.0 || value.depth > 0.0)
        && let Some(token) = tokens.first()
    {
        // Keep a real output range for invisible struts or rule-only boxes in
        // article layout. An empty range cannot carry positioned PDF geometry.
        parser.run(&mut value, '\u{a0}', token.origin);
    }
    if !value.width.is_finite()
        || !value.height.is_finite()
        || !value.depth.is_finite()
        || value.width > 100_000.0
        || value.height + value.depth > 100_000.0
    {
        return Err(tokens.last().map_or_else(
            || map.error(map.main_origin(), "mathematical geometry limit exceeded"),
            |token| map.error(token.origin, "mathematical geometry limit exceeded"),
        ));
    }
    Ok(Expression {
        canvas: parser.canvas,
        root: value,
    })
}
