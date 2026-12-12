use super::{
    Atom, Class, CompileError, Font, MathBox, MathDirection, MathRule, Origin, Parser,
    StretchRequest,
};

pub(super) const COMMANDS: &[(&str, char)] = &[
    ("xleftarrow", '←'),
    ("xrightarrow", '→'),
    ("xLeftarrow", '⇐'),
    ("xRightarrow", '⇒'),
    ("xleftrightarrow", '↔'),
    ("xLeftrightarrow", '⇔'),
    ("xhookleftarrow", '↩'),
    ("xhookrightarrow", '↪'),
    ("xmapsto", '↦'),
    ("xrightharpoondown", '⇁'),
    ("xrightharpoonup", '⇀'),
    ("xleftharpoondown", '↽'),
    ("xleftharpoonup", '↼'),
    ("xrightleftharpoons", '⇌'),
    ("xleftrightharpoons", '⇋'),
    ("xlongequal", '='),
    ("xtwoheadrightarrow", '↠'),
    ("xtwoheadleftarrow", '↞'),
    ("xtofrom", '⇄'),
];

impl Parser<'_, '_> {
    pub(super) fn labeled_arrow(
        &mut self,
        symbol: char,
        origin: Origin,
    ) -> Result<Atom, CompileError> {
        let style = self.style.script();
        let mut lower = self.optional_argument(style, origin, "unclosed lower arrow label")?;
        let mut upper = self.argument_style(style)?;
        let Some(font) = self.font else {
            return Ok(Atom::new(MathBox::default(), Class::Rel));
        };
        let em = self.style.em();
        let mut target = 1.75 * em;
        for label in std::iter::once(&mut upper).chain(&mut lower) {
            target = target.max(label.width + 0.6 * em);
            label.mathml = format!(
                "<mpadded width=\"+0.6em\" lspace=\"0.3em\">{}</mpadded>",
                label.mathml
            );
        }
        let authored = if font.glyph(symbol).is_some() {
            self.font_stretch(StretchRequest {
                semantic: symbol,
                preferred: symbol,
                origin,
                direction: MathDirection::Horizontal,
                target,
                em,
            })?
        } else {
            None
        };
        let (mut body, center) = if let Some(body) = authored {
            let center = body.height / 2.0;
            (body, center)
        } else {
            self.arrow_glyph(font, symbol, origin, target)?
        };
        if body.width > 0.0 && body.width < target {
            let scale = target / body.width;
            body = body.stretch(scale, 1.0);
        }
        let mut base = MathBox {
            width: body.width,
            mathml: format!(
                "<mo stretchy=\"true\" minsize=\"3.0em\" lspace=\"0em\" rspace=\"0em\">{symbol}</mo>"
            ),
            ..Default::default()
        };
        base.place(body, 0.0, self.axis_height() - center);
        Ok(Atom::new(
            self.scripts(base, Some(upper), lower, true),
            Class::Rel,
        ))
    }

    fn arrow_glyph(
        &self,
        font: &Font<'_>,
        symbol: char,
        origin: Origin,
        target: f32,
    ) -> Result<(MathBox, f32), CompileError> {
        let base = match symbol {
            '↠' | '↪' if font.glyph(symbol).is_none() => '→',
            '↞' | '↩' if font.glyph(symbol).is_none() => '←',
            _ => symbol,
        };
        let mut body = self.glyph(base, origin, Class::Rel)?;
        let [piece] = body.pieces.as_mut_slice() else {
            let center = (body.height - body.depth) / 2.0;
            return Ok((body, center));
        };
        let [left, bottom, right, top] = self.glyph_bounds(font, piece.glyph_id, origin)?;
        let em = self.style.em();
        let center = (top + bottom) * em / 2.0;
        if !matches!(base, '←' | '→') {
            return Ok((body, center));
        }

        // Extend the shaft without widening the arrowhead. The extra glyphs
        // in a composite share one source character and one raster coverage.
        let rightward = base == '→';
        let edge = 0.06 * em;
        let extra = if base != symbol { 0.22 * em } else { 0.0 };
        let width = target.max((right - left) * em + 2.0 * edge + extra);
        let tail = if rightward {
            edge + extra
        } else {
            width - edge - extra
        };
        piece.x = if rightward {
            width - edge - right * em
        } else {
            edge - left * em
        };
        let stem = piece.x + if rightward { left } else { right } * em;
        let thickness = 0.05 * em;
        body.rules.push(MathRule {
            x: tail.min(stem) - thickness * 0.25,
            y: center - thickness / 2.0,
            width: (stem - tail).abs() + thickness / 2.0,
            height: thickness,
            color: self.color,
        });
        body.width = width;
        if base != symbol {
            body.text = symbol.to_string();
            piece.assembled = true;
            let mut other = piece.clone();
            if matches!(symbol, '↠' | '↞') {
                other.x += if rightward { -extra } else { extra };
            } else {
                let hook = if rightward { '⊂' } else { '⊃' };
                let glyph = font
                    .glyph(hook)
                    .ok_or_else(|| self.error(origin, "missing arrow hook glyph"))?;
                let [x0, y0, x1, y1] = self.glyph_bounds(font, glyph.id, origin)?;
                if x1 <= x0 || y1 <= y0 {
                    return Err(self.error(origin, "invalid arrow hook bounds"));
                }
                other.glyph_id = glyph.id;
                other.x_scale = 0.26 / (x1 - x0);
                other.y_scale = 0.26 / (y1 - y0);
                let tip = tail + if rightward { thickness } else { -thickness };
                other.x = tip - if rightward { x1 } else { x0 } * em * other.x_scale;
                other.y = center - thickness / 2.0 - y0 * em * other.y_scale;
                body.height = body.height.max(center + 0.26 * em);
            }
            body.pieces.push(other);
        }
        Ok((body, center))
    }
}
