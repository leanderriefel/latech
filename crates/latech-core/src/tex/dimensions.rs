//! TeX measurements, kept in integral scaled points throughout execution.
//!
//! Dimension and glue scanners share the category-aware lazy expansion stream;
//! units, expression intermediates, and register undo never pass through floats.

use super::parameters::{
    DEFAULT_MAG, MAG, PDF_H_ORIGIN, PDF_PAGE_HEIGHT, PDF_PAGE_WIDTH, PDF_V_ORIGIN,
};
use super::{
    CatCode, InputFrame, Key, Meaning, MissingNumber, Primitive, SavedKey, SavedValue, TexEngine,
    TexToken, TexTokenKind,
};
use crate::{CompileError, Origin};
use std::{collections::HashMap, num::NonZeroU32};

const UNITY: i64 = 65_536;
pub(super) const MAX_DIMENSION: i64 = 1_073_741_823;
/// pdfTeX's default page origin on either axis, one inch rounded to a scaled point.
pub const DEFAULT_PDF_ORIGIN_SP: i64 = 4_736_287;
const MAX_REGISTER: u16 = 32_767;
const MAX_SCANNER_DEPTH: usize = 32;

/// The validated TeX job magnification, in thousandths of the natural size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Magnification(u16);

impl Magnification {
    pub const NORMAL: Self = Self(DEFAULT_MAG as u16);

    fn from_count(value: i64) -> Option<Self> {
        (1..=32768).contains(&value).then_some(Self(value as u16))
    }

    pub const fn per_thousand(self) -> u16 {
        self.0
    }
}

struct DimensionCoefficient {
    integer: i64,
    fraction: i64,
}

