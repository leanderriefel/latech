//! pdfTeX margin widths are properties of a line's edges, not of its interior.

use super::{BoxKind, BoxNode, CompileError, Glue, KernKind, Origin, TexEngine, parameters};
use crate::tex::boxes::{GlueKind, MAX_NODE_WORK};
use crate::tex::line_break::{Breakpoint, LineBreakError};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Margin {
    Left,
    Right,
}

#[derive(Default)]
struct BreakMargins {
    before: i64,
    after: i64,
    // A run of transparent nodes can span several possible breaks. Never
    // borrow a right-margin glyph from the line before the selected start.
    first_excluded_start: usize,
}

#[derive(Default)]
pub(in crate::tex) struct Protrusion {
    first: i64,
    breaks: Vec<BreakMargins>,
}

impl Protrusion {
    pub(in crate::tex) fn adjust_shortfall(
        &self,
        previous: Option<usize>,
        index: usize,
        shortfall: i64,
    ) -> Result<i64, LineBreakError> {
        if self.breaks.is_empty() {
            return Ok(shortfall);
        }
        let left = previous.map_or(self.first, |p| self.breaks[p].after);
        let end = &self.breaks[index];
        let right = if previous.is_some_and(|p| p >= end.first_excluded_start) {
            0
        } else {
            end.before
        };
        shortfall
            .checked_add(left + right)
            .ok_or(LineBreakError::ArithmeticOverflow("margin widths"))
    }
}

fn transparent(node: &BoxNode) -> bool {
    match node {
        BoxNode::Mark { .. }
        | BoxNode::Insertion { .. }
        | BoxNode::Adjustment { .. }
        | BoxNode::Penalty { .. }
        | BoxNode::DeferredOutput(_)
        | BoxNode::Special(_)
        | BoxNode::PdfObject { .. }
        | BoxNode::PdfLink { .. }
        | BoxNode::PdfGraphics { .. }
        | BoxNode::PdfSavePos { .. }
        | BoxNode::Language { .. } => true,
        BoxNode::Discretionary {
            pre, post, replace, ..
        } => pre.is_empty() && post.is_empty() && replace.is_empty(),
        BoxNode::Kern { width, kind, .. } => *kind == KernKind::Normal || *width == 0,
        BoxNode::MathBoundary { width, .. } => *width == 0,
        // A literal zero skip has its own glue spec, unlike zero_glue.
        BoxNode::Glue { spec, kind, .. } => {
            matches!(kind, GlueKind::Parameter(_)) && *spec == Glue::default()
        }
        BoxNode::Box { value, .. } => {
            value.kind == BoxKind::Horizontal
                && value.width == 0
                && value.height == 0
                && value.depth == 0
                && value.nodes.is_empty()
        }
        BoxNode::Glyph(_) | BoxNode::Image { .. } | BoxNode::Rule { .. } => false,
    }
}

impl Margin {
    fn split(self, nodes: &[BoxNode]) -> Option<(&BoxNode, &[BoxNode])> {
        match self {
            Self::Left => nodes.split_first(),
            Self::Right => nodes.split_last(),
        }
    }

    fn width(self, engine: &TexEngine<'_>, node: &BoxNode) -> i64 {
        let BoxNode::Glyph(glyph) = node else {
            return 0;
        };
        let Ok(character) = u8::try_from(glyph.character) else {
            return 0;
        };
        let code = match self {
            Self::Left => engine.source_font_lp_code(glyph.font, character),
            Self::Right => engine.source_font_rp_code(glyph.font, character),
        };
        let quad = engine
            .source_font_parameter(glyph.font, 6)
            .unwrap_or_default();
        // WEB's round_xn_over_d takes the sign from the quad. With a
        // negative code the signed remainder never rounds upward.
        let product = quad.abs() * code;
        quad.signum() * ((product + if product > 0 { 500 } else { 0 }) / 1000)
    }

    // None means every node was transparent. Some(0) blocks further search.
    fn search(
        self,
        engine: &TexEngine<'_>,
        mut nodes: &[BoxNode],
        work: &mut usize,
    ) -> Result<Option<i64>, LineBreakError> {
        while let Some((node, rest)) = self.split(nodes) {
            *work = work
                .checked_sub(1)
                .ok_or(LineBreakError::LimitExceeded("margin search"))?;
            nodes = rest;
            if transparent(node) {
                continue;
            }
            match node {
                BoxNode::Box { value, .. }
                    if value.kind == BoxKind::Horizontal && !value.nodes.is_empty() =>
                {
                    if let Some(width) = self.search(engine, &value.nodes, work)? {
                        return Ok(Some(width));
                    }
                }
                // Replacement material follows the discretionary marker in
                // TeX's physical list. The marker itself blocks the left edge.
                BoxNode::Discretionary { replace, .. } if self == Self::Right => {
                    return Ok(Some(self.search(engine, replace, work)?.unwrap_or(0)));
                }
                _ => return Ok(Some(self.width(engine, node))),
            }
        }
        Ok(None)
    }
}

