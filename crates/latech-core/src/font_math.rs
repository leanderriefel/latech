//! Borrowed OpenType MATH data in font design units.

use std::{collections::BTreeMap, fmt};

use crate::font::u16_at;

const VALUE_SIZE: usize = 4;
const CONSTANTS_SIZE: usize =
    8 + VALUE_SIZE * (MathConstant::RadicalKernAfterDegree as usize + 1) + 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathTableError(&'static str);

impl MathTableError {
    pub(crate) fn new(reason: &'static str) -> Self {
        Self(reason)
    }
}

impl fmt::Display for MathTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid OpenType MATH table: {}", self.0)
    }
}

impl std::error::Error for MathTableError {}

type MathResult<T> = Result<T, MathTableError>;

/// Font-specific measurements for mathematical layout.
#[derive(Debug, Clone, Copy)]
pub struct MathTable<'a>(Table<'a>);

impl<'a> MathTable<'a> {
    pub(super) fn validate(data: &[u8], glyph_count: u16) -> MathResult<bool> {
        let table = Table { data, start: 0 };
        table.bytes(0, 4)?;
        if table.word(0)? != 1 {
            return Ok(false);
        }

        let mut validator = Validator {
            glyph_count,
            ascending: Vec::new(),
            tables: BTreeMap::new(),
        };
        validator.claim(table, 10, TableKind::Header)?;
        validator.claim(
            table.required_child(4)?,
            CONSTANTS_SIZE,
            TableKind::Constants,
        )?;
        validator.glyph_info(table.required_child(6)?)?;
        validator.variants(table.required_child(8)?)?;
        Ok(true)
    }

    pub(super) fn from_validated(data: &'a [u8]) -> Self {
        Self(Table { data, start: 0 })
    }

    pub fn constants(self) -> MathConstants<'a> {
        let table = self.0.required_child(4).expect("validated MATH constants");
        MathConstants(
            table
                .bytes(0, CONSTANTS_SIZE)
                .expect("validated MATH constants"),
        )
    }

    pub fn glyph_info(self) -> MathGlyphInfo<'a> {
        MathGlyphInfo(self.0.required_child(6).expect("validated MATH glyph info"))
    }

    pub fn variants(self) -> MathVariants<'a> {
        MathVariants(self.0.required_child(8).expect("validated MATH variants"))
    }
}

/// MathConstants values stored in MathValueRecords, in OpenType table order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MathConstant {
    MathLeading,
    AxisHeight,
    AccentBaseHeight,
    FlattenedAccentBaseHeight,
    SubscriptShiftDown,
    SubscriptTopMax,
    SubscriptBaselineDropMin,
    SuperscriptShiftUp,
    SuperscriptShiftUpCramped,
    SuperscriptBottomMin,
    SuperscriptBaselineDropMax,
    SubSuperscriptGapMin,
    SuperscriptBottomMaxWithSubscript,
    SpaceAfterScript,
    UpperLimitGapMin,
    UpperLimitBaselineRiseMin,
    LowerLimitGapMin,
    LowerLimitBaselineDropMin,
    StackTopShiftUp,
    StackTopDisplayStyleShiftUp,
    StackBottomShiftDown,
    StackBottomDisplayStyleShiftDown,
    StackGapMin,
    StackDisplayStyleGapMin,
    StretchStackTopShiftUp,
    StretchStackBottomShiftDown,
    StretchStackGapAboveMin,
    StretchStackGapBelowMin,
    FractionNumeratorShiftUp,
    FractionNumeratorDisplayStyleShiftUp,
    FractionDenominatorShiftDown,
    FractionDenominatorDisplayStyleShiftDown,
    FractionNumeratorGapMin,
    FractionNumDisplayStyleGapMin,
    FractionRuleThickness,
    FractionDenominatorGapMin,
    FractionDenomDisplayStyleGapMin,
    SkewedFractionHorizontalGap,
    SkewedFractionVerticalGap,
    OverbarVerticalGap,
    OverbarRuleThickness,
    OverbarExtraAscender,
    UnderbarVerticalGap,
    UnderbarRuleThickness,
    UnderbarExtraDescender,
    RadicalVerticalGap,
    RadicalDisplayStyleVerticalGap,
    RadicalRuleThickness,
    RadicalExtraAscender,
    RadicalKernBeforeDegree,
    RadicalKernAfterDegree,
}

