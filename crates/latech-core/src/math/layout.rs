//! Shared storage for the boxes of one expression.
//!
//! A box owns nothing. It names the runs, pieces and rules it occupies, and its
//! parent shifts those entries where they already are. Parsing appends boxes in
//! source order, so a finished box is always a contiguous range of each buffer.
use super::markup::Part;
use super::{MathPiece, MathRule, Origin};

/// One source character's extracted text. Every painted glyph belongs to a run.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub character: char,
    /// Some native composites extract as two characters.
    pub second: Option<char>,
    pub origin: Origin,
}

/// The entries a box occupies in one buffer.
#[derive(Clone, Copy, Default)]
pub(super) struct Range {
    start: u32,
    len: u32,
}

impl Range {
    /// The last entry of a buffer that holds `length` entries.
    fn last(length: usize) -> Self {
        Self {
            start: u32::try_from(length - 1).expect("math layout entry count"),
            len: 1,
        }
    }

    fn span(self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }

    /// Adds the adjacent range `other`. Empty ranges have no position.
    fn extend(&mut self, other: Self) {
        if other.len == 0 {
            return;
        }
        if self.len == 0 {
            self.start = other.start;
        }
        debug_assert_eq!(self.start + self.len, other.start, "adjacent math boxes");
        self.len += other.len;
    }

    fn of<T>(self, items: &[T]) -> &[T] {
        &items[self.span()]
    }

    fn of_mut<T>(self, items: &mut [T]) -> &mut [T] {
        &mut items[self.span()]
    }
}

/// A box in em units around its own origin, with y increasing upward.
#[derive(Clone, Copy, Default)]
pub(super) struct Layout {
    pub runs: Range,
    pub pieces: Range,
    pub rules: Range,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub markup: Part,
}

impl Layout {
    /// Reports whether extracting the box yields no text.
    pub fn is_blank(&self) -> bool {
        self.runs.len == 0
    }
}

#[derive(Default)]
pub(super) struct Canvas {
    pub runs: Vec<Run>,
    /// `range.start` holds the piece's run index until the layout is complete.
    pub pieces: Vec<MathPiece>,
    pub rules: Vec<MathRule>,
    pub parts: Vec<Part>,
}

impl Canvas {
    pub fn with_capacity(tokens: usize) -> Self {
        let glyphs = tokens.min(1024);
        Self {
            runs: Vec::with_capacity(glyphs),
            pieces: Vec::with_capacity(glyphs),
            rules: Vec::new(),
            parts: Vec::with_capacity(glyphs * 4),
        }
    }

    pub fn push_run(&mut self, layout: &mut Layout, run: Run) {
        self.runs.push(run);
        layout.runs.extend(Range::last(self.runs.len()));
    }

    /// Appends a glyph extracted through the box's last run.
    pub fn push_piece(&mut self, layout: &mut Layout, mut piece: MathPiece) {
        piece.range.start = layout.runs.span().end - 1;
        self.pieces.push(piece);
        layout.pieces.extend(Range::last(self.pieces.len()));
    }

    pub fn push_rule(&mut self, layout: &mut Layout, rule: MathRule) {
        self.rules.push(rule);
        layout.rules.extend(Range::last(self.rules.len()));
    }

    pub fn runs(&self, layout: &Layout) -> &[Run] {
        layout.runs.of(&self.runs)
    }

    pub fn runs_mut(&mut self, layout: &Layout) -> &mut [Run] {
        layout.runs.of_mut(&mut self.runs)
    }

    /// The run index that `runs` starts at, for pieces of the same box.
    pub fn first_run(&self, layout: &Layout) -> usize {
        layout.runs.start as usize
    }

    pub fn pieces(&self, layout: &Layout) -> &[MathPiece] {
        layout.pieces.of(&self.pieces)
    }

    pub fn pieces_mut(&mut self, layout: &Layout) -> &mut [MathPiece] {
        layout.pieces.of_mut(&mut self.pieces)
    }

    pub fn rules(&self, layout: &Layout) -> &[MathRule] {
        layout.rules.of(&self.rules)
    }

    pub fn rules_mut(&mut self, layout: &Layout) -> &mut [MathRule] {
        layout.rules.of_mut(&mut self.rules)
    }

    /// Removes the last box.
    pub fn discard(&mut self, mut layout: Layout) {
        self.erase_ink(&mut layout);
        let kept = self.runs.len() - layout.runs.len as usize;
        self.runs.truncate(kept);
    }

    /// Removes the last box's ink and keeps its text and dimensions.
    pub fn erase_ink(&mut self, layout: &mut Layout) {
        let kept = self.pieces.len() - layout.pieces.len as usize;
        self.pieces.truncate(kept);
        let kept = self.rules.len() - layout.rules.len as usize;
        self.rules.truncate(kept);
        layout.pieces.len = 0;
        layout.rules.len = 0;
    }

    /// Moves `child` into `parent`, which must end where the child starts.
    pub fn place(&mut self, parent: &mut Layout, child: Layout, x: f32, y: f32) {
        for piece in self.pieces_mut(&child) {
            piece.x += x;
            piece.y += y;
        }
        for rule in self.rules_mut(&child) {
            rule.x += x;
            rule.y += y;
        }
        parent.runs.extend(child.runs);
        parent.pieces.extend(child.pieces);
        parent.rules.extend(child.rules);
        parent.height = parent.height.max(y + child.height);
        parent.depth = parent.depth.max(child.depth - y);
    }

