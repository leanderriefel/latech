//! Small execution primitives shared by the source kernel and TeX scanner.
//!
//! Integer expressions retain their TeX distinction from expandable commands:
//! `\numexpr` is an internal integer, evaluated by an integer scanner, while
//! `\number` and `\the` turn its value into character tokens.

use super::{
    BodyItem, CatCode, InputFrame, Key, MAX_EXPANSION_DEPTH, MAX_TEX_INTEGER, Macro, Meaning,
    MissingNumber, Primitive, SavedKey, SavedValue, TexEngine, TexToken, TexTokenKind,
};
use crate::{CompileError, Origin};
use std::rc::Rc;

const MAX_EXPRESSION_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Newif,
    Numexpr,
    Romannumeral,
    String,
    Char,
    Chardef,
    Countdef,
    Futurelet,
    Toks,
    Newtoks,
    Toksdef,
    Newcounter,
    Setcounter,
    Addtocounter,
    Stepcounter,
    Value,
    Arabic,
    Roman,
    RomanUpper,
    Alph,
    AlphUpper,
    Errmessage,
    Message,
    Ignorespaces,
    Show,
    Showthe,
    Showtokens,
    Showbox,
    Showlists,
}

impl Command {
    pub(super) fn expandable(self) -> bool {
        matches!(
            self,
            Self::Romannumeral
                | Self::String
                | Self::Value
                | Self::Arabic
                | Self::Roman
                | Self::RomanUpper
                | Self::Alph
                | Self::AlphUpper
        )
    }

    pub(super) fn assignment(self) -> bool {
        matches!(
            self,
            Self::Chardef | Self::Countdef | Self::Futurelet | Self::Toks | Self::Toksdef
        )
    }

    pub(super) fn internal_integer(self) -> bool {
        matches!(self, Self::Numexpr)
    }

    pub(super) fn executable(self) -> bool {
        !self.expandable() && !self.internal_integer()
    }
}

