//! Source TeX math lists. All geometry is integral TFM scaled points.
//!
//! The two passes, ordinary-noad ligatures, mu conversion, scripts, fractions,
//! accents, radicals and variable delimiters follow TeX82 WEB's math-list algorithms.
//! This is independent of the native article frontend's math parser.

use super::TexEngine;
use super::boxes::{
    BoxKind, BoxNode, Builder, FontGlyph, GlueKind, GlyphComponents, KernKind, Packing, TexBox,
};
use super::diagnostics::MathError;
use super::dimensions::{Flex, Glue, MAX_DIMENSION, RegisterKind};
use super::fonts::MathFontSize;
use super::parameters::GlueParameter;
use crate::{CompileError, Origin};
use std::collections::VecDeque;
use std::rc::Rc;

const MAX_DEPTH: usize = 24;
const MAX_NODES: usize = 131_072;
const MAX_WORK: usize = 2_000_000;
const SPACING: &[u8; 64] = b"0234000122*4000133**3**344*0400400*000000234000111*1111112341011";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MathClass {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MathLimits {
    Normal,
    Limits,
    NoLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MathFenceSide {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MathStyle(pub(super) u8);

/// The low 24 bits of a classic TeX delimiter code. A `\delimiter` code's
/// three class bits belong to its noad, not to this delimiter field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MathDelimiter {
    pub(super) code: u32,
    origin: Option<Origin>,
}

impl MathDelimiter {
    pub(super) const NULL: Self = Self {
        code: 0,
        origin: None,
    };

    pub(super) const fn from_code(code: u32) -> Self {
        Self {
            code: code & 0x00ff_ffff,
            origin: None,
        }
    }

    pub(super) fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = Some(origin);
        self
    }
}

impl MathStyle {
    pub(super) const DISPLAY: Self = Self(0);
    pub(super) const TEXT: Self = Self(2);
    pub(super) const SCRIPT: Self = Self(4);
    pub(super) const SCRIPT_SCRIPT: Self = Self(6);

    fn size(self) -> MathFontSize {
        match self.0 {
            0..=3 => MathFontSize::Text,
            4..=5 => MathFontSize::Script,
            _ => MathFontSize::ScriptScript,
        }
    }
    fn superscript(self) -> Self {
        Self(2 * (self.0 / 4) + 4 + self.0 % 2)
    }
    fn subscript(self) -> Self {
        Self(2 * (self.0 / 4) + 5)
    }
}

#[derive(Clone, Debug)]
pub(super) enum MathField {
    Empty,
    Character {
        family: u8,
        character: u8,
        origin: Origin,
    },
    Box {
        value: Rc<TexBox>,
        shift: i64,
    },
    List(Vec<MathNode>),
}

impl MathField {
    fn empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
}

#[derive(Clone, Debug)]
pub(super) enum MathNode {
    Choice {
        branches: [Vec<MathNode>; 4],
        origin: Origin,
    },
    Vcenter {
        value: Rc<TexBox>,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Passthrough(BoxNode, Origin),
    Fence {
        side: MathFenceSide,
        delimiter: MathDelimiter,
        origin: Origin,
    },
    Accent {
        family: u8,
        character: u8,
        nucleus: MathField,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Radical {
        delimiter: MathDelimiter,
        nucleus: MathField,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Overline {
        nucleus: MathField,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Underline {
        nucleus: MathField,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Fraction {
        numerator: Vec<MathNode>,
        denominator: Vec<MathNode>,
        thickness: Option<i64>,
        left: MathDelimiter,
        right: MathDelimiter,
        origin: Origin,
    },
    Noad {
        class: MathClass,
        limits: MathLimits,
        nucleus: MathField,
        superscript: MathField,
        subscript: MathField,
        origin: Origin,
    },
    Style(MathStyle),
    Kern {
        width: i64,
        mu: bool,
        origin: Origin,
    },
    Glue {
        spec: Glue,
        mu: bool,
        origin: Origin,
    },
}

struct WorkNode {
    node: MathNode,
    text_character: bool,
    implicit_kern: bool,
    components: Option<MathComponentRoot>,
}
impl From<MathNode> for WorkNode {
    fn from(node: MathNode) -> Self {
        Self {
            node,
            text_character: false,
            implicit_kern: false,
            components: None,
        }
    }
}

/// An append-only forest avoids copying all earlier logical characters every
/// time a math ligature cascades. Roots have disjoint ownership: retained
/// operands keep their originals and inserted noads own the empty sequence.
#[derive(Clone, Copy)]
enum MathComponentRoot {
    Empty,
    Node(usize),
}

enum MathComponent {
    Character { character: u8, origin: Origin },
    Join(MathComponentRoot, MathComponentRoot),
}

struct Converted {
    class: Option<MathClass>,
    style_change: Option<MathStyle>,
    fence: Option<(MathFenceSide, MathDelimiter)>,
    /// Contiguous first-pass material for this noad, before spacing.
    nodes: std::ops::Range<usize>,
    origin: Origin,
    next_allows_penalty: bool,
}

/// TeX's half rounds signed odd integers toward positive infinity.
fn math_half(value: i64) -> i64 {
    value / 2 + i64::from(value % 2 > 0)
}

fn math_half_wide(value: i128) -> i128 {
    value / 2 + i128::from(value % 2 > 0)
}

impl TexEngine<'_> {
    /// WEB make_left_right sizes every fence from the whole body's distance
    /// from the original style's axis. Divide before multiplying: reversing
    /// these operations changes the next-larger threshold by scaled points.
    fn math_fence_target(
        &self,
        style: MathStyle,
        max_height: i64,
        max_depth: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let axis = self.math_parameter(2, style, 22);
        let distance = self
            .math_dimension(max_depth + axis, origin)?
            .max(self.math_dimension(max_height - axis, origin)?);
        let factor = self.counts.get(&41018).copied().unwrap_or(0);
        let proportional = (distance / 500).checked_mul(factor).ok_or_else(|| {
            self.source_map
                .error(origin, "source math delimiter sizing overflow")
        })?;
        let shortfall = self.measurement_value(RegisterKind::Dimen, 42006).width;
        self.math_dimension(proportional.max(2 * distance - shortfall), origin)
    }

    /// WEB make_math_accent measures the cramped bare nucleus before moving
    /// character scripts inside the accent. Its resulting ordinary noad must
    /// not participate in make_ord's adjacent-character ligature processing.
    fn math_accent(
        &mut self,
        node: MathNode,
        style: MathStyle,
        depth: usize,
        budget: &mut usize,
    ) -> Result<MathNode, CompileError> {
        let MathNode::Accent {
            family,
            character: initial,
            mut nucleus,
            mut superscript,
            mut subscript,
            origin,
        } = node
        else {
            unreachable!("math_accent requires an accent noad");
        };
        let accent = self.math_fetch(
            &mut MathField::Character {
                family,
                character: initial,
                origin,
            },
            style,
        )?;
        let Some(accent) = accent else {
            return Ok(MathNode::Noad {
                class: MathClass::Ord,
                limits: MathLimits::Normal,
                nucleus,
                superscript,
                subscript,
                origin,
            });
        };
        let mut skew = 0;
        let scripted_character = if let MathField::Character {
            character, origin, ..
        } = nucleus
            && let Some(glyph) = self.math_fetch(&mut nucleus, style)?
        {
            if let Ok(skew_char) = u8::try_from(self.source_font_skew_char(glyph.font))
                && let Some((instruction, kern)) = self.source_font_reconstitution_pair(
                    glyph.font,
                    u16::from(character),
                    u16::from(skew_char),
                    budget,
                    origin,
                    "source math list work budget exceeded",
                )?
                && instruction.op >= 128
            {
                skew = kern;
            }
            (!superscript.empty() || !subscript.empty()).then(|| nucleus.clone())
        } else {
            None
        };
        let mut nucleus = self.math_clean_box(
            nucleus,
            MathStyle(2 * (style.0 / 2) + 1),
            origin,
            depth,
            budget,
        )?;
        let width = nucleus.width;
        let mut height = nucleus.height;
        let mut character = initial;
        if let Some(super::fonts::TexFontSnapshot {
            source: super::fonts::TexFontSource::Metric { metrics, .. },
            ..
        }) = self.font_snapshot(accent.font)
        {
            loop {
                self.math_work(budget, origin)?;
                let Some(crate::TfmGlyphTag::NextLarger { code }) =
                    metrics.glyph(character).map(|glyph| glyph.tag)
                else {
                    break;
                };
                if !self.source_font_has_character(accent.font, char::from(code))
                    || self
                        .font_glyph(accent.font, char::from(code), origin)?
                        .width
                        > width
                {
                    break;
                }
                character = code;
            }
        }
        let mut delta = height.min(self.source_font_parameter(accent.font, 5).unwrap_or(0));
        if let Some(character) = scripted_character {
            nucleus = self.math_clean_box(
                MathField::List(vec![MathNode::Noad {
                    class: MathClass::Ord,
                    limits: MathLimits::Normal,
                    nucleus: character,
                    superscript: std::mem::replace(&mut superscript, MathField::Empty),
                    subscript: std::mem::replace(&mut subscript, MathField::Empty),
                    origin,
                }]),
                style,
                origin,
                depth,
                budget,
            )?;
            delta = self.math_dimension(delta + nucleus.height - height, origin)?;
            height = nucleus.height;
        }
        let mut accent =
            self.math_delimiter_char_box(accent.font, character, Some(initial), origin)?;
        let shift = self.math_dimension(skew + math_half(width - accent.width), origin)?;
        accent.width = 0;
        let final_width = nucleus.width;
        let mut value = self.math_pack(
            vec![
                BoxNode::Box {
                    value: Rc::new(accent),
                    shift,
                    origin,
                },
                BoxNode::Kern {
                    width: self.math_dimension(-delta, origin)?,
                    kind: KernKind::Normal,
                    origin,
                },
                BoxNode::Box {
                    value: Rc::new(nucleus),
                    shift: 0,
                    origin,
                },
            ],
            BoxKind::Vertical,
            origin,
        )?;
        value.width = final_width;
        if value.height < height {
            let mut nodes = Vec::with_capacity(value.nodes.len() + 1);
            nodes.push(BoxNode::Kern {
                width: self.math_dimension(height - value.height, origin)?,
                kind: KernKind::Normal,
                origin,
            });
            nodes.extend(value.nodes.iter().cloned());
            value.nodes = nodes.into();
            value.height = height;
        }
        Ok(MathNode::Noad {
            class: MathClass::Ord,
            limits: MathLimits::Normal,
            nucleus: MathField::Box {
                value: Rc::new(value),
                shift: 0,
            },
            superscript,
            subscript,
            origin,
        })
    }

    /// WEB overbar has both a top padding kern and the rule itself of
    /// thickness `thickness`; the supplied clearance is below the rule.
    fn math_overbar(
        &mut self,
        nucleus: TexBox,
        clearance: i64,
        thickness: i64,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        let thickness = self.math_dimension(thickness, origin)?;
        let clearance = self.math_dimension(clearance, origin)?;
        self.math_pack(
            vec![
                BoxNode::Kern {
                    width: thickness,
                    kind: KernKind::Normal,
                    origin,
                },
                BoxNode::Rule {
                    width: None,
                    height: Some(thickness),
                    depth: Some(0),
                    origin,
                },
                BoxNode::Kern {
                    width: clearance,
                    kind: KernKind::Normal,
                    origin,
                },
                BoxNode::Box {
                    value: Rc::new(nucleus),
                    shift: 0,
                    origin,
                },
            ],
            BoxKind::Vertical,
            origin,
        )
    }

    /// WEB make_under packs the nucleus, clearance and running rule in that
    /// order, then restores the nucleus height and adds a thickness of depth.
    fn math_underbar(
        &mut self,
        nucleus: TexBox,
        thickness: i64,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        let height = nucleus.height;
        let thickness = self.math_dimension(thickness, origin)?;
        let clearance = self.math_dimension(3 * thickness, origin)?;
        let mut value = self.math_pack(
            vec![
                BoxNode::Box {
                    value: Rc::new(nucleus),
                    shift: 0,
                    origin,
                },
                BoxNode::Kern {
                    width: clearance,
                    kind: KernKind::Normal,
                    origin,
                },
                BoxNode::Rule {
                    width: None,
                    height: Some(thickness),
                    depth: Some(0),
                    origin,
                },
            ],
            BoxKind::Vertical,
            origin,
        )?;
        let depth = self.math_dimension(value.height + value.depth + thickness - height, origin)?;
        value.height = height;
        value.depth = depth;
        Ok(value)
    }

    /// TeX82 make_radical takes the sign's height as the bar thickness.
    /// Its baseline is the bar's bottom; var_delimiter's axis shift is
    /// deliberately replaced after selecting the sign and any recipe pieces.
    fn math_radical(
        &mut self,
        delimiter: MathDelimiter,
        nucleus: MathField,
        style: MathStyle,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<TexBox, CompileError> {
        let nucleus = self.math_clean_box(
            nucleus,
            MathStyle(2 * (style.0 / 2) + 1),
            origin,
            depth,
            budget,
        )?;
        let rule = self.math_parameter(3, style, 8);
        let mut clearance = self.math_dimension(
            rule + if style.0 < MathStyle::TEXT.0 {
                self.math_parameter(2, style, 5).abs() / 4
            } else {
                rule.abs() / 4
            },
            origin,
        )?;
        let target =
            self.math_dimension(nucleus.height + nucleus.depth + clearance + rule, origin)?;
        let BoxNode::Box {
            value: sign,
            origin: sign_origin,
            ..
        } = self.math_var_delimiter(delimiter, style, target, origin, budget)?
        else {
            unreachable!("var_delimiter returns a box");
        };
        let excess = sign.depth - (nucleus.height + nucleus.depth + clearance);
        if excess > 0 {
            clearance = self.math_dimension(clearance + math_half(excess), origin)?;
        }
        let shift = self.math_dimension(-(nucleus.height + clearance), origin)?;
        let overbar = self.math_overbar(nucleus, clearance, sign.height, origin)?;
        self.math_pack(
            vec![
                BoxNode::Box {
                    value: sign,
                    shift,
                    origin: sign_origin,
                },
                BoxNode::Box {
                    value: Rc::new(overbar),
                    shift: 0,
                    origin,
                },
            ],
            BoxKind::Horizontal,
            origin,
        )
    }

    /// TeX82 var_delimiter searches the requested size, then progressively
    /// larger font sizes, first for the small field and then the large field.
    /// It takes the first sufficient variant in that search order; otherwise
    /// it retains the tallest encountered variant. Missing candidates are
    /// normal here and must not trigger a missing-character diagnostic.
    fn math_var_delimiter(
        &mut self,
        delimiter: MathDelimiter,
        style: MathStyle,
        target: i64,
        origin: Origin,
        budget: &mut usize,
    ) -> Result<BoxNode, CompileError> {
        let origin = delimiter.origin.unwrap_or(origin);
        let mut best = None;
        let mut tallest = 0;
        let sizes = [
            MathFontSize::Text,
            MathFontSize::Script,
            MathFontSize::ScriptScript,
        ];
        let size_index = match style.size() {
            MathFontSize::Text => 0,
            MathFontSize::Script => 1,
            MathFontSize::ScriptScript => 2,
        };
        'search: for field in [delimiter.code >> 12, delimiter.code & 0xfff] {
            let family = ((field >> 8) & 15) as u8;
            let initial = (field & 255) as u8;
            if family == 0 && initial == 0 {
                continue;
            }
            for size in sizes[..=size_index].iter().rev().copied() {
                self.math_work(budget, origin)?;
                let font = self.source_math_family_font(family, size);
                if font == 0 {
                    continue;
                }
                let Some(super::fonts::TexFontSnapshot {
                    source: super::fonts::TexFontSource::Metric { metrics, .. },
                    ..
                }) = self.font_snapshot(font)
                else {
                    return Err(self.source_map.error(
                        origin,
                        "source TeX delimiters require genuine TFM font metrics",
                    ));
                };
                let mut character = initial;
                loop {
                    self.math_work(budget, origin)?;
                    let Some(metric) = metrics.glyph(character) else {
                        break;
                    };
                    if let crate::TfmGlyphTag::Extensible { recipe } = metric.tag {
                        best = Some((
                            font,
                            character,
                            initial,
                            Some(metrics.extensible_recipes()[usize::from(recipe)]),
                        ));
                        break 'search;
                    }
                    let glyph = self.font_glyph(font, char::from(character), origin)?;
                    let extent = glyph.height + glyph.depth;
                    if extent > tallest {
                        tallest = extent;
                        best = Some((font, character, initial, None));
                        if extent >= target {
                            break 'search;
                        }
                    }
                    if let crate::TfmGlyphTag::NextLarger { code } = metric.tag {
                        character = code;
                    } else {
                        break;
                    }
                }
            }
        }
        let value = if let Some((font, character, initial, recipe)) = best {
            if let Some(recipe) = recipe {
                self.math_extensible_delimiter(font, initial, recipe, target, origin, budget)?
            } else {
                self.math_delimiter_char_box(font, character, Some(initial), origin)?
            }
        } else {
            TexBox::empty(
                BoxKind::Horizontal,
                self.measurement_value(RegisterKind::Dimen, 42007).width,
                origin,
            )
        };
        let shift = self.math_dimension(
            math_half(value.height - value.depth) - self.math_parameter(2, style, 22),
            origin,
        )?;
        Ok(BoxNode::Box {
            value: Rc::new(value),
            shift,
            origin,
        })
    }

    /// char_box deliberately retains negative character height/depth and
    /// includes italic correction in its width, unlike ordinary hpack.
    fn math_delimiter_char_box(
        &self,
        font: u16,
        character: u8,
        logical: Option<u8>,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        let mut glyph = self.font_glyph(font, char::from(character), origin)?;
        self.math_dimension(glyph.width, origin)?;
        let width = self.math_dimension(glyph.width + glyph.italic, origin)?;
        let (height, depth) = (glyph.height, glyph.depth);
        let components = logical.map(|character| FontGlyph {
            font,
            expansion: 0,
            character: char::from(character),
            width: 0,
            height: 0,
            depth: 0,
            italic: 0,
            size: glyph.size,
            origin,
            components: GlyphComponents::None,
            left_boundary_hit: false,
            right_boundary_hit: false,
        });
        glyph.components =
            GlyphComponents::MathSource(components.into_iter().collect::<Vec<_>>().into());
        let mut value = TexBox::empty(BoxKind::Horizontal, width, origin);
        value.nodes = Rc::from([BoxNode::Glyph(glyph)]);
        value.height = height;
        value.depth = depth;
        Ok(value)
    }

    fn math_extensible_delimiter(
        &mut self,
        font: u16,
        initial: u8,
        recipe: crate::TfmExtensibleRecipe,
        target: i64,
        origin: Origin,
        budget: &mut usize,
    ) -> Result<TexBox, CompileError> {
        let repeat = self.font_glyph(font, char::from(recipe.repeat), origin)?;
        let width = self.math_dimension(repeat.width + repeat.italic, origin)?;
        let increment =
            (repeat.height + repeat.depth) * if recipe.middle.is_some() { 2 } else { 1 };
        let mut extent = 0;
        for character in [recipe.top, recipe.middle, recipe.bottom]
            .into_iter()
            .flatten()
        {
            let glyph = self.font_glyph(font, char::from(character), origin)?;
            extent += glyph.height + glyph.depth;
        }
        let repeats = if increment > 0 && extent < target {
            (target - extent + increment - 1) / increment
        } else {
            0
        };
        extent += repeats * increment;
        self.math_dimension(extent, origin)?;
        let repeat_count = usize::try_from(repeats).map_err(|_| {
            self.source_map
                .error(origin, "source math delimiter piece limit exceeded")
        })?;
        // Check before doubling on 32-bit hosts. Valid negative fixed-piece
        // metrics can leave a small final extent after many repetitions.
        if repeat_count > MAX_NODES || repeat_count > *budget {
            return Err(self
                .source_map
                .error(origin, "source math delimiter piece limit exceeded"));
        }
        let count = repeat_count * if recipe.middle.is_some() { 2 } else { 1 }
            + usize::from(recipe.top.is_some())
            + usize::from(recipe.middle.is_some())
            + usize::from(recipe.bottom.is_some());
        if count > MAX_NODES || count > *budget {
            return Err(self
                .source_map
                .error(origin, "source math delimiter piece limit exceeded"));
        }
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(count).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate source math delimiter pieces")
        })?;
        // stack_into_box prepends bottom, repeats, middle, repeats, and top.
        // Iterate the resulting order directly, with one logical owner for
        // the whole delimiter regardless of how many pieces are painted.
        let pieces = recipe
            .top
            .into_iter()
            .chain(std::iter::repeat_n(
                recipe.repeat,
                if recipe.middle.is_some() {
                    repeat_count
                } else {
                    0
                },
            ))
            .chain(recipe.middle)
            .chain(std::iter::repeat_n(recipe.repeat, repeat_count))
            .chain(recipe.bottom);
        let mut height = 0;
        for (index, character) in pieces.enumerate() {
            self.math_work(budget, origin)?;
            let value = self.math_delimiter_char_box(
                font,
                character,
                (index == 0).then_some(initial),
                origin,
            )?;
            if index == 0 {
                height = value.height;
            }
            nodes.push(BoxNode::Box {
                value: Rc::new(value),
                shift: 0,
                origin,
            });
        }
        let mut value = self.math_pack(nodes, BoxKind::Vertical, origin)?;
        value.width = width;
        value.height = height;
        value.depth = self.math_dimension(extent - height, origin)?;
        Ok(value)
    }

    #[allow(clippy::too_many_arguments)]
    fn math_fraction(
        &mut self,
        numerator: Vec<MathNode>,
        denominator: Vec<MathNode>,
        thickness: Option<i64>,
        left: MathDelimiter,
        right: MathDelimiter,
        style: MathStyle,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<BoxNode, CompileError> {
        let default_thickness = self.math_parameter(3, style, 8);
        let thickness_value = thickness.unwrap_or(default_thickness);
        // Saved internal dimensions can be wider than literal scanner values.
        // In the zero-rule display case clearance minus all four distances can
        // exceed i64 even when the rounded correction and final result fit.
        // Preserve cancellation and TeX's signed-half rounding in wide storage.
        let default_thickness = i128::from(default_thickness);
        let thickness = i128::from(thickness_value);
        let numerator_style = MathStyle(style.0 + 2 - 2 * (style.0 / 6));
        let denominator_style = MathStyle(2 * (style.0 / 2) + 3 - 2 * (style.0 / 6));
        let mut numerator = self.math_clean_box(
            MathField::List(numerator),
            numerator_style,
            origin,
            depth,
            budget,
        )?;
        let mut denominator = self.math_clean_box(
            MathField::List(denominator),
            denominator_style,
            origin,
            depth,
            budget,
        )?;
        if numerator.width < denominator.width {
            numerator = self.math_rebox(numerator, denominator.width, origin)?;
        } else {
            denominator = self.math_rebox(denominator, numerator.width, origin)?;
        }
        let display = style.0 < MathStyle::TEXT.0;
        let mut up = i128::from(self.math_parameter(
            2,
            style,
            if display {
                8
            } else if thickness != 0 {
                9
            } else {
                10
            },
        ));
        let mut down = i128::from(self.math_parameter(2, style, if display { 11 } else { 12 }));
        let axis = i128::from(self.math_parameter(2, style, 22));
        let half_thickness = math_half_wide(thickness);
        let numerator_depth = i128::from(numerator.depth);
        let denominator_height = i128::from(denominator.height);
        if thickness == 0 {
            let clearance = default_thickness * if display { 7 } else { 3 };
            let correction =
                math_half_wide(clearance - ((up - numerator_depth) - (denominator_height - down)));
            if correction > 0 {
                up += correction;
                down += correction;
            }
        } else {
            let clearance = thickness * if display { 3 } else { 1 };
            let above = clearance - ((up - numerator_depth) - (axis + half_thickness));
            let below = clearance - ((axis - half_thickness) - (denominator_height - down));
            if above > 0 {
                up += above;
            }
            if below > 0 {
                down += below;
            }
        }
        let width = numerator.width;
        let height = self.math_dimension_wide(up + i128::from(numerator.height), origin)?;
        let fraction_depth =
            self.math_dimension_wide(i128::from(denominator.depth) + down, origin)?;
        let gap_above = self.math_dimension_wide(
            if thickness == 0 {
                (up - numerator_depth) - (denominator_height - down)
            } else {
                (up - numerator_depth) - (axis + half_thickness)
            },
            origin,
        )?;
        let mut nodes = vec![
            BoxNode::Box {
                value: Rc::new(numerator),
                shift: 0,
                origin,
            },
            BoxNode::Kern {
                width: gap_above,
                kind: KernKind::Normal,
                origin,
            },
        ];
        if thickness != 0 {
            nodes.push(BoxNode::Rule {
                width: None,
                height: Some(thickness_value),
                depth: Some(0),
                origin,
            });
            nodes.push(BoxNode::Kern {
                width: self.math_dimension_wide(
                    (axis - half_thickness) - (denominator_height - down),
                    origin,
                )?,
                kind: KernKind::Normal,
                origin,
            });
        }
        nodes.push(BoxNode::Box {
            value: Rc::new(denominator),
            shift: 0,
            origin,
        });
        let mut value = self.math_pack(nodes, BoxKind::Vertical, origin)?;
        // make_fraction specifies its own baseline and dimensions. In
        // particular an odd rule thickness makes the natural height differ
        // by one scaled point; do not derive this header from vpack.
        value.width = width;
        value.height = height;
        value.depth = fraction_depth;
        let target = self.math_parameter(2, style, if display { 20 } else { 21 });
        let left = self.math_var_delimiter(left, style, target, origin, budget)?;
        let right = self.math_var_delimiter(right, style, target, origin, budget)?;
        let value = self.math_pack(
            vec![
                left,
                BoxNode::Box {
                    value: Rc::new(value),
                    shift: 0,
                    origin,
                },
                right,
            ],
            BoxKind::Horizontal,
            origin,
        )?;
        Ok(BoxNode::Box {
            value: Rc::new(value),
            shift: 0,
            origin,
        })
    }

    pub(super) fn source_math_list(
        &mut self,
        list: Vec<MathNode>,
        style: MathStyle,
        penalties: bool,
        origin: Origin,
    ) -> Result<Vec<BoxNode>, CompileError> {
        let mut budget = MAX_WORK;
        self.convert_math_list(list, style, penalties, origin, 0, &mut budget)
    }

    fn math_work(&self, budget: &mut usize, origin: Origin) -> Result<(), CompileError> {
        if *budget == 0 {
            return Err(self
                .source_map
                .error(origin, "source math list work budget exceeded"));
        }
        *budget -= 1;
        Ok(())
    }

    fn math_dimension(&self, value: i64, origin: Origin) -> Result<i64, CompileError> {
        self.math_dimension_wide(i128::from(value), origin)
    }

    fn math_dimension_wide(&self, value: i128, origin: Origin) -> Result<i64, CompileError> {
        if !(-i128::from(MAX_DIMENSION)..=i128::from(MAX_DIMENSION)).contains(&value) {
            Err(self.source_map.error(
                origin,
                "source math dimension exceeds TeX's scaled-point range",
            ))
        } else {
            Ok(value as i64)
        }
    }

    fn math_parameter(&self, family: u8, style: MathStyle, parameter: usize) -> i64 {
        let font = self.source_math_family_font(family, style.size());
        self.source_font_parameter(font, parameter).unwrap_or(0)
    }

    fn math_mu(&self, value: i64, style: MathStyle, origin: Origin) -> Result<i64, CompileError> {
        // TeX divides quad by 18 first, then splits mu into floor integer and
        // nonnegative fraction. A single product/division rounds differently
        // for negative glue when quad has a fractional mu part.
        let mu = self.math_parameter(2, style, 6) / 18;
        let integer = mu.div_euclid(65_536);
        let fraction = mu.rem_euclid(65_536);
        let result = i128::from(integer) * i128::from(value)
            + i128::from(value) * i128::from(fraction) / 65_536;
        let result = i64::try_from(result).map_err(|_| {
            self.source_map
                .error(origin, "source math mu arithmetic overflow")
        })?;
        self.math_dimension(result, origin)
    }

    fn math_glue(
        &self,
        mut glue: Glue,
        style: MathStyle,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        glue.width = self.math_mu(glue.width, style, origin)?;
        if glue.stretch.order == 0 {
            glue.stretch.amount = self.math_mu(glue.stretch.amount, style, origin)?;
        }
        if glue.shrink.order == 0 {
            glue.shrink.amount = self.math_mu(glue.shrink.amount, style, origin)?;
        }
        Ok(glue)
    }

    fn math_fetch(
        &mut self,
        field: &mut MathField,
        style: MathStyle,
    ) -> Result<Option<FontGlyph>, CompileError> {
        let MathField::Character {
            family,
            character,
            origin,
        } = *field
        else {
            return Ok(None);
        };
        if family > 15 {
            return Err(self
                .source_map
                .error(origin, "source math font family must be in 0..15"));
        }
        let font = self.source_math_family_font(family, style.size());
        if font == 0 {
            let recovery = self.runtime.active_error_recovery().ok_or_else(|| {
                self.source_map.error(
                    origin,
                    format!(
                        "undefined source math font family {family} at style {}",
                        style.0
                    ),
                )
            })?;
            self.report_math_error(
                MathError::UndefinedFont {
                    size: style.size(),
                    family,
                    character,
                },
                recovery,
                origin,
            )?;
            *field = MathField::Empty;
            return Ok(None);
        }
        if !self.source_font_is_tfm(font) {
            return Err(self
                .source_map
                .error(origin, "source TeX math requires genuine TFM font metrics"));
        }
        let character = char::from(character);
        if !self.source_font_has_character(font, character) {
            self.report_missing_character(font, character, origin)?;
            *field = MathField::Empty;
            return Ok(None);
        }
        self.font_glyph(font, character, origin).map(Some)
    }

    pub(super) fn math_pack(
        &mut self,
        nodes: Vec<BoxNode>,
        kind: BoxKind,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        self.math_pack_to(nodes, kind, Packing::Natural, origin)
    }

    fn math_pack_to(
        &mut self,
        nodes: Vec<BoxNode>,
        kind: BoxKind,
        packing: Packing,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        self.pack_box(
            Builder {
                mode_entry: Default::default(),
                kind,
                paragraph: false,
                adjusted_marks: false,
                nodes,
                word: Default::default(),
                word_left_boundary: true,
                language: 0,
                prevdepth: -65_536_000,
                prev_graf: 0,
                spacefactor: 1000,
                body_depth: 0,
                packing_max_depth: MAX_DIMENSION,
            },
            packing,
            MAX_DIMENSION,
            origin,
        )
    }

    fn convert_math_list(
        &mut self,
        list: Vec<MathNode>,
        initial_style: MathStyle,
        penalties: bool,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<Vec<BoxNode>, CompileError> {
        if depth > MAX_DEPTH || list.len() > MAX_NODES {
            return Err(self
                .source_map
                .error(origin, "source math list nesting or node limit exceeded"));
        }
        let mut pending: VecDeque<WorkNode> = list.into_iter().map(WorkNode::from).collect();
        let mut components = Vec::new();
        // Lay out all noads into one buffer. The second pass inserts spacing,
        // penalties and delimiters between the recorded ranges.
        let mut nodes = Vec::with_capacity(pending.len());
        let mut converted: Vec<Converted> = Vec::with_capacity(pending.len());
        let mut style = initial_style;
        let mut previous = None;
        let mut has_fences = false;
        while let Some(mut current) = pending.pop_front() {
            self.math_work(budget, origin)?;
            if style.0 > 7 {
                return Err(self.source_map.error(origin, "invalid source math style"));
            }
            if let MathNode::Choice {
                mut branches,
                origin: at,
            } = current.node
            {
                let selected = std::mem::take(&mut branches[usize::from(style.0 / 2)]);
                if pending.len().saturating_add(selected.len()) > MAX_NODES {
                    return Err(self
                        .source_map
                        .error(at, "selected math choice node limit exceeded"));
                }
                pending.try_reserve(selected.len()).map_err(|_| {
                    self.source_map
                        .error(at, "unable to splice selected math choice")
                })?;
                for node in selected.into_iter().rev() {
                    pending.push_front(WorkNode::from(node));
                }
                // WEB replaces choice_node with a style node, then splices the
                // selected mlist into this pass. This preserves class context,
                // branch style changes and the preceding ligature boundary.
                converted.push(Converted {
                    class: None,
                    style_change: Some(style),
                    fence: None,
                    nodes: nodes.len()..nodes.len(),
                    origin: at,
                    next_allows_penalty: false,
                });
                continue;
            }
            if let MathNode::Noad { class, .. } = &mut current.node {
                let previous_class =
                    previous.map_or(MathClass::Op, |p: usize| converted[p].class.unwrap());
                if *class == MathClass::Bin
                    && matches!(
                        previous_class,
                        MathClass::Bin
                            | MathClass::Op
                            | MathClass::Rel
                            | MathClass::Open
                            | MathClass::Punct
                    )
                {
                    *class = MathClass::Ord;
                }
                if matches!(*class, MathClass::Rel | MathClass::Close | MathClass::Punct)
                    && previous_class == MathClass::Bin
                {
                    converted[previous.unwrap()].class = Some(MathClass::Ord);
                }
                if *class == MathClass::Ord {
                    self.math_make_ord(&mut current, &mut pending, &mut components, style, budget)?;
                }
            }
            if matches!(current.node, MathNode::Accent { .. }) {
                current.node = self.math_accent(current.node, style, depth, budget)?;
            }
            let next_allows_penalty = pending.front().is_some_and(|n| {
                !matches!(
                    n.node,
                    MathNode::Noad {
                        class: MathClass::Rel,
                        ..
                    } | MathNode::Passthrough(BoxNode::Penalty { .. }, _)
                )
            });
            let mut fence = None;
            let start = nodes.len();
            let (class, node_origin) = match current.node {
                MathNode::Choice { .. } => unreachable!("choice spliced before noad conversion"),
                MathNode::Vcenter {
                    value,
                    superscript,
                    subscript,
                    origin,
                } => {
                    // Each stored field is bounded, but WEB permits their sum
                    // to exceed max_dimen before halving the centered extent.
                    let total = value.height + value.depth;
                    let mut value = (*value).clone();
                    value.height = self.math_dimension(
                        self.math_parameter(2, style, 22) + math_half(total),
                        origin,
                    )?;
                    value.depth = self.math_dimension(total - value.height, origin)?;
                    nodes.push(BoxNode::Box {
                        value: Rc::new(value),
                        shift: 0,
                        origin,
                    });
                    if !superscript.empty() || !subscript.empty() {
                        nodes.push(self.math_script(
                            &nodes[start..],
                            superscript,
                            subscript,
                            0,
                            style,
                            origin,
                            depth,
                            budget,
                        )?);
                    }
                    (Some(MathClass::Ord), origin)
                }
                MathNode::Passthrough(
                    node @ BoxNode::Glue {
                        kind: GlueKind::ConditionalMath,
                        ..
                    },
                    origin,
                ) => {
                    if style.size() != MathFontSize::Text
                        && pending.front().is_some_and(|next| {
                            matches!(
                                next.node,
                                MathNode::Glue { .. }
                                    | MathNode::Kern { .. }
                                    | MathNode::Passthrough(
                                        BoxNode::Glue { .. } | BoxNode::Kern { .. },
                                        _,
                                    )
                            )
                        })
                    {
                        self.math_work(budget, origin)?;
                        pending.pop_front();
                    }
                    nodes.push(node);
                    (None, origin)
                }
                MathNode::Passthrough(node, origin) => {
                    nodes.push(node);
                    (None, origin)
                }
                MathNode::Fence {
                    side,
                    delimiter,
                    origin,
                } => {
                    if side != MathFenceSide::Left {
                        if let Some(previous) = previous
                            && converted[previous].class == Some(MathClass::Bin)
                        {
                            converted[previous].class = Some(MathClass::Ord);
                        }
                        // e-TeX treats both Middle and Right as left_noad for
                        // subsequent Bin normalization and restores the style.
                        style = initial_style;
                    }
                    has_fences = true;
                    fence = Some((side, delimiter));
                    (Some(MathClass::Open), origin)
                }
                MathNode::Accent { .. } => unreachable!("accent noad was converted above"),
                MathNode::Overline {
                    nucleus,
                    superscript,
                    subscript,
                    origin,
                } => {
                    // WEB make_over cleans the nucleus in cramped style and
                    // uses the current size's extension-font rule thickness.
                    let nucleus = self.math_clean_box(
                        nucleus,
                        MathStyle(style.0 | 1),
                        origin,
                        depth,
                        budget,
                    )?;
                    let thickness = self.math_parameter(3, style, 8);
                    let value = self.math_overbar(nucleus, 3 * thickness, thickness, origin)?;
                    nodes.push(BoxNode::Box {
                        value: Rc::new(value),
                        shift: 0,
                        origin,
                    });
                    if !superscript.empty() || !subscript.empty() {
                        nodes.push(self.math_script(
                            &nodes[start..],
                            superscript,
                            subscript,
                            0,
                            style,
                            origin,
                            depth,
                            budget,
                        )?);
                    }
                    (Some(MathClass::Ord), origin)
                }
                MathNode::Underline {
                    nucleus,
                    superscript,
                    subscript,
                    origin,
                } => {
                    // Unlike make_over, WEB make_under cleans in cur_style.
                    // Font parameters are read now, after the field executes.
                    let nucleus = self.math_clean_box(nucleus, style, origin, depth, budget)?;
                    let thickness = self.math_parameter(3, style, 8);
                    let value = self.math_underbar(nucleus, thickness, origin)?;
                    nodes.push(BoxNode::Box {
                        value: Rc::new(value),
                        shift: 0,
                        origin,
                    });
                    if !superscript.empty() || !subscript.empty() {
                        nodes.push(self.math_script(
                            &nodes[start..],
                            superscript,
                            subscript,
                            0,
                            style,
                            origin,
                            depth,
                            budget,
                        )?);
                    }
                    (Some(MathClass::Ord), origin)
                }
                MathNode::Radical {
                    delimiter,
                    nucleus,
                    superscript,
                    subscript,
                    origin,
                } => {
                    let value =
                        self.math_radical(delimiter, nucleus, style, origin, depth, budget)?;
                    nodes.push(BoxNode::Box {
                        value: Rc::new(value),
                        shift: 0,
                        origin,
                    });
                    if !superscript.empty() || !subscript.empty() {
                        nodes.push(self.math_script(
                            &nodes[start..],
                            superscript,
                            subscript,
                            0,
                            style,
                            origin,
                            depth,
                            budget,
                        )?);
                    }
                    (Some(MathClass::Ord), origin)
                }
                MathNode::Fraction {
                    numerator,
                    denominator,
                    thickness,
                    left,
                    right,
                    origin,
                } => {
                    nodes.push(self.math_fraction(
                        numerator,
                        denominator,
                        thickness,
                        left,
                        right,
                        style,
                        origin,
                        depth,
                        budget,
                    )?);
                    (Some(MathClass::Inner), origin)
                }
                MathNode::Style(next) => {
                    style = next;
                    converted.push(Converted {
                        class: None,
                        style_change: Some(next),
                        fence: None,
                        nodes: nodes.len()..nodes.len(),
                        origin,
                        next_allows_penalty: false,
                    });
                    continue;
                }
                MathNode::Kern { width, mu, origin } => {
                    nodes.push(BoxNode::Kern {
                        width: if mu {
                            self.math_mu(width, style, origin)?
                        } else {
                            width
                        },
                        kind: if current.implicit_kern {
                            KernKind::Normal
                        } else {
                            KernKind::Explicit
                        },
                        origin,
                    });
                    (None, origin)
                }
                MathNode::Glue { spec, mu, origin } => {
                    nodes.push(BoxNode::glue(
                        if mu {
                            self.math_glue(spec, style, origin)?
                        } else {
                            spec
                        },
                        origin,
                    ));
                    (None, origin)
                }
                MathNode::Noad {
                    class: MathClass::Op,
                    limits,
                    nucleus,
                    superscript,
                    subscript,
                    origin,
                } => {
                    nodes.extend(self.math_operator(
                        nucleus,
                        current.components.map(|root| (root, components.as_slice())),
                        superscript,
                        subscript,
                        limits,
                        style,
                        origin,
                        depth,
                        budget,
                    )?);
                    (Some(MathClass::Op), origin)
                }
                MathNode::Noad {
                    class,
                    nucleus,
                    superscript,
                    subscript,
                    origin,
                    ..
                } => {
                    let mut delta = 0;
                    match nucleus {
                        MathField::Empty => {}
                        MathField::Box { value, shift } => nodes.push(BoxNode::Box {
                            value,
                            shift,
                            origin,
                        }),
                        mut field @ MathField::Character { origin, .. } => {
                            if let Some(mut glyph) = self.math_fetch(&mut field, style)? {
                                if let Some(root) = current.components {
                                    self.math_materialize_components(
                                        root,
                                        &components,
                                        &mut glyph,
                                        budget,
                                    )?;
                                }
                                delta = glyph.italic;
                                if current.text_character
                                    && self.source_font_parameter(glyph.font, 2).unwrap_or(0) != 0
                                {
                                    delta = 0;
                                }
                                let italic_kern = subscript.empty() && delta != 0;
                                nodes.push(BoxNode::Glyph(glyph));
                                if italic_kern {
                                    nodes.push(BoxNode::Kern {
                                        width: delta,
                                        kind: KernKind::Normal,
                                        origin,
                                    });
                                    delta = 0;
                                }
                            }
                        }
                        MathField::List(list) => {
                            let list = self.convert_math_list(
                                list,
                                style,
                                false,
                                origin,
                                depth + 1,
                                budget,
                            )?;
                            nodes.push(BoxNode::Box {
                                value: Rc::new(self.math_pack(
                                    list,
                                    BoxKind::Horizontal,
                                    origin,
                                )?),
                                shift: 0,
                                origin,
                            });
                        }
                    }
                    if !superscript.empty() || !subscript.empty() {
                        nodes.push(self.math_script(
                            &nodes[start..],
                            superscript,
                            subscript,
                            delta,
                            style,
                            origin,
                            depth,
                            budget,
                        )?);
                    }
                    (Some(class), origin)
                }
            };
            if class.is_some() {
                previous = Some(converted.len());
            }
            converted.push(Converted {
                class,
                nodes: start..nodes.len(),
                style_change: None,
                fence,
                origin: node_origin,
                next_allows_penalty,
            });
        }
        if let Some(previous) = previous
            && converted[previous].class == Some(MathClass::Bin)
        {
            converted[previous].class = Some(MathClass::Ord);
        }
        let mut max_height = 0;
        let mut max_depth = 0;
        if has_fences {
            // Delimiters do not contribute their own dimensions. Each noad
            // is measured after its children and scripts are fully converted,
            // exactly as WEB's first-pass check_dimensions hpack does.
            for item in &converted {
                let material = &nodes[item.nodes.clone()];
                if let [BoxNode::Rule { height, depth, .. }] = material {
                    max_height = max_height.max(height.unwrap_or(0));
                    max_depth = max_depth.max(depth.unwrap_or(0));
                }
                if item.class.is_some() && item.fence.is_none() {
                    for _ in material {
                        self.math_work(budget, item.origin)?;
                    }
                    let (height, depth) = self.math_extents(material, item.origin)?;
                    max_height = max_height.max(height);
                    max_depth = max_depth.max(depth);
                }
            }
        } else if previous.is_some() {
            // WEB's natural hpack updates last_badness even when no fences
            // need its dimensions.
            self.boxes.last_badness = 0;
        }
        // A lone item has no neighbor, and adjacent ordinary noads never
        // insert glue or penalties. Their first-pass list is already final.
        if !has_fences
            && nodes.len() <= MAX_NODES
            && (converted.len() <= 1
                || converted
                    .iter()
                    .all(|item| matches!(item.class, None | Some(MathClass::Ord))))
        {
            return Ok(nodes);
        }
        let mut output = Vec::with_capacity((nodes.len() + converted.len() / 2).min(MAX_NODES));
        let mut nodes = nodes.into_iter();
        let mut previous = None;
        let mut style = initial_style;
        for mut item in converted {
            if let Some(next) = item.style_change {
                style = next;
                continue;
            }
            let fence = if let Some((side, delimiter)) = item.fence {
                // e-TeX resets the second-pass style at every fence, even
                // when first-pass glyphs before it used another style.
                style = initial_style;
                let target = self.math_fence_target(style, max_height, max_depth, item.origin)?;
                let node =
                    self.math_var_delimiter(delimiter, style, target, item.origin, budget)?;
                item.class = Some(if side == MathFenceSide::Left {
                    MathClass::Open
                } else {
                    MathClass::Close
                });
                Some(node)
            } else {
                None
            };
            if let Some(class) = item.class {
                if let Some(before) = previous {
                    let code = SPACING[before as usize * 8 + class as usize];
                    let glue = match code {
                        b'0' => None,
                        b'1' if style.0 < 4 => Some(GlueParameter::ThinMu),
                        b'2' => Some(GlueParameter::ThinMu),
                        b'3' if style.0 < 4 => Some(GlueParameter::MediumMu),
                        b'4' if style.0 < 4 => Some(GlueParameter::ThickMu),
                        b'1' | b'3' | b'4' => None,
                        _ => {
                            return Err(self.source_map.error(
                                item.origin,
                                "invalid source math class spacing after reclassification",
                            ));
                        }
                    };
                    if let Some(parameter) = glue {
                        output.push(BoxNode::parameter_glue(
                            parameter,
                            self.math_glue(
                                self.measurement_value(RegisterKind::Muskip, parameter.index()),
                                style,
                                item.origin,
                            )?,
                            item.origin,
                        ));
                    }
                }
                previous = Some(if item.fence.is_some() {
                    MathClass::Open
                } else {
                    class
                });
            }
            if let Some(node) = fence {
                output.push(node);
            } else {
                output.extend(nodes.by_ref().take(item.nodes.len()));
            }
            if penalties && item.next_allows_penalty {
                let index = match item.class {
                    Some(MathClass::Bin) => Some(41009),
                    Some(MathClass::Rel) => Some(41010),
                    _ => None,
                };
                if let Some(index) = index {
                    let value = self.counts.get(&index).copied().unwrap_or(0);
                    if value < 10_000 {
                        output.push(BoxNode::Penalty {
                            value,
                            origin: item.origin,
                        });
                    }
                }
            }
            if output.len() > MAX_NODES {
                return Err(self
                    .source_map
                    .error(origin, "source math output node limit exceeded"));
            }
        }
        Ok(output)
    }

    /// `make_op` enlarges a character by exactly one TFM next-larger link,
    /// centers it on the math axis, and either attaches scripts or constructs
    /// the separately dimensioned limits vbox. Group nuclei are not enlarged
    /// or axis-centered. All subsidiary styles follow clean_box.
    #[allow(clippy::too_many_arguments)]
    fn math_operator(
        &mut self,
        nucleus: MathField,
        nucleus_components: Option<(MathComponentRoot, &[MathComponent])>,
        superscript: MathField,
        subscript: MathField,
        limits: MathLimits,
        style: MathStyle,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<Vec<BoxNode>, CompileError> {
        let displayed_limits = limits == MathLimits::Limits
            || (limits == MathLimits::Normal && style.0 < MathStyle::TEXT.0);
        let mut delta = 0;
        let mut nodes = match nucleus {
            mut field @ MathField::Character {
                family,
                character,
                origin,
            } => {
                if let Some(mut glyph) = self.math_fetch(&mut field, style)? {
                    if style.0 < MathStyle::TEXT.0 {
                        // A snapshot shares its validated TFM tables. No font
                        // selection or parameter assignment occurs during fetch.
                        if let Some(super::fonts::TexFontSnapshot {
                            source: super::fonts::TexFontSource::Metric { metrics, .. },
                            ..
                        }) = self.font_snapshot(glyph.font)
                            && let Some(crate::TfmGlyphTag::NextLarger { code }) =
                                metrics.glyph(character).map(|value| value.tag)
                            && self.source_font_has_character(glyph.font, char::from(code))
                        {
                            field = MathField::Character {
                                family,
                                character: code,
                                origin,
                            };
                            glyph = self.font_glyph(glyph.font, char::from(code), origin)?;
                        }
                    }
                    delta = glyph.italic;
                }
                let mut value = self.math_clean_box(field, style, origin, depth, budget)?;
                if let Some((root, components)) = nucleus_components {
                    let [BoxNode::Glyph(glyph)] = Rc::make_mut(&mut value.nodes) else {
                        return Err(self.source_map.error(
                            origin,
                            "unexpected character box while retaining math operator provenance",
                        ));
                    };
                    self.math_materialize_components(root, components, glyph, budget)?;
                }
                if !subscript.empty() && !displayed_limits {
                    value.width = self.math_dimension(value.width - delta, origin)?;
                }
                let shift = self.math_dimension(
                    math_half(value.height - value.depth) - self.math_parameter(2, style, 22),
                    origin,
                )?;
                vec![BoxNode::Box {
                    value: Rc::new(value),
                    shift,
                    origin,
                }]
            }
            field if displayed_limits => vec![BoxNode::Box {
                value: Rc::new(self.math_clean_box(field, style, origin, depth, budget)?),
                shift: 0,
                origin,
            }],
            MathField::Empty => Vec::new(),
            MathField::Box { value, shift } => vec![BoxNode::Box {
                value,
                shift,
                origin,
            }],
            MathField::List(list) => {
                let list = self.convert_math_list(list, style, false, origin, depth + 1, budget)?;
                vec![BoxNode::Box {
                    value: Rc::new(self.math_pack(list, BoxKind::Horizontal, origin)?),
                    shift: 0,
                    origin,
                }]
            }
        };
        if !displayed_limits {
            if !superscript.empty() || !subscript.empty() {
                nodes.push(self.math_script(
                    &nodes,
                    superscript,
                    subscript,
                    delta,
                    style,
                    origin,
                    depth,
                    budget,
                )?);
            }
            return Ok(nodes);
        }

        let has_superscript = !superscript.empty();
        let has_subscript = !subscript.empty();
        // clean_box also runs for absent limits: their zero widths participate
        // in the maximum, even when the nucleus has negative width.
        let mut above =
            self.math_clean_box(superscript, style.superscript(), origin, depth, budget)?;
        let mut body = if let [
            BoxNode::Box {
                value, shift: 0, ..
            },
        ] = nodes.as_slice()
        {
            (**value).clone()
        } else {
            self.math_pack(nodes, BoxKind::Horizontal, origin)?
        };
        let mut below = self.math_clean_box(subscript, style.subscript(), origin, depth, budget)?;
        let width = body.width.max(above.width).max(below.width);
        above = self.math_rebox(above, width, origin)?;
        body = self.math_rebox(body, width, origin)?;
        below = self.math_rebox(below, width, origin)?;
        let mut height = body.height;
        let mut depth = body.depth;
        let skew = math_half(delta);
        let padding = self.math_parameter(3, style, 13);
        let mut list = Vec::with_capacity(7);
        if has_superscript {
            let gap = self.math_dimension(
                (self.math_parameter(3, style, 11) - above.depth)
                    .max(self.math_parameter(3, style, 9)),
                origin,
            )?;
            height =
                self.math_dimension(height + padding + above.height + above.depth + gap, origin)?;
            list.push(BoxNode::Kern {
                width: padding,
                kind: KernKind::Normal,
                origin,
            });
            list.push(BoxNode::Box {
                value: Rc::new(above),
                shift: skew,
                origin,
            });
            list.push(BoxNode::Kern {
                width: gap,
                kind: KernKind::Normal,
                origin,
            });
        }
        list.push(BoxNode::Box {
            value: Rc::new(body),
            shift: 0,
            origin,
        });
        if has_subscript {
            let gap = self.math_dimension(
                (self.math_parameter(3, style, 12) - below.height)
                    .max(self.math_parameter(3, style, 10)),
                origin,
            )?;
            depth =
                self.math_dimension(depth + padding + below.height + below.depth + gap, origin)?;
            list.push(BoxNode::Kern {
                width: gap,
                kind: KernKind::Normal,
                origin,
            });
            list.push(BoxNode::Box {
                value: Rc::new(below),
                shift: -skew,
                origin,
            });
            list.push(BoxNode::Kern {
                width: padding,
                kind: KernKind::Normal,
                origin,
            });
        }
        let mut value = self.math_pack(list, BoxKind::Vertical, origin)?;
        // make_op gives the vbox the nucleus's baseline and ignores the
        // horizontal skew when setting its width. Natural vpack cannot infer
        // either header value from the children alone.
        value.width = width;
        value.height = height;
        value.depth = depth;
        Ok(vec![BoxNode::Box {
            value: Rc::new(value),
            shift: 0,
            origin,
        }])
    }

    /// TeX rebox uses real hss glue, so existing infinite stretch/shrink in
    /// the nucleus participates. Replacing it with half the width difference
    /// would give incorrect positions in such a list.
    fn math_rebox(
        &mut self,
        mut value: TexBox,
        width: i64,
        origin: Origin,
    ) -> Result<TexBox, CompileError> {
        if value.width == width || value.nodes.is_empty() {
            value.width = width;
            return Ok(value);
        }
        if value.kind != BoxKind::Horizontal {
            value = self.math_pack(
                vec![BoxNode::Box {
                    value: Rc::new(value),
                    shift: 0,
                    origin,
                }],
                BoxKind::Horizontal,
                origin,
            )?;
        }
        let mut nodes = value.nodes.to_vec();
        if let [BoxNode::Glyph(glyph)] = nodes.as_slice() {
            let correction = self.math_dimension(value.width - glyph.width, origin)?;
            if correction != 0 {
                nodes.push(BoxNode::Kern {
                    width: correction,
                    kind: KernKind::Normal,
                    origin,
                });
            }
        }
        let hss = Glue {
            width: 0,
            stretch: Flex {
                amount: 65_536,
                order: 1,
            },
            shrink: Flex {
                amount: 65_536,
                order: 1,
            },
        };
        nodes.insert(0, BoxNode::glue(hss, origin));
        nodes.push(BoxNode::glue(hss, origin));
        self.math_pack_to(nodes, BoxKind::Horizontal, Packing::To(width), origin)
    }

    fn math_component_push(
        &self,
        component: MathComponent,
        components: &mut Vec<MathComponent>,
        budget: &mut usize,
        origin: Origin,
    ) -> Result<MathComponentRoot, CompileError> {
        self.math_work(budget, origin)?;
        components.try_reserve(1).map_err(|_| {
            self.source_map
                .error(origin, "unable to allocate math ligature provenance")
        })?;
        let root = MathComponentRoot::Node(components.len());
        components.push(component);
        Ok(root)
    }

    fn math_component_root(
        &self,
        node: &mut WorkNode,
        components: &mut Vec<MathComponent>,
        budget: &mut usize,
        origin: Origin,
    ) -> Result<MathComponentRoot, CompileError> {
        if let Some(root) = node.components {
            return Ok(root);
        }
        let MathNode::Noad {
            nucleus: MathField::Character {
                character, origin, ..
            },
            ..
        } = &node.node
        else {
            return Err(self
                .source_map
                .error(origin, "invalid math ligature provenance operand"));
        };
        let root = self.math_component_push(
            MathComponent::Character {
                character: *character,
                origin: *origin,
            },
            components,
            budget,
            *origin,
        )?;
        node.components = Some(root);
        Ok(root)
    }

    fn math_materialize_components(
        &self,
        root: MathComponentRoot,
        components: &[MathComponent],
        glyph: &mut FontGlyph,
        budget: &mut usize,
    ) -> Result<(), CompileError> {
        let mut stack = vec![root];
        let mut originals = Vec::new();
        while let Some(root) = stack.pop() {
            self.math_work(budget, glyph.origin)?;
            let MathComponentRoot::Node(index) = root else {
                continue;
            };
            match components[index] {
                MathComponent::Join(left, right) => {
                    stack.try_reserve(2).map_err(|_| {
                        self.source_map
                            .error(glyph.origin, "unable to traverse math ligature provenance")
                    })?;
                    stack.push(right);
                    stack.push(left);
                }
                MathComponent::Character { character, origin } => {
                    if originals.len() >= MAX_NODES {
                        return Err(self
                            .source_map
                            .error(origin, "math ligature component limit exceeded"));
                    }
                    originals.try_reserve(1).map_err(|_| {
                        self.source_map
                            .error(origin, "unable to materialize math ligature provenance")
                    })?;
                    // Components are nonpainting identities, not glyph fetches.
                    // TeX may consume a missing right-hand character in a valid
                    // ligature program. Do not reject it or invent its metrics.
                    // make_ord only combines one family at one current style,
                    // so the final glyph supplies the resolved font and size.
                    originals.push(FontGlyph {
                        font: glyph.font,
                        expansion: 0,
                        character: char::from(character),
                        width: 0,
                        height: 0,
                        depth: 0,
                        italic: 0,
                        size: glyph.size,
                        origin,
                        components: GlyphComponents::None,
                        left_boundary_hit: false,
                        right_boundary_hit: false,
                    });
                }
            }
        }
        if let Some(first) = originals.first() {
            glyph.origin = first.origin;
            if originals
                .iter()
                .all(|part| part.origin.expansion == first.origin.expansion)
            {
                let span = crate::Span {
                    start: originals
                        .iter()
                        .map(|part| part.origin.span.start)
                        .min()
                        .expect("first component"),
                    end: originals
                        .iter()
                        .map(|part| part.origin.span.end)
                        .max()
                        .expect("first component"),
                };
                if self.source_map.locate(span).is_some() {
                    glyph.origin.span = span;
                }
            }
        }
        glyph.components = GlyphComponents::MathSource(originals.into());
        Ok(())
    }

    /// TeX make_ord differs from the text ligature machine: no boundary chars,
    /// no ligature nodes, and operation bytes >3 stop at the current noad.
    fn math_make_ord(
        &mut self,
        current: &mut WorkNode,
        pending: &mut VecDeque<WorkNode>,
        components: &mut Vec<MathComponent>,
        style: MathStyle,
        budget: &mut usize,
    ) -> Result<(), CompileError> {
        loop {
            let MathNode::Noad {
                nucleus,
                superscript,
                subscript,
                ..
            } = &mut current.node
            else {
                return Ok(());
            };
            let MathField::Character {
                family,
                character,
                origin,
            } = *nucleus
            else {
                return Ok(());
            };
            if current.text_character || !superscript.empty() || !subscript.empty() {
                return Ok(());
            }
            let Some(WorkNode {
                node:
                    MathNode::Noad {
                        class,
                        nucleus:
                            MathField::Character {
                                family: right_family,
                                character: right,
                                ..
                            },
                        ..
                    },
                text_character: false,
                ..
            }) = pending.front()
            else {
                return Ok(());
            };
            if *class == MathClass::Inner || family != *right_family {
                return Ok(());
            }
            let right = *right;
            current.text_character = true;
            let Some(glyph) = self.math_fetch(nucleus, style)? else {
                return Ok(());
            };
            let Some((instruction, kern)) = self.source_font_reconstitution_pair(
                glyph.font,
                u16::from(character),
                u16::from(right),
                budget,
                origin,
                "source math ligature program work budget exceeded",
            )?
            else {
                return Ok(());
            };
            if instruction.op >= 128 {
                pending.push_front(WorkNode {
                    node: MathNode::Kern {
                        width: kern,
                        mu: false,
                        origin,
                    },
                    text_character: false,
                    implicit_kern: true,
                    components: None,
                });
                return Ok(());
            }
            self.math_work(budget, origin)?;
            let replacement = instruction.remainder;
            match instruction.op {
                1 | 5 => {
                    self.math_component_root(current, components, budget, origin)?;
                    if let MathNode::Noad {
                        nucleus: MathField::Character { character, .. },
                        ..
                    } = &mut current.node
                    {
                        *character = replacement;
                    }
                }
                2 | 6 => {
                    self.math_component_root(
                        pending.front_mut().expect("ligature right noad"),
                        components,
                        budget,
                        origin,
                    )?;
                    if let Some(WorkNode {
                        node:
                            MathNode::Noad {
                                nucleus: MathField::Character { character, .. },
                                ..
                            },
                        ..
                    }) = pending.front_mut()
                    {
                        *character = replacement;
                    }
                }
                3 | 7 | 11 => {
                    if pending.len() >= MAX_NODES {
                        return Err(self
                            .source_map
                            .error(origin, "source math ligature node limit exceeded"));
                    }
                    pending.push_front(WorkNode {
                        node: MathNode::Noad {
                            class: MathClass::Ord,
                            limits: MathLimits::Normal,
                            nucleus: MathField::Character {
                                family,
                                character: replacement,
                                origin,
                            },
                            superscript: MathField::Empty,
                            subscript: MathField::Empty,
                            origin,
                        },
                        text_character: instruction.op == 11,
                        implicit_kern: false,
                        components: Some(MathComponentRoot::Empty),
                    });
                }
                _ => {
                    let mut next = pending.pop_front().expect("ligature right noad exists");
                    let left = self.math_component_root(current, components, budget, origin)?;
                    let right = self.math_component_root(&mut next, components, budget, origin)?;
                    current.components = Some(match (left, right) {
                        (MathComponentRoot::Empty, right) => right,
                        (left, MathComponentRoot::Empty) => left,
                        (left, right) => self.math_component_push(
                            MathComponent::Join(left, right),
                            components,
                            budget,
                            origin,
                        )?,
                    });
                    if let MathNode::Noad {
                        superscript: next_sup,
                        subscript: next_sub,
                        ..
                    } = next.node
                        && let MathNode::Noad {
                            nucleus: MathField::Character { character, .. },
                            superscript,
                            subscript,
                            ..
                        } = &mut current.node
                    {
                        *character = replacement;
                        *superscript = next_sup;
                        *subscript = next_sub;
                    }
                }
            }
            if instruction.op > 3 {
                return Ok(());
            }
            current.text_character = false;
        }
    }

    fn math_clean_box(
        &mut self,
        mut field: MathField,
        style: MathStyle,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<TexBox, CompileError> {
        // A single ordinary character has no neighbor for ligatures, spacing
        // or class changes. Its terminal italic kern affects only the width.
        let character = match &mut field {
            single @ MathField::Character { .. } => Some(single),
            MathField::List(list) => match list.as_mut_slice() {
                [
                    MathNode::Noad {
                        class: MathClass::Ord,
                        nucleus: single @ MathField::Character { .. },
                        superscript: MathField::Empty,
                        subscript: MathField::Empty,
                        ..
                    },
                ] => Some(single),
                _ => None,
            },
            _ => None,
        };
        if depth < MAX_DEPTH
            && style.0 <= 7
            && let Some(character) = character
        {
            self.math_work(budget, origin)?;
            let Some(glyph) = self.math_fetch(character, style)? else {
                return self.math_pack(Vec::new(), BoxKind::Horizontal, origin);
            };
            return self.pack_math_character(glyph, origin);
        }
        let nodes = match field {
            // WEB clean_box jumps directly to `found` for sub_box. The
            // completed field already owns its font/style choices and box
            // geometry; converting its contents as math would lose both.
            MathField::Box { value, shift } => vec![BoxNode::Box {
                value,
                shift,
                origin,
            }],
            field => {
                let list = match field {
                    MathField::Empty => Vec::new(),
                    MathField::List(list) => list,
                    character @ MathField::Character { .. } => vec![MathNode::Noad {
                        class: MathClass::Ord,
                        limits: MathLimits::Normal,
                        nucleus: character,
                        superscript: MathField::Empty,
                        subscript: MathField::Empty,
                        origin,
                    }],
                    MathField::Box { .. } => unreachable!("boxed field handled above"),
                };
                self.convert_math_list(list, style, false, origin, depth + 1, budget)?
            }
        };
        let mut packed = if let [
            BoxNode::Box {
                value, shift: 0, ..
            },
        ] = nodes.as_slice()
        {
            (**value).clone()
        } else {
            self.math_pack(nodes, BoxKind::Horizontal, origin)?
        };
        // Retain the packed width including italic correction; discard only
        // the redundant terminal kern, exactly as clean_box does.
        if matches!(
            packed.nodes.as_ref(),
            [BoxNode::Glyph(_), BoxNode::Kern { .. }]
        ) {
            packed.nodes = Rc::from(vec![packed.nodes[0].clone()]);
        }
        Ok(packed)
    }

    #[allow(clippy::too_many_arguments)]
    fn math_script(
        &mut self,
        nucleus: &[BoxNode],
        superscript: MathField,
        subscript: MathField,
        delta: i64,
        style: MathStyle,
        origin: Origin,
        depth: usize,
        budget: &mut usize,
    ) -> Result<BoxNode, CompileError> {
        let (mut up, mut down) = if matches!(nucleus.first(), Some(BoxNode::Glyph(_))) {
            (0, 0)
        } else {
            let (height, depth) = self.math_extents(nucleus, origin)?;
            let subsidiary = if style.0 < 4 {
                MathStyle::SCRIPT
            } else {
                MathStyle::SCRIPT_SCRIPT
            };
            (
                height - self.math_parameter(2, subsidiary, 18),
                depth + self.math_parameter(2, subsidiary, 19),
            )
        };
        let script_space = self.measurement_value(RegisterKind::Dimen, 42008).width;
        let x_height = self.math_parameter(2, style, 5);
        let (script, shift) = if superscript.empty() {
            let mut sub =
                self.math_clean_box(subscript, style.subscript(), origin, depth, budget)?;
            sub.width = self.math_dimension(sub.width + script_space, origin)?;
            down = down
                .max(self.math_parameter(2, style, 16))
                .max(sub.height - (x_height * 4).abs() / 5);
            (sub, down)
        } else {
            let mut sup =
                self.math_clean_box(superscript, style.superscript(), origin, depth, budget)?;
            sup.width = self.math_dimension(sup.width + script_space, origin)?;
            let sup_parameter = if style.0 % 2 == 1 {
                15
            } else if style.0 < 2 {
                13
            } else {
                14
            };
            up = up
                .max(self.math_parameter(2, style, sup_parameter))
                .max(sup.depth + x_height.abs() / 4);
            if subscript.empty() {
                (sup, -up)
            } else {
                let mut sub =
                    self.math_clean_box(subscript, style.subscript(), origin, depth, budget)?;
                sub.width = self.math_dimension(sub.width + script_space, origin)?;
                down = down.max(self.math_parameter(2, style, 17));
                let clearance =
                    4 * self.math_parameter(3, style, 8) - ((up - sup.depth) - (sub.height - down));
                if clearance > 0 {
                    down += clearance;
                    let correction = (x_height * 4).abs() / 5 - (up - sup.depth);
                    if correction > 0 {
                        up += correction;
                        down -= correction;
                    }
                }
                let gap = self.math_dimension((up - sup.depth) - (sub.height - down), origin)?;
                let packed = self.math_pack(
                    vec![
                        BoxNode::Box {
                            value: Rc::new(sup),
                            shift: delta,
                            origin,
                        },
                        BoxNode::Kern {
                            width: gap,
                            kind: KernKind::Normal,
                            origin,
                        },
                        BoxNode::Box {
                            value: Rc::new(sub),
                            shift: 0,
                            origin,
                        },
                    ],
                    BoxKind::Vertical,
                    origin,
                )?;
                (packed, down)
            }
        };
        let shift = self.math_dimension(shift, origin)?;
        Ok(BoxNode::Box {
            value: Rc::new(script),
            shift,
            origin,
        })
    }
}
