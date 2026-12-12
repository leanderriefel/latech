//! Bind virtual fonts only when a source instance has no physical map entry.
//! Compile each used (font instance, slot, expansion) to an immutable relative program.
//! The display list and its outer TFM advances stay untouched.
use super::{
    IndexedPdfResource, PdfResource, SourcePaintOptions, SourceRenderData, binding,
    font_map::FontMaps, require_resource,
};
use crate::source::FontBinding;
use latech_core::{
    BinaryInputSource, Origin, PdfInterwordSpaces, ScaledTfm, ShippedGlyphComponent, ShippedItem,
    TexFontSnapshot, TexFontSource, Tfm,
};
use std::{collections::BTreeMap, rc::Rc, slice};

mod packet;
use packet::{LocalFont, Op, VirtualFont};

const MAX_FONTS: usize = 1024;
const MAX_DEPTH: usize = 16;
const MAX_OPS: usize = 1_000_000;
const MAX_MARKS: usize = 262_144;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
enum Ink {
    Glyph {
        font: u16,
        character: char,
        size: i64,
        advance: i64,
    },
    Rule {
        width: i64,
        height: i64,
    },
    Special(Rc<[u8]>),
    MissingGlyph(Rc<str>),
}

#[derive(Clone)]
struct Mark {
    x: i64,
    y: i64,
    ink: Ink,
}

type Program = Rc<[Mark]>;

/// Only root virtual instances reach the display-list cursor.
#[derive(Default)]
pub(crate) struct Packets {
    programs: BTreeMap<u16, BTreeMap<(char, i16), Packet>>,
    pub(crate) local_spaces: BTreeMap<u16, i64>,
}

struct Packet {
    marks: Program,
    glyphs: Box<[(u16, char)]>,
}

struct Instance {
    snapshot: TexFontSnapshot,
    metrics: ScaledTfm,
    virtual_font: Option<Rc<VirtualFont>>,
}

struct Resolver<'a, Load> {
    options: &'a SourcePaintOptions,
    maps: &'a FontMaps,
    indexed: &'a FontMaps,
    load: Load,
    physical: SourceRenderData,
    programs: BTreeMap<String, Option<Rc<VirtualFont>>>,
    metrics: BTreeMap<String, (String, Tfm)>,
    locals: BTreeMap<(String, i64), Rc<Instance>>,
    available: std::ops::RangeInclusive<u16>,
    roots: &'a SourceRenderData,
    compiled: BTreeMap<(u16, u8, i16), Program>,
    active: Vec<(u16, u8, i16)>,
    ops: &'a std::cell::Cell<usize>,
    marks: usize,
    bytes: usize,
}

fn mapped(
    font: &TexFontSnapshot,
    options: &SourcePaintOptions,
    maps: &FontMaps,
    indexed: &FontMaps,
) -> bool {
    binding(&options.font_map, font).is_some()
        || maps.contains(&font.name)
        || indexed.contains(&font.name)
}