impl DimensionCoefficient {
    fn scaled(self) -> i64 {
        self.integer * UNITY + self.fraction
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum RegisterKind {
    Dimen,
    Skip,
    Muskip,
}

impl RegisterKind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Dimen => "dimen",
            Self::Skip => "skip",
            Self::Muskip => "muskip",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Flex {
    pub(crate) amount: i64,
    /// Zero is finite; 1, 2, and 3 are fil, fill, and filll.
    pub(crate) order: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Glue {
    pub(crate) width: i64,
    pub(crate) stretch: Flex,
    pub(crate) shrink: Flex,
}

impl Glue {
    pub(super) fn encode_format(
        self,
        e: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        e.i64(self.width)?;
        for value in [self.stretch, self.shrink] {
            e.i64(value.amount)?;
            e.u8(value.order)?;
        }
        Ok(())
    }

    pub(super) fn decode_format(
        d: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        let width = decode_format_dimension(d)?;
        let mut values = [Flex::default(); 2];
        for value in &mut values {
            value.amount = decode_format_dimension(d)?;
            value.order = d.u8()?;
            if value.order > 3 || (value.amount == 0 && value.order != 0) {
                return d.fail("invalid glue order");
            }
        }
        Ok(Self {
            width,
            stretch: values[0],
            shrink: values[1],
        })
    }

    pub(super) fn scalar(width: i64) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

    fn is_zero(self) -> bool {
        self.width == 0 && self.stretch.amount == 0 && self.shrink.amount == 0
    }

    fn negated(self) -> Self {
        Self {
            width: -self.width,
            stretch: Flex {
                amount: -self.stretch.amount,
                ..self.stretch
            },
            shrink: Flex {
                amount: -self.shrink.amount,
                ..self.shrink
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GlueId(NonZeroU32);

impl GlueId {
    const ZERO: Self = Self(NonZeroU32::MIN);
}

#[derive(Clone, Copy)]
struct RegisterGlue {
    glue: Glue,
    id: GlueId,
}

impl PartialEq for RegisterGlue {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

#[derive(Clone, Copy)]
struct ScannedMeasurement {
    glue: Glue,
    id: Option<GlueId>,
}

impl ScannedMeasurement {
    fn fresh(glue: Glue) -> Self {
        Self { glue, id: None }
    }

    fn negated(self) -> Self {
        Self::fresh(self.glue.negated())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum RegisterValue {
    Dimen(Option<i64>),
    Skip(Option<RegisterGlue>),
    Muskip(Option<RegisterGlue>),
}

impl RegisterValue {
    fn kind(self) -> RegisterKind {
        match self {
            Self::Dimen(_) => RegisterKind::Dimen,
            Self::Skip(_) => RegisterKind::Skip,
            Self::Muskip(_) => RegisterKind::Muskip,
        }
    }
}

pub(super) struct SavedMeasurement {
    index: u16,
    value: RegisterValue,
}

impl SavedMeasurement {
    pub(super) fn key(&self) -> SavedKey {
        SavedKey::Measurement(self.value.kind(), self.index)
    }

    pub(super) fn restore(self, state: &mut State) {
        state.store_register(self.index, self.value);
    }
}

pub(super) struct State {
    dimen: HashMap<u16, i64>,
    skip: HashMap<u16, RegisterGlue>,
    muskip: HashMap<u16, RegisterGlue>,
    last_glue_id: NonZeroU32,
    next: [u16; 3],
    scanner_depth: usize,
    frozen_magnification: Option<Magnification>,
    pub(super) em: i64,
    pub(super) ex: i64,
    pub(super) ex_known: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            dimen: HashMap::from([(40012, 0), (40013, MAX_DIMENSION)]),
            skip: HashMap::from([
                (
                    40010,
                    RegisterGlue {
                        glue: Glue::scalar(12 * UNITY),
                        id: GlueId(NonZeroU32::new(2).unwrap()),
                    },
                ),
                (
                    40011,
                    RegisterGlue {
                        glue: Glue::scalar(UNITY),
                        id: GlueId(NonZeroU32::new(3).unwrap()),
                    },
                ),
            ]),
            muskip: HashMap::new(),
            last_glue_id: NonZeroU32::new(3).unwrap(),
            next: [10; 3],
            scanner_depth: 0,
            frozen_magnification: None,
            em: 655_361,
            // CMR10's TFM x-height; replaced by the active font's metrics.
            ex: 282_168,
            ex_known: true,
        }
    }
}

impl State {
    fn saved_register(&self, kind: RegisterKind, index: u16) -> RegisterValue {
        match kind {
            RegisterKind::Dimen => RegisterValue::Dimen(match index {
                // The native renderer distinguishes absent page settings from assignments.
                PDF_PAGE_WIDTH | PDF_PAGE_HEIGHT | PDF_H_ORIGIN | PDF_V_ORIGIN => {
                    self.assigned_dimension(index)
                }
                _ => Some(self.dimension(index)),
            }),
            RegisterKind::Skip => RegisterValue::Skip(self.skip.get(&index).copied()),
            RegisterKind::Muskip => RegisterValue::Muskip(self.muskip.get(&index).copied()),
        }
    }

    fn scanned_register(&self, kind: RegisterKind, index: u16) -> ScannedMeasurement {
        let table = match kind {
            RegisterKind::Dimen => {
                return ScannedMeasurement::fresh(Glue::scalar(self.dimension(index)));
            }
            RegisterKind::Skip => &self.skip,
            RegisterKind::Muskip => &self.muskip,
        };
        match table.get(&index) {
            Some(value) => ScannedMeasurement {
                glue: value.glue,
                id: Some(value.id),
            },
            None => ScannedMeasurement {
                glue: Glue::default(),
                id: Some(GlueId::ZERO),
            },
        }
    }

    fn dimension(&self, index: u16) -> i64 {
        match self.assigned_dimension(index) {
            Some(value) => value,
            None if matches!(index, PDF_H_ORIGIN | PDF_V_ORIGIN) => DEFAULT_PDF_ORIGIN_SP,
            None => 0,
        }
    }

    pub(super) fn assigned_dimension(&self, index: u16) -> Option<i64> {
        self.dimen.get(&index).copied()
    }

    fn store_register(&mut self, index: u16, value: RegisterValue) {
        let (table, spec) = match value {
            RegisterValue::Dimen(width) => {
                if let Some(width) = width {
                    self.dimen.insert(index, width);
                } else {
                    self.dimen.remove(&index);
                }
                return;
            }
            RegisterValue::Skip(value) => (&mut self.skip, value),
            RegisterValue::Muskip(value) => (&mut self.muskip, value),
        };
        if let Some(spec) = spec {
            table.insert(index, spec);
        } else {
            table.remove(&index);
        }
    }

    pub(super) fn encode_format(
        &self,
        e: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        if self.scanner_depth != 0 {
            return Err("cannot encode a format during measurement scanning".into());
        }
        let mut entries: Vec<_> = self.dimen.iter().collect();
        entries.sort_unstable_by_key(|&(index, _)| *index);
        e.usize(entries.len())?;
        for (&index, &value) in entries {
            e.u16(index)?;
            e.i64(value)?;
        }
        for values in [&self.skip, &self.muskip] {
            let mut entries: Vec<_> = values.iter().collect();
            entries.sort_unstable_by_key(|&(index, _)| *index);
            e.usize(entries.len())?;
            for (&index, &value) in entries {
                e.u16(index)?;
                if e.shared(
                    super::format_io::SharedKind::RegisterGlue,
                    value.id.0.get() as usize,
                )? {
                    value.glue.encode_format(e)?;
                }
            }
        }
        for &next in &self.next {
            e.u16(next)?;
        }
        e.i64(self.em)?;
        e.i64(self.ex)?;
        e.bool(self.ex_known)
    }

    pub(super) fn decode_format(
        d: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        let count = d.count(usize::from(MAX_REGISTER) + 24, 10)?;
        let mut dimen = format_map(d, count)?;
        for _ in 0..count {
            let index = d.u16()?;
            if !valid_format_register(RegisterKind::Dimen, index) {
                return d.fail("invalid dimension register index");
            }
            if dimen.insert(index, decode_format_dimension(d)?).is_some() {
                return d.fail("duplicate dimension register");
            }
        }
        let mut specs: Vec<RegisterGlue> = Vec::new();
        let mut tables = [HashMap::new(), HashMap::new()];
        for (slot, table) in tables.iter_mut().enumerate() {
            let kind = if slot == 0 {
                RegisterKind::Skip
            } else {
                RegisterKind::Muskip
            };
            let maximum = usize::from(MAX_REGISTER) + if slot == 0 { 16 } else { 4 };
            let count = d.count(maximum, 6)?;
            *table = format_map(d, count)?;
            for _ in 0..count {
                let index = d.u16()?;
                if !valid_format_register(kind, index) {
                    return d.fail("invalid glue register index");
                }
                let (id, new) = d.shared_header()?;
                let value = if new {
                    if id != specs.len() {
                        return d.fail("nonsequential glue specification ID");
                    }
                    d.claim(std::mem::size_of::<RegisterGlue>())?;
                    specs
                        .try_reserve(1)
                        .map_err(|_| "could not allocate glue specification identities")?;
                    let value = RegisterGlue {
                        glue: Glue::decode_format(d)?,
                        id: GlueId(NonZeroU32::new(id as u32 + 2).unwrap()),
                    };
                    specs.push(value);
                    value
                } else {
                    *specs
                        .get(id)
                        .ok_or("native format has a forward glue specification reference")?
                };
                if value.glue.is_zero()
                    && (kind, index) != (RegisterKind::Skip, super::parameters::TAB_SKIP)
                {
                    return d.fail("noncanonical zero glue register");
                }
                if table.insert(index, value).is_some() {
                    return d.fail("duplicate glue register");
                }
            }
        }
        let mut next = [0; 3];
        for value in &mut next {
            *value = d.u16()?;
            if !(10..=MAX_REGISTER + 1).contains(value) {
                return d.fail("invalid measurement allocation cursor");
            }
        }
        let em = decode_format_dimension(d)?;
        let ex = decode_format_dimension(d)?;
        let ex_known = d.bool()?;
        let [skip, muskip] = tables;
        Ok(Self {
            dimen,
            skip,
            muskip,
            last_glue_id: NonZeroU32::new(specs.len() as u32 + 1).unwrap(),
            next,
            scanner_depth: 0,
            frozen_magnification: None,
            em,
            ex,
            ex_known,
        })
    }

    /// Retain registers and active font units. Scanner recursion and the
    /// frozen magnification belong to the executing job.
    pub(super) fn clone_for_format(&self) -> Self {
        Self {
            dimen: self.dimen.clone(),
            skip: self.skip.clone(),
            muskip: self.muskip.clone(),
            last_glue_id: self.last_glue_id,
            next: self.next,
            scanner_depth: 0,
            frozen_magnification: None,
            em: self.em,
            ex: self.ex,
            ex_known: self.ex_known,
        }
    }

    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        (self.scanner_depth != 0).then_some("cannot capture a format during measurement scanning")
    }
}

pub(super) fn decode_format_dimension(
    d: &mut super::format_io::Decoder<'_>,
) -> super::format_io::Result<i64> {
    // Internal measurements can copy natural box totals and font dimensions
    // without scan_dimen's literal range check. Retain the full stored value.
    d.i64()
}

fn valid_format_register(kind: RegisterKind, index: u16) -> bool {
    index <= MAX_REGISTER
        || match kind {
            RegisterKind::Dimen => matches!(
                index,
                40000..=40002 | 40012 | 40013 | 42000..=42015 | PDF_PAGE_WIDTH | PDF_PAGE_HEIGHT | PDF_H_ORIGIN | PDF_V_ORIGIN
            ),
            RegisterKind::Skip => matches!(index, 40010 | 40011 | 40014 | 40015 | 43000..=43010),
            RegisterKind::Muskip => matches!(index, 44000..=44002),
        }
}

fn format_map<V>(
    d: &mut super::format_io::Decoder<'_>,
    count: usize,
) -> super::format_io::Result<HashMap<u16, V>> {
    let buckets = if count == 0 {
        0
    } else {
        (count * 8)
            .div_ceil(7)
            .checked_next_power_of_two()
            .ok_or("measurement-map allocation overflow")?
            .max(4)
    };
    d.claim(
        buckets
            .checked_mul(std::mem::size_of::<(u16, V)>() + 1)
            .and_then(|bytes| bytes.checked_add(16))
            .ok_or("measurement-map allocation overflow")?,
    )?;
    let mut values = HashMap::new();
    values
        .try_reserve(count)
        .map_err(|_| "could not allocate measurement map")?;
    Ok(values)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Vfuzz,
    Hfuzz,
    Overfullrule,
    Baselineskip,
    Lineskip,
    Lineskiplimit,
    Boxmaxdepth,
    Spaceskip,
    Xspaceskip,
    Dimen,
    Newdimen,
    Dimendef,
    Skip,
    Newskip,
    Skipdef,
    Muskip,
    Newmuskip,
    Muskipdef,
    Dimexpr,
    Glueexpr,
    Muexpr,
    Ifdim,
    Newlength,
    Setlength,
    Addtolength,
    Gluestretch,
    Glueshrink,
    Gluestretchorder,
    Glueshrinkorder,
    Mutoglue,
    Gluetomu,
}

impl Command {
    pub(super) fn parameter_index(self) -> Option<u16> {
        match self {
            Self::Vfuzz => Some(40000),
            Self::Hfuzz => Some(40001),
            Self::Overfullrule => Some(40002),
            Self::Baselineskip => Some(40010),
            Self::Lineskip => Some(40011),
            Self::Lineskiplimit => Some(40012),
            Self::Boxmaxdepth => Some(40013),
            Self::Spaceskip => Some(40014),
            Self::Xspaceskip => Some(40015),
            _ => None,
        }
    }
    pub(super) fn parameter_kind(self) -> RegisterKind {
        if matches!(
            self,
            Self::Baselineskip | Self::Lineskip | Self::Spaceskip | Self::Xspaceskip
        ) {
            RegisterKind::Skip
        } else {
            RegisterKind::Dimen
        }
    }
    pub(super) fn assignment(self) -> bool {
        if self.parameter_index().is_some() {
            return true;
        }
        matches!(
            self,
            Self::Dimen
                | Self::Dimendef
                | Self::Skip
                | Self::Skipdef
                | Self::Muskip
                | Self::Muskipdef
        )
    }

    pub(super) fn executable(self) -> bool {
        !matches!(
            self,
            Self::Dimexpr
                | Self::Glueexpr
                | Self::Muexpr
                | Self::Ifdim
                | Self::Gluestretch
                | Self::Glueshrink
                | Self::Gluestretchorder
                | Self::Glueshrinkorder
                | Self::Mutoglue
                | Self::Gluetomu
        )
    }

    pub(super) fn internal_integer(self) -> bool {
        matches!(self, Self::Gluestretchorder | Self::Glueshrinkorder)
    }
}

impl TexEngine<'_> {
    pub(crate) fn named_measurement_width(&self, name: &str) -> Option<i64> {
        let id = *self.name_ids.get(name)?;
        let (kind, index) = self.measurement_meaning(TexTokenKind::Control(id))?;
        (kind != RegisterKind::Muskip).then(|| self.measurement_value(kind, index).width)
    }
    pub(super) fn register_dimension_primitives(&mut self) {
        for (name, command) in [
            ("vfuzz", Command::Vfuzz),
            ("hfuzz", Command::Hfuzz),
            ("overfullrule", Command::Overfullrule),
            ("baselineskip", Command::Baselineskip),
            ("lineskip", Command::Lineskip),
            ("lineskiplimit", Command::Lineskiplimit),
            ("boxmaxdepth", Command::Boxmaxdepth),
            ("spaceskip", Command::Spaceskip),
            ("xspaceskip", Command::Xspaceskip),
            ("dimen", Command::Dimen),
            ("newdimen", Command::Newdimen),
            ("dimendef", Command::Dimendef),
            ("skip", Command::Skip),
            ("newskip", Command::Newskip),
            ("skipdef", Command::Skipdef),
            ("muskip", Command::Muskip),
            ("newmuskip", Command::Newmuskip),
            ("muskipdef", Command::Muskipdef),
            ("dimexpr", Command::Dimexpr),
            ("glueexpr", Command::Glueexpr),
            ("muexpr", Command::Muexpr),
            ("ifdim", Command::Ifdim),
            ("newlength", Command::Newlength),
            ("setlength", Command::Setlength),
            ("addtolength", Command::Addtolength),
            ("gluestretch", Command::Gluestretch),
            ("glueshrink", Command::Glueshrink),
            ("gluestretchorder", Command::Gluestretchorder),
            ("glueshrinkorder", Command::Glueshrinkorder),
            ("mutoglue", Command::Mutoglue),
            ("gluetomu", Command::Gluetomu),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Dimension(command)),
            );
            let private = self.intern(&format!("latech@{name}"));
            self.bindings.insert(
                Key::Control(private),
                Meaning::Primitive(Primitive::Dimension(command)),
            );
        }
    }

    /// The article frontend supplies the current font's em and x-height.
    pub fn set_measurement_font(&mut self, em_sp: i64, ex_sp: i64) -> Result<(), CompileError> {
        if !(0..=MAX_DIMENSION).contains(&em_sp) || !(0..=MAX_DIMENSION).contains(&ex_sp) {
            return Err(self.source_map.error(
                self.source_map.main_origin(),
                "font dimensions are outside TeX's scaled-point range",
            ));
        }
        self.measurements.em = em_sp;
        self.measurements.ex = ex_sp;
        self.measurements.ex_known = true;
        Ok(())
    }
    pub fn set_measurement_font_optional(
        &mut self,
        em_sp: i64,
        ex_sp: Option<i64>,
    ) -> Result<(), CompileError> {
        self.set_measurement_font(em_sp, ex_sp.unwrap_or(0))?;
        self.measurements.ex_known = ex_sp.is_some();
        Ok(())
    }
    /// Frontend selection is scoped with TeX execution, so an assignment read
    /// immediately after a closing group sees the restored font dimensions.
    pub(crate) fn select_measurement_font(
        &mut self,
        em_sp: i64,
        ex_sp: Option<i64>,
    ) -> Result<(), CompileError> {
        if self.fonts.initialized {
            if self.frontend_manages_font() {
                self.resize_frontend_font(em_sp, self.source_map.main_origin())?;
            }
            self.sync_font_measurements();
            return Ok(());
        }
        let previous = (
            self.measurements.em,
            self.measurements.ex,
            self.measurements.ex_known,
        );
        self.set_measurement_font_optional(em_sp, ex_sp)?;
        let global = self.effective_global(false);
        self.save_equivalent(SavedKey::MeasurementFont, global, |engine| {
            let current = (
                engine.measurements.em,
                engine.measurements.ex,
                engine.measurements.ex_known,
            );
            (previous != current).then_some(SavedValue::MeasurementFont(
                previous.0, previous.1, previous.2,
            ))
        });
        Ok(())
    }

    pub(crate) fn globalize_frontend_font(&mut self) -> bool {
        if !self.effective_global(false) {
            return false;
        }
        self.save_equivalent(SavedKey::Font, true, |_| None);
        self.save_equivalent(SavedKey::MeasurementFont, true, |_| None);
        true
    }

    pub(super) fn measurement_meaning(&self, kind: TexTokenKind) -> Option<(RegisterKind, u16)> {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::MeasurementRegister(kind, index)) => Some((*kind, *index)),
            Some(Meaning::Primitive(Primitive::Dimension(command))) => command
                .parameter_index()
                .map(|index| (command.parameter_kind(), index)),
            Some(Meaning::Primitive(Primitive::Parameter(command))) => {
                command.measurement_reference()
            }
            _ => None,
        }
    }

    pub(super) fn measurement_value(&self, kind: RegisterKind, index: u16) -> Glue {
        self.measurements.scanned_register(kind, index).glue
    }

    pub(super) fn clear_measurement(&mut self, kind: RegisterKind, index: u16) {
        let value = match kind {
            RegisterKind::Dimen => RegisterValue::Dimen(Some(0)),
            RegisterKind::Skip => RegisterValue::Skip(None),
            RegisterKind::Muskip => RegisterValue::Muskip(None),
        };
        self.measurements.store_register(index, value);
    }

    pub(super) fn replace_skip_preserving_level(
        &mut self,
        index: u16,
        spec: Glue,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let value = self.register_glue(ScannedMeasurement::fresh(spec), true, origin)?;
        self.measurements
            .store_register(index, RegisterValue::Skip(value));
        Ok(())
    }

    pub(super) fn set_dimension_value(&mut self, index: u16, value: i64, global: bool) {
        self.set_measurement_value(index, RegisterValue::Dimen(Some(value)), global);
    }

    fn assign_measurement_value(
        &mut self,
        kind: RegisterKind,
        index: u16,
        scanned: ScannedMeasurement,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let value = match kind {
            RegisterKind::Dimen => RegisterValue::Dimen(Some(scanned.glue.width)),
            RegisterKind::Skip => RegisterValue::Skip(self.register_glue(scanned, true, origin)?),
            RegisterKind::Muskip => {
                RegisterValue::Muskip(self.register_glue(scanned, true, origin)?)
            }
        };
        self.set_measurement_value(index, value, self.effective_global(global));
        Ok(())
    }

    fn register_glue(
        &mut self,
        scanned: ScannedMeasurement,
        trap_zero: bool,
        origin: Origin,
    ) -> Result<Option<RegisterGlue>, CompileError> {
        if scanned.id == Some(GlueId::ZERO) || (trap_zero && scanned.glue.is_zero()) {
            return Ok(None);
        }
        let id = match scanned.id {
            Some(id) => id,
            None => {
                let next = self
                    .measurements
                    .last_glue_id
                    .checked_add(1)
                    .ok_or_else(|| {
                        self.source_map
                            .error(origin, "glue specification identities exhausted")
                    })?;
                self.measurements.last_glue_id = next;
                GlueId(next)
            }
        };
        Ok(Some(RegisterGlue {
            glue: scanned.glue,
            id,
        }))
    }

    fn set_measurement_value(&mut self, index: u16, value: RegisterValue, global: bool) {
        let kind = value.kind();
        self.save_equivalent(SavedKey::Measurement(kind, index), global, |engine| {
            let previous = engine.measurements.saved_register(kind, index);
            (previous != value).then_some(SavedValue::Measurement(SavedMeasurement {
                index,
                value: previous,
            }))
        });
        self.measurements.store_register(index, value);
    }

    pub(super) fn assign_measurement(
        &mut self,
        kind: RegisterKind,
        index: u16,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.consume_optional_equals()?;
        let value = self.scan_measurement(kind, origin)?;
        self.assign_measurement_value(kind, index, value, global, origin)
    }

    pub(super) fn assign_alignment_tabskip(&mut self, origin: Origin) -> Result<(), CompileError> {
        self.consume_optional_equals()?;
        let scanned = self.scan_measurement(RegisterKind::Skip, origin)?;
        let value = RegisterValue::Skip(self.register_glue(scanned, false, origin)?);
        self.set_measurement_value(
            super::parameters::TAB_SKIP,
            value,
            self.effective_global(false),
        );
        Ok(())
    }

    fn read_measurement_index(
        &mut self,
        origin: Origin,
        missing_number: MissingNumber,
    ) -> Result<u16, CompileError> {
        u16::try_from(self.scan_integer(origin, missing_number)?)
            .ok()
            .filter(|index| *index <= MAX_REGISTER)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "measurement register index must be 0..32767")
            })
    }

    fn measurement_reference(
        &mut self,
        token: TexToken,
    ) -> Result<Option<(RegisterKind, u16)>, CompileError> {
        if let Some(reference) = self.measurement_meaning(token.kind) {
            return Ok(Some(reference));
        }
        let kind = match self.primitive_meaning(token.kind) {
            Some(Primitive::Dimension(Command::Dimen)) => RegisterKind::Dimen,
            Some(Primitive::Dimension(Command::Skip)) => RegisterKind::Skip,
            Some(Primitive::Dimension(Command::Muskip)) => RegisterKind::Muskip,
            _ => return Ok(None),
        };
        Ok(Some((
            kind,
            self.read_measurement_index(token.origin, MissingNumber::Fatal)?,
        )))
    }

    pub(super) fn internal_measurement(
        &mut self,
        token: TexToken,
        origin: Origin,
    ) -> Result<Option<(RegisterKind, Glue)>, CompileError> {
        Ok(self
            .scan_internal_measurement(token, origin)?
            .map(|(kind, scanned)| (kind, scanned.glue)))
    }

    fn scan_internal_measurement(
        &mut self,
        token: TexToken,
        origin: Origin,
    ) -> Result<Option<(RegisterKind, ScannedMeasurement)>, CompileError> {
        if let Some((kind, value)) = self.page_measurement(token) {
            return Ok(Some((kind, ScannedMeasurement::fresh(value))));
        }
        if let Some(value) = self.font_internal_dimension(token)? {
            return Ok(Some((
                RegisterKind::Dimen,
                ScannedMeasurement::fresh(Glue::scalar(value)),
            )));
        }
        if let Some(value) = self.box_internal_dimension(token)? {
            return Ok(Some((
                RegisterKind::Dimen,
                ScannedMeasurement::fresh(Glue::scalar(value)),
            )));
        }
        if let Some((kind, index)) = self.measurement_reference(token)? {
            return Ok(Some((
                kind,
                self.measurements.scanned_register(kind, index),
            )));
        }
        match self.primitive_meaning(token.kind) {
            Some(Primitive::Dimension(Command::Gluestretch | Command::Glueshrink)) => {
                let value = self.read_measurement(RegisterKind::Skip, origin)?;
                let flex = if self.primitive_meaning(token.kind)
                    == Some(Primitive::Dimension(Command::Gluestretch))
                {
                    value.stretch
                } else {
                    value.shrink
                };
                return Ok(Some((
                    RegisterKind::Dimen,
                    ScannedMeasurement::fresh(Glue::scalar(flex.amount)),
                )));
            }
            Some(Primitive::Dimension(Command::Mutoglue)) => {
                return Ok(Some((
                    RegisterKind::Skip,
                    self.scan_measurement(RegisterKind::Muskip, origin)?,
                )));
            }
            Some(Primitive::Dimension(Command::Gluetomu)) => {
                return Ok(Some((
                    RegisterKind::Muskip,
                    self.scan_measurement(RegisterKind::Skip, origin)?,
                )));
            }
            _ => {}
        }
        let kind = match self.primitive_meaning(token.kind) {
            Some(Primitive::Dimension(Command::Dimexpr)) => RegisterKind::Dimen,
            Some(Primitive::Dimension(Command::Glueexpr)) => RegisterKind::Skip,
            Some(Primitive::Dimension(Command::Muexpr)) => RegisterKind::Muskip,
            _ => return Ok(None),
        };
        if self.measurements.scanner_depth >= MAX_SCANNER_DEPTH {
            return Err(self
                .source_map
                .error(origin, "measurement expression nesting depth exceeded"));
        }
        self.measurements.scanner_depth += 1;
        let result = self.measurement_expression(kind, origin, 0);
        self.measurements.scanner_depth -= 1;
        let value = result?;
        if let Some(token) = self.next_nonspace_expanded()?
            && self.primitive_meaning(token.kind) != Some(Primitive::Relax)
        {
            self.unread(token);
        }
        Ok(Some((kind, value)))
    }

    pub(super) fn dimension_integer_value(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let value = self.read_measurement(RegisterKind::Skip, origin)?;
        match command {
            Command::Gluestretchorder => Ok(i64::from(value.stretch.order)),
            Command::Glueshrinkorder => Ok(i64::from(value.shrink.order)),
            _ => Err(self
                .source_map
                .error(origin, "expected internal measurement integer")),
        }
    }

    pub(super) fn execute_dimension(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        if let Some(index) = command.parameter_index() {
            return self.assign_measurement(command.parameter_kind(), index, global, origin);
        }
        if global && !command.assignment() {
            return Err(self.source_map.error(
                origin,
                "global prefix must precede a measurement assignment",
            ));
        }
        let kind = match command {
            Command::Dimen | Command::Newdimen | Command::Dimendef => RegisterKind::Dimen,
            Command::Skip | Command::Newskip | Command::Skipdef | Command::Newlength => {
                RegisterKind::Skip
            }
            Command::Muskip | Command::Newmuskip | Command::Muskipdef => RegisterKind::Muskip,
            Command::Setlength | Command::Addtolength => return self.latex_length(command, origin),
            _ => {
                return Err(self
                    .source_map
                    .error(origin, "measurement expression used as an assignment"));
            }
        };
        match command {
            Command::Dimen | Command::Skip | Command::Muskip => {
                let index = self.read_measurement_index(origin, MissingNumber::Fatal)?;
                self.assign_measurement(kind, index, global, origin)
            }
            Command::Dimendef | Command::Skipdef | Command::Muskipdef => {
                let token = self.next_nonspace_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing measurement alias target")
                })?;
                let target = self.definition_key(token, "measurement register definition")?;
                self.assign_meaning(target, Meaning::Primitive(Primitive::Relax), global);
                self.consume_optional_equals()?;
                let index = self.read_measurement_index(origin, MissingNumber::Recover)?;
                self.assign_meaning(target, Meaning::MeasurementRegister(kind, index), global);
                Ok(())
            }
            _ => {
                let target = if command == Command::Newlength {
                    self.length_target(origin)?
                } else {
                    let token = self.next_nonspace_raw()?.ok_or_else(|| {
                        self.source_map
                            .error(origin, "missing measurement allocation target")
                    })?;
                    self.target_key(token, "measurement register allocation")?
                };
                if command == Command::Newlength
                    && self.bindings.get(&target).is_some_and(|meaning| {
                        !matches!(
                            meaning,
                            Meaning::Undefined | Meaning::Primitive(Primitive::Relax)
                        )
                    })
                {
                    return Err(self
                        .source_map
                        .error(origin, "length control sequence is already defined"));
                }
                let slot = match kind {
                    RegisterKind::Dimen => 0,
                    RegisterKind::Skip => 1,
                    RegisterKind::Muskip => 2,
                };
                let index = self.measurements.next[slot];
                if index > MAX_REGISTER {
                    return Err(self
                        .source_map
                        .error(origin, "measurement register allocation exhausted"));
                }
                self.measurements.next[slot] += 1;
                self.assign_meaning(target, Meaning::MeasurementRegister(kind, index), true);
                self.assign_measurement_value(
                    kind,
                    index,
                    ScannedMeasurement::fresh(Glue::default()),
                    true,
                    origin,
                )
            }
        }
    }

    fn length_target(&mut self, origin: Origin) -> Result<Key, CompileError> {
        let tokens = self.scan_argument(origin, true)?;
        if tokens.len() != 1 {
            return Err(self
                .source_map
                .error(origin, "length target must be one control sequence"));
        }
        self.target_key(tokens[0], "length assignment")
    }

    fn latex_length(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        let key = self.length_target(origin)?;
        let (kind, index) = match self.bindings.get(&key) {
            Some(Meaning::MeasurementRegister(kind, index)) => (*kind, *index),
            _ => return Err(self.source_map.error(origin, "undefined length register")),
        };
        let tokens = self.scan_argument(origin, true)?;
        self.frames.push(InputFrame::Boundary);
        self.push_replay(tokens.to_vec(), false, origin)?;
        let mut value = self.scan_measurement(kind, origin)?;
        while let Some(token) = self.next_nonspace_expanded()? {
            if self.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                return Err(self
                    .source_map
                    .error(token.origin, "unexpected token in length value"));
            }
        }
        debug_assert!(matches!(self.frames.last(), Some(InputFrame::Boundary)));
        self.frames.pop();
        if command == Command::Addtolength {
            let sum = self.add_measurements(
                self.measurement_value(kind, index),
                value.glue,
                false,
                origin,
            )?;
            value = ScannedMeasurement::fresh(sum);
        }
        self.assign_measurement_value(kind, index, value, false, origin)
    }

    pub(super) fn read_dimension(&mut self, origin: Origin) -> Result<i64, CompileError> {
        Ok(self.read_measurement(RegisterKind::Dimen, origin)?.width)
    }

    /// A mu dimension is not a mu glue: mkern must leave a following `plus`
    /// or `minus` token untouched for ordinary math character processing.
    pub(super) fn read_mu_dimension(&mut self, origin: Origin) -> Result<i64, CompileError> {
        Ok(self
            .read_dimension_component(RegisterKind::Muskip, false, origin)?
            .amount)
    }

    pub(super) fn dimension_condition(&mut self, origin: Origin) -> Result<bool, CompileError> {
        let left = self.read_dimension(origin)?;
        let relation = self.next_nonspace_expanded()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing dimension comparison relation")
        })?;
        let right = self.read_dimension(origin)?;
        match relation.kind {
            TexTokenKind::Character('<', CatCode::Other) => Ok(left < right),
            TexTokenKind::Character('=', CatCode::Other) => Ok(left == right),
            TexTokenKind::Character('>', CatCode::Other) => Ok(left > right),
            _ => Err(self
                .source_map
                .error(relation.origin, "dimension comparison requires <, =, or >")),
        }
    }

    pub(super) fn read_measurement(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        Ok(self.scan_measurement(kind, origin)?.glue)
    }

    fn scan_measurement(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
    ) -> Result<ScannedMeasurement, CompileError> {
        if self.measurements.scanner_depth >= MAX_SCANNER_DEPTH {
            return Err(self
                .source_map
                .error(origin, "measurement scanning depth exceeded"));
        }
        self.measurements.scanner_depth += 1;
        let result = self.read_measurement_inner(kind, origin);
        self.measurements.scanner_depth -= 1;
        result
    }

    fn read_measurement_inner(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
    ) -> Result<ScannedMeasurement, CompileError> {
        let (token, negative) = self.measurement_signs(origin)?;
        if let Some((source_kind, mut value)) = self.scan_internal_measurement(token, origin)? {
            self.check_measurement_units(kind, source_kind, token.origin)?;
            if kind == RegisterKind::Dimen {
                let width =
                    self.finish_dimension_scan(Some(value.glue.width), negative, false, origin)?;
                return Ok(ScannedMeasurement::fresh(Glue::scalar(width)));
            }
            if negative {
                value = value.negated();
            }
            if source_kind != RegisterKind::Dimen {
                return Ok(value);
            }
            let glue = self.read_glue_flex(kind, value.glue, origin)?;
            return Ok(ScannedMeasurement::fresh(glue));
        }
        self.unread(token);
        let width = self.read_dimension_component(kind, false, origin)?.amount;
        let mut value = Glue::scalar(if negative { -width } else { width });
        if kind != RegisterKind::Dimen {
            value = self.read_glue_flex(kind, value, origin)?;
        }
        Ok(ScannedMeasurement::fresh(value))
    }

    fn read_glue_flex(
        &mut self,
        kind: RegisterKind,
        mut value: Glue,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        if self.measurement_keyword("plus", origin)? {
            value.stretch = self.read_dimension_component(kind, true, origin)?;
        }
        if self.measurement_keyword("minus", origin)? {
            value.shrink = self.read_dimension_component(kind, true, origin)?;
        }
        Ok(value)
    }

    fn measurement_signs(&mut self, origin: Origin) -> Result<(TexToken, bool), CompileError> {
        let mut negative = false;
        loop {
            let token = self
                .next_nonspace_expanded()?
                .ok_or_else(|| self.source_map.error(origin, "missing measurement value"))?;
            match token.kind {
                TexTokenKind::Character('+', CatCode::Other) => {}
                TexTokenKind::Character('-', CatCode::Other) => negative = !negative,
                _ => return Ok((token, negative)),
            }
        }
    }

    fn read_dimension_component(
        &mut self,
        kind: RegisterKind,
        infinite: bool,
        origin: Origin,
    ) -> Result<Flex, CompileError> {
        let (token, negative) = self.measurement_signs(origin)?;
        if let Some((source_kind, value)) = self.internal_measurement(token, origin)? {
            self.check_measurement_units(kind, source_kind, token.origin)?;
            return Ok(Flex {
                amount: self.finish_dimension_scan(Some(value.width), negative, false, origin)?,
                order: 0,
            });
        }
        self.unread(token);
        let mut coefficient = self.measurement_coefficient(origin)?;
        let negative = negative ^ coefficient.integer.is_negative();
        coefficient.integer = coefficient.integer.abs();
        let mut order = 0;
        let mut trailing_space = true;
        let amount = if infinite && self.measurement_keyword("fil", origin)? {
            order = 1;
            while self.measurement_keyword("l", origin)? {
                if order == 3 {
                    self.recover_excess_glue_order(origin)?;
                } else {
                    order += 1;
                }
            }
            Some(coefficient.scaled())
        } else {
            let token = self
                .next_nonspace_expanded()?
                .ok_or_else(|| self.source_map.error(origin, "missing measurement unit"))?;
            let unit_width = match self.internal_measurement(token, origin)? {
                Some((source_kind, value)) => {
                    self.check_measurement_units(kind, source_kind, token.origin)?;
                    Some(value.width)
                }
                None if kind != RegisterKind::Muskip => self.internal_integer(token)?,
                None => None,
            };
            if let Some(unit_width) = unit_width {
                // TeX's internal-unit path jumps directly to attach_sign. An
                // optional-space probe here would expand the next command
                // before the destination assignment has taken effect.
                trailing_space = false;
                coefficient
                    .scaled()
                    .checked_mul(unit_width)
                    .map(|value| value / UNITY)
            } else {
                self.measurement_unit(kind, coefficient, token, origin)?
            }
        };
        let amount = self.finish_dimension_scan(amount, negative, trailing_space, origin)?;
        if amount == 0 {
            order = 0;
        }
        Ok(Flex { amount, order })
    }

    fn finish_dimension_scan(
        &mut self,
        amount: Option<i64>,
        negative: bool,
        trailing_space: bool,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let amount = self.measurement_range(amount, origin);
        if trailing_space && (amount.is_ok() || self.runtime.active_error_recovery().is_some()) {
            self.consume_measurement_space()?;
        }
        let amount = match amount {
            Ok(amount) => amount,
            Err(error) => {
                let Some(recovery) = self.runtime.active_error_recovery() else {
                    return Err(error);
                };
                self.report_dimension_too_large(recovery, origin)?;
                MAX_DIMENSION
            }
        };
        Ok(if negative { -amount } else { amount })
    }

    fn measurement_coefficient(
        &mut self,
        origin: Origin,
    ) -> Result<DimensionCoefficient, CompileError> {
        let token = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing measurement number"))?;
        let decimal = matches!(
            token.kind,
            TexTokenKind::Character('0'..='9' | '.' | ',', CatCode::Other)
        );
        self.unread(token);
        if !decimal {
            let integer = self.scan_integer(origin, MissingNumber::Recover)?;
            return Ok(DimensionCoefficient {
                integer,
                fraction: 0,
            });
        }
        let mut integer = super::IntegerDigits::default();
        let mut digits = [0_i64; 17];
        let mut digit_count = 0;
        let mut found = false;
        let mut fraction = false;
        loop {
            let Some((token, _)) = self.next_expanded_token()? else {
                break;
            };
            match token.kind {
                TexTokenKind::Character(ch @ '0'..='9', CatCode::Other) => {
                    found = true;
                    let digit = i64::from(ch as u8 - b'0');
                    if fraction {
                        if digit_count < digits.len() {
                            digits[digit_count] = digit;
                            digit_count += 1;
                        }
                    } else {
                        integer.push(self, 10, digit, token.origin)?;
                    }
                }
                TexTokenKind::Character('.' | ',', CatCode::Other) if !fraction => {
                    fraction = true;
                }
                TexTokenKind::Space => break,
                _ => {
                    self.unread(token);
                    break;
                }
            }
        }
        if !found && !fraction {
            return Err(self.source_map.error(origin, "expected measurement digits"));
        }
        let mut rounded = 0;
        for digit in digits[..digit_count].iter().rev() {
            rounded = (rounded + digit * 2 * UNITY) / 10;
        }
        Ok(DimensionCoefficient {
            integer: integer.value,
            fraction: (rounded + 1) / 2,
        })
    }

    pub(super) fn prepare_magnification(
        &mut self,
        origin: Origin,
    ) -> Result<Magnification, CompileError> {
        let assigned = self.counts.get(&MAG).copied().unwrap_or(DEFAULT_MAG);
        let value = if let Some(frozen) = self.measurements.frozen_magnification {
            let count = i64::from(frozen.per_thousand());
            if count == assigned {
                return Ok(frozen);
            }
            self.report_magnification_error(assigned, Some(count), origin)?;
            frozen
        } else if let Some(value) = Magnification::from_count(assigned) {
            value
        } else {
            self.report_magnification_error(assigned, None, origin)?;
            Magnification::NORMAL
        };
        let count = i64::from(value.per_thousand());
        if count != assigned {
            self.set_count_value(MAG, count, true);
        }
        self.measurements.frozen_magnification = Some(value);
        Ok(value)
    }

    fn measurement_unit(
        &mut self,
        kind: RegisterKind,
        mut coefficient: DimensionCoefficient,
        token: TexToken,
        origin: Origin,
    ) -> Result<Option<i64>, CompileError> {
        let letter = |token: TexToken| match token.kind {
            TexTokenKind::Character(ch, _) if ch.is_ascii() => Some(ch.to_ascii_lowercase()),
            _ => None,
        };
        let mu = kind == RegisterKind::Muskip;
        let token = self.restore_token_alias(token);
        let absolute = !mu && letter(token) == Some('t');
        let first = if absolute {
            self.unread(token);
            if !self.measurement_keyword("true", origin)? {
                self.recover_invalid_unit(kind, origin)?;
                return Ok(Some(coefficient.scaled()));
            }
            let factor = self.prepare_magnification(origin)?;
            if factor != Magnification::NORMAL {
                let scaled = (i128::from(coefficient.integer) * i128::from(UNITY)
                    + i128::from(coefficient.fraction))
                    * i128::from(DEFAULT_MAG)
                    / i128::from(factor.per_thousand());
                let scaled = i64::try_from(scaled).unwrap_or(i64::MAX);
                coefficient.integer = scaled / UNITY;
                coefficient.fraction = scaled % UNITY;
            }
            self.next_nonspace_expanded()?
                .map(|t| self.restore_token_alias(t))
        } else {
            Some(token)
        };
        // Expanding a token after a rejected prefix can observe the assignment's old value.
        let prefix = first.and_then(letter);
        let has_suffix = match prefix {
            Some('m') => true,
            Some('e') => !mu && !absolute,
            Some('p' | 'i' | 'b' | 'c' | 'd' | 's') => !mu,
            _ => false,
        };
        let second = if has_suffix {
            self.next_expanded_token()?
                .map(|(t, _)| self.restore_token_alias(t))
        } else {
            None
        };
        let unit = (prefix, second.and_then(letter));
        let (numerator, denominator) = match unit {
            (Some('m'), Some('u')) if mu => return Ok(Some(coefficient.scaled())),
            (Some('p'), Some('t')) => (1, 1),
            (Some('p'), Some('c')) => (12, 1),
            (Some('i'), Some('n')) => (7227, 100),
            (Some('b'), Some('p')) => (7227, 7200),
            (Some('c'), Some('m')) => (7227, 254),
            (Some('m'), Some('m')) if !mu => (7227, 2540),
            (Some('d'), Some('d')) => (1238, 1157),
            (Some('c'), Some('c')) => (14856, 1157),
            (Some('s'), Some('p')) => return Ok(Some(coefficient.integer)),
            (Some('e'), Some('m')) => (self.measurements.em, UNITY),
            (Some('e'), Some('x')) => {
                if !self.measurements.ex_known {
                    return Err(self
                        .source_map
                        .error(origin, "active font has no known x-height for ex units"));
                }
                (self.measurements.ex, UNITY)
            }
            _ => {
                if let Some(second) = second {
                    self.back_replay(vec![second], false, origin)?;
                }
                if let Some(first) = first {
                    self.unread(first);
                }
                self.recover_invalid_unit(kind, origin)?;
                return Ok(Some(coefficient.scaled()));
            }
        };
        Ok(coefficient
            .scaled()
            .checked_mul(numerator)
            .map(|value| value / denominator))
    }

    pub(super) fn measurement_keyword(
        &mut self,
        keyword: &str,
        origin: Origin,
    ) -> Result<bool, CompileError> {
        self.scan_keyword(keyword, origin, |_| true)
    }

    pub(super) fn scan_keyword(
        &mut self,
        keyword: &str,
        origin: Origin,
        matches_catcode: impl Fn(CatCode) -> bool,
    ) -> Result<bool, CompileError> {
        let mut consumed = Vec::with_capacity(keyword.len());
        for expected in keyword.chars() {
            let token = if consumed.is_empty() {
                self.next_nonspace_expanded()?
            } else {
                self.next_expanded_token()?.map(|(token, _)| token)
            };
            let Some(token) = token else {
                if !consumed.is_empty() {
                    self.back_replay(consumed, false, origin)?;
                }
                return Ok(false);
            };
            let token = self.restore_token_alias(token);
            let matches = matches!(token.kind, TexTokenKind::Character(ch, catcode) if matches_catcode(catcode) && ch.eq_ignore_ascii_case(&expected));
            if !matches && consumed.is_empty() {
                self.unread(token);
                return Ok(false);
            }
            consumed.push(token);
            if !matches {
                self.back_replay(consumed, false, origin)?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn consume_measurement_space(&mut self) -> Result<(), CompileError> {
        if let Some((token, _)) = self.next_expanded_token()?
            && token.kind != TexTokenKind::Space
        {
            self.unread(token);
        }
        Ok(())
    }

    fn check_measurement_units(
        &mut self,
        requested: RegisterKind,
        source: RegisterKind,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if (requested == RegisterKind::Muskip) != (source == RegisterKind::Muskip) {
            // The numeric components already have identical fixed-point units.
            // TeX resumes with the unmodified value, including any glue orders.
            return self.recover_incompatible_glue(origin);
        }
        Ok(())
    }

    fn measurement_range(&self, value: Option<i64>, origin: Origin) -> Result<i64, CompileError> {
        value
            .filter(|value| (-MAX_DIMENSION..=MAX_DIMENSION).contains(value))
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "dimension overflow (allowed magnitude is 1073741823sp)",
                )
            })
    }

    pub(super) fn measurement_arithmetic(
        &mut self,
        primitive: Primitive,
        global: bool,
        origin: Origin,
        first: TexToken,
    ) -> Result<bool, CompileError> {
        let Some((kind, index)) = self.measurement_reference(first)? else {
            self.unread(first);
            return Ok(false);
        };
        self.measurement_keyword("by", origin)?;
        let current = self.measurement_value(kind, index);
        let value = if primitive == Primitive::Advance {
            let operand = self.read_measurement(kind, origin)?;
            Self::combine_measurements(current, operand, |a, b| {
                super::register_sum(a, b)
                    .ok_or_else(|| self.source_map.error(origin, "dimension register overflow"))
            })?
        } else {
            let operand = self.read_integer(origin)?;
            let scaled = self.scale_measurement(
                current,
                if primitive == Primitive::Multiply {
                    operand
                } else {
                    1
                },
                if primitive == Primitive::Divide {
                    operand
                } else {
                    1
                },
                false,
                origin,
            );
            match scaled {
                Ok(value) => value,
                Err(error) => {
                    self.recover_register_overflow(error, origin)?;
                    return Ok(true);
                }
            }
        };
        self.assign_measurement_value(
            kind,
            index,
            ScannedMeasurement::fresh(value),
            global,
            origin,
        )?;
        Ok(true)
    }

    fn add_measurements(
        &self,
        lhs: Glue,
        rhs: Glue,
        subtract: bool,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        let rhs = if subtract { rhs.negated() } else { rhs };
        Self::combine_measurements(lhs, rhs, |a, b| {
            self.measurement_range(a.checked_add(b), origin)
        })
    }

    fn combine_measurements(
        lhs: Glue,
        rhs: Glue,
        add: impl Fn(i64, i64) -> Result<i64, CompileError>,
    ) -> Result<Glue, CompileError> {
        let combine = |lhs: Flex, rhs: Flex| -> Result<Flex, CompileError> {
            if lhs.amount == 0 {
                return Ok(rhs);
            }
            if rhs.amount == 0 {
                return Ok(lhs);
            }
            if lhs.order == rhs.order {
                let amount = add(lhs.amount, rhs.amount)?;
                Ok(Flex {
                    amount,
                    order: if amount == 0 { 0 } else { lhs.order },
                })
            } else if lhs.order > rhs.order {
                Ok(lhs)
            } else {
                Ok(rhs)
            }
        };
        Ok(Glue {
            width: add(lhs.width, rhs.width)?,
            stretch: combine(lhs.stretch, rhs.stretch)?,
            shrink: combine(lhs.shrink, rhs.shrink)?,
        })
    }

    fn scale_measurement(
        &self,
        value: Glue,
        numerator: i64,
        denominator: i64,
        rounded: bool,
        origin: Origin,
    ) -> Result<Glue, CompileError> {
        if denominator == 0 {
            return Err(self
                .source_map
                .error(origin, "division by zero in measurement arithmetic"));
        }
        let scale = |amount: i64| -> Result<i64, CompileError> {
            let product = amount.checked_mul(numerator).ok_or_else(|| {
                self.source_map
                    .error(origin, "measurement arithmetic overflow")
            })?;
            let mut result = product / denominator;
            if rounded && (product % denominator).unsigned_abs() * 2 >= denominator.unsigned_abs() {
                result += if (product < 0) == (denominator < 0) {
                    1
                } else {
                    -1
                };
            }
            self.measurement_range(Some(result), origin)
        };
        let stretch = scale(value.stretch.amount)?;
        let shrink = scale(value.shrink.amount)?;
        Ok(Glue {
            width: scale(value.width)?,
            stretch: Flex {
                amount: stretch,
                order: if stretch == 0 { 0 } else { value.stretch.order },
            },
            shrink: Flex {
                amount: shrink,
                order: if shrink == 0 { 0 } else { value.shrink.order },
            },
        })
    }

    fn measurement_expression(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
        depth: usize,
    ) -> Result<ScannedMeasurement, CompileError> {
        let mut result = self.measurement_term(kind, origin, depth)?;
        loop {
            let Some(token) = self.next_nonspace_expanded()? else {
                return Ok(result);
            };
            let subtract = match token.kind {
                TexTokenKind::Character('+', CatCode::Other) => false,
                TexTokenKind::Character('-', CatCode::Other) => true,
                _ => {
                    self.unread(token);
                    return Ok(result);
                }
            };
            let rhs = self.measurement_term(kind, origin, depth)?;
            result = ScannedMeasurement::fresh(self.add_measurements(
                result.glue,
                rhs.glue,
                subtract,
                token.origin,
            )?);
        }
    }

    fn measurement_term(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
        depth: usize,
    ) -> Result<ScannedMeasurement, CompileError> {
        let mut value = self.measurement_factor(kind, origin, depth)?;
        loop {
            let Some(token) = self.next_nonspace_expanded()? else {
                return Ok(value);
            };
            match token.kind {
                TexTokenKind::Character('*', CatCode::Other) => {
                    let numerator = self.measurement_integer_factor(origin, depth)?;
                    let next = self.next_nonspace_expanded()?;
                    let denominator = if next.is_some_and(|token| {
                        token.kind == TexTokenKind::Character('/', CatCode::Other)
                    }) {
                        self.measurement_integer_factor(origin, depth)?
                    } else {
                        if let Some(next) = next {
                            self.unread(next);
                        }
                        1
                    };
                    value = ScannedMeasurement::fresh(self.scale_measurement(
                        value.glue,
                        numerator,
                        denominator,
                        true,
                        token.origin,
                    )?);
                }
                TexTokenKind::Character('/', CatCode::Other) => {
                    let denominator = self.measurement_integer_factor(origin, depth)?;
                    value = ScannedMeasurement::fresh(self.scale_measurement(
                        value.glue,
                        1,
                        denominator,
                        true,
                        token.origin,
                    )?);
                }
                _ => {
                    self.unread(token);
                    return Ok(value);
                }
            }
        }
    }

    fn measurement_factor(
        &mut self,
        kind: RegisterKind,
        origin: Origin,
        depth: usize,
    ) -> Result<ScannedMeasurement, CompileError> {
        if depth >= MAX_SCANNER_DEPTH || self.measurements.scanner_depth >= MAX_SCANNER_DEPTH {
            return Err(self
                .source_map
                .error(origin, "measurement expression nesting depth exceeded"));
        }
        let (token, negative) = self.measurement_signs(origin)?;
        let value = if token.kind == TexTokenKind::Character('(', CatCode::Other) {
            self.measurements.scanner_depth += 1;
            let result = self.measurement_expression(kind, origin, depth + 1);
            self.measurements.scanner_depth -= 1;
            let value = result?;
            let close = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(token.origin, "unclosed measurement expression parenthesis")
            })?;
            if close.kind != TexTokenKind::Character(')', CatCode::Other) {
                return Err(self.source_map.error(
                    close.origin,
                    "expected closing measurement expression parenthesis",
                ));
            }
            value
        } else {
            self.unread(token);
            self.scan_measurement(kind, origin)?
        };
        Ok(if negative { value.negated() } else { value })
    }

    fn measurement_integer_factor(
        &mut self,
        origin: Origin,
        depth: usize,
    ) -> Result<i64, CompileError> {
        self.extra_factor(origin, depth)
    }

    pub(super) fn push_measurement(
        &mut self,
        kind: RegisterKind,
        value: Glue,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let text = measurement_text(kind, value);
        self.push_replay(
            text.chars()
                .map(|ch| TexToken {
                    kind: if ch == ' ' {
                        TexTokenKind::Space
                    } else {
                        TexTokenKind::Character(ch, CatCode::Other)
                    },
                    origin,
                })
                .collect(),
            false,
            origin,
        )
    }
}

