//! Scoped character tables and category-preserving case conversion.
//!
//! The dense byte tables begin with TeX's INITEX values. A format source can
//! change them through ordinary assignments. Native code limits also allow
//! explicit Unicode scalar mappings in the case tables.

use super::diagnostics::IntegerRangeError;
use super::{
    CatCode, Key, Meaning, Primitive, SavedKey, SavedValue, TexEngine, TexToken, TexTokenKind,
};
use crate::{CompileError, Origin};
use std::collections::HashMap;

const MAX_MATH_CODE: i64 = 0x8000;
const MAX_MATH_CHARACTER: i64 = 0x7fff;
const MAX_DELIMITER_CODE: i64 = 0xff_ffff;
const MAX_UNICODE_CASE_ENTRIES: usize = 0x11_0000 - 0x800 - 256;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Table {
    Lowercase,
    Uppercase,
    Math,
    Delimiter,
}

#[derive(Clone, Copy)]
pub(super) enum CodeTable {
    Category,
    SpaceFactor,
    Character(Table),
}

impl CodeTable {
    pub(super) fn tex_maximum(self) -> i64 {
        match self {
            Self::Category => 15,
            Self::SpaceFactor => 32_767,
            Self::Character(Table::Math) => MAX_MATH_CODE,
            Self::Character(Table::Delimiter) => MAX_DELIMITER_CODE,
            Self::Character(Table::Lowercase | Table::Uppercase) => 255,
        }
    }

    pub(super) fn allows_negative(self) -> bool {
        matches!(self, Self::Character(Table::Delimiter))
    }
}

impl Table {
    fn index(self) -> usize {
        match self {
            Self::Lowercase => 0,
            Self::Uppercase => 1,
            Self::Math => 2,
            Self::Delimiter => 3,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Lowercase => "lccode",
            Self::Uppercase => "uccode",
            Self::Math => "mathcode",
            Self::Delimiter => "delcode",
        }
    }

    fn case_table(self) -> bool {
        matches!(self, Self::Lowercase | Self::Uppercase)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Lccode,
    Uccode,
    Mathcode,
    Delcode,
    Lowercase,
    Uppercase,
    Mathchar,
    Mathchardef,
    Accent,
    Mathaccent,
    Delimiter,
    Radical,
}

impl Command {
    pub(super) fn internal_integer(self) -> bool {
        self.table().is_some()
    }

    pub(super) fn assignment(self) -> bool {
        self.internal_integer() || self == Self::Mathchardef
    }

