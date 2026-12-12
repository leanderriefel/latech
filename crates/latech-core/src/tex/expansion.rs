//! e-TeX token conversions and scoped execution parameters.

use super::{
    BodyItem, CatCode, Key, Macro, Meaning, Primitive, SavedKey, SavedValue, TexEngine, TexToken,
    TexTokenKind,
};
use crate::{CompileError, Origin};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Expanded,
    Detokenize,
    Unexpanded,
    Meaning,
    Escapechar,
    Globaldefs,
    Endlinechar,
    Defaulthyphenchar,
    Defaultskewchar,
}
impl Command {
    pub(super) fn expandable(self) -> bool {
        matches!(
            self,
            Self::Expanded | Self::Detokenize | Self::Unexpanded | Self::Meaning
        )
    }
    pub(super) fn internal_integer(self) -> bool {
        matches!(
            self,
            Self::Escapechar
                | Self::Globaldefs
                | Self::Endlinechar
                | Self::Defaulthyphenchar
                | Self::Defaultskewchar
        )
    }
    fn index(self) -> usize {
        match self {
            Self::Escapechar => 0,
            Self::Globaldefs => 1,
            Self::Endlinechar => 2,
            Self::Defaulthyphenchar => 3,
            Self::Defaultskewchar => 4,
            _ => unreachable!("integer parameter"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum DisplayToken {
    Token(TexTokenKind),
    Parameter(char, u8),
    Arrow,
}

impl Macro {
    pub(super) fn display_tokens(&self) -> impl Iterator<Item = DisplayToken> + '_ {
        let prefix = self.prefix.iter().copied().map(DisplayToken::Token);
        let parameters = self
            .delimiters
            .iter()
            .enumerate()
            .flat_map(|(i, delimiter)| {
                std::iter::once(DisplayToken::Parameter(self.parameter_chars[i], i as u8))
                    .chain(delimiter.iter().copied().map(DisplayToken::Token))
            });
        let body = self.body.iter().map(|item| match item {
            BodyItem::Token(token) => DisplayToken::Token(token.kind),
            BodyItem::Parameter(index) => DisplayToken::Parameter(
                self.parameter_chars[usize::from(self.params.saturating_sub(1))],
                *index,
            ),
        });
        prefix
            .chain(parameters)
            .chain(std::iter::once(DisplayToken::Arrow))
            .chain(body)
    }
}

impl TexEngine<'_> {
    pub(super) fn register_expansion_primitives(&mut self) {
        for (name, command) in [
            ("expanded", Command::Expanded),
            ("detokenize", Command::Detokenize),
            ("unexpanded", Command::Unexpanded),
            ("meaning", Command::Meaning),
            ("escapechar", Command::Escapechar),
            ("globaldefs", Command::Globaldefs),
            ("endlinechar", Command::Endlinechar),
            ("defaulthyphenchar", Command::Defaulthyphenchar),
            ("defaultskewchar", Command::Defaultskewchar),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Expansion(command)),
            );
        }
    }
    pub(super) fn effective_global(&self, requested: bool) -> bool {
        match self.integer_parameters[1].cmp(&0) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            _ => requested,
        }
    }
    pub(super) fn expansion_integer(&self, command: Command) -> i64 {
        self.integer_parameters[command.index()]
    }
    pub(super) fn assign_expansion_parameter(
        &mut self,
        command: Command,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.consume_optional_equals()?;
        let value = self.read_integer(origin)?;
        self.set_integer_parameter(
            command.index(),
            value,
            self.effective_global(global),
            origin,
        )
    }

    pub(super) fn set_integer_parameter(
        &mut self,
        index: usize,
        value: i64,
        global: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.assign_equivalent(
            SavedKey::IntegerParameter(index),
            global,
            origin,
            value,
            |engine, &value| {
                let previous = engine.integer_parameters[index];
                (
                    SavedValue::IntegerParameter(index, previous),
                    previous != value,
                )
            },
            |engine, value| engine.integer_parameters[index] = value,
        )
    }

    pub(super) fn escape_prefix(&self) -> String {
        diagnostic_escape(self.integer_parameters[0])
    }
    pub(super) fn converted_token(
        &self,
        kind: TexTokenKind,
        control_space: bool,
        double_parameter: bool,
    ) -> String {
        let text = self.converted_write_token(kind, control_space, double_parameter);
        if matches!(
            kind,
            TexTokenKind::Control(_) | TexTokenKind::Font(_) | TexTokenKind::MathCharacter(_)
        ) {
            text
        } else {
            tex_print_text(&text)
        }
    }
    pub(super) fn converted_write_token(
        &self,
        kind: TexTokenKind,
        control_space: bool,
        double_parameter: bool,
    ) -> String {
        let mut text = String::new();
        self.append_write_token(&mut text, kind, control_space, double_parameter);
        text
    }

    pub(super) fn append_write_token(
        &self,
        text: &mut String,
        kind: TexTokenKind,
        control_space: bool,
        double_parameter: bool,
    ) {
        let escape = u8::try_from(self.integer_parameters[0])
            .ok()
            .map(char::from);
        self.append_write_token_with_escape(text, kind, control_space, double_parameter, escape);
    }

    pub(super) fn append_write_token_with_escape(
        &self,
        text: &mut String,
        kind: TexTokenKind,
        control_space: bool,
        double_parameter: bool,
        escape: Option<char>,
    ) {
        match kind {
            TexTokenKind::MathCharacter(code) => {
                text.extend(escape);
                text.push_str(&format!("mathchar\"{code:X}"));
            }
            TexTokenKind::Control(id) => {
                let name = if self.alignments.frozen.end_template == Some(id) {
                    "endtemplate"
                } else {
                    self.name(id)
                };
                text.extend(escape);
                if name.is_empty() {
                    text.push_str("csname");
                    text.extend(escape);
                    text.push_str("endcsname");
                    if control_space {
                        text.push(' ');
                    }
                    return;
                }
                text.push_str(name);
                if control_space
                    && (name.chars().count() > 1
                        || name
                            .chars()
                            .next()
                            .is_some_and(|c| self.catcode(c) == CatCode::Letter))
                {
                    text.push(' ');
                }
            }
            TexTokenKind::Character(c, CatCode::Parameter) if double_parameter => {
                text.push(c);
                text.push(c);
            }
            TexTokenKind::Character(c, _) | TexTokenKind::Active(c) => text.push(c),
            TexTokenKind::Space => text.push(' '),
            TexTokenKind::Font(id) => {
                text.extend(escape);
                text.push_str(self.font_identifier(id));
                if control_space {
                    text.push(' ');
                }
            }
        }
    }
    fn conversion_text(&mut self, text: &str, origin: Origin) -> Result<(), CompileError> {
        if text.len() > 1024 * 1024 {
            return Err(self
                .source_map
                .error(origin, "converted token text exceeds 1 MiB"));
        }
        let tokens = text
            .chars()
            .map(|c| TexToken {
                kind: if c == ' ' {
                    TexTokenKind::Space
                } else {
                    TexTokenKind::Character(c, CatCode::Other)
                },
                origin,
            })
            .collect();
        self.push_replay(tokens, false, origin)
    }
    pub(super) fn expand_conversion(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::Meaning => {
                let token = self
                    .next_raw_normal()?
                    .ok_or_else(|| self.source_map.error(origin, "missing token after meaning"))?;
                let text = if self.raw_noexpand {
                    format!("{}relax", self.escape_prefix())
                } else {
                    let mut text = self.token_meaning(token.kind)?;
                    if let Some(mark) = self.mark_meaning(token.kind, origin)? {
                        text.push(':');
                        text.push_str(&mark);
                    }
                    text
                };
                self.conversion_text(&text, origin)
            }
            Command::Expanded | Command::Detokenize | Command::Unexpanded => {
                self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
                    engine.convert_token_list(command, origin)
                })
            }
            _ => Err(self
                .source_map
                .error(origin, "integer parameter is not expandable")),
        }
    }
    pub(super) fn scan_conversion_open(&mut self, origin: Origin) -> Result<(), CompileError> {
        let open = loop {
            let token = self
                .next_nonspace_expanded()?
                .ok_or_else(|| self.source_map.error(origin, "missing conversion argument"))?;
            if !self.raw_noexpand
                && !matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                break token;
            }
        };
        if !matches!(open.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            return Err(self
                .source_map
                .error(open.origin, "conversion requires a braced token list"));
        }
        Ok(())
    }

    fn convert_token_list(&mut self, command: Command, origin: Origin) -> Result<(), CompileError> {
        self.scan_conversion_open(origin)?;
        if command == Command::Expanded {
            let tokens = self.collect_live_expanded_list(origin, true, "expanded token list")?;
            self.push_replay(tokens, false, origin)
        } else {
            let mut tokens = self.read_body(origin)?;
            if command == Command::Detokenize {
                let mut text = String::new();
                for token in tokens {
                    self.append_write_token(&mut text, token.kind, true, true);
                    if text.len() > 1024 * 1024 {
                        return Err(self
                            .source_map
                            .error(origin, "converted token text exceeds 1 MiB"));
                    }
                }
                self.conversion_text(&text, origin)
            } else {
                let frozen = self.collecting_definition_tokens();
                if frozen && !self.literal_collection {
                    let mut escaped = Vec::with_capacity(tokens.len());
                    for token in tokens {
                        if matches!(token.kind, TexTokenKind::Character(_, CatCode::Parameter)) {
                            escaped.push(token);
                        }
                        escaped.push(token);
                    }
                    tokens = escaped;
                }
                self.extra_replay_shared(tokens.into(), frozen, origin)
            }
        }
    }

    pub(super) fn append_display_token(&self, text: &mut String, token: DisplayToken) {
        match token {
            DisplayToken::Token(kind) => {
                text.push_str(&self.converted_write_token(kind, true, true));
            }
            DisplayToken::Parameter(marker, index) => {
                text.push(marker);
                text.push(char::from(b'1' + index));
            }
            DisplayToken::Arrow => text.push_str("->"),
        }
    }

    /// TeX tests its tally before printing a token, so the last complete token
    /// can push the displayed list past 32 characters.
    pub(super) fn append_abbreviated_tokens(
        &self,
        text: &mut String,
        tokens: impl IntoIterator<Item = DisplayToken>,
    ) {
        let mut tally = 0;
        for token in tokens {
            if tally >= 32 {
                text.push_str(&self.escape_prefix());
                text.push_str("ETC.");
                break;
            }
            let start = text.len();
            self.append_display_token(text, token);
            tally += self.diagnostic_print_width(&text[start..]);
        }
    }

    pub(super) fn token_meaning(&self, kind: TexTokenKind) -> Result<String, CompileError> {
        self.describe_meaning(kind, false)
    }

    pub(super) fn describe_meaning(
        &self,
        kind: TexTokenKind,
        abbreviate: bool,
    ) -> Result<String, CompileError> {
        let key = match kind {
            TexTokenKind::Control(id) => Some(Key::Control(id)),
            TexTokenKind::Active(c) => Some(Key::Active(c)),
            _ => None,
        };
        let escape = self.escape_prefix();
        Ok(match key.and_then(|key| self.bindings.get(&key)) {
            Some(Meaning::Macro(value)) => {
                let mut text = String::new();
                if value.protected {
                    text.push_str(&escape);
                    text.push_str("protected");
                }
                if value.long {
                    text.push_str(&escape);
                    text.push_str("long");
                }
                if value.outer {
                    text.push_str(&escape);
                    text.push_str("outer");
                }
                if value.protected || value.long || value.outer {
                    text.push(' ');
                }
                text.push_str("macro:");
                if abbreviate {
                    self.append_abbreviated_tokens(&mut text, value.display_tokens());
                } else {
                    for token in value.display_tokens() {
                        self.append_display_token(&mut text, token);
                        if text.len() > 1024 * 1024 {
                            return Err(CompileError {
                                span: value.definition.span,
                                message: "macro meaning exceeds 1 MiB".into(),
                                notes: Vec::new(),
                            });
                        }
                    }
                }
                text
            }
            Some(Meaning::Primitive(Primitive::NoexpandRelax)) => format!("{escape}relax"),
            Some(Meaning::Primitive(super::alignments::END_TEMPLATE)) => {
                format!("{escape}outer endtemplate:")
            }
            Some(Meaning::Primitive(super::alignments::ENDV)) => "end of alignment template".into(),
            Some(Meaning::Primitive(primitive)) => {
                let id = self
                    .primitive_labels
                    .iter()
                    .find(|(p, _)| p == primitive)
                    .map(|(_, id)| *id)
                    .ok_or_else(|| {
                        self.source_map.error(
                            self.source_map.main_origin(),
                            "primitive has no registered diagnostic label",
                        )
                    })?;
                format!("{escape}{}", self.name(id))
            }
            Some(Meaning::CountRegister(index)) => format!("{escape}count{index}"),
            Some(Meaning::TokenRegister(index)) => format!("{escape}toks{index}"),
            Some(Meaning::MeasurementRegister(kind, index)) => {
                format!("{escape}{}{index}", kind.name())
            }
            Some(Meaning::CharacterCode(value)) => format!("{escape}char\"{value:X}"),
            Some(Meaning::Font(id)) => format!("select font {}", self.font_description(*id)),
            Some(Meaning::MathCharacter(value)) => format!("{escape}mathchar\"{value:X}"),
            None | Some(Meaning::Undefined) if key.is_some() => "undefined".into(),
            value => {
                let token = match value {
                    Some(Meaning::Token(token)) => *token,
                    _ => kind,
                };
                match token {
                    TexTokenKind::Space => "blank space  ".into(),
                    TexTokenKind::Character(c, category) => format!(
                        "{} {}",
                        match category {
                            CatCode::BeginGroup => "begin-group character",
                            CatCode::EndGroup => "end-group character",
                            CatCode::MathShift => "math shift character",
                            CatCode::AlignmentTab => "alignment tab character",
                            CatCode::Parameter => "macro parameter character",
                            CatCode::Superscript => "superscript character",
                            CatCode::Subscript => "subscript character",
                            CatCode::Letter => "the letter",
                            _ => "the character",
                        },
                        c
                    ),
                    TexTokenKind::Control(id) => {
                        if self.name(id) == " " {
                            format!("{escape} ")
                        } else {
                            format!("native command {escape}{}", self.name(id))
                        }
                    }
                    TexTokenKind::Active(c) => format!("native active character {c}"),
                    TexTokenKind::Font(id) => format!("select font {}", self.font_description(id)),
                    TexTokenKind::MathCharacter(value) => format!("{escape}mathchar\"{value:X}"),
                }
            }
        })
    }
}

fn tex_print_character(c: char) -> String {
    if c.is_ascii() && ((c as u32) < 32 || c as u32 == 127) {
        let byte = c as u8;
        format!(
            "^^{}",
            char::from(if byte < 64 { byte + 64 } else { byte - 64 })
        )
    } else {
        c.to_string()
    }
}
fn tex_print_text(text: &str) -> String {
    text.chars().map(tex_print_character).collect()
}

pub(super) fn diagnostic_escape(value: i64) -> String {
    u8::try_from(value)
        .ok()
        .map(char::from)
        .map_or_else(String::new, |c| c.to_string())
}
