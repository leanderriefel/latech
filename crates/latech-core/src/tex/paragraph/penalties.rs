use super::{Command, State};
use crate::tex::format::CaptureProfile;
use crate::tex::format_io::{Decoder, Encoder};
use crate::tex::{MissingNumber, Primitive, SavedKey, SavedValue, TexEngine};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_PENALTIES: usize = 32_767;
const PENALTY_TAG: &[u8; 4] = b"PENS";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::tex) enum PenaltyKind {
    Interline,
    Club,
    Widow,
    DisplayWidow,
}

impl PenaltyKind {
    pub(super) const ALL: [Self; 4] =
        [Self::Interline, Self::Club, Self::Widow, Self::DisplayWidow];

    pub(in crate::tex) fn name(self) -> &'static str {
        match self {
            Self::Interline => "interlinepenalties",
            Self::Club => "clubpenalties",
            Self::Widow => "widowpenalties",
            Self::DisplayWidow => "displaywidowpenalties",
        }
    }
}

impl State {
    fn penalty_at(&self, kind: PenaltyKind, line: usize) -> Option<i64> {
        let values = self.penalties[kind as usize].as_ref()?;
        Some(values[line.min(values.len()) - 1])
    }

    pub(in crate::tex) fn penalty_query(&self, kind: PenaltyKind, index: i64) -> i64 {
        match index {
            ..0 => 0,
            0 => self.penalties[kind as usize]
                .as_ref()
                .map_or(0, |v| v.len() as i64),
            _ => self
                .penalty_at(kind, usize::try_from(index).unwrap_or(usize::MAX))
                .unwrap_or(0),
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn set_paragraph_penalties(
        &mut self,
        kind: PenaltyKind,
        values: Option<Rc<[i64]>>,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.assign_equivalent(
            SavedKey::Penalties(kind),
            global,
            origin,
            values,
            |engine, values| {
                let previous = &engine.boxes.paragraphs.penalties[kind as usize];
                (
                    SavedValue::Penalties(kind, previous.clone()),
                    previous.is_some() || values.is_some(),
                )
            },
            |engine, values| engine.boxes.paragraphs.penalties[kind as usize] = values,
        )
    }

    pub(super) fn assign_paragraph_penalties(
        &mut self,
        kind: PenaltyKind,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        self.consume_optional_equals()?;
        let count = self.scan_integer(origin, MissingNumber::Recover)?;
        let values = if count <= 0 {
            None
        } else {
            if count > MAX_PENALTIES as i64 {
                return Err(self
                    .source_map
                    .error(origin, "paragraph penalty array exceeds 32767 entries"));
            }
            let mut values = Vec::new();
            values.try_reserve_exact(count as usize).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate paragraph penalty array")
            })?;
            for _ in 0..count {
                values.push(self.scan_integer(origin, MissingNumber::Recover)?);
            }
            Some(values.into())
        };
        self.set_paragraph_penalties(kind, values, self.effective_global(global), origin)
    }

    pub(super) fn paragraph_penalty(&self, kind: PenaltyKind, line: usize) -> i64 {
        if let Some(value) = self.boxes.paragraphs.penalty_at(kind, line) {
            return value;
        }
        match (kind, line) {
            (PenaltyKind::Interline, _) => self.count_value(41013),
            (PenaltyKind::Club, 1) => self.count_value(41005),
            (PenaltyKind::Widow, 1) => self.count_value(41006),
            (PenaltyKind::DisplayWidow, 1) => self.count_value(41007),
            _ => 0,
        }
    }
}

// Older captures retain their original primitive set and end after input_bytes.
// Labels survive user redefinitions, so they also identify a saved empty array set.
fn penalty_labels(
    labels: &[(Primitive, u32)],
    names: &crate::ControlNames,
    capture: CaptureProfile,
) -> Result<bool, String> {
    let mut seen = [false; PenaltyKind::ALL.len()];
    for &(primitive, id) in labels {
        if let Primitive::Box(Command::Penalties(kind)) = primitive {
            if capture != CaptureProfile::Profile3
                || seen[kind as usize]
                || names[id as usize] != kind.name()
            {
                return Err("invalid native format paragraph penalty label".into());
            }
            seen[kind as usize] = true;
        }
    }
    if seen.iter().any(|&value| value != seen[0]) {
        return Err("incomplete native format paragraph penalty labels".into());
    }
    Ok(seen[0])
}

impl State {
    pub(in crate::tex) fn encode_penalties(
        &self,
        writer: &mut Encoder,
        labels: &[(Primitive, u32)],
        names: &crate::ControlNames,
        capture: CaptureProfile,
    ) -> Result<(), String> {
        if !penalty_labels(labels, names, capture)? {
            if self.penalties.iter().any(Option::is_some) {
                return Err("native format cannot save unlabelled paragraph penalties".into());
            }
            return Ok(());
        }
        writer.raw(PENALTY_TAG)?;
        for kind in PenaltyKind::ALL {
            let values = self.penalties[kind as usize].as_deref().unwrap_or_default();
            writer.usize(values.len())?;
            for &value in values {
                writer.i64(value)?;
            }
        }
        Ok(())
    }

    pub(in crate::tex) fn decode_penalties(
        &mut self,
        reader: &mut Decoder<'_>,
        labels: &[(Primitive, u32)],
        capture: CaptureProfile,
    ) -> Result<(), String> {
        if !penalty_labels(labels, &reader.source_map.names, capture)? {
            return Ok(());
        }
        if reader.raw(PENALTY_TAG.len())? != PENALTY_TAG {
            return reader.fail("invalid paragraph penalty array tag");
        }
        for kind in PenaltyKind::ALL {
            let count = reader.count(MAX_PENALTIES, 8)?;
            if count > 0 {
                let mut values = reader.vector(count)?;
                for _ in 0..count {
                    values.push(reader.i64()?);
                }
                reader.claim(count * size_of::<i64>() + 2 * size_of::<usize>())?;
                self.penalties[kind as usize] = Some(values.into());
            }
        }
        Ok(())
    }
}
