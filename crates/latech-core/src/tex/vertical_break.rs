//! TeX82 vert_break, shared by vsplit and insertion-page planning.
//! This selector never prunes a list or changes split marks. Its result retains
//! the accepted natural height/depth and the selected break's own penalty.
use super::TexEngine;
use super::boxes::BoxNode;
use super::dimensions::MAX_DIMENSION;
use crate::{CompileError, Origin};

const INF_BAD: i64 = 10_000;
const INF_PENALTY: i64 = 10_000;
const EJECT_PENALTY: i64 = -10_000;
const DEPLORABLE: i64 = 100_000;
const AWFUL_BAD: i64 = 1_073_741_823;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InfiniteShrink {
    Error,
    Finite,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Selection {
    pub(super) at: usize,
    pub(super) height: i64,
    pub(super) depth: i64,
    pub(super) penalty: i64,
    // Includes any glue scanned beyond the selected break.
    pub(super) finite_shrink_end: usize,
}

impl Selection {
    pub(super) fn make_shrink_finite(self, start: usize, nodes: &mut [BoxNode]) {
        let end = self
            .finite_shrink_end
            .saturating_sub(start)
            .min(nodes.len());
        for node in &mut nodes[..end] {
            if let BoxNode::Glue { spec, .. } = node
                && spec.shrink.amount != 0
            {
                spec.shrink.order = 0;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Error {
    pub(super) origin: Origin,
    pub(super) message: &'static str,
}

impl TexEngine<'_> {
    pub(super) fn split_infinite_shrink(&self) -> InfiniteShrink {
        if self.count_value(super::parameters::IGNORE_PRIMITIVE_ERROR) & 1 == 0 {
            InfiniteShrink::Error
        } else {
            InfiniteShrink::Finite
        }
    }

    pub(super) fn vertical_break(
        &self,
        nodes: &[BoxNode],
        target: i64,
        max_depth: i64,
        origin: Origin,
    ) -> Result<Selection, CompileError> {
        select(
            nodes,
            target,
            max_depth,
            self.split_infinite_shrink(),
            origin,
        )
        .map_err(|error| self.source_map.error(error.origin, error.message))
    }
}

pub(super) fn select(
    nodes: &[BoxNode],
    target: i64,
    max_depth: i64,
    infinite_shrink: InfiniteShrink,
    origin: Origin,
) -> Result<Selection, Error> {
    let mut height = 0;
    let mut depth = 0;
    let mut stretch = [0_i64; 4];
    let mut shrink = 0;
    let mut least_cost = AWFUL_BAD;
    let mut finite_shrink_end = 0;
    let mut best = Selection {
        at: nodes.len(),
        height: 0,
        depth: 0,
        penalty: EJECT_PENALTY,
        finite_shrink_end: 0,
    };
    for index in 0..=nodes.len() {
        let node = nodes.get(index);
        let penalty = match node {
            None => Some(EJECT_PENALTY),
            Some(BoxNode::Box { value, .. }) => {
                height = sum(sum(height, depth, origin)?, value.height, origin)?;
                depth = value.depth;
                None
            }
            Some(BoxNode::Image { image, origin }) => {
                height = sum(sum(height, depth, *origin)?, image.height, *origin)?;
                depth = image.depth;
                None
            }
            Some(BoxNode::Rule {
                height: h,
                depth: d,
                ..
            }) => {
                height = sum(sum(height, depth, origin)?, h.unwrap_or(0), origin)?;
                depth = d.unwrap_or(0);
                None
            }
            Some(BoxNode::Glue { .. }) => {
                // prev_p initially equals p, so leading glue cannot break.
                (index > 0 && precedes_break(&nodes[index - 1])).then_some(0)
            }
            Some(BoxNode::Kern { .. }) => {
                matches!(nodes.get(index + 1), Some(BoxNode::Glue { .. })).then_some(0)
            }
            Some(BoxNode::Penalty { value, .. }) => Some(*value),
            Some(
                BoxNode::Mark { .. }
                | BoxNode::Insertion { .. }
                | BoxNode::DeferredOutput(_)
                | BoxNode::Special(_)
                | BoxNode::PdfGraphics { .. }
                | BoxNode::Language { .. },
            ) => None,
            Some(
                BoxNode::MathBoundary { origin, .. }
                | BoxNode::Adjustment { origin, .. }
                | BoxNode::Discretionary { origin, .. },
            ) => {
                return Err(failure(
                    *origin,
                    "discretionary nodes cannot be split as a vertical TeX list",
                ));
            }
            Some(BoxNode::Glyph(glyph)) => {
                return Err(failure(
                    glyph.origin,
                    "glyph nodes cannot be split as a vertical TeX list",
                ));
            }
        };
        if let Some(penalty) = penalty.filter(|value| *value < INF_PENALTY) {
            let badness = if height < target {
                if stretch[1..].iter().any(|amount| *amount != 0) {
                    0
                } else {
                    tex_badness(target - height, stretch[0])
                }
            } else if height - target > shrink {
                AWFUL_BAD
            } else {
                tex_badness(height - target, shrink)
            };
            let cost = if badness == AWFUL_BAD {
                AWFUL_BAD
            } else if penalty <= EJECT_PENALTY {
                penalty
            } else if badness < INF_BAD {
                badness + penalty
            } else {
                DEPLORABLE
            };
            if cost <= least_cost {
                least_cost = cost;
                best = Selection {
                    at: index,
                    height,
                    depth,
                    penalty,
                    finite_shrink_end: 0,
                };
            }
            if cost == AWFUL_BAD || penalty <= EJECT_PENALTY {
                break;
            }
        }
        match node {
            Some(BoxNode::Glue {
                spec, origin: at, ..
            }) => {
                if spec.shrink.order != 0 && spec.shrink.amount != 0 {
                    if infinite_shrink == InfiniteShrink::Error {
                        return Err(failure(
                            *at,
                            "infinite glue shrinkage found in box being split",
                        ));
                    }
                    finite_shrink_end = index + 1;
                }
                let amount = stretch
                    .get_mut(usize::from(spec.stretch.order))
                    .ok_or_else(|| failure(*at, "invalid vertical glue stretch order"))?;
                *amount = sum(*amount, spec.stretch.amount, origin)?;
                shrink = sum(shrink, spec.shrink.amount, origin)?;
                height = sum(sum(height, depth, origin)?, spec.width, origin)?;
                depth = 0;
            }
            Some(BoxNode::Kern { width, .. }) => {
                height = sum(sum(height, depth, origin)?, *width, origin)?;
                depth = 0;
            }
            _ => {}
        }
        // The requested maximum depth can be negative even after a glue,
        // kern, mark or penalty. Correct before considering the next break.
        if depth > max_depth {
            height = sum(height, depth - max_depth, origin)?;
            depth = max_depth;
        }
    }
    best.finite_shrink_end = finite_shrink_end;
    Ok(best)
}

fn precedes_break(node: &BoxNode) -> bool {
    matches!(
        node,
        BoxNode::Box { .. }
            | BoxNode::Rule { .. }
            | BoxNode::Mark { .. }
            | BoxNode::Insertion { .. }
            | BoxNode::DeferredOutput(_)
            | BoxNode::Special(_)
            | BoxNode::PdfGraphics { .. }
            | BoxNode::Language { .. }
            | BoxNode::Image { .. }
    )
}

fn failure(origin: Origin, message: &'static str) -> Error {
    Error { origin, message }
}

fn sum(left: i64, right: i64, origin: Origin) -> Result<i64, Error> {
    left.checked_add(right)
        .filter(|value| (-MAX_DIMENSION..=MAX_DIMENSION).contains(value))
        .ok_or_else(|| failure(origin, "vertical break dimension overflow"))
}

/// WEB's integer approximation, including its large-dimension branches.
fn tex_badness(amount: i64, available: i64) -> i64 {
    if amount == 0 {
        return 0;
    }
    if available <= 0 {
        return INF_BAD;
    }
    let ratio = if amount <= 7_230_584 {
        amount * 297 / available
    } else if available >= 1_663_497 {
        amount / (available / 297)
    } else {
        amount
    };
    if ratio > 1_290 {
        INF_BAD
    } else {
        (ratio * ratio * ratio + 131_072) / 262_144
    }
}
