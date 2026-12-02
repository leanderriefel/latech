use crate::{MathDirection, MathGlyphAssembly, MathGlyphPart, MathVariants};

#[derive(Clone, Copy)]
pub(super) struct StretchGlyph {
    pub glyph_id: u16,
    pub advance: f64,
}

pub(super) enum StretchPlan<'font> {
    Glyph(StretchGlyph),
    Assembly(Assembly<'font>),
}

pub(super) struct AssemblyLimit;

pub(super) fn required_design_units(target: f32, units_to_em: f64) -> Option<u32> {
    if !target.is_finite() || target < 0.0 {
        return None;
    }
    // A design-unit measurement that rounds to the stored em value covers it.
    let lower_edge = f64::midpoint(f64::from(target), f64::from(target.next_down()));
    let mut units = (lower_edge / units_to_em).ceil();
    if ((units * units_to_em) as f32) < target {
        units += 1.0;
    }
    (0.0..=f64::from(u32::MAX))
        .contains(&units)
        .then_some(units as u32)
}

pub(super) fn select(
    variants: MathVariants<'_>,
    direction: MathDirection,
    mut base: StretchGlyph,
    target: u32,
    budget: usize,
) -> Result<StretchPlan<'_>, AssemblyLimit> {
    let Some(construction) = variants.construction(base.glyph_id, direction) else {
        return Ok(StretchPlan::Glyph(base));
    };
    if let Some(record) = construction
        .variants()
        .find(|record| record.glyph_id == base.glyph_id)
    {
        base.advance = f64::from(record.advance);
    }
    if base.advance >= f64::from(target) {
        return Ok(StretchPlan::Glyph(base));
    }

    let mut largest = base;
    let mut sufficient: Option<StretchGlyph> = None;
    for record in construction.variants() {
        let candidate = StretchGlyph {
            glyph_id: record.glyph_id,
            advance: f64::from(record.advance),
        };
        if candidate.advance >= f64::from(target) {
            if sufficient.is_none_or(|current| candidate.advance < current.advance) {
                sufficient = Some(candidate);
            }
        } else if candidate.advance > largest.advance {
            largest = candidate;
        }
    }
    if let Some(glyph) = sufficient {
        return Ok(StretchPlan::Glyph(glyph));
    }
    if let Some(recipe) = construction.assembly()
        && let Some(assembly) =
            Assembly::plan(recipe, variants.min_connector_overlap(), target, budget)?
    {
        return Ok(StretchPlan::Assembly(assembly));
    }
    Ok(StretchPlan::Glyph(largest))
}

struct AssemblyExtent {
    count: u64,
    full_advance: u64,
    max_overlap: u64,
}

impl AssemblyExtent {
    fn minimum(&self) -> u64 {
        self.full_advance - self.max_overlap
    }

    fn maximum(&self, min_overlap: u16) -> u64 {
        self.full_advance - (self.count - 1) * u64::from(min_overlap)
    }
}

pub(super) struct Assembly<'font> {
    recipe: MathGlyphAssembly<'font>,
    copies: usize,
    count: usize,
    min_overlap: u16,
    overlap_fraction: f64,
    advance: f64,
}

impl<'font> Assembly<'font> {
    fn plan(
        recipe: MathGlyphAssembly<'font>,
        min_overlap: u16,
        target: u32,
        budget: usize,
    ) -> Result<Option<Self>, AssemblyLimit> {
        let target = u64::from(target);
        let zero =
            measure(recipe, min_overlap, 0).filter(|extent| extent.maximum(min_overlap) >= target);
        let (copies, extent) = if let Some(zero) = zero {
            (0, zero)
        } else {
            let Some(one) = measure(recipe, min_overlap, 1) else {
                return Ok(None);
            };
            let first_max = one.maximum(min_overlap);
            if first_max >= target {
                (1, one)
            } else {
                let Some(two) = measure(recipe, min_overlap, 2) else {
                    return Ok(None);
                };
                let growth = two.maximum(min_overlap) - first_max;
                if growth == 0 {
                    return Ok(None);
                }
                // Further copies add the same self-joins as the second copy.
                let copies = 1 + (target - first_max).div_ceil(growth);
                let extent = measure(recipe, min_overlap, copies).expect("same assembly joins");
                (copies, extent)
            }
        };
        let count = usize::try_from(extent.count).map_err(|_| AssemblyLimit)?;
        if count > budget {
            return Err(AssemblyLimit);
        }
        let max = extent.maximum(min_overlap);
        let min = extent.minimum();
        let advance = target.max(min);
        let overlap_fraction = if min == max {
            0.0
        } else {
            (max - advance) as f64 / (max - min) as f64
        };
        Ok(Some(Self {
            recipe,
            copies: usize::try_from(copies).map_err(|_| AssemblyLimit)?,
            count,
            min_overlap,
            overlap_fraction,
            advance: advance as f64,
        }))
    }

    pub(super) fn len(&self) -> usize {
        self.count
    }

    pub(super) fn advance(&self) -> f64 {
        self.advance
    }

    pub(super) fn glyphs(&self) -> impl Iterator<Item = (u16, f64)> + '_ {
        let mut previous: Option<MathGlyphPart> = None;
        let mut offset = 0.0;
        self.recipe
            .parts()
            .flat_map(|part| {
                std::iter::repeat_n(part, if part.is_extender { self.copies } else { 1 })
            })
            .map(move |part| {
                if let Some(before) = previous {
                    let cap = connector(before, part);
                    let overlap = f64::from(self.min_overlap)
                        + f64::from(cap - self.min_overlap) * self.overlap_fraction;
                    offset += f64::from(before.full_advance) - overlap;
                }
                previous = Some(part);
                (part.glyph_id, offset)
            })
    }
}

fn measure(recipe: MathGlyphAssembly<'_>, min_overlap: u16, copies: u64) -> Option<AssemblyExtent> {
    let mut extent = AssemblyExtent {
        count: 0,
        full_advance: 0,
        max_overlap: 0,
    };
    let mut previous = None;
    for part in recipe.parts() {
        let count = if part.is_extender { copies } else { 1 };
        if count == 0 {
            continue;
        }
        extent.count += count;
        extent.full_advance += count * u64::from(part.full_advance);
        if let Some(before) = previous {
            let cap = connector(before, part);
            if cap < min_overlap {
                return None;
            }
            extent.max_overlap += u64::from(cap);
        }
        if count > 1 {
            let cap = connector(part, part);
            if cap < min_overlap {
                return None;
            }
            extent.max_overlap += (count - 1) * u64::from(cap);
        }
        previous = Some(part);
    }
    (extent.count != 0).then_some(extent)
}

fn connector(before: MathGlyphPart, after: MathGlyphPart) -> u16 {
    before
        .end_connector_length
        .min(after.start_connector_length)
        .min(before.full_advance)
        .min(after.full_advance)
}
