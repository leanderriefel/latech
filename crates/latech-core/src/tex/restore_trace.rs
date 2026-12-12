//! Render current values for assignment and group restoration traces.

use super::boxes::{BoxKind, GlueSign, TexBox};
use super::diagnostics::diagnostic_literal_lf;
use super::dimensions::{measurement_text, print_scaled};
use super::expansion::DisplayToken;
use super::{Primitive, SavedKey, TexEngine};
use crate::{CompileError, Origin};

const MAX_REGISTER: u16 = 32_767;
const INTEGER_PARAMETERS: [&str; 6] = [
    "escapechar",
    "globaldefs",
    "endlinechar",
    "defaulthyphenchar",
    "defaultskewchar",
    "newlinechar",
];

impl TexEngine<'_> {
    pub(super) fn report_equivalent(
        &mut self,
        key: SavedKey,
        action: &'static str,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let escape = self.escape_prefix();
        let equivalent = match key {
            SavedKey::Meaning(key) => {
                let token = key.token();
                let name = self.converted_write_token(token, false, false);
                let value = self.describe_meaning(token, true)?;
                format!("{name}={value}")
            }
            SavedKey::Count(index) => {
                let name =
                    self.equivalent_name(&escape, "count", index, |primitive| match primitive {
                        Primitive::Parameter(command) => command.integer_index() == Some(index),
                        Primitive::Runtime(command) => command.parameter() == Some(index),
                        _ => false,
                    });
                format!("{name}={}", self.count_value(index))
            }
            SavedKey::Toks(index) => {
                let name = self.token_register_name(&escape, index);
                let mut text = format!("{name}=");
                let value = self.tok_value(index);
                self.append_abbreviated_tokens(
                    &mut text,
                    value.iter().map(|token| DisplayToken::Token(token.kind)),
                );
                text
            }
            SavedKey::Measurement(kind, index) => {
                let name =
                    self.equivalent_name(
                        &escape,
                        kind.name(),
                        index,
                        |primitive| match primitive {
                            Primitive::Parameter(command) => {
                                command.measurement_reference() == Some((kind, index))
                            }
                            Primitive::Dimension(command) => {
                                command.parameter_index() == Some(index)
                                    && command.parameter_kind() == kind
                            }
                            _ => false,
                        },
                    );
                format!(
                    "{name}={}",
                    measurement_text(kind, self.measurement_value(kind, index))
                )
            }
            SavedKey::IntegerParameter(index) => {
                format!(
                    "{escape}{}={}",
                    INTEGER_PARAMETERS[index], self.integer_parameters[index]
                )
            }
            SavedKey::Character(table, ch) => {
                let name = table.name();
                let value = self.characters.value(table, ch);
                format!("{escape}{name}{}={value}", ch as u32)
            }
            SavedKey::Catcode(ch) => {
                format!("{escape}catcode{}={}", ch as u32, self.catcode(ch) as u8)
            }
            SavedKey::Sfcode(ch) => format!("{escape}sfcode{}={}", ch as u32, self.sfcode(ch)),
            SavedKey::Parshape => format!("{escape}parshape={}", self.boxes.paragraphs.shape.len()),
            SavedKey::Penalties(kind) => {
                let name = kind.name();
                match &self.boxes.paragraphs.penalties[kind as usize] {
                    None => format!("{escape}{name}=0"),
                    Some(values) => {
                        let mut text = format!("{escape}{name}={} {}", values.len(), values[0]);
                        if values.len() > 1 {
                            text.push_str(&escape);
                            text.push_str("ETC.");
                        }
                        text
                    }
                }
            }
            SavedKey::Font => {
                format!(
                    "current font={escape}{}",
                    self.font_identifier(self.fonts.current)
                )
            }
            SavedKey::MathFamilyFont(family, size) => {
                let name = size.primitive_name();
                let font = self.font_identifier(self.source_math_family_font(family, size));
                format!("{escape}{name}{family}={escape}{font}")
            }
            SavedKey::Box(index) => {
                let value = self.boxes.registers.get(&index);
                let value =
                    value.map_or_else(|| "void".into(), |value| box_description(value, &escape));
                return self.report_traced_diagnostic(
                    format!("{{{action} {escape}box{index}={value}}}"),
                    false,
                    origin,
                );
            }
            SavedKey::MeasurementFont => return Ok(()),
        };
        let equivalent = diagnostic_literal_lf(equivalent, self.integer_parameters[5]);
        self.report_traced_diagnostic(format!("{{{action} {equivalent}}}"), false, origin)
    }

    pub(super) fn token_register_name(&self, escape: &str, index: u16) -> String {
        self.equivalent_name(escape, "toks", index, |primitive| match primitive {
            Primitive::Parameter(command) => command.token_index() == Some(index),
            Primitive::Box(command) => command.token_parameter() == Some(index),
            _ => false,
        })
    }

    fn equivalent_name(
        &self,
        escape: &str,
        register: &str,
        index: u16,
        parameter_matches: impl Fn(Primitive) -> bool,
    ) -> String {
        if index > MAX_REGISTER
            && let Some(&(_, id)) = self
                .primitive_labels
                .iter()
                .find(|&&(primitive, _)| parameter_matches(primitive))
        {
            return format!("{escape}{}", self.name(id));
        }
        format!("{escape}{register}{index}")
    }
}

fn box_description(value: &TexBox, escape: &str) -> String {
    let kind = if value.kind == BoxKind::Horizontal {
        "hbox"
    } else {
        "vbox"
    };
    let mut text = format!(
        "\n{escape}{kind}({}+{})x{}",
        print_scaled(value.height),
        print_scaled(value.depth),
        print_scaled(value.width),
    );
    let glue = value.glue_set;
    if glue.sign != GlueSign::Normal && glue.numerator != 0 && glue.denominator != 0 {
        text.push_str(", glue set ");
        if glue.sign == GlueSign::Shrink {
            text.push_str("- ");
        }
        let ratio = glue.numerator as f64 / glue.denominator as f64;
        if ratio > 20_000.0 {
            text.push('>');
        } else if ratio < -20_000.0 {
            text.push_str("< -");
        }
        text.push_str(&print_scaled(
            (ratio.clamp(-20_000.0, 20_000.0) * 65_536.0).round() as i64,
        ));
        if glue.order != 0 {
            text.push_str("fi");
            for _ in 0..glue.order {
                text.push('l');
            }
        }
    }
    if !value.nodes.is_empty() {
        text.push_str(" []");
    }
    text
}