    pub(super) fn table(self) -> Option<Table> {
        match self {
            Self::Lccode => Some(Table::Lowercase),
            Self::Uccode => Some(Table::Uppercase),
            Self::Mathcode => Some(Table::Math),
            Self::Delcode => Some(Table::Delimiter),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct State {
    bytes: [[i64; 256]; 4],
    unicode_lowercase: HashMap<char, i64>,
    unicode_uppercase: HashMap<char, i64>,
}

#[derive(Clone)]
pub(super) struct LowercaseSnapshot {
    bytes: [char; 256],
    unicode: Vec<(char, char)>,
}

impl LowercaseSnapshot {
    pub(super) fn lowercase_code(&self, character: char) -> Option<char> {
        if (character as u32) <= 255 {
            let code = self.bytes[character as usize];
            return (code != '\0').then_some(code);
        }
        let index = self
            .unicode
            .binary_search_by_key(&character, |&(key, _)| key)
            .ok()?;
        Some(self.unicode[index].1)
    }

    pub(super) fn unicode_count(&self) -> usize {
        self.unicode.len()
    }

    pub(super) fn encode_format(
        &self,
        e: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        for &code in &self.bytes {
            e.char(code)?;
        }
        e.usize(self.unicode.len())?;
        for &(character, code) in &self.unicode {
            e.char(character)?;
            e.char(code)?;
        }
        Ok(())
    }

    pub(super) fn decode_format(
        d: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        let mut bytes = ['\0'; 256];
        for code in &mut bytes {
            *code = d.character_code()?;
        }
        let count = unicode_case_count(d, 8)?;
        let mut unicode = d.vector(count)?;
        let mut previous = '\u{ff}';
        for _ in 0..count {
            let character = d.char()?;
            let code = d.char()?;
            if character <= previous || code == '\0' {
                return d.fail("invalid or unsorted Unicode lowercase snapshot entry");
            }
            unicode.push((character, code));
            previous = character;
        }
        Ok(Self { bytes, unicode })
    }
}

fn unicode_case_count(
    d: &mut super::format_io::Decoder<'_>,
    entry_size: usize,
) -> super::format_io::Result<usize> {
    let count = d.count(MAX_UNICODE_CASE_ENTRIES, entry_size)?;
    if count != 0 && d.code_limits().byte_character_codes() {
        return d.fail("Unicode case table exceeds the saved format limit");
    }
    Ok(count)
}

impl Default for State {
    fn default() -> Self {
        let mut bytes = [[0; 256]; 4];
        bytes[Table::Math.index()] = std::array::from_fn(|code| initial_mathcode(code as u8));
        bytes[Table::Delimiter.index()] = std::array::from_fn(|code| initial_delcode(code as u8));
        for uppercase in b'A'..=b'Z' {
            let lowercase = uppercase + (b'a' - b'A');
            for character in [uppercase, lowercase] {
                bytes[Table::Lowercase.index()][usize::from(character)] = i64::from(lowercase);
                bytes[Table::Uppercase.index()][usize::from(character)] = i64::from(uppercase);
            }
        }
        Self {
            bytes,
            unicode_lowercase: HashMap::new(),
            unicode_uppercase: HashMap::new(),
        }
    }
}

fn initial_mathcode(character: u8) -> i64 {
    i64::from(character)
        + if character.is_ascii_alphabetic() {
            0x7100
        } else if character.is_ascii_digit() {
            0x7000
        } else {
            0
        }
}

fn initial_delcode(character: u8) -> i64 {
    if character == b'.' { 0 } else { -1 }
}

/// Validate tokens while they are executed, before a later closing group can
/// restore their character tables. This is a capture adapter for the current
/// native math profile, not a replacement TeX math parser.
pub(crate) struct NativeMathCapture {
    inline: bool,
    closing: Option<&'static str>,
    pending: MathOperand,
    has_explicit_groups: bool,
}

enum MathOperand {
    None,
    Delimiter,
    Group(LiteralOperand),
    Literal {
        kind: LiteralOperand,
        depth: usize,
        name: String,
    },
    Dimension {
        letters: usize,
        started: bool,
    },
    BracketLiteral,
    BracketLiteralBody,
    ColorArgument,
    ColorModel,
}

#[derive(Clone, Copy)]
enum LiteralOperand {
    Plain,
    Operator,
    Environment { opening: bool },
}

impl NativeMathCapture {
    pub(crate) fn bare() -> Self {
        Self {
            inline: false,
            closing: None,
            pending: MathOperand::None,
            has_explicit_groups: false,
        }
    }

    pub(crate) fn inline() -> Self {
        Self {
            inline: true,
            closing: None,
            pending: MathOperand::None,
            has_explicit_groups: false,
        }
    }

    pub(crate) fn keeps_explicit_groups(&self) -> bool {
        !self.inline || self.closing.is_some()
    }

    pub(crate) fn has_explicit_groups(&self) -> bool {
        self.has_explicit_groups
    }

    pub(crate) fn validate(
        &mut self,
        engine: &TexEngine<'_>,
        token: TexToken,
    ) -> Result<(), CompileError> {
        let command = match token.kind {
            TexTokenKind::Control(id) => Some(engine.name(id)),
            _ => None,
        };
        if self.inline && self.closing.is_none() {
            self.closing = match token.kind {
                TexTokenKind::Character('$', CatCode::MathShift) => Some("$"),
                _ => match command {
                    Some("(") => Some(")"),
                    Some("[") => Some("]"),
                    _ => None,
                },
            };
            return Ok(());
        }

        if matches!(command, Some("begingroup" | "endgroup")) {
            self.has_explicit_groups = true;
            return Ok(());
        }

        match &mut self.pending {
            MathOperand::Literal { kind, depth, name } => {
                match token.kind {
                    TexTokenKind::Character(_, CatCode::BeginGroup) => *depth += 1,
                    TexTokenKind::Character(_, CatCode::EndGroup) => {
                        *depth -= 1;
                        if *depth == 0 {
                            self.pending =
                                if matches!(kind, LiteralOperand::Environment { opening: true })
                                    && name.trim() == "array"
                                {
                                    MathOperand::Group(LiteralOperand::Plain)
                                } else {
                                    MathOperand::None
                                };
                        }
                    }
                    TexTokenKind::Character(c, CatCode::Letter | CatCode::Other)
                        if matches!(kind, LiteralOperand::Environment { .. }) =>
                    {
                        if name.len() < 1024 {
                            name.push(c);
                        }
                    }
                    TexTokenKind::Space if matches!(kind, LiteralOperand::Environment { .. }) => {
                        if name.len() < 1024 {
                            name.push(' ');
                        }
                    }
                    _ => {}
                }
                return Ok(());
            }
            MathOperand::Group(kind) => {
                if token.kind == TexTokenKind::Space
                    || (matches!(kind, LiteralOperand::Operator)
                        && matches!(token.kind, TexTokenKind::Character('*', CatCode::Other)))
                {
                    return Ok(());
                }
                if matches!(token.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                    self.pending = MathOperand::Literal {
                        kind: *kind,
                        depth: 1,
                        name: String::new(),
                    };
                    return Ok(());
                }
                self.pending = MathOperand::None;
            }
            MathOperand::Delimiter => {
                if token.kind == TexTokenKind::Space {
                    return Ok(());
                }
                engine.validate_native_math_delimiter(token)?;
                if matches!(token.kind, TexTokenKind::MathCharacter(_)) {
                    engine.validate_native_math_character(token)?;
                }
                self.pending = MathOperand::None;
                return Ok(());
            }
            MathOperand::Dimension { letters, started } => {
                if token.kind == TexTokenKind::Space && !*started {
                    return Ok(());
                }
                if let TexTokenKind::Character(c, CatCode::Letter | CatCode::Other) = token.kind
                    && (c.is_ascii_alphabetic()
                        || (*letters == 0 && matches!(c, '+' | '-' | '.' | '0'..='9')))
                {
                    *started = true;
                    if c.is_ascii_alphabetic() {
                        *letters += 1;
                        if *letters == 2 {
                            self.pending = MathOperand::None;
                        }
                    }
                    return Ok(());
                }
                self.pending = MathOperand::None;
            }
            MathOperand::BracketLiteral => {
                if token.kind == TexTokenKind::Space {
                    return Ok(());
                }
                if matches!(token.kind, TexTokenKind::Character('[', CatCode::Other)) {
                    self.pending = MathOperand::BracketLiteralBody;
                    return Ok(());
                }
                self.pending = MathOperand::None;
            }
            MathOperand::BracketLiteralBody => {
                if matches!(token.kind, TexTokenKind::Character(']', CatCode::Other)) {
                    self.pending = MathOperand::None;
                }
                return Ok(());
            }
            MathOperand::ColorArgument => match token.kind {
                TexTokenKind::Space => return Ok(()),
                TexTokenKind::Character('[', CatCode::Other) => {
                    self.pending = MathOperand::ColorModel;
                    return Ok(());
                }
                TexTokenKind::Character(_, CatCode::BeginGroup) => {
                    self.pending = MathOperand::Literal {
                        kind: LiteralOperand::Plain,
                        depth: 1,
                        name: String::new(),
                    };
                    return Ok(());
                }
                _ => self.pending = MathOperand::None,
            },
            MathOperand::ColorModel => {
                if matches!(token.kind, TexTokenKind::Character(']', CatCode::Other)) {
                    self.pending = MathOperand::Group(LiteralOperand::Plain);
                }
                return Ok(());
            }
            MathOperand::None => {}
        }

        if self.inline
            && match token.kind {
                TexTokenKind::Character('$', CatCode::MathShift) => self.closing == Some("$"),
                _ => command.is_some() && command == self.closing,
            }
        {
            self.closing = None;
            self.pending = MathOperand::None;
            return Ok(());
        }

        engine.validate_native_math_character(token)?;
        self.pending = match command {
            Some(
                "left" | "right" | "middle" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl"
                | "biggl" | "Biggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm"
                | "biggm" | "Biggm",
            ) => MathOperand::Delimiter,
            Some("color" | "textcolor") => MathOperand::ColorArgument,
            Some("text" | "mbox" | "hspace") => MathOperand::Group(LiteralOperand::Plain),
            Some("operatorname") => MathOperand::Group(LiteralOperand::Operator),
            Some("begin" | "end") => MathOperand::Group(LiteralOperand::Environment {
                opening: command == Some("begin"),
            }),
            Some("kern" | "mkern" | "mskip") => MathOperand::Dimension {
                letters: 0,
                started: false,
            },
            Some("\\" | "cr" | "smash") => MathOperand::BracketLiteral,
            _ => MathOperand::None,
        };
        Ok(())
    }
}

impl State {
    pub(super) fn encode_format(
        &self,
        e: &mut super::format_io::Encoder,
    ) -> super::format_io::Result<()> {
        for table in &self.bytes {
            for &value in table {
                e.i64(value)?;
            }
        }
        for values in [&self.unicode_lowercase, &self.unicode_uppercase] {
            let mut entries: Vec<_> = values.iter().collect();
            entries.sort_unstable_by_key(|&(character, _)| *character);
            e.usize(entries.len())?;
            for (&character, &value) in entries {
                e.char(character)?;
                e.i64(value)?;
            }
        }
        Ok(())
    }

    pub(super) fn decode_format(
        d: &mut super::format_io::Decoder<'_>,
    ) -> super::format_io::Result<Self> {
        let byte_codes = d.code_limits().byte_character_codes();
        let valid_case = |value: i64| {
            if byte_codes {
                u8::try_from(value).is_ok()
            } else {
                u32::try_from(value).ok().and_then(char::from_u32).is_some()
            }
        };
        let mut bytes = [[0; 256]; 4];
        for (index, table) in bytes.iter_mut().enumerate() {
            for value in table {
                *value = d.i64()?;
                let valid = match index {
                    0 | 1 => valid_case(*value),
                    2 => (0..=MAX_MATH_CODE).contains(value),
                    _ => *value <= MAX_DELIMITER_CODE,
                };
                if !valid {
                    return d.fail("invalid character-table value");
                }
            }
        }
        let mut tables = [HashMap::new(), HashMap::new()];
        for values in &mut tables {
            let count = unicode_case_count(d, 12)?;
            // Account for 7/8 load, power-of-two bucket capacity, control
            // bytes, and the mirrored control group, including tiny maps.
            let buckets = if count == 0 {
                0
            } else {
                (count * 8)
                    .div_ceil(7)
                    .checked_next_power_of_two()
                    .ok_or("character-table allocation overflow")?
                    .max(4)
            };
            d.claim(buckets * (std::mem::size_of::<(char, i64)>() + 1) + 16)?;
            values
                .try_reserve(count)
                .map_err(|_| "could not allocate character table")?;
            for _ in 0..count {
                let character = d.char()?;
                let value = d.i64()?;
                if character as u32 <= 255 || value == 0 || !valid_case(value) {
                    return d.fail("invalid Unicode case-table entry");
                }
                if values.insert(character, value).is_some() {
                    return d.fail("duplicate Unicode case-table character");
                }
            }
        }
        let [unicode_lowercase, unicode_uppercase] = tables;
        Ok(Self {
            bytes,
            unicode_lowercase,
            unicode_uppercase,
        })
    }

    pub(super) fn lowercase_code(&self, character: char) -> Option<char> {
        char::from_u32(self.value(Table::Lowercase, character) as u32).filter(|&code| code != '\0')
    }

    pub(super) fn unicode_lowercase_count(&self) -> usize {
        self.unicode_lowercase.len()
    }

    pub(super) fn snapshot_lowercase(&self) -> Result<LowercaseSnapshot, &'static str> {
        let scalar = |value| char::from_u32(value as u32).expect("validated lowercase scalar");
        let bytes = self.bytes[Table::Lowercase.index()].map(scalar);
        let mut unicode = Vec::new();
        unicode
            .try_reserve_exact(self.unicode_lowercase_count())
            .map_err(|_| "could not allocate Unicode lowercase snapshot")?;
        unicode.extend(
            self.unicode_lowercase
                .iter()
                .map(|(&character, &value)| (character, scalar(value))),
        );
        unicode.sort_unstable_by_key(|&(character, _)| character);
        Ok(LowercaseSnapshot { bytes, unicode })
    }

    pub(super) fn value(&self, table: Table, character: char) -> i64 {
        if (character as u32) <= 255 {
            return self.bytes[table.index()][character as usize];
        }
        match table {
            Table::Lowercase => self.unicode_lowercase.get(&character).copied().unwrap_or(0),
            Table::Uppercase => self.unicode_uppercase.get(&character).copied().unwrap_or(0),
            Table::Math | Table::Delimiter => {
                unreachable!("byte-only math and delimiter tables")
            }
        }
    }

    fn set(&mut self, table: Table, character: char, value: i64) {
        if (character as u32) <= 255 {
            self.bytes[table.index()][character as usize] = value;
            return;
        }
        let values = match table {
            Table::Lowercase => &mut self.unicode_lowercase,
            Table::Uppercase => &mut self.unicode_uppercase,
            _ => unreachable!("byte-only math and delimiter tables"),
        };
        if value == 0 {
            values.remove(&character);
        } else {
            values.insert(character, value);
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn register_character_primitives(&mut self) {
        for (name, command) in [
            ("lccode", Command::Lccode),
            ("uccode", Command::Uccode),
            ("mathcode", Command::Mathcode),
            ("delcode", Command::Delcode),
            ("lowercase", Command::Lowercase),
            ("uppercase", Command::Uppercase),
            ("mathchar", Command::Mathchar),
            ("mathchardef", Command::Mathchardef),
            ("accent", Command::Accent),
            ("mathaccent", Command::Mathaccent),
            ("delimiter", Command::Delimiter),
            ("radical", Command::Radical),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Character(command)),
            );
        }
    }

    pub(super) fn execute_character(
        &mut self,
        command: Command,
        origin: Origin,
        global: bool,
    ) -> Result<(), CompileError> {
        if let Some(table) = command.table() {
            let index = self.read_integer(origin)?;
            let character =
                self.character_table_index(CodeTable::Character(table), index, origin)?;
            self.consume_character_equals()?;
            let value = self.read_integer(origin)?;
            let value = self.checked_code_value(CodeTable::Character(table), value, origin)?;
            self.assign_character_table(table, character, value, global, origin)?;
            return Ok(());
        }
        match command {
            Command::Lowercase | Command::Uppercase => {
                let table = if command == Command::Lowercase {
                    Table::Lowercase
                } else {
                    Table::Uppercase
                };
                self.convert_character_case(table, origin)
            }
            Command::Mathchardef => {
                let target = self.next_nonspace_raw()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing control sequence after \\mathchardef")
                })?;
                let key = self.definition_key(target, "\\mathchardef")?;
                // TeX first defines the target as relax, which matters when
                // its previous meaning occurs while scanning the new value.
                self.assign_meaning(key, Meaning::Primitive(Primitive::Relax), global, origin)?;
                self.consume_optional_equals()?;
                let value = self.read_math_character(origin)?;
                self.assign_meaning(key, Meaning::MathCharacter(value), global, origin)
            }
            Command::Mathchar => {
                let value = self.read_math_character(origin)?;
                self.push_replay(
                    vec![TexToken {
                        kind: TexTokenKind::MathCharacter(value),
                        origin,
                    }],
                    false,
                    origin,
                )
            }
            Command::Accent => self.make_text_accent(origin),
            Command::Mathaccent | Command::Delimiter | Command::Radical => {
                // Source math execution consumes these before this fallback.
                // Keep their primitive identity in definitions and snapshots;
                // the native article frontend has a separate math renderer.
                let name = match command {
                    Command::Mathaccent => "mathaccent",
                    Command::Delimiter => "delimiter",
                    Command::Radical => "radical",
                    _ => unreachable!("encoded math primitive"),
                };
                Err(self.source_map.error(
                    origin,
                    format!("encoded TeX primitive \\{name} requires an active source math list"),
                ))
            }
            _ => unreachable!("table commands returned above"),
        }
    }

