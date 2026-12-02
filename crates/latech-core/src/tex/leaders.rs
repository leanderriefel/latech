//! TeX leader glue and its shared integer shipout placement.
use super::boxes::{BoxKind, BoxNode, Command, GlueKind, TexBox};
use super::dimensions::RegisterKind;
use super::{Primitive, TexEngine, TexToken};
use crate::{CompileError, Origin};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LeaderKind {
    Aligned,
    Centered,
    Expanded,
}

#[derive(Clone, Debug)]
pub(crate) enum LeaderBody {
    Box(Rc<TexBox>),
    Rule {
        width: Option<i64>,
        height: Option<i64>,
        depth: Option<i64>,
        origin: Origin,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Leaders {
    pub(crate) kind: LeaderKind,
    pub(crate) body: LeaderBody,
}

impl LeaderBody {
    pub(crate) fn dimensions(&self) -> (i64, i64, i64) {
        match self {
            Self::Box(value) => (value.width, value.height, value.depth),
            Self::Rule {
                width,
                height,
                depth,
                ..
            } => (width.unwrap_or(0), height.unwrap_or(0), depth.unwrap_or(0)),
        }
    }
}

/// WEB hlist_out/vlist_out use the containing list's edge as the aligned grid
/// origin. The 10sp tolerance is applied to placement, never to glue advance.
pub(crate) struct LeaderPositions {
    next: i128,
    step: i128,
    extent: i128,
    edge: i128,
}

pub(crate) fn positions(
    kind: LeaderKind,
    position: i64,
    anchor: i64,
    span: i64,
    extent: i64,
) -> Result<LeaderPositions, &'static str> {
    if span <= 0 || extent <= 0 {
        return Ok(LeaderPositions {
            next: 1,
            step: 1,
            extent: 1,
            edge: 0,
        });
    }
    let (position, anchor, span, extent) = (
        i128::from(position),
        i128::from(anchor),
        i128::from(span) + 10,
        i128::from(extent),
    );
    let edge = position + span;
    let (next, gap) = match kind {
        LeaderKind::Aligned => {
            let mut first = anchor + extent * ((position - anchor) / extent);
            if first < position {
                first += extent;
            }
            (first, 0)
        }
        LeaderKind::Centered => (position + (span % extent) / 2, 0),
        LeaderKind::Expanded => {
            let count = span / extent;
            let remainder = span % extent;
            let gap = remainder / (count + 1);
            (position + (remainder - (count - 1) * gap) / 2, gap)
        }
    };
    if i64::try_from(edge).is_err() || i64::try_from(next).is_err() {
        return Err("leader placement coordinate overflow");
    }
    Ok(LeaderPositions {
        next,
        step: extent + gap,
        extent,
        edge,
    })
}

impl Iterator for LeaderPositions {
    type Item = i64;
    fn next(&mut self) -> Option<i64> {
        if self.next + self.extent > self.edge {
            return None;
        }
        let value = self.next;
        self.next += self.step;
        Some(i64::try_from(value).expect("leader placement bounds checked"))
    }
}

impl TexEngine<'_> {
    fn next_leader_operand(&mut self, origin: Origin) -> Result<TexToken, CompileError> {
        loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing leader box or following glue")
            })?;
            if !self.raw_noexpand
                && !matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                return Ok(token);
            }
        }
    }

    pub(super) fn execute_leaders(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let token = self.next_leader_operand(origin)?;
        let body = match self.primitive_meaning(token.kind) {
            Some(Primitive::Box(Command::Hrule | Command::Vrule)) => {
                let Some(Primitive::Box(rule)) = self.primitive_meaning(token.kind) else {
                    unreachable!()
                };
                let BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } = self.scan_rule(rule, token.origin)?
                else {
                    unreachable!("rule scanner returns a rule")
                };
                LeaderBody::Rule {
                    width,
                    height,
                    depth,
                    origin,
                }
            }
            Some(Primitive::Box(
                Command::Hbox
                | Command::Vbox
                | Command::Vtop
                | Command::Vsplit
                | Command::Box
                | Command::Copy
                | Command::Lastbox,
            )) => {
                let Some((value, shift)) = self.read_box_specification(token)? else {
                    // A void box never reaches box_end's glue scan. Its following
                    // token remains available to the ordinary command loop.
                    return Ok(());
                };
                debug_assert_eq!(shift, 0);
                LeaderBody::Box(value)
            }
            _ => {
                return Err(self
                    .source_map
                    .error(token.origin, "leaders require a box or rule"));
            }
        };
        let token = self.next_leader_operand(origin)?;
        let horizontal = self.in_source_math()
            || self
                .boxes
                .active
                .last()
                .is_some_and(|builder| builder.kind == BoxKind::Horizontal);
        let skip = match self.primitive_meaning(token.kind) {
            Some(Primitive::Box(skip))
                if matches!(
                    skip,
                    Command::Hskip
                        | Command::Hfil
                        | Command::Hfill
                        | Command::Hss
                        | Command::Hfilneg
                ) && horizontal =>
            {
                skip
            }
            Some(Primitive::Box(skip))
                if matches!(
                    skip,
                    Command::Vskip
                        | Command::Vfil
                        | Command::Vfill
                        | Command::Vss
                        | Command::Vfilneg
                ) && !horizontal =>
            {
                skip
            }
            _ => {
                return Err(self.source_map.error(
                    token.origin,
                    "leaders not followed by proper glue for the active TeX mode",
                ));
            }
        };
        let spec = match skip.fixed_glue() {
            Some(spec) => spec,
            None => self.read_measurement(RegisterKind::Skip, token.origin)?,
        };
        let kind = match command {
            Command::Leaders => LeaderKind::Aligned,
            Command::Cleaders => LeaderKind::Centered,
            Command::Xleaders => LeaderKind::Expanded,
            _ => unreachable!("leader primitive"),
        };
        let node = BoxNode::Glue {
            spec,
            kind: GlueKind::Leaders(Box::new(Leaders { kind, body })),
            origin,
        };
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)
        } else {
            self.append_box_node(node, origin)
        }
    }
}
