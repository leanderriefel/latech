//! pdfTeX auto-expansion. The line breaker estimates a half-step residual.
//! Packing chooses the actual stepped font for each character before setting glue.
use crate::tex::{
    TexEngine,
    boxes::{BoxNode, FontGlyph, KernKind},
    fonts::FontExpansion,
    line_break::{Breakpoint, LineBreakError},
    parameters::PDF_ADJUST_SPACING,
};
use std::rc::Rc;

#[derive(Clone, Copy, Default)]
struct Capacity {
    stretch: i64,
    shrink: i64,
}

impl Capacity {
    fn add(&mut self, other: Self) {
        self.stretch += other.stretch;
        self.shrink += other.shrink;
    }

    fn subtract(self, other: Self) -> Self {
        Self {
            stretch: self.stretch - other.stretch,
            shrink: self.shrink - other.shrink,
        }
    }

    fn available(self, delta: i64) -> i64 {
        if delta > 0 { self.stretch } else { self.shrink }
    }
}

struct BreakCapacity {
    end: Capacity,
    next: Capacity,
}

#[derive(Default)]
pub(in crate::tex) struct Expansion {
    breaks: Vec<BreakCapacity>,
    limits: Option<FontExpansion>,
}

impl Expansion {
    pub(in crate::tex) fn adjust_shortfall(
        &self,
        previous: Option<usize>,
        index: usize,
        shortfall: i64,
    ) -> Result<i64, LineBreakError> {
        let Some(limits) = self.limits else {
            return Ok(shortfall);
        };
        let start = previous.map(|p| self.breaks[p].next).unwrap_or_default();
        let available = self.breaks[index].end.subtract(start).available(shortfall);
        if available <= 0 || shortfall == 0 {
            return Ok(shortfall);
        }
        let limit = if shortfall > 0 {
            limits.stretch
        } else {
            limits.shrink
        };
        let residual = if available as u64 > shortfall.unsigned_abs() {
            available / (limit / limits.step) / 2
        } else {
            shortfall
                .checked_abs()
                .ok_or(LineBreakError::ArithmeticOverflow("font expansion"))?
                - available
        };
        Ok(shortfall.signum() * residual)
    }
}

fn accept_font(
    current: &mut Option<FontExpansion>,
    font: FontExpansion,
) -> Result<(), LineBreakError> {
    let limits = current.get_or_insert(font);
    if limits.step != font.step {
        return Err(LineBreakError::InvalidInput(
            "using fonts with different step of expansion in one paragraph is not allowed",
        ));
    }
    for (limit, value) in [
        (&mut limits.stretch, font.stretch),
        (&mut limits.shrink, font.shrink),
    ] {
        if *limit != 0 && value != 0 && *limit != value {
            return Err(LineBreakError::InvalidInput(
                "using fonts with different limit of expansion in one paragraph is not allowed",
            ));
        }
        *limit = (*limit).max(value);
    }
    Ok(())
}

fn rounded(value: i64, divisor: i64) -> i64 {
    (value + value.signum() * (divisor / 2)) / divisor
}

fn scale(width: i64, expansion: i64) -> i64 {
    rounded(width * (1000 + expansion), 1000)
}

