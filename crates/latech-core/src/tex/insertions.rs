//! Source insertion-group execution and shallow horizontal migration.
//! Reference: TeX WEB begin_insert_or_adjust, insert_group and hpack.
use super::boxes::{BoxKind, BoxNode, Builder, Packing, TexBox};
use super::diagnostics::BoxError;
use super::dimensions::{Glue, RegisterKind};
use super::page_break::{InsertionContext, InsertionSettings};
use super::{CatCode, GroupKind, Key, Meaning, Primitive, TexEngine, TexTokenKind};
use crate::{CompileError, Origin};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Insert,
    Adjust,
}

#[derive(Clone, Copy)]
pub(super) struct GroupSettings {
    split_top_skip: Glue,
    split_max_depth: i64,
    float_cost: i64,
}

impl InsertionContext for TexEngine<'_> {
    fn settings(
        &mut self,
        class: u8,
        first: bool,
        origin: Origin,
    ) -> Result<InsertionSettings, CompileError> {
        let index = u16::from(class);
        let initial_height =
            if first && let Some(value) = self.ensure_insertion_vbox(class, origin)? {
                value.height.checked_add(value.depth).ok_or_else(|| {
                    self.source_map
                        .error(origin, "insertion class box height arithmetic overflow")
                })?
            } else {
                0
            };
        Ok(InsertionSettings {
            factor: self.count_value(index),
            limit: self.measurement_value(RegisterKind::Dimen, index).width,
            skip: self.measurement_value(RegisterKind::Skip, index),
            initial_height,
            split_infinite_shrink: self.split_infinite_shrink(),
        })
    }

    fn infinite_skip_shrink(&mut self, class: u8, origin: Origin) -> Result<(), CompileError> {
        self.report_infinite_insertion_shrink(class, origin)
    }
}

