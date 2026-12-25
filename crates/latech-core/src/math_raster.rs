//! Whole-expression native RGBA rendering from executed TeX math boxes.
//! Glyph contours are transformed before coverage is sampled; no browser,
//! font loader, SVG interpreter, bitmap scaling, or image library is involved.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::cover_cache::{Cover, CoverCache, CoverKey, Lookup};
use crate::font_outline::{Affine, InkBox, prepare_outline};
use crate::glyph_cache::UsedGlyphs;
use crate::glyph_raster::{Edge, Patch, RasterBudget, Sweep, Target, composite, composite_alpha};
use crate::math::{Expression, MathPiece, escape_xml};
use crate::math_render::lay_out_source;
use crate::{CompileError, Font, Origin, SourceMap, Span};

const MAX_SOURCE: usize = 8 * 1024 * 1024;
const MAX_DIMENSION: usize = 16_384;
const MAX_PIXELS: usize = 16 * 1024 * 1024;
const MAX_GLYPHS: usize = 16_384;
const MAX_RULES: usize = 16_384;
const MAX_POINTS: usize = 2 * 1024 * 1024;
const MAX_EDGES: usize = 2 * 1024 * 1024;
const MAX_WORK: usize = 256_000_000;
/// Glyph area from which sweeping on several threads repays starting them.
const APART_PIXELS: usize = 200_000;
const MAX_WORKERS: usize = 8;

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

/// One transformed glyph waiting for the canvas size.
struct Draw<'a> {
    piece: &'a MathPiece,
    ink: [f32; 4],
    shape: Shape,
}

enum Shape {
    Edges {
        range: Range<usize>,
        keep: Option<Keep>,
    },
    Known(Arc<Cover>),
}

/// What to file a glyph's coverage under once it is swept.
struct Keep {
    key: CoverKey,
    /// Work charged for its edges.
    prepare: usize,
}

impl Draw<'_> {
    fn edges(&self) -> Range<usize> {
        match &self.shape {
            Shape::Edges { range, .. } => range.clone(),
            Shape::Known(_) => 0..0,
        }
    }
}

/// A failure blamed on one glyph or on the whole expression.
enum Failure {
    Glyph(String),
    Canvas(String),
}

/// The canvas that an expression's transformed glyphs are painted onto.
struct Job<'a> {
    edges: &'a [Edge],
    options: RasterMathOptions,
    /// Pixel-space position of the canvas corner.
    canvas: [f32; 2],
    width: usize,
    height: usize,
    cache: Option<&'a CoverCache>,
}

/// A glyph's alpha and the work charged for sweeping it.
type Swept = (Vec<u8>, usize);

