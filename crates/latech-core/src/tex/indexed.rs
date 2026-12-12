//! Indexed quantities with integer arguments. TeX reads each index, including
//! any nested lookups, before using it. Pending lookups share the integer
//! depth limit without consuming a Rust call stack frame per register.
use super::boxes::Command as BoxCommand;
use super::characters::CodeTable;
use super::dimensions::{Command as DimensionCommand, RegisterKind};
use super::fonts::{Command as FontCommand, FontCode, FontReference, MathFontSize};
use super::{CompileError, MissingNumber, Origin, Primitive, TexEngine, TexToken, paragraph};

pub(super) const COUNT_INDEX: &str = "\\count register index";
pub(super) const MEASUREMENT_INDEX: &str = "measurement register index";
pub(super) const BOX_INDEX: &str = "box register index";

enum BoxDimension {
    Width,
    Height,
    Depth,
}

pub(super) enum FontMetric {
    Width,
    Height,
    Depth,
    ItalicCorrection,
}

enum FontQuery {
    Parameter(i64),
    Character(FontMetric),
    Code(FontCode),
    HyphenChar,
    SkewChar,
}

enum Query {
    Count,
    Measurement(RegisterKind),
    Box(BoxDimension),
    Shape(paragraph::ShapeQuery),
    Penalty(paragraph::PenaltyKind),
    Code(CodeTable),
    FontParameter,
    FontCharacter(u16, FontMetric),
    FontCode(u16, FontCode),
    MathFamily(MathFontSize, FontQuery, Origin),
}

enum Step {
    Value(i64),
    Index(Query, Origin),
}

impl Primitive {
    pub(super) fn measurement_register(self) -> Option<RegisterKind> {
        match self {
            Self::Dimension(DimensionCommand::Dimen) => Some(RegisterKind::Dimen),
            Self::Dimension(DimensionCommand::Skip) => Some(RegisterKind::Skip),
            Self::Dimension(DimensionCommand::Muskip) => Some(RegisterKind::Muskip),
            _ => None,
        }
    }
}

impl Query {
    fn missing_number(&self) -> MissingNumber {
        match self {
            Self::Shape(_)
            | Self::FontParameter
            | Self::FontCharacter(..)
            | Self::FontCode(..)
            | Self::MathFamily(..) => MissingNumber::Recover,
            _ => MissingNumber::Fatal,
        }
    }
}