    pub(super) fn restore_character_table(&mut self, table: Table, character: char, value: i64) {
        self.characters.set(table, character, value);
    }

    fn consume_character_equals(&mut self) -> Result<(), CompileError> {
        if let Some(token) = self.next_nonspace_expanded()?
            && !matches!(token.kind, TexTokenKind::Character('=', CatCode::Other))
        {
            self.unread(token);
        }
        Ok(())
    }

    /// A stable mathchardef value, including native tokens and let snapshots.
    pub(super) fn math_character_meaning(&self, kind: TexTokenKind) -> Option<u16> {
        let key = match kind {
            TexTokenKind::MathCharacter(value) => return Some(value),
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(character) => Key::Active(character),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::MathCharacter(value))
            | Some(Meaning::Token(TexTokenKind::MathCharacter(value))) => Some(*value),
            _ => None,
        }
    }

    /// Reject encoded math until the native Unicode renderer can retain its
    /// class/family/slot identity. Queries and macro execution remain valid.
    pub(crate) fn validate_native_math_character(
        &self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        if let Some(code) = self.math_character_meaning(token.kind) {
            return Err(self.source_map.error(
                token.origin,
                format!(
                    "encoded TeX math character {code:#06X} requires class/family/slot font rendering, which is not implemented"
                ),
            ));
        }
        if let TexTokenKind::Character(character, CatCode::Letter | CatCode::Other) = token.kind
            && let Some(value) = self.character_mathcode(character)
            && i64::from(value) != initial_mathcode(character as u8)
        {
            let feature = if value == 0x8000 {
                "math-active character execution is not implemented in the native math profile"
            } else {
                "encoded TeX math font rendering is not implemented"
            };
            return Err(self.source_map.error(
                token.origin,
                format!("\\mathcode for {character:?} is {value:#06X}; {feature}"),
            ));
        }
        Ok(())
    }

