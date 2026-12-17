mod builtins;
mod names;
mod output;
mod syntax;
mod text;

use std::{collections::HashMap, sync::Arc};

use super::{
    Diagnostics, Entry, Failure, InputFile, JobLog, Location, MAX_INPUT_BYTES, Outcome, ReadData,
    ReadSchema, ScanResult, log::SourceLines, show,
};
use builtins::{BUILTINS, Builtin};
use output::Output;
use syntax::{Command, Expression, ExpressionKind, Parser, Token};

const MAX_CALL_DEPTH: usize = 128;
const MAX_EXECUTION_STEPS: usize = 20_000_000;
const MAX_STACK_DEPTH: usize = 16_384;
const MAX_MESSAGES: usize = 16_384;
const MAX_ENTRY_CELLS: usize = 2_000_000;
const MAX_TEMP_TEXT_BYTES: usize = 128 * 1024 * 1024;
const MAX_STYLE_STRING_BYTES: usize = 1024 * 1024;
const ENTRY_STRING_BYTES: usize = 500;
const GLOBAL_STRING_BYTES: usize = 200_000;

type Bytes = Arc<[u8]>;

#[derive(Debug)]
pub struct StyleOutput {
    pub bbl: Vec<u8>,
    pub messages: Vec<Vec<u8>>,
}

