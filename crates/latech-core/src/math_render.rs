//! Browser-oriented rendering with the same executed tokens and boxes as PDF.
use crate::glyph_cache::{CachedGlyph, SIGNATURE_SEED, UsedGlyphs};
use crate::math::text::Text;
use crate::math::{Expression, escape_xml, lay_out};
use crate::tex::NativeMathCapture;
use crate::tex::plain_math::{PlainMath, tokenize};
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
    render_math_format_with_font(source, options, font, MathFormat::Both)
}

/// Reuse a parsed native TrueType font across expressions. Font permission,
/// coverage, and glyph bounds checks are the same as the article compiler's.
pub fn render_math_with_font(
    source: &str,
    options: MathOptions,
    font: &Font<'_>,
) -> Result<MathOutput, CompileError> {
    render_math_format_with_font(source, options, font, MathFormat::Both)
}

/// Executes a bare expression and lays it out. `output` names the renderer in
/// its token limit error.
pub(crate) fn lay_out_source(
    source: &str,
    font: &Font<'_>,
    display: bool,
    output: &str,
) -> Result<(Expression, SourceMap), CompileError> {
    const MAX_TOKENS: usize = 262_144;
    let em = 10 * 65536;
    let ex = font.x_height().map(|height| {
        (em as f64 * f64::from(height) / f64::from(font.units_per_em())).round() as i64
    });
    // Only executed assignments read the measurement font, but selecting it
    // also checks its size.
    if (0..1 << 30).contains(&ex.unwrap_or(0))
        && let Some(PlainMath { tokens, source_map }) = tokenize(source)
    {
        let value = lay_out(&tokens, &source_map, font, display, false)?;
        return Ok((value, source_map));
    }
    let mut engine = TexEngine::new(source);
    engine.set_measurement_font_optional(em, ex)?;
    let mut tokens = Vec::with_capacity(source.len().min(1024));
    let mut capture = NativeMathCapture::bare();
    while let Some(token) = engine.next_with_explicit_groups(true)? {
        capture.validate(&engine, token)?;
        if tokens.len() >= MAX_TOKENS {
            return Err(engine.source_map().error(
                token.origin,
                format!("math {output} executed token limit exceeded"),
            ));
        }
        tokens.push(token);
    }
    let value = lay_out(
        &tokens,
        engine.source_map(),
        font,
        display,
        capture.has_explicit_groups(),
    )?;
    Ok((value, engine.into_source_map()))
}

/// Text to emit for a bare math expression.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MathFormat {
    Svg,
    Mathml,
    Both,
}