impl TexEngine<'_> {
    fn ensure_insertion_vbox(
        &mut self,
        class: u8,
        origin: Origin,
    ) -> Result<Option<Rc<TexBox>>, CompileError> {
        let index = u16::from(class);
        match self.boxes.registers.get(&index).cloned() {
            Some(value) if value.kind == BoxKind::Horizontal => {
                self.recover_box_error(BoxError::InsertionClass, &value, origin)?;
                self.replace_box_preserving_level(index, None);
                Ok(None)
            }
            value => Ok(value),
        }
    }

    pub(super) fn extract_page_insertions(
        &mut self,
        nodes: Vec<BoxNode>,
        plans: Vec<super::page_break::InsertionPlan>,
        origin: Origin,
    ) -> Result<(Vec<BoxNode>, Vec<BoxNode>), CompileError> {
        if self.count_value(41034) > 0 {
            return Ok((nodes, Vec::new()));
        }
        if plans.is_empty()
            && !nodes
                .iter()
                .any(|node| matches!(node, BoxNode::Insertion { .. }))
        {
            return Ok((nodes, Vec::new()));
        }
        struct Queue {
            plan: super::page_break::InsertionPlan,
            nodes: Vec<BoxNode>,
            done: bool,
        }
        let mut queues = BTreeMap::new();
        for plan in plans {
            let initial = self.ensure_insertion_vbox(plan.class, origin)?;
            let mut list = Vec::new();
            if let Some(value) = initial {
                self.charge_repacked_nodes(value.nodes.len(), origin)?;
                list.try_reserve_exact(value.nodes.len()).map_err(|_| {
                    self.source_map
                        .error(origin, "unable to allocate insertion class queue")
                })?;
                list.extend(value.nodes.iter().cloned());
            }
            queues.insert(
                plan.class,
                Queue {
                    plan,
                    nodes: list,
                    done: false,
                },
            );
        }
        let mut page = Vec::new();
        let mut held = Vec::new();
        page.try_reserve_exact(nodes.len()).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate extracted page list")
        })?;
        let insertion_count = nodes
            .iter()
            .filter(|node| matches!(node, BoxNode::Insertion { .. }))
            .count();
        held.try_reserve_exact(insertion_count).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate held insertion list")
        })?;
        for (index, node) in nodes.into_iter().enumerate() {
            let BoxNode::Insertion {
                class,
                value,
                split_top_skip,
                origin: at,
                ..
            } = &node
            else {
                page.push(node);
                continue;
            };
            let Some(queue) = queues.get_mut(class).filter(|queue| !queue.done) else {
                held.push(node);
                continue;
            };
            let split = queue
                .plan
                .split
                .filter(|split| split.node == index && queue.plan.last == index);
            let accepted = split.map_or(value.nodes.len(), |split| split.at);
            if accepted > value.nodes.len() || queue.nodes.len().saturating_add(accepted) > 131_072
            {
                return Err(self
                    .source_map
                    .error(*at, "insertion class node budget exceeded"));
            }
            self.charge_repacked_nodes(accepted, *at)?;
            queue.nodes.try_reserve(accepted).map_err(|_| {
                self.source_map
                    .error(*at, "unable to append insertion class material")
            })?;
            queue.nodes.extend(value.nodes[..accepted].iter().cloned());
            if queue.plan.last == index {
                queue.done = true;
                if accepted < value.nodes.len() {
                    self.charge_repacked_nodes(value.nodes.len() - accepted + 1, *at)?;
                    let rest =
                        self.prune_vertical_top(&value.nodes[accepted..], *split_top_skip, *at)?;
                    if !rest.is_empty() {
                        let packed = self.pack_vertical_nodes(
                            rest,
                            Packing::Natural,
                            super::dimensions::MAX_DIMENSION,
                            *at,
                        )?;
                        let mut remaining = node.clone();
                        let BoxNode::Insertion { value, .. } = &mut remaining else {
                            unreachable!("held insertion node");
                        };
                        *value = packed;
                        held.push(remaining);
                    }
                }
            }
        }
        for (class, queue) in queues {
            if !queue.done {
                return Err(self
                    .source_map
                    .error(origin, "selected insertion is absent from the winning page"));
            }
            let value = self.pack_vertical_nodes(
                queue.nodes,
                Packing::Natural,
                super::dimensions::MAX_DIMENSION,
                origin,
            )?;
            self.replace_box_preserving_level(u16::from(class), Some(value));
        }
        Ok((page, held))
    }

    // TeX captures these before unsave, then packages the list in the outer
    // level. Recursive insert/adjust groups consume their own capture first.
    pub(super) fn capture_insertion_group_settings(&mut self) {
        self.boxes.closed_insertion = Some(GroupSettings {
            split_top_skip: self
                .measurement_value(RegisterKind::Skip, super::parameters::SPLIT_TOP_SKIP),
            split_max_depth: self
                .measurement_value(RegisterKind::Dimen, super::parameters::SPLIT_MAX_DEPTH)
                .width,
            float_cost: self.count_value(41037),
        });
    }

    pub(super) fn register_insertion_primitives(&mut self) {
        for (name, command) in [("insert", Command::Insert), ("vadjust", Command::Adjust)] {
            let id = self.intern(name);
            let primitive = Primitive::Insertion(command);
            self.bindings
                .insert(Key::Control(id), Meaning::Primitive(primitive));
            self.primitive_labels.push((primitive, id));
        }
    }

    pub(super) fn execute_insertion(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let class = if command == Command::Insert {
            let value = self.read_integer(origin)?;
            Some(
                u8::try_from(value)
                    .ok()
                    .filter(|value| *value < 255)
                    .ok_or_else(|| {
                        self.source_map.error(
                            origin,
                            "insertion class must be 0..254; box 255 is reserved for output",
                        )
                    })?,
            )
        } else {
            None
        };
        if command == Command::Adjust
            && !self.in_source_math()
            && self
                .boxes
                .active
                .last()
                .is_none_or(|builder| builder.kind != BoxKind::Horizontal)
        {
            return Err(self
                .source_map
                .error(origin, "vadjust requires horizontal or math mode"));
        }
        if self.boxes.active.len() >= 32 {
            return Err(self
                .source_map
                .error(origin, "insertion/adjustment nesting depth exceeded"));
        }
        // pdfTeX's optional `pre` keyword lookahead expands in the outer
        // save level. Its failed lookahead must be replayed before scan_left_brace.
        let pre = command == Command::Adjust && self.measurement_keyword("pre", origin)?;
        self.flush_box_word(origin)?;
        let boundary = self.group_depth();
        // scan_left_brace expands in the original semantic nest, but after
        // insert_group has already been installed on the save stack.
        self.begin_group(GroupKind::Insert, origin);
        let opening = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing adjustment opening brace")
            })?;
            // WEB scan_left_brace skips relax by meaning, including aliases
            // and a control sequence temporarily made relax by noexpand.
            if self.raw_noexpand
                || matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                continue;
            }
            break token;
        };
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self
                .source_map
                .error(opening.origin, "adjustment body requires an opening brace"));
        }
        self.normal_source_paragraph();
        let suspended = self.suspend_source_math();
        let restore_math = suspended.is_some();
        let result = (|| {
            self.boxes.active.push(Builder {
                mode_entry: self.current_mode_entry(),
                kind: BoxKind::Vertical,
                paragraph: false,
                adjusted_marks: false,
                nodes: Vec::new(),
                word: Vec::new(),
                word_left_boundary: true,
                language: 0,
                prevdepth: -65_536_000,
                prev_graf: 0,
                spacefactor: 1_000,
                body_depth: boundary + 1,
                packing_max_depth: super::dimensions::MAX_DIMENSION,
            });
            self.read_box_body(BoxKind::Vertical, boundary, origin)?;
            let captured = self.boxes.closed_insertion.take().ok_or_else(|| {
                self.source_map
                    .error(origin, "missing insertion group closing parameters")
            })?;
            let builder = self.boxes.active.pop().expect("adjustment body builder");
            self.pack_box(
                builder,
                Packing::Natural,
                super::dimensions::MAX_DIMENSION,
                origin,
            )
            .map(|value| (value, captured))
        })();
        let unfinished_math = restore_math && self.in_source_math();
        self.restore_source_math(suspended);
        let (value, captured) = result?;
        if unfinished_math {
            return Err(self
                .source_map
                .error(origin, "unfinished math in adjustment body"));
        }
        let value = Rc::new(value);
        let node = match class {
            Some(class) => BoxNode::Insertion {
                class,
                value,
                split_top_skip: captured.split_top_skip,
                split_max_depth: captured.split_max_depth,
                float_cost: captured.float_cost,
                origin,
            },
            None => BoxNode::Adjustment { value, pre, origin },
        };
        if self.in_source_math() {
            self.append_source_math_passthrough(node, origin)
        } else {
            self.append_box_node_raw(node, origin)?;
            if class.is_some() {
                self.request_page_build();
            }
            Ok(())
        }
    }
}