impl TexEngine<'_> {
    pub(in crate::tex) fn paragraph_expansion(
        &self,
        nodes: &[BoxNode],
        breaks: &[Breakpoint],
    ) -> Result<Expansion, LineBreakError> {
        let mut expansion = Expansion::default();
        if self.count_value(PDF_ADJUST_SPACING) <= 1 {
            return Ok(expansion);
        }
        expansion
            .breaks
            .try_reserve_exact(breaks.len())
            .map_err(|_| LineBreakError::AllocationFailed)?;
        let mut cursor = 0;
        let mut total = Capacity::default();
        let mut measure = |nodes: &[BoxNode]| {
            self.expansion_capacity(nodes, &mut |font| accept_font(&mut expansion.limits, font))
        };
        for point in breaks {
            total.add(measure(&nodes[cursor..point.at])?);
            // Glue, penalties and explicit kerns carry no font capacity. A
            // discretionary contributes different text on either side of a break.
            let (end, next) = if let Some(BoxNode::Discretionary {
                pre, post, replace, ..
            }) = nodes.get(point.at)
            {
                let mut end = total;
                end.add(measure(pre)?);
                total.add(measure(replace)?);
                (end, total.subtract(measure(post)?))
            } else {
                (total, total)
            };
            expansion.breaks.push(BreakCapacity { end, next });
            cursor = point.at + 1;
        }
        Ok(expansion)
    }

    fn expansion_capacity(
        &self,
        nodes: &[BoxNode],
        check: &mut impl FnMut(FontExpansion) -> Result<(), LineBreakError>,
    ) -> Result<Capacity, LineBreakError> {
        let mut capacity = Capacity::default();
        for (index, node) in nodes.iter().enumerate() {
            let (glyph, width, kern) = match node {
                BoxNode::Glyph(glyph) => (glyph, glyph.width, false),
                BoxNode::Kern {
                    kind: KernKind::Normal,
                    width,
                    ..
                } if index > 0 => {
                    let [BoxNode::Glyph(left), _, BoxNode::Glyph(right), ..] = &nodes[index - 1..]
                    else {
                        continue;
                    };
                    if left.font != right.font || right.expansion != 0 {
                        continue;
                    }
                    (left, *width, true)
                }
                BoxNode::Discretionary { replace, .. } => {
                    capacity.add(self.expansion_capacity(replace, check)?);
                    continue;
                }
                _ => continue,
            };
            let Some((font, factor)) = self.glyph_expansion(glyph)? else {
                continue;
            };
            check(font)?;
            if i32::try_from(width).is_err() {
                return Err(LineBreakError::ArithmeticOverflow("font expansion width"));
            }
            if width > 0 || kern {
                capacity.stretch += rounded((scale(width, font.stretch) - width) * factor, 1000);
                capacity.shrink += rounded((width - scale(width, -font.shrink)) * factor, 1000);
            }
        }
        Ok(capacity)
    }

    fn glyph_expansion(
        &self,
        glyph: &FontGlyph,
    ) -> Result<Option<(FontExpansion, i64)>, LineBreakError> {
        if glyph.expansion != 0 {
            return Ok(None);
        }
        let Some(font) = self.source_font_expansion(glyph.font) else {
            return Ok(None);
        };
        let code = u8::try_from(glyph.character)
            .map_err(|_| LineBreakError::InvalidInput("font expansion requires a TFM character"))?;
        Ok(Some((font, self.source_font_ef_code(glyph.font, code))))
    }

    pub(in crate::tex) fn expand_paragraph_line(
        &self,
        nodes: &mut [BoxNode],
        delta: i64,
    ) -> Result<i64, LineBreakError> {
        let available = self
            .expansion_capacity(nodes, &mut |_| Ok(()))?
            .available(delta);
        if available <= 0 {
            return Ok(0);
        }
        // pdfTeX's divide_scaled multiplies each remainder by ten in a signed word.
        if available >= i64::from(i32::MAX) / 10 {
            return Err(LineBreakError::ArithmeticOverflow(
                "font expansion divisor too large",
            ));
        }
        let ratio = rounded(delta * 1000, available).clamp(-1000, 1000);
        if ratio == 0 {
            return Ok(0);
        }
        self.substitute_fonts(nodes, ratio)
    }

    fn substitute_fonts(&self, nodes: &mut [BoxNode], ratio: i64) -> Result<i64, LineBreakError> {
        let mut change = 0;
        for node in nodes {
            match node {
                BoxNode::Glyph(glyph) => {
                    let Some((font, factor)) = self.glyph_expansion(glyph)? else {
                        continue;
                    };
                    let limit = if ratio > 0 { font.stretch } else { font.shrink };
                    let amount = rounded(ratio * factor * limit, 1_000_000);
                    let expansion = rounded(amount, font.step) * font.step;
                    if expansion != 0 {
                        if i32::try_from(glyph.width).is_err()
                            || i32::try_from(glyph.italic).is_err()
                        {
                            return Err(LineBreakError::ArithmeticOverflow(
                                "expanded glyph dimensions",
                            ));
                        }
                        let width = scale(glyph.width, expansion);
                        change += width - glyph.width;
                        glyph.width = width;
                        glyph.italic = scale(glyph.italic, expansion);
                        glyph.expansion = expansion as i16;
                    }
                }
                BoxNode::Discretionary {
                    pre, post, replace, ..
                } => {
                    self.substitute_fonts(Rc::make_mut(pre), ratio)?;
                    self.substitute_fonts(Rc::make_mut(post), ratio)?;
                    change += self.substitute_fonts(Rc::make_mut(replace), ratio)?;
                }
                // A normal kern participates in the estimate. At substitution
                // its left font is already expanded and its right font is not.
                _ => {}
            }
        }
        Ok(change)
    }
}
