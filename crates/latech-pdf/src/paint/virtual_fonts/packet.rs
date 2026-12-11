//! VF layout and packet semantics follow TeX Live's web2c/vftovp.web.
//! Keep packet bodies in the input buffer and decode only requested slots.

use std::{collections::HashMap, ops::Range, rc::Rc};

const MAX_LOCAL_FONTS: usize = 4096;
const MAX_STACK_DEPTH: usize = 1024;

pub(super) struct VirtualFont {
    pub checksum: u32,
    pub design_sp: i64,
    bytes: Rc<[u8]>,
    fonts: HashMap<u32, LocalFont>,
    default_font: Option<u32>,
    packets: Vec<Option<Packet>>,
}

pub(super) struct LocalFont {
    pub name: String,
    pub checksum: u32,
    pub scale: u32,
    pub design_sp: i64,
}

struct Packet {
    width_fix: i32,
    body: Range<usize>,
}

pub(super) enum Op<'a> {
    Glyph {
        font: &'a LocalFont,
        slot: u8,
        x: i64,
        y: i64,
    },
    Rule {
        x: i64,
        y: i64,
        width: i64,
        height: i64,
    },
    Special {
        x: i64,
        y: i64,
        bytes: &'a [u8],
    },
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let (bytes, rest) = self.0.split_at_checked(len).ok_or("truncated VF data")?;
        self.0 = rest;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn unsigned(&mut self, len: u8) -> Result<u32, String> {
        Ok(self
            .take(usize::from(len))?
            .iter()
            .fold(0, |value, &byte| (value << 8) | u32::from(byte)))
    }

    fn slot(&mut self, len: u8) -> Result<u8, String> {
        let code = self.unsigned(len)?;
        u8::try_from(code).map_err(|_| format!("VF character {code} exceeds 8 bits"))
    }

    fn design_size(&mut self) -> Result<i64, String> {
        let size = self.unsigned(4)? as i32;
        if size < 1 << 20 {
            return Err("VF design size must be at least one point and below 2048 points".into());
        }
        Ok(i64::from(size >> 4))
    }

    fn dimension(&mut self, len: u8, size_sp: i64) -> Result<i64, String> {
        let shift = (4 - len) * 8;
        let fix = ((self.unsigned(len)? as i32) << shift) >> shift;
        if fix.unsigned_abs() >= 1 << 24 {
            return Err("VF dimension out of range".into());
        }
        Ok(scale(fix, size_sp))
    }

    fn local_font(&mut self) -> Result<LocalFont, String> {
        let checksum = self.unsigned(4)?;
        let scale = self.unsigned(4)?;
        if !(1..1 << 24).contains(&scale) {
            return Err("VF local font scale out of range".into());
        }
        let design_sp = self.design_size()?;
        if self.byte()? != 0 {
            return Err("VF local font areas are unsupported".into());
        }
        let len = self.byte()?;
        let name = self.take(usize::from(len))?;
        if name.split(|&b| b == b'.').any(|part| {
            part.is_empty()
                || !part
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"-+_".contains(b))
        }) {
            return Err("unsafe VF local font name".into());
        }
        Ok(LocalFont {
            name: String::from_utf8_lossy(name).into_owned(),
            checksum,
            scale,
            design_sp,
        })
    }
}

// pdfTeX's store_scaled_f discards low bits of sizes >= 2^23 sp before
// multiplying. An arithmetic right shift floors negative displacements too.
pub(super) fn scale(fix: i32, mut size_sp: i64) -> i64 {
    let mut shift = 20;
    while size_sp >= 1 << 23 {
        size_sp >>= 1;
        shift -= 1;
    }
    (i64::from(fix) * size_sp) >> shift
}

#[derive(Default, Clone, Copy)]
struct Registers {
    h: i64,
    v: i64,
    w: i64,
    x: i64,
    y: i64,
    z: i64,
}

fn advance(pos: &mut i64, delta: i64) -> Result<(), String> {
    *pos = pos.checked_add(delta).ok_or("VF position overflow")?;
    Ok(())
}

impl VirtualFont {
    pub(super) fn parse(bytes: Rc<[u8]>) -> Result<Self, String> {
        let mut reader = Reader(&bytes);
        if reader.take(2)? != [247, 202] {
            return Err("invalid VF preamble".into());
        }
        let comment = reader.byte()?;
        reader.take(usize::from(comment))?;
        let checksum = reader.unsigned(4)?;
        let design_sp = reader.design_size()?;
        let mut fonts = HashMap::new();
        let mut default_font = None;
        let mut tag = reader.byte()?;
        while (243..=246).contains(&tag) {
            if fonts.len() >= MAX_LOCAL_FONTS {
                return Err("VF local font limit exceeded".into());
            }
            let id = reader.unsigned(tag - 242)?;
            if fonts.insert(id, reader.local_font()?).is_some() {
                return Err(format!("duplicate VF local font {id}"));
            }
            default_font.get_or_insert(id);
            tag = reader.byte()?;
        }

        let mut packets: Vec<Option<Packet>> = (0..256).map(|_| None).collect();
        while tag <= 242 {
            let (len, slot, width_fix) = if tag == 242 {
                (
                    reader.unsigned(4)? as usize,
                    reader.slot(4)?,
                    reader.unsigned(4)? as i32,
                )
            } else {
                (usize::from(tag), reader.byte()?, reader.unsigned(3)? as i32)
            };
            if !(-(1 << 24)..1 << 24).contains(&width_fix) {
                return Err(format!("VF width out of range for character {slot}"));
            }
            let start = bytes.len() - reader.0.len();
            reader.take(len)?;
            let packet = Packet {
                width_fix,
                body: start..start + len,
            };
            if packets[usize::from(slot)].replace(packet).is_some() {
                return Err(format!("duplicate VF packet for character {slot}"));
            }
            tag = reader.byte()?;
        }
        if tag != 248 || reader.0.iter().any(|&b| b != 248) {
            return Err("invalid VF postamble".into());
        }
        Ok(Self {
            checksum,
            design_sp,
            bytes,
            fonts,
            default_font,
            packets,
        })
    }

