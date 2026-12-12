//! TeX and e-TeX display geometry and vertical-list construction.
use super::boxes::{
    BoxNode, Direction, GlueKind, GlueSign, KernKind, NoBreakNodes, Packing, TexBox,
};
use super::dimensions::{Glue, RegisterKind};
use super::fonts::MathFontSize;
use super::parameters::{GlueParameter, PRE_DISPLAY_DIRECTION, TEXXET_STATE};
use super::{TexCodeLimits, TexEngine};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_DIMEN: i64 = 1_073_741_823;

// An active glue order makes every later visible position indeterminate.
// Each run retains only its total advance and its last visible position.
// Joining runs in visual order also works for deeply nested reflected text.
#[derive(Default)]
struct Measure {
    advance: i64,
    visible: Option<i64>,
}

impl Measure {
    const FLEX: i64 = i64::MAX;

    fn add(a: i64, b: i64) -> i64 {
        if a == Self::FLEX || b == Self::FLEX {
            Self::FLEX
        } else {
            // List work and scaled dimensions are both bounded by the engine.
            a + b
        }
    }

    fn join(self, next: Self, reverse: bool) -> Self {
        let (first, last) = if reverse { (next, self) } else { (self, next) };
        Self {
            advance: Self::add(first.advance, last.advance),
            visible: last
                .visible
                .map(|v| Self::add(first.advance, v))
                .or(first.visible),
        }
    }
}

fn display_margin(node: Option<&BoxNode>, margin: GlueParameter) -> Glue {
    match node {
        Some(BoxNode::Glue {
            spec,
            kind: GlueKind::Parameter(kind),
            ..
        }) if *kind == margin => *spec,
        _ => Glue::default(),
    }
}

