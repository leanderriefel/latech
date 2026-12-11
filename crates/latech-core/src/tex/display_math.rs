//! TeX82 init_math/after_math display geometry and vertical-list construction.
use super::TexEngine;
use super::boxes::{BoxKind, BoxNode, Builder, GlueKind, GlueSign, NoBreakNodes, Packing, TexBox};
use super::dimensions::RegisterKind;
use super::fonts::MathFontSize;
use super::parameters::GlueParameter;
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_DIMEN: i64 = 1_073_741_823;

impl TexEngine<'_> {
    pub(super) fn append_display_alignment(
        &mut self,
        nodes: Vec<BoxNode>,
        previous_depth: i64,
        tail: Option<usize>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.append_display_penalty(self.count_value(41011), origin)?;
        self.append_display_skip(GlueParameter::AboveDisplay, origin)?;
        for node in nodes {
            self.append_box_node_raw(node, origin)?;
        }
        self.activate_alignment_tail(tail);
        self.append_display_penalty(self.count_value(41012), origin)?;
        self.append_display_skip(GlueParameter::BelowDisplay, origin)?;
        if let Some(builder) = self.boxes.active.last_mut() {
            builder.prevdepth = previous_depth;
        } else {
            self.set_source_prevdepth(previous_depth);
        }
        Ok(())
    }

    pub(super) fn initialize_display_dimensions(
        &mut self,
        previous: Option<(Rc<TexBox>, i64)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let mut predisplay = -MAX_DIMEN;
        if let Some((line, shift)) = previous {
            let quad = self
                .source_font_parameter(self.fonts.current, 6)
                .unwrap_or(0);
            let mut advance = shift + 2 * quad;
            // Do not use glue_set's ratio or rounded positions. TeX decides
            // indeterminacy from the active flex order before a visible node.
            for node in NoBreakNodes::new(&line.nodes, true) {
                let node = node.map_err(|(at, message)| self.source_map.error(at, message))?;
                let (width, visible) = match node {
                    BoxNode::Glyph(glyph) => (glyph.width, true),
                    BoxNode::Box { value, .. } => (value.width, true),
                    BoxNode::Rule { width, .. } => (width.unwrap_or(0), true),
                    BoxNode::Image { image, .. } => (image.width, false),
                    BoxNode::Kern { width, .. } | BoxNode::MathBoundary { width, .. } => {
                        (*width, false)
                    }
                    BoxNode::Glue { spec, kind, .. } => {
                        let flex = match line.glue_set.sign {
                            GlueSign::Stretch => spec.stretch,
                            GlueSign::Shrink => spec.shrink,
                            GlueSign::Normal => Default::default(),
                        };
                        if flex.amount != 0 && flex.order == line.glue_set.order {
                            advance = MAX_DIMEN;
                        }
                        (spec.width, matches!(kind, GlueKind::Leaders(_)))
                    }
                    _ => (0, false),
                };
                if advance < MAX_DIMEN {
                    advance = advance.checked_add(width).ok_or_else(|| {
                        self.source_map
                            .error(origin, "predisplay dimension overflow")
                    })?;
                    if visible {
                        predisplay = advance;
                    }
                } else if visible {
                    predisplay = MAX_DIMEN;
                    break;
                }
            }
        }
        let (width, indent) = self.source_display_geometry();
        for (index, value) in [(42009, predisplay), (42010, width), (42011, indent)] {
            if !(-MAX_DIMEN..=MAX_DIMEN).contains(&value) {
                return Err(self.source_map.error(origin, "display dimension overflow"));
            }
            self.set_dimension_value(index, value, false);
        }
        Ok(())
    }

    pub(super) fn pack_display_nodes(
        &mut self,
        nodes: Vec<BoxNode>,
        packing: Packing,
        origin: Origin,
    ) -> Result<Rc<TexBox>, CompileError> {
        self.pack_box(
            Builder {
                mode_entry: Default::default(),
                kind: BoxKind::Horizontal,
                paragraph: false,
                adjusted_marks: false,
                nodes,
                word: Vec::new(),
                word_left_boundary: true,
                language: 0,
                prevdepth: -65_536_000,
                prev_graf: 0,
                spacefactor: 1_000,
                body_depth: 0,
                packing_max_depth: 0,
            },
            packing,
            0,
            origin,
        )
        .map(Rc::new)
    }

    pub(super) fn append_display_formula(
        &mut self,
        nodes: Option<Vec<BoxNode>>,
        number: Option<(Rc<TexBox>, bool)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let inline_number = number.as_ref().filter(|_| nodes.is_some());
        let nodes = nodes.unwrap_or_default();
        // hpack's shrink totals refer to the formula's top-level list only.
        let mut shrink = [0_i64; 4];
        for node in &nodes {
            if let BoxNode::Glue { spec, .. } = node {
                let total = &mut shrink[usize::from(spec.shrink.order)];
                *total = total
                    .checked_add(spec.shrink.amount)
                    .ok_or_else(|| self.source_map.error(origin, "display shrink overflow"))?;
            }
        }
        let starts_with_glue = matches!(nodes.first(), Some(BoxNode::Glue { .. }));
        let mut formula = self.pack_display_nodes(nodes, Packing::Natural, origin)?;
        let migrated = self.collect_box_adjustments(formula, origin)?;
        formula = migrated.value;
        let mut width = formula.width;
        let line = self.measurement_value(RegisterKind::Dimen, 42010).width;
        let indent = self.measurement_value(RegisterKind::Dimen, 42011).width;
        let predisplay = self.measurement_value(RegisterKind::Dimen, 42009).width;
        let mut number_width = inline_number.map_or(0, |(value, _)| value.width);
        let left = number.as_ref().is_some_and(|(_, left)| *left);
        let reserve = if inline_number.is_some() {
            let font = self.source_math_family_font(2, MathFontSize::Text);
            number_width + self.source_font_parameter(font, 6).unwrap_or(0)
        } else {
            0
        };
        if width + reserve > line {
            let target = if number_width != 0
                && (width - shrink[0] + reserve <= line
                    || shrink[1..].iter().any(|&value| value != 0))
            {
                Some(line - reserve)
            } else {
                number_width = 0;
                (width > line).then_some(line)
            };
            if let Some(target) = target {
                formula =
                    self.pack_display_nodes(formula.nodes.to_vec(), Packing::To(target), origin)?;
                width = formula.width;
            }
        }
        Rc::make_mut(&mut formula).mark_display();
        let half = |value: i64| {
            if value % 2 == 0 {
                value / 2
            } else {
                (value + 1) / 2
            }
        };
        let mut displacement = half(line - width);
        if number_width > 0 && displacement < 2 * number_width {
            displacement = half(line - width - number_width);
            if starts_with_glue {
                displacement = 0;
            }
        }
        self.append_display_penalty(self.count_value(41011), origin)?;
        let normal = displacement + indent <= predisplay || left;
        let (above, below) = if normal {
            (GlueParameter::AboveDisplay, GlueParameter::BelowDisplay)
        } else {
            (
                GlueParameter::AboveDisplayShort,
                GlueParameter::BelowDisplayShort,
            )
        };
        if left && number_width == 0 {
            self.emit_box(
                Rc::clone(&number.as_ref().expect("left number").0),
                indent,
                origin,
            )?;
            self.append_display_penalty(10_000, origin)?;
        } else {
            self.append_display_skip(above, origin)?;
        }
        if number_width != 0 {
            let number = Rc::clone(&number.as_ref().expect("number width").0);
            let kern = BoxNode::Kern {
                width: line - width - number_width - displacement,
                explicit: false,
                origin,
            };
            let (first, last) = if left {
                displacement = 0;
                (number, formula)
            } else {
                (formula, number)
            };
            formula = self.pack_display_nodes(
                vec![
                    BoxNode::Box {
                        value: first,
                        shift: 0,
                        origin,
                    },
                    kern,
                    BoxNode::Box {
                        value: last,
                        shift: 0,
                        origin,
                    },
                ],
                Packing::Natural,
                origin,
            )?;
        }
        let shift = indent + displacement;
        if !(-MAX_DIMEN..=MAX_DIMEN).contains(&shift) {
            return Err(self
                .source_map
                .error(origin, "display displacement overflow"));
        }
        self.emit_box(formula, shift, origin)?;
        let separate_right = number.is_some() && number_width == 0 && !left;
        if separate_right {
            let value = number.expect("right number").0;
            self.append_display_penalty(10_000, origin)?;
            let shift = indent + line - value.width;
            if !(-MAX_DIMEN..=MAX_DIMEN).contains(&shift) {
                return Err(self
                    .source_map
                    .error(origin, "equation number displacement overflow"));
            }
            self.emit_box(value, shift, origin)?;
        }
        for node in migrated.after {
            self.append_box_node_raw(node, origin)?;
        }
        // Unlike paragraph lines and direct hboxes, after_math appends the
        // pre-adjustment list after ordinary migrated material and eqno.
        for node in migrated.before {
            self.append_box_node_raw(node, origin)?;
        }
        self.append_display_penalty(self.count_value(41012), origin)?;
        if !separate_right {
            self.append_display_skip(below, origin)?;
        }
        Ok(())
    }

    fn append_display_skip(
        &mut self,
        parameter: GlueParameter,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.append_box_node_raw(
            BoxNode::parameter_glue(
                parameter,
                self.measurement_value(RegisterKind::Skip, parameter.index()),
                origin,
            ),
            origin,
        )
    }

    fn append_display_penalty(&mut self, value: i64, origin: Origin) -> Result<(), CompileError> {
        self.append_box_node_raw(BoxNode::Penalty { value, origin }, origin)
    }
}
