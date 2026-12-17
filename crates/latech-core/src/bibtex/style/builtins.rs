use std::sync::Arc;

use super::{
    super::{Severity, horizontal_space},
    Bytes, ENTRY_STRING_BYTES, Failure, Function, GLOBAL_STRING_BYTES, Literal, Location,
    MAX_MESSAGES, MAX_STYLE_STRING_BYTES, Machine, ScanResult, Symbol, names, show, text,
    wrong_type,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Builtin {
    Equal,
    Greater,
    Less,
    Add,
    Subtract,
    Concatenate,
    Assign,
    AddPeriod,
    CallType,
    ChangeCase,
    ChrToInt,
    Cite,
    Duplicate,
    Empty,
    FormatName,
    If,
    IntToChr,
    IntToStr,
    Missing,
    Newline,
    NumNames,
    Pop,
    Preamble,
    Purify,
    Quote,
    Skip,
    Stack,
    Substring,
    Swap,
    TextLength,
    TextPrefix,
    Top,
    Type,
    Warning,
    While,
    Width,
    Write,
}

pub(super) const BUILTINS: &[(&[u8], Builtin)] = &[
    (b"=", Builtin::Equal),
    (b">", Builtin::Greater),
    (b"<", Builtin::Less),
    (b"+", Builtin::Add),
    (b"-", Builtin::Subtract),
    (b"*", Builtin::Concatenate),
    (b":=", Builtin::Assign),
    (b"add.period$", Builtin::AddPeriod),
    (b"call.type$", Builtin::CallType),
    (b"change.case$", Builtin::ChangeCase),
    (b"chr.to.int$", Builtin::ChrToInt),
    (b"cite$", Builtin::Cite),
    (b"duplicate$", Builtin::Duplicate),
    (b"empty$", Builtin::Empty),
    (b"format.name$", Builtin::FormatName),
    (b"if$", Builtin::If),
    (b"int.to.chr$", Builtin::IntToChr),
    (b"int.to.str$", Builtin::IntToStr),
    (b"missing$", Builtin::Missing),
    (b"newline$", Builtin::Newline),
    (b"num.names$", Builtin::NumNames),
    (b"pop$", Builtin::Pop),
    (b"preamble$", Builtin::Preamble),
    (b"purify$", Builtin::Purify),
    (b"quote$", Builtin::Quote),
    (b"skip$", Builtin::Skip),
    (b"stack$", Builtin::Stack),
    (b"substring$", Builtin::Substring),
    (b"swap$", Builtin::Swap),
    (b"text.length$", Builtin::TextLength),
    (b"text.prefix$", Builtin::TextPrefix),
    (b"top$", Builtin::Top),
    (b"type$", Builtin::Type),
    (b"warning$", Builtin::Warning),
    (b"while$", Builtin::While),
    (b"width$", Builtin::Width),
    (b"write$", Builtin::Write),
];

impl Machine<'_> {
    pub(super) fn builtin(
        &mut self,
        builtin: Builtin,
        location: &Location,
        depth: usize,
        functions: &[Function],
    ) -> ScanResult<Option<Symbol>> {
        use Builtin::*;
        let result = match builtin {
            Equal => {
                let right = self.pop(location)?;
                let left = self.pop(location)?;
                let equal = match (left, right) {
                    (Literal::Integer(left), Literal::Integer(right)) => left == right,
                    (Literal::String(left), Literal::String(right)) => left == right,
                    _ => {
                        return Err(Failure::syntax(
                            location.clone(),
                            "BST '=' requires two integers or two strings",
                        ));
                    }
                };
                self.push(Literal::Integer(i32::from(equal)), location)
            }
            Greater | Less | Add | Subtract => {
                let right = self.integer(location)?;
                let left = self.integer(location)?;
                let result = match builtin {
                    Greater => i32::from(left > right),
                    Less => i32::from(left < right),
                    Add => left.wrapping_add(right),
                    Subtract => left.wrapping_sub(right),
                    _ => unreachable!(),
                };
                self.push(Literal::Integer(result), location)
            }
            Concatenate => {
                let right = self.string(location)?;
                let left = self.string(location)?;
                self.charge_text(left.len() + right.len(), location)?;
                let mut value = Vec::with_capacity(left.len() + right.len());
                value.extend_from_slice(&left);
                value.extend_from_slice(&right);
                self.push(Literal::String(Arc::from(value)), location)
            }
            Assign => self.assign(location),
            AddPeriod => {
                let mut value = self.string(location)?.to_vec();
                if !value.is_empty()
                    && value
                        .iter()
                        .rev()
                        .copied()
                        .find(|&byte| byte != b'}')
                        .is_none_or(|byte| !matches!(byte, b'.' | b'?' | b'!'))
                {
                    value.push(b'.');
                }
                self.new_text(value, location)
            }
            CallType => {
                let entry = &self.row(location)?.input;
                let symbol = if entry.type_is_defined {
                    self.symbols.get(entry.entry_type.as_slice()).copied()
                } else {
                    self.symbols.get(b"default.type".as_slice()).copied()
                };
                return Ok(Some(symbol.unwrap_or(Symbol::Builtin(Skip))));
            }
            ChangeCase => {
                let mode = self.string(location)?;
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                let result = text::change_case(&value, &mode)
                    .map_err(|error| Failure::syntax(location.clone(), error))?;
                self.new_text(result, location)
            }
            ChrToInt => {
                let value = self.string(location)?;
                if let [byte] = value.as_ref() {
                    self.push(Literal::Integer(i32::from(*byte)), location)
                } else {
                    Err(Failure::syntax(
                        location.clone(),
                        "BST chr.to.int$ requires one byte",
                    ))
                }
            }
            Cite => {
                let key = self.row(location)?.input.key.clone();
                self.new_text(key, location)
            }
            Duplicate => {
                let value = self
                    .stack
                    .last()
                    .cloned()
                    .ok_or_else(|| Failure::syntax(location.clone(), "BST stack underflow"))?;
                self.push(value, location)
            }
            Empty => {
                let empty = match self.pop(location)? {
                    Literal::Missing(_) => true,
                    Literal::String(value) => {
                        self.charge(value.len(), location)?;
                        value.iter().copied().all(horizontal_space)
                    }
                    value => return Err(wrong_type(location, "string or missing field", &value)),
                };
                self.push(Literal::Integer(i32::from(empty)), location)
            }
            FormatName => {
                let format = self.string(location)?;
                let index = self.integer(location)?;
                let value = self.string(location)?;
                self.charge(value.len() + format.len(), location)?;
                let formatted = names::format_name(&value, index, &format)
                    .map_err(|error| Failure::syntax(location.clone(), error))?;
                self.new_text(formatted, location)
            }
            If => {
                let otherwise = self.reference(location)?;
                let then = self.reference(location)?;
                let test = self.integer(location)?;
                return Ok(Some(if test > 0 { then } else { otherwise }));
            }
            IntToChr => {
                let value = self.integer(location)?;
                let byte = u8::try_from(value)
                    .ok()
                    .filter(u8::is_ascii)
                    .ok_or_else(|| {
                        Failure::syntax(location.clone(), "BST character code is outside 0..=127")
                    })?;
                self.new_text(vec![byte], location)
            }
            IntToStr => {
                let value = self.integer(location)?;
                self.new_text(value.to_string().into_bytes(), location)
            }
            Missing => {
                let _ = self.row(location)?;
                let missing = match self.pop(location)? {
                    Literal::Missing(_) => true,
                    Literal::String(_) => false,
                    value => return Err(wrong_type(location, "string or missing field", &value)),
                };
                self.push(Literal::Integer(i32::from(missing)), location)
            }
            Newline => self.output.newline(location),
            NumNames => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.push(Literal::Integer(names::num_names(&value) as i32), location)
            }
            Pop => {
                self.pop(location)?;
                Ok(())
            }
            Preamble => {
                let entries = self.require_read(location)?;
                let length: usize = entries
                    .preambles
                    .iter()
                    .map(|value| value.as_bytes().len())
                    .sum();
                if length > MAX_STYLE_STRING_BYTES {
                    return Err(Failure::limit(
                        location.clone(),
                        "BST preamble exceeds string size limit",
                    ));
                }
                let mut value = Vec::with_capacity(length);
                for preamble in &entries.preambles {
                    value.extend_from_slice(preamble.as_bytes());
                }
                self.new_text(value, location)
            }
            Purify => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.new_text(text::purify(&value), location)
            }
            Quote => self.new_text(vec![b'"'], location),
            Skip => Ok(()),
            Stack => {
                while !self.stack.is_empty() {
                    self.print_top(location)?;
                }
                Ok(())
            }
            Substring => {
                let length = self.integer(location)?;
                let start = self.integer(location)?;
                let value = self.string(location)?;
                self.new_text(text::substring(&value, start, length).to_vec(), location)
            }
            Swap => {
                let top = self.pop(location)?;
                let second = self.pop(location)?;
                self.push(top, location)?;
                self.push(second, location)
            }
            TextLength => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.push(Literal::Integer(text::length(&value) as i32), location)
            }
            TextPrefix => {
                let count = self.integer(location)?;
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.new_text(text::prefix(&value, count), location)
            }
            Top => self.print_top(location),
            Type => {
                let entry = &self.row(location)?.input;
                let value = if entry.type_is_defined {
                    entry.entry_type.clone()
                } else {
                    Vec::new()
                };
                self.new_text(value, location)
            }
            Warning => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.diagnostics.push_with(
                    Severity::Warning,
                    location.clone(),
                    show(&value).into_owned(),
                    |log, _| log.diagnostic(Severity::Warning, &value),
                );
                Ok(())
            }
            While => {
                let body = self.reference(location)?;
                let test = self.reference(location)?;
                loop {
                    self.evaluate(test, location, depth + 1, functions)?;
                    if self.integer(location)? <= 0 {
                        break Ok(());
                    }
                    self.evaluate(body, location, depth + 1, functions)?;
                }
            }
            Width => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.push(Literal::Integer(text::width(&value)), location)
            }
            Write => {
                let value = self.string(location)?;
                self.charge(value.len(), location)?;
                self.output.write(&value, location)
            }
        };
        result.map(|()| None)
    }

    fn assign(&mut self, location: &Location) -> ScanResult<()> {
        let target = self.reference(location)?;
        match target {
            Symbol::GlobalInteger(index) => self.global_integers[index] = self.integer(location)?,
            Symbol::EntryInteger(index) => {
                let value = self.integer(location)?;
                self.row_mut(location)?.integers[index] = value;
            }
            Symbol::GlobalString(index) => {
                let value = self.string(location)?;
                self.global_strings[index] = self.assign_text(value, GLOBAL_STRING_BYTES, location);
            }
            Symbol::EntryString(index) => {
                let value = self.string(location)?;
                let value = self.assign_text(value, ENTRY_STRING_BYTES, location);
                self.row_mut(location)?.strings[index] = value;
            }
            _ => {
                return Err(Failure::syntax(
                    location.clone(),
                    "BST ':=' requires a variable",
                ));
            }
        }
        Ok(())
    }

    fn assign_text(&mut self, value: Bytes, limit: usize, location: &Location) -> Bytes {
        if value.len() > limit {
            self.warn(
                location,
                format!("BST string assignment exceeds {limit} bytes"),
            );
            Arc::from(&value[..limit])
        } else {
            value
        }
    }

    fn print_top(&mut self, location: &Location) -> ScanResult<()> {
        if self.messages.len() == MAX_MESSAGES {
            return Err(Failure::limit(
                location.clone(),
                "BST message limit exceeded",
            ));
        }
        let message = match self.pop(location)? {
            Literal::Integer(value) => value.to_string().into_bytes(),
            Literal::String(value) => value.to_vec(),
            Literal::Missing(index) => self.field_names[index].clone(),
            Literal::Function(symbol) => {
                self.charge(self.symbols.len(), location)?;
                self.symbols
                    .iter()
                    .find_map(|(name, candidate)| (*candidate == symbol).then(|| name.clone()))
                    .unwrap_or_else(|| b"<anonymous function>".to_vec())
            }
        };
        self.charge_text(message.len() + 1, location)?;
        if let Some(log) = self.diagnostics.log.as_deref_mut() {
            log.line(&[&message]);
        }
        self.messages.push(message);
        Ok(())
    }
}