impl Job<'_> {
    fn color(&self, draw: &[Draw<'_>]) -> [u8; 4] {
        let color = self.options.color;
        draw[0].piece.color.map_or(color, |own| own.rgba(color[3]))
    }

    /// Finds the glyph's pixels and their offset on the canvas.
    fn place(&self, draw: &[Draw<'_>]) -> Result<(InkBox, usize, usize), Failure> {
        let mut ink = draw[0].ink;
        for part in &draw[1..] {
            extend(&mut ink, part.ink);
        }
        let ink = if draw.len() == 1 {
            InkBox::of_glyph(ink)
        } else {
            InkBox::new(ink, MAX_DIMENSION, MAX_PIXELS)
        }
        .map_err(Failure::Glyph)?;
        // The canvas bounds include every ink box, so both offsets are whole
        // and not negative.
        let (x, y) = (ink.left - self.canvas[0], ink.top - self.canvas[1]);
        if x < 0.0
            || y < 0.0
            || x as usize + ink.width > self.width
            || y as usize + ink.height > self.height
        {
            let message = "prepared glyph exceeds the enclosing canvas";
            return Err(Failure::Canvas(message.into()));
        }
        Ok((ink, x as usize, y as usize))
    }

    fn sweep(
        &self,
        draw: &[Draw<'_>],
        patch: Patch<'_>,
        sweep: &mut Sweep,
        budget: &mut RasterBudget,
    ) -> Result<(), Failure> {
        let first = draw[0].edges().start;
        let edges = &self.edges[first..draw[draw.len() - 1].edges().end];
        let (color, rows) = (self.color(draw), self.options.subpixel_rows);
        let pixels = patch.width * patch.height;
        if draw.len() == 1 {
            sweep.fill(patch, edges, color, rows, budget)
        } else {
            let ends = draw.iter().map(|part| part.edges().end - first);
            sweep.fill_union(patch, edges, ends, color, rows, budget)
        }
        .map_err(Failure::Glyph)?;
        budget.charge(pixels).map_err(Failure::Canvas)
    }

    /// Sweeps a glyph into alpha of its own instead of onto the canvas.
    fn sweep_alpha(
        &self,
        draw: &[Draw<'_>],
        ink: &InkBox,
        sweep: &mut Sweep,
        budget: &mut RasterBudget,
    ) -> Result<Swept, Failure> {
        let mut alpha = vec![0; ink.width * ink.height];
        let patch = Patch {
            target: Target::Alpha(&mut alpha),
            stride: ink.width,
            x: 0,
            y: 0,
            width: ink.width,
            height: ink.height,
            origin: [ink.left, ink.top],
        };
        let before = budget.remaining;
        self.sweep(draw, patch, sweep, budget)?;
        Ok((alpha, before - budget.remaining))
    }

    /// Charge work in drawing order so the first failing glyph and its source
    /// location stay the same with threaded or cached coverage.
    fn fill(
        &self,
        draw: &[Draw<'_>],
        swept: Option<Swept>,
        sweep: &mut Sweep,
        rgba: &mut [u8],
        budget: &mut RasterBudget,
    ) -> Result<(), Failure> {
        let (ink, x, y) = self.place(draw)?;
        if ink.width == 0 || ink.height == 0 {
            return Ok(());
        }
        let keep = match &draw[0].shape {
            Shape::Known(cover) => {
                Self::charge_swept(cover.sweep, &ink, budget)?;
                self.composite(draw, &cover.alpha, (&ink, x, y), rgba);
                return Ok(());
            }
            Shape::Edges { keep, .. } => keep.as_ref().zip(self.cache),
        };
        let (alpha, work) = match swept {
            Some(swept) => {
                Self::charge_swept(swept.1, &ink, budget)?;
                swept
            }
            None if keep.is_some() => self.sweep_alpha(draw, &ink, sweep, budget)?,
            None => {
                let patch = Patch {
                    target: Target::Rgba(rgba),
                    stride: self.width,
                    x,
                    y,
                    width: ink.width,
                    height: ink.height,
                    origin: [ink.left, ink.top],
                };
                return self.sweep(draw, patch, sweep, budget);
            }
        };
        self.composite(draw, &alpha, (&ink, x, y), rgba);
        if let Some((keep, cache)) = keep {
            let cover = Cover {
                ink: draw[0].ink,
                edges: draw[0].edges().len(),
                prepare: keep.prepare,
                sweep: work,
                alpha,
            };
            cache.keep(keep.key, cover);
        }
        Ok(())
    }

    fn charge_swept(work: usize, ink: &InkBox, budget: &mut RasterBudget) -> Result<(), Failure> {
        let pixels = ink.width * ink.height;
        budget.charge(work - pixels).map_err(Failure::Glyph)?;
        budget.charge(pixels).map_err(Failure::Canvas)
    }

    fn composite(
        &self,
        draw: &[Draw<'_>],
        alpha: &[u8],
        (ink, x, y): (&InkBox, usize, usize),
        rgba: &mut [u8],
    ) {
        let color = self.color(draw);
        for (row, alpha) in alpha.chunks_exact(ink.width).enumerate() {
            let start = ((y + row) * self.width + x) * 4;
            composite_alpha(&mut rgba[start..start + ink.width * 4], alpha, color);
        }
    }

    /// Sweeps the glyphs of a large canvas on several threads. Returns nothing,
    /// with the budget untouched, when that does not pay off or when the ordered
    /// fill has to find an error.
    fn sweep_apart(
        &self,
        glyphs: &[&[Draw<'_>]],
        budget: &RasterBudget,
        workers: Option<usize>,
    ) -> Option<Vec<Option<Swept>>> {
        if workers == Some(1) || (workers.is_none() && cfg!(target_family = "wasm")) {
            return None;
        }
        let mut open = Vec::new();
        let mut pixels = 0_usize;
        for (index, draw) in glyphs.iter().enumerate() {
            if matches!(draw[0].shape, Shape::Known(_)) {
                continue;
            }
            let (ink, ..) = self.place(draw).ok()?;
            let area = ink.width * ink.height;
            if area != 0 {
                pixels += area;
                // Overlapping glyphs may cover many times the canvas area.
                if pixels > MAX_PIXELS.min(budget.remaining) {
                    return None;
                }
                open.push((index, ink));
            }
        }
        let workers = workers.unwrap_or_else(|| {
            if pixels < APART_PIXELS {
                return 1;
            }
            std::thread::available_parallelism()
                .map_or(1, |count| count.get())
                .min(MAX_WORKERS)
                .min(pixels / (APART_PIXELS / 2))
                .min(open.len())
        });
        if workers < 2 {
            return None;
        }
        let next = AtomicUsize::new(0);
        let work = || {
            let mut sweep = Sweep::default();
            let mut own = RasterBudget::new(budget.remaining);
            let mut done = Vec::new();
            while let Some((index, ink)) = open.get(next.fetch_add(1, Relaxed)) {
                match self.sweep_alpha(glyphs[*index], ink, &mut sweep, &mut own) {
                    Ok(swept) => done.push((*index, swept)),
                    Err(_) => {
                        // Leave nothing for the other workers.
                        next.store(open.len(), Relaxed);
                        return None;
                    }
                }
            }
            Some(done)
        };
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (1..workers)
                .map_while(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
                .collect();
            let own = work();
            let others = handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or(None));
            std::iter::once(own).chain(others).collect()
        });
        let mut all: Vec<_> = glyphs.iter().map(|_| None).collect();
        for done in results {
            for (index, swept) in done? {
                all[index] = Some(swept);
            }
        }
        Some(all)
    }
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
    let cache = Some(font.cover_cache());
    render_raster(source, options, font, MAX_WORK, None, cache)
}

/// `work` limits the raster budget. `workers` overrides the number of threads
/// that sweep glyphs. `cache` holds the coverage of earlier images.
fn render_raster(
    source: &str,
    options: RasterMathOptions,
    font: &Font<'_>,
    work: usize,
    workers: Option<usize>,
    cache: Option<&CoverCache>,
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
    let (value, source_map) = lay_out_source(source, font, options.display_mode, "raster")?;
    let fallback = value.first_origin().unwrap_or(Origin {
        span: Span {
            start: 0,
            end: source.len(),
        },
        expansion: None,
    });
    let run = Run {
        options,
        font,
        work,
        workers,
        cache,
    };
    let image = draw_layout(&value, &source_map, fallback, run)?;
    Ok(RasterMathOutput {
        width: image.width as u32,
        height: image.height as u32,
        baseline: value.height() * options.pixels_per_em - image.top,
        origin_x: -image.left,
        rgba: image.rgba,
        mathml: value.mathml(options.display_mode, &escape_xml(source)),
        logical_width: value.width(),
        logical_height: value.height(),
        logical_depth: value.depth(),
        source_map,
    })
}

struct Image {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
    /// Pixel-space position of the corner.
    left: f32,
    top: f32,
}

struct Run<'a> {
    options: RasterMathOptions,
    font: &'a Font<'a>,
    work: usize,
    workers: Option<usize>,
    cache: Option<&'a CoverCache>,
}

/// Draws every glyph and rule. `fallback` takes the blame for failures that no
/// single glyph causes.
fn draw_layout(
    value: &Expression,
    source_map: &SourceMap,
    fallback: Origin,
    run: Run<'_>,
) -> Result<Image, CompileError> {
    let Run {
        options,
        font,
        work,
        workers,
        cache,
    } = run;
    let (pieces, rules) = (value.pieces(), value.rules());
    let (logical_width, logical_height, logical_depth) =
        (value.width(), value.height(), value.depth());
    let failure = |message: String| source_map.error(fallback, format!("math raster: {message}"));
    if rules.len() > MAX_RULES {
        return Err(failure("positioned rule limit exceeded".into()));
    }
    let mut budget = RasterBudget::new(work);
    let mut edges = Vec::new();
    let mut edge_count = 0_usize;
    let mut draws = Vec::<Draw<'_>>::with_capacity(pieces.len());
    let mut points = 0_usize;
    let pixels = options.pixels_per_em;
    let units = f32::from(font.units_per_em());
    let mut bounds = [
        0.0_f32,
        0.0,
        logical_width.max(0.01) * pixels,
        (logical_height + logical_depth).max(0.01) * pixels,
    ];
    if pieces.len() > MAX_GLYPHS {
        return Err(failure("positioned glyph limit exceeded".into()));
    }
    let mut glyphs = UsedGlyphs::new(pieces.len());
    for piece in pieces {
        let origin = piece.origin;
        let glyph = glyphs.get_or_insert(piece.glyph_id, || {
            let glyph = font.cached_glyph(piece.glyph_id).map_err(|message| {
                source_map.error(origin, format!("math glyph outline: {message}"))
            })?;
            points = points.saturating_add(glyph.points);
            if points > MAX_POINTS {
                return Err(failure("unique glyph point limit exceeded".into()));
            }
            budget.charge(glyph.points).map_err(failure)?;
            Ok(glyph)
        })?;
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
            dy: (logical_height - piece.y) * pixels,
        };
        for radius in [piece.bold.then_some(units * 0.0125), Some(0.0)]
            .into_iter()
            .flatten()
        {
            // Assembled parts are swept together and never looked up.
            let mut keep = None;
            if let Some(cache) = cache
                && !piece.assembled
            {
                let Affine {
                    xx, xy, yy, dx, dy, ..
                } = transform;
                let opacity = options.color[3];
                let opacity = piece.color.map_or(opacity, |own| own.rgba(opacity)[3]);
                let key = CoverKey::new(
                    piece.glyph_id,
                    radius != 0.0,
                    options.subpixel_rows,
                    opacity,
                    [xx, xy, yy, dx, dy],
                );
                match cache.look_up(&key) {
                    Lookup::Known(cover) => {
                        budget.charge(cover.prepare).map_err(|message| {
                            source_map.error(origin, format!("math glyph raster: {message}"))
                        })?;
                        edge_count += cover.edges;
                        if edge_count > MAX_EDGES {
                            return Err(failure("prepared edge limit exceeded".into()));
                        }
                        extend(&mut bounds, cover.ink);
                        draws.push(Draw {
                            piece,
                            ink: cover.ink,
                            shape: Shape::Known(cover),
                        });
                        continue;
                    }
                    Lookup::Again => keep = Some(key),
                    Lookup::New => {}
                }
            }
            let start = edges.len();
            let before = budget.remaining;
            let ink = prepare_outline(&glyph.outline, transform, radius, &mut budget, &mut edges)
                .map_err(|message| {
                source_map.error(origin, format!("math glyph raster: {message}"))
            })?;
            edge_count += edges.len() - start;
            if edge_count > MAX_EDGES {
                return Err(failure("prepared edge limit exceeded".into()));
            }
            if let Some(ink) = ink {
                extend(&mut bounds, ink);
                draws.push(Draw {
                    piece,
                    ink,
                    shape: Shape::Edges {
                        range: start..edges.len(),
                        keep: keep.map(|key| Keep {
                            key,
                            prepare: before - budget.remaining,
                        }),
                    },
                });
            }
        }
    }
    for rule in rules {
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
                (logical_height - rule.y - rule.height) * pixels,
                (rule.x + rule.width) * pixels,
                (logical_height - rule.y) * pixels,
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
    let glyphs: Vec<_> = draws
        .chunk_by(|a, b| a.piece.assembled && b.piece.assembled && a.piece.range == b.piece.range)
        .collect();
    let job = Job {
        edges: &edges,
        options,
        canvas: [left, top],
        width,
        height,
        cache,
    };
    let mut swept = job
        .sweep_apart(&glyphs, &budget, workers)
        .unwrap_or_default()
        .into_iter();
    let mut sweep = Sweep::default();
    for draw in glyphs {
        let swept = swept.next().flatten();
        job.fill(draw, swept, &mut sweep, &mut rgba, &mut budget)
            .map_err(|failed| match failed {
                Failure::Glyph(message) => {
                    let message = format!("math glyph raster: {message}");
                    source_map.error(draw[0].piece.origin, message)
                }
                Failure::Canvas(message) => failure(message),
            })?;
    }
    for rule in rules {
        rectangle(
            &mut rgba,
            width,
            height,
            [
                rule.x * pixels - left,
                (logical_height - rule.y - rule.height) * pixels - top,
                (rule.x + rule.width) * pixels - left,
                (logical_height - rule.y) * pixels - top,
            ],
            rule.color
                .map_or(options.color, |color| color.rgba(options.color[3])),
            &mut budget,
        )
        .map_err(failure)?;
    }
    Ok(Image {
        rgba,
        width,
        height,
        left,
        top,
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
        let alpha = |x: usize| {
            let dx = (bounds[2].min(x as f32 + 1.0) - bounds[0].max(x as f32)).max(0.0);
            (dx * dy * f32::from(color[3])).round().clamp(0.0, 255.0) as u8
        };
        // Only the end columns can be partly covered.
        let inner = (dy * f32::from(color[3])).round().clamp(0.0, 255.0) as u8;
        let row = &mut rgba[(y * width + first_x) * 4..(y * width + last_x) * 4];
        for (x, pixel) in (first_x..last_x).zip(row.as_chunks_mut::<4>().0) {
            let alpha = if x == first_x || x + 1 == last_x {
                alpha(x)
            } else {
                inner
            };
            composite(pixel, [color[0], color[1], color[2], alpha]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_swept_on_threads_match_the_ordered_fill() {
        let source = r"\left(\color{red}\frac{\sqrt{x+1}}{\color{blue}{\overbrace{abc}^n}}\right]\widehat{xyz}\xrightarrow{f}\int\! W";
        let font = Font::bundled().unwrap();
        for (pixels_per_em, alpha) in [(9.5, 255), (64.0, 131), (300.0, 255)] {
            let options = RasterMathOptions {
                pixels_per_em,
                color: [9, 80, 200, alpha],
                ..Default::default()
            };
            let ordered = render_raster(source, options, font, MAX_WORK, Some(1), None).unwrap();
            for workers in [2, 5] {
                let apart =
                    render_raster(source, options, font, MAX_WORK, Some(workers), None).unwrap();
                assert!(ordered.rgba == apart.rgba, "{pixels_per_em} {workers}");
            }
        }
        // Exceeding the work limit reports the same glyph either way.
        let options = RasterMathOptions::default();
        let mut limited = 0;
        for work in (0..60_000).step_by(1777) {
            let results = [1, 3].map(|workers| {
                render_raster(source, options, font, work, Some(workers), None)
                    .map(|output| output.rgba)
                    .map_err(|error| (error.message, error.span))
            });
            limited += usize::from(results[0].is_err());
            assert!(results[0] == results[1], "{work}");
        }
        assert!(limited > 3, "{limited}");
    }

    #[test]
    fn kept_coverage_repeats_images_and_limits() {
        let source =
            r"\left(\mathbf{B}\color{red}\frac{\sqrt{x+1}}{\overbrace{abc}^n}\right]+x\mathit{f}";
        let font = Font::bundled().unwrap();
        for (pixels_per_em, alpha, rows) in [(9.5, 255, 8), (48.0, 131, 3), (200.0, 255, 16)] {
            let options = RasterMathOptions {
                pixels_per_em,
                color: [9, 80, 200, alpha],
                subpixel_rows: rows,
                ..Default::default()
            };
            let cache = CoverCache::default();
            let render = |work, workers, cache| {
                render_raster(source, options, font, work, Some(workers), cache)
                    .map(|output| (output.width, output.height, output.rgba))
                    .map_err(|error| (error.message, error.span))
            };
            let expected = render(MAX_WORK, 1, None);
            assert!(expected.is_ok());
            // New glyphs, repeated glyphs, then kept glyphs.
            for workers in [1, 3, 1, 3] {
                assert!(expected == render(MAX_WORK, workers, Some(&cache)));
            }
            // A longer expression reuses the glyphs both have in common.
            let longer = format!("{source}+y");
            let longer = |cache| {
                render_raster(&longer, options, font, MAX_WORK, None, cache)
                    .unwrap()
                    .rgba
            };
            assert!(longer(None) == longer(Some(&cache)));
            let mut limited = 0;
            for work in (0..200_000).step_by(6421) {
                let expected = render(work, 1, None);
                limited += usize::from(expected.is_err());
                assert!(expected == render(work, 1, Some(&cache)), "{work}");
            }
            assert!(limited > 1, "{limited}");
        }
    }
}