pub(super) fn prepare(
    data: &SourceRenderData,
    options: &SourcePaintOptions,
    maps: &FontMaps,
    indexed: &FontMaps,
    load: impl FnMut(PdfResource<'_>) -> Result<Option<BinaryInputSource>, String>,
) -> Result<(Packets, Option<SourceRenderData>), String> {
    let mut packets = Packets::default();
    if data
        .fonts
        .values()
        .all(|font| mapped(font, options, maps, indexed))
    {
        return Ok((packets, None));
    }
    let ops = std::cell::Cell::new(MAX_OPS);
    let mut resolver = Resolver {
        options,
        maps,
        indexed,
        load,
        physical: SourceRenderData {
            fonts: BTreeMap::new(),
            needed: BTreeMap::new(),
        },
        programs: BTreeMap::new(),
        metrics: BTreeMap::new(),
        locals: BTreeMap::new(),
        available: 1..=u16::MAX,
        roots: data,
        compiled: BTreeMap::new(),
        active: Vec::new(),
        ops: &ops,
        marks: MAX_MARKS,
        bytes: MAX_BYTES,
    };
    for (&id, slots) in &data.needed {
        let font = &data.fonts[&id];
        let vf = match &font.source {
            TexFontSource::Metric { .. } => resolver.virtual_font(font)?,
            _ => None,
        };
        let Some(vf) = vf else {
            resolver.physical.fonts.insert(id, font.clone());
            resolver.physical.needed.insert(id, slots.clone());
            continue;
        };
        let TexFontSource::Metric { metrics, .. } = &font.source else {
            unreachable!()
        };
        let instance = Instance {
            snapshot: font.clone(),
            metrics: metrics.scaled(font.size_sp)?,
            virtual_font: Some(vf),
        };
        let mut table = BTreeMap::new();
        for &(ch, expansion) in slots {
            if !(-500..=1000).contains(&expansion) {
                return Err("invalid virtual font expansion".into());
            }
            let code =
                u8::try_from(ch as u32).map_err(|_| "virtual font slot is outside 0..255")?;
            let marks = resolver.compile(&instance, code, expansion)?;
            let glyphs = marks
                .iter()
                .filter_map(|mark| match mark.ink {
                    Ink::Glyph {
                        font, character, ..
                    } => Some((font, character)),
                    _ => None,
                })
                .collect();
            table.insert((ch, expansion), Packet { marks, glyphs });
        }
        packets.programs.insert(id, table);
    }
    for local in resolver.locals.values() {
        let space = local.metrics.fontdimen(2).unwrap_or(0);
        let shrink = local.metrics.fontdimen(4).unwrap_or(0);
        if let Some(minimum) = PdfInterwordSpaces::minimum(space, shrink) {
            packets.local_spaces.insert(local.snapshot.id, minimum);
        }
    }
    Ok((packets, Some(resolver.physical)))
}

fn validate(font: &TexFontSnapshot, checksum: u32, design: i64) -> Result<(), String> {
    let TexFontSource::Metric { metrics, .. } = &font.source else {
        return Err("virtual fonts require TFM metrics".into());
    };
    if metrics.design_size_sp() != design {
        return Err(format!(
            "virtual font design size disagrees with {:?}.tfm",
            font.name
        ));
    }
    if checksum != 0 && metrics.checksum() != 0 && metrics.checksum() != checksum {
        return Err(format!(
            "virtual font checksum disagrees with {:?}.tfm",
            font.name
        ));
    }
    Ok(())
}

impl<Load> Resolver<'_, Load>
where
    Load: FnMut(PdfResource<'_>) -> Result<Option<BinaryInputSource>, String>,
{
    fn charge(&mut self, n: usize) -> Result<(), String> {
        self.bytes = self
            .bytes
            .checked_sub(n)
            .ok_or("virtual font resources exceed 64 MiB")?;
        Ok(())
    }

    fn virtual_font(&mut self, font: &TexFontSnapshot) -> Result<Option<Rc<VirtualFont>>, String> {
        if mapped(font, self.options, self.maps, self.indexed) {
            return Ok(None);
        }
        let Some(name) = super::font_basename(font) else {
            return Ok(None);
        };
        if !self.programs.contains_key(name) {
            if self.programs.len() >= MAX_FONTS {
                return Err("too many virtual font resources".into());
            }
            let file = format!("{name}.vf");
            let resource = PdfResource::LocalOrIndexed(IndexedPdfResource::VirtualFont(&file));
            let vf = if let Some(source) = (self.load)(resource)? {
                self.charge(source.data.len())?;
                Some(Rc::new(
                    VirtualFont::parse(source.data).map_err(|error| format!("{file}: {error}"))?,
                ))
            } else {
                None
            };
            self.programs.insert(name.to_owned(), vf);
        }
        let vf = self.programs[name].clone();
        if let Some(vf) = &vf {
            validate(font, vf.checksum, vf.design_sp)?;
            if binding(&self.options.encodings, font).is_some()
                || binding(&self.options.unicode_map, font).is_some()
            {
                return Err(format!(
                    "bind encoding and Unicode overrides to the physical fonts of {name}.vf"
                ));
            }
        }
        Ok(vf)
    }

    fn local(&mut self, def: &LocalFont, parent_size: i64) -> Result<Rc<Instance>, String> {
        let size = packet::scale(def.scale as i32, parent_size);
        let key = (def.name.clone(), size);
        if let Some(instance) = self.locals.get(&key) {
            validate(&instance.snapshot, def.checksum, def.design_sp)?;
            return Ok(Rc::clone(instance));
        }
        if self.locals.len() >= MAX_FONTS {
            return Err("virtual fonts exceed 1024 local font instances".into());
        }
        if !self.metrics.contains_key(&def.name) {
            let name = format!("{}.tfm", def.name);
            let resource = PdfResource::LocalOrIndexed(IndexedPdfResource::FontMetric(&name));
            let source = require_resource(resource, (self.load)(resource)?)?;
            self.charge(source.data.len())?;
            let metrics = Tfm::parse(&source.data).map_err(|error| format!("{name}: {error}"))?;
            self.metrics
                .insert(def.name.clone(), (source.path, metrics));
        }
        let (path, tfm) = &self.metrics[&def.name];
        let metrics = tfm.scaled(size)?;
        // Synthetic font IDs must never intercept an explicit @id binding.
        let id = self
            .available
            .rfind(|id| {
                let key = format!("@{id}");
                !self.roots.fonts.contains_key(id)
                    && !self.options.font_map.contains_key(&key)
                    && !self.options.encodings.contains_key(&key)
                    && !self.options.unicode_map.contains_key(&key)
            })
            .ok_or("no available font ID for a virtual font")?;
        let snapshot = TexFontSnapshot {
            id,
            name: def.name.clone(),
            identifier: def.name.clone(),
            size_sp: size,
            design_size_sp: tfm.design_size_sp(),
            source: TexFontSource::Metric {
                path: path.clone(),
                metrics: tfm.clone(),
            },
        };
        validate(&snapshot, def.checksum, def.design_sp)?;
        let virtual_font = self.virtual_font(&snapshot)?;
        let instance = Rc::new(Instance {
            snapshot,
            metrics,
            virtual_font,
        });
        self.locals.insert(key, Rc::clone(&instance));
        Ok(instance)
    }

    fn compile(
        &mut self,
        instance: &Instance,
        slot: u8,
        expansion: i16,
    ) -> Result<Program, String> {
        let font = &instance.snapshot;
        let key = (font.id, slot, expansion);
        if let Some(program) = self.compiled.get(&key) {
            return Ok(Rc::clone(program));
        }
        let vf = instance.virtual_font.as_ref().expect("virtual instance");
        if self.active.len() >= MAX_DEPTH || self.active.contains(&key) {
            return Err(format!(
                "recursive or deeply nested virtual font {:?} slot {slot}",
                font.name
            ));
        }
        let width = instance
            .metrics
            .tfm()
            .glyph(slot)
            .ok_or("virtual slot missing from TFM")?
            .width_fix;
        self.active.push(key);
        let mut out = Vec::new();
        vf.execute(slot, width, font.size_sp, self.ops, |op| {
            let (mark, advance) = match op {
                Op::Glyph {
                    font: def,
                    slot,
                    x,
                    y,
                } => {
                    let local = self.local(def, font.size_sp)?;
                    let advance = local
                        .metrics
                        .glyph(slot)
                        .ok_or_else(|| format!("{}.tfm has no slot {slot}", def.name))?
                        .width_sp;
                    // Automatic expansion substitutes the VF's local fonts. Explicit
                    // packet moves and rule dimensions still use the original size.
                    let advance = crate::source::expanded_distance(advance, expansion);
                    if local.virtual_font.is_some() {
                        let program = self.compile(&local, slot, expansion)?;
                        self.reserve(program.len())?;
                        for part in program.iter() {
                            out.push(Mark {
                                x: add(x, part.x)?,
                                y: add(y, part.y)?,
                                ink: part.ink.clone(),
                            });
                        }
                        return Ok(advance);
                    }
                    let face = &local.snapshot;
                    self.physical
                        .fonts
                        .entry(face.id)
                        .or_insert_with(|| face.clone());
                    let character = char::from(slot);
                    self.physical
                        .needed
                        .entry(face.id)
                        .or_default()
                        .insert((character, 0));
                    (
                        Mark {
                            x,
                            y,
                            ink: Ink::Glyph {
                                font: face.id,
                                character,
                                size: face.size_sp,
                                advance,
                            },
                        },
                        advance,
                    )
                }
                Op::Rule {
                    x,
                    y,
                    width,
                    height,
                } => (
                    Mark {
                        x,
                        y,
                        ink: Ink::Rule { width, height },
                    },
                    0,
                ),
                Op::Special { x, y, bytes } => {
                    // Paper selection precedes page geometry and display-list playback.
                    if crate::dvips::paper_arguments(bytes).is_some() {
                        return Err("a virtual font cannot select the document paper size".into());
                    }
                    self.charge(bytes.len())?;
                    (
                        Mark {
                            x,
                            y,
                            ink: Ink::Special(Rc::from(bytes)),
                        },
                        0,
                    )
                }
            };
            self.reserve(1)?;
            out.push(mark);
            Ok(advance)
        })
        .map_err(|error| format!("{}.vf slot {slot}: {error}", font.name))?;
        self.active.pop();
        // Fontinst puts this notice immediately after the fallback rule.
        // Recognize only that complete packet shape. The rule must still paint.
        if let [
            Mark {
                ink: Ink::Rule { .. },
                ..
            },
            Mark { ink: notice, .. },
        ] = out.as_mut_slice()
            && let Ink::Special(bytes) = notice
            && let Some(name) = missing_glyph_name(bytes)
        {
            let message = format!(
                "{}.vf slot {slot}: missing glyph {name:?}, drawing the font's placeholder rule",
                font.name
            );
            *notice = Ink::MissingGlyph(message.into());
        }
        let program: Program = out.into();
        self.compiled.insert(key, Rc::clone(&program));
        Ok(program)
    }

    fn reserve(&mut self, count: usize) -> Result<(), String> {
        self.marks = self
            .marks
            .checked_sub(count)
            .ok_or("virtual font expansion exceeds 262144 stored operations")?;
        Ok(())
    }
}

fn add(a: i64, b: i64) -> Result<i64, String> {
    a.checked_add(b)
        .ok_or_else(|| "virtual font position overflow".into())
}

fn missing_glyph_name(bytes: &[u8]) -> Option<&str> {
    let name = bytes
        .strip_prefix(b"Warning: missing glyph `")?
        .strip_suffix(b"'")?;
    if !(1..=127).contains(&name.len())
        || !name
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(b))
    {
        return None;
    }
    std::str::from_utf8(name).ok()
}

/// Retain the first physical source location of each distinct warning.
/// Collect on preflight only. Component-only packets never reach the cursor.
#[derive(Default)]
pub(crate) struct FontWarnings {
    seen: std::collections::BTreeSet<Rc<str>>,
    pub(crate) notices: Vec<(Origin, Rc<str>)>,
}

impl FontWarnings {
    fn record(&mut self, origin: Origin, message: &Rc<str>) -> Result<(), String> {
        if self.seen.insert(Rc::clone(message)) {
            if self.seen.len() > 256 {
                return Err("more than 256 distinct virtual font warnings".into());
            }
            self.notices.push((origin, Rc::clone(message)));
        }
        Ok(())
    }
}

struct Pending<'a> {
    x: i64,
    y: i64,
    origin: Origin,
    marks: slice::Iter<'a, Mark>,
    text: Option<String>,
    glyphs_left: usize,
    expansion: i16,
}

