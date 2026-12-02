//! Whole-expression native RGBA rendering from executed TeX math boxes.
//! Glyph contours are transformed before coverage is sampled; no browser,
//! font loader, SVG interpreter, bitmap scaling, or image library is involved.

use std::collections::BTreeMap;

use crate::font_outline::{Affine, PreparedOutline, RasterBudget, prepare_outline};
use crate::math::{MathPiece, escape_xml, parse_with_display};
use crate::tex::NativeMathCapture;
use crate::{CompileError, Font, Origin, RasterGlyph, RasterOptions, SourceMap, Span, TexEngine};

const MAX_SOURCE: usize = 8 * 1024 * 1024;
const MAX_DIMENSION: usize = 16_384;
const MAX_PIXELS: usize = 16 * 1024 * 1024;
const MAX_GLYPHS: usize = 16_384;
const MAX_TOKENS: usize = 262_144;
const MAX_RULES: usize = 16_384;
const MAX_POINTS: usize = 2 * 1024 * 1024;
const MAX_EDGES: usize = 2 * 1024 * 1024;
const MAX_WORK: usize = 256_000_000;

#[derive(Debug, Clone, Copy)]
pub struct RasterMathOptions {
    pub display_mode: bool,
    pub pixels_per_em: f32,
    pub color: [u8; 4],
    pub subpixel_rows: u8,
}

impl Default for RasterMathOptions {
    fn default() -> Self {
        Self {
            display_mode: false,
            pixels_per_em: 32.0,
            color: [0, 0, 0, 255],
            subpixel_rows: 8,
        }
    }
}

#[derive(Debug)]
pub struct RasterMathOutput {
    pub width: u32,
    pub height: u32,
    /// Baseline measured downward from the bitmap's top edge, in pixels.
    pub baseline: f32,
    /// Logical expression origin measured from the bitmap's left, in pixels.
    pub origin_x: f32,
    /// Top-to-bottom rows of straight-alpha red, green, blue, alpha pixels.
    pub rgba: Vec<u8>,
    pub mathml: String,
    pub source_map: SourceMap,
    /// Layout dimensions in em units, excluding additional ink bounds/padding.
    pub logical_width: f32,
    pub logical_height: f32,
    pub logical_depth: f32,
}

pub fn render_math_raster(
    source: &str,
    options: RasterMathOptions,
) -> Result<RasterMathOutput, CompileError> {
    let font = Font::bundled()
        .map_err(|message| error(source, format!("bundled math font: {message}")))?;
    render_math_raster_with_font(source, options, font)
}