impl TexEngine<'_> {
    pub(in crate::tex) fn box_margin_kern(
        &self,
        index: u16,
        left: bool,
        origin: Origin,
    ) -> Result<Option<i64>, CompileError> {
        use crate::tex::parameters::GlueParameter;
        let value = self
            .boxes
            .registers
            .get(&index)
            .filter(|value| value.kind == BoxKind::Horizontal)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "marginkern requires a non-void horizontal box")
            })?;
        let (margin, skip, expected) = if left {
            (Margin::Left, GlueParameter::Left, KernKind::LeftMargin)
        } else {
            (Margin::Right, GlueParameter::Right, KernKind::RightMargin)
        };
        let mut nodes = value.nodes.as_ref();
        while let Some((node, rest)) = margin.split(nodes) {
            if transparent(node)
                || matches!(node, BoxNode::Glue { kind: GlueKind::Parameter(p), .. } if *p == skip)
            {
                nodes = rest;
                continue;
            }
            if let BoxNode::Kern { width, kind, .. } = node
                && *kind == expected
            {
                return Ok(Some(*width));
            }
            break;
        }
        Ok(None)
    }

    pub(in crate::tex) fn paragraph_protrusion(
        &self,
        nodes: &[BoxNode],
        breaks: &[Breakpoint],
    ) -> Result<Protrusion, LineBreakError> {
        if self.count_value(parameters::PDF_PROTRUDE_CHARS) <= 1 {
            return Ok(Protrusion::default());
        }
        let mut work = MAX_NODE_WORK;
        let mut margins = Vec::new();
        margins
            .try_reserve_exact(breaks.len())
            .map_err(|_| LineBreakError::AllocationFailed)?;
        // Scan disjoint intervals so a run of penalties stays linear.
        let (mut cursor, mut before, mut limit) = (0, 0, 0);
        for (index, point) in breaks.iter().enumerate() {
            if let Some(width) = Margin::Right.search(self, &nodes[cursor..point.at], &mut work)? {
                before = width;
                limit = index;
            }
            cursor = point.at;
            let mut edge = BreakMargins {
                before,
                first_excluded_start: limit,
                ..Default::default()
            };
            if let Some(BoxNode::Discretionary { pre, .. }) = nodes.get(point.at)
                && let Some(last) = pre.last()
            {
                edge.before = Margin::Right.width(self, last);
                edge.first_excluded_start = index;
            }
            margins.push(edge);
        }
        let mut after = 0;
        for (point, edge) in breaks.iter().zip(&mut margins).rev() {
            if let Some(width) = Margin::Left.search(self, &nodes[point.next..cursor], &mut work)? {
                after = width;
            }
            cursor = point.next;
            edge.after = match nodes.get(point.at) {
                Some(BoxNode::Discretionary { post, .. }) if !post.is_empty() => {
                    Margin::Left.width(self, &post[0])
                }
                _ => after,
            };
        }
        let first = nodes
            .iter()
            .position(|node| {
                !matches!(
                    node,
                    BoxNode::Glue { .. }
                        | BoxNode::Penalty { .. }
                        | BoxNode::MathBoundary { .. }
                        | BoxNode::Kern { .. }
                )
            })
            .unwrap_or(nodes.len());
        let first = Margin::Left
            .search(self, &nodes[first..], &mut work)?
            .unwrap_or(0);
        Ok(Protrusion {
            first,
            breaks: margins,
        })
    }

    pub(super) fn insert_margin_kerns(
        &mut self,
        content: &mut Vec<BoxNode>,
        edges: Range<usize>,
        last_pre: Option<&BoxNode>,
        work: &mut usize,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let find = |margin: Margin, nodes: &[BoxNode], work: &mut usize| {
            margin
                .search(self, nodes, work)
                .map(Option::unwrap_or_default)
                .map_err(|error| self.source_map.error(origin, error.to_string()))
        };
        let left = find(Margin::Left, &content[edges.start..], work)?;
        let (right, position) = if let Some(last) = last_pre {
            (Margin::Right.width(self, last), content.len())
        } else {
            (
                find(Margin::Right, &content[edges.clone()], work)?,
                edges.end,
            )
        };
        let count = usize::from(left != 0) + usize::from(right != 0);
        self.charge_repacked_nodes(count, origin)?;
        content.try_reserve(count).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate margin kerns")
        })?;
        if right != 0 {
            content.insert(
                position,
                BoxNode::Kern {
                    width: -right,
                    kind: KernKind::RightMargin,
                    origin,
                },
            );
        }
        if left != 0 {
            content.insert(
                edges.start,
                BoxNode::Kern {
                    width: -left,
                    kind: KernKind::LeftMargin,
                    origin,
                },
            );
        }
        Ok(())
    }
}
