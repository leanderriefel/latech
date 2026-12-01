//! WEB's shifted final-rule tail remains inside its newly packed wrapper.
//!
//! A transient list owns that linked tail. Box headers keep their original
//! dimensions, while copying, completed construction, formats and shipout
//! resolve its current children into immutable arrays. No mutable list enters
//! a retained format or a previously shipped page.

use super::TexEngine;
use super::boxes::{BoxKind, BoxNode, Builder, NoBreakNodes, TexBox};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_WORK: usize = 2_000_000;
const MAX_NODES: usize = 131_072;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Owner {
    Builder {
        depth: usize,
        buffer: usize,
        anchor: Option<usize>,
    },
    Output {
        buffer: usize,
        anchor: Option<usize>,
    },
    Source,
}

struct Tail {
    owner: Option<Owner>,
    nodes: Vec<BoxNode>,
}

#[derive(Default)]
pub(super) struct State {
    tails: Vec<Tail>,
}

impl TexEngine<'_> {
    fn alignment_tail_owner(&self) -> Owner {
        let anchor = |nodes: &[BoxNode]| match nodes.last() {
            Some(BoxNode::Box { value, .. }) => value.alignment_tail,
            _ => None,
        };
        if let Some(builder) = self.boxes.active.last() {
            Owner::Builder {
                depth: self.boxes.active.len(),
                buffer: builder.nodes.as_ptr() as usize,
                anchor: anchor(&builder.nodes),
            }
        } else if self.page.output_active {
            Owner::Output {
                buffer: self.page.output_nodes.as_ptr() as usize,
                anchor: anchor(&self.page.output_nodes),
            }
        } else {
            Owner::Source
        }
    }

    pub(super) fn current_alignment_tail(&self) -> Option<usize> {
        let owner = self.alignment_tail_owner();
        self.alignment_tails
            .tails
            .iter()
            .rposition(|tail| tail.owner == Some(owner))
    }

    pub(super) fn new_alignment_tail(
        &mut self,
        value: &mut TexBox,
        origin: Origin,
    ) -> Result<usize, CompileError> {
        self.count_source_node(origin)?;
        self.alignment_tails.tails.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate linked alignment tail")
        })?;
        let id = self.alignment_tails.tails.len();
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(value.nodes.len()).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate linked alignment children")
        })?;
        nodes.extend(value.nodes.iter().cloned());
        self.alignment_tails.tails.push(Tail { owner: None, nodes });
        value.alignment_tail = Some(id);
        Ok(id)
    }

    pub(super) fn activate_alignment_tail(&mut self, id: Option<usize>) {
        if let Some(id) = id {
            let owner = self.alignment_tail_owner();
            self.alignment_tails.tails[id].owner = Some(owner);
        }
    }

    pub(super) fn alignment_builder_owns_tail(&self, builder: &Builder) -> bool {
        let buffer = builder.nodes.as_ptr() as usize;
        let anchor = match builder.nodes.last() {
            Some(BoxNode::Box { value, .. }) => value.alignment_tail,
            _ => None,
        };
        self.alignment_tails.tails.iter().any(|tail| matches!(tail.owner, Some(Owner::Builder { buffer: saved, depth, anchor: saved_anchor }) if saved == buffer && depth == self.boxes.active.len() + 1 && saved_anchor == anchor))
    }

    pub(super) fn alignment_tail_node(&self) -> Option<BoxNode> {
        self.current_alignment_tail()
            .and_then(|id| self.alignment_tails.tails[id].nodes.last().cloned())
    }

    pub(super) fn append_alignment_tail(
        &mut self,
        node: BoxNode,
        origin: Origin,
    ) -> Result<Option<BoxNode>, CompileError> {
        let Some(id) = self.current_alignment_tail() else {
            return Ok(Some(node));
        };
        if self.alignment_tails.tails[id].owner == Some(Owner::Source)
            && !self
                .page
                .builder
                .any_alignment_node(|node| self.alignment_node_contains_tail(node, id))
            && !self.stored_alignment_tail_is_live(id)
        {
            return Err(self.source_map.error(
                origin,
                "linked alignment tail was released by output before a later append",
            ));
        }
        if self.alignment_node_contains_tail(&node, id) {
            return Err(self
                .source_map
                .error(origin, "cyclic linked alignment tail is not representable"));
        }
        if self.alignment_tails.tails[id].nodes.len() >= MAX_NODES {
            return Err(self
                .source_map
                .error(origin, "linked alignment tail node budget exceeded"));
        }
        self.count_source_node(origin)?;
        let nodes = &mut self.alignment_tails.tails[id].nodes;
        nodes.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to extend linked alignment tail")
        })?;
        nodes.push(node);
        Ok(None)
    }

    pub(super) fn remove_alignment_tail_node(&mut self, command: super::page::Command) -> bool {
        let Some(id) = self.current_alignment_tail() else {
            return false;
        };
        let nodes = &mut self.alignment_tails.tails[id].nodes;
        let remove = matches!(
            (command, nodes.last()),
            (super::page::Command::Unskip, Some(BoxNode::Glue { .. }))
                | (super::page::Command::Unkern, Some(BoxNode::Kern { .. }))
                | (
                    super::page::Command::Unpenalty,
                    Some(BoxNode::Penalty { .. })
                )
        );
        if remove {
            nodes.pop();
        }
        true
    }

    pub(super) fn alignment_tail_lastbox(&mut self) -> Option<Option<Rc<TexBox>>> {
        let id = self.current_alignment_tail()?;
        let nodes = &mut self.alignment_tails.tails[id].nodes;
        if !matches!(nodes.last(), Some(BoxNode::Box { value, .. }) if !value.unresolved_alignment)
        {
            return Some(None);
        }
        match nodes.pop().expect("linked alignment box tail") {
            BoxNode::Box { value, .. } => Some(Some(value)),
            _ => unreachable!(),
        }
    }

    pub(super) fn seal_alignment_tail_special(
        &mut self,
        special: &super::specials::Special,
    ) -> Option<bool> {
        let id = self.current_alignment_tail()?;
        Some(match self.alignment_tails.tails[id].nodes.last_mut() {
            Some(BoxNode::Special(saved)) if saved.origin == special.origin => {
                *saved = special.clone();
                true
            }
            _ => false,
        })
    }

    /// A live reference is an engine-local ID, never a mutable stored box.
    /// This bounded walk is also the cycle guard before an append.
    pub(super) fn alignment_node_contains_tail(&self, node: &BoxNode, target: usize) -> bool {
        fn scan(
            engine: &TexEngine<'_>,
            node: &BoxNode,
            target: usize,
            depth: usize,
            work: &mut usize,
        ) -> bool {
            *work += 1;
            if depth > 64 || *work > MAX_WORK {
                return true;
            }
            match node {
                BoxNode::Box { value, .. }
                | BoxNode::Adjustment { value, .. }
                | BoxNode::Insertion { value, .. } => {
                    if value.alignment_tail == Some(target) {
                        return true;
                    }
                    let nodes = value
                        .alignment_tail
                        .and_then(|id| engine.alignment_tails.tails.get(id))
                        .map_or(value.nodes.as_ref(), |tail| tail.nodes.as_slice());
                    nodes
                        .iter()
                        .any(|node| scan(engine, node, target, depth + 1, work))
                }
                BoxNode::Discretionary {
                    pre, post, replace, ..
                } => pre
                    .iter()
                    .chain(post.iter())
                    .chain(replace.iter())
                    .any(|node| scan(engine, node, target, depth + 1, work)),
                _ => false,
            }
        }
        scan(self, node, target, 0, &mut 0)
    }

    pub(super) fn snapshot_alignment_box(
        &self,
        value: Rc<TexBox>,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        if self.alignment_tails.tails.is_empty() {
            return Ok(value);
        }
        self.snapshot_alignment_box_inner(value, origin, 0, &mut 0, &mut Vec::new())
    }

    fn snapshot_alignment_box_inner(
        &self,
        value: Rc<TexBox>,
        origin: Origin,
        depth: usize,
        work: &mut usize,
        active: &mut Vec<usize>,
    ) -> Result<Rc<TexBox>, CompileError> {
        if depth > 64 {
            return Err(self
                .source_map
                .error(origin, "linked alignment snapshot nesting limit exceeded"));
        }
        let mut changed = false;
        let source = if let Some(id) = value.alignment_tail {
            if active.contains(&id) {
                return Err(self
                    .source_map
                    .error(origin, "cyclic linked alignment snapshot"));
            }
            active.push(id);
            changed = true;
            self.alignment_tails
                .tails
                .get(id)
                .ok_or_else(|| {
                    self.source_map
                        .error(origin, "expired linked alignment snapshot")
                })?
                .nodes
                .as_slice()
        } else {
            value.nodes.as_ref()
        };
        let (nodes, descendants_changed) =
            self.snapshot_alignment_nodes(source, origin, depth, work, active)?;
        changed |= descendants_changed;
        if value.alignment_tail.is_some() {
            active.pop();
        }
        if !changed {
            return Ok(value);
        }
        let mut header = (*value).clone();
        header.alignment_tail = None;
        header.nesting = 1;
        // Match pack_box's no-break traversal: a discretionary replacement can
        // retain a frozen descendant just like a direct child box. Ignoring
        // that edge understates the immutable snapshot's actual nesting.
        for node in NoBreakNodes::new(&nodes, header.kind == BoxKind::Horizontal) {
            let node = node.map_err(|(origin, message)| self.source_map.error(origin, message))?;
            let child = match node {
                BoxNode::Box { value, .. }
                | BoxNode::Adjustment { value, .. }
                | BoxNode::Insertion { value, .. } => Some(value.nesting),
                _ => None,
            };
            if let Some(child) = child {
                header.nesting = header.nesting.max(child.checked_add(1).ok_or_else(|| {
                    self.source_map
                        .error(origin, "linked alignment snapshot nesting overflow")
                })?);
            }
        }
        if header.nesting > 32 {
            return Err(self
                .source_map
                .error(origin, "linked alignment box tree nesting limit exceeded"));
        }
        header.nodes = nodes;
        Ok(Rc::new(header))
    }

    fn snapshot_alignment_nodes(
        &self,
        source: &[BoxNode],
        origin: Origin,
        depth: usize,
        work: &mut usize,
        active: &mut Vec<usize>,
    ) -> Result<(Rc<[BoxNode]>, bool), CompileError> {
        if depth > 64 {
            return Err(self
                .source_map
                .error(origin, "linked alignment snapshot nesting limit exceeded"));
        }
        let mut changed = false;
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(source.len()).map_err(|_| {
            self.source_map
                .error(origin, "unable to freeze linked alignment snapshot")
        })?;
        for node in source {
            *work += 1;
            if *work > MAX_WORK {
                return Err(self
                    .source_map
                    .error(origin, "linked alignment snapshot work budget exceeded"));
            }
            let mut node = node.clone();
            match &mut node {
                BoxNode::Box { value, .. }
                | BoxNode::Adjustment { value, .. }
                | BoxNode::Insertion { value, .. } => {
                    let frozen = self.snapshot_alignment_box_inner(
                        Rc::clone(value),
                        origin,
                        depth + 1,
                        work,
                        active,
                    )?;
                    changed |= !Rc::ptr_eq(value, &frozen);
                    *value = frozen;
                }
                BoxNode::Discretionary {
                    pre, post, replace, ..
                } => {
                    for part in [pre, post, replace] {
                        let (frozen, modified) =
                            self.snapshot_alignment_nodes(part, origin, depth + 1, work, active)?;
                        if modified {
                            *part = frozen;
                            changed = true;
                        }
                    }
                }
                _ => {}
            }
            nodes.push(node);
        }
        Ok((nodes.into(), changed))
    }

    pub(super) fn snapshot_alignment_registers(&self) -> Result<super::boxes::State, CompileError> {
        let mut state = self.boxes.clone_for_format();
        self.freeze_alignment_registers(&mut state)?;
        Ok(state)
    }

    pub(super) fn alignment_tails_refer_to_trace(&self, trace: u32) -> bool {
        if self.alignment_tails.tails.is_empty() {
            return false;
        }
        // Kept payloads can be replayed after the originating template frame
        // has ended. Existing stream/special owners protect their own lists.
        self.alignment_tails.tails.iter().any(|tail| {
            tail.nodes.iter().any(|node| match node {
                BoxNode::Box { origin, .. }
                | BoxNode::Rule { origin, .. }
                | BoxNode::Image { origin, .. }
                | BoxNode::Glue { origin, .. }
                | BoxNode::Kern { origin, .. }
                | BoxNode::Penalty { origin, .. } => origin.expansion == Some(trace),
                _ => false,
            })
        })
    }
}