impl TexEngine<'_> {
    fn integer_query(
        &mut self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<Option<Step>, CompileError> {
        let query = match primitive {
            Primitive::Count => Query::Count,
            Primitive::Catcode => Query::Code(CodeTable::Category),
            Primitive::Box(BoxCommand::Sfcode) => Query::Code(CodeTable::SpaceFactor),
            Primitive::Box(BoxCommand::Penalties(kind)) => Query::Penalty(kind),
            Primitive::Character(command) => {
                return Ok(command
                    .table()
                    .map(|table| Step::Index(Query::Code(CodeTable::Character(table)), origin)));
            }
            Primitive::Font(FontCommand::Code(kind)) => {
                return self.font_query(FontQuery::Code(kind), origin).map(Some);
            }
            Primitive::Font(FontCommand::Hyphenchar) => {
                return self.font_query(FontQuery::HyphenChar, origin).map(Some);
            }
            Primitive::Font(FontCommand::Skewchar) => {
                return self.font_query(FontQuery::SkewChar, origin).map(Some);
            }
            _ => return Ok(None),
        };
        Ok(Some(Step::Index(query, origin)))
    }

    fn dimension_query(
        &mut self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<Option<Step>, CompileError> {
        let query = match primitive {
            Primitive::Box(BoxCommand::Wd) => Query::Box(BoxDimension::Width),
            Primitive::Box(BoxCommand::Ht) => Query::Box(BoxDimension::Height),
            Primitive::Box(BoxCommand::Dp) => Query::Box(BoxDimension::Depth),
            Primitive::Box(BoxCommand::ParshapeQuery(query)) => Query::Shape(query),
            Primitive::Font(FontCommand::Fontdimen) => Query::FontParameter,
            Primitive::Font(command) => {
                let metric = match command {
                    FontCommand::Fontcharwd => FontMetric::Width,
                    FontCommand::Fontcharht => FontMetric::Height,
                    FontCommand::Fontchardp => FontMetric::Depth,
                    FontCommand::Fontcharic => FontMetric::ItalicCorrection,
                    _ => return Ok(None),
                };
                return self
                    .font_query(FontQuery::Character(metric), origin)
                    .map(Some);
            }
            _ => return Ok(None),
        };
        Ok(Some(Step::Index(query, origin)))
    }

    // A parameter reads its font after the index, a character metric before.
    // In either position the font can itself require a math family index.
    fn font_query(&mut self, query: FontQuery, origin: Origin) -> Result<Step, CompileError> {
        match self.read_font_reference(origin)? {
            FontReference::Id(id) => self.font_value(id, query, origin),
            FontReference::Family(size, family_origin) => Ok(Step::Index(
                Query::MathFamily(size, query, origin),
                family_origin,
            )),
        }
    }

    fn font_value(
        &mut self,
        id: u16,
        query: FontQuery,
        origin: Origin,
    ) -> Result<Step, CompileError> {
        Ok(match query {
            FontQuery::Character(metric) => Step::Index(Query::FontCharacter(id, metric), origin),
            FontQuery::Code(kind) => Step::Index(Query::FontCode(id, kind), origin),
            FontQuery::Parameter(number) => {
                Step::Value(self.font_parameter_value(id, number, origin)?)
            }
            FontQuery::HyphenChar => Step::Value(self.source_font_hyphen_char(id)),
            FontQuery::SkewChar => Step::Value(self.source_font_skew_char(id)),
        })
    }

    pub(super) fn indexed_integer(
        &mut self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<Option<i64>, CompileError> {
        self.integer_query(primitive, origin)?
            .map(|step| self.read_indexed_value(step))
            .transpose()
    }

    pub(super) fn indexed_dimension(
        &mut self,
        token: TexToken,
    ) -> Result<Option<i64>, CompileError> {
        let Some(primitive) = self.primitive_meaning(token.kind) else {
            return Ok(None);
        };
        self.dimension_query(primitive, token.origin)?
            .map(|step| self.read_indexed_value(step))
            .transpose()
    }

    fn read_indexed_value(&mut self, mut step: Step) -> Result<i64, CompileError> {
        loop {
            match step {
                Step::Value(value) => return Ok(value),
                Step::Index(query, origin) => {
                    let index = self.scan_integer(origin, query.missing_number())?;
                    step = self.indexed_value(query, index, origin)?;
                }
            }
        }
    }

    fn indexed_value(
        &mut self,
        query: Query,
        index: i64,
        origin: Origin,
    ) -> Result<Step, CompileError> {
        let value = match query {
            Query::Count => {
                let index = self.checked_register_index(index, origin, COUNT_INDEX)?;
                self.count_value(index)
            }
            Query::Measurement(kind) => {
                let index = self.checked_register_index(index, origin, MEASUREMENT_INDEX)?;
                let value = self.measurement_value(kind, index);
                self.measurement_as_integer(kind, value, origin)?
            }
            Query::Box(dimension) => {
                let index = self.checked_register_index(index, origin, BOX_INDEX)?;
                self.boxes
                    .registers
                    .get(&index)
                    .map_or(0, |value| match dimension {
                        BoxDimension::Width => value.width,
                        BoxDimension::Height => value.height,
                        BoxDimension::Depth => value.depth,
                    })
            }
            Query::Shape(query) => self.boxes.paragraphs.shape_dimension(query, index),
            Query::Penalty(kind) => self.boxes.paragraphs.penalty_query(kind, index),
            Query::Code(table) => {
                let character = self.character_table_index(table, index, origin)?;
                match table {
                    CodeTable::Category => self.catcode(character) as i64,
                    CodeTable::SpaceFactor => self.sfcode(character),
                    CodeTable::Character(table) => self.characters.value(table, character),
                }
            }
            Query::FontParameter => return self.font_query(FontQuery::Parameter(index), origin),
            Query::FontCode(id, kind) => self.font_code_value(id, kind, index, origin)?,
            Query::FontCharacter(id, metric) => {
                self.font_character_dimension(id, metric, index, origin)?
            }
            Query::MathFamily(size, query, font_origin) => {
                let family = self.checked_math_font_family(index, origin)?;
                let id = self.source_math_family_font(family, size);
                return self.font_value(id, query, font_origin);
            }
        };
        Ok(Step::Value(value))
    }

    fn integer_operand(
        &mut self,
        origin: Origin,
        missing_number: MissingNumber,
        token: TexToken,
        spelling: super::TexTokenKind,
    ) -> Result<Step, CompileError> {
        if !self.raw_noexpand
            && let Some(primitive) = self.primitive_meaning(token.kind)
        {
            if let Some(step) = self.integer_query(primitive, token.origin)? {
                return Ok(step);
            }
            if let Some(kind) = primitive.measurement_register() {
                return Ok(Step::Index(Query::Measurement(kind), token.origin));
            }
            if let Some(step) = self.dimension_query(primitive, token.origin)? {
                return Ok(step);
            }
        }
        self.read_integer_value(origin, missing_number, token, spelling)
            .map(Step::Value)
    }

    pub(super) fn scan_integer(
        &mut self,
        origin: Origin,
        missing_number: MissingNumber,
    ) -> Result<i64, CompileError> {
        let depth = self.number_depth;
        let result = self.scan_integer_inner(origin, missing_number);
        self.number_depth = depth;
        result
    }

    fn scan_integer_inner(
        &mut self,
        mut origin: Origin,
        mut missing_number: MissingNumber,
    ) -> Result<i64, CompileError> {
        let mut queries = Vec::new();
        'operand: loop {
            if self.number_depth >= super::MAX_EXPANSION_DEPTH {
                return Err(self
                    .source_map
                    .error(origin, "integer scanning depth exceeded"));
            }
            self.number_depth += 1;
            let (token, spelling, mut negative) = self.read_integer_signs(origin)?;
            let mut step = self.integer_operand(origin, missing_number, token, spelling)?;
            loop {
                let mut value = match step {
                    Step::Index(query, index_origin) => {
                        missing_number = query.missing_number();
                        queries.push((query, negative, origin));
                        origin = index_origin;
                        continue 'operand;
                    }
                    Step::Value(value) => value,
                };
                if negative {
                    value = value
                        .checked_neg()
                        .ok_or_else(|| self.source_map.error(origin, "integer too large"))?;
                }
                if i32::try_from(value).is_err() {
                    return Err(self
                        .source_map
                        .error(origin, "integer overflow (allowed magnitude is 2147483647)"));
                }
                self.number_depth -= 1;
                let Some((query, sign, outer)) = queries.pop() else {
                    return Ok(value);
                };
                step = self.indexed_value(query, value, origin)?;
                origin = outer;
                negative = sign;
            }
        }
    }
}
