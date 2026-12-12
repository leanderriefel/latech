use super::{
    Atom, Class, CompileError, Limits, MathBox, MathDirection, MathRule, MathStyle, Origin, Parser,
    RgbColor, SourceRun, Span, StretchRequest,
};
use Mark::*;
use Side::{Over, Under};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Over,
    Under,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Fixed(char),
    Dots(usize),
    Wide(char, char),
    // Cover the whole base even when a font runs out of horizontal variants.
    Cover(char, char),
    Line,
    Brace,
    Bracket,
    Group,
    Segment,
}

pub(super) const COMMANDS: &[(&str, Side, Mark)] = &[
    ("hat", Over, Fixed('ˆ')),
    ("widehat", Over, Wide('ˆ', '\u{0302}')),
    ("tilde", Over, Fixed('˜')),
    ("widetilde", Over, Wide('˜', '\u{0303}')),
    ("bar", Over, Line),
    ("vec", Over, Fixed('→')),
    ("dot", Over, Dots(1)),
    ("ddot", Over, Dots(2)),
    ("dddot", Over, Dots(3)),
    ("ddddot", Over, Dots(4)),
    ("breve", Over, Fixed('˘')),
    ("check", Over, Fixed('ˇ')),
    ("acute", Over, Fixed('´')),
    ("grave", Over, Fixed('`')),
    ("overline", Over, Line),
    ("underline", Under, Line),
    ("overrightarrow", Over, Wide('→', '\u{20d7}')),
    ("overleftarrow", Over, Wide('←', '\u{20d6}')),
    ("overleftrightarrow", Over, Wide('↔', '\u{20e1}')),
    ("underrightarrow", Under, Wide('→', '\u{20ef}')),
    ("underleftarrow", Under, Wide('←', '\u{20ee}')),
    ("underleftrightarrow", Under, Wide('↔', '\u{034d}')),
    ("overbrace", Over, Brace),
    ("underbrace", Under, Brace),
];

pub(super) const EXTENSIONS: &[(&str, Side, Mark)] = &[
    ("utilde", Under, Cover('˜', '\u{0330}')),
    ("widecheck", Over, Cover('ˇ', '\u{030c}')),
    ("mathring", Over, Fixed('˚')),
    ("Overrightarrow", Over, Cover('⇒', '⇒')),
    ("overleftharpoon", Over, Cover('↼', '\u{20d0}')),
    ("overrightharpoon", Over, Cover('⇀', '\u{20d1}')),
    ("overbracket", Over, Bracket),
    ("underbracket", Under, Bracket),
    ("overgroup", Over, Group),
    ("undergroup", Under, Group),
    ("overlinesegment", Over, Segment),
    ("underlinesegment", Under, Segment),
];