pub(crate) struct Cursor<'a> {
    items: slice::Iter<'a, ShippedItem>,
    packets: &'a Packets,
    pending: Option<Pending<'a>>,
    placed: Option<ShippedItem>,
    warnings: Option<&'a mut FontWarnings>,
    bindings: &'a BTreeMap<u16, &'a FontBinding<'a>>,
}

impl Packets {
    pub(crate) fn cursor<'a>(
        &'a self,
        items: &'a [ShippedItem],
        bindings: &'a BTreeMap<u16, &'a FontBinding<'a>>,
        warnings: Option<&'a mut FontWarnings>,
    ) -> Cursor<'a> {
        Cursor {
            items: items.iter(),
            packets: self,
            pending: None,
            placed: None,
            warnings,
            bindings,
        }
    }
}

impl Cursor<'_> {
    /// Resolve TeX's original ligature components through their own packets.
    /// A multi-glyph ligature owns its logical text exactly once.
    fn text(&self, font: u16, parts: &[ShippedGlyphComponent]) -> Result<String, String> {
        let mut text = String::new();
        let mut remaining = 256usize;
        for part in parts {
            let packet = self.packets.programs[&font]
                .get(&(part.character, 0))
                .ok_or("missing virtual ligature component")?;
            if packet.glyphs.is_empty() {
                return Err("virtual ligature component has no text-bearing glyph".into());
            }
            for &(font, character) in &packet.glyphs {
                let mapping = self
                    .bindings
                    .get(&font)
                    .and_then(|b| b.glyphs.get(&character))
                    .ok_or("unmapped virtual ligature component")?;
                remaining = remaining
                    .checked_sub(mapping.unicode.encode_utf16().count())
                    .ok_or("virtual ligature exceeds 256 UTF-16 units")?;
                text.push_str(&mapping.unicode);
            }
        }
        Ok(text)
    }

    pub(crate) fn next(&mut self) -> Result<Option<(&ShippedItem, Option<String>)>, String> {
        loop {
            if let Some(pending) = &mut self.pending {
                if let Some(mark) = pending.marks.next() {
                    let x_sp = add(pending.x, mark.x)?;
                    let y_sp = add(pending.y, mark.y)?;
                    let origin = pending.origin;
                    let mut logical = None;
                    let item = match &mark.ink {
                        Ink::Glyph {
                            font,
                            character,
                            size,
                            advance,
                        } => {
                            pending.glyphs_left -= 1;
                            if let Some(text) = &mut pending.text {
                                // Keep the text at its physical position when the packet
                                // divides a ligature (e.g. f + fi) across glyphs. This
                                // prevents extractors inventing gaps within a word.
                                let part = &self.bindings[font].glyphs[character].unicode;
                                logical =
                                    Some(if pending.glyphs_left > 0 && text.starts_with(part) {
                                        text.drain(..part.len()).collect()
                                    } else {
                                        std::mem::take(text)
                                    });
                            }
                            ShippedItem::Glyph {
                                font: *font,
                                character: *character,
                                x_sp,
                                baseline_sp: y_sp,
                                size_sp: *size,
                                advance_sp: *advance,
                                expansion: pending.expansion,
                                components: None,
                                origin,
                            }
                        }
                        Ink::Rule { width, height } => ShippedItem::Rule {
                            x_sp,
                            y_sp,
                            width_sp: *width,
                            height_sp: *height,
                            origin,
                        },
                        Ink::MissingGlyph(message) => {
                            if let Some(warnings) = &mut self.warnings {
                                warnings.record(origin, message)?;
                            }
                            continue;
                        }
                        Ink::Special(payload) => ShippedItem::Special {
                            payload: Rc::clone(payload),
                            x_sp,
                            y_sp,
                            origin,
                        },
                    };
                    return Ok(Some((self.placed.insert(item), logical)));
                }
                self.pending = None;
            }
            let Some(item) = self.items.next() else {
                return Ok(None);
            };
            if !self.packets.programs.is_empty()
                && let ShippedItem::Glyph {
                    font,
                    character,
                    x_sp,
                    baseline_sp,
                    expansion,
                    components,
                    origin,
                    ..
                } = item
                && let Some(table) = self.packets.programs.get(font)
            {
                let program = table
                    .get(&(*character, *expansion))
                    .ok_or("missing virtual glyph program")?;
                if program.glyphs.is_empty() && components.as_ref().is_some_and(|p| !p.is_empty()) {
                    return Err("virtual ligature has no glyph to carry its logical text".into());
                }
                self.pending = Some(Pending {
                    x: *x_sp,
                    y: *baseline_sp,
                    origin: *origin,
                    marks: program.marks.iter(),
                    glyphs_left: program.glyphs.len(),
                    expansion: *expansion,
                    text: components
                        .as_ref()
                        .map(|parts| self.text(*font, parts))
                        .transpose()?,
                });
            } else {
                return Ok(Some((item, None)));
            }
        }
    }
}
