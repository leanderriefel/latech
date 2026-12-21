//! Resolve TeXXeT once, before deferred output and display-list traversal.
use super::{BoxKind, BoxNode, Glue, GlueKind, MAX_SHIPOUT_NODE_WORK, Origin, Rc, TexBox};
use crate::tex::boxes::{Direction, KernKind, NoBreakNodes};
use crate::tex::leaders::{LeaderBody, LeaderKind};

type Error = (Origin, &'static str);

pub(super) fn visual_page(mut page: Rc<TexBox>, work: &mut usize) -> Result<Rc<TexBox>, Error> {
    Visual { work }.resolve(&mut page, false, 0)?;
    Ok(page)
}

struct Visual<'a> {
    work: &'a mut usize,
}

impl Visual<'_> {
    fn charge(&mut self, count: usize, origin: Origin) -> Result<(), Error> {
        *self.work += count;
        if *self.work > MAX_SHIPOUT_NODE_WORK {
            return Err((origin, "shipout direction work limit exceeded"));
        }
        Ok(())
    }

    fn resolve(&mut self, value: &mut Rc<TexBox>, rtl: bool, depth: usize) -> Result<bool, Error> {
        if depth > 64 {
            return Err((value.origin, "shipout box nesting limit exceeded"));
        }
        self.charge(value.nodes.len(), value.origin)?;
        let rtl = rtl && !value.is_display();
        if value.kind == BoxKind::Horizontal
            && (rtl
                || value.nodes.iter().any(|node| {
                    matches!(
                        node,
                        BoxNode::MathBoundary {
                            direction: Some(_),
                            ..
                        }
                    )
                }))
        {
            let nodes = self.horizontal(value, rtl, depth)?;
            let header = Rc::make_mut(value);
            header.nodes = nodes;
            header.glue_set = Default::default();
            return Ok(true);
        }
        let mut nodes = Rc::clone(&value.nodes);
        let changed = if rtl {
            self.vertical(value, Rc::make_mut(&mut nodes), depth)?;
            true
        } else {
            self.children(&mut nodes, depth)?
        };
        if changed {
            let header = Rc::make_mut(value);
            header.nodes = nodes;
            if rtl {
                header.glue_set = Default::default();
            }
        }
        Ok(changed)
    }

    fn children(&mut self, nodes: &mut Rc<[BoxNode]>, depth: usize) -> Result<bool, Error> {
        let mut changed = false;
        for i in 0..nodes.len() {
            let mut child = match &nodes[i] {
                node @ (BoxNode::Box { .. }
                | BoxNode::Glue {
                    kind: GlueKind::Leaders(_),
                    ..
                }
                | BoxNode::Discretionary { .. }) => node.clone(),
                _ => continue,
            };
            if self.child(&mut child, false, depth)? {
                Rc::make_mut(nodes)[i] = child;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn child(&mut self, node: &mut BoxNode, rtl: bool, depth: usize) -> Result<bool, Error> {
        match node {
            BoxNode::Box { value, .. } => self.resolve(value, rtl, depth + 1),
            BoxNode::Glue {
                kind: GlueKind::Leaders(leaders),
                ..
            } => match &mut leaders.body {
                LeaderBody::Box(child) => self.resolve(child, rtl, depth + 1),
                LeaderBody::Rule { .. } => Ok(false),
            },
            BoxNode::Discretionary {
                replace, origin, ..
            } => {
                self.charge(replace.len(), *origin)?;
                if replace
                    .iter()
                    .any(|node| matches!(node, BoxNode::Discretionary { .. }))
                {
                    return Err((*origin, "improper node in discretionary replacement text"));
                }
                self.children(replace, depth)
            }
            _ => Ok(false),
        }
    }

    fn horizontal(
        &mut self,
        value: &TexBox,
        rtl: bool,
        depth: usize,
    ) -> Result<Rc<[BoxNode]>, Error> {
        let mut runs = Vec::new();
        let mut run = Run::new(if rtl {
            Direction::Right
        } else {
            Direction::Left
        });
        let mut entries = Vec::new();
        let (mut total, mut rounded, mut pen) = (0, 0, 0_i64);
        for (index, node) in NoBreakNodes::new(&value.nodes, true).enumerate() {
            let node = node?;
            if index >= value.nodes.len() {
                self.charge(1, value.origin)?;
            }
            let mut close = false;
            let mut marker = false;
            let width = match node {
                BoxNode::MathBoundary {
                    direction,
                    after,
                    width,
                    ..
                } => {
                    let kind = direction.unwrap_or(Direction::Math);
                    if *after {
                        close = kind == run.kind && !runs.is_empty();
                    } else {
                        runs.push(run);
                        run = Run::new(kind);
                    }
                    marker = direction.is_some();
                    *width
                }
                BoxNode::Glyph(glyph) => glyph.width,
                BoxNode::Box { value, .. } => value.width,
                BoxNode::Kern { width, .. } => *width,
                BoxNode::Image { image, .. } => image.width,
                BoxNode::Rule { width, .. } => width.unwrap_or(value.width),
                BoxNode::Glue { spec, .. } => {
                    value.glue_set.advance(*spec, &mut total, &mut rounded)
                }
                _ => 0,
            };
            if !marker || width != 0 {
                let i = entries.len();
                entries.push(Entry {
                    node,
                    next: None,
                    rtl: run.kind == Direction::Right,
                    logical: pen,
                    width,
                });
                run.join(Some((i, i)), &mut entries);
            }
            pen += width;
            if close && let Some(mut parent) = runs.pop() {
                parent.join(run.ends, &mut entries);
                run = parent;
            }
        }
        while let Some(mut parent) = runs.pop() {
            parent.join(run.ends, &mut entries);
            run = parent;
        }
        let mut result = Vec::with_capacity(entries.len());
        if rtl && pen != value.width {
            result.push(kern(value.width - pen, value.origin));
        }
        let mut next = run.ends.map(|(first, _)| first);
        while let Some(i) = next {
            let entry = &entries[i];
            let mut node = entry.node.clone();
            self.child(&mut node, entry.rtl, depth)?;
            match &mut node {
                BoxNode::Glue { spec, kind, origin } => {
                    *spec = Glue {
                        width: entry.width,
                        ..Default::default()
                    };
                    if let GlueKind::Leaders(leader) = kind
                        && let LeaderBody::Box(child) = &leader.body
                        && child.width > 0
                        && entry.width > 0
                    {
                        let (offset, start) = entry.leader_origin(leader.kind, child.width);
                        if offset != 0 || start != 0 {
                            let origin = *origin;
                            result.push(kern(offset, origin));
                            node = wrap(
                                [kern(start, origin), node],
                                [entry.width - offset, 0, 0],
                                0,
                                origin,
                            );
                        }
                    }
                }
                BoxNode::MathBoundary {
                    direction: Some(_),
                    origin,
                    ..
                } => node = kern(entry.width, *origin),
                _ => {}
            }
            result.push(node);
            next = entry.next;
        }
        Ok(result.into())
    }

    fn vertical(
        &mut self,
        parent: &TexBox,
        nodes: &mut [BoxNode],
        depth: usize,
    ) -> Result<(), Error> {
        let (mut total, mut rounded) = (0, 0);
        for node in nodes {
            self.child(node, true, depth)?;
            let (width, height, depth, origin) = match node {
                BoxNode::Box { shift, value, .. } => {
                    *shift = parent.width - value.width - *shift;
                    continue;
                }
                BoxNode::Rule {
                    width,
                    height,
                    depth,
                    origin,
                } => (
                    width.unwrap_or(parent.width),
                    height.unwrap_or(parent.height),
                    depth.unwrap_or(parent.depth),
                    *origin,
                ),
                BoxNode::Image { image, origin } => {
                    (image.width, image.height, image.depth, *origin)
                }
                BoxNode::Special(special) => (0, 0, 0, special.origin),
                BoxNode::Language { origin, .. }
                | BoxNode::PdfGraphics { origin, .. }
                | BoxNode::PdfSavePos { origin }
                | BoxNode::PdfObject { origin, .. }
                | BoxNode::PdfLink { origin, .. } => (0, 0, 0, *origin),
                BoxNode::Glue { spec, kind, origin } => {
                    let advance = parent.glue_set.advance(*spec, &mut total, &mut rounded);
                    *spec = Glue {
                        width: advance,
                        ..Default::default()
                    };
                    let GlueKind::Leaders(leader) = kind else {
                        continue;
                    };
                    match &mut leader.body {
                        LeaderBody::Box(child) => {
                            let mut wrapper =
                                TexBox::empty(BoxKind::Vertical, parent.width, *origin);
                            wrapper.height = child.height;
                            wrapper.depth = child.depth;
                            wrapper.nodes = Rc::from([BoxNode::Box {
                                value: Rc::clone(child),
                                shift: parent.width - child.width,
                                origin: *origin,
                            }]);
                            *child = Rc::new(wrapper);
                            continue;
                        }
                        LeaderBody::Rule { width, .. } => {
                            let width = width.unwrap_or(parent.width);
                            let origin = *origin;
                            *node = BoxNode::Rule {
                                width: Some(width),
                                height: Some(advance),
                                depth: Some(0),
                                origin,
                            };
                            (width, advance, 0, origin)
                        }
                    }
                }
                _ => continue,
            };
            *node = wrap(
                [node.clone()],
                [width, height, depth],
                parent.width - width,
                origin,
            );
        }
        Ok(())
    }
}

fn kern(width: i64, origin: Origin) -> BoxNode {
    BoxNode::Kern {
        width,
        kind: KernKind::Explicit,
        origin,
    }
}

fn wrap<const N: usize>(
    nodes: [BoxNode; N],
    [width, height, depth]: [i64; 3],
    shift: i64,
    origin: Origin,
) -> BoxNode {
    let mut value = TexBox::empty(BoxKind::Horizontal, width, origin);
    value.height = height;
    value.depth = depth;
    value.nodes = Rc::from(nodes);
    BoxNode::Box {
        value: Rc::new(value),
        shift,
        origin,
    }
}

struct Entry<'a> {
    node: &'a BoxNode,
    next: Option<usize>,
    rtl: bool,
    logical: i64,
    width: i64,
}

impl Entry<'_> {
    // e-TeX mirrors the original alignment grid and moves the 10sp leader
    // tolerance to the left. Keep the glue span intact even for sub-10sp boxes.
    fn leader_origin(&self, kind: LeaderKind, extent: i64) -> (i64, i64) {
        let tolerance = if self.rtl { 10 } else { 0 };
        let distance = if self.rtl {
            self.logical + self.width + tolerance
        } else {
            -self.logical
        };
        let grid = if kind == LeaderKind::Aligned {
            distance.rem_euclid(extent)
        } else {
            0
        };
        (grid - tolerance, -grid)
    }
}

// Each run links its immediate children in visual order. Splicing a nested run
// takes constant time even with arbitrarily many changes of direction.
struct Run {
    kind: Direction,
    ends: Option<(usize, usize)>,
}

impl Run {
    fn new(kind: Direction) -> Self {
        Self { kind, ends: None }
    }

    fn join(&mut self, other: Option<(usize, usize)>, entries: &mut [Entry<'_>]) {
        let Some((start, end)) = other else { return };
        self.ends = Some(match self.ends {
            None => (start, end),
            Some((first, last)) if self.kind == Direction::Right => {
                entries[end].next = Some(first);
                (start, last)
            }
            Some((first, last)) => {
                entries[last].next = Some(start);
                (first, end)
            }
        });
    }
}
