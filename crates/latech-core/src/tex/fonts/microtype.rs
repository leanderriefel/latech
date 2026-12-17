//! pdfTeX protrusion and expansion belong to the loaded instance, so aliases
//! share settings and closing a TeX group never restores them.
use super::{Command, FontExpansion, Primitive, TexEngine};
use crate::tex::MissingNumber;
use crate::{CompileError, Origin};

pub(in crate::tex) const PDFTEX_FONT_COMMANDS: [(&str, Primitive); 4] = [
    ("lpcode", Primitive::Font(Command::Code(FontCode::Left))),
    ("rpcode", Primitive::Font(Command::Code(FontCode::Right))),
    (
        "efcode",
        Primitive::Font(Command::Code(FontCode::Expansion)),
    ),
    ("pdffontexpand", Primitive::Font(Command::PdfFontExpand)),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::tex) enum FontCode {
    Left,
    Right,
    Expansion,
}

impl FontCode {
    fn initial(self) -> i16 {
        match self {
            Self::Left | Self::Right => 0,
            Self::Expansion => 1000,
        }
    }

    fn clipped(self, value: i64) -> i16 {
        let minimum = match self {
            Self::Left | Self::Right => -1000,
            Self::Expansion => 0,
        };
        value.clamp(minimum, 1000) as i16
    }
}

type CodeTable = [i16; 256];

#[derive(Clone, Default)]
pub(super) struct Microtype {
    codes: [Option<Box<CodeTable>>; 3],
    expansion: Option<FontExpansion>,
}

impl FontExpansion {
    fn normalized(stretch: i64, shrink: i64, step: i64) -> Result<Self, &'static str> {
        if step <= 0 {
            return Err("font expansion: invalid step");
        }
        let step = step.min(100);
        let stretch = stretch.clamp(0, 1000) / step * step;
        let shrink = shrink.clamp(0, 500) / step * step;
        if stretch == 0 && shrink == 0 {
            return Err("font expansion: invalid limit(s)");
        }
        Ok(Self {
            stretch,
            shrink,
            step,
        })
    }
}

impl TexEngine<'_> {
    pub(super) fn assign_font_code(
        &mut self,
        kind: FontCode,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let id = self.read_font_identity(origin)?;
        let index = self.scan_integer(origin, MissingNumber::Recover)?;
        let code = self.font_character_code(index, origin)?;
        self.consume_optional_equals()?;
        let value = self.scan_integer(origin, MissingNumber::Recover)?;
        let slot = &mut self.fonts.fonts[usize::from(id)].microtype.codes[kind as usize];
        let table = slot.get_or_insert_with(|| Box::new([kind.initial(); 256]));
        table[usize::from(code)] = kind.clipped(value);
        Ok(())
    }

    pub(in crate::tex) fn font_code_value(
        &mut self,
        id: u16,
        kind: FontCode,
        index: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        let code = self.font_character_code(index, origin)?;
        Ok(self.source_font_code(id, kind, code))
    }

    fn source_font_code(&self, id: u16, kind: FontCode, code: u8) -> i64 {
        let table = self
            .fonts
            .fonts
            .get(usize::from(id))
            .and_then(|font| font.microtype.codes[kind as usize].as_ref());
        i64::from(table.map_or(kind.initial(), |table| table[usize::from(code)]))
    }

    pub(in crate::tex) fn source_font_lp_code(&self, id: u16, code: u8) -> i64 {
        self.source_font_code(id, FontCode::Left, code)
    }

    pub(in crate::tex) fn source_font_rp_code(&self, id: u16, code: u8) -> i64 {
        self.source_font_code(id, FontCode::Right, code)
    }

    pub(in crate::tex) fn source_font_ef_code(&self, id: u16, code: u8) -> i64 {
        self.source_font_code(id, FontCode::Expansion, code)
    }

    pub(in crate::tex) fn source_font_expansion(&self, id: u16) -> Option<FontExpansion> {
        self.fonts.fonts.get(usize::from(id))?.microtype.expansion
    }

    pub(super) fn set_font_expansion(&mut self, origin: Origin) -> Result<(), CompileError> {
        let id = self.read_font_identity(origin)?;
        if id == 0 {
            return Err(self
                .source_map
                .error(origin, "font expansion: invalid font identifier"));
        }
        if !self.source_font_is_tfm(id) {
            return Err(self
                .source_map
                .error(origin, "font expansion requires a TFM source font"));
        }
        let stretch = self.scan_integer(origin, MissingNumber::Recover)?;
        let shrink = self.scan_integer(origin, MissingNumber::Recover)?;
        let step = self.scan_integer(origin, MissingNumber::Recover)?;
        let settings = FontExpansion::normalized(stretch, shrink, step)
            .map_err(|error| self.source_map.error(origin, error))?;
        if !self.measurement_keyword("autoexpand", origin)? {
            return Err(self.source_map.error(
                origin,
                r"\pdffontexpand without autoexpand requires separate expanded font files, which are unsupported",
            ));
        }
        if let Some(previous) = self.source_font_expansion(id)
            && previous != settings
        {
            let field = if previous.step != settings.step {
                "expansion step"
            } else if previous.stretch != settings.stretch {
                "stretch limit"
            } else {
                "shrink limit"
            };
            return Err(self.source_map.error(
                origin,
                format!("font expansion: font has been expanded with different {field}"),
            ));
        }
        self.fonts.fonts[usize::from(id)].microtype.expansion = Some(settings);
        Ok(())
    }
}

impl Microtype {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.codes.iter().all(Option::is_none) && self.expansion.is_none()
    }
}