impl TexEngine<'_> {
    pub(super) fn tok_meaning(&self, kind: TexTokenKind) -> Option<u16> {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(ch) => Key::Active(ch),
            _ => return None,
        };
        match self.bindings.get(&key) {
            Some(Meaning::TokenRegister(index)) => Some(*index),
            Some(Meaning::Primitive(Primitive::Parameter(command))) => command.token_index(),
            Some(Meaning::Primitive(Primitive::Box(command))) => command.token_parameter(),
            _ => None,
        }
    }

    pub(super) fn tok_value(&self, index: u16) -> Rc<[TexToken]> {
        self.toks
            .get(&index)
            .cloned()
            .unwrap_or_else(|| Rc::from([]))
    }

    pub(super) fn read_token_index(
        &mut self,
        origin: Origin,
        missing_number: MissingNumber,
    ) -> Result<u16, CompileError> {
        let value = self.scan_integer(origin, missing_number)?;
        u16::try_from(value)
            .ok()
            .filter(|index| *index <= 32767)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "\\toks register index must be 0..32767")
            })
    }

    pub(super) fn assign_toks(
        &mut self,
        index: u16,
        global: bool,
        target: TexToken,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        self.consume_optional_equals()?;
        let first = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing token register value")
            })?;
            if !self.raw_noexpand
                && !matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                break token;
            }
        };
        let value = if let Some(source) = self.tok_meaning(first.kind) {
            self.tok_value(source)
        } else if self.primitive_meaning(first.kind) == Some(Primitive::Extra(Command::Toks)) {
            let source = self.read_token_index(first.origin, MissingNumber::Fatal)?;
            self.tok_value(source)
        } else if matches!(first.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
            // TeX expands while seeking the opening group, then stores the
            // balanced body exactly as tokenized, including parameter tokens.
            let (mut body, closing) = self.scan_restricted(
                super::outer::ScannerStatus::Storing { interrupted: false },
                origin,
                |engine| {
                    let mut body = Vec::new();
                    let closing = engine.scan_body_tokens(origin, false, |engine, token, _| {
                        if engine.take_text_interruption() {
                            engine.recover_forbidden_text(target.kind, token, &body)?;
                            body.push(TexToken {
                                kind: TexTokenKind::Space,
                                origin: token.origin,
                            });
                        } else {
                            body.push(token);
                        }
                        Ok(())
                    })?;
                    Ok((body, closing))
                },
            )?;
            // TeX wraps a nonempty freshly scanned output routine in literal
            // brace tokens. Copying an existing internal list does not wrap
            // again, and an empty output list remains empty.
            if index == super::parameters::OUTPUT_ROUTINE && !body.is_empty() {
                body.try_reserve(2).map_err(|_| {
                    self.source_map
                        .error(origin, "could not allocate output-routine token list")
                })?;
                body.insert(
                    0,
                    TexToken {
                        kind: TexTokenKind::Character('{', CatCode::BeginGroup),
                        origin: first.origin,
                    },
                );
                body.push(TexToken {
                    kind: TexTokenKind::Character('}', CatCode::EndGroup),
                    origin: closing.origin,
                });
            }
            body.into()
        } else {
            return Err(self.source_map.error(
                first.origin,
                "token register assignment requires a group or another token register",
            ));
        };
        self.assign_tok_value(index, value, global);
        Ok(())
    }

    pub(super) fn assign_tok_value(&mut self, index: u16, value: Rc<[TexToken]>, global: bool) {
        let global = self.effective_global(global);
        self.save_equivalent(SavedKey::Toks(index), global, |engine| {
            let previous = engine.tok_value(index);
            let unchanged =
                Rc::ptr_eq(&previous, &value) || (previous.is_empty() && value.is_empty());
            (!unchanged).then_some(SavedValue::Toks(index, previous))
        });
        self.toks.insert(index, value);
    }

    pub(super) fn expand_the(&mut self, origin: Origin) -> Result<(), CompileError> {
        let Some((first, _)) = self.next_expanded_token()? else {
            return Err(self
                .source_map
                .error(origin, "missing internal value after \\the"));
        };
        if self.raw_noexpand {
            self.recover_invalid_internal_quantity(
                first,
                "noexpanded control sequence is not an internal value after \\the",
            )?;
            return self.push_decimal(0, origin);
        }
        let register = if let Some(index) = self.tok_meaning(first.kind) {
            Some(index)
        } else if self.primitive_meaning(first.kind) == Some(Primitive::Extra(Command::Toks)) {
            Some(self.read_token_index(first.origin, MissingNumber::Fatal)?)
        } else {
            None
        };
        if let Some(index) = register {
            let mut tokens = self.tok_value(index);
            let frozen = self.collecting_definition_tokens();
            if frozen
                && !self.literal_collection
                && tokens.iter().any(|token| {
                    matches!(token.kind, TexTokenKind::Character(_, CatCode::Parameter))
                })
            {
                // \the copies token-list parameters literally into an edef;
                // they are not references to the macro currently being built.
                // The body's final parser represents literal # as a ## pair.
                let mut escaped = Vec::with_capacity(tokens.len());
                for token in tokens.iter().copied() {
                    if matches!(token.kind, TexTokenKind::Character(_, CatCode::Parameter)) {
                        escaped.push(token);
                    }
                    escaped.push(token);
                }
                tokens = escaped.into();
            }
            self.extra_replay_shared(tokens, frozen, origin)
        } else if self.expand_font_value(first)? {
            Ok(())
        } else if self.recover_improper_auxiliary(first)? {
            self.push_decimal(0, origin)
        } else if let Some((kind, value)) = self.internal_measurement(first, origin)? {
            self.push_measurement(kind, value, origin)
        } else {
            let value = self.read_internal_integer(first, origin)?;
            self.push_decimal(value, origin)
        }
    }

    pub(super) fn extra_replay_shared(
        &mut self,
        tokens: Rc<[TexToken]>,
        frozen: bool,
        origin: Origin,
    ) -> Result<(), CompileError> {
        self.unproductive_expansions += 1;
        if self.unproductive_expansions > super::MAX_UNPRODUCTIVE_EXPANSIONS {
            return Err(self.source_map.error(
                origin,
                "unproductive token-register expansion limit exceeded",
            ));
        }
        if tokens.is_empty() {
            return Ok(());
        }
        let needed = 1 + usize::from(self.lookahead.is_some());
        if self.frames.len() + needed > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "macro expansion depth exceeded"));
        }
        if let Some(pending) = self.lookahead.take() {
            self.frames.push(InputFrame::Replay {
                tokens: Rc::from([pending]),
                index: 0,
                frozen: self.lookahead_frozen,
            });
        }
        self.frames.push(InputFrame::Replay {
            tokens,
            index: 0,
            frozen,
        });
        Ok(())
    }

    pub(super) fn register_extra_primitives(&mut self) {
        for (name, command) in [
            ("newif", Command::Newif),
            ("numexpr", Command::Numexpr),
            ("romannumeral", Command::Romannumeral),
            ("string", Command::String),
            ("char", Command::Char),
            ("chardef", Command::Chardef),
            ("countdef", Command::Countdef),
            ("futurelet", Command::Futurelet),
            ("toks", Command::Toks),
            ("newtoks", Command::Newtoks),
            ("toksdef", Command::Toksdef),
            ("newcounter", Command::Newcounter),
            ("setcounter", Command::Setcounter),
            ("addtocounter", Command::Addtocounter),
            ("stepcounter", Command::Stepcounter),
            ("value", Command::Value),
            ("arabic", Command::Arabic),
            ("roman", Command::Roman),
            ("Roman", Command::RomanUpper),
            ("alph", Command::Alph),
            ("Alph", Command::AlphUpper),
            ("errmessage", Command::Errmessage),
            ("message", Command::Message),
            ("ignorespaces", Command::Ignorespaces),
            ("show", Command::Show),
            ("showthe", Command::Showthe),
            ("showtokens", Command::Showtokens),
            ("showbox", Command::Showbox),
            ("showlists", Command::Showlists),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Extra(command)),
            );
            let private = self.intern(&format!("latech@{name}"));
            self.bindings.insert(
                Key::Control(private),
                Meaning::Primitive(Primitive::Extra(command)),
            );
        }
    }

    pub(super) fn execute_extra(
        &mut self,
        command: Command,
        target: TexToken,
        global: bool,
    ) -> Result<(), CompileError> {
        let origin = target.origin;
        if global && !command.assignment() {
            return Err(self.source_map.error(
                origin,
                "global prefix is not supported for this kernel command",
            ));
        }
        match command {
            Command::Show | Command::Showthe | Command::Showtokens => {
                self.execute_show(command, origin)
            }
            Command::Showbox | Command::Showlists => self.execute_list_show(command, origin),
            Command::Ignorespaces => {
                while let Some((token, frozen)) = self.next_expanded_token()? {
                    if token.kind == TexTokenKind::Space {
                        continue;
                    }
                    // TeX reswitches with the temporary relax meaning produced
                    // by noexpand. It consumes that token without expanding it again.
                    if !self.raw_noexpand {
                        // WEB reswitches the current command. Our lookahead
                        // passes through get_next again, so undo its brace
                        // accounting once. A converted alias must resume from
                        // its control identity before resolving its meaning.
                        let backed = self.alignment_back_token(token);
                        self.lookahead = Some(backed);
                        self.lookahead_frozen = frozen && backed.kind == token.kind;
                    }
                    break;
                }
                Ok(())
            }
            Command::Newif => self.extra_newif(origin),
            Command::Char => {
                let value = self.read_integer(origin)?;
                let ch = self.extra_character(value, origin)?;
                self.push_replay(
                    vec![TexToken {
                        kind: TexTokenKind::Character(ch, CatCode::Other),
                        origin,
                    }],
                    true,
                    origin,
                )
            }
            Command::Chardef => {
                let target = self.extra_target("\\chardef", origin)?;
                self.assign_meaning(target, Meaning::Primitive(Primitive::Relax), global);
                self.consume_optional_equals()?;
                let value = self.scan_integer(origin, MissingNumber::Recover)?;
                let ch = self.extra_character(value, origin)?;
                self.assign_meaning(target, Meaning::CharacterCode(ch as u32), global);
                Ok(())
            }
            Command::Countdef => {
                let target = self.extra_target("\\countdef", origin)?;
                self.assign_meaning(target, Meaning::Primitive(Primitive::Relax), global);
                self.consume_optional_equals()?;
                let index = self.read_count_index(origin, MissingNumber::Recover)?;
                self.assign_meaning(target, Meaning::CountRegister(index), global);
                Ok(())
            }
            Command::Futurelet => self.extra_futurelet(origin, global),
            Command::Toks => {
                let index = self.read_token_index(origin, MissingNumber::Fatal)?;
                self.assign_toks(index, global, target)
            }
            Command::Newtoks => {
                let token = self.extra_target_token("\\newtoks", origin)?;
                let target = self.target_key(token, "\\newtoks")?;
                if self.next_toks > 32767 {
                    return Err(self
                        .source_map
                        .error(origin, "token register allocation exhausted"));
                }
                let index = self.next_toks;
                self.next_toks += 1;
                self.assign_meaning(target, Meaning::TokenRegister(index), true);
                self.assign_tok_value(index, Rc::from([]), true);
                Ok(())
            }
            Command::Toksdef => {
                let target = self.extra_target("\\toksdef", origin)?;
                self.assign_meaning(target, Meaning::Primitive(Primitive::Relax), global);
                self.consume_optional_equals()?;
                let index = self.read_token_index(origin, MissingNumber::Recover)?;
                self.assign_meaning(target, Meaning::TokenRegister(index), global);
                Ok(())
            }
            Command::Newcounter => self.extra_newcounter(origin),
            Command::Setcounter | Command::Addtocounter | Command::Stepcounter => {
                self.extra_counter_assignment(command, origin)
            }
            Command::Errmessage => self.execute_errmessage(origin),
            Command::Message => {
                let message = self.extra_message(origin, false)?;
                self.queue_terminal_output(origin, format!("TeX message: {message}"))
            }
            _ => Err(self.source_map.error(
                origin,
                "internal or expandable command used as an assignment",
            )),
        }
    }

    pub(super) fn expand_extra(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        match command {
            Command::String => {
                let token = self.next_raw_normal()?.ok_or_else(|| {
                    self.source_map
                        .error(origin, "missing token after \\string")
                })?;
                let value = self.converted_write_token(token.kind, false, false);
                self.extra_push_string(&value, origin)
            }
            Command::Romannumeral => {
                let value = self.scan_integer(origin, MissingNumber::Recover)?;
                let result = self.extra_roman(value, false, origin)?;
                self.extra_push_string(&result, origin)
            }
            Command::Value => {
                let name = self.extra_name_argument(origin)?;
                self.extra_counter_index(&name, origin)?;
                let id = self.intern(&format!("c@{name}"));
                self.push_replay(
                    vec![TexToken {
                        kind: TexTokenKind::Control(id),
                        origin,
                    }],
                    false,
                    origin,
                )
            }
            Command::Arabic
            | Command::Roman
            | Command::RomanUpper
            | Command::Alph
            | Command::AlphUpper => {
                let name = self.extra_name_argument(origin)?;
                let index = self.extra_counter_index(&name, origin)?;
                let value = self.count_value(index);
                let result = match command {
                    Command::Arabic => value.to_string(),
                    Command::Roman | Command::RomanUpper => {
                        self.extra_roman(value, command == Command::RomanUpper, origin)?
                    }
                    Command::Alph | Command::AlphUpper if value == 0 => String::new(),
                    Command::Alph | Command::AlphUpper if (1..=26).contains(&value) => {
                        let base = if command == Command::AlphUpper {
                            b'A'
                        } else {
                            b'a'
                        };
                        char::from(base + (value - 1) as u8).to_string()
                    }
                    _ => {
                        return Err(self
                            .source_map
                            .error(origin, "alphabetic counter must be in the range 0..26"));
                    }
                };
                self.extra_push_string(&result, origin)
            }
            _ => Err(self
                .source_map
                .error(origin, "unexpandable command used during expansion")),
        }
    }

    pub(super) fn extra_integer_value(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        match command {
            Command::Numexpr => self.extra_numexpr_value(origin),
            _ => Err(self.source_map.error(origin, "expected internal integer")),
        }
    }

    pub(super) fn extra_numexpr_value(&mut self, origin: Origin) -> Result<i64, CompileError> {
        if self.number_depth >= MAX_EXPRESSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "integer expression nesting depth exceeded"));
        }
        let value = self.extra_expression(origin, 0)?;
        if let Some(token) = self.next_nonspace_expanded()?
            && self.primitive_meaning(token.kind) != Some(Primitive::Relax)
        {
            self.unread(token);
        }
        Ok(value)
    }

    fn extra_expression(&mut self, origin: Origin, depth: usize) -> Result<i64, CompileError> {
        let mut result = self.extra_term(origin, depth)?;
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
            let rhs = self.extra_term(origin, depth)?;
            let value = if subtract {
                result.checked_sub(rhs)
            } else {
                result.checked_add(rhs)
            };
            result = self.extra_integer_range(value, token.origin)?;
        }
    }

    fn extra_term(&mut self, origin: Origin, depth: usize) -> Result<i64, CompileError> {
        let mut result = self.extra_factor(origin, depth)?;
        loop {
            let Some(token) = self.next_nonspace_expanded()? else {
                return Ok(result);
            };
            match token.kind {
                TexTokenKind::Character('*', CatCode::Other) => {
                    let rhs = self.extra_factor(origin, depth)?;
                    let operator = self.next_nonspace_expanded()?;
                    if operator.is_some_and(|token| {
                        token.kind == TexTokenKind::Character('/', CatCode::Other)
                    }) {
                        let divisor = self.extra_factor(origin, depth)?;
                        // e-TeX combines a multiplication immediately followed
                        // by division, avoiding an overflowing 31-bit product.
                        result = self.extra_rounded_divide(result * rhs, divisor, token.origin)?;
                    } else {
                        if let Some(operator) = operator {
                            self.unread(operator);
                        }
                        result = self.extra_integer_range(result.checked_mul(rhs), token.origin)?;
                    }
                }
                TexTokenKind::Character('/', CatCode::Other) => {
                    let divisor = self.extra_factor(origin, depth)?;
                    result = self.extra_rounded_divide(result, divisor, token.origin)?;
                }
                _ => {
                    self.unread(token);
                    return Ok(result);
                }
            }
        }
    }

    pub(super) fn extra_factor(
        &mut self,
        origin: Origin,
        depth: usize,
    ) -> Result<i64, CompileError> {
        if depth >= MAX_EXPRESSION_DEPTH || self.number_depth >= MAX_EXPRESSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "integer expression nesting depth exceeded"));
        }
        let mut negative = false;
        let token = loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing integer expression operand")
            })?;
            match token.kind {
                TexTokenKind::Character('+', CatCode::Other) => {}
                TexTokenKind::Character('-', CatCode::Other) => negative = !negative,
                _ => break token,
            }
        };
        let value = if token.kind == TexTokenKind::Character('(', CatCode::Other) {
            // Share the integer scanner's nesting counter so mixing nested
            // parentheses and nested \numexpr calls cannot bypass the bound.
            self.number_depth += 1;
            let value = self.extra_expression(origin, depth + 1);
            self.number_depth -= 1;
            let value = value?;
            let close = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(token.origin, "unclosed integer expression parenthesis")
            })?;
            if close.kind != TexTokenKind::Character(')', CatCode::Other) {
                return Err(self.source_map.error(
                    close.origin,
                    "expected closing parenthesis in integer expression",
                ));
            }
            value
        } else {
            self.unread(token);
            self.read_integer(origin)?
        };
        self.extra_integer_range(
            if negative {
                value.checked_neg()
            } else {
                Some(value)
            },
            token.origin,
        )
    }

    fn extra_integer_range(&self, value: Option<i64>, origin: Origin) -> Result<i64, CompileError> {
        value
            .filter(|value| (-MAX_TEX_INTEGER..=MAX_TEX_INTEGER).contains(value))
            .ok_or_else(|| {
                self.source_map.error(
                    origin,
                    "integer expression overflow (allowed magnitude is 2147483647)",
                )
            })
    }

    fn extra_rounded_divide(
        &self,
        numerator: i64,
        denominator: i64,
        origin: Origin,
    ) -> Result<i64, CompileError> {
        if denominator == 0 {
            return Err(self
                .source_map
                .error(origin, "division by zero in integer expression"));
        }
        let mut value = numerator / denominator;
        let remainder = numerator % denominator;
        if remainder.unsigned_abs() * 2 >= denominator.unsigned_abs() {
            value += if (numerator < 0) == (denominator < 0) {
                1
            } else {
                -1
            };
        }
        self.extra_integer_range(Some(value), origin)
    }

    fn extra_target(&mut self, command: &str, origin: Origin) -> Result<Key, CompileError> {
        let token = self.extra_target_token(command, origin)?;
        self.definition_key(token, command)
    }

    fn extra_target_token(
        &mut self,
        command: &str,
        origin: Origin,
    ) -> Result<TexToken, CompileError> {
        self.next_nonspace_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, format!("missing target after {command}"))
        })
    }

    pub(super) fn extra_character(&self, value: i64, origin: Origin) -> Result<char, CompileError> {
        u32::try_from(value)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| {
                self.source_map
                    .error(origin, "character code is outside Unicode scalar range")
            })
    }

    fn extra_futurelet(&mut self, origin: Origin, global: bool) -> Result<(), CompileError> {
        let target = self.extra_target("\\futurelet", origin)?;
        let first = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing first token after \\futurelet target")
        })?;
        let second = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing lookahead token after \\futurelet target")
        })?;
        let meaning = self.current_raw_meaning(second.kind);
        self.assign_meaning(target, meaning, global);
        self.back_replay(vec![first, second], false, origin)
    }

    fn extra_newif(&mut self, origin: Origin) -> Result<(), CompileError> {
        let token = self.extra_target_token("\\newif", origin)?;
        let target = self.target_key(token, "\\newif")?;
        let Key::Control(id) = target else {
            return Err(self.source_map.error(
                origin,
                "\\newif target must be a control sequence beginning with 'if'",
            ));
        };
        let name = self.name(id).to_owned();
        let Some(base) = name.strip_prefix("if").filter(|name| !name.is_empty()) else {
            return Err(self.source_map.error(
                origin,
                "\\newif target must begin with 'if' and contain a name",
            ));
        };
        self.assign_meaning(target, Meaning::Primitive(Primitive::Iffalse), false);
        let let_id = self.intern("let");
        for (suffix, primitive) in [("true", Primitive::Iftrue), ("false", Primitive::Iffalse)] {
            let name_id = self.intern(&format!("{base}{suffix}"));
            let value_name = if primitive == Primitive::Iftrue {
                "iftrue"
            } else {
                "iffalse"
            };
            let value_id = self.intern(value_name);
            self.assign_meaning(
                Key::Control(name_id),
                Meaning::Macro(Rc::new(Macro {
                    protected: false,
                    outer: false,
                    params: 0,
                    used_parameters: 0,
                    parameter_chars: ['#'; 9],
                    optional_default: None,
                    prefix: Rc::from([]),
                    delimiters: Vec::new(),
                    long: false,
                    body: Rc::from([
                        BodyItem::Token(TexToken {
                            kind: TexTokenKind::Control(let_id),
                            origin,
                        }),
                        BodyItem::Token(TexToken {
                            kind: TexTokenKind::Control(id),
                            origin,
                        }),
                        BodyItem::Token(TexToken {
                            kind: TexTokenKind::Control(value_id),
                            origin,
                        }),
                    ]),
                    definition: origin,
                })),
                false,
            );
        }
        Ok(())
    }

    fn extra_name_argument(&mut self, origin: Origin) -> Result<String, CompileError> {
        let raw = self.scan_argument(origin, true)?;
        let expanded = self.expand_definition(raw.to_vec(), origin)?;
        let mut name = String::new();
        for token in expanded {
            match token.kind {
                TexTokenKind::Character(ch, CatCode::Letter | CatCode::Other) => name.push(ch),
                _ => {
                    return Err(self.source_map.error(
                        token.origin,
                        "counter name must expand to letter or other character tokens",
                    ));
                }
            }
        }
        if name.is_empty() {
            return Err(self
                .source_map
                .error(origin, "counter name must not be empty"));
        }
        Ok(name)
    }

    fn extra_counter_index(&self, name: &str, origin: Origin) -> Result<u16, CompileError> {
        self.name_ids
            .get(&format!("c@{name}"))
            .and_then(|id| self.count_meaning(TexTokenKind::Control(*id)))
            .ok_or_else(|| {
                self.source_map
                    .error(origin, format!("undefined counter '{name}'"))
            })
    }

    fn extra_newcounter(&mut self, origin: Origin) -> Result<(), CompileError> {
        let name = self.extra_name_argument(origin)?;
        if let Some(token) = self.next_nonspace_raw()? {
            if token.kind == TexTokenKind::Character('[', CatCode::Other) {
                return Err(self.source_map.error(
                    token.origin,
                    "parent counter reset relationships are not yet supported",
                ));
            }
            self.unread(token);
        }
        let register_id = self.intern(&format!("c@{name}"));
        if self
            .bindings
            .get(&Key::Control(register_id))
            .is_some_and(|meaning| {
                !matches!(
                    meaning,
                    Meaning::Undefined | Meaning::Primitive(Primitive::Relax)
                )
            })
        {
            return Err(self
                .source_map
                .error(origin, format!("counter '{name}' is already defined")));
        }
        if self.next_count > 32767 {
            return Err(self
                .source_map
                .error(origin, "count register allocation exhausted"));
        }
        let index = self.next_count;
        self.next_count += 1;
        self.assign_meaning(
            Key::Control(register_id),
            Meaning::CountRegister(index),
            true,
        );
        self.assign_count_value(index, 0, true);
        let output_id = self.intern(&format!("the{name}"));
        if self
            .bindings
            .get(&Key::Control(output_id))
            .is_some_and(|meaning| {
                !matches!(
                    meaning,
                    Meaning::Undefined | Meaning::Primitive(Primitive::Relax)
                )
            })
        {
            return self.queue_execution_warning(
                origin,
                format!("command \\the{name} already defined; counter representation preserved"),
            );
        }
        let arabic_id = self.intern("arabic");
        let mut body = vec![
            BodyItem::Token(TexToken {
                kind: TexTokenKind::Control(arabic_id),
                origin,
            }),
            BodyItem::Token(TexToken {
                kind: TexTokenKind::Character('{', CatCode::BeginGroup),
                origin,
            }),
        ];
        body.extend(name.chars().map(|ch| {
            BodyItem::Token(TexToken {
                kind: TexTokenKind::Character(ch, CatCode::Other),
                origin,
            })
        }));
        body.push(BodyItem::Token(TexToken {
            kind: TexTokenKind::Character('}', CatCode::EndGroup),
            origin,
        }));
        self.assign_meaning(
            Key::Control(output_id),
            Meaning::Macro(Rc::new(Macro {
                protected: false,
                outer: false,
                params: 0,
                used_parameters: 0,
                parameter_chars: ['#'; 9],
                optional_default: None,
                prefix: Rc::from([]),
                delimiters: Vec::new(),
                long: false,
                body: body.into(),
                definition: origin,
            })),
            true,
        );
        Ok(())
    }

    fn extra_counter_assignment(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let name = self.extra_name_argument(origin)?;
        let index = self.extra_counter_index(&name, origin)?;
        let operand = if command == Command::Stepcounter {
            1
        } else {
            self.extra_integer_argument(origin)?
        };
        let value = if command == Command::Setcounter {
            Some(operand)
        } else {
            self.count_value(index).checked_add(operand)
        };
        let value = self.extra_integer_range(value, origin)?;
        self.assign_count_value(index, value, true);
        Ok(())
    }

    fn extra_integer_argument(&mut self, origin: Origin) -> Result<i64, CompileError> {
        let raw = self.scan_argument(origin, true)?;
        self.frames.push(InputFrame::Boundary);
        self.push_replay(raw.to_vec(), false, origin)?;
        let value = self.read_integer(origin)?;
        while let Some(token) = self.next_nonspace_expanded()? {
            if self.primitive_meaning(token.kind) != Some(Primitive::Relax) {
                return Err(self
                    .source_map
                    .error(token.origin, "unexpected token in counter value"));
            }
        }
        debug_assert!(matches!(self.frames.last(), Some(InputFrame::Boundary)));
        self.frames.pop();
        self.extra_integer_range(Some(value), origin)
    }

    fn extra_push_string(&mut self, value: &str, origin: Origin) -> Result<(), CompileError> {
        self.push_replay(
            value
                .chars()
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

    pub(super) fn extra_message(
        &mut self,
        origin: Origin,
        raw: bool,
    ) -> Result<String, CompileError> {
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.extra_message_inner(origin, raw)
        })
    }

    fn extra_message_inner(&mut self, origin: Origin, raw: bool) -> Result<String, CompileError> {
        let opening = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing braced message text"))?;
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self
                .source_map
                .error(opening.origin, "message text must begin with a group"));
        }
        let expanded = self.collect_live_expanded_list(origin, true, "message expansion")?;
        let mut message = String::new();
        for token in expanded {
            let printed = if raw {
                self.converted_write_token(token.kind, true, true)
            } else {
                self.converted_token(token.kind, true, true)
            };
            message.push_str(&printed);
            if message.len() > 16_384 {
                return Err(self
                    .source_map
                    .error(origin, "message text exceeds 16384 bytes"));
            }
        }
        Ok(message)
    }

    fn extra_roman(
        &self,
        value: i64,
        uppercase: bool,
        origin: Origin,
    ) -> Result<String, CompileError> {
        if value <= 0 {
            return Ok(String::new());
        }
        if value / 1000 > super::MAX_TOKEN_BUDGET as i64 {
            return Err(self
                .source_map
                .error(origin, "Roman numeral exceeds token budget"));
        }
        let mut result = String::new();
        let mut remaining = value;
        for (number, text) in [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ] {
            while remaining >= number {
                result.push_str(text);
                remaining -= number;
            }
        }
        if uppercase {
            result.make_ascii_uppercase();
        }
        Ok(result)
    }
}