pub fn render_math_raster_with_font(
    source: &str,
    options: RasterMathOptions,
    font: &Font<'_>,
) -> Result<RasterMathOutput, CompileError> {
    if source.len() > MAX_SOURCE {
        return Err(error(source, "mathematical source limit of 8 MiB exceeded"));
    }
    if !options.pixels_per_em.is_finite() || !(0.25..=4096.0).contains(&options.pixels_per_em) {
        return Err(error(
            source,
            "math raster pixels per em must be finite and between 0.25 and 4096",
        ));
    }
    if !(1..=16).contains(&options.subpixel_rows) {
        return Err(error(
            source,
            "math raster subpixel rows must be between 1 and 16",
        ));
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
        if tokens.len() >= MAX_TOKENS {
            return Err(engine
                .source_map()
                .error(token.origin, "math raster executed token limit exceeded"));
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
    let failure = |message: String| source_map.error(fallback, format!("math raster: {message}"));
    if value.rules.len() > MAX_RULES {
        return Err(failure("positioned rule limit exceeded".into()));
    }
    let mut budget = RasterBudget::new(MAX_WORK);
    let mut glyphs = BTreeMap::new();
    let mut draws = Vec::<(PreparedOutline, &MathPiece)>::new();
    let mut points = 0_usize;
    let mut edge_count = 0_usize;
    let pixels = options.pixels_per_em;
    let units = f32::from(font.units_per_em());
    let mut bounds = [
        0.0_f32,
        0.0,
        value.width.max(0.01) * pixels,
        (value.height + value.depth).max(0.01) * pixels,
    ];
    if value.pieces.len() > MAX_GLYPHS {
        return Err(failure("positioned glyph limit exceeded".into()));
    }
    for piece in &value.pieces {
        let origin = piece.origin;
        if let std::collections::btree_map::Entry::Vacant(entry) = glyphs.entry(piece.glyph_id) {
            let outline = font.outline(piece.glyph_id).map_err(|message| {
                source_map.error(origin, format!("math glyph outline: {message}"))
            })?;
            let new_points = outline.point_count();
            points = points.saturating_add(new_points);
            if points > MAX_POINTS {
                return Err(failure("unique glyph point limit exceeded".into()));
            }
            budget.charge(new_points).map_err(failure)?;
            entry.insert(outline);
        }
        let outline = &glyphs[&piece.glyph_id];
        let scale = piece.size / units * pixels;
        let transform = Affine {
            xx: scale * piece.x_scale,
            xy: if piece.italic {
                scale * piece.x_scale * 0.2
            } else {
                0.0
            },
            yx: 0.0,
            yy: -scale * piece.y_scale,
            dx: piece.x * pixels,
            dy: (value.height - piece.y) * pixels,
        };
        for radius in [piece.bold.then_some(units * 0.0125), Some(0.0)]
            .into_iter()
            .flatten()
        {
            let prepared =
                prepare_outline(outline, transform, radius, &mut budget).map_err(|message| {
                    source_map.error(origin, format!("math glyph raster: {message}"))
                })?;
            edge_count = edge_count.saturating_add(prepared.edge_count());
            if edge_count > MAX_EDGES {
                return Err(failure("prepared edge limit exceeded".into()));
            }
            if let Some(ink) = prepared.bounds() {
                extend(&mut bounds, ink);
                draws.push((prepared, piece));
            }
        }
    }
    for rule in &value.rules {
        if ![rule.x, rule.y, rule.width, rule.height]
            .iter()
            .all(|n| n.is_finite())
            || rule.width < 0.0
            || rule.height < 0.0
        {
            return Err(failure("invalid rule geometry".into()));
        }
        extend(
            &mut bounds,
            [
                rule.x * pixels,
                (value.height - rule.y - rule.height) * pixels,
                (rule.x + rule.width) * pixels,
                (value.height - rule.y) * pixels,
            ],
        );
    }
    // Retain logical spacing, including phantoms, and cover transformed ink and
    // complete mitered strokes. This padding matches the native SVG profile.
    let margin = pixels * 0.04;
    let left = (bounds[0] - margin).floor();
    let top = (bounds[1] - margin).floor();
    let right = (bounds[2] + margin).ceil();
    let bottom = (bounds[3] + margin).ceil();
    if ![left, top, right, bottom].iter().all(|n| n.is_finite()) {
        return Err(failure("non-finite canvas bounds".into()));
    }
    let width = (right - left) as usize;
    let height = (bottom - top) as usize;
    if width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS)
    {
        return Err(failure(
            "canvas dimensions exceed the 16384-side/16 Mi-pixel limit".into(),
        ));
    }
    budget.charge(width * height).map_err(failure)?;
    let mut rgba = vec![0_u8; width * height * 4];
    let paint_options = RasterOptions {
        pixels_per_em: pixels,
        color: options.color,
        subpixel_rows: options.subpixel_rows,
    };
    for draw in draws.chunk_by(|(_, a), (_, b)| a.assembled && b.assembled && a.range == b.range) {
        let (_, piece) = &draw[0];
        let raster_options = RasterOptions {
            color: piece
                .color
                .map_or(options.color, |color| color.rgba(options.color[3])),
            ..paint_options
        };
        let image = if let [(outline, _)] = draw {
            outline.rasterize(raster_options, &mut budget)
        } else {
            PreparedOutline::rasterize_assembly(
                draw.iter().map(|(outline, _)| outline),
                raster_options,
                &mut budget,
                MAX_DIMENSION,
                MAX_PIXELS,
            )
        }
        .map_err(|message| {
            source_map.error(piece.origin, format!("math glyph raster: {message}"))
        })?;
        blit(
            &mut rgba,
            width,
            height,
            &image,
            left as i32,
            top as i32,
            &mut budget,
        )
        .map_err(failure)?;
    }
    for rule in &value.rules {
        rectangle(
            &mut rgba,
            width,
            height,
            [
                rule.x * pixels - left,
                (value.height - rule.y - rule.height) * pixels - top,
                (rule.x + rule.width) * pixels - left,
                (value.height - rule.y) * pixels - top,
            ],
            rule.color
                .map_or(options.color, |color| color.rgba(options.color[3])),
            &mut budget,
        )
        .map_err(failure)?;
    }
    let display = if options.display_mode {
        "block"
    } else {
        "inline"
    };
    let mathml = format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"{display}\"><semantics>{}<annotation encoding=\"application/x-tex\">{}</annotation></semantics></math>",
        value.mathml,
        escape_xml(source)
    );
    Ok(RasterMathOutput {
        width: width as u32,
        height: height as u32,
        baseline: value.height * pixels - top,
        origin_x: -left,
        rgba,
        mathml,
        source_map,
        logical_width: value.width,
        logical_height: value.height,
        logical_depth: value.depth,
    })
}

