//! Native physical bitmap bindings. A PK file assigns slots, not Unicode text.
use super::{
    FontProgram, IndexedPdfResource, PaintFont, PdfResource, SourceGlyphMapping,
    SourcePaintOptions, UnicodeMapSource, binding, font_basename, pk, require_resource,
    unicode_overrides,
};
use latech_core::{BinaryInputSource, TexFontSnapshot, Tfm};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(crate) struct BitmapFont {
    pub program: Rc<pk::PkFont>,
    pub resolution: u16,
}

#[derive(Default)]
pub(super) struct Fonts {
    programs: BTreeMap<String, Rc<pk::PkFont>>,
    bytes: usize,
}

pub(super) fn is_pk_path(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        let ext = ext.to_ascii_lowercase();
        ext.strip_suffix("pk")
            .is_some_and(|dpi| dpi.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn find(
    font: &TexFontSnapshot,
    explicit: Option<&str>,
    dpi: i64,
    mut load: impl FnMut(PdfResource<'_>) -> Result<Option<BinaryInputSource>, String>,
) -> Result<Option<BinaryInputSource>, String> {
    if let Some(path) = explicit {
        let resource = PdfResource::Explicit(path);
        return require_resource(resource, load(resource)?).map(Some);
    }
    let Some(name) = font_basename(font) else {
        return Ok(None);
    };
    for file in [format!("{name}.{dpi}pk"), format!("{name}.pk")] {
        if let Some(source) = load(PdfResource::LocalOrIndexed(IndexedPdfResource::BitmapFont(
            &file,
        )))? {
            return Ok(Some(source));
        }
    }
    Ok(None)
}

impl Fonts {
    pub(super) fn bind(
        &mut self,
        font: &TexFontSnapshot,
        metrics: &Tfm,
        needed: &BTreeSet<(char, i16)>,
        options: &SourcePaintOptions,
        resolution: u16,
        mut load: impl FnMut(PdfResource<'_>) -> Result<Option<BinaryInputSource>, String>,
    ) -> Result<Option<PaintFont>, String> {
        let design = metrics.design_size_sp();
        let dpi = font
            .size_sp
            .checked_mul(i64::from(resolution))
            .and_then(|n| n.checked_add(design / 2))
            .ok_or("invalid PK font size")?
            / design;
        let explicit = binding(&options.font_map, font);
        let Some(file) = find(font, explicit, dpi, &mut load)? else {
            if let Some(name) = font_basename(font) {
                return Err(format!(
                    "source font {} ({:?}) has metrics but no explicit visual program binding or matching indexed pdftex.map record. Supply {name}.{dpi}pk or {name}.pk, or bind a font program explicitly",
                    font.id, font.name
                ));
            }
            return Ok(None);
        };
        if binding(&options.encodings, font).is_some() {
            return Err(format!(
                "{:?}: PK fonts cannot use a Type 1 encoding override",
                font.name
            ));
        }
        let program = if let Some(program) = self.programs.get(&file.path) {
            Rc::clone(program)
        } else {
            let program =
                pk::decode(&file.data).map_err(|error| format!("{:?}: {error}", file.path))?;
            self.bytes += program
                .glyphs
                .values()
                .map(|glyph| glyph.bitmap.len() + size_of::<pk::PkGlyph>())
                .sum::<usize>();
            if self.bytes > 64 * 1024 * 1024 {
                return Err("decoded PK resources exceed 64 MiB".into());
            }
            let program = Rc::new(program);
            self.programs.insert(file.path.clone(), Rc::clone(&program));
            program
        };
        if program.design_size_sp != design {
            return Err(format!(
                "{:?}: PK design size disagrees with TFM",
                file.path
            ));
        }
        if program.checksum != 0
            && metrics.checksum() != 0
            && program.checksum != metrics.checksum()
        {
            return Err(format!("{:?}: PK checksum disagrees with TFM", file.path));
        }
        let dots = |ppp: u32| (i64::from(ppp) * 7227 + 3_276_800) / 6_553_600;
        if dpi <= 0 || dots(program.hppp) != dpi || dots(program.vppp) != dpi {
            return Err(format!(
                "{:?}: PK resolution {} by {} dpi disagrees with requested {dpi} dpi",
                file.path,
                dots(program.hppp),
                dots(program.vppp)
            ));
        }
        let overrides = if let Some(path) = binding(&options.unicode_map, font) {
            let resource = PdfResource::Explicit(path);
            unicode_overrides(&require_resource(resource, load(resource)?)?.data)?
        } else {
            BTreeMap::new()
        };
        let mut glyphs = BTreeMap::new();
        for &(character, _) in needed {
            let code = u8::try_from(character)
                .map_err(|_| "PK source characters must be font-local bytes")?;
            let glyph_name = format!("a{code}");
            let unicode = overrides.get(&glyph_name).cloned().unwrap_or_default();
            glyphs.insert(
                character,
                SourceGlyphMapping {
                    glyph_name,
                    unicode,
                },
            );
        }
        Ok(Some(PaintFont {
            width_group: font.id,
            metrics: metrics.clone(),
            program: FontProgram::Bitmap(BitmapFont {
                program,
                resolution,
            }),
            pdftex_unicode: false,
            unicode_map: if glyphs.values().any(|mapping| !mapping.unicode.is_empty()) {
                UnicodeMapSource::Explicit
            } else {
                UnicodeMapSource::None
            },
            no_builtin_to_unicode: false,
            mapped_slots: BTreeSet::new(),
            glyphs,
        }))
    }
}