pub(super) fn measurement_text(kind: RegisterKind, value: Glue) -> String {
    let mut text = print_scaled(value.width);
    text.push_str(if kind == RegisterKind::Muskip {
        "mu"
    } else {
        "pt"
    });
    if kind != RegisterKind::Dimen {
        for (keyword, flex) in [(" plus ", value.stretch), (" minus ", value.shrink)] {
            if flex.amount == 0 {
                continue;
            }
            text.push_str(keyword);
            text.push_str(&print_scaled(flex.amount));
            text.push_str(match flex.order {
                0 if kind == RegisterKind::Muskip => "mu",
                0 => "pt",
                1 => "fil",
                2 => "fill",
                _ => "filll",
            });
        }
    }
    text
}

pub(super) fn print_scaled(value: i64) -> String {
    let mut result = String::new();
    if value < 0 {
        result.push('-');
    }
    let value = value.abs();
    result.push_str(&(value / UNITY).to_string());
    result.push('.');
    let mut remainder = 10 * (value % UNITY) + 5;
    let mut delta = 10;
    loop {
        if delta > UNITY {
            remainder += UNITY / 2 - 50_000;
        }
        result.push(char::from(b'0' + (remainder / UNITY) as u8));
        remainder = 10 * (remainder % UNITY);
        delta *= 10;
        if remainder <= delta {
            break;
        }
    }
    result
}
