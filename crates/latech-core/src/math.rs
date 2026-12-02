//! Native mathematical layout and semantic MathML from executed TeX tokens.
//! Geometry is shared by PDF and SVG; this is a bounded compatibility profile,
//! not an implementation of arbitrary LaTeX packages or OpenType MATH layout.
use crate::article_parse::push_run;
use crate::{
    CatCode, CompileError, Font, FontOutlineFormat, Origin, SourceMap, SourceRun, Span, TexToken,
    TexTokenKind,
};
use std::{cell::RefCell, collections::BTreeMap};

// Recursive boxes are deliberately capped below the Windows debug executable's
// small default stack, as well as the browser/WASM call stack.
const MAX_MATH_NESTING: usize = 32;

#[derive(Debug, Clone)]
pub(crate) struct MathPiece {
    pub range: Span,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub italic: bool,
    pub bold: bool,
    pub x_scale: f32,
    pub y_scale: f32,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct MathRule {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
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
    pub mathml: String,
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
    fn place(&mut self, other: MathBox, x: f32, y: f32) {
        let offset = self.text.len();
        self.text.push_str(&other.text);
        for mut source in other.sources {
            source.output.start += offset;
            source.output.end += offset;
            push_run(&mut self.sources, source);
        }
        for mut piece in other.pieces {
            piece.range.start += offset;
            piece.range.end += offset;
            piece.x += x;
            piece.y += y;
            self.pieces.push(piece);
        }
        for mut rule in other.rules {
            rule.x += x;
            rule.y += y;
            self.rules.push(rule);
        }
        self.height = self.height.max(y + other.height);
        self.depth = self.depth.max(other.depth - y);
    }
    fn append(&mut self, other: MathBox) {
        self.mathml.push_str(&other.mathml);
        let width = other.width;
        self.place(other, self.width, 0.0);
        self.width += width;
    }
    fn stretch(mut self, x: f32, y: f32) -> Self {
        self.width *= x;
        self.height *= y;
        self.depth *= y;
        for piece in &mut self.pieces {
            piece.x *= x;
            piece.y *= y;
            piece.x_scale *= x;
            piece.y_scale *= y;
        }
        for rule in &mut self.rules {
            rule.x *= x;
            rule.y *= y;
            rule.width *= x;
            rule.height *= y;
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
}
struct Atom {
    value: MathBox,
    class: Class,
    limits: Limits,
    style: MathStyle,
}
impl Atom {
    fn new(value: MathBox, class: Class) -> Self {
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

    fn mathml(self, body: &str) -> String {
        let display = self == Self::Display;
        let level = match self {
            Self::Display | Self::Text => 0,
            Self::Script => 1,
            Self::ScriptScript => 2,
        };
        format!("<mstyle displaystyle=\"{display}\" scriptlevel=\"{level}\">{body}</mstyle>")
    }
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
    "hat",
    "widehat",
    "tilde",
    "widetilde",
    "bar",
    "vec",
    "dot",
    "ddot",
    "dddot",
    "ddddot",
    "breve",
    "check",
    "acute",
    "grave",
    "overline",
    "underline",
    "overrightarrow",
    "overleftarrow",
    "overleftrightarrow",
    "underrightarrow",
    "underleftarrow",
    "underleftrightarrow",
    "overbrace",
    "underbrace",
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
}

pub(crate) fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        escaped.push_str(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&apos;",
            _ => {
                escaped.push(c);
                continue;
            }
        });
    }
    escaped
}

fn class(c: char) -> Class {
    match c {
        '+' | '−' | '-' | '*' | '×' | '÷' | '±' | '∓' | '⋅' | '∪' | '∩' => Class::Bin,
        '=' | '<' | '>' | ':' | '≤' | '≥' | '≠' | '≈' | '∈' | '∉' | '→' | '↔' => {
            Class::Rel
        }
        '(' | '[' | '{' | '⟨' | '⌊' | '⌈' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌋' | '⌉' => Class::Close,
        ',' | ';' => Class::Punct,
        '∑' | '∏' | '∐' | '∫' | '∬' | '∭' | '∮' | '∯' | '∰' | '⋂' | '⋃' | '⋀' | '⋁' | '⨁' | '⨂'
        | '⨀' | '⨄' | '⨆' => Class::Op,
        _ => SYMBOLS
            .iter()
            .find(|entry| entry.1 == c)
            .map_or(Class::Ord, |entry| entry.2),
    }
}
fn spacing(left: Class, right: Class, style: MathStyle) -> f32 {
    use Class::*;
    if left == Space || right == Space {
        return 0.0;
    }
    let thin = 1.0 / 6.0;
    let script = matches!(style, MathStyle::Script | MathStyle::ScriptScript);
    let amount = match (left, right) {
        (Ord | Close | Inner, Op) | (Op, Ord | Op | Inner) => thin,
        (Ord | Op | Close | Inner, Bin) | (Bin, Ord | Op | Open | Inner) if !script => 2.0 / 9.0,
        (Ord | Op | Close | Inner, Rel) | (Rel, Ord | Op | Open | Inner) if !script => 5.0 / 18.0,
        (Punct, Ord | Op | Rel | Open | Close | Punct | Inner) if !script => thin,
        (Ord | Close, Inner) | (Inner, Ord | Open | Punct | Inner) if !script => thin,
        _ => 0.0,
    };
    amount * style.em()
}

#[derive(Clone, Copy)]
enum Stop {
    Eof,
    Group(Origin),
    Paired(Origin),
    Bracket(Origin),
    Cell(Origin),
    Substack(Origin),
}
struct Parser<'a, 'f> {
    tokens: &'a [TexToken],
    cursor: usize,
    depth: usize,
    map: &'a SourceMap,
    // Unselected choices still parse, without looking up glyphs.
    font: Option<&'f Font<'f>>,
    style: MathStyle,
    variant: Variant,
    // CFF has no glyf header bounds. Cache only its decoded ink bounds for this
    // expression, with the same aggregate point budget as the visual renderers.
    cff_bounds: RefCell<(BTreeMap<u16, [f32; 4]>, usize)>,
}
impl Parser<'_, '_> {
    fn error(&self, origin: Origin, message: impl Into<String>) -> CompileError {
        self.map.error(origin, message)
    }
    fn name(&self, token: TexToken) -> Option<&str> {
        match token.kind {
            TexTokenKind::Control(id) => self.map.names.get(id as usize).map(String::as_str),
            _ => None,
        }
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
        &self,
        font: &Font<'_>,
        id: u16,
        origin: Origin,
    ) -> Result<[f32; 4], CompileError> {
        if font.outline_format() == FontOutlineFormat::TrueType {
            return glyph_bounds(font, id)
                .ok_or_else(|| self.error(origin, "invalid TrueType mathematical glyph bounds"));
        }
        let mut cache = self.cff_bounds.borrow_mut();
        if let Some(bounds) = cache.0.get(&id) {
            return Ok(*bounds);
        }
        let outline = font.outline(id).map_err(|message| {
            self.error(origin, format!("CFF mathematical glyph outline: {message}"))
        })?;
        let points = cache.1 + outline.point_count();
        if points > 2 * 1024 * 1024 {
            return Err(self.error(origin, "math CFF bounds outline point limit exceeded"));
        }
        let units = f32::from(font.units_per_em());
        let bounds = if outline.is_empty() {
            [0.0; 4]
        } else {
            outline
                .ink_bounds()
                .ok_or_else(|| self.error(origin, "invalid CFF mathematical glyph bounds"))?
                .map(|value| value / units)
        };
        cache.0.insert(id, bounds);
        cache.1 = points;
        Ok(bounds)
    }
    fn glyph(&self, raw: char, origin: Origin, atom_class: Class) -> Result<MathBox, CompileError> {
        let Some(font) = self.font else {
            return Ok(MathBox::default());
        };
        if raw.is_control() || matches!(raw as u32, 0x300..=0x36f | 0x590..=0x8ff) {
            return Err(self.error(
                origin,
                "mathematical text requires unsupported normalization/shaping",
            ));
        }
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
        let bounds = self.glyph_bounds(font, glyph.id, origin)?;
        let em = self.style.em();
        let text = c.to_string();
        let range = Span {
            start: 0,
            end: text.len(),
        };
        let italic = match self.variant {
            Variant::Italic | Variant::BoldItalic => raw.is_alphabetic(),
            Variant::Normal => {
                raw.is_alphabetic()
                    && !matches!(
                        raw,
                        'Γ' | 'Δ' | 'Θ' | 'Λ' | 'Ξ' | 'Π' | 'Σ' | 'Υ' | 'Φ' | 'Ψ' | 'Ω'
                    )
                    && atom_class == Class::Ord
            }
            _ => false,
        };
        let tag = if raw.is_ascii_digit() {
            "mn"
        } else if raw.is_alphabetic() && atom_class == Class::Ord {
            "mi"
        } else {
            "mo"
        };
        let variant = if self.variant != Variant::Normal {
            format!(" mathvariant=\"{}\"", self.variant.name())
        } else if tag == "mi" && !italic {
            " mathvariant=\"normal\"".into()
        } else {
            String::new()
        };
        let attrs = if tag == "mo" {
            " lspace=\"0em\" rspace=\"0em\""
        } else {
            ""
        };
        Ok(MathBox {
            text,
            sources: vec![SourceRun {
                output: range,
                origin,
                linear: false,
            }],
            pieces: vec![MathPiece {
                range,
                x: 0.0,
                y: 0.0,
                size: em,
                italic,
                bold: matches!(self.variant, Variant::Bold | Variant::BoldItalic),
                x_scale: 1.0,
                y_scale: 1.0,
            }],
            width: f32::from(glyph.advance) / f32::from(font.units_per_em()) * em,
            height: bounds[3].max(0.0) * em,
            depth: (-bounds[1]).max(0.0) * em,
            mathml: format!(
                "<{tag}{variant}{attrs}>{}</{tag}>",
                escape_xml(&raw.to_string())
            ),
            ..MathBox::default()
        })
    }
    fn constructed(
        &self,
        c: char,
        origin: Origin,
        atom_class: Class,
    ) -> Result<Option<MathBox>, CompileError> {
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
            self.glyph(base, origin, atom_class)?.stretch(
                stretch,
                if matches!(c, '⋄' | '◯') {
                    stretch
                } else {
                    1.0
                },
            )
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
                    let mut value = self.space(width, origin);
                    value.text = marker.to_string();
                    value.sources[0].output.end = 1;
                    value.height = height;
                    value.depth = depth;
                    let left = matches!(c, '⌈' | '⌊' | '⊓' | '⊔' | '⊏');
                    let right = matches!(c, '⌉' | '⌋' | '⊓' | '⊔' | '⊐');
                    let upper = matches!(c, '⌈' | '⌉' | '⊓' | '⊏' | '⊐');
                    let lower = matches!(c, '⌊' | '⌋' | '⊔' | '⊏' | '⊐');
                    if left {
                        value.rules.push(MathRule {
                            x: 0.0,
                            y: -depth,
                            width: thickness,
                            height: height + depth,
                        });
                    }
                    if right {
                        value.rules.push(MathRule {
                            x: width - thickness,
                            y: -depth,
                            width: thickness,
                            height: height + depth,
                        });
                    }
                    if upper {
                        value.rules.push(MathRule {
                            x: 0.0,
                            y: height - thickness,
                            width,
                            height: thickness,
                        });
                    }
                    if lower {
                        value.rules.push(MathRule {
                            x: 0.0,
                            y: -depth,
                            width,
                            height: thickness,
                        });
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
                    let mut value = MathBox {
                        width,
                        ..MathBox::default()
                    };
                    value.place(body, 0.0, 0.0);
                    value.rules.push(MathRule {
                        x: width * 0.07,
                        y,
                        width: width * 0.86,
                        height: em * 0.035,
                    });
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
                    let mark = self
                        .glyph(if c == '≜' { '△' } else { '∙' }, origin, Class::Ord)?
                        .scaled(if c == '≜' { 0.42 } else { 0.5 });
                    let width = body.width.max(mark.width);
                    let bx = (width - body.width) / 2.0;
                    let x = (width - mark.width) / 2.0;
                    let y = body.height + em * 0.06 + mark.depth;
                    let mut value = MathBox {
                        width,
                        ..MathBox::default()
                    };
                    if c == '≑' {
                        let below = mark.clone();
                        let below_y = -body.depth - em * 0.1 - below.height;
                        value.place(below, x, below_y);
                    }
                    value.place(body, bx, 0.0);
                    value.place(mark, x, y);
                    value
                }
                '≲' | '≳' | '⪅' | '⪆' => {
                    let body = self
                        .glyph(
                            if matches!(c, '≲' | '⪅') { '<' } else { '>' },
                            origin,
                            Class::Rel,
                        )?
                        .scaled(0.9);
                    let lower = self
                        .glyph(
                            if matches!(c, '⪅' | '⪆') {
                                '≈'
                            } else {
                                '∼'
                            },
                            origin,
                            Class::Rel,
                        )?
                        .scaled(0.9);
                    let width = body.width.max(lower.width);
                    let bx = (width - body.width) / 2.0;
                    let lx = (width - lower.width) / 2.0;
                    let ly = -body.depth - em * 0.07 - lower.height;
                    let mut value = MathBox {
                        width,
                        ..MathBox::default()
                    };
                    value.place(body, bx, em * 0.1);
                    value.place(lower, lx, ly + em * 0.1);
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
                    let mark = self
                        .glyph(
                            match c {
                                '⊙' => '∙',
                                '⊎' => '+',
                                _ => '○',
                            },
                            origin,
                            Class::Ord,
                        )?
                        .scaled(if matches!(c, '∯' | '∰') {
                            0.48
                        } else {
                            0.42
                        });
                    let width = body.width.max(mark.width);
                    let x = (width - mark.width) / 2.0;
                    let y = em * 0.25 - (mark.height - mark.depth) / 2.0;
                    let mut value = MathBox {
                        width,
                        ..MathBox::default()
                    };
                    value.place(body, 0.0, 0.0);
                    value.place(mark, x, y);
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
                    let mut value = self.space(width, origin);
                    value.text = "|=".into();
                    value.sources[0].output.end = 2;
                    value.height = em * 0.65;
                    value.depth = em * 0.15;
                    for i in 0..count {
                        value.rules.push(MathRule {
                            x: em * 0.1 * i as f32,
                            y: -value.depth,
                            width: em * 0.04,
                            height: value.height + value.depth,
                        });
                    }
                    for i in 0..if c == '⊨' { 2 } else { 1 } {
                        value.rules.push(MathRule {
                            x: em * 0.1 * (count - 1) as f32,
                            y: em * (0.2 + i as f32 * 0.14),
                            width: width - em * 0.1 * (count - 1) as f32,
                            height: em * 0.04,
                        });
                    }
                    value
                }
                '≇' | '⊈' | '⊉' => {
                    let mut value = self.glyph(
                        match c {
                            '≇' => '≅',
                            '⊈' => '⊆',
                            _ => '⊇',
                        },
                        origin,
                        Class::Rel,
                    )?;
                    let width = value.width;
                    let bottom = -value.depth - em * 0.03;
                    let height = value.height + value.depth + em * 0.06;
                    self.slash_rule(&mut value, width * 0.25, bottom, width * 0.5, height);
                    value
                }
                '⇉' | '⇇' | '⇄' | '⇆' => {
                    let top = self
                        .glyph(
                            if matches!(c, '⇇' | '⇆') {
                                '←'
                            } else {
                                '→'
                            },
                            origin,
                            Class::Rel,
                        )?
                        .scaled(0.85);
                    let bottom = self
                        .glyph(
                            if matches!(c, '⇇' | '⇄') {
                                '←'
                            } else {
                                '→'
                            },
                            origin,
                            Class::Rel,
                        )?
                        .scaled(0.85);
                    let width = top.width.max(bottom.width);
                    let mut value = MathBox {
                        width,
                        ..MathBox::default()
                    };
                    value.place(top, 0.0, em * 0.14);
                    value.place(bottom, 0.0, -em * 0.14);
                    value
                }
                '⋱' | '⋰' => {
                    let mut value = MathBox {
                        width: em * 0.8,
                        ..MathBox::default()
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
                        value.place(dot, x, y);
                    }
                    value
                }
                _ => return Ok(None),
            }
        };
        value.mathml = format!(
            "<mo lspace=\"0em\" rspace=\"0em\">{}</mo>",
            escape_xml(&c.to_string())
        );
        Ok(Some(value))
    }
    fn slash_rule(&self, value: &mut MathBox, x: f32, y: f32, width: f32, height: f32) {
        let steps = 64;
        let thickness = self.style.em() * 0.035;
        for i in 0..steps {
            value.rules.push(MathRule {
                x: x + width * i as f32 / steps as f32,
                y: y + height * i as f32 / steps as f32,
                width: width / steps as f32 + thickness,
                height: height / steps as f32 + thickness,
            });
        }
        value.height = value.height.max(y + height + thickness);
        value.depth = value.depth.max(-y);
    }
    fn symbol(&self, c: char, origin: Origin, atom_class: Class) -> Result<Atom, CompileError> {
        let c = if c == '-' { '−' } else { c };
        let mut value = self.glyph(c, origin, atom_class)?;
        if atom_class == Class::Op {
            let integral = matches!(c, '∫' | '∬' | '∭' | '∮' | '∯' | '∰');
            value.mathml = format!(
                "<mo largeop=\"true\" movablelimits=\"{}\" lspace=\"0em\" rspace=\"0em\">{}</mo>",
                !integral,
                escape_xml(&c.to_string())
            );
            if self.style == MathStyle::Display {
                value = value.scaled(if integral { 1.65 } else { 1.4 });
            }
            // Center operators on the math axis, using actual glyph bounds.
            let shift = self.style.em() * 0.25 - (value.height - value.depth) / 2.0;
            let width = value.width;
            let mathml = value.mathml.clone();
            let mut centered = MathBox {
                width,
                mathml,
                ..MathBox::default()
            };
            centered.place(value, 0.0, shift);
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
        self.atom_context(false)
    }
    fn atom_context(&mut self, collect_number: bool) -> Result<Atom, CompileError> {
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
        let result = self.atom_inner(collect_number);
        self.style = style;
        self.variant = variant;
        self.depth -= 1;
        result
    }
    fn argument(&mut self) -> Result<MathBox, CompileError> {
        Ok(self.atom()?.value)
    }
    fn argument_style(&mut self, style: MathStyle) -> Result<MathBox, CompileError> {
        let previous = self.style;
        self.style = style;
        let result = self.argument();
        self.style = previous;
        result
    }
    fn atom_inner(&mut self, collect_number: bool) -> Result<Atom, CompileError> {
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
                if collect_number && (c.is_ascii_digit()
                    || (c == '.' && self.tokens.get(self.cursor).is_some_and(|t| matches!(t.kind, TexTokenKind::Character(d, CatCode::Other) if d.is_ascii_digit())))
                ) {
                    let mut value = self.glyph(c, token.origin, Class::Ord)?;
                    let mut digits = c.to_string();
                    let mut dot = c == '.';
                    while let Some(next) = self.tokens.get(self.cursor).copied() {
                        let TexTokenKind::Character(d, CatCode::Other) = next.kind else { break; };
                        if !d.is_ascii_digit() && (d != '.' || dot) { break; }
                        if d == '.' { dot = true; }
                        self.cursor += 1;
                        value.append(self.glyph(d, next.origin, Class::Ord)?);
                        digits.push(d);
                    }
                    value.mathml = format!("<mn>{digits}</mn>");
                    Ok(Atom::new(value, Class::Ord))
                } else {
                    self.symbol(c, token.origin, class(c))
                }
            }
            TexTokenKind::Control(_) => {
                let name = self.name(token).unwrap_or("").to_owned();
                if let Some(&(_, c, atom_class)) = SYMBOLS.iter().find(|entry| entry.0 == name) {
                    let mut atom = self.symbol(c, token.origin, atom_class)?;
                    if name == "intop" {
                        atom.limits = Limits::Display;
                    }
                    if name == "smallint" && self.style == MathStyle::Display {
                        atom.value = atom.value.scaled(1.0 / 1.65);
                    }
                    return Ok(atom);
                }
                if let Some(&(_, text, limits)) = OPERATORS.iter().find(|entry| entry.0 == name) {
                    return self.operator(text, token.origin, limits);
                }
                match name.as_str() {
                    "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                        self.fraction(&name, token.origin)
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
                        self.big_delimiter(&name, token.origin)
                    }
                    "text" | "mbox" => Ok(Atom::new(self.text_argument(token.origin)?, Class::Ord)),
                    "operatorname" => {
                        self.skip_spaces();
                        let starred = self.peek_char('*');
                        if starred {
                            self.cursor += 1;
                        }
                        let mut value = self.text_argument(token.origin)?;
                        value.mathml = format!(
                            "<mo form=\"prefix\" movablelimits=\"{}\" lspace=\"0em\" rspace=\"0em\">{}</mo>",
                            starred,
                            escape_xml(&value.text.replace('\u{a0}', " "))
                        );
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
                        self.variant = match name.as_str() {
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
                            body.mathml = format!(
                                "<mstyle mathvariant=\"{}\">{}</mstyle>",
                                self.variant.name(),
                                body.mathml
                            );
                        }
                        Ok(Atom::new(body, Class::Ord))
                    }
                    "hat"
                    | "widehat"
                    | "tilde"
                    | "widetilde"
                    | "bar"
                    | "vec"
                    | "dot"
                    | "ddot"
                    | "dddot"
                    | "ddddot"
                    | "breve"
                    | "check"
                    | "acute"
                    | "grave"
                    | "overline"
                    | "underline"
                    | "overrightarrow"
                    | "overleftarrow"
                    | "overleftrightarrow"
                    | "underrightarrow"
                    | "underleftarrow"
                    | "underleftrightarrow"
                    | "overbrace"
                    | "underbrace" => self.accent(&name, token.origin),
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
                        value.mathml = format!("<mphantom>{}</mphantom>", value.mathml);
                        value.pieces.clear();
                        value.rules.clear();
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
                        atom.class = match name.as_str() {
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
                        let width = match name.as_str() {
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
                        if name == "mskip" && (self.word_ahead("plus") || self.word_ahead("minus")) { return Err(self.error(token.origin, "stretchable mathematical glue is unsupported")); }
                        Ok(Atom::new(self.space(width, token.origin), Class::Space))
                    }
                    "limits" | "nolimits" | "displaylimits" => Err(self.error(token.origin, "math limits modifier requires an operator")),
                    _ => Err(self.error(
                        token.origin,
                        format!("unsupported mathematical command \\{name}"),
                    )),
                }
            }
            _ => Err(self.error(token.origin, "expected a mathematical atom")),
        }
    }
    fn space(&self, width: f32, origin: Origin) -> MathBox {
        MathBox {
            text: "\u{a0}".into(),
            sources: vec![SourceRun {
                output: Span { start: 0, end: 2 },
                origin,
                linear: false,
            }],
            width,
            mathml: format!("<mspace width=\"{width:.5}em\"/>"),
            ..MathBox::default()
        }
    }
    fn operator(&self, text: &str, origin: Origin, limits: bool) -> Result<Atom, CompileError> {
        let mut value = MathBox::default();
        for c in text.chars() {
            if c == ' ' {
                value.append(self.space(self.style.em() / 6.0, origin));
            } else {
                let mut glyph = self.glyph(c, origin, Class::Op)?;
                if let Some(piece) = glyph.pieces.first_mut() {
                    piece.italic = false;
                }
                value.append(glyph);
            }
        }
        value.mathml = format!(
            "<mo form=\"prefix\" movablelimits=\"{limits}\" lspace=\"0em\" rspace=\"0em\">{}</mo>",
            escape_xml(text)
        );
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
        value.mathml = format!(
            "<mpadded{}{}>{}</mpadded>",
            if height { " height=\"0em\"" } else { "" },
            if depth { " depth=\"0em\"" } else { "" },
            value.mathml,
        );
        Ok(Atom::new(value, Class::Ord))
    }
    fn fraction(&mut self, name: &str, origin: Origin) -> Result<Atom, CompileError> {
        self.skip_spaces();
        if name == "cfrac" && self.peek_char('[') {
            return Err(self.error(
                origin,
                "continued-fraction optional alignment is unsupported",
            ));
        }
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
        let mathml = format!(
            "<mfrac{}>{}{}</mfrac>",
            if binomial { " linethickness=\"0\"" } else { "" },
            numerator.mathml,
            denominator.mathml
        );
        let mut value = MathBox {
            width,
            mathml,
            ..MathBox::default()
        };
        let axis = em * 0.25;
        let gap = em * if display { 0.16 } else { 0.1 };
        let ny = axis + gap + numerator.depth;
        let dy = axis - gap - denominator.height;
        let nx = (width - numerator.width) / 2.0;
        let dx = (width - denominator.width) / 2.0;
        value.place(numerator, nx, ny);
        value.place(denominator, dx, dy);
        if !binomial {
            value.rules.push(MathRule {
                x: em * 0.03,
                y: axis - em * 0.0175,
                width: width - em * 0.06,
                height: em * 0.035,
            });
        }
        if binomial {
            value = self.fenced(value, Some(('(', origin)), Some((')', origin)))?;
        }
        if name != "frac" && name != "binom" {
            value.mathml = self.style.mathml(&value.mathml);
        }
        Ok(Atom::new(value, Class::Inner))
    }
    fn radical(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        self.skip_spaces();
        let index = if self.peek_char('[') {
            self.cursor += 1;
            let previous = self.style;
            self.style = MathStyle::ScriptScript;
            let result = self.sequence(Stop::Bracket(origin));
            self.style = previous;
            let index = result?;
            self.cursor += 1;
            Some(index)
        } else {
            None
        };
        let body = self.argument()?;
        let em = self.style.em();
        let mut root = self.glyph('√', origin, Class::Ord)?;
        if let Some(piece) = root.pieces.first_mut() {
            piece.italic = false;
        }
        let bar_y = body.height + em * 0.09;
        let bottom = -body.depth - em * 0.03;
        let root_extent = (root.height + root.depth).max(em * 0.1);
        root = root.stretch(1.0, ((bar_y - bottom) / root_extent).max(1.0));
        let root_shift = bar_y - root.height;
        let index_width = index
            .as_ref()
            .map_or(0.0, |v| (v.width - root.width * 0.55).max(0.0));
        let root_width = root.width;
        let width = index_width + root_width + body.width + em * 0.08;
        let mathml = index.as_ref().map_or_else(
            || format!("<msqrt>{}</msqrt>", body.mathml),
            |index| format!("<mroot>{}{}</mroot>", body.mathml, index.mathml),
        );
        let mut result = MathBox {
            width,
            mathml,
            ..MathBox::default()
        };
        if let Some(index) = index {
            let x = (index_width + root_width * 0.56 - index.width).max(0.0);
            let y = bar_y * 0.55 + index.depth;
            result.place(index, x, y);
        }
        result.place(root, index_width, root_shift);
        result.place(body, index_width + root_width, 0.0);
        result.rules.push(MathRule {
            x: index_width + root_width * 0.82,
            y: bar_y - em * 0.0175,
            width: width - index_width - root_width * 0.82,
            height: em * 0.035,
        });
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
                SYMBOLS
                    .iter()
                    .find(|entry| {
                        entry.0 == name
                            && (matches!(entry.2, Class::Open | Class::Close)
                                || matches!(
                                    entry.1,
                                    '|' | '‖' | '\\' | '↑' | '↓' | '↕' | '⇑' | '⇓' | '⇕'
                                ))
                    })
                    .map(|entry| entry.1)
                    .ok_or_else(|| {
                        self.error(
                            token.origin,
                            format!("unsupported mathematical delimiter \\{name}"),
                        )
                    })?
            }
            _ => return Err(self.error(token.origin, "expected a mathematical delimiter")),
        };
        Ok(Some((c, token.origin)))
    }
    fn delimiter_box(
        &self,
        delimiter: Option<(char, Origin)>,
        height: f32,
        depth: f32,
    ) -> Result<MathBox, CompileError> {
        let Some((c, origin)) = delimiter else {
            return Ok(MathBox::default());
        };
        let mut value = self.glyph(c, origin, class(c))?;
        let axis = self.style.em() * 0.25;
        let extent =
            ((height - axis).max(depth + axis) * 2.0 + self.style.em() * 0.12).max(self.style.em());
        let old_extent = (value.height + value.depth).max(0.1);
        value = value.stretch(1.0, (extent / old_extent).max(1.0));
        let y = axis - (value.height - value.depth) / 2.0;
        let width = value.width;
        let mathml = format!(
            "<mo fence=\"true\" stretchy=\"true\" symmetric=\"true\" lspace=\"0em\" rspace=\"0em\">{}</mo>",
            escape_xml(&c.to_string())
        );
        let mut result = MathBox {
            width,
            mathml,
            ..MathBox::default()
        };
        result.place(value, 0.0, y);
        Ok(result)
    }
    fn fenced(
        &self,
        body: MathBox,
        left: Option<(char, Origin)>,
        right: Option<(char, Origin)>,
    ) -> Result<MathBox, CompileError> {
        let mut value = self.delimiter_box(left, body.height, body.depth)?;
        let closing = self.delimiter_box(right, body.height, body.depth)?;
        value.append(body);
        value.append(closing);
        value.mathml = format!("<mrow>{}</mrow>", value.mathml);
        Ok(value)
    }
    fn paired(&mut self, origin: Origin) -> Result<Atom, CompileError> {
        let left = self.delimiter(origin)?;
        let mut segments = Vec::new();
        let mut middles = Vec::new();
        let right;
        loop {
            segments.push(self.sequence(Stop::Paired(origin))?);
            let token = self
                .tokens
                .get(self.cursor)
                .copied()
                .ok_or_else(|| self.error(origin, "left delimiter has no matching right"))?;
            self.cursor += 1;
            let delimiter = self.delimiter(token.origin)?;
            if self.name(token) == Some("right") {
                right = delimiter;
                break;
            }
            middles.push(delimiter);
        }
        let height = segments.iter().map(|v| v.height).fold(0.0, f32::max);
        let depth = segments.iter().map(|v| v.depth).fold(0.0, f32::max);
        let mut value = self.delimiter_box(left, height, depth)?;
        for (i, segment) in segments.into_iter().enumerate() {
            if i > 0 {
                value.width += self.style.em() * 0.16;
                value.append(self.delimiter_box(middles[i - 1], height, depth)?);
                value.width += self.style.em() * 0.16;
            }
            value.append(segment);
        }
        value.append(self.delimiter_box(right, height, depth)?);
        value.mathml = format!("<mrow>{}</mrow>", value.mathml);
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
        let value = self.delimiter_box(
            delimiter,
            em * (factor / 2.0 + 0.25),
            em * (factor / 2.0 - 0.25),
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
    fn accent(&mut self, name: &str, origin: Origin) -> Result<Atom, CompileError> {
        let brace = matches!(name, "overbrace" | "underbrace");
        let body_style = if brace {
            MathStyle::Display
        } else {
            self.style
        };
        let mut body = self.argument_style(body_style)?;
        if body_style != self.style {
            body.mathml = body_style.mathml(&body.mathml);
        }
        let em = body_style.em();
        let under = name.starts_with("under");
        let line = matches!(name, "overline" | "underline" | "bar");
        let wide = name.starts_with("wide") || name.contains("arrow");
        let c = match name {
            "hat" | "widehat" => 'ˆ',
            "tilde" | "widetilde" => '˜',
            "vec" | "overrightarrow" | "underrightarrow" => '→',
            "overleftarrow" | "underleftarrow" => '←',
            "overleftrightarrow" | "underleftrightarrow" => '↔',
            "dot" | "ddot" | "dddot" | "ddddot" => '˙',
            "breve" => '˘',
            "check" => 'ˇ',
            "acute" => '´',
            "grave" => '`',
            "overbrace" => '⏞',
            "underbrace" => '⏟',
            _ => '¯',
        };
        let mut accent = MathBox::default();
        if brace {
            accent = Self::brace(body.width.max(em * 0.4), em, under, origin);
        } else if !line && let Some(font) = self.font {
            let count = match name {
                "ddot" => 2,
                "dddot" => 3,
                "ddddot" => 4,
                _ => 1,
            };
            for _ in 0..count {
                accent.append(self.glyph(c, origin, Class::Ord)?);
            }
            for piece in &mut accent.pieces {
                piece.italic = false;
            }
            let id = font.glyph(c).expect("accent glyph validated").id;
            let bottom = self.glyph_bounds(font, id, origin)?[1] * em;
            // Accent glyphs sit high on their own baseline. Normalize their
            // ink bottom before stacking them, otherwise dots/hats float far
            // above the expression despite its correct box dimensions.
            for piece in &mut accent.pieces {
                piece.y -= bottom;
            }
            accent.height = (accent.height - bottom).max(0.0);
            accent.depth = 0.0;
            if wide && accent.width > 0.0 {
                let horizontal = (body.width / accent.width).max(1.0);
                accent = accent.stretch(horizontal, 1.0);
            }
        }
        let width = body.width.max(accent.width);
        let body_x = (width - body.width) / 2.0;
        let accent_x = (width - accent.width) / 2.0;
        let accent_y = if under {
            -body.depth - em * 0.09 - accent.height
        } else {
            body.height + em * 0.08 + accent.depth
        };
        let mark = if line {
            "¯".into()
        } else {
            std::iter::repeat_n(
                c,
                match name {
                    "ddot" => 2,
                    "dddot" => 3,
                    "ddddot" => 4,
                    _ => 1,
                },
            )
            .collect::<String>()
        };
        let tag = if under { "munder" } else { "mover" };
        let mathml = format!(
            "<{tag} {}=\"true\">{}<mo stretchy=\"{}\">{}</mo></{tag}>",
            if under { "accentunder" } else { "accent" },
            body.mathml,
            line || wide || brace,
            escape_xml(&mark)
        );
        let mut value = MathBox {
            width,
            mathml,
            ..MathBox::default()
        };
        value.place(body, body_x, 0.0);
        if line {
            let y = if under {
                -value.depth - em * 0.09
            } else {
                value.height + em * 0.08
            };
            value.rules.push(MathRule {
                x: 0.0,
                y,
                width,
                height: em * 0.035,
            });
            if under {
                value.depth = value.depth.max(-y);
            } else {
                value.height = value.height.max(y + em * 0.035);
            }
        } else {
            value.place(accent, accent_x, accent_y);
        }
        Ok(Atom {
            value,
            class: Class::Ord,
            limits: if brace { Limits::Always } else { Limits::Never },
            style: self.style,
        })
    }
    fn brace(width: f32, em: f32, under: bool, origin: Origin) -> MathBox {
        // A native thin brace contour, sampled into the same rectangular
        // geometry used by PDF and SVG. This is independent of the regular
        // text font, which lacks the Unicode horizontal-brace glyphs.
        let extent = em * 0.22;
        let thickness = em * 0.028;
        let marker = if under { '}' } else { '{' };
        let text = marker.to_string();
        let mut value = MathBox {
            width,
            height: extent + thickness,
            sources: vec![SourceRun {
                output: Span { start: 0, end: 1 },
                origin,
                linear: false,
            }],
            text,
            ..MathBox::default()
        };
        let steps = 96;
        let step = width / steps as f32;
        let curve = |x: f32| {
            let u = x.min(1.0 - x) * 2.0;
            let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
            let y = if u < 0.2 {
                0.45 * smooth(u / 0.2)
            } else if u > 0.8 {
                0.45 + 0.55 * smooth((u - 0.8) / 0.2)
            } else {
                0.45
            };
            if under { 1.0 - y } else { y }
        };
        for i in 0..steps {
            let y0 = curve(i as f32 / steps as f32) * extent;
            let y1 = curve((i + 1) as f32 / steps as f32) * extent;
            value.rules.push(MathRule {
                x: i as f32 * step,
                y: y0.min(y1),
                width: step + thickness * 0.15,
                height: (y1 - y0).abs() + thickness,
            });
        }
        value
    }
    fn scripts(
        &self,
        base: MathBox,
        upper: Option<MathBox>,
        lower: Option<MathBox>,
        limits: bool,
    ) -> MathBox {
        if upper.is_none() && lower.is_none() {
            return base;
        }
        let mathml = match (&upper, &lower, limits) {
            (Some(u), Some(l), true) => format!(
                "<munderover>{}{}{}</munderover>",
                base.mathml, l.mathml, u.mathml
            ),
            (Some(u), None, true) => format!("<mover>{}{}</mover>", base.mathml, u.mathml),
            (None, Some(l), true) => format!("<munder>{}{}</munder>", base.mathml, l.mathml),
            (Some(u), Some(l), false) => {
                format!("<msubsup>{}{}{}</msubsup>", base.mathml, l.mathml, u.mathml)
            }
            (Some(u), None, false) => format!("<msup>{}{}</msup>", base.mathml, u.mathml),
            (None, Some(l), false) => format!("<msub>{}{}</msub>", base.mathml, l.mathml),
            _ => unreachable!(),
        };
        let em = self.style.em();
        let base_width = base.width;
        let base_height = base.height;
        let base_depth = base.depth;
        let mut value = MathBox {
            mathml,
            ..MathBox::default()
        };
        if limits {
            let width = base_width
                .max(upper.as_ref().map_or(0.0, |v| v.width))
                .max(lower.as_ref().map_or(0.0, |v| v.width));
            value.place(base, (width - base_width) / 2.0, 0.0);
            if let Some(upper) = upper {
                let x = (width - upper.width) / 2.0;
                let y = base_height + em * 0.12 + upper.depth;
                value.place(upper, x, y);
            }
            if let Some(lower) = lower {
                let x = (width - lower.width) / 2.0;
                let y = -base_depth - em * 0.12 - lower.height;
                value.place(lower, x, y);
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
            value.place(base, 0.0, 0.0);
            if let Some(upper) = upper {
                value.place(upper, x, uy);
            }
            if let Some(lower) = lower {
                value.place(lower, x, ly);
            }
            value.width = x + script_width + em * 0.03;
        }
        value
    }
    fn text_argument(&mut self, origin: Origin) -> Result<MathBox, CompileError> {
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
        let mut value = MathBox::default();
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
                        value.mathml = format!(
                            "<mtext>{}</mtext>",
                            escape_xml(&value.text.replace('\u{a0}', " "))
                        );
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
                    _ => {
                        return Err(
                            self.error(token.origin, "unsupported command in mathematical text")
                        );
                    }
                },
                _ => return Err(self.error(token.origin, "unsupported token in mathematical text")),
            };
            let mut glyph = self.glyph(c, token.origin, Class::Ord)?;
            if let Some(piece) = glyph.pieces.first_mut() {
                piece.italic = false;
            }
            value.append(glyph);
        }
        Err(self.error(origin, "unclosed mathematical text argument"))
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
            body.mathml = body_style.mathml(&body.mathml);
        }
        let em = self.style.em();
        let pad = em * 0.18;
        let width = body.width + pad * 2.0;
        let height = body.height + pad;
        let depth = body.depth + pad;
        let mathml = format!("<menclose notation=\"box\">{}</menclose>", body.mathml);
        let mut value = MathBox {
            width,
            height,
            depth,
            mathml,
            ..MathBox::default()
        };
        value.place(body, pad, 0.0);
        let thickness = em * 0.035;
        value.rules.extend([
            MathRule {
                x: 0.0,
                y: height - thickness,
                width,
                height: thickness,
            },
            MathRule {
                x: 0.0,
                y: -depth,
                width,
                height: thickness,
            },
            MathRule {
                x: 0.0,
                y: -depth,
                width: thickness,
                height: height + depth,
            },
            MathRule {
                x: width - thickness,
                y: -depth,
                width: thickness,
                height: height + depth,
            },
        ]);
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
            TexTokenKind::Control(_) => SYMBOLS
                .iter()
                .find(|entry| Some(entry.0) == self.name(token))
                .map_or('\0', |entry| entry.1),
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
    fn environment(
        &mut self,
        name: &str,
        origin: Origin,
        substack: bool,
    ) -> Result<MathBox, CompileError> {
        let surrounding_style = self.style;
        self.style = match name {
            "aligned" | "gathered" => MathStyle::Display,
            "smallmatrix" | "substack" => MathStyle::Script,
            "matrix" | "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" | "cases"
            | "array" => MathStyle::Text,
            _ => {
                return Err(self.error(
                    origin,
                    format!("unsupported mathematical environment {name:?}"),
                ));
            }
        };
        self.skip_spaces();
        if matches!(name, "aligned" | "gathered" | "array") && self.peek_char('[') {
            return Err(self.error(
                origin,
                "optional math-environment vertical positioning is unsupported",
            ));
        }
        let array_columns = if name == "array" {
            let specification = self.plain_argument(origin)?;
            let mut columns = Vec::new();
            for c in specification.chars().filter(|c| !c.is_whitespace()) {
                if !matches!(c, 'l' | 'c' | 'r') {
                    return Err(self.error(origin, "native math array columns support l, c and r; rules, inserts and paragraph columns are unsupported"));
                }
                columns.push(c);
                if columns.len() > 128 {
                    return Err(self.error(origin, "math array column limit exceeded"));
                }
            }
            if columns.is_empty() {
                return Err(self.error(origin, "math array requires at least one column"));
            }
            Some(columns)
        } else {
            None
        };
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut row_gaps = Vec::new();
        let mut cells = 0;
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
            row.push(self.sequence(stop)?);
            if array_columns
                .as_ref()
                .is_some_and(|columns| row.len() > columns.len())
            {
                return Err(self.error(
                    token.origin,
                    "math array row has more cells than declared columns",
                ));
            }
            cells += 1;
            if cells > 4096 || row.len() > 128 || rows.len() >= 256 {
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
                if matches!(name, "gathered" | "substack") {
                    return Err(
                        self.error(separator.origin, "this math environment has one column")
                    );
                }
                self.cursor += 1;
                continue;
            }
            let close = (substack
                && matches!(
                    separator.kind,
                    TexTokenKind::Character(_, CatCode::EndGroup)
                ))
                || (!substack && self.name(separator) == Some("end"));
            if close {
                self.cursor += 1;
                if !substack {
                    let closing = self.plain_argument(separator.origin)?;
                    if closing != name {
                        return Err(self.error(separator.origin, format!("mismatched mathematical environment: expected {name:?}, got {closing:?}")));
                    }
                }
                // A final \\ does not create a spurious empty row.
                if !(row.len() == 1
                    && row[0].text.is_empty()
                    && !rows.is_empty()
                    && token.origin == separator.origin)
                {
                    rows.push(row);
                }
                break;
            }
            if !matches!(self.name(separator), Some("\\" | "cr")) {
                return Err(self.error(
                    separator.origin,
                    "expected a mathematical row or cell separator",
                ));
            }
            self.cursor += 1;
            rows.push(std::mem::take(&mut row));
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
        let columns = array_columns
            .as_ref()
            .map_or_else(|| rows.iter().map(Vec::len).max().unwrap_or(1), Vec::len);
        if name == "cases" && columns > 2 {
            return Err(self.error(origin, "cases supports at most two columns"));
        }
        let em = self.style.em();
        let compact = matches!(name, "smallmatrix" | "substack");
        let gap = em
            * if compact {
                0.3
            } else if name == "aligned" {
                0.0
            } else if name == "array" {
                1.0
            } else {
                0.75
            };
        let mut widths = vec![0.0_f32; columns];
        for row in &rows {
            for (i, cell) in row.iter().enumerate() {
                widths[i] = widths[i].max(cell.width);
            }
        }
        let mut positions = Vec::with_capacity(columns);
        let outer_padding = if name == "array" { em * 0.5 } else { 0.0 };
        let mut width = outer_padding;
        for (i, col_width) in widths.iter().enumerate() {
            if i > 0 {
                width += if name == "aligned" {
                    if i % 2 == 1 { em * 0.28 } else { em * 1.5 }
                } else {
                    gap
                };
            }
            positions.push(width);
            width += col_width;
        }
        width += outer_padding;
        let mut offsets = Vec::with_capacity(rows.len());
        let mut top = 0.0;
        for (i, row) in rows.iter().enumerate() {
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
        let axis = em * 0.25;
        let baseline = top / 2.0 + axis;
        let mut value = MathBox {
            width,
            height: baseline,
            depth: (top - baseline).max(0.0),
            ..MathBox::default()
        };
        let mut mathml = format!(
            "<mtable columnspacing=\"{gap:.5}em\" rowspacing=\"{}em\">",
            if compact { "0.12" } else { "0.3" }
        );
        for (i, row) in rows.into_iter().enumerate() {
            mathml.push_str("<mtr>");
            for (j, cell) in row.into_iter().enumerate() {
                let alignment = if let Some(columns) = &array_columns {
                    match columns[j] {
                        'l' => "left",
                        'r' => "right",
                        _ => "center",
                    }
                } else if name == "cases" {
                    "left"
                } else if name == "aligned" {
                    if j % 2 == 0 { "right" } else { "left" }
                } else {
                    "center"
                };
                let dx = match alignment {
                    "right" => widths[j] - cell.width,
                    "left" => 0.0,
                    _ => (widths[j] - cell.width) / 2.0,
                };
                mathml.push_str(&format!(
                    "<mtd columnalign=\"{alignment}\">{}</mtd>",
                    cell.mathml
                ));
                value.place(cell, positions[j] + dx, baseline - offsets[i]);
            }
            mathml.push_str("</mtr>");
        }
        mathml.push_str("</mtable>");
        value.mathml = mathml;
        if self.style != surrounding_style
            || matches!(name, "smallmatrix" | "substack" | "cases" | "array")
        {
            value.mathml = self.style.mathml(&value.mathml);
        }
        let fences = match name {
            "pmatrix" => (Some('('), Some(')')),
            "bmatrix" => (Some('['), Some(']')),
            "Bmatrix" => (Some('{'), Some('}')),
            "vmatrix" => (Some('|'), Some('|')),
            "Vmatrix" => (Some('‖'), Some('‖')),
            "cases" => (Some('{'), None),
            _ => (None, None),
        };
        if fences.0.is_some() || fences.1.is_some() {
            value = self.fenced(
                value,
                fences.0.map(|c| (c, origin)),
                fences.1.map(|c| (c, origin)),
            )?;
        }
        Ok(value)
    }
    fn compose(&self, mut atoms: Vec<Atom>) -> MathBox {
        let indices: Vec<_> = atoms
            .iter()
            .enumerate()
            .filter(|(_, a)| a.class != Class::Space)
            .map(|(i, _)| i)
            .collect();
        for (position, &i) in indices.iter().enumerate() {
            if atoms[i].class == Class::Bin {
                let previous = position.checked_sub(1).map(|p| atoms[indices[p]].class);
                let next = indices.get(position + 1).map(|&j| atoms[j].class);
                if previous.is_none_or(|c| {
                    matches!(
                        c,
                        Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct
                    )
                }) || next.is_none_or(|c| matches!(c, Class::Rel | Class::Close | Class::Punct))
                {
                    atoms[i].class = Class::Ord;
                }
            }
        }
        let mut value = MathBox::default();
        let mut previous = None;
        for atom in atoms {
            if atom.class == Class::Space {
                value.append(atom.value);
                continue;
            }
            if let Some(left) = previous {
                let gap = spacing(left, atom.class, atom.style);
                if gap != 0.0 {
                    value.width += gap;
                    value
                        .mathml
                        .push_str(&format!("<mspace width=\"{gap:.5}em\"/>"));
                }
            }
            previous = Some(atom.class);
            value.append(atom.value);
        }
        value.width = value.width.max(0.0);
        value.mathml = format!("<mrow>{}</mrow>", value.mathml);
        value
    }
    fn math_choice(
        &mut self,
        origin: Origin,
        initial_style: MathStyle,
        atoms: &mut Vec<Atom>,
    ) -> Result<(), CompileError> {
        if self.depth >= MAX_MATH_NESTING {
            return Err(self.error(origin, "math nesting limit exceeded"));
        }
        let style = self.style;
        let font = self.font;
        let mut selected_style = style;
        let mut discarded = Vec::new();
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
            let stop = Stop::Group(open.origin);
            if branch == style {
                self.font = font;
                // TeX splices these atoms into the enclosing list, so their
                // spacing classes and style declarations still apply there.
                self.sequence_atoms(stop, initial_style, atoms)?;
                selected_style = self.style;
            } else {
                self.font = None;
                self.sequence_atoms(stop, branch, &mut discarded)?;
                discarded.clear();
            }
            self.cursor += 1;
        }
        self.depth -= 1;
        self.style = selected_style;
        self.font = font;
        Ok(())
    }

    fn sequence(&mut self, stop: Stop) -> Result<MathBox, CompileError> {
        let style = self.style;
        let variant = self.variant;
        let mut atoms = Vec::new();
        let result = self.sequence_atoms(stop, style, &mut atoms);
        self.style = style;
        self.variant = variant;
        result?;
        Ok(self.compose(atoms))
    }

    fn sequence_atoms(
        &mut self,
        stop: Stop,
        initial_style: MathStyle,
        atoms: &mut Vec<Atom>,
    ) -> Result<(), CompileError> {
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            let name = self.name(token);
            let closing_group = matches!(token.kind, TexTokenKind::Character(_, CatCode::EndGroup));
            let cell_separator = matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::AlignmentTab)
            ) || matches!(name, Some("\\" | "cr" | "end"));
            let matched = match stop {
                Stop::Eof => false,
                Stop::Group(_) => closing_group,
                Stop::Paired(_) => matches!(name, Some("right" | "middle")),
                Stop::Bracket(_) => self.peek_char(']'),
                Stop::Cell(_) => cell_separator,
                Stop::Substack(_) => cell_separator || closing_group,
            };
            if matched {
                return Ok(());
            }
            if closing_group {
                return Err(self.error(token.origin, "unexpected closing math group"));
            }
            if token.kind == TexTokenKind::Space {
                self.cursor += 1;
                continue;
            }
            let style = match name {
                Some("displaystyle") => Some(MathStyle::Display),
                Some("textstyle") => Some(MathStyle::Text),
                Some("scriptstyle") => Some(MathStyle::Script),
                Some("scriptscriptstyle") => Some(MathStyle::ScriptScript),
                Some("mathchoice") => {
                    self.cursor += 1;
                    self.math_choice(token.origin, initial_style, atoms)?;
                    continue;
                }
                _ => None,
            };
            if let Some(style) = style {
                self.style = style;
                self.cursor += 1;
                continue;
            }
            let mut base = if matches!(
                token.kind,
                TexTokenKind::Character(_, CatCode::Superscript | CatCode::Subscript)
                    | TexTokenKind::Character('\'', CatCode::Other)
            ) {
                Atom::new(
                    MathBox {
                        mathml: "<mrow/>".into(),
                        ..MathBox::default()
                    },
                    Class::Ord,
                )
            } else {
                self.atom_context(true)?
            };
            let mut upper: Option<MathBox> = None;
            let mut lower: Option<MathBox> = None;
            self.skip_spaces();
            while let Some(script) = self.tokens.get(self.cursor).copied() {
                if let Some(name @ ("limits" | "nolimits" | "displaylimits")) = self.name(script) {
                    if base.class != Class::Op && base.limits != Limits::Always {
                        return Err(
                            self.error(script.origin, "math limits modifier requires an operator")
                        );
                    }
                    base.limits = match name {
                        "limits" => Limits::Always,
                        "displaylimits" => Limits::Display,
                        _ => Limits::Never,
                    };
                    self.cursor += 1;
                    self.skip_spaces();
                    continue;
                }
                if self.peek_char('\'') {
                    if upper.is_some() {
                        return Err(self.error(script.origin, "duplicate math superscript"));
                    }
                    let mut primes = MathBox::default();
                    let previous = self.style;
                    self.style = self.style.script();
                    while self.peek_char('\'') {
                        let prime = self.tokens[self.cursor];
                        self.cursor += 1;
                        primes.append(self.glyph('′', prime.origin, Class::Ord)?);
                    }
                    self.style = previous;
                    primes.mathml = format!("<mrow>{}</mrow>", primes.mathml);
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
            let limits = base.limits == Limits::Always
                || (base.limits == Limits::Display && self.style == MathStyle::Display);
            if limits {
                base.value.mathml = base
                    .value
                    .mathml
                    .replace("movablelimits=\"true\"", "movablelimits=\"false\"");
            }
            base.value = self.scripts(base.value, upper, lower, limits);
            base.style = self.style;
            if self.style != initial_style {
                base.value.mathml = self.style.mathml(&base.value.mathml);
            }
            atoms.push(base);
            if atoms.len() > 100_000 {
                return Err(self.error(token.origin, "mathematical atom limit exceeded"));
            }
        }
        match stop {
            Stop::Eof => Ok(()),
            Stop::Group(origin) => Err(self.error(origin, "unclosed mathematical group")),
            Stop::Paired(origin) => Err(self.error(origin, "left delimiter has no matching right")),
            Stop::Bracket(origin) => Err(self.error(origin, "unclosed mathematical root index")),
            Stop::Cell(origin) | Stop::Substack(origin) => {
                Err(self.error(origin, "unclosed mathematical environment"))
            }
        }
    }
}

fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize::from(u16::from_be_bytes(data.get(4..6)?.try_into().ok()?));
    for i in 0..count {
        let record = data.get(12 + i * 16..28 + i * 16)?;
        if record.get(..4)? == tag {
            let offset = u32::from_be_bytes(record.get(8..12)?.try_into().ok()?) as usize;
            let length = u32::from_be_bytes(record.get(12..16)?.try_into().ok()?) as usize;
            return data.get(offset..offset.checked_add(length)?);
        }
    }
    None
}
pub(crate) fn glyph_bounds(font: &Font<'_>, id: u16) -> Option<[f32; 4]> {
    let data = font.data();
    let head = table(data, b"head")?;
    let loca = table(data, b"loca")?;
    let index = usize::from(id);
    let format = u16::from_be_bytes(head.get(50..52)?.try_into().ok()?);
    let offset = |i: usize| -> Option<usize> {
        match format {
            0 => Some(
                usize::from(u16::from_be_bytes(
                    loca.get(i * 2..i * 2 + 2)?.try_into().ok()?,
                )) * 2,
            ),
            1 => Some(u32::from_be_bytes(loca.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize),
            _ => None,
        }
    };
    let start = offset(index)?;
    let end = offset(index + 1)?;
    if start == end {
        return Some([0.0; 4]);
    }
    let glyph = table(data, b"glyf")?.get(start..end)?;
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

pub(crate) fn parse(
    tokens: &[TexToken],
    map: &SourceMap,
    font: &Font<'_>,
) -> Result<MathBox, CompileError> {
    parse_with_display(tokens, map, font, false)
}
pub(crate) fn parse_with_display(
    tokens: &[TexToken],
    map: &SourceMap,
    font: &Font<'_>,
    display: bool,
) -> Result<MathBox, CompileError> {
    let mut value = Parser {
        tokens,
        cursor: 0,
        depth: 0,
        map,
        font: Some(font),
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        variant: Variant::Normal,
        cff_bounds: RefCell::default(),
    }
    .sequence(Stop::Eof)?;
    if value.text.is_empty() && (value.width > 0.0 || value.height > 0.0 || value.depth > 0.0) {
        // Keep a real output range for invisible struts or rule-only boxes in
        // article layout. An empty range cannot carry positioned PDF geometry.
        value.text.push('\u{a0}');
        if let Some(token) = tokens.first() {
            value.sources.push(SourceRun {
                output: Span { start: 0, end: 2 },
                origin: token.origin,
                linear: false,
            });
        }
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
    Ok(value)
}