fn error(source: &str, message: impl Into<String>) -> CompileError {
    CompileError {
        span: Span {
            start: 0,
            end: source.len(),
        },
        message: message.into(),
        notes: Vec::new(),
    }
}

fn extend(bounds: &mut [f32; 4], ink: [f32; 4]) {
    bounds[0] = bounds[0].min(ink[0]);
    bounds[1] = bounds[1].min(ink[1]);
    bounds[2] = bounds[2].max(ink[2]);
    bounds[3] = bounds[3].max(ink[3]);
}

fn composite(pixel: &mut [u8], color: [u8; 4], alpha: u8) {
    if alpha == 0 {
        return;
    }
    let incoming = u32::from(alpha) * 255;
    let previous = u32::from(pixel[3]) * (255 - u32::from(alpha));
    let combined = incoming + previous;
    if previous != 0 && pixel[..3] != color[..3] {
        for (destination, source) in pixel[..3].iter_mut().zip(color) {
            let weighted = u32::from(source) * incoming + u32::from(*destination) * previous;
            *destination = ((weighted + combined / 2) / combined) as u8;
        }
    } else {
        pixel[..3].copy_from_slice(&color[..3]);
    }
    pixel[3] = ((combined + 127) / 255) as u8;
}

fn blit(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    image: &RasterGlyph,
    left: i32,
    top: i32,
    budget: &mut RasterBudget,
) -> Result<(), String> {
    let x = i64::from(image.left) - i64::from(left);
    let y = -i64::from(image.top) - i64::from(top);
    if x < 0
        || y < 0
        || x + i64::from(image.width) > width as i64
        || y + i64::from(image.height) > height as i64
    {
        return Err("prepared glyph exceeds the enclosing canvas".into());
    }
    budget.charge(image.width as usize * image.height as usize)?;
    for row in 0..image.height as usize {
        let target = ((y as usize + row) * width + x as usize) * 4;
        let source = row * image.width as usize * 4;
        for (pixel, input) in rgba[target..target + image.width as usize * 4]
            .chunks_exact_mut(4)
            .zip(image.rgba[source..source + image.width as usize * 4].chunks_exact(4))
        {
            composite(pixel, [input[0], input[1], input[2], input[3]], input[3]);
        }
    }
    Ok(())
}

fn rectangle(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    bounds: [f32; 4],
    color: [u8; 4],
    budget: &mut RasterBudget,
) -> Result<(), String> {
    let first_x = bounds[0].floor().max(0.0) as usize;
    let last_x = (bounds[2].ceil().max(0.0) as usize).min(width);
    let first_y = bounds[1].floor().max(0.0) as usize;
    let last_y = (bounds[3].ceil().max(0.0) as usize).min(height);
    if last_x <= first_x || last_y <= first_y {
        return Ok(());
    }
    budget.charge((last_x - first_x) * (last_y - first_y))?;
    for y in first_y..last_y {
        let dy = (bounds[3].min(y as f32 + 1.0) - bounds[1].max(y as f32)).max(0.0);
        for x in first_x..last_x {
            let dx = (bounds[2].min(x as f32 + 1.0) - bounds[0].max(x as f32)).max(0.0);
            let alpha = (dx * dy * f32::from(color[3])).round().clamp(0.0, 255.0) as u8;
            composite(
                &mut rgba[(y * width + x) * 4..(y * width + x + 1) * 4],
                color,
                alpha,
            );
        }
    }
    Ok(())
}