    pub(super) fn execute(
        &self,
        slot: u8,
        expected_width_fix: i32,
        size_sp: i64,
        budget: &std::cell::Cell<usize>,
        mut emit: impl FnMut(Op<'_>) -> Result<i64, String>,
    ) -> Result<(), String> {
        let packet = self.packets[usize::from(slot)]
            .as_ref()
            .ok_or_else(|| format!("missing VF packet for character {slot}"))?;
        if packet.width_fix != expected_width_fix {
            return Err(format!(
                "VF packet width disagrees with TFM for character {slot}"
            ));
        }
        if !(1..1 << 27).contains(&size_sp) {
            return Err("VF font size out of range".into());
        }
        let mut reader = Reader(&self.bytes[packet.body.clone()]);
        let mut font = self.default_font.and_then(|id| self.fonts.get(&id));
        let mut r = Registers::default();
        let mut stack = Vec::new();
        while !reader.0.is_empty() {
            budget.set(
                budget
                    .get()
                    .checked_sub(1)
                    .ok_or("VF opcode budget exceeded")?,
            );
            let cmd = reader.byte()?;
            match cmd {
                0..=131 | 133..=136 => {
                    let slot = match cmd {
                        0..=127 => cmd,
                        128..=131 => reader.slot(cmd - 127)?,
                        _ => reader.slot(cmd - 132)?,
                    };
                    let width = emit(Op::Glyph {
                        font: font.ok_or("VF character has no local font")?,
                        slot,
                        x: r.h,
                        y: r.v,
                    })?;
                    if cmd <= 131 {
                        advance(&mut r.h, width)?;
                    }
                }
                132 | 137 => {
                    let height = reader.dimension(4, size_sp)?;
                    let width = reader.dimension(4, size_sp)?;
                    if width > 0 && height > 0 {
                        emit(Op::Rule {
                            x: r.h,
                            y: r.v.checked_sub(height).ok_or("VF rule position overflow")?,
                            width,
                            height,
                        })?;
                    }
                    if cmd == 132 {
                        advance(&mut r.h, width)?;
                    }
                }
                138 => {}
                141 => {
                    if stack.len() >= MAX_STACK_DEPTH {
                        return Err("VF stack depth limit exceeded".into());
                    }
                    stack.push(r);
                }
                142 => r = stack.pop().ok_or("VF stack underflow")?,
                143..=146 => advance(&mut r.h, reader.dimension(cmd - 142, size_sp)?)?,
                147..=151 => {
                    if cmd != 147 {
                        r.w = reader.dimension(cmd - 147, size_sp)?;
                    }
                    advance(&mut r.h, r.w)?;
                }
                152..=156 => {
                    if cmd != 152 {
                        r.x = reader.dimension(cmd - 152, size_sp)?;
                    }
                    advance(&mut r.h, r.x)?;
                }
                157..=160 => advance(&mut r.v, reader.dimension(cmd - 156, size_sp)?)?,
                161..=165 => {
                    if cmd != 161 {
                        r.y = reader.dimension(cmd - 161, size_sp)?;
                    }
                    advance(&mut r.v, r.y)?;
                }
                166..=170 => {
                    if cmd != 166 {
                        r.z = reader.dimension(cmd - 166, size_sp)?;
                    }
                    advance(&mut r.v, r.z)?;
                }
                171..=238 => {
                    let id = if cmd <= 234 {
                        u32::from(cmd - 171)
                    } else {
                        reader.unsigned(cmd - 234)?
                    };
                    font = Some(
                        self.fonts
                            .get(&id)
                            .ok_or_else(|| format!("undefined VF local font {id}"))?,
                    );
                }
                239..=242 => {
                    let len = reader.unsigned(cmd - 238)? as usize;
                    emit(Op::Special {
                        x: r.h,
                        y: r.v,
                        bytes: reader.take(len)?,
                    })?;
                }
                _ => return Err(format!("invalid DVI opcode {cmd} in VF packet")),
            }
        }
        if !stack.is_empty() {
            return Err("unbalanced VF push and pop".into());
        }
        Ok(())
    }
}