/// Execute a BST style and request its database rows at READ.
pub fn run_style(
    style: InputFile,
    min_crossrefs: usize,
    read: impl FnOnce(&ReadSchema<'_>) -> Outcome<ReadData>,
) -> Outcome<StyleOutput> {
    run_style_recorded(style, min_crossrefs, None, |schema, _| read(schema))
}

pub(super) fn run_style_recorded(
    style: InputFile,
    min_crossrefs: usize,
    log: Option<&mut JobLog>,
    read: impl FnOnce(&ReadSchema<'_>, Option<&mut JobLog>) -> Outcome<ReadData>,
) -> Outcome<StyleOutput> {
    let mut machine = Machine::new(min_crossrefs, log);
    let mut functions = Vec::new();
    let result = if style.bytes.len() > MAX_INPUT_BYTES {
        Err(Failure::limit(
            style.location(0, 0),
            "bibliography style exceeds 16 MiB",
        ))
    } else {
        machine.run(&style, &mut functions, read)
    };
    if let Err(failure) = result {
        machine.report_failure(failure, &style);
        machine.record_statistics(&functions);
        return machine.diagnostics.finish(None);
    }
    machine.record_statistics(&functions);
    machine.diagnostics.finish(Some(StyleOutput {
        bbl: machine.output.bytes,
        messages: machine.messages,
    }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Symbol {
    Builtin(Builtin),
    Function(usize),
    Field(usize),
    GlobalInteger(usize),
    GlobalString(usize),
    EntryInteger(usize),
    EntryString(usize),
}

#[derive(Clone)]
enum Literal {
    Integer(i32),
    String(Bytes),
    Function(Symbol),
    Missing(usize),
}

impl Literal {
    fn kind(&self) -> &'static str {
        match self {
            Self::Integer(_) => "integer",
            Self::String(_) => "string",
            Self::Function(_) => "function",
            Self::Missing(_) => "missing field",
        }
    }
}

type Function = Box<[Instruction]>;

struct Instruction {
    operation: Operation,
    location: Location,
}

enum Operation {
    Call(Symbol),
    Push(Literal),
}

struct Row {
    input: Entry,
    integers: Vec<i32>,
    strings: Vec<Bytes>,
}

struct Entries {
    rows: Vec<Row>,
    order: Vec<usize>,
    preambles: Vec<super::Value>,
}

struct Machine<'a> {
    symbols: HashMap<Vec<u8>, Symbol>,
    field_names: Vec<Vec<u8>>,
    global_integers: Vec<i32>,
    global_strings: Vec<Bytes>,
    entry_integers: usize,
    entry_strings: usize,
    macros: HashMap<Vec<u8>, Bytes>,
    entry_declared: bool,
    min_crossrefs: usize,
    entries: Option<Entries>,
    row: Option<usize>,
    stack: Vec<Literal>,
    empty: Bytes,
    diagnostics: Diagnostics<'a>,
    command_end: usize,
    builtin_calls: [usize; BUILTINS.len()],
    output: Output,
    messages: Vec<Vec<u8>>,
    steps: usize,
    text_bytes: usize,
    concat: Vec<u8>,
}

impl<'a> Machine<'a> {
    fn new(min_crossrefs: usize, log: Option<&'a mut JobLog>) -> Self {
        let mut symbols: HashMap<_, _> = BUILTINS
            .iter()
            .map(|&(name, builtin)| (name.to_vec(), Symbol::Builtin(builtin)))
            .collect();
        symbols.extend([
            (b"crossref".to_vec(), Symbol::Field(0)),
            (b"sort.key$".to_vec(), Symbol::EntryString(0)),
            (b"entry.max$".to_vec(), Symbol::GlobalInteger(0)),
            (b"global.max$".to_vec(), Symbol::GlobalInteger(1)),
        ]);
        Self {
            symbols,
            field_names: vec![b"crossref".to_vec()],
            global_integers: vec![ENTRY_STRING_BYTES as i32, GLOBAL_STRING_BYTES as i32],
            global_strings: Vec::new(),
            entry_integers: 0,
            entry_strings: 1,
            macros: HashMap::new(),
            entry_declared: false,
            min_crossrefs,
            entries: None,
            row: None,
            stack: Vec::new(),
            empty: Arc::from([]),
            diagnostics: Diagnostics::new(log),
            command_end: 0,
            builtin_calls: [0; BUILTINS.len()],
            output: Output::default(),
            messages: Vec::new(),
            steps: 0,
            text_bytes: 0,
            concat: Vec::new(),
        }
    }

    fn run(
        &mut self,
        style: &InputFile,
        functions: &mut Vec<Function>,
        read: impl FnOnce(&ReadSchema<'_>, Option<&mut JobLog>) -> Outcome<ReadData>,
    ) -> ScanResult<()> {
        let mut read = Some(read);
        let mut parser = Parser::new(style);
        while let Some((command, location)) = parser.command()? {
            self.command_end = parser.offset();
            self.command(command, &location, functions, &mut read)?;
            if self.diagnostics.exceeded() {
                return Ok(());
            }
        }
        if self.entries.is_none() {
            return Err(Failure::syntax(
                style.location(0, 0),
                "BST style has no READ command",
            ));
        }
        Ok(())
    }

    fn command(
        &mut self,
        command: Command<'_>,
        location: &Location,
        functions: &mut Vec<Function>,
        read: &mut Option<impl FnOnce(&ReadSchema<'_>, Option<&mut JobLog>) -> Outcome<ReadData>>,
    ) -> ScanResult<()> {
        match command {
            Command::Entry {
                fields,
                integers,
                strings,
            } => {
                if self.entry_declared {
                    return Err(Failure::syntax(
                        location.clone(),
                        "duplicate BST ENTRY command",
                    ));
                }
                self.entry_declared = true;
                for field in fields {
                    let name = self.define(&field, Symbol::Field(self.field_names.len()))?;
                    self.field_names.push(name);
                }
                for integer in integers {
                    self.define(&integer, Symbol::EntryInteger(self.entry_integers))?;
                    self.entry_integers += 1;
                }
                for string in strings {
                    self.define(&string, Symbol::EntryString(self.entry_strings))?;
                    self.entry_strings += 1;
                }
            }
            Command::Function(name, expressions) => {
                let function = self.compile(expressions, functions)?;
                self.define(&name, function)?;
            }
            Command::Integers(integers) => {
                for integer in integers {
                    self.define(&integer, Symbol::GlobalInteger(self.global_integers.len()))?;
                    self.global_integers.push(0);
                }
            }
            Command::Strings(strings) => {
                for string in strings {
                    self.define(&string, Symbol::GlobalString(self.global_strings.len()))?;
                    self.global_strings.push(Arc::clone(&self.empty));
                }
            }
            Command::Macro(name, text) => {
                if self.entries.is_some() {
                    return Err(Failure::syntax(
                        location.clone(),
                        "BST MACRO must precede READ",
                    ));
                }
                let folded = name.bytes.to_ascii_lowercase();
                if self
                    .macros
                    .insert(folded.clone(), Arc::from(text.bytes))
                    .is_some()
                {
                    return Err(Failure::syntax(
                        name.location,
                        format!("duplicate BST macro {:?}", show(&folded)),
                    ));
                }
            }
            Command::Read => self.read(location, read)?,
            Command::Execute(name) => {
                self.require_read(location)?;
                let symbol = self.function(&name)?;
                self.evaluate(symbol, &name.location, 0, functions)?;
                self.finish_call(&name.location)?;
            }
            Command::Iterate(name) => self.iterate(&name, false, location, functions)?,
            Command::Reverse(name) => self.iterate(&name, true, location, functions)?,
            Command::Sort => self.sort(location)?,
        }
        Ok(())
    }

    fn read(
        &mut self,
        location: &Location,
        read: &mut Option<impl FnOnce(&ReadSchema<'_>, Option<&mut JobLog>) -> Outcome<ReadData>>,
    ) -> ScanResult<()> {
        let Some(read) = read.take() else {
            return Err(Failure::syntax(
                location.clone(),
                "duplicate BST READ command",
            ));
        };
        if !self.entry_declared {
            return Err(Failure::syntax(location.clone(), "BST READ requires ENTRY"));
        }
        let fields: Vec<_> = self.field_names.iter().skip(1).map(Vec::as_slice).collect();
        let entry_types: Vec<_> = self
            .symbols
            .iter()
            .filter_map(|(name, symbol)| {
                matches!(symbol, Symbol::Function(_)).then_some(name.as_slice())
            })
            .collect();
        let macros: Vec<_> = self
            .macros
            .iter()
            .map(|(name, text)| (name.as_slice(), text.as_ref()))
            .collect();
        let outcome = read(
            &ReadSchema {
                fields: &fields,
                macros: &macros,
                entry_types: &entry_types,
                min_crossrefs: self.min_crossrefs,
            },
            self.diagnostics.log.as_deref_mut(),
        );
        for diagnostic in outcome.diagnostics {
            self.diagnostics.push_with(
                diagnostic.severity,
                diagnostic.location,
                diagnostic.message,
                |_, _| {},
            );
        }
        let Some(data) = outcome.data else {
            return Err(Failure::syntax(
                location.clone(),
                "BST READ could not load bibliography data",
            ));
        };
        let row_width = self.entry_integers + self.entry_strings;
        if data.entries.len() > MAX_ENTRY_CELLS / row_width {
            return Err(Failure::limit(
                location.clone(),
                "BST entry variable limit exceeded",
            ));
        }
        self.entries = Some(Entries {
            order: (0..data.entries.len()).collect(),
            rows: data
                .entries
                .into_iter()
                .map(|input| Row {
                    input,
                    integers: vec![0; self.entry_integers],
                    strings: vec![Arc::clone(&self.empty); self.entry_strings],
                })
                .collect(),
            preambles: data.preambles,
        });
        Ok(())
    }

    fn define(&mut self, token: &Token<'_>, symbol: Symbol) -> ScanResult<Vec<u8>> {
        let name = token.bytes.to_ascii_lowercase();
        if self.symbols.insert(name.clone(), symbol).is_some() {
            return Err(Failure::syntax(
                token.location.clone(),
                format!("duplicate BST symbol {:?}", show(&name)),
            ));
        }
        Ok(name)
    }

    fn lookup(&self, bytes: &[u8], location: &Location) -> ScanResult<Symbol> {
        self.symbols
            .get(bytes)
            .or_else(|| self.symbols.get(bytes.to_ascii_lowercase().as_slice()))
            .copied()
            .ok_or_else(|| {
                let mut name = location.clone();
                // The diagnostic excludes the apostrophe in a quoted function reference.
                name.span.start = name.span.end - bytes.len();
                Failure::syntax(name, format!("unknown BST symbol {:?}", show(bytes)))
            })
    }

    fn function(&self, token: &Token<'_>) -> ScanResult<Symbol> {
        let symbol = self.lookup(token.bytes, &token.location)?;
        if matches!(symbol, Symbol::Function(_) | Symbol::Builtin(_)) {
            Ok(symbol)
        } else {
            Err(Failure::syntax(
                token.location.clone(),
                "expected a BST function",
            ))
        }
    }

    fn compile(
        &self,
        expressions: Vec<Expression<'_>>,
        functions: &mut Vec<Function>,
    ) -> ScanResult<Symbol> {
        let mut code = Vec::with_capacity(expressions.len());
        for expression in expressions {
            let operation = match expression.kind {
                ExpressionKind::Call(name) => {
                    Operation::Call(self.lookup(name, &expression.location)?)
                }
                ExpressionKind::Reference(name) => {
                    Operation::Push(Literal::Function(self.lookup(name, &expression.location)?))
                }
                ExpressionKind::Integer(value) => Operation::Push(Literal::Integer(value)),
                ExpressionKind::String(value) => Operation::Push(Literal::String(Arc::from(value))),
                ExpressionKind::Block(body) => {
                    Operation::Push(Literal::Function(self.compile(body, functions)?))
                }
            };
            code.push(Instruction {
                operation,
                location: expression.location,
            });
        }
        let id = functions.len();
        functions.push(code.into_boxed_slice());
        Ok(Symbol::Function(id))
    }

    fn require_read(&self, location: &Location) -> ScanResult<&Entries> {
        self.entries
            .as_ref()
            .ok_or_else(|| Failure::syntax(location.clone(), "BST command requires READ"))
    }

    fn iterate(
        &mut self,
        name: &Token<'_>,
        reverse: bool,
        location: &Location,
        functions: &[Function],
    ) -> ScanResult<()> {
        let len = self.require_read(location)?.order.len();
        let symbol = self.function(name)?;
        for index in 0..len {
            let order_index = if reverse { len - index - 1 } else { index };
            self.row = Some(self.entries.as_ref().expect("READ completed").order[order_index]);
            self.evaluate(symbol, &name.location, 0, functions)?;
            self.finish_call(&name.location)?;
        }
        self.row = None;
        Ok(())
    }

    fn sort(&mut self, location: &Location) -> ScanResult<()> {
        let size = self.require_read(location)?.order.len();
        self.charge(
            size * (usize::BITS - size.leading_zeros()) as usize,
            location,
        )?;
        let entries = self.entries.as_mut().expect("READ completed");
        entries.order.sort_unstable_by(|&left, &right| {
            entries.rows[left].strings[0]
                .cmp(&entries.rows[right].strings[0])
                .then_with(|| left.cmp(&right))
        });
        Ok(())
    }

    fn finish_call(&self, location: &Location) -> ScanResult<()> {
        if !self.stack.is_empty() {
            return Err(Failure::syntax(
                location.clone(),
                "BST function left literals on its stack",
            ));
        }
        Ok(())
    }

    fn evaluate(
        &mut self,
        symbol: Symbol,
        location: &Location,
        depth: usize,
        functions: &[Function],
    ) -> ScanResult<()> {
        let code = self.call(symbol, location, depth, functions)?;
        self.execute(code, depth, functions)
    }

    fn execute<'code>(
        &mut self,
        mut code: &'code [Instruction],
        depth: usize,
        functions: &'code [Function],
    ) -> ScanResult<()> {
        while let Some((instruction, rest)) = code.split_first() {
            code = rest;
            let location = &instruction.location;
            match &instruction.operation {
                Operation::Push(literal) => {
                    self.charge(1, location)?;
                    self.push(literal.clone(), location)?;
                }
                Operation::Call(symbol) => {
                    let call_depth = depth + usize::from(!rest.is_empty());
                    let body = self.call(*symbol, location, call_depth, functions)?;
                    if rest.is_empty() {
                        code = body;
                    } else if !body.is_empty() {
                        self.execute(body, call_depth, functions)?;
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn call<'code>(
        &mut self,
        mut symbol: Symbol,
        location: &Location,
        depth: usize,
        functions: &'code [Function],
    ) -> ScanResult<&'code [Instruction]> {
        if depth == MAX_CALL_DEPTH {
            return Err(Failure::limit(
                location.clone(),
                "BST function call depth exceeded",
            ));
        }
        loop {
            if self.diagnostics.exceeded() {
                return Err(Failure::limit(
                    location.clone(),
                    "BST diagnostic limit exceeded",
                ));
            }
            self.charge(1, location)?;
            let value = match symbol {
                Symbol::Builtin(builtin) => {
                    if self.diagnostics.log.is_some() {
                        self.builtin_calls[builtin as usize] += 1;
                    }
                    let Some(next) = self.builtin(builtin, location, depth, functions)? else {
                        return Ok(&[]);
                    };
                    symbol = next;
                    continue;
                }
                Symbol::Function(index) => return Ok(&functions[index]),
                Symbol::Field(index) => self
                    .row(location)?
                    .input
                    .field(&self.field_names[index])
                    .map_or(Literal::Missing(index), |value| {
                        Literal::String(value.shared_bytes())
                    }),
                Symbol::GlobalInteger(index) => Literal::Integer(self.global_integers[index]),
                Symbol::GlobalString(index) => {
                    Literal::String(Arc::clone(&self.global_strings[index]))
                }
                Symbol::EntryInteger(index) => {
                    Literal::Integer(self.row(location)?.integers[index])
                }
                Symbol::EntryString(index) => {
                    Literal::String(Arc::clone(&self.row(location)?.strings[index]))
                }
            };
            self.push(value, location)?;
            return Ok(&[]);
        }
    }

    fn report_failure(&mut self, failure: Failure, style: &InputFile) {
        let active = self.row.and_then(|index| {
            self.entries
                .as_ref()
                .map(|entries| &entries.rows[index].input.key)
        });
        let command_end = self.command_end;
        failure.report_with(&mut self.diagnostics, |log, item, classic| {
            let message = classic.unwrap_or(&item.message).as_bytes();
            if let Some(key) = active {
                log.line(&[message, b" for entry ", key]);
                let (number, _, _) = SourceLines::new(&style.bytes).at(command_end);
                let line = number.to_string();
                log.line(&[
                    b"while executing---line ",
                    line.as_bytes(),
                    b" of file ",
                    style.name(),
                ]);
            } else {
                log.line(&[message]);
            }
        });
    }

    fn record_statistics(&mut self, functions: &[Function]) {
        let Some(log) = self.diagnostics.log.as_deref_mut() else {
            return;
        };
        if let Some(entries) = &self.entries {
            let count = entries.rows.len();
            let entry = if count == 1 { "entry" } else { "entries" };
            log.line(&[format!("You've used {count} {entry},").as_bytes()]);
        }
        // A quotation occupies a marker and a reference. Each definition ends with a marker.
        let locations = functions
            .iter()
            .map(|function| {
                1 + function
                    .iter()
                    .map(|instruction| {
                        if matches!(instruction.operation, Operation::Push(Literal::Function(_))) {
                            2
                        } else {
                            1
                        }
                    })
                    .sum::<usize>()
            })
            .sum::<usize>();
        log.line(&[format!("            {locations} wiz_defined-function locations,").as_bytes()]);
        let total: usize = self.builtin_calls.iter().sum();
        log.line(&[
            format!("and the built_in function-call counts, {total} in all, are:").as_bytes(),
        ]);
        for &(name, builtin) in BUILTINS {
            let count = self.builtin_calls[builtin as usize].to_string();
            log.line(&[name, b" -- ", count.as_bytes()]);
        }
    }

    fn row(&self, location: &Location) -> ScanResult<&Row> {
        let index = self.row.ok_or_else(|| {
            Failure::syntax(location.clone(), "BST function requires a current entry")
        })?;
        Ok(&self.entries.as_ref().expect("READ completed").rows[index])
    }

    fn row_mut(&mut self, location: &Location) -> ScanResult<&mut Row> {
        let index = self.row.ok_or_else(|| {
            Failure::syntax(location.clone(), "BST function requires a current entry")
        })?;
        Ok(&mut self.entries.as_mut().expect("READ completed").rows[index])
    }

    fn charge(&mut self, steps: usize, location: &Location) -> ScanResult<()> {
        if steps > MAX_EXECUTION_STEPS - self.steps {
            return Err(Failure::limit(
                location.clone(),
                "BST execution step limit exceeded",
            ));
        }
        self.steps += steps;
        Ok(())
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn push(&mut self, value: Literal, location: &Location) -> ScanResult<()> {
        if self.stack.len() == MAX_STACK_DEPTH {
            return Err(Failure::limit(location.clone(), "BST stack depth exceeded"));
        }
        self.stack.push(value);
        Ok(())
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn pop(&mut self, location: &Location) -> ScanResult<Literal> {
        self.stack
            .pop()
            .ok_or_else(|| Failure::syntax(location.clone(), "BST stack underflow"))
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn integer(&mut self, location: &Location) -> ScanResult<i32> {
        match self.pop(location)? {
            Literal::Integer(value) => Ok(value),
            value => Err(wrong_type(location, "integer", &value)),
        }
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn string(&mut self, location: &Location) -> ScanResult<Bytes> {
        match self.pop(location)? {
            Literal::String(value) => Ok(value),
            value => Err(wrong_type(location, "string", &value)),
        }
    }

    #[cfg_attr(not(debug_assertions), inline(always))]
    fn reference(&mut self, location: &Location) -> ScanResult<Symbol> {
        match self.pop(location)? {
            Literal::Function(value) => Ok(value),
            value => Err(wrong_type(location, "function", &value)),
        }
    }

    fn new_text(&mut self, bytes: &[u8], location: &Location) -> ScanResult<()> {
        self.charge_text(bytes.len(), location)?;
        self.push(Literal::String(Arc::from(bytes)), location)
    }

    fn charge_text(&mut self, bytes: usize, location: &Location) -> ScanResult<()> {
        if bytes > MAX_STYLE_STRING_BYTES || bytes > MAX_TEMP_TEXT_BYTES - self.text_bytes {
            return Err(Failure::limit(
                location.clone(),
                "BST string allocation limit exceeded",
            ));
        }
        self.text_bytes += bytes;
        Ok(())
    }

    fn warn(&mut self, location: &Location, message: impl Into<String>) {
        self.diagnostics.warning(location.clone(), message);
    }
}

fn wrong_type(location: &Location, expected: &str, value: &Literal) -> Failure {
    Failure::syntax(
        location.clone(),
        format!("expected BST {expected}, found {}", value.kind()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_limit_reports_the_first_excess_literal() {
        let prefix = format!(
            "ENTRY {{}} {{}} {{}} READ FUNCTION {{fill}} {{ {}",
            "#0 ".repeat(MAX_STACK_DEPTH)
        );
        let style = format!("{prefix}#1 }} EXECUTE {{fill}}");
        let outcome = run_style(InputFile::new("check.bst", style.into_bytes()), 2, |_| {
            Outcome {
                data: Some(ReadData {
                    entries: Vec::new(),
                    preambles: Vec::new(),
                }),
                diagnostics: Vec::new(),
            }
        });
        assert!(outcome.data.is_none());
        let diagnostic = &outcome.diagnostics[0];
        assert_eq!(diagnostic.message, "BST stack depth exceeded");
        assert_eq!(diagnostic.location.span.start, prefix.len());
    }
}
