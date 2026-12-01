//! Browser-oriented rendering with the same executed tokens and boxes as PDF.
use std::{collections::BTreeMap, fmt::Write};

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
    render_math_with_font(source, options, font)
}

/// Reuse a parsed native TrueType font across expressions. Font permission,
/// coverage, and glyph bounds checks are the same as the article compiler's.
pub fn render_math_with_font(
    source: &str,
    options: MathOptions,
    font: &Font<'_>,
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
    while let Some(token) = engine.next()? {
        capture.validate(&engine, token)?;
        if tokens.len() >= 262_144 {
            return Err(engine
                .source_map()
                .error(token.origin, "math SVG executed token limit exceeded"));
        }
        tokens.push(token);
    }
    let value = parse_with_display(&tokens, engine.source_map(), font, options.display_mode)?;
    let source_map = engine.into_source_map();
    let display = if options.display_mode {
        "block"
    } else {
        "inline"
    };
    let mathml = format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"{display}\"><semantics>{}<annotation encoding=\"application/x-tex\">{}</annotation></semantics></math>",
        value.mathml,
        escape_xml(source),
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
    let mut glyph_count = 0_usize;
    let mut point_count = 0_usize;
    let mut path_bytes = 0_usize;
    if value.rules.len() > 16_384 {
        return Err(source_map.error(fallback, "math SVG rule limit exceeded"));
    }
    for piece in &value.pieces {
        for c in value.text[piece.range.start..piece.range.end].chars() {
            glyph_count += 1;
            if glyph_count > 16_384 {
                return Err(source_map.error(fallback, "math SVG glyph limit exceeded"));
            }
            let glyph = font.glyph(c).expect("math frontend validated glyph");
            if let std::collections::btree_map::Entry::Vacant(entry) = glyphs.entry(glyph.id) {
                let outline = font.outline(glyph.id).map_err(|message| {
                    source_map.error(
                        value.sources.first().map_or(
                            Origin {
                                span: Span {
                                    start: 0,
                                    end: source.len(),
                                },
                                expansion: None,
                            },
                            |run| run.origin,
                        ),
                        format!("math glyph outline: {message}"),
                    )
                })?;
                point_count += outline.point_count();
                if point_count > 2 * 1024 * 1024 {
                    return Err(source_map.error(fallback, "math SVG outline point limit exceeded"));
                }
                let path = outline.svg_path();
                path_bytes += path.len();
                if path_bytes > 32 * 1024 * 1024 {
                    return Err(source_map.error(fallback, "math SVG path byte limit exceeded"));
                }
                entry.insert((outline, path));
            }
        }
    }
    // Content-derived IDs allow multiple standalone SVGs and different fonts in
    // one HTML document without sharing a glyph definition accidentally.
    let mut signature = 0xcbf2_9ce4_8422_2325_u64;
    for (id, (_, path)) in &glyphs {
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
        let mut advance = 0.0;
        for c in value.text[piece.range.start..piece.range.end].chars() {
            let glyph = font.glyph(c).expect("validated glyph");
            let outline = &glyphs[&glyph.id].0;
            if !outline.is_empty() {
                let shear = if piece.italic { 0.2 } else { 0.0 };
                let bold = if piece.bold { piece.size * 0.0125 } else { 0.0 };
                for x in [outline.bounds[0], outline.bounds[2]] {
                    for y in [outline.bounds[1], outline.bounds[3]] {
                        let ink_x = piece.x
                            + (advance + (x + shear * y) * piece.size / units) * piece.x_scale;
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
            advance += f32::from(glyph.advance) * piece.size / units;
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
    let mut svg = String::with_capacity(path_bytes + value.text.len() * 200 + 1024);
    write!(svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{svg_width:.5}em\" height=\"{svg_height:.5}em\" viewBox=\"{left:.5} {top:.5} {svg_width:.5} {svg_height:.5}\" role=\"img\" aria-label=\"{}\" style=\"vertical-align:-{:.5}em\"><defs>",
        escape_xml(source), bottom - value.height,
    ).expect("writing to String cannot fail");
    for (id, (_, path)) in &glyphs {
        write!(
            svg,
            "<path id=\"latech-{signature:016x}-{id}\" d=\"{path}\"/>"
        )
        .expect("String write");
    }
    svg.push_str("</defs><g fill=\"currentColor\">");
    let mut source_cursor = 0;
    for piece in &value.pieces {
        while value
            .sources
            .get(source_cursor)
            .is_some_and(|run| run.output.end <= piece.range.start)
        {
            source_cursor += 1;
        }
        let origin = value
            .sources
            .get(source_cursor)
            .filter(|run| run.output.start <= piece.range.start)
            .map(|run| run.origin);
        let provenance = origin.map_or_else(String::new, |origin| {
            let call = call_origin(origin, &source_map);
            format!(" data-source-start=\"{}\" data-source-end=\"{}\" data-origin-start=\"{}\" data-origin-end=\"{}\"", call.span.start, call.span.end, origin.span.start, origin.span.end)
        });
        let shear = if piece.italic {
            -0.2 * piece.x_scale
        } else {
            0.0
        };
        write!(
            svg,
            "<g transform=\"matrix({:.5} 0 {shear:.5} {:.5} {:.5} {:.5})\"{provenance}>",
            piece.x_scale,
            piece.y_scale,
            piece.x,
            value.height - piece.y
        )
        .expect("String write");
        let bold = if piece.bold {
            format!(
                " stroke=\"currentColor\" stroke-width=\"{:.5}\" stroke-linejoin=\"miter\" stroke-miterlimit=\"4\" paint-order=\"stroke fill\"",
                units * 0.025
            )
        } else {
            String::new()
        };
        let scale = piece.size / units;
        let mut advance = 0.0;
        for c in value.text[piece.range.start..piece.range.end].chars() {
            let glyph = font.glyph(c).expect("validated glyph");
            if !glyphs[&glyph.id].0.is_empty() {
                write!(svg, "<use href=\"#latech-{signature:016x}-{}\" transform=\"translate({advance:.5} 0) scale({scale:.8} {:.8})\"{bold}/>", glyph.id, -scale).expect("String write");
            }
            advance += f32::from(glyph.advance) * scale;
        }
        svg.push_str("</g>");
    }
    for rule in &value.rules {
        write!(
            svg,
            "<rect x=\"{:.5}\" y=\"{:.5}\" width=\"{:.5}\" height=\"{:.5}\"/>",
            rule.x,
            value.height - rule.y - rule.height,
            rule.width,
            rule.height,
        )
        .expect("writing to String cannot fail");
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