    /// Delcodes affect delimiter scanning, not ordinary math character use.
    pub(crate) fn validate_native_math_delimiter(
        &self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        if let TexTokenKind::Character(character, _) = token.kind
            && let Some(value) = self.character_delcode(character)
            && value != initial_delcode(character as u8)
        {
            return Err(self.source_map.error(
                token.origin,
                format!(
                    "\\delcode for {character:?} is {value}; encoded TeX delimiter font rendering is not implemented"
                ),
            ));
        }
        Ok(())
    }

    pub(crate) fn character_mathcode(&self, character: char) -> Option<u16> {
        ((character as u32) <= 255).then(|| self.characters.value(Table::Math, character) as u16)
    }

    pub(crate) fn character_delcode(&self, character: char) -> Option<i64> {
        ((character as u32) <= 255).then(|| self.characters.value(Table::Delimiter, character))
    }

    pub(super) fn checked_byte_character(
        &mut self,
        value: i64,
        origin: Origin,
    ) -> Result<char, CompileError> {
        if let Ok(code) = u8::try_from(value) {
            return Ok(char::from(code));
        }
        self.recover_integer_range_error(IntegerRangeError::Character(value), origin)?;
        Ok('\0')
    }

    pub(super) fn character_table_index(
        &mut self,
        table: CodeTable,
        value: i64,
        origin: Origin,
    ) -> Result<char, CompileError> {
        if self.byte_character_codes() {
            return self.checked_byte_character(value, origin);
        }
        if let CodeTable::Character(table) = table
            && !table.case_table()
            && u8::try_from(value).is_err()
        {
            return Err(self.source_map.error(
                origin,
                format!("\\{} character index must be 0..255", table.name()),
            ));
        }
        u32::try_from(value)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    match table {
                        CodeTable::Category => "invalid category-code character".into(),
                        CodeTable::SpaceFactor => "invalid sfcode character".into(),
                        CodeTable::Character(table) => {
                            format!(
                                "\\{} character index must be a Unicode scalar",
                                table.name()
                            )
                        }
                    },
                )
            })
    }

    pub(super) fn checked_code_value(
        &mut self,
        table: CodeTable,
        value: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        if value <= table.tex_maximum() && (table.allows_negative() || value >= 0) {
            return Ok(value);
        }
        if self.byte_character_codes() {
            self.recover_invalid_code(table, value, origin)?;
            return Ok(0);
        }
        let message = match table {
            CodeTable::Category => "category number must be 0..15".into(),
            CodeTable::SpaceFactor => "sfcode must be 0..32767".into(),
            CodeTable::Character(Table::Math) => "\\mathcode value must be 0..32768".into(),
            CodeTable::Character(Table::Delimiter) => {
                "\\delcode value must be at most 16777215".into()
            }
            CodeTable::Character(table) => {
                if u32::try_from(value).ok().and_then(char::from_u32).is_some() {
                    return Ok(value);
                }
                format!("\\{} value must be zero or a Unicode scalar", table.name())
            }
        };
        Err(self.source_map.error(origin, message))
    }

    fn assign_character_table(
        &mut self,
        table: Table,
        character: char,
        value: i64,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let global = self.effective_global(global);
        self.assign_equivalent(
            SavedKey::Character(table, character),
            global,
            origin,
            value,
            |engine, &value| {
                let previous = engine.characters.value(table, character);
                (
                    SavedValue::Character(table, character, previous),
                    previous != value,
                )
            },
            |engine, value| engine.characters.set(table, character, value),
        )
    }

    pub(super) fn read_math_character(&mut self, origin: Origin) -> Result<u16, CompileError> {
        let value = self.scan_integer(origin, super::MissingNumber::Recover)?;
        if !(0..=MAX_MATH_CHARACTER).contains(&value) {
            self.recover_integer_range_error(IntegerRangeError::MathCharacter(value), origin)?;
            return Ok(0);
        }
        Ok(value as u16)
    }

    fn convert_character_case(&mut self, table: Table, origin: Origin) -> Result<(), CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.convert_character_case_inner(table, origin)
        })
    }

    fn convert_character_case_inner(
        &mut self,
        table: Table,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let open = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing case-conversion token list")
            })?;
            if self.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                break token;
            }
        };
        if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(open.origin, "case conversion requires a braced token list"));
        }
        // The opening brace is sought with expansion, but its balanced body
        // is scanned without expansion and without opening a runtime group.
        let mut tokens = self.read_body(origin)?;
        for token in &mut tokens {
            let character = match token.kind {
                TexTokenKind::Character(character, _) | TexTokenKind::Active(character) => {
                    character
                }
                TexTokenKind::Space => ' ',
                _ => continue,
            };
            let value = self.characters.value(table, character);
            if value == 0 {
                continue;
            }
            let converted = char::from_u32(value as u32).expect("validated case-table scalar");
            token.kind = match token.kind {
                TexTokenKind::Character(_, category) => {
                    TexTokenKind::Character(converted, category)
                }
                TexTokenKind::Active(_) => TexTokenKind::Active(converted),
                TexTokenKind::Space if converted == ' ' => TexTokenKind::Space,
                TexTokenKind::Space => TexTokenKind::Character(converted, CatCode::Space),
                _ => unreachable!("character token checked above"),
            };
        }
        self.push_replay(tokens, false, origin)
    }
}
