//! Headless TeX xray commands. Reports remain ordered with execution messages.
//! Diagnostic context uses live scanner state, never reconstructed source edits.

use super::primitives::Command;
use super::{
    BodyItem, CatCode, InputFrame, Key, Macro, Meaning, Primitive, TexEngine, TexTokenKind,
};
use crate::{CompileError, Origin};

const MAX_DIAGNOSTIC_BYTES: usize = 1024 * 1024;
const MAX_JOB_DIAGNOSTIC_BYTES: usize = 16 * 1024 * 1024;
const HALF_ERROR_LINE: usize = 50;
const ERROR_LINE: usize = 79;

impl TexEngine<'_> {
    /// TeX show commands continue execution but set error history. Headless
    /// callers may publish completed results and return a diagnostic exit code.
    pub fn diagnostic_count(&self) -> usize {
        self.diagnostic_reports
    }

    pub(super) fn execute_show(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let mut text = String::from("> ");
        match command {
            Command::Show => {
                let token = self
                    .next_raw()?
                    .ok_or_else(|| self.source_map.error(origin, "missing token after \\show"))?;
                if matches!(
                    token.kind,
                    TexTokenKind::Control(_) | TexTokenKind::Active(_)
                ) {
                    text.push_str(&diagnostic_literal_lf(
                        self.converted_token(token.kind, false, false),
                        self.integer_parameters[5],
                    ));
                    text.push('=');
                }
                let meaning = if self.raw_noexpand {
                    let relax = self.intern("relax");
                    self.token_meaning(TexTokenKind::Control(relax))?
                } else {
                    self.token_meaning(token.kind)?
                };
                let mut meaning = diagnostic_literal_lf(meaning, self.integer_parameters[5]);
                let key = match token.kind {
                    TexTokenKind::Control(id) => Some(Key::Control(id)),
                    TexTokenKind::Active(ch) => Some(Key::Active(ch)),
                    _ => None,
                };
                if key.is_some_and(|key| matches!(self.bindings.get(&key), Some(Meaning::Macro(_))))
                    && !self.raw_noexpand
                    && let Some(colon) = meaning.find("macro:")
                {
                    meaning.insert(colon + "macro:".len(), '\n');
                }
                text.push_str(&meaning);
            }
            Command::Showtokens => {
                self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
                    engine.show_token_list(&mut text, origin)
                })?;
            }
            Command::Showthe => self.show_internal_value(&mut text, origin)?,
            _ => unreachable!("xray command"),
        }
        text.push('.');
        text.push('\n');
        self.append_diagnostic_context(&mut text, origin)?;
        if text.len() > MAX_DIAGNOSTIC_BYTES {
            return Err(self
                .source_map
                .error(origin, "TeX diagnostic exceeds 1 MiB"));
        }
        let text = print_diagnostic(
            &text,
            self.integer_parameters[5],
            !self.runtime.native_bootstrap || self.input_mode == super::TexInputMode::ClassicBytes,
        );
        if text.len() > MAX_DIAGNOSTIC_BYTES {
            return Err(self
                .source_map
                .error(origin, "printed TeX diagnostic exceeds 1 MiB"));
        }
        if self.diagnostic_bytes + text.len() > MAX_JOB_DIAGNOSTIC_BYTES {
            return Err(self
                .source_map
                .error(origin, "TeX diagnostics exceed the 16 MiB job budget"));
        }
        self.diagnostic_bytes += text.len();
        self.queue_execution_message(origin, format!("TeX diagnostic: {text}"))?;
        self.diagnostic_reports += 1;
        Ok(())
    }

    fn show_token_list(&mut self, text: &mut String, origin: Origin) -> Result<(), CompileError> {
        loop {
            let token = self.next_nonspace_expanded()?.ok_or_else(|| {
                self.source_map
                    .error(origin, "missing token list after \\showtokens")
            })?;
            if self.raw_noexpand
                || matches!(
                    self.primitive_meaning(token.kind),
                    Some(Primitive::Relax | Primitive::NoexpandRelax)
                )
            {
                continue;
            }
            if !matches!(token.kind, TexTokenKind::Character(_, CatCode::BeginGroup)) {
                return Err(self
                    .source_map
                    .error(token.origin, "\\showtokens requires a braced token list"));
            }
            break;
        }
        for token in self.read_body(origin)? {
            self.append_diagnostic_output_token(text, token.kind, origin)?;
        }
        Ok(())
    }

    fn append_diagnostic_token(
        &self,
        text: &mut String,
        token: TexTokenKind,
        origin: Origin,
    ) -> Result<(), CompileError> {
        text.push_str(&self.converted_token(token, true, true));
        if text.len() > MAX_DIAGNOSTIC_BYTES {
            return Err(self
                .source_map
                .error(origin, "TeX diagnostic exceeds 1 MiB"));
        }
        Ok(())
    }

    fn append_diagnostic_output_token(
        &self,
        text: &mut String,
        token: TexTokenKind,
        origin: Origin,
    ) -> Result<(), CompileError> {
        // Real output recognizes newlinechar before its nonprintable-byte
        // representation. Pseudoprinted context has a different selector.
        text.push_str(&diagnostic_literal_lf(
            self.converted_write_token(token, true, true),
            self.integer_parameters[5],
        ));
        if text.len() > MAX_DIAGNOSTIC_BYTES {
            return Err(self
                .source_map
                .error(origin, "TeX diagnostic exceeds 1 MiB"));
        }
        Ok(())
    }

    fn show_internal_value(
        &mut self,
        text: &mut String,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let first = self.next_nonspace_expanded()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing internal value after \\showthe")
        })?;
        if self.raw_noexpand {
            return Err(self
                .source_map
                .error(first.origin, "expected an internal value after \\showthe"));
        }
        let register = if let Some(index) = self.tok_meaning(first.kind) {
            Some(index)
        } else if self.primitive_meaning(first.kind) == Some(Primitive::Extra(Command::Toks)) {
            Some(self.read_token_index(first.origin)?)
        } else {
            None
        };
        if let Some(index) = register {
            for token in self.tok_value(index).iter() {
                self.append_diagnostic_output_token(text, token.kind, origin)?;
            }
        } else if self.font_meaning(first.kind).is_some()
            || matches!(
                self.primitive_meaning(first.kind),
                Some(Primitive::Font(
                    super::fonts::Command::Font | super::fonts::Command::MathFamily(_)
                ))
            )
        {
            // TeX's internal-value scanner backs up and rereads the font
            // reference, including a family reference's integer index.
            self.unread(first);
            let id = self.read_font_identity(origin)?;
            self.append_diagnostic_token(text, TexTokenKind::Font(id), origin)?;
        } else if let Some((kind, value)) = self.internal_measurement(first, origin)? {
            text.push_str(&super::dimensions::measurement_text(kind, value));
        } else {
            self.unread(first);
            text.push_str(&self.read_internal_integer(origin)?.to_string());
            if self.diagnostic_backup.is_some_and(|token| token == first) {
                // This engine shares the integer scanner by peeking and
                // rereading its initial internal token. TeX scans that token
                // directly; this internal peek is not a backed-up input level.
                self.diagnostic_backup = None;
            }
        }
        Ok(())
    }

    fn append_diagnostic_context(
        &self,
        text: &mut String,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let mut contexts = Vec::new();
        if let Some(token) = self.lookahead {
            contexts.push((
                "<to be read again> ".to_owned(),
                String::new(),
                self.converted_token(token.kind, true, true),
            ));
        } else if let Some(token) = self.diagnostic_backup {
            contexts.push((
                "<recently read> ".to_owned(),
                self.converted_token(token.kind, true, true),
                String::new(),
            ));
        }
        for frame in self.diagnostic_frame.iter().chain(self.frames.iter().rev()) {
            let (label, before, after) = match frame {
                InputFrame::Replay { tokens, index, .. } => {
                    let mut before = String::new();
                    let mut after = String::new();
                    for (i, token) in tokens.iter().enumerate() {
                        self.append_diagnostic_token(
                            if i < *index { &mut before } else { &mut after },
                            token.kind,
                            origin,
                        )?;
                    }
                    ("<inserted text> ".to_owned(), before, after)
                }
                InputFrame::Argument { tokens, index, .. } => {
                    let mut before = String::new();
                    let mut after = String::new();
                    for (i, token) in tokens.iter().enumerate() {
                        self.append_diagnostic_token(
                            if i < *index { &mut before } else { &mut after },
                            token.kind,
                            origin,
                        )?;
                    }
                    ("<argument> ".to_owned(), before, after)
                }
                InputFrame::AlignmentTemplate { tokens, index, .. } => {
                    let mut before = String::new();
                    let mut after = String::new();
                    for (i, token) in tokens.iter().enumerate() {
                        self.append_diagnostic_token(
                            if i < *index { &mut before } else { &mut after },
                            token.kind,
                            origin,
                        )?;
                    }
                    ("<template> ".to_owned(), before, after)
                }
                InputFrame::Body {
                    definition,
                    index,
                    trace,
                    ..
                } => self.macro_diagnostic_context(definition, *index, *trace, origin)?,
                InputFrame::Noexpand { token } => {
                    let mut before = self.converted_token(token.kind, true, false);
                    let escape = super::expansion::diagnostic_escape(self.integer_parameters[0]);
                    before.insert_str(0, &format!("{escape}notexpanded: "));
                    ("<recently read> ".to_owned(), before, String::new())
                }
                InputFrame::BackedUp { token } => (
                    "<recently read> ".to_owned(),
                    self.converted_token(token.kind, true, true),
                    String::new(),
                ),
                InputFrame::File { .. } => break,
                _ => continue,
            };
            contexts.push((label, before, after));
            if let InputFrame::Argument {
                parent: Some(parent),
                ..
            } = frame
            {
                contexts.push(self.macro_diagnostic_context(
                    &parent.definition,
                    parent.definition.body.len(),
                    parent.trace,
                    origin,
                )?);
            }
        }
        let file = self.source.as_bytes();
        let physical_cursor = self.cursor.min(file.len());
        let end = self.input_line.map_or_else(
            || {
                file[physical_cursor..]
                    .iter()
                    .position(|byte| matches!(byte, b'\n' | b'\r'))
                    .map_or(file.len(), |n| physical_cursor + n)
            },
            |line| line.end,
        );
        let cursor = physical_cursor.min(end);
        let start = file[..cursor]
            .iter()
            .rposition(|byte| matches!(byte, b'\n' | b'\r'))
            .map_or(0, |n| n + 1);
        let mut line = 1;
        let mut cr = false;
        for &byte in &file[..start] {
            if byte == b'\r' || (byte == b'\n' && !cr) {
                line += 1;
            }
            cr = byte == b'\r';
        }
        let context_text = |bytes: &[u8]| match self.input_mode {
            super::TexInputMode::Unicode => std::str::from_utf8(bytes)
                .expect("Unicode scanner cursor is a character boundary")
                .to_owned(),
            super::TexInputMode::ClassicBytes => bytes.iter().copied().map(char::from).collect(),
        };
        contexts.push((
            format!("l.{line} "),
            context_text(&file[start..cursor]),
            context_text(&file[cursor..end]),
        ));
        let limit =
            usize::try_from(self.count_value(super::parameters::ERROR_CONTEXT_LINES)).unwrap_or(0);
        let last = contexts.len() - 1;
        let mut omitted = false;
        for (index, (label, before, after)) in contexts.into_iter().enumerate() {
            if index != 0 && index != last && index > limit {
                if !omitted && self.count_value(super::parameters::ERROR_CONTEXT_LINES) >= 0 {
                    text.push_str("...\n");
                    omitted = true;
                }
                continue;
            }
            let byte_print = !self.runtime.native_bootstrap
                || self.input_mode == super::TexInputMode::ClassicBytes;
            append_context_lines(
                text,
                &pseudo_text(&label, byte_print),
                &pseudo_text(&before, byte_print),
                &pseudo_text(&after, byte_print),
            );
        }
        Ok(())
    }

    fn macro_diagnostic_context(
        &self,
        definition: &Macro,
        index: usize,
        trace: u32,
        origin: Origin,
    ) -> Result<(String, String, String), CompileError> {
        let mut before = String::new();
        for &token in definition.prefix.iter() {
            self.append_diagnostic_token(&mut before, token, origin)?;
        }
        for (i, delimiter) in definition.delimiters.iter().enumerate() {
            before.push(definition.parameter_chars[i]);
            before.push(char::from(b'1' + i as u8));
            for &token in delimiter.iter() {
                self.append_diagnostic_token(&mut before, token, origin)?;
            }
        }
        before.push_str("->");
        let mut after = String::new();
        for (i, item) in definition.body.iter().enumerate() {
            let out = if i < index { &mut before } else { &mut after };
            match item {
                BodyItem::Token(token) => self.append_diagnostic_token(out, token.kind, origin)?,
                BodyItem::Parameter(index) => {
                    out.push(
                        definition.parameter_chars
                            [usize::from(definition.params.saturating_sub(1))],
                    );
                    out.push(char::from(b'1' + *index));
                }
            }
        }
        Ok((
            self.converted_token(
                TexTokenKind::Control(self.source_map.expansions[trace as usize].name),
                true,
                false,
            ),
            before,
            after,
        ))
    }
}

