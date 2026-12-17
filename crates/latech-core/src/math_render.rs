//! Browser-oriented rendering with the same executed tokens and boxes as PDF.
use std::{borrow::Cow, collections::BTreeMap, fmt::Write, sync::OnceLock};

use crate::math::{escape_xml, parse_with_display};
use crate::tex::NativeMathCapture;
use crate::{CompileError, Font, Origin, SourceMap, Span, TexEngine};

/// Math input is a bare TeX expression, optionally preceded by native macro
/// definitions. Display mode controls fraction sizes and operator limits.
#[derive(Debug, Clone, Copy, Default)]
pub struct MathOptions {
    pub display_mode: bool,
}

/// Dimensions are em units above and below the expression's baseline.
/// SVG contains native glyph outline paths and UTF-8 source ranges on glyphs.
/// MathML retains fractions, scripts, roots, tables, and operator semantics.
#[derive(Debug)]
pub struct MathOutput {
    pub svg: String,
    pub mathml: String,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub source_map: SourceMap,
}

/// Execute native TeX macros and render a bare math expression. No filesystem,
/// subprocess, package loader, network, or browser dependency is involved.
pub fn render_math(source: &str, options: MathOptions) -> Result<MathOutput, CompileError> {
    let font = Font::bundled().map_err(|message| CompileError {
        span: Span {
            start: 0,
            end: source.len(),
        },
        message: format!("bundled math font: {message}"),
        notes: Vec::new(),
    })?;
    static GLYPHS: OnceLock<Box<[OnceLock<SvgGlyph>]>> = OnceLock::new();
    let cache = GLYPHS.get_or_init(|| (0..font.glyph_count()).map(|_| OnceLock::new()).collect());
    render_svg(source, options, font, cache)
}

/// Reuse a parsed native TrueType font across expressions. Font permission,
/// coverage, and glyph bounds checks are the same as the article compiler's.
pub fn render_math_with_font(
    source: &str,
    options: MathOptions,
    font: &Font<'_>,
) -> Result<MathOutput, CompileError> {
    render_svg(source, options, font, &[])
}

#[derive(Clone)]
struct SvgGlyph {
    points: usize,
    bounds: Option<[f32; 4]>,
    path: String,
}