fn cancel_margin(margin: GlueParameter, mut skip: Glue, width: i64, origin: Origin) -> BoxNode {
    if skip == Glue::default() {
        BoxNode::Kern {
            width,
            kind: KernKind::Normal,
            origin,
        }
    } else {
        skip.width = width - skip.width;
        skip.stretch.amount = -skip.stretch.amount;
        skip.shrink.amount = -skip.shrink.amount;
        BoxNode::parameter_glue(margin, skip, origin)
    }
}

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

    fn predisplay_size(&self, line: &TexBox, shift: i64, rtl: bool) -> Result<i64, CompileError> {
        let quad = self
            .source_font_parameter(self.fonts.current, 6)
            .unwrap_or(0);
        let start = if rtl { -shift - line.width } else { shift } + 2 * quad;
        let enabled = self.count_value(TEXXET_STATE) > 0;
        let mut stack = Vec::new();
        let mut run = Measure::default();
        let mut reverse = rtl;
        for node in NoBreakNodes::new(&line.nodes, true) {
            let node = node.map_err(|(at, message)| self.source_map.error(at, message))?;
            let (width, visible) = match node {
                BoxNode::Glyph(glyph) => (glyph.width, true),
                BoxNode::Box { value, .. } => (value.width, true),
                BoxNode::Rule { width, .. } => (width.unwrap_or(0), true),
                BoxNode::Image { image, .. } => (image.width, false),
                BoxNode::Kern { width, .. } => (*width, false),
                BoxNode::MathBoundary {
                    width,
                    direction,
                    after,
                    ..
                } => {
                    if !enabled && node.is_text_direction() {
                        return Ok(MAX_DIMEN);
                    }
                    if enabled && self.boxes.has_direction_nodes && !after {
                        stack.push((run, reverse));
                        run = Measure::default();
                        reverse = (*direction == Some(Direction::Right)) != rtl;
                    }
                    (*width, false)
                }
                BoxNode::Glue { spec, kind, .. } => {
                    let flex = match line.glue_set.sign {
                        GlueSign::Stretch => spec.stretch,
                        GlueSign::Shrink => spec.shrink,
                        GlueSign::Normal => Default::default(),
                    };
                    let width = if flex.amount != 0 && flex.order == line.glue_set.order {
                        Measure::FLEX
                    } else {
                        spec.width
                    };
                    (width, matches!(kind, GlueKind::Leaders(_)))
                }
                _ => continue,
            };
            run = run.join(
                Measure {
                    advance: width,
                    visible: visible.then_some(width),
                },
                reverse,
            );
            if matches!(node, BoxNode::MathBoundary { after: true, .. })
                && let Some((outer, flipped)) = stack.pop()
            {
                reverse = flipped;
                run = outer.join(run, reverse);
            }
        }
        Ok(match run.visible {
            Some(Measure::FLEX) => MAX_DIMEN,
            Some(width) => start + width,
            None => -MAX_DIMEN,
        })
    }

    pub(super) fn initialize_display_dimensions(
        &mut self,
        previous: Option<(Rc<TexBox>, i64)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let direction = self.source_predisplay_direction();
        let predisplay = match &previous {
            Some((line, shift)) => self.predisplay_size(line, *shift, direction < 0)?,
            None => -MAX_DIMEN,
        };
        let (width, indent) = self.source_display_geometry();
        if [predisplay, width, indent]
            .into_iter()
            .any(|value| !(-MAX_DIMEN..=MAX_DIMEN).contains(&value))
        {
            return Err(self.source_map.error(origin, "display dimension overflow"));
        }
        // Both assignment traces and group restoration expose this order.
        self.set_dimension_value(42009, predisplay, false, origin)?;
        self.math.display_line = previous;
        // A classic display has no implicit e-TeX direction assignment.
        if self.code_limits() != TexCodeLimits::Tex82 || self.count_value(TEXXET_STATE) > 0 {
            self.set_count_value(PRE_DISPLAY_DIRECTION, direction, false, origin)?;
        }
        self.set_dimension_value(42010, width, false, origin)?;
        self.set_dimension_value(42011, indent, false, origin)
    }

    pub(super) fn append_display_formula(
        &mut self,
        nodes: Option<Vec<BoxNode>>,
        number: Option<(Rc<TexBox>, bool)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let prototype = self.math.display_line.take();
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
        let mut formula = self.pack_horizontal_nodes(nodes, Packing::Natural, origin)?;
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
                formula = self.pack_horizontal_nodes(
                    formula.nodes.to_vec(),
                    Packing::To(target),
                    origin,
                )?;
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
        let edge = if self.count_value(PRE_DISPLAY_DIRECTION) < 0 {
            -indent - line
        } else {
            indent
        };
        let normal = displacement + edge <= predisplay || left;
        let (above, below) = if normal {
            (GlueParameter::AboveDisplay, GlueParameter::BelowDisplay)
        } else {
            (
                GlueParameter::AboveDisplayShort,
                GlueParameter::BelowDisplayShort,
            )
        };
        if left && number_width == 0 {
            self.emit_display_box(
                Rc::clone(&number.as_ref().expect("left number").0),
                0,
                prototype.as_ref(),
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
                kind: KernKind::Normal,
                origin,
            };
            let (first, last) = if left {
                displacement = 0;
                (number, formula)
            } else {
                (formula, number)
            };
            formula = self.pack_horizontal_nodes(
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
        self.emit_display_box(formula, displacement, prototype.as_ref(), origin)?;
        let separate_right = number.is_some() && number_width == 0 && !left;
        if separate_right {
            let value = number.expect("right number").0;
            self.append_display_penalty(10_000, origin)?;
            let placement = line - value.width;
            self.emit_display_box(value, placement, prototype.as_ref(), origin)?;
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

    fn emit_display_box(
        &mut self,
        value: Rc<TexBox>,
        displacement: i64,
        prototype: Option<&(Rc<TexBox>, i64)>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let indent = self.measurement_value(RegisterKind::Dimen, 42011).width;
        let direction = self.count_value(PRE_DISPLAY_DIRECTION);
        if direction == 0 {
            let shift = indent + displacement;
            if !(-MAX_DIMEN..=MAX_DIMEN).contains(&shift) {
                return Err(self
                    .source_map
                    .error(origin, "display displacement overflow"));
            }
            return self.emit_box(value, shift, origin);
        }

        let width = self.measurement_value(RegisterKind::Dimen, 42010).width;
        let mut before = displacement;
        let mut after = width - displacement - value.width;
        if direction < 0 {
            std::mem::swap(&mut before, &mut after);
        }
        let mut shift = indent;
        let mut left = Glue::default();
        let mut right = Glue::default();
        if let Some((line, offset)) = prototype {
            shift = *offset;
            before += indent - shift;
            after += line.width - width - (indent - shift);
            left = display_margin(line.nodes.first(), GlueParameter::Left);
            right = display_margin(line.nodes.last(), GlueParameter::Right);
        }

        let boundary = |after| BoxNode::MathBoundary {
            direction: Some(Direction::Math),
            after,
            width: 0,
            origin,
        };
        self.boxes.has_direction_nodes = true;
        let mut nodes = Vec::with_capacity(9);
        if left != Glue::default() {
            nodes.push(BoxNode::parameter_glue(GlueParameter::Left, left, origin));
        }
        nodes.push(boundary(false));
        nodes.push(cancel_margin(GlueParameter::Left, left, before, origin));
        if value.is_display() {
            nodes.push(BoxNode::Box {
                value,
                shift: 0,
                origin,
            });
        } else if direction < 0 {
            // Only reverse the equation number, kern and formula as a unit.
            nodes.extend(value.nodes.iter().rev().cloned());
        } else {
            nodes.extend(value.nodes.iter().cloned());
        }
        nodes.push(cancel_margin(GlueParameter::Right, right, after, origin));
        nodes.push(boundary(true));
        if right != Glue::default() {
            nodes.push(BoxNode::parameter_glue(GlueParameter::Right, right, origin));
        }
        let mut wrapper = self.pack_horizontal_nodes(nodes, Packing::Natural, origin)?;
        if let Some((line, _)) = prototype {
            Rc::make_mut(&mut wrapper).glue_set = line.glue_set;
        }
        self.emit_box(wrapper, shift, origin)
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
