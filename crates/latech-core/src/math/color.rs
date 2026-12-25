use std::fmt;

use crate::{CatCode, CompileError, Origin, TexTokenKind};

use super::Parser;

/// An opaque color in the renderer's eight-bit RGB space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbColor([u8; 3]);

impl RgbColor {
    pub const fn new(channels: [u8; 3]) -> Self {
        Self(channels)
    }

    pub const fn channels(self) -> [u8; 3] {
        self.0
    }

    pub(crate) fn rgba(self, alpha: u8) -> [u8; 4] {
        let [red, green, blue] = self.0;
        [red, green, blue, alpha]
    }

    pub(crate) fn push_to(self, output: &mut super::text::Text) {
        output.push('#');
        for channel in self.0 {
            for digit in [channel >> 4, channel & 15] {
                output.push(char::from(b"0123456789abcdef"[usize::from(digit)]));
            }
        }
    }
}

impl fmt::Display for RgbColor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue] = self.0;
        write!(formatter, "#{red:02x}{green:02x}{blue:02x}")
    }
}

const XC_NAMES: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]),
    ("blue", [0, 0, 255]),
    ("brown", [191, 128, 64]),
    ("cyan", [0, 255, 255]),
    ("darkgray", [64, 64, 64]),
    ("gray", [128, 128, 128]),
    ("green", [0, 255, 0]),
    ("lightgray", [191, 191, 191]),
    ("lime", [191, 255, 0]),
    ("magenta", [255, 0, 255]),
    ("olive", [128, 128, 0]),
    ("orange", [255, 128, 0]),
    ("pink", [255, 191, 191]),
    ("purple", [191, 0, 64]),
    ("red", [255, 0, 0]),
    ("teal", [0, 128, 128]),
    ("violet", [128, 0, 128]),
    ("white", [255, 255, 255]),
    ("yellow", [255, 255, 0]),
];

fn named(spec: &str) -> Option<[u8; 3]> {
    XC_NAMES
        .iter()
        .find_map(|&(name, color)| name.eq_ignore_ascii_case(spec).then_some(color))
}

fn hex(spec: &str, short: bool) -> Option<[u8; 3]> {
    if !spec.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match spec.len() {
        3 if short => {
            let code = u16::from_str_radix(spec, 16).ok()?;
            Some([
                (code >> 8) as u8 * 17,
                ((code >> 4) & 15) as u8 * 17,
                (code & 15) as u8 * 17,
            ])
        }
        6 => {
            let [_, red, green, blue] = u32::from_str_radix(spec, 16).ok()?.to_be_bytes();
            Some([red, green, blue])
        }
        _ => None,
    }
}

fn unit_channel(spec: &str) -> Option<u8> {
    let fraction: f64 = spec.parse().ok()?;
    (0.0..=1.0)
        .contains(&fraction)
        .then_some((fraction * 255.0).round() as u8)
}

fn channels(spec: &str, channel: impl Fn(&str) -> Option<u8>) -> Option<[u8; 3]> {
    let mut components = spec.split(',').map(str::trim);
    let rgb = [
        channel(components.next()?)?,
        channel(components.next()?)?,
        channel(components.next()?)?,
    ];
    components.next().is_none().then_some(rgb)
}

enum ColorModel {
    NameOrHex,
    Named,
    Hex,
    Rgb,
    RgbBytes,
    Gray,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColorOperand {
    Model,
    Specification,
}

impl Parser<'_, '_> {
    pub(super) fn color_argument(&mut self, origin: Origin) -> Result<RgbColor, CompileError> {
        self.skip_spaces();
        let model = if self.peek_char('[') {
            let open = self.tokens[self.cursor];
            self.cursor += 1;
            let name = self.color_literal(open.origin, ColorOperand::Model)?;
            match name.trim() {
                "named" => ColorModel::Named,
                "HTML" => ColorModel::Hex,
                "RGB" => ColorModel::RgbBytes,
                "rgb" => ColorModel::Rgb,
                "gray" => ColorModel::Gray,
                name => {
                    return Err(self.error(
                        open.origin,
                        format!("unsupported math color model {name:?}"),
                    ));
                }
            }
        } else {
            ColorModel::NameOrHex
        };
        self.skip_spaces();
        let open = self
            .tokens
            .get(self.cursor)
            .copied()
            .ok_or_else(|| self.error(origin, "missing braced math color specification"))?;
        if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self.error(open.origin, "math color specification requires braces"));
        }
        self.cursor += 1;
        let spec = self.color_literal(open.origin, ColorOperand::Specification)?;
        let spec = spec.trim();
        let rgb = match model {
            ColorModel::NameOrHex => {
                if let Some(value) = spec.strip_prefix('#') {
                    if matches!(value.len(), 4 | 8)
                        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                    {
                        return Err(self.error(open.origin, "math color opacity is unsupported"));
                    }
                    hex(value, true)
                } else {
                    hex(spec, false).or_else(|| named(spec))
                }
            }
            ColorModel::Named => named(spec),
            ColorModel::Hex => hex(spec, false),
            ColorModel::RgbBytes => channels(spec, |value| value.parse::<u8>().ok()),
            ColorModel::Rgb => channels(spec, unit_channel),
            ColorModel::Gray => unit_channel(spec).map(|value| [value; 3]),
        };
        rgb.map(RgbColor::new).ok_or_else(|| {
            self.error(
                open.origin,
                format!("invalid math color specification {spec:?}"),
            )
        })
    }

    fn color_literal(
        &mut self,
        origin: Origin,
        operand: ColorOperand,
    ) -> Result<String, CompileError> {
        let mut literal = String::new();
        while let Some(token) = self.tokens.get(self.cursor).copied() {
            self.cursor += 1;
            match token.kind {
                TexTokenKind::Character(']', CatCode::Other) if operand == ColorOperand::Model => {
                    return Ok(literal);
                }
                TexTokenKind::Character(_, CatCode::EndGroup)
                    if operand == ColorOperand::Specification =>
                {
                    return Ok(literal);
                }
                TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) if c.is_ascii() => {
                    literal.push(c)
                }
                TexTokenKind::Character('#', CatCode::Parameter)
                    if operand == ColorOperand::Specification =>
                {
                    literal.push('#')
                }
                TexTokenKind::Space => literal.push(' '),
                _ => {
                    return Err(
                        self.error(token.origin, "math color requires a literal specification")
                    );
                }
            }
            if literal.len() > 128 {
                return Err(self.error(origin, "math color specification length limit exceeded"));
            }
        }
        Err(self.error(origin, "unclosed math color specification"))
    }
}
