//! Native static TrueType/CFF1 outlines and an unhinted nonzero-winding rasterizer.
//!
//! Glyph bytecode is validated for length but is deliberately not executed:
//! outlines, SVG paths and pixel coverage all use the same design geometry.
//! Composite pixel-grid offset rounding is also deferred with grid fitting.

use crate::font::Font;
use std::fmt::Write;

const MAX_POINTS: usize = 262_144;
const MAX_CONTOURS: usize = 16_384;
const MAX_COMPONENTS: usize = 4_096;
const MAX_DEPTH: usize = 32;
const MAX_EDGES: usize = 262_144;
const MAX_PIXELS: usize = 4_194_304;
const MAX_WORK: usize = 64_000_000;
const MAX_COORDINATE: f32 = 16_777_216.0;

/// Exact cubic glyph geometry in font design units, with y increasing up.
/// CFF and Type 1 paths retain cubics until rasterization in pixel space.
#[derive(Debug, Clone, PartialEq)]
pub enum CubicPathCommand {
    Move([f64; 2]),
    Line([f64; 2]),
    Curve([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphPoint {
    pub x: f32,
    pub y: f32,
    pub on_curve: bool,
}

impl GlyphPoint {
    fn new(x: f32, y: f32, on_curve: bool) -> Self {
        Self { x, y, on_curve }
    }

    fn midpoint(self, other: Self) -> Self {
        Self::new((self.x + other.x) * 0.5, (self.y + other.y) * 0.5, true)
    }
}

#[derive(Debug, Clone)]
pub struct GlyphContour {
    pub points: Vec<GlyphPoint>,
}

#[derive(Debug, Clone)]
pub struct GlyphOutline {
    /// Quadratic TrueType contours. CFF outlines expose `cubic_commands()`.
    pub contours: Vec<GlyphContour>,
    /// Control-point bounds in font design units relative to the pen origin,
    /// with y increasing upward. Quadratic and cubic curves lie inside them.
    pub bounds: [f32; 4],
    /// Effective horizontal advance, including composite USE_MY_METRICS.
    pub advance_width: f32,
    phantom: [GlyphPoint; 4],
    vertical_phantoms: bool,
    cubics: Option<Vec<CubicPathCommand>>,
}

/// Rasterization uses grayscale coverage with straight-alpha RGBA output.
#[derive(Debug, Clone, Copy)]
pub struct RasterOptions {
    pub pixels_per_em: f32,
    pub color: [u8; 4],
    /// 1..=16 evenly spaced vertical samples; horizontal coverage is analytic.
    pub subpixel_rows: u8,
}

impl Default for RasterOptions {
    fn default() -> Self {
        Self {
            pixels_per_em: 32.0,
            color: [0, 0, 0, 255],
            subpixel_rows: 8,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RasterGlyph {
    pub width: u32,
    pub height: u32,
    /// Left edge relative to the pen's x coordinate, in pixels.
    pub left: i32,
    /// Top edge above the baseline, in pixels.
    pub top: i32,
    pub advance: f32,
    /// Rows run from top to bottom; channels are red, green, blue, alpha.
    pub rgba: Vec<u8>,
}

struct Reader<'a> {
    data: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, cursor: 0 }
    }
    fn bytes(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .cursor
            .checked_add(count)
            .ok_or("glyph range overflow")?;
        let bytes = self
            .data
            .get(self.cursor..end)
            .ok_or("truncated TrueType glyph")?;
        self.cursor = end;
        Ok(bytes)
    }
    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    fn unsigned(&mut self) -> Result<u16, String> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }
    fn signed(&mut self) -> Result<i16, String> {
        Ok(self.unsigned()? as i16)
    }
    fn fixed(&mut self) -> Result<f32, String> {
        Ok(f32::from(self.signed()?) / 16384.0)
    }
    fn instructions(&mut self) -> Result<(), String> {
        let length = usize::from(self.unsigned()?);
        self.bytes(length)?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Matrix {
    xx: f32,
    xy: f32,
    yx: f32,
    yy: f32,
}

impl Matrix {
    fn identity() -> Self {
        Self {
            xx: 1.0,
            xy: 0.0,
            yx: 0.0,
            yy: 1.0,
        }
    }
    fn apply(self, point: GlyphPoint) -> GlyphPoint {
        GlyphPoint::new(
            self.xx * point.x + self.xy * point.y,
            self.yx * point.x + self.yy * point.y,
            point.on_curve,
        )
    }
}

struct CompositeComponent {
    flags: u16,
    glyph: u16,
    a: i32,
    b: i32,
    matrix: Matrix,
    xy: bool,
    delta_x: f32,
    delta_y: f32,
}

struct Decoder<'a, 'font> {
    font: &'a Font<'font>,
    stack: Vec<u16>,
    points: usize,
    components: usize,
}

impl Decoder<'_, '_> {
    fn decode(&mut self, id: u16) -> Result<GlyphOutline, String> {
        if self.stack.len() >= MAX_DEPTH {
            return Err("TrueType composite nesting limit exceeded".into());
        }
        if self.stack.contains(&id) {
            return Err("cyclic TrueType composite glyph".into());
        }
        self.stack.push(id);
        let result = self.decode_inner(id);
        self.stack.pop();
        result
    }

    fn decode_inner(&mut self, id: u16) -> Result<GlyphOutline, String> {
        let data = self.font.glyph_data(id)?;
        let advance = self
            .font
            .glyph_by_id(id)
            .ok_or("glyph identifier outside font")?
            .advance;
        let (base_advance, bearing) = self.font.glyph_metrics(id)?;
        let mut reader = Reader::new(data);
        let count = if data.is_empty() { 0 } else { reader.signed()? };
        let mut header = [0_i16; 4];
        if !data.is_empty() {
            for value in &mut header {
                *value = reader.signed()?;
            }
            if header[0] > header[2] || header[1] > header[3] {
                return Err("invalid TrueType glyph bounds".into());
            }
        }
        let left = f32::from(header[0]) - f32::from(bearing);
        let vertical_metrics = self.font.glyph_vertical_metrics(id)?;
        let (top, bottom) = if let Some((height, top_bearing)) = vertical_metrics {
            let top = f32::from(header[3]) + f32::from(top_bearing);
            (top, top - f32::from(height))
        } else {
            (0.0, 0.0)
        };
        let mut outline = GlyphOutline {
            contours: Vec::new(),
            cubics: None,
            bounds: [0.0; 4],
            advance_width: f32::from(advance),
            phantom: [
                GlyphPoint::new(left, 0.0, true),
                GlyphPoint::new(left + f32::from(base_advance), 0.0, true),
                GlyphPoint::new(0.0, top, true),
                GlyphPoint::new(0.0, bottom, true),
            ],
            vertical_phantoms: vertical_metrics.is_some(),
        };
        if count >= 0 {
            self.simple(&mut reader, count as usize, &mut outline)?;
            self.apply_simple_variation(id, &mut outline)?;
        } else {
            self.composite(id, &mut reader, &mut outline)?;
        }
        outline.update_bounds()?;
        Ok(outline)
    }

    fn apply_simple_variation(&self, id: u16, outline: &mut GlyphOutline) -> Result<(), String> {
        if !self.font.is_variable() {
            return Ok(());
        }
        let mut base_x = Vec::new();
        let mut base_y = Vec::new();
        let mut contours = Vec::with_capacity(outline.contours.len());
        for contour in &outline.contours {
            let start = base_x.len();
            for point in &contour.points {
                base_x.push(point.x);
                base_y.push(point.y);
            }
            contours.push(start..base_x.len());
        }
        let Some(deltas) =
            self.font
                .variation_deltas(id, base_x.len(), false, &base_x, &base_y, &contours)?
        else {
            return Ok(());
        };
        let mut index = 0;
        for point in outline
            .contours
            .iter_mut()
            .flat_map(|contour| &mut contour.points)
        {
            point.x += deltas.x[index];
            point.y += deltas.y[index];
            index += 1;
        }
        outline.phantom[0].x += deltas.x[index];
        outline.phantom[1].x += deltas.x[index + 1];
        outline.phantom[2].y += deltas.y[index + 2];
        outline.phantom[3].y += deltas.y[index + 3];
        Ok(())
    }

    fn simple(
        &mut self,
        reader: &mut Reader<'_>,
        count: usize,
        outline: &mut GlyphOutline,
    ) -> Result<(), String> {
        if count > MAX_CONTOURS {
            return Err("TrueType contour limit exceeded".into());
        }
        if count == 0 {
            if reader.cursor < reader.data.len() {
                reader.instructions()?;
            }
            return Ok(());
        }
        let mut ends = Vec::with_capacity(count);
        let mut previous = None;
        for _ in 0..count {
            let end = usize::from(reader.unsigned()?);
            if previous.is_some_and(|n| end <= n) {
                return Err("invalid TrueType contour endpoints".into());
            }
            ends.push(end);
            previous = Some(end);
        }
        let points = ends[count - 1] + 1;
        self.points = self
            .points
            .checked_add(points)
            .ok_or("TrueType point budget overflow")?;
        if self.points > MAX_POINTS {
            return Err("TrueType point limit exceeded".into());
        }
        reader.instructions()?;
        let mut flags = Vec::with_capacity(points);
        while flags.len() < points {
            let flag = reader.byte()?;
            if flag & 0x80 != 0 {
                return Err("reserved TrueType point flag".into());
            }
            let repeats = if flag & 8 != 0 {
                usize::from(reader.byte()?)
            } else {
                0
            };
            if flags.len() + repeats + 1 > points {
                return Err("TrueType flag repeat exceeds point count".into());
            }
            flags.resize(flags.len() + repeats + 1, flag);
        }
        let mut decoded = Vec::with_capacity(points);
        let mut x = 0_i32;
        for flag in &flags {
            x = x
                .checked_add(delta(reader, *flag, 2, 16)?)
                .ok_or("glyph coordinate overflow")?;
            if !(-32768..=32767).contains(&x) {
                return Err("glyph x coordinate outside FWORD range".into());
            }
            decoded.push(GlyphPoint::new(x as f32, 0.0, flag & 1 != 0));
        }
        let mut y = 0_i32;
        for (point, flag) in decoded.iter_mut().zip(&flags) {
            y = y
                .checked_add(delta(reader, *flag, 4, 32)?)
                .ok_or("glyph coordinate overflow")?;
            if !(-32768..=32767).contains(&y) {
                return Err("glyph y coordinate outside FWORD range".into());
            }
            point.y = y as f32;
        }
        let mut decoded = decoded.into_iter();
        let mut start = 0;
        for end in ends {
            outline.contours.push(GlyphContour {
                points: decoded.by_ref().take(end + 1 - start).collect(),
            });
            start = end + 1;
        }
        Ok(())
    }

    fn composite(
        &mut self,
        id: u16,
        reader: &mut Reader<'_>,
        outline: &mut GlyphOutline,
    ) -> Result<(), String> {
        let mut instructions = false;
        let mut first = true;
        let mut components = Vec::new();
        loop {
            self.components += 1;
            if self.components > MAX_COMPONENTS {
                return Err("TrueType component limit exceeded".into());
            }
            let flags = reader.unsigned()?;
            if flags & 0xe010 != 0 {
                return Err("reserved TrueType component flag".into());
            }
            if (flags & (8 | 64 | 128)).count_ones() > 1 {
                return Err("conflicting TrueType component transforms".into());
            }
            let glyph = reader.unsigned()?;
            let xy = flags & 2 != 0;
            if first && !xy {
                return Err("first TrueType component requires an offset".into());
            }
            let words = flags & 1 != 0;
            let argument = |reader: &mut Reader<'_>| -> Result<i32, String> {
                Ok(if words {
                    let n = reader.unsigned()?;
                    if xy {
                        i32::from(n as i16)
                    } else {
                        i32::from(n)
                    }
                } else {
                    let n = reader.byte()?;
                    if xy { i32::from(n as i8) } else { i32::from(n) }
                })
            };
            let a = argument(reader)?;
            let b = argument(reader)?;
            let mut matrix = Matrix::identity();
            if flags & 8 != 0 {
                matrix.xx = reader.fixed()?;
                matrix.yy = matrix.xx;
            } else if flags & 64 != 0 {
                matrix.xx = reader.fixed()?;
                matrix.yy = reader.fixed()?;
            } else if flags & 128 != 0 {
                matrix.xx = reader.fixed()?;
                matrix.yx = reader.fixed()?;
                matrix.xy = reader.fixed()?;
                matrix.yy = reader.fixed()?;
            }
            components.push(CompositeComponent {
                flags,
                glyph,
                a,
                b,
                matrix,
                xy,
                delta_x: 0.0,
                delta_y: 0.0,
            });
            instructions |= flags & 256 != 0;
            first = false;
            if flags & 32 == 0 {
                break;
            }
        }
        if instructions {
            reader.instructions()?;
        }
        if self.font.is_variable()
            && let Some(deltas) =
                self.font
                    .variation_deltas(id, components.len(), true, &[], &[], &[])?
        {
            let base = components.len();
            outline.phantom[0].x += deltas.x[base];
            outline.phantom[1].x += deltas.x[base + 1];
            outline.phantom[2].y += deltas.y[base + 2];
            outline.phantom[3].y += deltas.y[base + 3];
            for (index, component) in components.iter_mut().enumerate() {
                component.delta_x = deltas.x[index];
                component.delta_y = deltas.y[index];
            }
        }
        for component in components {
            self.attach_component(component, outline)?;
        }
        Ok(())
    }

    fn attach_component(
        &mut self,
        component: CompositeComponent,
        outline: &mut GlyphOutline,
    ) -> Result<(), String> {
        let mut child = self.decode(component.glyph)?;
        // USE_MY_METRICS selects the child's metrics before the component
        // transform and offset; it does not scale its advance width.
        let metric_phantom = child.phantom;
        let metric_advance = child.advance_width;
        let matrix = component.matrix;
        for point in child.contours.iter_mut().flat_map(|c| &mut c.points) {
            *point = matrix.apply(*point);
        }
        for point in &mut child.phantom {
            *point = matrix.apply(*point);
        }
        let flags = component.flags;
        let offset = if component.xy {
            let offset = GlyphPoint::new(
                component.a as f32 + component.delta_x,
                component.b as f32 + component.delta_y,
                true,
            );
            // The recommended unscaled default also covers conflicting offset flags.
            if flags & 0x1800 == 0x0800 {
                matrix.apply(offset)
            } else {
                offset
            }
        } else {
            let parent_point = outline
                .point(component.a as usize)
                .ok_or("TrueType parent attachment point outside glyph")?;
            let child_point = child
                .point(component.b as usize)
                .ok_or("TrueType child attachment point outside glyph")?;
            GlyphPoint::new(
                parent_point.x - child_point.x,
                parent_point.y - child_point.y,
                true,
            )
        };
        for point in child
            .contours
            .iter_mut()
            .flat_map(|c| &mut c.points)
            .chain(&mut child.phantom)
        {
            point.x += offset.x;
            point.y += offset.y;
        }
        if flags & 512 != 0 {
            if matrix.xy != 0.0 || matrix.yx != 0.0 {
                return Err("USE_MY_METRICS with a rotated TrueType component is undefined".into());
            }
            outline.phantom = metric_phantom;
            outline.vertical_phantoms = child.vertical_phantoms;
            outline.advance_width = metric_advance;
        }
        if outline.contours.len() + child.contours.len() > MAX_CONTOURS {
            return Err("TrueType contour limit exceeded".into());
        }
        outline.contours.append(&mut child.contours);
        Ok(())
    }
}

fn delta(reader: &mut Reader<'_>, flag: u8, short: u8, same: u8) -> Result<i32, String> {
    if flag & short != 0 {
        let n = i32::from(reader.byte()?);
        Ok(if flag & same != 0 { n } else { -n })
    } else if flag & same != 0 {
        Ok(0)
    } else {
        Ok(i32::from(reader.signed()?))
    }
}

impl GlyphOutline {
    /// Shared validated geometry entry for the native Type 1 cubic flattener.
    pub(crate) fn from_contours(
        contours: Vec<GlyphContour>,
        advance_width: f32,
    ) -> Result<Self, String> {
        if contours.len() > MAX_CONTOURS
            || contours.iter().map(|c| c.points.len()).sum::<usize>() > MAX_POINTS
        {
            return Err("native outline point or contour limit exceeded".into());
        }
        let mut outline = Self {
            contours,
            cubics: None,
            bounds: [0.0; 4],
            advance_width,
            phantom: [GlyphPoint::new(0.0, 0.0, true); 4],
            vertical_phantoms: false,
        };
        outline.update_bounds()?;
        Ok(outline)
    }

    pub(crate) fn from_cubic_commands(
        commands: Vec<CubicPathCommand>,
        advance_width: f32,
    ) -> Result<Self, String> {
        if commands.len() > MAX_POINTS || !advance_width.is_finite() {
            return Err("native cubic outline segment or advance limit exceeded".into());
        }
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut include = |p: &[f64; 2]| -> Result<(), String> {
            if p.iter()
                .any(|value| !value.is_finite() || value.abs() > f64::from(MAX_COORDINATE))
            {
                return Err("native cubic outline coordinate limit exceeded".into());
            }
            bounds[0] = bounds[0].min(p[0]);
            bounds[1] = bounds[1].min(p[1]);
            bounds[2] = bounds[2].max(p[0]);
            bounds[3] = bounds[3].max(p[1]);
            Ok(())
        };
        for command in &commands {
            match command {
                CubicPathCommand::Move(p) | CubicPathCommand::Line(p) => include(p)?,
                CubicPathCommand::Curve(a, b, c) => {
                    include(a)?;
                    include(b)?;
                    include(c)?;
                }
                CubicPathCommand::Close => {}
            }
        }
        Ok(Self {
            contours: Vec::new(),
            bounds: if bounds[0].is_finite() {
                bounds.map(|value| value as f32)
            } else {
                [0.0; 4]
            },
            advance_width,
            phantom: [GlyphPoint::new(0.0, 0.0, true); 4],
            vertical_phantoms: false,
            cubics: Some(commands),
        })
    }

    /// Exact cubic commands for CFF; TrueType glyphs retain quadratic contours.
    pub fn cubic_commands(&self) -> Option<&[CubicPathCommand]> {
        self.cubics.as_deref()
    }

    /// Whether this outline contains any paintable path segment.
    pub fn is_empty(&self) -> bool {
        if let Some(commands) = &self.cubics {
            !commands.iter().any(|command| {
                matches!(
                    command,
                    CubicPathCommand::Line(_) | CubicPathCommand::Curve(..)
                )
            })
        } else {
            self.contours
                .iter()
                .all(|contour| contour.points.is_empty())
        }
    }

    /// Geometry storage size for shared rendering budgets, including cubic controls.
    pub fn point_count(&self) -> usize {
        if let Some(commands) = &self.cubics {
            commands
                .iter()
                .map(|command| match command {
                    CubicPathCommand::Curve(..) => 3,
                    CubicPathCommand::Close => 0,
                    _ => 1,
                })
                .sum()
        } else {
            self.contours
                .iter()
                .map(|contour| contour.points.len())
                .sum()
        }
    }

    /// Tight geometric bounds, including curve extrema; empty outlines
    /// have no ink bounds. Coordinates use the same pen origin as SVG output.
    pub fn ink_bounds(&self) -> Option<[f32; 4]> {
        if let Some(commands) = &self.cubics {
            return cubic_ink_bounds(commands);
        }
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        let include = |bounds: &mut [f32; 4], point: GlyphPoint| {
            bounds[0] = bounds[0].min(point.x);
            bounds[1] = bounds[1].min(point.y);
            bounds[2] = bounds[2].max(point.x);
            bounds[3] = bounds[3].max(point.y);
        };
        for contour in &self.contours {
            walk(contour, |segment| match segment {
                Segment::Move(point) | Segment::Line(_, point) => include(&mut bounds, point),
                Segment::Quad(a, b, c) => {
                    include(&mut bounds, c);
                    for (first, control, last) in [(a.x, b.x, c.x), (a.y, b.y, c.y)] {
                        let denominator = first - 2.0 * control + last;
                        if denominator != 0.0 {
                            let t = (first - control) / denominator;
                            if t > 0.0 && t < 1.0 {
                                let u = 1.0 - t;
                                include(
                                    &mut bounds,
                                    GlyphPoint::new(
                                        u * u * a.x + 2.0 * u * t * b.x + t * t * c.x,
                                        u * u * a.y + 2.0 * u * t * b.y + t * t * c.y,
                                        true,
                                    ),
                                );
                            }
                        }
                    }
                }
            });
        }
        bounds[0].is_finite().then_some(bounds)
    }

    fn point(&self, mut index: usize) -> Option<GlyphPoint> {
        for contour in &self.contours {
            if index < contour.points.len() {
                return Some(contour.points[index]);
            }
            index -= contour.points.len();
        }
        if index >= 2 && !self.vertical_phantoms {
            return None;
        }
        self.phantom.get(index).copied()
    }

    fn update_bounds(&mut self) -> Result<(), String> {
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for point in self.contours.iter().flat_map(|c| &c.points) {
            if !point.x.is_finite()
                || !point.y.is_finite()
                || point.x.abs() > MAX_COORDINATE
                || point.y.abs() > MAX_COORDINATE
            {
                return Err("TrueType transformed coordinate limit exceeded".into());
            }
            bounds[0] = bounds[0].min(point.x);
            bounds[1] = bounds[1].min(point.y);
            bounds[2] = bounds[2].max(point.x);
            bounds[3] = bounds[3].max(point.y);
        }
        if !self.advance_width.is_finite() || self.advance_width.abs() > MAX_COORDINATE {
            return Err("TrueType transformed advance limit exceeded".into());
        }
        self.bounds = if bounds[0].is_finite() {
            bounds
        } else {
            [0.0; 4]
        };
        Ok(())
    }

    /// A single nonzero-winding SVG path in font units. The caller flips y.
    pub fn svg_path(&self) -> String {
        let mut output = String::new();
        if let Some(commands) = &self.cubics {
            for command in commands {
                match command {
                    CubicPathCommand::Move(p) => {
                        let _ = write!(output, "M{} {}", p[0], p[1]);
                    }
                    CubicPathCommand::Line(p) => {
                        let _ = write!(output, "L{} {}", p[0], p[1]);
                    }
                    CubicPathCommand::Curve(a, b, c) => {
                        let _ = write!(
                            output,
                            "C{} {} {} {} {} {}",
                            a[0], a[1], b[0], b[1], c[0], c[1]
                        );
                    }
                    CubicPathCommand::Close => output.push('Z'),
                }
            }
            return output;
        }
        for contour in &self.contours {
            walk(contour, |segment| match segment {
                Segment::Move(point) => {
                    output.push('M');
                    number(&mut output, point.x);
                    output.push(' ');
                    number(&mut output, point.y);
                }
                Segment::Line(_, point) => {
                    output.push('L');
                    number(&mut output, point.x);
                    output.push(' ');
                    number(&mut output, point.y);
                }
                Segment::Quad(_, control, point) => {
                    output.push('Q');
                    number(&mut output, control.x);
                    output.push(' ');
                    number(&mut output, control.y);
                    output.push(' ');
                    number(&mut output, point.x);
                    output.push(' ');
                    number(&mut output, point.y);
                }
            });
            if !contour.points.is_empty() {
                output.push('Z');
            }
        }
        output
    }
}

fn cubic_ink_bounds(commands: &[CubicPathCommand]) -> Option<[f32; 4]> {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let include = |bounds: &mut [f64; 4], p: [f64; 2]| {
        bounds[0] = bounds[0].min(p[0]);
        bounds[1] = bounds[1].min(p[1]);
        bounds[2] = bounds[2].max(p[0]);
        bounds[3] = bounds[3].max(p[1]);
    };
    let mut current = [0.0; 2];
    for command in commands {
        match *command {
            CubicPathCommand::Move(p) => current = p,
            CubicPathCommand::Line(p) => {
                include(&mut bounds, current);
                include(&mut bounds, p);
                current = p;
            }
            CubicPathCommand::Curve(a, b, c) => {
                include(&mut bounds, current);
                include(&mut bounds, c);
                for axis in 0..2 {
                    let aa = -current[axis] + 3.0 * a[axis] - 3.0 * b[axis] + c[axis];
                    let bb = 2.0 * (current[axis] - 2.0 * a[axis] + b[axis]);
                    let cc = a[axis] - current[axis];
                    let mut roots = [f64::NAN; 2];
                    if aa == 0.0 {
                        if bb != 0.0 {
                            roots[0] = -cc / bb;
                        }
                    } else {
                        let discriminant = bb * bb - 4.0 * aa * cc;
                        if discriminant >= 0.0 {
                            let root = discriminant.sqrt();
                            roots = [(-bb + root) / (2.0 * aa), (-bb - root) / (2.0 * aa)];
                        }
                    }
                    for t in roots {
                        if t > 0.0 && t < 1.0 {
                            let u = 1.0 - t;
                            include(
                                &mut bounds,
                                std::array::from_fn(|axis| {
                                    u * u * u * current[axis]
                                        + 3.0 * u * u * t * a[axis]
                                        + 3.0 * u * t * t * b[axis]
                                        + t * t * t * c[axis]
                                }),
                            );
                        }
                    }
                }
                current = c;
            }
            CubicPathCommand::Close => {}
        }
    }
    bounds[0]
        .is_finite()
        .then(|| bounds.map(|value| value as f32))
}

fn append_cubic_point(
    points: &mut Vec<GlyphPoint>,
    p: [f64; 2],
    transform: Affine,
    count: &mut usize,
) -> Result<(), String> {
    *count += 1;
    if *count > MAX_POINTS {
        return Err("native cubic raster point limit exceeded".into());
    }
    let point = GlyphPoint::new(p[0] as f32, p[1] as f32, true);
    let dx = f64::from(point.x) - p[0];
    let dy = f64::from(point.y) - p[1];
    if (f64::from(transform.xx) * dx + f64::from(transform.xy) * dy).abs() > 0.01
        || (f64::from(transform.yx) * dx + f64::from(transform.yy) * dy).abs() > 0.01
    {
        return Err("native cubic raster coordinate precision exceeds flattening tolerance".into());
    }
    points.push(point);
    Ok(())
}

fn flatten_cubic_points(
    points: &mut Vec<GlyphPoint>,
    p: [[f64; 2]; 4],
    transform: Affine,
    depth: usize,
    count: &mut usize,
    budget: &mut RasterBudget,
) -> Result<(), String> {
    budget.charge(1)?;
    let pixels = p.map(|point| {
        [
            f64::from(transform.xx) * point[0] + f64::from(transform.xy) * point[1],
            f64::from(transform.yx) * point[0] + f64::from(transform.yy) * point[1],
        ]
    });
    let distance = |point: [f64; 2]| {
        let dx = pixels[3][0] - pixels[0][0];
        let dy = pixels[3][1] - pixels[0][1];
        let length = dx * dx + dy * dy;
        let t = if length == 0.0 {
            0.0
        } else {
            (((point[0] - pixels[0][0]) * dx + (point[1] - pixels[0][1]) * dy) / length)
                .clamp(0.0, 1.0)
        };
        (point[0] - pixels[0][0] - t * dx).hypot(point[1] - pixels[0][1] - t * dy)
    };
    if distance(pixels[1]).max(distance(pixels[2])) <= 0.05 {
        return append_cubic_point(points, p[3], transform, count);
    }
    if depth >= 32 {
        return Err("native cubic subdivision limit exceeded".into());
    }
    let midpoint = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let a = midpoint(p[0], p[1]);
    let b = midpoint(p[1], p[2]);
    let c = midpoint(p[2], p[3]);
    let d = midpoint(a, b);
    let e = midpoint(b, c);
    let f = midpoint(d, e);
    flatten_cubic_points(points, [p[0], a, d, f], transform, depth + 1, count, budget)?;
    flatten_cubic_points(points, [f, e, c, p[3]], transform, depth + 1, count, budget)
}

fn flatten_cubic_commands(
    commands: &[CubicPathCommand],
    advance: f32,
    transform: Affine,
    budget: &mut RasterBudget,
) -> Result<GlyphOutline, String> {
    let mut contours = Vec::new();
    let mut points = Vec::new();
    let mut current = [0.0; 2];
    let mut count = 0;
    for command in commands {
        budget.charge(1)?;
        match *command {
            CubicPathCommand::Move(p) => {
                if !points.is_empty() {
                    contours.push(GlyphContour {
                        points: std::mem::take(&mut points),
                    });
                }
                append_cubic_point(&mut points, p, transform, &mut count)?;
                current = p;
            }
            CubicPathCommand::Line(p) => {
                append_cubic_point(&mut points, p, transform, &mut count)?;
                current = p;
            }
            CubicPathCommand::Curve(a, b, c) => {
                flatten_cubic_points(
                    &mut points,
                    [current, a, b, c],
                    transform,
                    0,
                    &mut count,
                    budget,
                )?;
                current = c;
            }
            CubicPathCommand::Close => {
                if !points.is_empty() {
                    contours.push(GlyphContour {
                        points: std::mem::take(&mut points),
                    });
                }
            }
        }
        if contours.len() > MAX_CONTOURS {
            return Err("native cubic raster contour limit exceeded".into());
        }
    }
    if !points.is_empty() {
        contours.push(GlyphContour { points });
    }
    GlyphOutline::from_contours(contours, advance)
}

fn number(output: &mut String, value: f32) {
    // TrueType stores integral points. Implied on-curve midpoints can add a half unit.
    let half_units = value.abs() * 2.0;
    if half_units <= MAX_COORDINATE * 2.0 && half_units.fract() == 0.0 {
        let half_units = half_units as u32;
        if value.is_sign_negative() {
            output.push('-');
        }
        let _ = write!(output, "{}", half_units / 2);
        if half_units % 2 == 1 {
            output.push_str(".5");
        }
        return;
    }
    let start = output.len();
    let _ = write!(output, "{value:.6}");
    while output.ends_with('0') {
        output.pop();
    }
    if output.ends_with('.') {
        output.pop();
    }
    if &output[start..] == "-0" {
        output.truncate(start);
        output.push('0');
    }
}

#[derive(Clone, Copy)]
enum Segment {
    Move(GlyphPoint),
    Line(GlyphPoint, GlyphPoint),
    Quad(GlyphPoint, GlyphPoint, GlyphPoint),
}

fn walk(contour: &GlyphContour, mut emit: impl FnMut(Segment)) {
    let points = &contour.points;
    let Some(first) = points.first().copied() else {
        return;
    };
    let last = points[points.len() - 1];
    let (start, mut index, end) = if first.on_curve {
        (first, 1, points.len())
    } else if last.on_curve {
        (last, 0, points.len() - 1)
    } else {
        (last.midpoint(first), 0, points.len())
    };
    emit(Segment::Move(start));
    let mut current = start;
    while index < end {
        let point = points[index];
        if point.on_curve {
            emit(Segment::Line(current, point));
            current = point;
            index += 1;
        } else {
            let next = if index + 1 < end {
                points[index + 1]
            } else {
                start
            };
            let target = if next.on_curve {
                next
            } else {
                point.midpoint(next)
            };
            emit(Segment::Quad(current, point, target));
            current = target;
            index += if next.on_curve { 2 } else { 1 };
        }
    }
    if current.x != start.x || current.y != start.y {
        emit(Segment::Line(current, start));
    }
}

impl Font<'_> {
    /// Decode actual glyf geometry; hinting bytecode is not applied.
    pub fn outline(&self, glyph_id: u16) -> Result<GlyphOutline, String> {
        if let Some(cff) = self.cff() {
            let glyph = self
                .glyph_by_id(glyph_id)
                .ok_or("glyph identifier outside font")?;
            return cff.outline(glyph_id, glyph.advance, self.units_per_em());
        }
        let mut outline = Decoder {
            font: self,
            stack: Vec::new(),
            points: 0,
            components: 0,
        }
        .decode(glyph_id)?;
        // The horizontal phantom point marks the pen origin, which need not
        // coincide with design-grid x=0. Normalize only the completed glyph:
        // component point attachments must use the original design coordinates.
        let origin = outline.phantom[0].x;
        for point in outline.contours.iter_mut().flat_map(|c| &mut c.points) {
            point.x -= origin;
        }
        for point in &mut outline.phantom {
            point.x -= origin;
        }
        outline.advance_width = f32::from(
            self.glyph_by_id(glyph_id)
                .ok_or("glyph identifier outside font")?
                .advance,
        );
        outline.update_bounds()?;
        Ok(outline)
    }

    /// Render the glyph with native quadratic flattening and coverage sampling.
    /// This is an unhinted rasterizer; small-size grid fitting is not implemented.
    pub fn rasterize(&self, glyph_id: u16, options: RasterOptions) -> Result<RasterGlyph, String> {
        if !options.pixels_per_em.is_finite() || !(0.25..=4096.0).contains(&options.pixels_per_em) {
            return Err("raster pixels per em must be finite and between 0.25 and 4096".into());
        }
        if !(1..=16).contains(&options.subpixel_rows) {
            return Err("raster subpixel rows must be between 1 and 16".into());
        }
        let scale = options.pixels_per_em / f32::from(self.units_per_em());
        let outline = self.outline(glyph_id)?;
        if outline.cubics.is_some() {
            let mut budget = RasterBudget::new(MAX_WORK);
            let prepared = prepare_outline(
                &outline,
                Affine {
                    xx: scale,
                    xy: 0.0,
                    yx: 0.0,
                    yy: -scale,
                    dx: 0.0,
                    dy: 0.0,
                },
                0.0,
                &mut budget,
            )?;
            let mut image = prepared.rasterize(options, &mut budget)?;
            image.advance = outline.advance_width * scale;
            return Ok(image);
        }
        raster(&outline, scale, options)
    }
}

#[derive(Clone, Copy)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

const WORK_LIMIT: &str = "native raster work limit exceeded";

pub(crate) struct RasterBudget {
    remaining: usize,
}

impl RasterBudget {
    pub(crate) fn new(work: usize) -> Self {
        Self { remaining: work }
    }
    pub(crate) fn charge(&mut self, work: usize) -> Result<(), String> {
        if self.spend(work) {
            Ok(())
        } else {
            Err(WORK_LIMIT.into())
        }
    }
    #[inline]
    fn spend(&mut self, work: usize) -> bool {
        let remaining = self.remaining.checked_sub(work);
        self.remaining = remaining.unwrap_or(self.remaining);
        remaining.is_some()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Affine {
    pub xx: f32,
    pub xy: f32,
    pub yx: f32,
    pub yy: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Affine {
    fn apply(self, point: GlyphPoint) -> GlyphPoint {
        GlyphPoint::new(
            self.xx * point.x + self.xy * point.y + self.dx,
            self.yx * point.x + self.yy * point.y + self.dy,
            point.on_curve,
        )
    }
}

/// Prepared pixel-space geometry is retained instead of per-glyph bitmaps.
/// The math painter shares one work budget across preparation and rasterization.
pub(crate) struct PreparedOutline {
    edges: Vec<Edge>,
    bounds: Option<[f32; 4]>,
}

impl PreparedOutline {
    pub(crate) fn bounds(&self) -> Option<[f32; 4]> {
        self.bounds
    }
    pub(crate) fn edge_count(&self) -> usize {
        self.edges.len()
    }
    pub(crate) fn rasterize(
        &self,
        options: RasterOptions,
        budget: &mut RasterBudget,
    ) -> Result<RasterGlyph, String> {
        let (mut result, origin) =
            raster_target(self.bounds.unwrap_or_default(), 4096, MAX_PIXELS)?;
        if result.width != 0 && result.height != 0 {
            outline_coverage(&mut result, &self.edges, options, budget, origin)?;
        }
        Ok(result)
    }

    pub(crate) fn rasterize_assembly<'a>(
        outlines: impl Clone + ExactSizeIterator<Item = &'a Self>,
        options: RasterOptions,
        budget: &mut RasterBudget,
        max_dimension: usize,
        max_pixels: usize,
    ) -> Result<RasterGlyph, String> {
        let bounds = outlines
            .clone()
            .filter_map(Self::bounds)
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .unwrap_or_default();
        let (mut result, origin) = raster_target(bounds, max_dimension, max_pixels)?;
        if result.width != 0 && result.height != 0 {
            let edge_count = outlines.clone().map(Self::edge_count).sum();
            let mut windings = vec![0_i32; outlines.len()];
            let mut filled = 0;
            let edges = outlines
                .enumerate()
                .flat_map(|(part, outline)| outline.edges.iter().map(move |edge| (edge, part)));
            coverage::<_, true>(
                &mut result,
                edges,
                edge_count,
                options,
                budget,
                origin,
                |part, direction| {
                    // Individual nonzero fills form a union, even with opposite windings.
                    let winding = &mut windings[part];
                    let inside = *winding != 0;
                    *winding += direction;
                    filled += usize::from(*winding != 0);
                    filled -= usize::from(inside);
                    filled != 0
                },
            )?;
        }
        Ok(result)
    }
}

fn raster_target(
    bounds: [f32; 4],
    max_dimension: usize,
    max_pixels: usize,
) -> Result<(RasterGlyph, [f32; 2]), String> {
    let left = bounds[0].floor();
    let top = bounds[1].floor();
    let width = (bounds[2].ceil() - left) as usize;
    let height = (bounds[3].ceil() - top) as usize;
    if width > max_dimension
        || height > max_dimension
        || width.checked_mul(height).is_none_or(|n| n > max_pixels)
    {
        return Err("glyph raster dimensions exceed the pixel limit".into());
    }
    Ok((
        RasterGlyph {
            width: width as u32,
            height: height as u32,
            left: left as i32,
            top: -(top as i32),
            advance: 0.0,
            rgba: Vec::new(),
        },
        [left, top],
    ))
}

pub(crate) fn prepare_outline(
    outline: &GlyphOutline,
    transform: Affine,
    stroke_radius: f32,
    budget: &mut RasterBudget,
) -> Result<PreparedOutline, String> {
    if [
        transform.xx,
        transform.xy,
        transform.yx,
        transform.yy,
        transform.dx,
        transform.dy,
        stroke_radius,
    ]
    .iter()
    .any(|value| !value.is_finite())
        || stroke_radius < 0.0
    {
        return Err("invalid affine glyph raster transform".into());
    }
    if let Some(commands) = &outline.cubics {
        let flattened = flatten_cubic_commands(commands, outline.advance_width, transform, budget)?;
        return prepare_outline(&flattened, transform, stroke_radius, budget);
    }
    let mut edges = Vec::new();
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut include = |point: GlyphPoint| -> Result<(), String> {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || point.x.abs() > MAX_COORDINATE
            || point.y.abs() > MAX_COORDINATE
        {
            return Err("affine glyph pixel coordinate limit exceeded".into());
        }
        bounds[0] = bounds[0].min(point.x);
        bounds[1] = bounds[1].min(point.y);
        bounds[2] = bounds[2].max(point.x);
        bounds[3] = bounds[3].max(point.y);
        Ok(())
    };
    if stroke_radius == 0.0 {
        let mut failure = None;
        for contour in &outline.contours {
            for point in &contour.points {
                include(transform.apply(*point))?;
            }
            walk(contour, |segment| {
                if failure.is_some() {
                    return;
                }
                let status = match segment {
                    Segment::Move(_) => budget.charge(1),
                    Segment::Line(a, b) => budget
                        .charge(1)
                        .and_then(|()| edge(&mut edges, transform.apply(a), transform.apply(b))),
                    Segment::Quad(a, b, c) => flatten_budget(
                        &mut edges,
                        transform.apply(a),
                        transform.apply(b),
                        transform.apply(c),
                        0,
                        budget,
                    ),
                };
                if let Err(message) = status {
                    failure = Some(message);
                }
            });
            if let Some(message) = failure {
                return Err(message);
            }
        }
    } else {
        for contour in &outline.contours {
            let mut points = Vec::new();
            let mut failure = None;
            walk(contour, |segment| {
                if failure.is_some() {
                    return;
                }
                let status = match segment {
                    Segment::Move(point) => {
                        points.push(point);
                        budget.charge(1)
                    }
                    Segment::Line(_, point) => {
                        points.push(point);
                        budget.charge(1)
                    }
                    Segment::Quad(a, b, c) => {
                        flatten_points(&mut points, a, b, c, transform, 0, budget)
                    }
                };
                if let Err(message) = status {
                    failure = Some(message);
                }
            });
            if let Some(message) = failure {
                return Err(message);
            }
            points.dedup_by(|a, b| a.x == b.x && a.y == b.y);
            if points.len() > 1
                && points[0].x == points[points.len() - 1].x
                && points[0].y == points[points.len() - 1].y
            {
                points.pop();
            }
            if points.len() < 2 {
                continue;
            }
            for index in 0..points.len() {
                let a = points[index];
                let b = points[(index + 1) % points.len()];
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let length = dx.hypot(dy);
                if length == 0.0 {
                    continue;
                }
                let nx = -dy / length * stroke_radius;
                let ny = dx / length * stroke_radius;
                polygon(
                    &mut edges,
                    &[
                        GlyphPoint::new(a.x + nx, a.y + ny, true),
                        GlyphPoint::new(a.x - nx, a.y - ny, true),
                        GlyphPoint::new(b.x - nx, b.y - ny, true),
                        GlyphPoint::new(b.x + nx, b.y + ny, true),
                    ],
                    transform,
                    &mut include,
                    budget,
                )?;
                let previous = points[(index + points.len() - 1) % points.len()];
                let px = a.x - previous.x;
                let py = a.y - previous.y;
                let previous_length = px.hypot(py);
                if previous_length == 0.0 {
                    continue;
                }
                let cross = px * dy - py * dx;
                if cross == 0.0 {
                    continue;
                }
                let side = if cross > 0.0 { -1.0 } else { 1.0 };
                let pn = GlyphPoint::new(-py / previous_length, px / previous_length, true);
                let nn = GlyphPoint::new(-dy / length, dx / length, true);
                let from = GlyphPoint::new(
                    a.x + side * stroke_radius * pn.x,
                    a.y + side * stroke_radius * pn.y,
                    true,
                );
                let to = GlyphPoint::new(
                    a.x + side * stroke_radius * nn.x,
                    a.y + side * stroke_radius * nn.y,
                    true,
                );
                let denominator = 1.0 + pn.x * nn.x + pn.y * nn.y;
                if denominator > 0.0 {
                    let factor = side * stroke_radius / denominator;
                    let tip = GlyphPoint::new(
                        a.x + (pn.x + nn.x) * factor,
                        a.y + (pn.y + nn.y) * factor,
                        true,
                    );
                    if (tip.x - a.x).hypot(tip.y - a.y) <= stroke_radius * 4.0 {
                        polygon(
                            &mut edges,
                            &[a, from, tip, to],
                            transform,
                            &mut include,
                            budget,
                        )?;
                        continue;
                    }
                }
                polygon(&mut edges, &[a, from, to], transform, &mut include, budget)?;
            }
        }
    }
    Ok(PreparedOutline {
        edges,
        bounds: bounds[0].is_finite().then_some(bounds),
    })
}

fn polygon(
    edges: &mut Vec<Edge>,
    points: &[GlyphPoint],
    transform: Affine,
    include: &mut impl FnMut(GlyphPoint) -> Result<(), String>,
    budget: &mut RasterBudget,
) -> Result<(), String> {
    budget.charge(points.len())?;
    let area: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(points.len())
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    for index in 0..points.len() {
        let a = transform.apply(points[index]);
        let b = transform.apply(points[(index + 1) % points.len()]);
        include(a)?;
        if area >= 0.0 {
            edge(edges, a, b)?;
        } else {
            edge(edges, b, a)?;
        }
    }
    Ok(())
}

fn flatten_points(
    points: &mut Vec<GlyphPoint>,
    a: GlyphPoint,
    b: GlyphPoint,
    c: GlyphPoint,
    transform: Affine,
    depth: usize,
    budget: &mut RasterBudget,
) -> Result<(), String> {
    budget.charge(1)?;
    if points.len() > MAX_EDGES / 4 {
        return Err("glyph stroke point limit exceeded".into());
    }
    let pa = transform.apply(a);
    let pb = transform.apply(b);
    let pc = transform.apply(c);
    let dx = pa.x - 2.0 * pb.x + pc.x;
    let dy = pa.y - 2.0 * pb.y + pc.y;
    if dx * dx + dy * dy <= 0.01 {
        points.push(c);
        return Ok(());
    }
    if depth >= 16 {
        return Err("glyph stroke quadratic subdivision limit exceeded".into());
    }
    let ab = a.midpoint(b);
    let bc = b.midpoint(c);
    let midpoint = ab.midpoint(bc);
    flatten_points(points, a, ab, midpoint, transform, depth + 1, budget)?;
    flatten_points(points, midpoint, bc, c, transform, depth + 1, budget)
}

fn flatten_budget(
    edges: &mut Vec<Edge>,
    a: GlyphPoint,
    b: GlyphPoint,
    c: GlyphPoint,
    depth: usize,
    budget: &mut RasterBudget,
) -> Result<(), String> {
    budget.charge(1)?;
    let dx = a.x - 2.0 * b.x + c.x;
    let dy = a.y - 2.0 * b.y + c.y;
    if dx * dx + dy * dy <= 0.01 {
        return edge(edges, a, c);
    }
    if depth >= 16 {
        return Err("glyph raster quadratic subdivision limit exceeded".into());
    }
    let ab = a.midpoint(b);
    let bc = b.midpoint(c);
    let midpoint = ab.midpoint(bc);
    flatten_budget(edges, a, ab, midpoint, depth + 1, budget)?;
    flatten_budget(edges, midpoint, bc, c, depth + 1, budget)
}

fn raster(
    outline: &GlyphOutline,
    scale: f32,
    options: RasterOptions,
) -> Result<RasterGlyph, String> {
    let left = (outline.bounds[0] * scale).floor();
    let bottom = (outline.bounds[1] * scale).floor();
    let right = (outline.bounds[2] * scale).ceil();
    let top = (outline.bounds[3] * scale).ceil();
    if [left, bottom, right, top]
        .iter()
        .any(|value| !value.is_finite() || *value < i32::MIN as f32 || *value >= i32::MAX as f32)
    {
        return Err("glyph raster bearing exceeds the coordinate limit".into());
    }
    let width = (right - left) as usize;
    let height = (top - bottom) as usize;
    if width > 4096 || height > 4096 || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS) {
        return Err("glyph raster dimensions exceed the pixel limit".into());
    }
    let mut result = RasterGlyph {
        width: width as u32,
        height: height as u32,
        left: left as i32,
        top: top as i32,
        advance: outline.advance_width * scale,
        rgba: Vec::new(),
    };
    if width == 0 || height == 0 {
        return Ok(result);
    }
    let convert = |point: GlyphPoint| {
        GlyphPoint::new(
            point.x * scale - left,
            top - point.y * scale,
            point.on_curve,
        )
    };
    let mut edges = Vec::new();
    let mut failure = None;
    let mut budget = RasterBudget::new(MAX_WORK);
    for contour in &outline.contours {
        walk(contour, |segment| {
            if failure.is_some() {
                return;
            }
            let status = match segment {
                Segment::Move(_) => budget.charge(1),
                Segment::Line(a, b) => budget
                    .charge(1)
                    .and_then(|()| edge(&mut edges, convert(a), convert(b))),
                Segment::Quad(a, b, c) => flatten_budget(
                    &mut edges,
                    convert(a),
                    convert(b),
                    convert(c),
                    0,
                    &mut budget,
                ),
            };
            if let Err(message) = status {
                failure = Some(message);
            }
        });
    }
    if let Some(failure) = failure {
        return Err(failure);
    }
    outline_coverage(&mut result, &edges, options, &mut budget, [0.0, 0.0])?;
    Ok(result)
}

fn sort_work(len: usize) -> usize {
    len.saturating_mul(len.max(1).ilog2() as usize + 1)
}

/// Adds one span and reports whether its pixels fit the work budget.
#[inline]
fn add_span(
    coverage: &mut [[f32; 4]],
    width: f32,
    start: f32,
    x: f32,
    weight: f32,
    budget: &mut RasterBudget,
) -> bool {
    // Four-pixel blocks only pay off with four-lane registers in the baseline
    // target, which the portable WebAssembly build does not have.
    if cfg!(any(
        target_feature = "sse2",
        target_feature = "neon",
        target_feature = "simd128"
    )) {
        add_span_blocks(coverage, width, start, x, weight, budget)
    } else {
        add_span_pixels(coverage, width, start, x, weight, budget)
    }
}

#[inline]
fn add_span_blocks(
    coverage: &mut [[f32; 4]],
    width: f32,
    start: f32,
    x: f32,
    weight: f32,
    budget: &mut RasterBudget,
) -> bool {
    let from = start.max(0.0);
    let to = x.min(width);
    if to > from {
        let first = usize::from(from as u16);
        // For this positive, bounded endpoint the preceding float belongs
        // to the last covered pixel, even at an exact integer boundary.
        let last = usize::from(f32::from_bits(to.to_bits() - 1) as u16);
        if !budget.spend(last + 1 - first) {
            return false;
        }
        let left = (first as u32 & !3) as f32;
        let mut lefts = [0.0, 1.0, 2.0, 3.0].map(|x: f32| left + x);
        for block in &mut coverage[first / 4..=last / 4] {
            for (pixel, left) in block.iter_mut().zip(&mut lefts) {
                let right = *left + 1.0;
                let a = if from > *left { from } else { *left };
                let b = if to < right { to } else { right };
                let covered = b - a;
                *pixel += if covered > 0.0 { covered } else { 0.0 } * weight;
                *left += 4.0;
            }
        }
    }
    true
}

#[inline]
fn add_span_pixels(
    coverage: &mut [[f32; 4]],
    width: f32,
    start: f32,
    x: f32,
    weight: f32,
    budget: &mut RasterBudget,
) -> bool {
    // WebAssembly lowers `f32::max` and `f32::min` to library calls.
    let from = if start > 0.0 { start } else { 0.0 };
    let to = if x < width { x } else { width };
    if to > from {
        let first = from as i32 as usize;
        let last = f32::from_bits(to.to_bits() - 1) as i32 as usize;
        if !budget.spend(last + 1 - first) {
            return false;
        }
        match &mut coverage.as_flattened_mut()[first..=last] {
            [only] => *only += (to - from) * weight,
            [left, full @ .., right] => {
                *left += (first as i32 as f32 + 1.0 - from) * weight;
                for pixel in full {
                    *pixel += weight;
                }
                *right += (to - last as i32 as f32) * weight;
            }
            [] => {}
        }
    }
    true
}

fn outline_coverage(
    result: &mut RasterGlyph,
    edges: &[Edge],
    options: RasterOptions,
    budget: &mut RasterBudget,
    origin: [f32; 2],
) -> Result<(), String> {
    let mut winding = 0_i32;
    coverage::<_, false>(
        result,
        edges.iter().map(|edge| (edge, ())),
        edges.len(),
        options,
        budget,
        origin,
        |(), direction| {
            winding += direction;
            winding != 0
        },
    )
}

#[derive(Clone, Copy)]
struct RowEdge<Group> {
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    /// Height of the lower endpoint, where the sweep drops the edge.
    end: f32,
    x: f32,
    direction: i32,
    group: Group,
}

impl<Group> RowEdge<Group> {
    fn new(edge: &Edge, group: Group) -> Self {
        let dy = edge.y1 - edge.y0;
        Self {
            x0: edge.x0,
            y0: edge.y0,
            dx: edge.x1 - edge.x0,
            dy,
            end: if edge.y0 < edge.y1 { edge.y1 } else { edge.y0 },
            x: 0.0,
            direction: if edge.y0 < edge.y1 { 1 } else { -1 },
            group,
        }
    }

    fn crossing(&self, y: f32) -> f32 {
        self.x0 + (y - self.y0) * self.dx / self.dy
    }
}

/// Rounds a nonnegative alpha to its nearest level, with ties upward. Adding
/// 2^23 leaves the level in the low bits without a scalar integer conversion.
#[inline]
fn alpha_level(alpha: f32) -> u32 {
    const UNIT: f32 = 8_388_608.0;
    let alpha = if alpha < 255.0 { alpha } else { 255.0 };
    let shifted = alpha + UNIT;
    // That sum rounds ties to even, so lift the ones that went down.
    let tie = u32::from(alpha - (shifted - UNIT) >= 0.5);
    shifted.to_bits() - UNIT.to_bits() + tie
}

/// Finds the first edge that ended by `y`, or the list length. Edges before
/// `slot` are known to continue. Short lists are scanned whole, because a fixed
/// number of steps predicts better than an early exit.
#[inline]
fn next_ended<Group>(edges: &[RowEdge<Group>], slot: usize, y: f32) -> usize {
    if edges.len() <= 8 {
        let scan = edges.iter().enumerate().rev();
        scan.fold(
            edges.len(),
            |first, (i, item)| {
                if item.end > y { first } else { i }
            },
        )
    } else {
        let rest = edges[slot..].iter().position(|item| item.end <= y);
        rest.map_or(edges.len(), |i| slot + i)
    }
}

/// Distinct intervals of one pixel row between vertices and sample heights.
/// Both inputs ascend, so the merge selects the next cut without branching.
#[derive(Clone)]
struct RowCuts<'a> {
    low: f32,
    last: f32,
    samples: &'a [f32],
    vertices: &'a [(f32, u32)],
}

impl Iterator for RowCuts<'_> {
    type Item = (f32, f32);

    #[inline]
    fn next(&mut self) -> Option<(f32, f32)> {
        while let Some(&offset) = self.samples.first() {
            let sample = self.low + offset;
            let vertex = self.vertices.first().map_or(f32::INFINITY, |v| v.0);
            let at_vertex = vertex < sample;
            self.vertices = &self.vertices[usize::from(at_vertex)..];
            self.samples = &self.samples[usize::from(!at_vertex)..];
            let above = self.last;
            self.last = if at_vertex { vertex } else { sample };
            if self.last != above {
                return Some((above, self.last));
            }
        }
        None
    }
}

fn coverage<'a, Group: Copy, const ASSEMBLY: bool>(
    result: &mut RasterGlyph,
    edges: impl Iterator<Item = (&'a Edge, Group)>,
    edge_count: usize,
    options: RasterOptions,
    budget: &mut RasterBudget,
    origin: [f32; 2],
    mut update_winding: impl FnMut(Group, i32) -> bool,
) -> Result<(), String> {
    let width = result.width as usize;
    let height = result.height as usize;
    let rows = usize::from(options.subpixel_rows);
    // Charge both ends as before, even when adjacent edges share a vertex.
    let endpoints = edge_count * 2;
    budget.charge(sort_work(endpoints))?;
    // Every nonhorizontal edge has one start. Keep its index with the
    // height through sorting so the sweep needs no per-edge binary search.
    // The endpoint work charge bounds the edge count below u32::MAX.
    const NO_EDGE: u32 = u32::MAX;
    let mut critical = Vec::with_capacity(endpoints);
    let mut pending = Vec::with_capacity(edge_count);
    for (edge, group) in edges {
        let index = pending.len() as u32;
        pending.push((edge, group, NO_EDGE));
        if edge.y0 < edge.y1 {
            // Replace a shared end, but keep both starts at a local minimum.
            if critical.last() == Some(&(edge.y0, NO_EDGE)) {
                critical.pop();
            }
            critical.push((edge.y0, index));
            critical.push((edge.y1, NO_EDGE));
        } else {
            if critical.last().is_none_or(|&(y, _)| y != edge.y0) {
                critical.push((edge.y0, NO_EDGE));
            }
            critical.push((edge.y1, index));
        }
    }
    critical.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Merge starts into one linked list per distinct cut, including ±0.
    critical.dedup_by(|(y, start), (last, head)| {
        if *y != *last {
            return false;
        }
        if *start != NO_EDGE {
            pending[*start as usize].2 = std::mem::replace(head, *start);
        }
        true
    });
    // Assembly work counts a full row scan plus the edges touching each row.
    let edge_scans = if ASSEMBLY {
        Some(height)
    } else {
        height
            .checked_mul(rows + 1)
            .and_then(|n| n.checked_add(critical.len()))
    };
    let scan_work = edge_scans
        .and_then(|n| n.checked_mul(edge_count))
        .ok_or("glyph raster scan work overflow")?;
    budget.charge(scan_work)?;
    result.rgba.resize(width * height * 4, 0);
    let mut coverage = vec![[0.0_f32; 4]; width.div_ceil(4)];
    let mut touch_deltas = Vec::new();
    if ASSEMBLY {
        touch_deltas.resize(height, 0_isize);
        for &(edge, _, _) in &pending {
            let start = edge.y0.min(edge.y1);
            // Assembly work includes edges that only touch the row boundary.
            let first = (start.ceil() - origin[1] - 1.0) as usize;
            let after = (edge.y0.max(edge.y1).floor() - origin[1] + 1.0) as usize;
            if let Some(count) = touch_deltas.get_mut(first) {
                *count += 1;
            }
            if let Some(count) = touch_deltas.get_mut(after) {
                *count -= 1;
            }
        }
    }
    let mut touching = 0;
    let mut row_edges: Vec<RowEdge<Group>> = Vec::with_capacity(edge_count.min(8));
    let mut offsets = [0.0; 16];
    let sample_offsets = &mut offsets[..rows];
    for (i, y) in sample_offsets.iter_mut().enumerate() {
        *y = (i + 1) as f32 / rows as f32;
    }
    let [red, green, blue, opacity] = options.color;
    let rgb = u32::from_le_bytes([red, green, blue, 0]);
    let opacity = f32::from(opacity);
    let mut vertices = critical.as_slice();
    let mut changes = vertices;
    let mut next_change = f32::NEG_INFINITY;
    let mut crossing_work = 0;

    for (row, pixels) in result.rgba.chunks_exact_mut(width * 4).enumerate() {
        coverage.fill([0.0; 4]);
        let low = origin[1] + row as f32;
        let bottom = low + 1.0;
        while let Some((&(y, _), rest)) = vertices.split_first()
            && y <= low
        {
            vertices = rest;
        }
        let inner = vertices.iter().take_while(|v| v.0 < bottom).count();
        let cuts = RowCuts {
            low,
            last: low,
            samples: sample_offsets,
            vertices: &vertices[..inner],
        };
        vertices = &vertices[inner..];
        budget.charge(sort_work(1 + rows + inner))?;
        if ASSEMBLY {
            touching += touch_deltas[row];
            budget.charge(cuts.clone().count().saturating_mul(touching as usize))?;
        }

        for (above, below) in cuts {
            let y = (above + below) * 0.5;
            let weight = (below - above) * rows as f32;
            // A midpoint can round onto a vertex. Process all starts through
            // the sampled height, skipping edges whose end was also reached.
            if next_change <= y {
                // Contours usually continue past a vertex. Reusing the slot of
                // the edge that ended keeps the list in crossing order.
                let mut slot = next_ended(&row_edges, 0, y);
                while let Some((&(v, mut head), rest)) = changes.split_first()
                    && v <= y
                {
                    while let Some(&(edge, group, next)) = pending.get(head as usize) {
                        let item = RowEdge::new(edge, group);
                        if item.end > y {
                            if let Some(old) = row_edges.get_mut(slot) {
                                *old = item;
                                slot = next_ended(&row_edges, slot + 1, y);
                            } else {
                                row_edges.push(item);
                                slot += 1;
                            }
                        }
                        head = next;
                    }
                    changes = rest;
                }
                if slot < row_edges.len() {
                    row_edges.retain(|item| item.end > y);
                }
                next_change = changes.first().map(|v| v.0).unwrap_or(f32::INFINITY);
                crossing_work = sort_work(row_edges.len());
            }
            let crossings = row_edges.as_mut_slice();
            budget.charge(crossing_work)?;
            if !ASSEMBLY
                && let [a, b] = crossings
                && a.direction != b.direction
            {
                let x = a.crossing(y) - origin[0];
                let other = b.crossing(y) - origin[0];
                if !add_span(
                    &mut coverage,
                    width as u32 as f32,
                    x.min(other),
                    x.max(other),
                    weight,
                    budget,
                ) {
                    return Err(WORK_LIMIT.into());
                }
                continue;
            }

            for item in crossings.iter_mut() {
                item.x = item.crossing(y) - origin[0];
            }
            // Intersections are finite. Equal x values (including signed
            // zeros) have no span between them, so ties need no ordering.
            if crossings.len() <= 8 {
                for i in 1..crossings.len() {
                    let mut j = i;
                    while j > 0 && crossings[j].x < crossings[j - 1].x {
                        crossings.swap(j - 1, j);
                        j -= 1;
                    }
                }
            } else {
                crossings.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
            }
            let mut inside = false;
            let mut start = 0.0_f32;
            for item in crossings {
                if inside
                    && !add_span(
                        &mut coverage,
                        width as u32 as f32,
                        start,
                        item.x,
                        weight,
                        budget,
                    )
                {
                    return Err(WORK_LIMIT.into());
                }
                inside = update_winding(item.group, item.direction);
                start = item.x;
            }
            if inside {
                return Err("unbalanced glyph raster winding".into());
            }
        }
        if cfg!(any(
            target_feature = "sse2",
            target_feature = "neon",
            target_feature = "simd128"
        )) {
            for (pixels, block) in pixels.chunks_mut(16).zip(&coverage) {
                let mut packed = [[0; 4]; 4];
                for (pixel, value) in packed.iter_mut().zip(block) {
                    *pixel = (rgb | alpha_level(value / rows as f32 * opacity) << 24).to_le_bytes();
                }
                pixels.copy_from_slice(&packed.as_flattened()[..pixels.len()]);
            }
        } else {
            for (pixel, value) in pixels.chunks_exact_mut(4).zip(coverage.as_flattened()) {
                pixel[..3].copy_from_slice(&options.color[..3]);
                let alpha = value / rows as f32 * f32::from(options.color[3]);
                // Widen before adding half so the f32 just below a tie stays below it.
                pixel[3] = (f64::from(alpha) + 0.5) as u8;
            }
        }
    }
    Ok(())
}

fn edge(edges: &mut Vec<Edge>, a: GlyphPoint, b: GlyphPoint) -> Result<(), String> {
    if a.y == b.y {
        return Ok(());
    }
    if edges.len() >= MAX_EDGES {
        return Err("glyph raster edge limit exceeded".into());
    }
    edges.push(Edge {
        x0: a.x,
        y0: a.y,
        x1: b.x,
        y1: b.y,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stem(left: f32, right: f32) -> PreparedOutline {
        stem_between(left, right, 0.0, 1.0)
    }

    fn stem_between(left: f32, right: f32, start: f32, end: f32) -> PreparedOutline {
        PreparedOutline {
            edges: vec![
                Edge {
                    x0: left,
                    y0: start,
                    x1: left,
                    y1: end,
                },
                Edge {
                    x0: right,
                    y0: end,
                    x1: right,
                    y1: start,
                },
            ],
            bounds: Some([0.0, start, 2.0, end]),
        }
    }

    #[test]
    fn two_crossings_match_union_coverage_at_pixel_and_alpha_boundaries() {
        for subpixel_rows in [1, 3, 8, 16] {
            let options = RasterOptions {
                subpixel_rows,
                color: [3, 7, 11, 1],
                ..Default::default()
            };
            for (left, right, alpha) in [
                (0.0, 2.0, [1, 1]),
                (0.5, 1.5, [1, 1]),
                (0.0, 0.5_f32.next_down(), [0, 0]),
                (1.0, 1.0, [0, 0]),
                (0.25, 0.75, [1, 0]),
            ] {
                let outline = stem(left, right);
                let image = outline
                    .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                    .unwrap();
                let union = PreparedOutline::rasterize_assembly(
                    [&outline, &outline].into_iter(),
                    options,
                    &mut RasterBudget::new(MAX_WORK),
                    2,
                    2,
                )
                .unwrap();
                assert_eq!(image.rgba, union.rgba);
                assert_eq!(image.rgba, [3, 7, 11, alpha[0], 3, 7, 11, alpha[1]]);
            }
        }
    }

    #[test]
    fn unhinted_curves_match_overlapping_union_at_fractional_sizes() {
        let font = Font::bundled().unwrap();
        for ch in ['é', '8', '∑', '@'] {
            let glyph = font.outline(font.glyph(ch).unwrap().id).unwrap();
            for pixels in [0.25, 7.625, 48.0] {
                let scale = pixels / f32::from(font.units_per_em());
                let transform = Affine {
                    xx: scale,
                    xy: scale * 0.2,
                    yx: 0.0,
                    yy: -scale,
                    dx: -0.5,
                    dy: 1.0,
                };
                let outline =
                    prepare_outline(&glyph, transform, 0.0, &mut RasterBudget::new(MAX_WORK))
                        .unwrap();
                for subpixel_rows in [1, 8, 16] {
                    let options = RasterOptions {
                        pixels_per_em: pixels,
                        subpixel_rows,
                        color: [12, 133, 45, 177],
                    };
                    let image = outline
                        .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                        .unwrap();
                    let union = PreparedOutline::rasterize_assembly(
                        [&outline, &outline].into_iter(),
                        options,
                        &mut RasterBudget::new(MAX_WORK),
                        4096,
                        MAX_PIXELS,
                    )
                    .unwrap();
                    assert_eq!(image.rgba, union.rgba, "{ch}, {pixels}, {subpixel_rows}");
                }
            }
        }
    }

    #[test]
    fn tiny_quadratic_preserves_fractional_area_between_sample_rows() {
        let arch = GlyphOutline::from_contours(
            vec![GlyphContour {
                points: vec![
                    GlyphPoint::new(0.0, 0.0, true),
                    GlyphPoint::new(1.0, 2.0, false),
                    GlyphPoint::new(2.0, 0.0, true),
                ],
            }],
            2.0,
        )
        .unwrap();
        for subpixel_rows in [1, 3, 8, 16] {
            let options = RasterOptions {
                subpixel_rows,
                color: [11, 33, 96, 240],
                ..Default::default()
            };
            for (scale, alpha) in [(0.25, 19), (0.375, 42), (0.5, 79)] {
                let image = raster(&arch, scale, options).unwrap();
                assert_eq!((image.width, image.height), (1, 1));
                assert_eq!(image.rgba, [11, 33, 96, alpha]);
            }
        }
    }

    #[test]
    fn crossing_edges_reorder_between_vertices_and_preserve_span_charges() {
        let mut bow = stem(0.0, 2.0);
        bow.edges[0].x1 = 2.0;
        bow.edges[1].x0 = 0.0;
        let bar = stem(0.5, 1.5);
        let mut combined = stem(0.5, 1.5);
        combined.edges.extend_from_slice(&bow.edges);
        let options = RasterOptions {
            color: [11, 33, 96, 240],
            subpixel_rows: 8,
            ..Default::default()
        };
        let work = 32 + 44 + 36 + 8 * 12 + 24;
        let image = combined
            .rasterize(options, &mut RasterBudget::new(work))
            .unwrap();
        assert_eq!(image.rgba, [11, 33, 96, 105, 11, 33, 96, 105]);
        assert_eq!(
            combined
                .rasterize(options, &mut RasterBudget::new(work - 1))
                .unwrap_err(),
            "native raster work limit exceeded"
        );
        let union = PreparedOutline::rasterize_assembly(
            [&bow, &bar].into_iter(),
            options,
            &mut RasterBudget::new(work),
            2,
            2,
        )
        .unwrap();
        assert_eq!(union.rgba, [11, 33, 96, 150, 11, 33, 96, 150]);
    }

    #[test]
    fn hole_opens_and_closes_at_row_boundaries_between_continuous_edges() {
        let mut frame = stem(0.0, 2.0);
        frame.edges[0].y1 = 3.0;
        frame.edges[1].y0 = 3.0;
        frame.bounds = Some([0.0, 0.0, 2.0, 3.0]);
        let mut hole = stem(1.75, 0.25);
        for edge in &mut hole.edges {
            edge.y0 += 1.0;
            edge.y1 += 1.0;
        }
        frame.edges.extend(hole.edges);
        for subpixel_rows in [1, 7, 8, 16] {
            let options = RasterOptions {
                subpixel_rows,
                color: [11, 33, 96, 240],
                ..Default::default()
            };
            let image = frame
                .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                .unwrap();
            let alpha: Vec<_> = image.rgba.chunks_exact(4).map(|p| p[3]).collect();
            assert_eq!(alpha, [240, 240, 60, 60, 240, 240]);
        }
    }

    #[test]
    fn adjacent_assembly_rows_charge_touching_edges_and_union_opposite_windings() {
        let mut upper = stem(0.0, 1.0);
        for edge in &mut upper.edges {
            edge.y0 -= 1.0;
            edge.y1 -= 1.0;
        }
        upper.bounds = Some([0.0, -1.0, 2.0, 0.0]);
        let lower = stem(1.0, 2.0);
        let mut middle = stem(1.5, 0.5);
        middle.edges[0].y0 = -1.0;
        middle.edges[1].y1 = -1.0;
        middle.bounds = Some([0.0, -1.0, 2.0, 1.0]);
        let render = |work| {
            PreparedOutline::rasterize_assembly(
                [&upper, &lower, &middle].into_iter(),
                RasterOptions {
                    subpixel_rows: 1,
                    color: [11, 33, 96, 240],
                    ..Default::default()
                },
                &mut RasterBudget::new(work),
                2,
                4,
            )
        };
        // All six edges touch both rows. Only four cross each sample.
        let work = 48 + 12 + 2 * (4 + 6 + 12 + 3);
        let image = render(work).unwrap();
        assert_eq!((image.width, image.height, image.top), (2, 2, 1));
        assert_eq!(
            image.rgba,
            [
                11, 33, 96, 240, 11, 33, 96, 120, 11, 33, 96, 120, 11, 33, 96, 240
            ]
        );
        assert_eq!(
            render(work - 1).unwrap_err(),
            "native raster work limit exceeded"
        );
    }

    #[test]
    fn fractional_span_charges_pixels_even_when_their_alpha_rounds_to_zero() {
        let options = RasterOptions {
            subpixel_rows: 1,
            ..Default::default()
        };
        for (right, pixels, alpha) in [
            (0.0_f32.next_up(), 1, 0),
            (1.0_f32.next_down(), 1, 255),
            (1.0, 1, 255),
            (1.0_f32.next_up(), 2, 255),
        ] {
            let outline = stem(0.0, right);
            let work = 12 + 8 + 4 + 4 + pixels;
            let render = |limit| outline.rasterize(options, &mut RasterBudget::new(limit));
            assert_eq!(render(work).unwrap().rgba, [0, 0, 0, alpha, 0, 0, 0, 0]);
            assert_eq!(
                render(work - 1).unwrap_err(),
                "native raster work limit exceeded"
            );
        }
    }

    #[test]
    fn split_stems_match_unsplit_coverage_across_shared_vertex_orders() {
        let options = RasterOptions {
            color: [11, 33, 96, 192],
            ..Default::default()
        };
        let mut whole = stem(0.125, 0.875);
        whole.edges.extend(stem(1.25, 1.75).edges);
        let mut split = PreparedOutline {
            edges: Vec::new(),
            bounds: whole.bounds,
        };
        for edge in &whole.edges {
            split.edges.push(Edge { y1: 0.375, ..*edge });
            split.edges.push(Edge { y0: 0.375, ..*edge });
        }
        split.edges[0].y0 = -0.0;
        for subpixel_rows in [1, 3, 8, 16] {
            let options = RasterOptions {
                subpixel_rows,
                ..options
            };
            let expected = whole
                .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                .unwrap();
            let mut work = None;
            for _ in 0..split.edges.len() {
                let mut budget = RasterBudget::new(MAX_WORK);
                let actual = split.rasterize(options, &mut budget).unwrap();
                assert_eq!(actual.rgba, expected.rgba);
                assert_eq!(budget.remaining, *work.get_or_insert(budget.remaining));
                split.edges.rotate_left(1);
            }
        }
    }

    #[test]
    fn coincident_starts_across_parts_preserve_union_and_work_cutoff() {
        let options = RasterOptions {
            subpixel_rows: 3,
            ..Default::default()
        };
        let mut parts: Vec<_> = (0..10)
            .map(|i| {
                let x = i as f32 * 0.125;
                if i % 2 == 0 {
                    stem_between(x, x + 0.875, -0.0, 1.0)
                } else {
                    stem(x + 0.875, x)
                }
            })
            .collect();
        let render = |parts: &[PreparedOutline], budget: &mut RasterBudget| {
            PreparedOutline::rasterize_assembly(parts.iter(), options, budget, 2, 2)
        };
        let mut budget = RasterBudget::new(MAX_WORK);
        let image = render(&parts, &mut budget).unwrap();
        assert_eq!(
            image.rgba,
            stem(0.0, 2.0)
                .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                .unwrap()
                .rgba
        );
        let work = MAX_WORK - budget.remaining;
        parts.reverse();
        assert_eq!(
            render(&parts, &mut RasterBudget::new(work)).unwrap().rgba,
            image.rgba
        );
        assert_eq!(
            render(&parts, &mut RasterBudget::new(work - 1)).unwrap_err(),
            "native raster work limit exceeded"
        );
    }

    #[test]
    fn rounded_midpoint_skips_an_entire_edge_and_reaches_the_next_row() {
        let y = 4_194_304.0;
        let mut outline = stem_between(0.0, 1.0, y, y + 0.5);
        outline
            .edges
            .extend(stem_between(1.0, 2.0, y + 0.5, y + 1.0).edges);
        outline
            .edges
            .extend(stem_between(0.5, 1.5, y + 1.0, y + 2.0).edges);
        outline.bounds = Some([0.0, y, 2.0, y + 2.0]);
        let options = RasterOptions {
            subpixel_rows: 1,
            color: [11, 33, 96, 240],
            ..Default::default()
        };
        let image = outline
            .rasterize(options, &mut RasterBudget::new(MAX_WORK))
            .unwrap();
        assert_eq!((image.width, image.height, image.top), (2, 2, -(y as i32)));
        assert_eq!(
            image.rgba,
            [
                11, 33, 96, 180, 11, 33, 96, 60, 11, 33, 96, 120, 11, 33, 96, 120
            ]
        );
    }

    #[test]
    fn fractional_assembly_charges_overlapping_edges_until_their_last_row() {
        let parts = [
            stem_between(0.0, 1.0, 0.0, 0.5),
            stem_between(0.5, 1.5, 0.5, 1.5),
            stem_between(1.0, 2.0, 1.5, 2.5),
            stem_between(1.5, 0.5, 1.5, 2.5),
        ];
        let render = |work| {
            PreparedOutline::rasterize_assembly(
                parts.iter(),
                RasterOptions {
                    subpixel_rows: 1,
                    color: [11, 33, 96, 240],
                    ..Default::default()
                },
                &mut RasterBudget::new(work),
                3,
                6,
            )
        };
        // Four, six and four edges touch the three rows, each split in half.
        let work = 80 + 24 + 3 * 6 + 2 * (4 + 6 + 4) + (8 + 16 + 12) + (3 + 5 + 3);
        let image = render(work).unwrap();
        assert_eq!(
            image.rgba.chunks_exact(4).map(|p| p[3]).collect::<Vec<_>>(),
            [180, 60, 120, 180, 60, 120]
        );
        assert_eq!(
            render(work - 1).unwrap_err(),
            "native raster work limit exceeded"
        );
    }

    #[test]
    fn tiny_cubic_arch_keeps_its_area_across_subrow_counts() {
        use CubicPathCommand::{Close, Curve, Move};
        let arch = GlyphOutline::from_cubic_commands(
            vec![
                Move([0.0, 0.0]),
                Curve([0.0, 1.0], [1.0, 1.0], [1.0, 0.0]),
                Close,
            ],
            1.0,
        )
        .unwrap();
        for (scale, alpha) in [(0.25, 8), (0.375, 18), (0.5, 32)] {
            let transform = Affine {
                xx: scale,
                xy: 0.0,
                yx: 0.0,
                yy: scale,
                dx: 0.25,
                dy: 0.125,
            };
            let outline =
                prepare_outline(&arch, transform, 0.0, &mut RasterBudget::new(MAX_WORK)).unwrap();
            for subpixel_rows in [1, 3, 8, 16] {
                let options = RasterOptions {
                    pixels_per_em: scale,
                    subpixel_rows,
                    color: [7, 30, 120, 240],
                };
                let image = outline
                    .rasterize(options, &mut RasterBudget::new(MAX_WORK))
                    .unwrap();
                assert_eq!((image.width, image.height), (1, 1));
                assert_eq!(image.rgba, [7, 30, 120, alpha], "{scale} {subpixel_rows}");
            }
        }
    }

    #[test]
    fn block_and_pixel_spans_accumulate_identical_coverage_and_work() {
        // Native tests cover the pixel path that only WebAssembly selects.
        // The second width also reaches spans crossing many blocks.
        for width in [13_u8, 41] {
            let extent = f32::from(width);
            let mut ends = vec![-1.5, -0.0, 1e-9, extent + 0.5, 4096.0];
            for pixel in 0..=width {
                let x = f32::from(pixel);
                ends.extend([x, x.next_down(), x.next_up(), x + 0.1, x + 0.5]);
            }
            let mut blocks = [[0.0; 4]; 11];
            let mut pixels = blocks;
            let mut limits = [400, MAX_WORK].map(RasterBudget::new);
            let mut others = [400, MAX_WORK].map(RasterBudget::new);
            for &start in &ends {
                for &end in &ends {
                    let weight = 0.1 + end.abs().min(extent) / 64.0;
                    for (a, b) in limits.iter_mut().zip(&mut others) {
                        assert_eq!(
                            add_span_blocks(&mut blocks, extent, start, end, weight, a),
                            add_span_pixels(&mut pixels, extent, start, end, weight, b)
                        );
                        assert_eq!(a.remaining, b.remaining);
                    }
                    let bits = |coverage: &[[f32; 4]]| -> Vec<u32> {
                        coverage
                            .as_flattened()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect()
                    };
                    assert_eq!(bits(&blocks), bits(&pixels), "{start} {end}");
                }
            }
        }
    }

    #[test]
    fn stems_ending_and_starting_together_keep_only_live_edges() {
        for continuing in [1, 3, 9] {
            for (ending, starting) in [(0, 4), (4, 0), (1, 5), (5, 1), (6, 6)] {
                let mut outline = PreparedOutline {
                    edges: Vec::new(),
                    bounds: Some([0.0, 0.0, 24.0, 1.0]),
                };
                let mut expected = [0_u8; 24];
                let mut draw = |x: usize, start, end, alpha| {
                    let left = x as f32 + 0.25;
                    outline
                        .edges
                        .extend(stem_between(left, left + 0.5, start, end).edges);
                    expected[x] = alpha;
                };
                // Multiplying by seven scatters the groups across the row.
                let mut columns = (0..24).map(|i| i * 7 % 24);
                for x in columns.by_ref().take(continuing) {
                    draw(x, 0.0, 1.0, 128);
                }
                for x in columns.by_ref().take(ending) {
                    draw(x, 0.0, 0.5, 64);
                }
                for x in columns.by_ref().take(starting) {
                    draw(x, 0.5, 1.0, 64);
                }
                for _ in 0..outline.edges.len() {
                    let image = outline
                        .rasterize(RasterOptions::default(), &mut RasterBudget::new(MAX_WORK))
                        .unwrap();
                    let alphas: Vec<_> = image.rgba.chunks_exact(4).map(|p| p[3]).collect();
                    assert_eq!(alphas, expected, "{continuing} {ending} {starting}");
                    outline.edges.rotate_left(1);
                }
            }
        }
    }

    #[test]
    fn two_crossings_charge_sort_and_span_work() {
        let options = RasterOptions {
            subpixel_rows: 1,
            ..Default::default()
        };
        let outline = stem(0.0, 2.0);
        let work = 12 + 8 + 4 + 4 + 2;
        assert!(
            outline
                .rasterize(options, &mut RasterBudget::new(work))
                .is_ok()
        );
        assert_eq!(
            outline
                .rasterize(options, &mut RasterBudget::new(work - 1))
                .unwrap_err(),
            "native raster work limit exceeded"
        );
    }
}