impl Parser<'_, '_> {
    pub(super) fn accent(
        &mut self,
        side: Side,
        mark: Mark,
        origin: Origin,
    ) -> Result<Atom, CompileError> {
        let body_style = if matches!(mark, Brace | Bracket) {
            MathStyle::Display
        } else {
            self.style
        };
        let mut body = self.argument_style(body_style)?;
        let limits = match mark {
            Brace => Limits::Always,
            Bracket => Limits::Bracket(side),
            _ => Limits::Never,
        };
        let Some(font) = self.font else {
            return Ok(Atom {
                value: MathBox::default(),
                class: Class::Ord,
                limits,
                style: self.style,
            });
        };
        if body_style != self.style {
            body.mathml = body_style.mathml(&body.mathml);
        }
        let em = body_style.em();
        let under = side == Under;
        let c = match (side, mark) {
            (_, Fixed(c) | Wide(c, _) | Cover(c, _)) => c,
            (_, Dots(_)) => '˙',
            (_, Line) => '¯',
            (Over, Brace) => '⏞',
            (Under, Brace) => '⏟',
            (Over, Group) => '⏠',
            (Under, Group) => '⏡',
            (Over, Bracket) => '⎴',
            (Under, Bracket) => '⎵',
            (_, Segment) => '―',
        };
        let minimum = match mark {
            Brace => 0.4,
            Bracket => 1.6,
            Group | Segment => 0.888,
            _ => 0.0,
        };
        let target = body.width.max(em * minimum);
        let preferred = match mark {
            Wide(_, preferred) | Cover(_, preferred) => Some(preferred),
            Brace => Some(c),
            Group | Bracket if font.glyph(c).is_some() => Some(c),
            _ => None,
        };
        let authored = if let Some(preferred) = preferred {
            self.font_stretch(StretchRequest {
                semantic: c,
                preferred,
                origin,
                direction: MathDirection::Horizontal,
                target,
                em,
            })?
        } else {
            None
        };
        let count = if let Dots(count) = mark { count } else { 1 };
        let accent = match (mark, authored) {
            (Cover(..), Some(value)) if value.width > 0.0 && value.width < target => {
                let scale = target / value.width;
                value.stretch(scale, 1.0)
            }
            (Group | Bracket, Some(value)) if value.width < target => {
                self.capped_line(c, target, em, under, origin)?
            }
            (_, Some(value)) => value,
            (Line, None) => MathBox::default(),
            (Brace, None) => Self::brace(target, em, under, origin, self.color),
            (Bracket | Group | Segment, None) => self.capped_line(c, target, em, under, origin)?,
            (Fixed(_) | Dots(_) | Wide(..) | Cover(..), None) => {
                let mut value = MathBox::default();
                for _ in 0..count {
                    value.append(self.glyph(c, origin, Class::Ord)?);
                }
                let id = value
                    .pieces
                    .first()
                    .ok_or_else(|| self.error(origin, "missing mathematical accent glyph"))?
                    .glyph_id;
                let bottom = self.glyph_bounds(font, id, origin)?[1] * em;
                for piece in &mut value.pieces {
                    piece.italic = false;
                    piece.y -= bottom;
                }
                value.height = (value.height - bottom).max(0.0);
                value.depth = 0.0;
                if matches!(mark, Wide(..) | Cover(..)) && value.width > 0.0 {
                    let horizontal = (body.width / value.width).max(1.0);
                    value = value.stretch(horizontal, 1.0);
                }
                value
            }
        };
        let width = body.width.max(accent.width);
        let body_x = (width - body.width) / 2.0;
        let accent_x = (width - accent.width) / 2.0;
        let accent_y = if under {
            -body.depth - em * 0.09 - accent.height
        } else {
            body.height + em * 0.08 + accent.depth
        };
        let symbol = match mark {
            Cover('˜', _) => "~".into(),
            Segment => "⊢⊣".into(),
            _ => std::iter::repeat_n(c, count).collect::<String>(),
        };
        let tag = if under { "munder" } else { "mover" };
        let attr = match mark {
            Bracket => "",
            _ if under => " accentunder=\"true\"",
            _ => " accent=\"true\"",
        };
        let stretchy = !matches!(mark, Fixed(_) | Dots(_));
        let mathml = format!(
            "<{tag}{attr}>{}<mo stretchy=\"{stretchy}\">{symbol}</mo></{tag}>",
            body.mathml,
        );
        let mut value = MathBox {
            width,
            mathml,
            ..MathBox::default()
        };
        value.place(body, body_x, 0.0);
        if mark == Line {
            value.rules.push(MathRule {
                x: 0.0,
                y: accent_y,
                width,
                height: em * 0.035,
                color: self.color,
            });
            if under {
                value.depth = value.depth.max(-accent_y);
            } else {
                value.height = value.height.max(accent_y + em * 0.035);
            }
        } else {
            value.place(accent, accent_x, accent_y);
        }
        Ok(Atom {
            value,
            class: Class::Ord,
            limits,
            style: self.style,
        })
    }

    fn capped_line(
        &self,
        c: char,
        width: f32,
        em: f32,
        under: bool,
        origin: Origin,
    ) -> Result<MathBox, CompileError> {
        let group = matches!(c, '⏠' | '⏡');
        let segment = c == '―';
        let thickness = em * 0.04;
        let height = em
            * if group {
                0.19
            } else if segment {
                0.33
            } else {
                0.30
            };
        let extent = height - thickness;
        let center = if segment {
            extent * 0.5
        } else if under {
            0.0
        } else {
            extent
        };
        let text = c.to_string();
        let mut value = MathBox {
            width,
            height,
            sources: vec![SourceRun {
                output: Span {
                    start: 0,
                    end: text.len(),
                },
                origin,
                linear: false,
            }],
            text,
            ..MathBox::default()
        };
        let rule = |x, y, width, height| MathRule {
            x,
            y,
            width,
            height,
            color: self.color,
        };
        // Round the ends of a group without increasing the part count for long bases.
        const STEPS: usize = 16;
        let parts = if group { 1 + 2 * STEPS } else { 3 };
        let remaining = self
            .remaining_stretch_parts
            .get()
            .checked_sub(parts)
            .ok_or_else(|| self.error(origin, "mathematical accent part limit exceeded"))?;
        self.remaining_stretch_parts.set(remaining);
        value.rules.reserve_exact(parts);
        if group {
            let radius = (width * 0.45).min(em * 0.4);
            value
                .rules
                .push(rule(radius, center, width - 2.0 * radius, thickness));
            let step = radius / STEPS as f32;
            let curve = |i| {
                let t = 1.0 - i as f32 / STEPS as f32;
                let rise = extent * t * t;
                if under { rise } else { extent - rise }
            };
            for i in 0..STEPS {
                let start = curve(i);
                let end = curve(i + 1);
                let x = i as f32 * step;
                for x in [x, width - x - step] {
                    value.rules.push(rule(
                        x,
                        start.min(end),
                        step + thickness * 0.15,
                        thickness + (end - start).abs(),
                    ));
                }
            }
        } else {
            value.rules.push(rule(0.0, center, width, thickness));
            for x in [0.0, width - thickness] {
                value.rules.push(rule(x, 0.0, thickness, height));
            }
        }
        Ok(value)
    }

    fn brace(width: f32, em: f32, under: bool, origin: Origin, color: Option<RgbColor>) -> MathBox {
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
                color,
            });
        }
        value
    }
}
