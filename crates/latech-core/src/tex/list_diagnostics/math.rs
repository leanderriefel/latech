use super::super::boxes::SemanticMode;
use super::super::dimensions::print_scaled;
use super::super::math_execution::Activity;
use super::super::math_list::{
    MathClass, MathDelimiter, MathFenceSide, MathField, MathLimits, MathNode,
};
use super::ListDisplay;
use std::fmt::{self, Write};

impl ListDisplay<'_, '_> {
    pub(super) fn math_activity(&mut self, list: Activity<'_>) -> fmt::Result {
        let mode = if list.display {
            SemanticMode::DisplayMath
        } else {
            SemanticMode::Math
        };
        self.mode(mode, list.mode_entry, None)?;
        let Some(fraction) = list.fraction else {
            return self.math_nodes(list.prefix.iter().chain(list.nodes));
        };
        // Until the fence closes, TeX shows earlier segments in the numerator.
        self.math_nodes(list.nodes.iter())?;
        self.write_str("\nthis will begin denominator of:")?;
        self.list(std::iter::once(fraction), |display, fraction| {
            display.fraction_header(fraction.thickness, fraction.left, fraction.right)?;
            display.nested('\\', |display| {
                display.math_sublist(list.prefix.iter().chain(&fraction.numerator))
            })
        })
    }

    fn math_nodes<'a>(&mut self, nodes: impl Iterator<Item = &'a MathNode>) -> fmt::Result {
        self.list(nodes, Self::math_node)
    }

    fn math_sublist<'a>(&mut self, nodes: impl IntoIterator<Item = &'a MathNode>) -> fmt::Result {
        let mut nodes = nodes.into_iter().peekable();
        if nodes.peek().is_none() {
            self.list(std::iter::once(()), |display, ()| display.write_str("{}"))
        } else {
            self.math_nodes(nodes)
        }
    }

    fn math_node(&mut self, node: &MathNode) -> fmt::Result {
        match node {
            MathNode::Noad {
                class,
                limits,
                nucleus,
                superscript,
                subscript,
                ..
            } => {
                self.escaped(match class {
                    MathClass::Ord => "mathord",
                    MathClass::Op => "mathop",
                    MathClass::Bin => "mathbin",
                    MathClass::Rel => "mathrel",
                    MathClass::Open => "mathopen",
                    MathClass::Close => "mathclose",
                    MathClass::Punct => "mathpunct",
                    MathClass::Inner => "mathinner",
                })?;
                let limits = match limits {
                    MathLimits::Normal => None,
                    MathLimits::Limits => Some("limits"),
                    MathLimits::NoLimits => Some("nolimits"),
                };
                if let Some(limits) = limits {
                    self.escaped(limits)?;
                }
                self.math_fields(nucleus, superscript, subscript)
            }
            MathNode::Accent {
                family,
                character,
                nucleus,
                superscript,
                subscript,
                ..
            } => {
                self.escaped("accent")?;
                self.math_character(*family, *character)?;
                self.math_fields(nucleus, superscript, subscript)
            }
            MathNode::Radical {
                delimiter,
                nucleus,
                superscript,
                subscript,
                ..
            } => {
                self.escaped("radical")?;
                write!(self, "\"{:X}", delimiter.code)?;
                self.math_fields(nucleus, superscript, subscript)
            }
            MathNode::Overline {
                nucleus,
                superscript,
                subscript,
                ..
            }
            | MathNode::Underline {
                nucleus,
                superscript,
                subscript,
                ..
            } => {
                self.escaped(if matches!(node, MathNode::Overline { .. }) {
                    "overline"
                } else {
                    "underline"
                })?;
                self.math_fields(nucleus, superscript, subscript)
            }
            MathNode::Fraction {
                numerator,
                denominator,
                thickness,
                left,
                right,
                ..
            } => {
                self.fraction_header(*thickness, *left, *right)?;
                self.nested('\\', |display| display.math_sublist(numerator))?;
                self.nested('/', |display| display.math_sublist(denominator))
            }
            MathNode::Fence {
                side, delimiter, ..
            } => {
                self.escaped(match side {
                    MathFenceSide::Left => "left",
                    MathFenceSide::Middle => "middle",
                    MathFenceSide::Right => "right",
                })?;
                write!(self, "\"{:X}", delimiter.code)
            }
            MathNode::Vcenter {
                value,
                superscript,
                subscript,
                ..
            } => {
                self.escaped("vcenter")?;
                self.nested('.', |display| {
                    display.list(std::iter::once(value), |display, value| {
                        display.box_value(value, 0)
                    })
                })?;
                self.math_field('^', superscript)?;
                self.math_field('_', subscript)
            }
            MathNode::Choice { branches, .. } => {
                self.escaped("mathchoice")?;
                for (marker, nodes) in ['D', 'T', 'S', 's'].into_iter().zip(branches) {
                    self.nested(marker, |display| display.math_nodes(nodes.iter()))?;
                }
                Ok(())
            }
            MathNode::Passthrough(node, _) => self.node(node),
            MathNode::Style(style) => self.escaped(match style.0 / 2 {
                0 => "displaystyle",
                1 => "textstyle",
                2 => "scriptstyle",
                _ => "scriptscriptstyle",
            }),
            MathNode::Kern { width, mu, .. } => {
                if *mu {
                    self.escaped("mkern")?;
                    write!(self, "{}mu", print_scaled(*width))
                } else {
                    self.escaped("kern ")?;
                    self.write_str(&print_scaled(*width))
                }
            }
            MathNode::Glue { spec, mu, .. } => {
                if *mu {
                    self.escaped("glue(")?;
                    self.escaped("mskip) ")?;
                    self.glue(*spec, "mu")
                } else {
                    self.escaped("glue ")?;
                    self.glue(*spec, "")
                }
            }
        }
    }

    fn fraction_header(
        &mut self,
        thickness: Option<i64>,
        left: MathDelimiter,
        right: MathDelimiter,
    ) -> fmt::Result {
        self.escaped("fraction, thickness ")?;
        if let Some(thickness) = thickness {
            self.write_str(&print_scaled(thickness))?;
        } else {
            self.write_str("= default")?;
        }
        if left.code != 0 {
            write!(self, ", left-delimiter \"{:X}", left.code)?;
        }
        if right.code != 0 {
            write!(self, ", right-delimiter \"{:X}", right.code)?;
        }
        Ok(())
    }

    fn math_fields(
        &mut self,
        nucleus: &MathField,
        superscript: &MathField,
        subscript: &MathField,
    ) -> fmt::Result {
        self.math_field('.', nucleus)?;
        self.math_field('^', superscript)?;
        self.math_field('_', subscript)
    }

    fn math_field(&mut self, marker: char, field: &MathField) -> fmt::Result {
        self.nested(marker, |display| match field {
            MathField::Empty => Ok(()),
            MathField::Character {
                family, character, ..
            } => display.list(
                std::iter::once((*family, *character)),
                |display, (family, char)| display.math_character(family, char),
            ),
            MathField::Box { value, shift } => display
                .list(std::iter::once(value), |display, value| {
                    display.box_value(value, *shift)
                }),
            MathField::List(nodes) => display.math_sublist(nodes),
        })
    }

    fn math_character(&mut self, family: u8, character: u8) -> fmt::Result {
        self.escaped("fam")?;
        write!(self, "{family} {}", char::from(character))
    }
}