#[derive(Debug, Clone, Copy)]
pub struct MathConstants<'a>(&'a [u8]);

impl MathConstants<'_> {
    pub fn script_percent_scale_down(self) -> i16 {
        word(self.0, 0) as i16
    }

    pub fn script_script_percent_scale_down(self) -> i16 {
        word(self.0, 2) as i16
    }

    pub fn delimited_sub_formula_min_height(self) -> u16 {
        word(self.0, 4)
    }

    pub fn display_operator_min_height(self) -> u16 {
        word(self.0, 6)
    }

    pub fn get(self, constant: MathConstant) -> i16 {
        word(self.0, 8 + VALUE_SIZE * constant as usize) as i16
    }

    pub fn radical_degree_bottom_raise_percent(self) -> i16 {
        word(self.0, CONSTANTS_SIZE - 2) as i16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MathKernCorner {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

#[derive(Debug, Clone, Copy)]
pub struct MathGlyphInfo<'a>(Table<'a>);

impl<'a> MathGlyphInfo<'a> {
    pub fn italic_correction(self, glyph_id: u16) -> Option<i16> {
        let (_, record) = self.record::<VALUE_SIZE>(0, glyph_id)?;
        Some(word(record, 0) as i16)
    }

    pub fn top_accent_attachment(self, glyph_id: u16) -> Option<i16> {
        let (_, record) = self.record::<VALUE_SIZE>(2, glyph_id)?;
        Some(word(record, 0) as i16)
    }

    pub fn is_extended_shape(self, glyph_id: u16) -> bool {
        self.0
            .child(4)
            .expect("validated MATH extended shapes")
            .is_some_and(|table| {
                Coverage::read(table)
                    .expect("validated coverage")
                    .index(glyph_id)
                    .is_some()
            })
    }

    pub fn kern(self, glyph_id: u16, corner: MathKernCorner) -> Option<MathKern<'a>> {
        let (table, record) = self.record::<8>(6, glyph_id)?;
        let kern = table
            .at_offset(word(record, 2 * corner as usize))
            .expect("validated MATH kern offset")?;
        Some(MathKern::read(kern).expect("validated MATH kern values"))
    }

    fn record<const N: usize>(
        self,
        field: usize,
        glyph_id: u16,
    ) -> Option<(Table<'a>, &'a [u8; N])> {
        let table = self.0.child(field).expect("validated MATH glyph info")?;
        let coverage = table.child(0).expect("validated MATH glyph coverage")?;
        let index = Coverage::read(coverage)
            .expect("validated coverage")
            .index(glyph_id)?;
        let record = &table
            .records::<N>(4 + index * N, 1)
            .expect("validated MATH glyph record")[0];
        Some((table, record))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MathKern<'a> {
    heights: &'a [[u8; VALUE_SIZE]],
    values: &'a [[u8; VALUE_SIZE]],
}

impl<'a> MathKern<'a> {
    fn read(table: Table<'a>) -> MathResult<Self> {
        let count = usize::from(table.word(0)?);
        Ok(Self {
            heights: table.records(2, count)?,
            values: table.records(2 + count * VALUE_SIZE, count + 1)?,
        })
    }

    /// The height is relative to the glyph baseline and positive above it.
    pub fn at_height(self, height_in_font_units: i32) -> i16 {
        let index = self
            .heights
            .partition_point(|record| i32::from(word(record, 0) as i16) <= height_in_font_units);
        word(&self.values[index], 0) as i16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathDirection {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy)]
pub struct MathVariants<'a>(Table<'a>);

impl<'a> MathVariants<'a> {
    pub fn min_connector_overlap(self) -> u16 {
        self.0.word(0).expect("validated MATH connector overlap")
    }

    pub fn construction(
        self,
        glyph_id: u16,
        direction: MathDirection,
    ) -> Option<MathGlyphConstruction<'a>> {
        let (coverage, records) = self
            .axis(direction)
            .expect("validated MATH variant records");
        let index = Coverage::read(coverage?)
            .expect("validated coverage")
            .index(glyph_id)?;
        let table = self
            .0
            .at_offset(word(&records[index], 0))
            .expect("validated MATH construction offset")
            .expect("covered glyph has a construction");
        Some(MathGlyphConstruction::read(table).expect("validated MATH construction"))
    }

    fn axis(self, direction: MathDirection) -> MathResult<(Option<Table<'a>>, &'a [[u8; 2]])> {
        let vertical_count = usize::from(self.0.word(6)?);
        let (coverage, start, count) = match direction {
            MathDirection::Vertical => (2, 10, vertical_count),
            MathDirection::Horizontal => (4, 10 + 2 * vertical_count, usize::from(self.0.word(8)?)),
        };
        Ok((self.0.child(coverage)?, self.0.records(start, count)?))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MathGlyphConstruction<'a> {
    table: Table<'a>,
    variants: &'a [[u8; 4]],
}

impl<'a> MathGlyphConstruction<'a> {
    fn read(table: Table<'a>) -> MathResult<Self> {
        Ok(Self {
            table,
            variants: table.records(4, usize::from(table.word(2)?))?,
        })
    }

    /// Preserves the order in the font.
    pub fn variants(self) -> impl ExactSizeIterator<Item = MathGlyphVariant> + 'a {
        self.variants.iter().map(|record| MathGlyphVariant {
            glyph_id: word(record, 0),
            advance: word(record, 2),
        })
    }

    pub fn assembly(self) -> Option<MathGlyphAssembly<'a>> {
        let table = self
            .table
            .child(0)
            .expect("validated MATH assembly offset")?;
        Some(MathGlyphAssembly::read(table).expect("validated MATH assembly"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathGlyphVariant {
    pub glyph_id: u16,
    /// Advance in the direction of growth.
    pub advance: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct MathGlyphAssembly<'a> {
    italic_correction: i16,
    parts: &'a [[u8; 10]],
}

impl<'a> MathGlyphAssembly<'a> {
    fn read(table: Table<'a>) -> MathResult<Self> {
        Ok(Self {
            italic_correction: table.word(0)? as i16,
            parts: table.records(6, usize::from(table.word(4)?))?,
        })
    }

    pub fn italic_correction(self) -> i16 {
        self.italic_correction
    }

    /// In paint order, bottom to top for vertical and left to right for horizontal.
    pub fn parts(self) -> impl ExactSizeIterator<Item = MathGlyphPart> + 'a {
        self.parts.iter().map(|record| MathGlyphPart {
            glyph_id: word(record, 0),
            start_connector_length: word(record, 2),
            end_connector_length: word(record, 4),
            full_advance: word(record, 6),
            is_extender: word(record, 8) & 1 != 0,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MathGlyphPart {
    pub glyph_id: u16,
    pub start_connector_length: u16,
    pub end_connector_length: u16,
    pub full_advance: u16,
    pub is_extender: bool,
}

#[derive(Debug, Clone, Copy)]
struct Table<'a> {
    data: &'a [u8],
    start: usize,
}

impl<'a> Table<'a> {
    fn bytes(self, offset: usize, length: usize) -> MathResult<&'a [u8]> {
        let end = offset
            .checked_add(length)
            .ok_or(MathTableError("subtable range overflow"))?;
        self.data[self.start..]
            .get(offset..end)
            .ok_or(MathTableError("truncated subtable"))
    }

    fn word(self, offset: usize) -> MathResult<u16> {
        u16_at(&self.data[self.start..], offset).ok_or(MathTableError("truncated subtable"))
    }

    fn records<const N: usize>(self, offset: usize, count: usize) -> MathResult<&'a [[u8; N]]> {
        let length = count
            .checked_mul(N)
            .ok_or(MathTableError("record array length overflow"))?;
        Ok(self.bytes(offset, length)?.as_chunks::<N>().0)
    }

    fn at_offset(self, relative: u16) -> MathResult<Option<Self>> {
        if relative == 0 {
            return Ok(None);
        }
        let start = self
            .start
            .checked_add(usize::from(relative))
            .filter(|&start| start < self.data.len())
            .ok_or(MathTableError("offset outside table"))?;
        Ok(Some(Self { start, ..self }))
    }

    fn child(self, offset_field: usize) -> MathResult<Option<Self>> {
        self.at_offset(self.word(offset_field)?)
    }

    fn required_child(self, offset_field: usize) -> MathResult<Self> {
        self.child(offset_field)?
            .ok_or(MathTableError("missing required subtable"))
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

enum Coverage<'a> {
    Glyphs(&'a [[u8; 2]]),
    Ranges(&'a [[u8; 6]]),
}

impl<'a> Coverage<'a> {
    fn read(table: Table<'a>) -> MathResult<Self> {
        let count = usize::from(table.word(2)?);
        match table.word(0)? {
            1 => Ok(Self::Glyphs(table.records(4, count)?)),
            2 => Ok(Self::Ranges(table.records(4, count)?)),
            _ => Err(MathTableError("unsupported coverage format")),
        }
    }

    fn index(self, glyph_id: u16) -> Option<usize> {
        match self {
            Self::Glyphs(records) => records
                .binary_search_by_key(&glyph_id, |record| word(record, 0))
                .ok(),
            Self::Ranges(records) => {
                let index = records.partition_point(|record| word(record, 2) < glyph_id);
                let record = records.get(index)?;
                let within = glyph_id.checked_sub(word(record, 0))?;
                Some(usize::from(word(record, 4)) + usize::from(within))
            }
        }
    }

    fn size(&self) -> usize {
        4 + match self {
            Self::Glyphs(records) => 2 * records.len(),
            Self::Ranges(records) => 6 * records.len(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableKind {
    Header,
    Constants,
    GlyphInfo,
    GlyphValues,
    KernInfo,
    Kern,
    Coverage,
    Variants,
    Construction,
    Assembly,
}

#[derive(Clone, Copy)]
struct ClaimedTable {
    end: usize,
    kind: TableKind,
}

struct Validator {
    glyph_count: u16,
    /// Claimed tables by start. Those that would not extend the ascending list
    /// go to the map, and none overlap.
    ascending: Vec<(usize, ClaimedTable)>,
    tables: BTreeMap<usize, ClaimedTable>,
}

impl Validator {
    // Shared offsets are legal. Claim each distinct table once to avoid
    // repeatedly walking shared arrays or interpreting overlapping records.
    fn claim(&mut self, table: Table<'_>, length: usize, kind: TableKind) -> MathResult<bool> {
        table.bytes(0, length)?;
        let start = table.start;
        let end = start + length;
        // Fonts mostly store tables in the order in which this visits them.
        let last = self.ascending.last();
        if self.tables.is_empty() && last.is_none_or(|last| last.1.end <= start) {
            self.ascending.push((start, ClaimedTable { end, kind }));
            return Ok(true);
        }
        let after = self.ascending.partition_point(|table| table.0 <= start);
        let before = after.checked_sub(1).map(|index| self.ascending[index]);
        let other = self.tables.range(..=start).next_back();
        for (previous, other) in before
            .into_iter()
            .chain(other.map(|(&at, &table)| (at, table)))
        {
            if other.end > start {
                if previous == start && other.kind == kind && other.end == end {
                    return Ok(false);
                }
                return Err(MathTableError("overlapping subtables"));
            }
        }
        if self.ascending.get(after).is_some_and(|next| next.0 < end)
            || self.tables.range(start..end).next().is_some()
        {
            return Err(MathTableError("overlapping subtables"));
        }
        if after == self.ascending.len() {
            self.ascending.push((start, ClaimedTable { end, kind }));
        } else {
            self.tables.insert(start, ClaimedTable { end, kind });
        }
        Ok(true)
    }

    fn glyph(&self, glyph_id: u16) -> MathResult<()> {
        if glyph_id >= self.glyph_count {
            return Err(MathTableError("glyph identifier outside font"));
        }
        Ok(())
    }

    fn coverage(&mut self, table: Table<'_>) -> MathResult<usize> {
        let coverage = Coverage::read(table)?;
        let unique = self.claim(table, coverage.size(), TableKind::Coverage)?;
        match coverage {
            Coverage::Glyphs(records) => {
                if unique {
                    let mut last = None;
                    for record in records {
                        let glyph_id = word(record, 0);
                        self.glyph(glyph_id)?;
                        if last.is_some_and(|last| last >= glyph_id) {
                            return Err(MathTableError("unsorted coverage glyphs"));
                        }
                        last = Some(glyph_id);
                    }
                }
                Ok(records.len())
            }
            Coverage::Ranges(records) => {
                if !unique {
                    return Ok(records.last().map_or(0, |record| {
                        usize::from(word(record, 4))
                            + usize::from(word(record, 2) - word(record, 0))
                            + 1
                    }));
                }
                let mut last = None;
                let mut index = 0;
                for record in records {
                    let start = word(record, 0);
                    let end = word(record, 2);
                    self.glyph(end)?;
                    if start > end
                        || last.is_some_and(|last| last >= start)
                        || usize::from(word(record, 4)) != index
                    {
                        return Err(MathTableError("invalid coverage range"));
                    }
                    last = Some(end);
                    index += usize::from(end - start) + 1;
                }
                Ok(index)
            }
        }
    }

    fn coverage_count(&mut self, table: Option<Table<'_>>, count: usize) -> MathResult<()> {
        let covered = table
            .map(|table| self.coverage(table))
            .transpose()?
            .unwrap_or(0);
        if covered != count {
            return Err(MathTableError("coverage count differs from record count"));
        }
        Ok(())
    }

    fn glyph_info(&mut self, table: Table<'_>) -> MathResult<()> {
        self.claim(table, 8, TableKind::GlyphInfo)?;
        for field in [0, 2] {
            if let Some(values) = table.child(field)? {
                let count = usize::from(values.word(2)?);
                if self.claim(values, 4 + VALUE_SIZE * count, TableKind::GlyphValues)? {
                    self.coverage_count(values.child(0)?, count)?;
                }
            }
        }
        if let Some(extended) = table.child(4)? {
            self.coverage(extended)?;
        }
        if let Some(kerns) = table.child(6)? {
            let count = usize::from(kerns.word(2)?);
            self.claim(kerns, 4 + 8 * count, TableKind::KernInfo)?;
            self.coverage_count(kerns.child(0)?, count)?;
            for record in kerns.records::<8>(4, count)? {
                for field in [0, 2, 4, 6] {
                    if let Some(kern) = kerns.at_offset(word(record, field))? {
                        self.kern(kern)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn kern(&mut self, table: Table<'_>) -> MathResult<()> {
        let kern = MathKern::read(table)?;
        if self.claim(
            table,
            2 + VALUE_SIZE * (kern.heights.len() + kern.values.len()),
            TableKind::Kern,
        )? && kern
            .heights
            .windows(2)
            .any(|pair| word(&pair[0], 0) as i16 > word(&pair[1], 0) as i16)
        {
            return Err(MathTableError("unsorted kern correction heights"));
        }
        Ok(())
    }

    fn variants(&mut self, table: Table<'_>) -> MathResult<()> {
        let count = usize::from(table.word(6)?) + usize::from(table.word(8)?);
        self.claim(table, 10 + 2 * count, TableKind::Variants)?;
        for direction in [MathDirection::Vertical, MathDirection::Horizontal] {
            let (coverage, records) = MathVariants(table).axis(direction)?;
            self.coverage_count(coverage, records.len())?;
            for record in records {
                let construction = table
                    .at_offset(word(record, 0))?
                    .ok_or(MathTableError("missing glyph construction"))?;
                self.construction(construction)?;
            }
        }
        Ok(())
    }

    fn construction(&mut self, table: Table<'_>) -> MathResult<()> {
        let construction = MathGlyphConstruction::read(table)?;
        if self.claim(
            table,
            4 + 4 * construction.variants.len(),
            TableKind::Construction,
        )? {
            for variant in construction.variants() {
                self.glyph(variant.glyph_id)?;
            }
            if let Some(assembly) = table.child(0)? {
                let parts = MathGlyphAssembly::read(assembly)?;
                if self.claim(assembly, 6 + 10 * parts.parts.len(), TableKind::Assembly)? {
                    for part in parts.parts() {
                        self.glyph(part.glyph_id)?;
                    }
                }
            }
        }
        Ok(())
    }
}