/// Render only the selected text. The other string stays empty. Both formats
/// validate the same glyph outlines and enforce the same resource limits.
pub fn render_math_format_with_font(
    source: &str,
    options: MathOptions,
    font: &Font<'_>,
    format: MathFormat,
) -> Result<MathOutput, CompileError> {
    if source.len() > 8 * 1024 * 1024 {
        return Err(CompileError {
            span: Span { start: 0, end: 0 },
            message: "mathematical source limit of 8 MiB exceeded".into(),
            notes: Vec::new(),
        });
    }
    let (value, source_map) = lay_out_source(source, font, options.display_mode, "SVG")?;
    let escaped_source = escape_xml(source);
    let mathml = match format {
        MathFormat::Svg => String::new(),
        _ => value.mathml(options.display_mode, &escaped_source),
    };
    let fallback = value.first_origin().unwrap_or(Origin {
        span: Span {
            start: 0,
            end: source.len(),
        },
        expansion: None,
    });
    let (pieces, rules) = (value.pieces(), value.rules());
    if rules.len() > 16_384 {
        return Err(source_map.error(fallback, "math SVG rule limit exceeded"));
    }
    if pieces.len() > 16_384 {
        return Err(source_map.error(fallback, "math SVG glyph limit exceeded"));
    }
    // Decode each used glyph once. Definitions avoid repeated contour data and
    // make rendering independent of browser font loading and text shaping.
    let mut glyphs = UsedGlyphs::new(pieces.len());
    let mut point_count = 0_usize;
    let mut path_bytes = 0_usize;
    let units = f32::from(font.units_per_em());
    let height = value.height();
    let width = value.width().max(0.01);
    let total = (height + value.depth()).max(0.01);
    let margin = 0.04;
    let (mut left, mut right, mut top, mut bottom) = (0.0_f32, width, 0.0_f32, total);
    for piece in pieces {
        let glyph = glyphs.get_or_insert(piece.glyph_id, || {
            let glyph = font.cached_glyph(piece.glyph_id).map_err(|message| {
                source_map.error(piece.origin, format!("math glyph outline: {message}"))
            })?;
            point_count += glyph.points;
            if point_count > 2 * 1024 * 1024 {
                return Err(source_map.error(fallback, "math SVG outline point limit exceeded"));
            }
            path_bytes += glyph.path().len();
            if path_bytes > 32 * 1024 * 1024 {
                return Err(source_map.error(fallback, "math SVG path byte limit exceeded"));
            }
            Ok(glyph)
        })?;
        if format != MathFormat::Mathml && !glyph.empty {
            let bounds = glyph.outline.bounds;
            let shear = if piece.italic { 0.2 } else { 0.0 };
            let bold = if piece.bold { piece.size * 0.0125 } else { 0.0 };
            for x in [bounds[0], bounds[2]] {
                for y in [bounds[1], bounds[3]] {
                    let ink_x = piece.x + (x + shear * y) * piece.size / units * piece.x_scale;
                    let ink_y = height - piece.y - y * piece.size * piece.y_scale / units;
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
    if format == MathFormat::Mathml {
        return Ok(MathOutput {
            svg: String::new(),
            mathml,
            width: value.width(),
            height,
            depth: value.depth(),
            source_map,
        });
    }
    for rule in rules {
        left = left.min(rule.x);
        right = right.max(rule.x + rule.width);
        top = top.min(height - rule.y - rule.height);
        bottom = bottom.max(height - rule.y);
    }
    left -= margin;
    right += margin;
    top -= margin;
    bottom += margin;
    let svg_width = right - left;
    let svg_height = bottom - top;
    // Content-derived IDs allow multiple standalone SVGs and different fonts in
    // one HTML document without sharing a glyph definition accidentally.
    let mut definitions: Vec<&CachedGlyph> = glyphs.iter().collect();
    definitions.sort_unstable_by_key(|glyph| glyph.id());
    let signature = definitions
        .iter()
        .fold(SIGNATURE_SEED, |signature, glyph| glyph.sign(signature));
    let signature = format!("latech-{signature:016x}-");
    let mut svg = Text::with_capacity(
        path_bytes
            + definitions.len() * 64
            + pieces.len() * 300
            + rules.len() * 96
            + escaped_source.len()
            + 1024,
    );
    svg.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
    svg.push_decimal::<5>(svg_width);
    svg.push_str("em\" height=\"");
    svg.push_decimal::<5>(svg_height);
    svg.push_str("em\" viewBox=\"");
    for coordinate in [left, top, svg_width] {
        svg.push_decimal::<5>(coordinate);
        svg.push(' ');
    }
    svg.push_decimal::<5>(svg_height);
    svg.push_str("\" role=\"img\" aria-label=\"");
    svg.push_str(&escaped_source);
    svg.push_str("\" style=\"vertical-align:-");
    svg.push_decimal::<5>(bottom - height);
    svg.push_str("em\"><defs>");
    for glyph in definitions {
        svg.push_str("<path id=\"");
        svg.push_str(&signature);
        svg.push_integer(usize::from(glyph.id()));
        svg.push_str("\" d=\"");
        svg.push_str(glyph.path());
        svg.push_str("\"/>");
    }
    svg.push_str("</defs><g fill=\"currentColor\">");
    let mut previous_scale = None;
    for piece in pieces {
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
            svg.push_str("<g transform=\"matrix(");
            svg.push_decimal::<5>(piece.x_scale);
            svg.push_str(" 0 ");
            svg.push_decimal::<5>(shear);
            svg.push(' ');
            svg.push_decimal::<5>(piece.y_scale);
            svg.push(' ');
        }
        svg.push_decimal::<5>(piece.x);
        svg.push(' ');
        svg.push_decimal::<5>(height - piece.y);
        svg.push_str(")\" data-source-start=\"");
        svg.push_integer(call.span.start);
        svg.push_str("\" data-source-end=\"");
        svg.push_integer(call.span.end);
        svg.push_str("\" data-origin-start=\"");
        svg.push_integer(origin.span.start);
        svg.push_str("\" data-origin-end=\"");
        svg.push_integer(origin.span.end);
        svg.push('"');
        if let Some(color) = piece.color {
            svg.push_str(" fill=\"");
            color.push_to(&mut svg);
            svg.push_str("\" color=\"");
            color.push_to(&mut svg);
            svg.push('"');
        }
        svg.push('>');
        if !glyphs.get(piece.glyph_id).empty {
            let scale = piece.size / units;
            svg.push_str("<use href=\"#");
            svg.push_str(&signature);
            svg.push_integer(usize::from(piece.glyph_id));
            svg.push('"');
            if let Some((bits, start, end)) = previous_scale
                && bits == scale.to_bits()
            {
                svg.repeat(start, end);
            } else {
                let start = svg.len();
                svg.push_str(" transform=\"translate(0.00000 0) scale(");
                svg.push_decimal::<8>(scale);
                svg.push(' ');
                svg.push_decimal::<8>(-scale);
                svg.push_str(")\"");
                previous_scale = Some((scale.to_bits(), start, svg.len()));
            }
            if piece.bold {
                svg.push_str(" stroke=\"currentColor\" stroke-width=\"");
                svg.push_decimal::<5>(units * 0.025);
                svg.push_str(
                    "\" stroke-linejoin=\"miter\" stroke-miterlimit=\"4\" paint-order=\"stroke fill\"",
                );
            }
            svg.push_str("/>");
        }
        svg.push_str("</g>");
    }
    for rule in rules {
        svg.push_str("<rect x=\"");
        svg.push_decimal::<5>(rule.x);
        svg.push_str("\" y=\"");
        svg.push_decimal::<5>(height - rule.y - rule.height);
        svg.push_str("\" width=\"");
        svg.push_decimal::<5>(rule.width);
        svg.push_str("\" height=\"");
        svg.push_decimal::<5>(rule.height);
        svg.push('"');
        if let Some(color) = rule.color {
            svg.push_str(" fill=\"");
            color.push_to(&mut svg);
            svg.push('"');
        }
        svg.push_str("/>");
    }
    svg.push_str("</g></svg>");
    Ok(MathOutput {
        svg: svg.finish(),
        mathml,
        width: value.width(),
        height,
        depth: value.depth(),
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
