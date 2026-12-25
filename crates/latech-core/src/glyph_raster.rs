//! Exact-area coverage of flattened glyph edges, painted straight onto a canvas.
//!
//! Edges join into chains that run downward without turning. Each pixel row is
//! cut at its sample heights and at every edge endpoint, and a chain yields its
//! crossings for all cuts of the row together. A pixel sums its covered widths
//! in cut order, so pixels that every cut covers share one sum. A row whose
//! chains are all vertical repeats the coverage of the row above.

/// Four-lane loops only pay off with four-lane registers in the baseline target,
/// which the portable WebAssembly build does not have.
const LANES: bool = cfg!(any(
    target_feature = "sse2",
    target_feature = "neon",
    target_feature = "simd128"
));

pub(crate) const MAX_EDGES: usize = 262_144;
pub(crate) const WORK_LIMIT: &str = "native raster work limit exceeded";
const UNBALANCED: &str = "unbalanced glyph raster winding";

/// Pixels that every cut has to cover before they are worth summing apart.
const SOLID: i32 = 4;
/// Four-lane loops read and write up to this far past the end of their data.
const PAD: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct Edge {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

pub(crate) struct RasterBudget {
    pub(crate) remaining: usize,
}

impl RasterBudget {
    pub(crate) fn new(work: usize) -> Self {
        Self { remaining: work }
    }

    #[inline]
    pub(crate) fn charge(&mut self, work: usize) -> Result<(), String> {
        if self.spend(work) {
            Ok(())
        } else {
            Err(WORK_LIMIT.into())
        }
    }

    #[inline]
    pub(crate) fn spend(&mut self, work: usize) -> bool {
        let remaining = self.remaining.checked_sub(work);
        self.remaining = remaining.unwrap_or(self.remaining);
        remaining.is_some()
    }
}

/// Where the alpha of a glyph goes.
pub(crate) enum Target<'a> {
    /// Composited onto straight-alpha pixels.
    Rgba(&'a mut [u8]),
    /// Stored in blank bytes, for [`composite_alpha`] to paint later.
    Alpha(&'a mut [u8]),
}

/// The part of a canvas that one glyph covers.
pub(crate) struct Patch<'a> {
    pub target: Target<'a>,
    /// Canvas width in pixels.
    pub stride: usize,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// Pixel-space position of the patch corner in the edges' coordinates.
    pub origin: [f32; 2],
}

/// One edge of a chain. The coordinates keep the outline's own direction.
#[derive(Clone, Copy)]
struct Flow {
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    /// Height of the lower endpoint, where the next edge takes over.
    end: f32,
}

/// Consecutive edges of a contour that all run downward or all run upward,
/// stored from top to bottom.
#[derive(Clone, Copy)]
struct Chain {
    first: u32,
    start: f32,
    end: f32,
    direction: i32,
    part: u32,
}

/// A chain that crosses the current cut.
#[derive(Clone, Copy)]
struct Live {
    /// The edge that crossed the last cut.
    at: u32,
    /// The row of `Sweep::crossings` with this chain's crossings.
    row: u32,
    end: f32,
    direction: i32,
    part: u32,
}

/// The whole pixels around one span's two borders over several cuts.
#[derive(Clone, Copy)]
struct Reach {
    /// The slot in `Sweep::live` whose chain opens the span.
    slot: usize,
    from: i32,
    to: i32,
    /// Pixels between these are covered by every cut, unless they cross over.
    solid_from: i32,
    solid_to: i32,
}

/// Buffers and sweep state that successive glyphs reuse.
#[derive(Default)]
pub(crate) struct Sweep {
    flows: Vec<Flow>,
    /// All chains, ordered by their upper end.
    chains: Vec<Chain>,
    /// Distinct endpoint heights in ascending order.
    heights: Vec<f32>,
    unsorted: Vec<f32>,
    rows: Vec<u32>,
    windings: Vec<i32>,
    touching: Vec<isize>,
    /// Middle height and weight of each cut in the current row.
    middles: Vec<f32>,
    weights: Vec<f32>,
    coverage: Vec<f32>,
    /// The chains crossing the current cut, usually from left to right.
    live: Vec<Live>,
    /// Slots whose chain opens a span up to the next slot's chain.
    spans: Vec<u32>,
    balanced: bool,
    crossings: Vec<f32>,
    floors: Vec<i32>,
    ceilings: Vec<i32>,
    reaches: Vec<Reach>,
    solid: Vec<[i32; 2]>,
    order: Vec<(f32, i32, u32)>,
}

pub(crate) fn sort_work(len: usize) -> usize {
    len.saturating_mul(len.max(1).ilog2() as usize + 1)
}

/// Adds one span and reports how many pixels it touches.
#[inline]
fn add_span(coverage: &mut [f32], width: f32, start: f32, x: f32, weight: f32) -> usize {
    // WebAssembly lowers `f32::max` and `f32::min` to library calls.
    let from = if start > 0.0 { start } else { 0.0 };
    let to = if x < width { x } else { width };
    if to > from {
        let first = from as i32 as usize;
        let last = f32::from_bits(to.to_bits() - 1) as i32 as usize;
        match &mut coverage[first..=last] {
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
        last + 1 - first
    } else {
        0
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

/// Distinct intervals of one pixel row between vertices and sample heights.
/// Both inputs ascend, so the merge selects the next cut without branching.
#[derive(Clone)]
struct RowCuts<'a> {
    low: f32,
    last: f32,
    samples: &'a [f32],
    vertices: &'a [f32],
}

impl Iterator for RowCuts<'_> {
    type Item = (f32, f32);

    #[inline]
    fn next(&mut self) -> Option<(f32, f32)> {
        while let Some(&offset) = self.samples.first() {
            let sample = self.low + offset;
            let vertex = self.vertices.first().copied().unwrap_or(f32::INFINITY);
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

/// How the samples of a glyph become alpha.
#[derive(Clone, Copy)]
struct Ink {
    rgb: u32,
    opacity: f32,
    rows: f32,
}

impl Ink {
    #[inline(always)]
    fn pixel(self, value: f32) -> u32 {
        if LANES {
            self.rgb | alpha_level(value / self.rows * self.opacity) << 24
        } else {
            let alpha = value / self.rows * self.opacity;
            // Widen before adding half so the f32 just below a tie stays below it.
            self.rgb | u32::from((f64::from(alpha) + 0.5) as u8) << 24
        }
    }

    /// Paints pixels that share one coverage value.
    fn fill(self, target: &mut Target<'_>, start: usize, end: usize, value: f32) {
        let pixel = self.pixel(value).to_le_bytes();
        match target {
            Target::Rgba(rgba) => {
                let pixels = rgba[start * 4..end * 4].as_chunks_mut::<4>().0;
                if pixel[3] == u8::MAX {
                    pixels.fill(pixel);
                } else {
                    for out in pixels {
                        composite(out, pixel);
                    }
                }
            }
            Target::Alpha(alpha) => alpha[start..end].fill(pixel[3]),
        }
    }

    /// Writes one row of alpha over blank bytes.
    fn store(self, row: &mut [u8], coverage: &[f32]) {
        for (out, values) in row.chunks_mut(4).zip(coverage.chunks(4)) {
            if values.iter().fold(0, |all, value| all | value.to_bits()) != 0 {
                for (out, &value) in out.iter_mut().zip(values) {
                    *out = (self.pixel(value) >> 24) as u8;
                }
            }
        }
    }

    /// Composites one row of coverage. Most blocks are blank, opaque or land on
    /// untouched canvas, where compositing reduces to a copy.
    fn paint(self, row: &mut [u8], coverage: &[f32]) {
        const ALPHA: u128 = 0xff00_0000_ff00_0000_ff00_0000_ff00_0000;
        let (blocks, tail) = row.as_chunks_mut::<16>();
        let (inputs, input_tail) = coverage.as_chunks::<4>();
        for (block, values) in blocks.iter_mut().zip(inputs) {
            let blank = values.iter().fold(0, |all, value| all | value.to_bits()) == 0;
            if blank {
                continue;
            }
            let pixels = values.map(|value| self.pixel(value));
            let mut bytes = [[0; 4]; 4];
            for (bytes, pixel) in bytes.iter_mut().zip(pixels) {
                *bytes = pixel.to_le_bytes();
            }
            let bytes: [u8; 16] = bytes.as_flattened().try_into().expect("four pixels");
            let alpha = u128::from_le_bytes(bytes) & ALPHA;
            if alpha == ALPHA {
                *block = bytes;
            } else if u128::from_le_bytes(*block) & ALPHA == 0 {
                for (out, pixel) in block.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                    let old = u32::from_le_bytes(*out);
                    *out = if pixel >> 24 == 0 { old } else { pixel }.to_le_bytes();
                }
            } else {
                for (out, pixel) in block.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                    composite(out, pixel.to_le_bytes());
                }
            }
        }
        for (out, &value) in tail.as_chunks_mut::<4>().0.iter_mut().zip(input_tail) {
            composite(out, self.pixel(value).to_le_bytes());
        }
    }
}

/// Paints a row of stored alpha in the color's red, green and blue.
pub(crate) fn composite_alpha(row: &mut [u8], alpha: &[u8], color: [u8; 4]) {
    let [red, green, blue, _] = color;
    let rgb = u32::from_le_bytes([red, green, blue, 0]);
    let solid = (rgb | 0xff00_0000).to_le_bytes();
    let (blocks, tail) = row.as_chunks_mut::<32>();
    let (inputs, input_tail) = alpha.as_chunks::<8>();
    for (block, input) in blocks.iter_mut().zip(inputs) {
        let block = block.as_chunks_mut::<4>().0;
        match u64::from_le_bytes(*input) {
            0 => {}
            u64::MAX => block.fill(solid),
            _ => {
                let used = block.iter().fold(0, |all, pixel| all | pixel[3]);
                if used == 0 {
                    for (pixel, &alpha) in block.iter_mut().zip(input) {
                        let old = u32::from_le_bytes(*pixel);
                        let new = rgb | u32::from(alpha) << 24;
                        *pixel = if alpha == 0 { old } else { new }.to_le_bytes();
                    }
                } else {
                    for (pixel, &alpha) in block.iter_mut().zip(input) {
                        composite(pixel, [red, green, blue, alpha]);
                    }
                }
            }
        }
    }
    for (pixel, &alpha) in tail.as_chunks_mut::<4>().0.iter_mut().zip(input_tail) {
        composite(pixel, [red, green, blue, alpha]);
    }
}

/// Paints one straight-alpha pixel over another.
#[inline]
pub(crate) fn composite(pixel: &mut [u8; 4], color: [u8; 4]) {
    let alpha = color[3];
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

/// Finds where a chain crosses each of the ascending heights, starting at edge
/// `at`, and returns the last edge used. `ys` and `out` are padded.
fn trace<const WIDE: bool>(
    flows: &[Flow],
    mut at: usize,
    ys: &[f32],
    count: usize,
    left: f32,
    extent: f32,
    out: &mut [f32],
) -> usize {
    let cross = |edge: &Flow, y: f32| {
        let x = edge.x0 + (y - edge.y0) * edge.dx / edge.dy - left;
        let x = if x > 0.0 { x } else { 0.0 };
        if x < extent { x } else { extent }
    };
    if !WIDE {
        let mut edge = &flows[at];
        for (x, &y) in out[..count].iter_mut().zip(ys) {
            while edge.end <= y {
                at += 1;
                edge = &flows[at];
            }
            *x = cross(edge, y);
        }
        return at;
    }
    let mut start = 0;
    loop {
        let edge = &flows[at];
        let end = if edge.end > ys[count - 1] {
            count
        } else {
            ys[..count]
                .iter()
                .map(|&y| u32::from(y < edge.end))
                .sum::<u32>() as usize
        };
        // The next edge overwrites what a block writes past the end.
        let mut i = start;
        while i < end {
            let input: &[f32; 4] = ys[i..i + 4].try_into().expect("four heights");
            let output: &mut [f32; 4] = (&mut out[i..i + 4]).try_into().expect("four slots");
            for (x, &y) in output.iter_mut().zip(input) {
                *x = cross(edge, y);
            }
            i += 4;
        }
        if end == count {
            return at;
        }
        start = end.max(start);
        at += 1;
    }
}

/// Inserts `y` into the ascending heights before the free slot `end`.
#[inline]
fn settle(heights: &mut [f32], mut end: usize, y: f32) {
    while end > 0 && y < heights[end - 1] {
        heights[end] = heights[end - 1];
        end -= 1;
    }
    heights[end] = y;
}

/// The next whole number at or above a nonnegative crossing.
fn whole_above(x: f32) -> i32 {
    let whole = x as i32;
    whole + i32::from(whole as f32 != x)
}

/// Rounds nonnegative crossings to whole pixels in both directions. Adding 2^23
/// leaves the nearest integer in the low bits.
fn grid(xs: &[f32], floors: &mut [i32], ceilings: &mut [i32]) {
    const UNIT: f32 = 8_388_608.0;
    for ((&x, floor), ceiling) in xs.iter().zip(floors).zip(ceilings) {
        let shifted = x + UNIT;
        let nearest = shifted - UNIT;
        let whole = (shifted.to_bits() - UNIT.to_bits()) as i32;
        *floor = whole - i32::from(nearest > x);
        *ceiling = whole + i32::from(nearest < x);
    }
}

/// Adds the spans of all cuts to the pixels in `from..to`, in cut order.
/// Pixels past `to` in the last block receive zeros.
#[inline(always)]
fn add_blocks<const SPANS: usize>(
    coverage: &mut [f32],
    from: i32,
    to: i32,
    spans: [(&[f32], &[f32]); SPANS],
    weights: &[f32],
) {
    #[inline(always)]
    fn block<const N: usize, const SPANS: usize>(
        coverage: &mut [f32],
        at: usize,
        spans: [(&[f32], &[f32]); SPANS],
        weights: &[f32],
    ) {
        let pixels: &mut [f32; N] = (&mut coverage[at..at + N]).try_into().expect("block");
        let mut sums = *pixels;
        let left: [f32; N] = std::array::from_fn(|i| (at + i) as u32 as f32);
        let right = left.map(|x| x + 1.0);
        let spans = spans.map(|(from, to)| (&from[..weights.len()], &to[..weights.len()]));
        for (cut, &weight) in weights.iter().enumerate() {
            for (from, to) in spans {
                let (from, to) = (from[cut], to[cut]);
                for i in 0..N {
                    let a = if from > left[i] { from } else { left[i] };
                    let b = if to < right[i] { to } else { right[i] };
                    let covered = b - a;
                    sums[i] += if covered > 0.0 { covered } else { 0.0 } * weight;
                }
            }
        }
        *pixels = sums;
    }
    let (mut at, to) = (from as usize, to as usize);
    while at + 4 < to {
        block::<8, SPANS>(coverage, at, spans, weights);
        at += 8;
    }
    if at < to {
        block::<4, SPANS>(coverage, at, spans, weights);
    }
}

impl Sweep {
    /// Fills one outline with the nonzero rule.
    pub(crate) fn fill(
        &mut self,
        patch: Patch<'_>,
        edges: &[Edge],
        color: [u8; 4],
        subpixel_rows: u8,
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        budget.charge(sort_work(edges.len() * 2))?;
        self.clear();
        self.link(edges, 0);
        self.sweep::<false, LANES>(patch, edges, color, subpixel_rows, budget)
    }

    /// Fills the union of outlines. `ends` holds the edge count up to and
    /// including each part.
    pub(crate) fn fill_union(
        &mut self,
        patch: Patch<'_>,
        edges: &[Edge],
        ends: impl Iterator<Item = usize>,
        color: [u8; 4],
        subpixel_rows: u8,
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        budget.charge(sort_work(edges.len() * 2))?;
        self.clear();
        let (mut start, mut parts) = (0, 0);
        for end in ends {
            self.link(&edges[start..end], parts);
            start = end;
            parts += 1;
        }
        self.windings.clear();
        self.windings.resize(parts as usize, 0);
        self.sweep::<true, LANES>(patch, edges, color, subpixel_rows, budget)
    }

    fn clear(&mut self) {
        self.flows.clear();
        self.chains.clear();
        self.unsorted.clear();
    }

    /// Joins the edges of one part into chains and collects their heights.
    fn link(&mut self, edges: &[Edge], part: u32) {
        let mut rest = edges;
        while let Some(&head) = rest.first() {
            let down = head.y0 < head.y1;
            let mut turn = head.y0;
            let continues = |edge: &&Edge| {
                let joined = edge.y0 == turn && (edge.y0 < edge.y1) == down;
                turn = edge.y1;
                joined
            };
            let length = rest.iter().take_while(continues).count();
            let (run, after) = rest.split_at(length);
            rest = after;
            let first = self.flows.len();
            if self.unsorted.last() != Some(&head.y0) {
                self.unsorted.push(head.y0);
            }
            self.unsorted.extend(run.iter().map(|edge| edge.y1));
            self.flows.extend(run.iter().map(|edge| Flow {
                x0: edge.x0,
                y0: edge.y0,
                dx: edge.x1 - edge.x0,
                dy: edge.y1 - edge.y0,
                end: if down { edge.y1 } else { edge.y0 },
            }));
            let last = run[length - 1].y1;
            let (start, end) = if down {
                (head.y0, last)
            } else {
                self.flows[first..].reverse();
                (last, head.y0)
            };
            self.chains.push(Chain {
                first: first as u32,
                start,
                end,
                direction: if down { 1 } else { -1 },
                part,
            });
        }
    }

    /// Sorts the endpoint heights and drops duplicates. Heights sharing a row
    /// land in one bucket, which leaves almost nothing for the final pass.
    fn sort_heights(&mut self, height: usize, top: f32) {
        let count = self.unsorted.len();
        let row = |y: f32| ((y - top) as i32).clamp(0, height as i32) as usize;
        self.heights.clear();
        if count < 16 {
            for (end, &y) in self.unsorted.iter().enumerate() {
                self.heights.push(y);
                settle(&mut self.heights, end, y);
            }
        } else if height <= count * 4 {
            self.rows.clear();
            self.rows.resize(height + 1, 0);
            for &y in &self.unsorted {
                self.rows[row(y)] += 1;
            }
            let (mut start, mut largest) = (0, 0);
            for slot in &mut self.rows {
                largest = largest.max(*slot);
                start += std::mem::replace(slot, start);
            }
            // Heights of lower rows are smaller, and free slots stop the search.
            self.heights.resize(count, f32::NEG_INFINITY);
            let few = largest <= 32;
            for &y in &self.unsorted {
                let slot = &mut self.rows[row(y)];
                let end = *slot as usize;
                *slot += 1;
                if few {
                    settle(&mut self.heights, end, y);
                } else {
                    self.heights[end] = y;
                }
            }
            if !few {
                self.heights.sort_unstable_by(f32::total_cmp);
            }
        } else {
            self.heights.extend_from_slice(&self.unsorted);
            self.heights.sort_unstable_by(f32::total_cmp);
        }
        self.heights.dedup();
    }

    fn sweep<const UNION: bool, const WIDE: bool>(
        &mut self,
        patch: Patch<'_>,
        edges: &[Edge],
        color: [u8; 4],
        subpixel_rows: u8,
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        let Patch {
            mut target,
            stride,
            x,
            y,
            width,
            height,
            origin,
        } = patch;
        let rows = usize::from(subpixel_rows);
        self.sort_heights(height, origin[1]);
        self.chains.sort_unstable_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // Union work counts a full row scan plus the edges touching each row.
        let edge_scans = if UNION {
            Some(height)
        } else {
            height
                .checked_mul(rows + 1)
                .and_then(|n| n.checked_add(self.heights.len()))
        };
        let scan_work = edge_scans
            .and_then(|n| n.checked_mul(edges.len()))
            .ok_or("glyph raster scan work overflow")?;
        budget.charge(scan_work)?;
        self.coverage.clear();
        self.coverage.resize(width + PAD, 0.0);
        if UNION {
            self.touching.clear();
            self.touching.resize(height, 0);
            for edge in edges {
                let start = edge.y0.min(edge.y1);
                // Union work includes edges that only touch the row boundary.
                let first = (start.ceil() - origin[1] - 1.0) as usize;
                let after = (edge.y0.max(edge.y1).floor() - origin[1] + 1.0) as usize;
                if let Some(count) = self.touching.get_mut(first) {
                    *count += 1;
                }
                if let Some(count) = self.touching.get_mut(after) {
                    *count -= 1;
                }
            }
        }
        let mut touching = 0;
        let mut offsets = [0.0; 16];
        let sample_offsets = &mut offsets[..rows];
        for (i, y) in sample_offsets.iter_mut().enumerate() {
            *y = (i + 1) as f32 / rows as f32;
        }
        let sample_offsets = &*sample_offsets;
        let ink = Ink {
            rgb: u32::from_le_bytes([color[0], color[1], color[2], 0]),
            opacity: f32::from(color[3]),
            rows: rows as f32,
        };
        let heights = std::mem::take(&mut self.heights);
        let mut vertices = heights.as_slice();
        self.live.clear();
        self.wind::<UNION>();
        let mut state = Cursor {
            next: 0,
            event: f32::NEG_INFINITY,
            crossing_work: 0,
            left: origin[0],
            extent: width as u32 as f32,
        };
        // The work of the row whose coverage is still in the buffer, when the
        // edges behind it are vertical, and the height up to which they last.
        let mut kept: Option<(usize, f32)> = None;
        let mut touched = [0, 0];

        for row in 0..height {
            let low = origin[1] + row as f32;
            let bottom = low + 1.0;
            while let Some((&y, rest)) = vertices.split_first()
                && y <= low
            {
                vertices = rest;
            }
            let inner = vertices.iter().take_while(|&&y| y < bottom).count();
            let cuts = RowCuts {
                low,
                last: low,
                samples: sample_offsets,
                vertices: &vertices[..inner],
            };
            vertices = &vertices[inner..];
            budget.charge(sort_work(1 + rows + inner))?;
            if UNION {
                touching += self.touching[row];
                budget.charge(cuts.clone().count().saturating_mul(touching as usize))?;
            }
            let start = (y + row) * stride + x;
            // Weights only repeat between rows where the sample heights are
            // exact, which leaves a wide margin below 2^23.
            let plain = inner == 0 && low.abs() < 524_288.0;
            if let Some((work, until)) = kept
                && plain
                && until >= bottom
            {
                budget.charge(work)?;
                self.paint(ink, &mut target, start, touched);
                continue;
            }
            let [from, to] = touched;
            self.coverage[from as usize..(to as usize + PAD).min(width + PAD)].fill(0.0);
            self.solid.clear();
            touched = [width as i32, 0];
            self.gather(cuts, plain);
            let count = self.weights.len();
            let before = budget.remaining;
            let mut first = 0;
            while first < count {
                let y = self.middles[first];
                if state.event <= y {
                    self.change::<UNION>(&mut state, y);
                }
                let middles = &self.middles[first..count];
                let length = if state.event > middles[middles.len() - 1] {
                    middles.len()
                } else {
                    middles.iter().take_while(|&&y| y < state.event).count()
                };
                self.sum::<UNION, WIDE>(&state, first, length, &mut touched, budget)?;
                first += length;
            }
            kept = None;
            if plain && rows.is_power_of_two() && state.event >= bottom {
                let edges = self.live.iter().map(|item| self.flows[item.at as usize]);
                let until = edges.fold(state.event, |until, edge| {
                    let end = if edge.dx == 0.0 { edge.end } else { low };
                    until.min(end)
                });
                kept = Some((before - budget.remaining, until));
            }
            if touched[0] >= touched[1] {
                touched = [0, 0];
            }
            self.paint(ink, &mut target, start, touched);
        }
        self.heights = heights;
        Ok(())
    }

    /// Fills in the middle height and the weight of a row's cuts. A plain row
    /// has no vertices and exactly representable sample heights.
    fn gather(&mut self, cuts: RowCuts<'_>, plain: bool) {
        let rows = cuts.samples.len();
        let scale = rows as f32;
        self.middles.clear();
        self.weights.clear();
        if plain {
            self.middles.resize(rows, 0.0);
            self.weights.resize(rows, 0.0);
            let mut above = [cuts.low; 17];
            for (below, offset) in above[1..].iter_mut().zip(cuts.samples) {
                *below = cuts.low + offset;
            }
            let ends = above[..rows].iter().zip(&above[1..]);
            for ((y, weight), (above, below)) in
                self.middles.iter_mut().zip(&mut self.weights).zip(ends)
            {
                *y = (above + below) * 0.5;
                *weight = (below - above) * scale;
            }
        } else {
            let most = rows + cuts.vertices.len();
            self.middles.resize(most, 0.0);
            self.weights.resize(most, 0.0);
            let slots = self.middles.iter_mut().zip(&mut self.weights);
            let mut count = 0;
            for ((above, below), (y, weight)) in cuts.zip(slots) {
                *y = (above + below) * 0.5;
                *weight = (below - above) * scale;
                count += 1;
            }
            self.weights.truncate(count);
            self.middles.truncate(count);
        }
        self.middles.resize(self.weights.len() + PAD, 0.0);
    }

    fn paint(&self, ink: Ink, target: &mut Target<'_>, start: usize, touched: [i32; 2]) {
        let mut at = touched[0] as usize;
        let mixed = |target: &mut Target<'_>, from: usize, to: usize| {
            if from >= to {
                return;
            }
            let coverage = &self.coverage[from..to];
            match target {
                Target::Rgba(rgba) => {
                    ink.paint(&mut rgba[(start + from) * 4..(start + to) * 4], coverage);
                }
                Target::Alpha(alpha) => {
                    ink.store(&mut alpha[start + from..start + to], coverage);
                }
            }
        };
        if !self.solid.is_empty() {
            let value = self.weights.iter().fold(0.0, |sum, weight| sum + weight);
            for &[from, to] in &self.solid {
                let (from, to) = (from as usize, to as usize);
                mixed(target, at, from);
                ink.fill(target, start + from, start + to, value);
                at = to;
            }
        }
        mixed(target, at, touched[1] as usize);
    }

    /// Adds the spans of `count` cuts from `first`, which the same chains cross.
    fn sum<const UNION: bool, const WIDE: bool>(
        &mut self,
        state: &Cursor,
        first: usize,
        count: usize,
        touched: &mut [i32; 2],
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        let chains = self.live.len();
        if chains == 0 {
            return Ok(());
        }
        let stride = (count + PAD) & !3;
        if self.crossings.len() < chains * stride {
            self.crossings.resize(chains * stride, 0.0);
            self.floors.resize(chains * stride, 0);
            self.ceilings.resize(chains * stride, 0);
        }
        let ys = &self.middles[first..];
        for (row, item) in self.live.iter_mut().enumerate() {
            item.row = row as u32;
            let out = &mut self.crossings[row * stride..(row + 1) * stride];
            let at = trace::<WIDE>(
                &self.flows,
                item.at as usize,
                ys,
                count,
                state.left,
                state.extent,
                out,
            );
            item.at = at as u32;
        }
        // Pixel counts of longer rows could exceed their 32 bits.
        if !self.balanced || count > 1 << 16 {
            return self.sum_apart::<UNION>(state, first, count, stride, touched, budget);
        }
        if !self.ordered(count, stride) {
            let crossings = &self.crossings;
            let x = |item: &Live| crossings[item.row as usize * stride];
            self.live.sort_unstable_by(|a, b| x(a).total_cmp(&x(b)));
            self.wind::<UNION>();
            if !self.ordered(count, stride) {
                return self.sum_apart::<UNION>(state, first, count, stride, touched, budget);
            }
        }
        if !WIDE {
            return self.sum_spans(state, first, count, stride, touched, budget);
        }
        let used = chains * stride;
        grid(
            &self.crossings[..used],
            &mut self.floors[..used],
            &mut self.ceilings[..used],
        );
        let row = |slot: usize| {
            let start = self.live[slot].row as usize * stride;
            start..start + count
        };
        let mut work = state.crossing_work * count;
        self.reaches.clear();
        for &slot in &self.spans {
            let slot = slot as usize;
            let (left, right) = (row(slot), row(slot + 1));
            let mut reach = Reach {
                slot,
                from: i32::MAX,
                to: 0,
                solid_from: 0,
                solid_to: i32::MAX,
            };
            let mut pixels = 0;
            let borders = self.crossings[left.clone()]
                .iter()
                .zip(&self.crossings[right.clone()]);
            let floors = self.floors[left.clone()]
                .iter()
                .zip(&self.floors[right.clone()]);
            let ceilings = self.ceilings[left].iter().zip(&self.ceilings[right]);
            for (((x0, x1), (&floor0, &floor1)), (&ceiling0, &ceiling1)) in
                borders.zip(floors).zip(ceilings)
            {
                pixels += if x1 > x0 { ceiling1 - floor0 } else { 0 };
                reach.from = reach.from.min(floor0);
                reach.solid_from = reach.solid_from.max(ceiling0);
                reach.solid_to = reach.solid_to.min(floor1);
                reach.to = reach.to.max(ceiling1);
            }
            work += pixels as usize;
            if pixels != 0 {
                self.reaches.push(reach);
            }
        }
        budget.charge(work)?;
        let Some(last) = self.reaches.last() else {
            return Ok(());
        };
        touched[0] = touched[0].min(self.reaches[0].from);
        touched[1] = touched[1].max(last.to);
        let weights = &self.weights[first..first + count];
        let whole = count == self.weights.len();
        let mut reaches = self.reaches.as_slice();
        while let Some((&reach, mut rest)) = reaches.split_first() {
            // Spans that share a pixel have to alternate cut by cut.
            let mut to = reach.to;
            let mut shared = 1;
            while let Some((next, after)) = rest.split_first()
                && next.from < to
            {
                to = to.max(next.to);
                shared += 1;
                rest = after;
            }
            let group = &reaches[..shared];
            reaches = rest;
            let span = |reach: &Reach| {
                let borders = (row(reach.slot), row(reach.slot + 1));
                (&self.crossings[borders.0], &self.crossings[borders.1])
            };
            let coverage = self.coverage.as_mut_slice();
            let solid = shared == 1 && whole && reach.solid_to - reach.solid_from >= SOLID;
            if solid {
                self.solid.push([reach.solid_from, reach.solid_to]);
            }
            if solid {
                let span = [span(&reach)];
                add_blocks(coverage, reach.from, reach.solid_from, span, weights);
                add_blocks(coverage, reach.solid_to, reach.to, span, weights);
            } else if let [reach] = group {
                add_blocks(coverage, reach.from, to, [span(reach)], weights);
            } else if let [a, b] = group {
                add_blocks(coverage, reach.from, to, [span(a), span(b)], weights);
            } else {
                for (cut, &weight) in weights.iter().enumerate() {
                    for reach in group {
                        let (from, to) = span(reach);
                        add_span(coverage, state.extent, from[cut], to[cut], weight);
                    }
                }
            }
        }
        Ok(())
    }

    /// Adds the spans of ordered chains one pixel at a time.
    fn sum_spans(
        &mut self,
        state: &Cursor,
        first: usize,
        count: usize,
        stride: usize,
        touched: &mut [i32; 2],
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        let crossings = &self.crossings;
        let live = &self.live;
        let row = |slot: usize| {
            let start = live[slot].row as usize * stride;
            &crossings[start..start + count]
        };
        self.reaches.clear();
        for &slot in &self.spans {
            let slot = slot as usize;
            let (left, right) = (row(slot), row(slot + 1));
            let (mut from, mut solid_from) = (left[0], left[0]);
            for &x in &left[1..] {
                from = if x < from { x } else { from };
                solid_from = if x > solid_from { x } else { solid_from };
            }
            let (mut to, mut solid_to) = (right[0], right[0]);
            for &x in &right[1..] {
                to = if x > to { x } else { to };
                solid_to = if x < solid_to { x } else { solid_to };
            }
            if to > from {
                self.reaches.push(Reach {
                    slot,
                    from: from as i32,
                    to: whole_above(to),
                    solid_from: whole_above(solid_from),
                    solid_to: solid_to as i32,
                });
            }
        }
        let mut work = state.crossing_work * count;
        let weights = &self.weights[first..first + count];
        let whole = count == self.weights.len();
        let coverage = self.coverage.as_mut_slice();
        let mut reaches = self.reaches.as_slice();
        while let Some((&reach, mut rest)) = reaches.split_first() {
            // Spans that share a pixel have to alternate cut by cut.
            let mut to = reach.to;
            let mut shared = 1;
            while let Some((next, after)) = rest.split_first()
                && next.from < to
            {
                to = to.max(next.to);
                shared += 1;
                rest = after;
            }
            let group = &reaches[..shared];
            reaches = rest;
            touched[0] = touched[0].min(reach.from);
            touched[1] = touched[1].max(to);
            if let [reach] = group {
                let (left, right) = (row(reach.slot), row(reach.slot + 1));
                let borders = left.iter().zip(right).zip(weights);
                let solid = reach.solid_to - reach.solid_from;
                if whole && solid >= SOLID {
                    self.solid.push([reach.solid_from, reach.solid_to]);
                    let start = reach.solid_from as f32;
                    let end = reach.solid_to as f32;
                    for ((&from, &to), &weight) in borders {
                        work += add_span(coverage, state.extent, from, start, weight);
                        work += add_span(coverage, state.extent, end, to, weight);
                    }
                    work += solid as usize * count;
                } else {
                    for ((&from, &to), &weight) in borders {
                        work += add_span(coverage, state.extent, from, to, weight);
                    }
                }
            } else {
                for (cut, &weight) in weights.iter().enumerate() {
                    for reach in group {
                        let (from, to) = (row(reach.slot)[cut], row(reach.slot + 1)[cut]);
                        work += add_span(coverage, state.extent, from, to, weight);
                    }
                }
            }
        }
        budget.charge(work)
    }

    /// Whether the chains cross every cut from left to right.
    fn ordered(&self, count: usize, stride: usize) -> bool {
        let row = |item: &Live| {
            let start = item.row as usize * stride;
            &self.crossings[start..start + count]
        };
        self.live.windows(2).all(|pair| {
            let crossed = row(&pair[0]).iter().zip(row(&pair[1]));
            crossed.fold(0, |bad, (a, b)| bad | u32::from(b < a)) == 0
        })
    }

    /// Sorts and sums each cut on its own, for chains that cross each other.
    #[inline(never)]
    fn sum_apart<const UNION: bool>(
        &mut self,
        state: &Cursor,
        first: usize,
        count: usize,
        stride: usize,
        touched: &mut [i32; 2],
        budget: &mut RasterBudget,
    ) -> Result<(), String> {
        *touched = [0, state.extent as i32];
        for cut in 0..count {
            let weight = self.weights[first + cut];
            self.order.clear();
            self.order.extend(self.live.iter().map(|item| {
                let x = self.crossings[item.row as usize * stride + cut];
                (x, item.direction, item.part)
            }));
            // Equal crossings have no span between them, so ties need no order.
            self.order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut work = state.crossing_work;
            let mut winding = 0;
            let mut start = None;
            for &(x, direction, part) in &self.order {
                if let Some(from) = start {
                    work += add_span(&mut self.coverage, state.extent, from, x, weight);
                }
                winding += turn::<UNION>(&mut self.windings, direction, part);
                start = (winding != 0).then_some(x);
            }
            budget.charge(work)?;
            if winding != 0 {
                return Err(UNBALANCED.into());
            }
        }
        Ok(())
    }

    /// Records which neighbouring chains enclose ink.
    fn wind<const UNION: bool>(&mut self) {
        self.spans.clear();
        let mut winding = 0;
        for (slot, item) in self.live.iter().enumerate() {
            winding += turn::<UNION>(&mut self.windings, item.direction, item.part);
            if winding != 0 {
                self.spans.push(slot as u32);
            }
        }
        self.balanced = winding == 0;
        if !self.balanced {
            self.windings.fill(0);
        }
    }

    /// Drops the chains that ended by `y` and adds those that started. A middle
    /// height can round onto a vertex, which may skip a whole chain.
    #[inline(never)]
    fn change<const UNION: bool>(&mut self, state: &mut Cursor, y: f32) {
        self.live.retain(|item| item.end > y);
        while let Some(chain) = self.chains.get(state.next)
            && chain.start <= y
        {
            state.next += 1;
            if chain.end > y {
                self.live.push(Live {
                    at: chain.first,
                    row: 0,
                    end: chain.end,
                    direction: chain.direction,
                    part: chain.part,
                });
            }
        }
        let start = self
            .chains
            .get(state.next)
            .map_or(f32::INFINITY, |chain| chain.start);
        state.event = self
            .live
            .iter()
            .fold(start, |event, item| event.min(item.end));
        state.crossing_work = sort_work(self.live.len());
        self.wind::<UNION>();
    }
}

/// The change in winding across one chain. Individual nonzero fills form a
/// union, even with opposite windings.
#[inline]
fn turn<const UNION: bool>(windings: &mut [i32], direction: i32, part: u32) -> i32 {
    if !UNION {
        return direction;
    }
    let part = &mut windings[part as usize];
    let inside = *part != 0;
    *part += direction;
    i32::from(*part != 0) - i32::from(inside)
}

/// Position of a sweep in the sorted chains.
struct Cursor {
    /// The next chain to start.
    next: usize,
    /// The height at which a chain next starts or ends.
    event: f32,
    crossing_work: usize,
    left: f32,
    extent: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_and_single_spans_accumulate_identical_coverage() {
        // Native tests cover the scalar path that only WebAssembly selects.
        for width in [13_u8, 41] {
            let extent = f32::from(width);
            let mut ends = vec![0.0, 1e-9];
            for pixel in 0..=width {
                let x = f32::from(pixel);
                ends.extend([x, x.next_down().max(0.0), x.next_up(), x + 0.1, x + 0.5]);
            }
            ends.retain(|&x| x <= extent);
            let mut blocks = [0.0; 41 + PAD];
            let mut single = blocks;
            for &start in &ends {
                for &end in &ends {
                    let weights = [0.1 + end / 64.0, 0.7];
                    let (from, to) = ([start, 1.25], [end, 2.5]);
                    let mut count = 0;
                    for cut in 0..2 {
                        count += add_span(&mut single, extent, from[cut], to[cut], weights[cut]);
                    }
                    let mut whole = [[0; 4]; 2];
                    let xs = [from[0], from[1], to[0], to[1]];
                    let [floors, ceilings] = &mut whole;
                    grid(&xs, floors, ceilings);
                    let pixels: i32 = (0..2)
                        .filter(|&cut| to[cut] > from[cut])
                        .map(|cut| ceilings[cut + 2] - floors[cut])
                        .sum();
                    assert_eq!(count, pixels as usize, "{start} {end}");
                    let first = floors[0].min(floors[1]);
                    let last = ceilings[2].max(ceilings[3]);
                    add_blocks(&mut blocks, first, last, [(&from, &to)], &weights);
                    assert_eq!(blocks.map(f32::to_bits), single.map(f32::to_bits));
                }
            }
        }
    }

    #[test]
    fn painted_rows_match_pixel_compositing() {
        let mut state = 7_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 16
        };
        let samples = [0.0, 0.0, 0.0, 0.01, 4.0, 7.97, 8.0, 8.0, 8.0];
        for round in 0..2000_u32 {
            let width = 1 + round as usize % 23;
            let color = next().to_le_bytes();
            let ink = Ink {
                rgb: u32::from_le_bytes([color[0], color[1], 9, 0]),
                opacity: if round % 3 == 0 { 255.0 } else { 177.0 },
                rows: 8.0,
            };
            let mut coverage = vec![0.0; width];
            for value in &mut coverage {
                *value = samples[next() as usize % samples.len()];
            }
            let mut actual: Vec<u8> = (0..width)
                .flat_map(|_| match next() % 4 {
                    0 | 1 => [0; 4],
                    2 => [color[0], color[1], 9, 0],
                    _ => next().to_le_bytes(),
                })
                .collect();
            let mut expected = actual.clone();
            let mut separate = actual.clone();
            ink.paint(&mut actual, &coverage);
            let pixels = expected.as_chunks_mut::<4>().0;
            for (pixel, &value) in pixels.iter_mut().zip(&coverage) {
                composite(pixel, ink.pixel(value).to_le_bytes());
            }
            assert_eq!(actual, expected, "round {round}");
            let mut stored = vec![0; width];
            ink.store(&mut stored, &coverage);
            composite_alpha(&mut separate, &stored, [color[0], color[1], 9, 255]);
            assert_eq!(separate, expected, "round {round}");
        }
    }

    #[test]
    fn portable_and_four_lane_sweeps_paint_the_same_pixels() {
        let mut state = 11_u32;
        let mut next = |limit: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) % limit
        };
        for round in 0..600 {
            let (width, height) = (3 + next(30) as usize, 3 + next(30) as usize);
            let mut edges = Vec::new();
            let mut ends = Vec::new();
            for _ in 0..1 + next(4) {
                // Whole and quarter coordinates produce ties and shared rows.
                let mut point = || {
                    let at = |size: usize, n: u32| (n as f32 / 4.0).min(size as f32);
                    let scale = if round % 3 == 0 { 1.0 } else { 0.937 };
                    let x = at(width, next(width as u32 * 4 + 1)) * scale;
                    (x, at(height, next(height as u32 * 4 + 1)) * scale)
                };
                let points: Vec<_> = (0..3 + round % 9).map(|_| point()).collect();
                for (index, &(x0, y0)) in points.iter().enumerate() {
                    let (x1, y1) = points[(index + 1) % points.len()];
                    if y0 != y1 {
                        edges.push(Edge { x0, y0, x1, y1 });
                    }
                }
                ends.push(edges.len());
            }
            let paint = |union: bool, wide: bool| {
                let mut rgba = vec![0; width * height * 4];
                let patch = Patch {
                    target: Target::Rgba(&mut rgba),
                    stride: width,
                    x: 0,
                    y: 0,
                    width,
                    height,
                    origin: [0.0, 0.0],
                };
                let mut sweep = Sweep::default();
                let mut budget = RasterBudget::new(1 << 30);
                let (color, rows) = ([1, 2, 3, 200], 1 + round as u8 % 16);
                sweep.clear();
                let mut start = 0;
                for (part, &end) in ends.iter().enumerate() {
                    sweep.link(&edges[start..end], if union { part as u32 } else { 0 });
                    start = end;
                }
                sweep.windings.resize(ends.len(), 0);
                match (union, wide) {
                    (false, false) => {
                        sweep.sweep::<false, false>(patch, &edges, color, rows, &mut budget)
                    }
                    (false, true) => {
                        sweep.sweep::<false, true>(patch, &edges, color, rows, &mut budget)
                    }
                    (true, false) => {
                        sweep.sweep::<true, false>(patch, &edges, color, rows, &mut budget)
                    }
                    (true, true) => {
                        sweep.sweep::<true, true>(patch, &edges, color, rows, &mut budget)
                    }
                }
                .unwrap();
                (rgba, budget.remaining)
            };
            for union in [false, true] {
                assert!(paint(union, false) == paint(union, true), "{round} {union}");
            }
        }
    }

    #[test]
    fn heights_come_out_sorted_and_distinct() {
        let mut state = 3_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for (count, height) in [
            (0, 4),
            (3, 9),
            (15, 2),
            (16, 60),
            (40, 1),
            (90, 30),
            (20, 500),
        ] {
            for _ in 0..50 {
                let mut sweep = Sweep::default();
                let top = -3.0;
                let list =
                    (0..count).map(|_| top + (next() % (height as u32 * 8 + 1)) as f32 / 8.0);
                sweep.unsorted.extend(list);
                let mut expected = sweep.unsorted.clone();
                expected.sort_by(f32::total_cmp);
                expected.dedup();
                sweep.sort_heights(height, top);
                assert_eq!(sweep.heights, expected);
            }
        }
    }
}