fn render_svg(
    source: &str,
    options: MathOptions,
    font: &Font<'_>,
    cache: &[OnceLock<SvgGlyph>],
) -> Result<MathOutput, CompileError> {
    if source.len() > 8 * 1024 * 1024 {
        return Err(CompileError {
            span: Span { start: 0, end: 0 },
            message: "mathematical source limit of 8 MiB exceeded".into(),
            notes: Vec::new(),
        });
    }
    let mut engine = TexEngine::new(source);
    let em = 10 * 65536;
    let ex = font.x_height().map(|height| {
        (em as f64 * f64::from(height) / f64::from(font.units_per_em())).round() as i64
    });
    engine.set_measurement_font_optional(em, ex)?;
    let mut tokens = Vec::new();
    let mut capture = NativeMathCapture::bare();
    while let Some(token) = engine.next_with_explicit_groups(true)? {
        capture.validate(&engine, token)?;
        if tokens.len() >= 262_144 {
            return Err(engine
                .source_map()
                .error(token.origin, "math SVG executed token limit exceeded"));
        }
        tokens.push(token);
    }
    let value = parse_with_display(
        &tokens,
        engine.source_map(),
        font,
        options.display_mode,
        capture.has_explicit_groups(),
    )?;
    let source_map = engine.into_source_map();
    let display = if options.display_mode {
        "block"
    } else {
        "inline"
    };
    let escaped_source = escape_xml(source);
    let mathml = format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"{display}\"><semantics>{}<annotation encoding=\"application/x-tex\">{escaped_source}</annotation></semantics></math>",
        value.mathml,
    );
    // Decode each used glyph once. Definitions avoid repeated contour data and
    // make rendering independent of browser font loading and text shaping.
    let mut glyphs = BTreeMap::new();
    let fallback = value.sources.first().map_or(
        Origin {
            span: Span {
                start: 0,
                end: source.len(),
            },
            expansion: None,
        },
        |run| run.origin,
    );
    let mut point_count = 0_usize;
    let mut charge_points = |points| {
        point_count += points;
        if point_count > 2 * 1024 * 1024 {
            return Err(source_map.error(fallback, "math SVG outline point limit exceeded"));
        }
        Ok(())
    };
    let mut path_bytes = 0_usize;
    if value.rules.len() > 16_384 {
        return Err(source_map.error(fallback, "math SVG rule limit exceeded"));
    }
    if value.pieces.len() > 16_384 {
        return Err(source_map.error(fallback, "math SVG glyph limit exceeded"));
    }
    for piece in &value.pieces {
        if let std::collections::btree_map::Entry::Vacant(entry) = glyphs.entry(piece.glyph_id) {
            let slot = cache.get(usize::from(piece.glyph_id));
            let glyph = if let Some(cached) = slot.and_then(OnceLock::get) {
                charge_points(cached.points)?;
                Cow::Borrowed(cached)
            } else {
                let outline = font.outline(piece.glyph_id).map_err(|message| {
                    source_map.error(piece.origin, format!("math glyph outline: {message}"))
                })?;
                let points = outline.point_count();
                charge_points(points)?;
                let glyph = SvgGlyph {
                    points,
                    bounds: (!outline.is_empty()).then_some(outline.bounds),
                    path: outline.svg_path(),
                };
                match slot {
                    Some(slot) => Cow::Borrowed(slot.get_or_init(|| glyph)),
                    None => Cow::Owned(glyph),
                }
            };
            path_bytes += glyph.path.len();
            if path_bytes > 32 * 1024 * 1024 {
                return Err(source_map.error(fallback, "math SVG path byte limit exceeded"));
            }
            entry.insert(glyph);
        }
    }
    // Content-derived IDs allow multiple standalone SVGs and different fonts in
    // one HTML document without sharing a glyph definition accidentally.
    let mut signature = 0xcbf2_9ce4_8422_2325_u64;
    for (id, glyph) in &glyphs {
        let path = &glyph.path;
        for byte in id.to_le_bytes().into_iter().chain(path.bytes()) {
            signature = (signature ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    let units = f32::from(font.units_per_em());
    let width = value.width.max(0.01);
    let total = (value.height + value.depth).max(0.01);
    let margin = 0.04;
    let (mut left, mut right, mut top, mut bottom) = (0.0_f32, width, 0.0_f32, total);
    for piece in &value.pieces {
        if let Some(bounds) = glyphs[&piece.glyph_id].bounds {
            let shear = if piece.italic { 0.2 } else { 0.0 };
            let bold = if piece.bold { piece.size * 0.0125 } else { 0.0 };
            for x in [bounds[0], bounds[2]] {
                for y in [bounds[1], bounds[3]] {
                    let ink_x = piece.x + (x + shear * y) * piece.size / units * piece.x_scale;
                    let ink_y = value.height - piece.y - y * piece.size * piece.y_scale / units;
                    // SVG's miter joins can extend up to four radii. The
                    // affine shear also contributes horizontal overhang.
                    let horizontal = bold * piece.x_scale.abs() * (1.0 + shear.abs()) * 4.0;
                    let vertical = bold * piece.y_scale.abs() * 4.0;
                    left = left.min(ink_x - horizontal);
                    right = right.max(ink_x + horizontal);
                    top = top.min(ink_y - vertical);
                    bottom = bottom.max(ink_y + vertical);
                }
            }
        }
    }
    for rule in &value.rules {
        left = left.min(rule.x);
        right = right.max(rule.x + rule.width);
        top = top.min(value.height - rule.y - rule.height);
        bottom = bottom.max(value.height - rule.y);
    }
    left -= margin;
    right += margin;
    top -= margin;
    bottom += margin;
    let svg_width = right - left;
    let svg_height = bottom - top;
    let mut svg = String::with_capacity(path_bytes + value.pieces.len() * 300 + 1024);
    write!(svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}em\" height=\"{}em\" viewBox=\"{} {} {} {}\" role=\"img\" aria-label=\"{}\" style=\"vertical-align:-{}em\"><defs>",
        Fixed::<5>(svg_width), Fixed::<5>(svg_height), Fixed::<5>(left), Fixed::<5>(top),
        Fixed::<5>(svg_width), Fixed::<5>(svg_height), escaped_source, Fixed::<5>(bottom - value.height),
    ).expect("writing to String cannot fail");
    let signature = format!("{signature:016x}");
    for (id, glyph) in &glyphs {
        write!(svg, "<path id=\"latech-{signature}-{id}\" d=\"").expect("String write");
        svg.push_str(&glyph.path);
        svg.push_str("\"/>");
    }
    svg.push_str("</defs><g fill=\"currentColor\">");
    let mut previous_scale = None;
    for piece in &value.pieces {
        let origin = piece.origin;
        let call = call_origin(origin, &source_map);
        if piece.x_scale == 1.0 && piece.y_scale == 1.0 {
            svg.push_str(if piece.italic {
                "<g transform=\"matrix(1.00000 0 -0.20000 1.00000 "
            } else {
                "<g transform=\"matrix(1.00000 0 0.00000 1.00000 "
            });
        } else {
            let shear = if piece.italic {
                -0.2 * piece.x_scale
            } else {
                0.0
            };
            write!(
                svg,
                "<g transform=\"matrix({} 0 {} {} ",
                Fixed::<5>(piece.x_scale),
                Fixed::<5>(shear),
                Fixed::<5>(piece.y_scale),
            )
            .expect("String write");
        }
        write!(
            svg,
            "{} {})\" data-source-start=\"{}\" data-source-end=\"{}\" data-origin-start=\"{}\" data-origin-end=\"{}\"",
            Fixed::<5>(piece.x),
            Fixed::<5>(value.height - piece.y),
            call.span.start, call.span.end, origin.span.start, origin.span.end
        )
        .expect("String write");
        if let Some(color) = piece.color {
            write!(svg, " fill=\"{color}\" color=\"{color}\"").expect("String write");
        }
        svg.push('>');
        if glyphs[&piece.glyph_id].bounds.is_some() {
            let scale = piece.size / units;
            write!(svg, "<use href=\"#latech-{signature}-{}\"", piece.glyph_id)
                .expect("String write");
            if let Some((bits, start, end)) = previous_scale
                && bits == scale.to_bits()
            {
                svg.extend_from_within(start..end);
            } else {
                let start = svg.len();
                write!(
                    svg,
                    " transform=\"translate(0.00000 0) scale({} {})\"",
                    Fixed::<8>(scale),
                    Fixed::<8>(-scale)
                )
                .expect("String write");
                previous_scale = Some((scale.to_bits(), start, svg.len()));
            }
            if piece.bold {
                write!(svg,
                    " stroke=\"currentColor\" stroke-width=\"{}\" stroke-linejoin=\"miter\" stroke-miterlimit=\"4\" paint-order=\"stroke fill\"",
                    Fixed::<5>(units * 0.025)
                ).expect("String write");
            }
            svg.push_str("/>");
        }
        svg.push_str("</g>");
    }
    for rule in &value.rules {
        write!(
            svg,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            Fixed::<5>(rule.x),
            Fixed::<5>(value.height - rule.y - rule.height),
            Fixed::<5>(rule.width),
            Fixed::<5>(rule.height),
        )
        .expect("writing to String cannot fail");
        if let Some(color) = rule.color {
            write!(svg, " fill=\"{color}\"").expect("String write");
        }
        svg.push_str("/>");
    }
    svg.push_str("</g></svg>");
    Ok(MathOutput {
        svg,
        mathml,
        width: value.width,
        height: value.height,
        depth: value.depth,
        source_map,
    })
}

fn call_origin(mut origin: Origin, map: &SourceMap) -> Origin {
    for _ in 0..map.expansions.len() {
        let Some(trace) = origin
            .expansion
            .and_then(|id| map.expansions.get(id as usize))
        else {
            break;
        };
        origin = trace.call;
    }
    origin
}

// Scaling a binary32 significand by 10^5 or 10^8 fits exactly in binary64.
// Rust's fixed precision display rounds ties to even and preserves negative zero.
struct Fixed<const DIGITS: usize>(f32);

impl<const DIGITS: usize> std::fmt::Display for Fixed<DIGITS> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const {
            assert!(DIGITS == 5 || DIGITS == 8);
        }
        let scaled =
            (f64::from(self.0.abs()) * f64::from(10u32.pow(DIGITS as u32))).round_ties_even();
        if !scaled.is_finite() || scaled > f64::from(u32::MAX) {
            return write!(f, "{:.*}", DIGITS, self.0);
        }
        let mut n = scaled as u32;
        let mut buf = [b'0'; 12];
        let point = buf.len() - DIGITS - 1;
        for digit in buf[point + 1..].iter_mut().rev() {
            *digit += (n % 10) as u8;
            n /= 10;
        }
        buf[point] = b'.';
        let mut start = point;
        loop {
            start -= 1;
            buf[start] += (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        if self.0.is_sign_negative() {
            start -= 1;
            buf[start] = b'-';
        }
        f.write_str(str::from_utf8(&buf[start..]).expect("decimal digits"))
    }
}

#[cfg(test)]
mod tests {
    use super::Fixed;

    #[test]
    fn svg_decimal_matches_standard_rounding_across_exponents() {
        for value in (0u32..=255)
            .flat_map(|exp| {
                [0, 1, 0x123456, 0x7fffff].map(|mantissa| f32::from_bits(exp << 23 | mantissa))
            })
            .chain([
                0.015625,
                0.046875,
                0.001953125,
                0.005859375,
                42949.67,
                42.94967,
                0.000005,
            ])
        {
            for x in [value, -value, value.next_up(), value.next_down()] {
                assert_eq!(Fixed::<5>(x).to_string(), format!("{x:.5}"));
                assert_eq!(Fixed::<8>(x).to_string(), format!("{x:.8}"));
            }
        }
    }
}
