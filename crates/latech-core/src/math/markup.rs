//! Semantic MathML, kept as a tree of short parts until a renderer needs text.
use super::text::Text;
use super::{MathStyle, RgbColor, Variant, push_xml_char};

#[derive(Clone, Copy)]
pub(super) enum Tag {
    Number,
    Identifier,
    UprightIdentifier,
    Operator,
}

/// Compound elements name a range of parts, so wrapping never copies a body.
#[derive(Clone, Copy, Default)]
pub(super) enum Part {
    #[default]
    Empty,
    Raw(&'static str),
    Character(char),
    Token(Tag, Variant, char),
    Space(f32),
    Ems(f32),
    Color(RgbColor),
    /// The value of a `movablelimits` attribute.
    MovableLimits(bool),
    Nested {
        start: u32,
        len: u32,
    },
    /// Limits already placed above and below cannot move beside an operator.
    FixedLimits {
        start: u32,
        len: u32,
    },
}

/// Appends an element. The children stay contiguous in `parts`.
pub(super) fn nest(parts: &mut Vec<Part>, children: &[Part]) -> Part {
    let start = parts.len();
    parts.extend_from_slice(children);
    nested_from(parts, start)
}

/// Wraps every part appended since `start`.
pub(super) fn nested_from(parts: &[Part], start: usize) -> Part {
    Part::Nested {
        start: u32::try_from(start).expect("math markup part count"),
        len: u32::try_from(parts.len() - start).expect("math markup part count"),
    }
}

impl MathStyle {
    pub(super) fn opening(self) -> Part {
        Part::Raw(match self {
            Self::Display => "<mstyle displaystyle=\"true\" scriptlevel=\"0\">",
            Self::Text => "<mstyle displaystyle=\"false\" scriptlevel=\"0\">",
            Self::Script => "<mstyle displaystyle=\"false\" scriptlevel=\"1\">",
            Self::ScriptScript => "<mstyle displaystyle=\"false\" scriptlevel=\"2\">",
        })
    }
}

impl Part {
    pub fn with_fixed_limits(self) -> Self {
        match self {
            Self::Nested { start, len } => Self::FixedLimits { start, len },
            other => other,
        }
    }

    pub fn write(self, parts: &[Part], output: &mut Text) {
        self.write_in(parts, false, output);
    }

    fn write_in(self, parts: &[Part], fixed_limits: bool, output: &mut Text) {
        let (start, len, fixed_limits) = match self {
            Self::Empty => return,
            Self::Raw(text) => return output.push_str(text),
            Self::Character(c) => return push_xml_char(output, c),
            Self::Token(tag, variant, c) => return token(output, tag, variant, c),
            Self::Space(width) => {
                output.push_str("<mspace width=\"");
                output.push_decimal::<5>(width);
                return output.push_str("em\"/>");
            }
            Self::Ems(width) => {
                output.push_decimal::<5>(width);
                return output.push_str("em");
            }
            Self::Color(color) => {
                output.push_str("<mstyle mathcolor=\"");
                color.push_to(output);
                return output.push_str("\">");
            }
            Self::MovableLimits(movable) => {
                let movable = movable && !fixed_limits;
                return output.push_str(if movable { "true" } else { "false" });
            }
            Self::Nested { start, len } => (start, len, fixed_limits),
            Self::FixedLimits { start, len } => (start, len, true),
        };
        for part in &parts[start as usize..(start + len) as usize] {
            part.write_in(parts, fixed_limits, output);
        }
    }
}

fn token(output: &mut Text, tag: Tag, variant: Variant, c: char) {
    let name = match tag {
        Tag::Number => "mn",
        Tag::Identifier | Tag::UprightIdentifier => "mi",
        Tag::Operator => "mo",
    };
    output.push('<');
    output.push_str(name);
    if variant != Variant::Normal {
        output.push_str(" mathvariant=\"");
        output.push_str(variant.name());
        output.push('"');
    } else if matches!(tag, Tag::UprightIdentifier) {
        output.push_str(" mathvariant=\"normal\"");
    }
    if matches!(tag, Tag::Operator) {
        output.push_str(" lspace=\"0em\" rspace=\"0em\"");
    }
    output.push('>');
    push_xml_char(output, c);
    output.push_str("</");
    output.push_str(name);
    output.push('>');
}