fn append_context_lines(out: &mut String, label: &str, before: &str, after: &str) {
    let before: Vec<char> = before.chars().collect();
    let after: Vec<char> = after.chars().collect();
    let prefix = label.chars().count();
    out.push_str(label);
    let indent = (prefix + before.len()).min(HALF_ERROR_LINE);
    if prefix + before.len() > HALF_ERROR_LINE {
        out.push_str("...");
        out.extend(
            before
                .iter()
                .skip(prefix + before.len() + 3 - HALF_ERROR_LINE),
        );
    } else {
        out.extend(&before);
    }
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent));
    if indent + after.len() > ERROR_LINE {
        out.extend(after.iter().take(ERROR_LINE.saturating_sub(indent + 3)));
        out.push_str("...");
    } else {
        out.extend(&after);
    }
    out.push('\n');
}

fn print_diagnostic(text: &str, newlinechar: i64, byte_print: bool) -> String {
    let mut out = String::new();
    let mut column = 0;
    for ch in text.chars() {
        if ch == '\n' || i64::from(ch as u32) == newlinechar {
            out.push('\n');
            column = 0;
            continue;
        }
        let (sequence, length) = diagnostic_character(ch, byte_print);
        for &ch in &sequence[..length] {
            out.push(ch);
            column += 1;
            if column == ERROR_LINE {
                out.push('\n');
                column = 0;
            }
        }
    }
    out
}

fn diagnostic_literal_lf(text: String, newlinechar: i64) -> String {
    // A literal token byte 10 differs from the printer's explicit line break.
    // Encode it before structural lines are added; internal meaning strings
    // themselves continue to retain the original byte.
    if newlinechar != 10 && text.contains('\n') {
        text.replace('\n', "^^J")
    } else {
        text
    }
}

fn pseudo_text(text: &str, byte_print: bool) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let (sequence, length) = diagnostic_character(ch, byte_print);
        out.extend(&sequence[..length]);
    }
    out
}

fn diagnostic_character(ch: char, byte_print: bool) -> ([char; 4], usize) {
    if ch.is_ascii() && (ch < ' ' || ch == '\x7f') {
        (['^', '^', char::from((ch as u8) ^ 64), '\0'], 3)
    } else if byte_print && ('\u{80}'..='\u{ff}').contains(&ch) {
        let hex = b"0123456789abcdef";
        (
            [
                '^',
                '^',
                char::from(hex[(ch as usize) >> 4]),
                char::from(hex[(ch as usize) & 15]),
            ],
            4,
        )
    } else {
        ([ch, '\0', '\0', '\0'], 1)
    }
}