    /// Places `child` at the parent's right edge. Markup is left to the caller.
    pub fn append(&mut self, parent: &mut Layout, child: Layout) {
        self.place(parent, child, parent.width, 0.0);
        parent.width += child.width;
    }

    pub fn scaled(&mut self, mut layout: Layout, scale: f32) -> Layout {
        layout.width *= scale;
        layout.height *= scale;
        layout.depth *= scale;
        for piece in self.pieces_mut(&layout) {
            piece.x *= scale;
            piece.y *= scale;
            piece.size *= scale;
        }
        for rule in self.rules_mut(&layout) {
            rule.x *= scale;
            rule.y *= scale;
            rule.width *= scale;
            rule.height *= scale;
        }
        layout
    }

    pub fn stretch(&mut self, mut layout: Layout, x: f32, y: f32) -> Layout {
        layout.width *= x;
        layout.height *= y;
        layout.depth *= y;
        for piece in self.pieces_mut(&layout) {
            piece.x *= x;
            piece.y *= y;
            piece.x_scale *= x;
            piece.y_scale *= y;
        }
        for rule in self.rules_mut(&layout) {
            rule.x *= x;
            rule.y *= y;
            rule.width *= x;
            rule.height *= y;
        }
        layout
    }

    /// Appends a second copy of a box.
    pub fn duplicate(&mut self, layout: Layout) -> Layout {
        let copy = Layout {
            runs: Range {
                start: self.runs.len() as u32,
                ..layout.runs
            },
            pieces: Range {
                start: self.pieces.len() as u32,
                ..layout.pieces
            },
            rules: Range {
                start: self.rules.len() as u32,
                ..layout.rules
            },
            ..layout
        };
        self.runs.extend_from_within(layout.runs.span());
        self.pieces.extend_from_within(layout.pieces.span());
        self.rules.extend_from_within(layout.rules.span());
        for piece in self.pieces_mut(&copy) {
            piece.range.start += (copy.runs.start - layout.runs.start) as usize;
        }
        copy
    }

    /// Reorders adjacent boxes to paint and extract in the given order, which
    /// can differ from the order in which their sizes had to be known. Boxes
    /// that lie between two of these must be listed as well.
    pub fn arrange(&mut self, boxes: &mut [Layout]) {
        reorder(
            &mut self.runs,
            boxes,
            |layout| &mut layout.runs,
            |layout, before| {
                for piece in layout.pieces.of_mut(&mut self.pieces) {
                    piece.range.start =
                        piece.range.start - before as usize + layout.runs.start as usize;
                }
            },
        );
        reorder(
            &mut self.pieces,
            boxes,
            |layout| &mut layout.pieces,
            |_, _| {},
        );
        reorder(
            &mut self.rules,
            boxes,
            |layout| &mut layout.rules,
            |_, _| {},
        );
    }
}

/// Rotates each box's items into place. `moved` learns the box's old start.
fn reorder<T>(
    items: &mut [T],
    boxes: &mut [Layout],
    range: impl Fn(&mut Layout) -> &mut Range,
    mut moved: impl FnMut(&Layout, u32),
) {
    let occupied = boxes.iter_mut().map(&range).filter(|range| range.len != 0);
    let Some(mut cursor) = occupied.map(|range| range.start).min() else {
        return;
    };
    for index in 0..boxes.len() {
        let Range { start, len } = *range(&mut boxes[index]);
        if len == 0 {
            continue;
        }
        if start != cursor {
            items[cursor as usize..(start + len) as usize].rotate_right(len as usize);
            for layout in &mut boxes[index + 1..] {
                let other = range(layout);
                if other.len != 0 && other.start < start {
                    let before = other.start;
                    other.start += len;
                    moved(layout, before);
                }
            }
            range(&mut boxes[index]).start = cursor;
            moved(&boxes[index], start);
        }
        cursor += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Span;

    fn boxed(canvas: &mut Canvas, text: &str) -> Layout {
        let mut layout = Layout::default();
        for character in text.chars() {
            let origin = Origin {
                span: Span { start: 0, end: 0 },
                expansion: None,
            };
            canvas.push_run(
                &mut layout,
                Run {
                    character,
                    second: None,
                    origin,
                },
            );
            canvas.push_piece(
                &mut layout,
                MathPiece {
                    glyph_id: character as u16,
                    range: origin.span,
                    origin,
                    x: 0.0,
                    y: 0.0,
                    size: 1.0,
                    italic: false,
                    bold: false,
                    assembled: false,
                    x_scale: 1.0,
                    y_scale: 1.0,
                    color: None,
                },
            );
        }
        layout
    }

    #[test]
    fn arranged_boxes_keep_each_glyph_with_its_run() {
        let mut canvas = Canvas::default();
        let lower = boxed(&mut canvas, "ab");
        let empty = boxed(&mut canvas, "");
        let upper = boxed(&mut canvas, "cde");
        let base = boxed(&mut canvas, "f");
        let copy = canvas.duplicate(upper);
        let mut order = [base, empty, upper, copy, lower];
        canvas.arrange(&mut order);
        let texts = order.map(|layout| {
            let runs = canvas.runs(&layout).iter();
            runs.map(|run| run.character).collect::<String>()
        });
        assert_eq!(texts, ["f", "", "cde", "cde", "ab"]);
        assert_eq!(canvas.pieces.len(), 9);
        for (index, piece) in canvas.pieces.iter().enumerate() {
            assert_eq!(piece.range.start, index);
            assert_eq!(piece.glyph_id, canvas.runs[index].character as u16);
        }
    }
}
